// SPDX-License-Identifier: GPL-3.0-only
//! Wayland layer-shell UI and application state machine.

use std::collections::{HashMap, HashSet};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use calloop::channel::Event as ChannelEvent;
use calloop::timer::TimeoutAction;
use calloop::timer::Timer;
use calloop::{EventLoop, LoopHandle, LoopSignal, RegistrationToken};
use smithay_client_toolkit::activation::{ActivationHandler, ActivationState, RequestData};
use smithay_client_toolkit::compositor::FrameCallbackData;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::data_device_manager::{
    DataDeviceManagerState,
    data_device::{DataDevice, DataDeviceHandler},
    data_offer::{DataOfferHandler, DragOffer},
};
use smithay_client_toolkit::delegate_registry;
use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_text_input_v3::{self, ZwpTextInputV3},
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::registry_handlers;
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::{Buffer as SlotBuffer, SlotPool};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use tiny_skia::Pixmap;
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_data_device, wl_data_device_manager::DndAction, wl_keyboard, wl_output,
    wl_pointer, wl_seat, wl_shm, wl_surface,
};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_cursor::CursorTheme;

use crate::catalog::icons::IconResolver;
use crate::catalog::{AppEntry, ImageEntry};
use crate::cli::Options;
use crate::config::{Color as ConfigColor, Colors, Config, KeyChord, Mode, Position};
use crate::render::canvas::{Canvas, Rgba};
use crate::render::layout::{Geometry, LayoutKind, Metrics, Rect};
use crate::render::text::TextRenderer;
use crate::search::{self, Hit, Query, Usage};
use crate::state::WallpaperState;
use crate::wallpaper::backend;
use crate::wallpaper::thumbs::{Rendered, Thumbnailer};

const BTN_LEFT: u32 = 0x110;

fn word_left(text: &str, cursor: usize) -> usize {
    let prefix = &text[..cursor];
    let trimmed = prefix.trim_end();
    trimmed
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8())
}

fn word_right(text: &str, cursor: usize) -> usize {
    let suffix = &text[cursor..];
    let trimmed = suffix.trim_start();
    let start = suffix.len() - trimmed.len();
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    cursor + start + end
}

#[cfg(test)]
mod editing_tests {
    use super::{word_left, word_right};

    #[test]
    fn word_motion_respects_utf8_and_spaces() {
        let t = "αβ　猫 dog";
        assert_eq!(&t[..word_left(t, t.len())], "αβ　猫 ");
        assert_eq!(&t[..word_left(t, "αβ　猫 ".len())], "αβ　");
        assert_eq!(word_left(t, 0), 0);
        assert_eq!(&t[..word_right(t, 0)], "αβ");
        assert_eq!(&t[..word_right(t, "αβ".len())], "αβ　猫");
        assert_eq!(word_right(t, t.len()), t.len());
        assert_eq!(word_left("  ", 2), 0);
        assert_eq!(word_right("  ", 0), 2);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Close,
    Accept,
    Mode,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Random,
    Rescan,
    Output,
    Paste,
    Clear,
    DeleteWord,
    CursorHome,
    CursorEnd,
    DeleteBackward,
    DeleteForward,
}

pub fn run(
    mut config: Config,
    options: Options,
    dmenu_items: Option<Vec<String>>,
    started: Instant,
) -> anyhow::Result<i32> {
    if let Some(show) = options.selection_counter {
        config.window.show_selection_counter = show;
    }
    let conn = Connection::connect_to_env()
        .map_err(|err| anyhow::anyhow!("cannot connect to Wayland: {err}"))?;
    let (globals, queue) = registry_queue_init(&conn)?;
    let qh = queue.handle();

    let bench = options.bench_startup;
    let mut phase = Instant::now();
    let compositor = CompositorState::bind(&globals, &qh)
        .map_err(|err| anyhow::anyhow!("wl_compositor is not available: {err}"))?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|err| {
        anyhow::anyhow!("foto needs a wlr-layer-shell compositor (niri, sway, Hyprland): {err}")
    })?;
    let shm = Shm::bind(&globals, &qh)
        .map_err(|err| anyhow::anyhow!("wl_shm is not available: {err}"))?;
    let seats = SeatState::new(&globals, &qh);
    let outputs = OutputState::new(&globals, &qh);
    let activation = ActivationState::bind(&globals, &qh).ok();
    let registry = RegistryState::new(&globals);
    if bench {
        eprintln!(
            "  bindings: {:.1} ms",
            phase.elapsed().as_secs_f64() * 1000.0
        );
        phase = Instant::now();
    }

    let mode = if options.dmenu || options.prompt_only.is_some() {
        Mode::Apps
    } else if options.wallpaper {
        Mode::Wallpapers
    } else {
        Mode::Apps
    };

    let output = options.output.as_ref().and_then(|name| {
        outputs.outputs().find(|output| {
            outputs
                .info(output)
                .and_then(|info| info.name)
                .map(|info_name| info_name == *name)
                .unwrap_or(false)
        })
    });

    let apps = if dmenu_items.is_none() && options.prompt_only.is_none() {
        crate::catalog::desktop::load_all(config.apps.filter_desktop, config.apps.show_actions)
    } else {
        Vec::new()
    };
    let images = if mode == Mode::Wallpapers {
        crate::catalog::scan(
            &config.wallpaper.dir,
            config.wallpaper.recursive,
            &config.wallpaper.extensions,
        )
    } else {
        Vec::new()
    };
    if bench {
        eprintln!(
            "  catalogs: {:.1} ms",
            phase.elapsed().as_secs_f64() * 1000.0
        );
        phase = Instant::now();
    }
    let item_count = dmenu_items
        .as_ref()
        .map(|items| items.len())
        .unwrap_or(apps.len());
    let item_count = if options.web_engine_picker {
        crate::web_search::engine_count(&config.search_engines)
    } else {
        item_count
    };
    let (width, height) = size_for(&config, &options, mode, item_count, images.len());

    let fractional_manager = globals
        .bind::<WpFractionalScaleManagerV1, Ui, GlobalData>(&qh, 1..=1, GlobalData)
        .ok();
    let text_input_manager = globals
        .bind::<ZwpTextInputManagerV3, Ui, GlobalData>(&qh, 1..=1, GlobalData)
        .ok();
    let surface = compositor.create_surface(&qh);
    let fractional_scale = fractional_manager
        .as_ref()
        .map(|manager| manager.get_fractional_scale(&surface, &qh, ()));
    let text_input: Option<ZwpTextInputV3> = None;
    let layer = layer_shell.create_layer_surface(
        &qh,
        surface,
        Layer::Overlay,
        Some(config.namespace.clone()),
        output.as_ref(),
    );
    layer.set_anchor(match config.window.position {
        Position::Center => Anchor::empty(),
        Position::Top => Anchor::TOP,
        Position::Bottom => Anchor::BOTTOM,
    });
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    layer.set_exclusive_zone(0);
    layer.set_size(width, height);
    if config.window.position != Position::Center {
        layer.set_margin(
            config.window.margin_y,
            config.window.margin_x,
            config.window.margin_y,
            config.window.margin_x,
        );
    }
    layer.commit();

    let mut event_loop: EventLoop<Ui> = EventLoop::try_new()?;
    let loop_handle = event_loop.handle();
    let signal = event_loop.get_signal();
    let (thumb_tx, thumb_channel) = calloop::channel::channel::<Rendered>();
    let (paste_tx, paste_channel) = calloop::channel::channel::<String>();
    let (suggest_tx, suggest_rx) = calloop::channel::channel::<crate::suggestions::Response>();
    let data_device_manager = DataDeviceManagerState::bind(&globals, &qh).ok();

    let prompt_only = options.prompt_only.is_some();
    let usage = if dmenu_items.is_none() && !prompt_only {
        Usage::load()
    } else {
        Usage::default()
    };
    let wallpaper_state = if mode == Mode::Wallpapers {
        WallpaperState::load()
    } else {
        WallpaperState::default()
    };
    let current_wallpaper = if mode == Mode::Wallpapers {
        let stored = wallpaper_state.path.as_ref().map(std::path::PathBuf::from);
        stored.or_else(|| {
            backend::current(&config.wallpaper)
                .into_iter()
                .next()
                .map(|(_, path)| path)
        })
    } else {
        None
    };
    let text = TextRenderer::new(
        config.font_families.clone(),
        config.use_bold,
        config.performance.font_file.as_deref(),
    );
    let icons = IconResolver::with_limits(
        &config.icon_theme,
        config.performance.icon_cache_bytes,
        config.performance.icon_cache_entries,
    );
    let mut suggestion_settings = config.suggestions;
    suggestion_settings.enabled &= options.suggest_engine.as_deref().is_some_and(|engine| {
        crate::web_search::supports_suggestions(&config.search_engines, engine)
    });
    if bench {
        eprintln!(
            "  text+icons: {:.1} ms",
            phase.elapsed().as_secs_f64() * 1000.0
        );
        phase = Instant::now();
    }
    let thumbs = Thumbnailer::new(thumb_tx);
    let pool = SlotPool::new((width * height * 4) as usize, &shm)
        .map_err(|err| anyhow::anyhow!("cannot create shm pool: {err}"))?;

    let pins = match (
        &options.pin_namespace,
        options.pin_id_nth,
        dmenu_items.as_deref(),
    ) {
        (Some(namespace), Some(field), Some(rows)) => {
            match crate::pins::Pins::open(namespace, field, options.nth_delimiter, rows) {
                Ok(pins) => Some(Box::new(pins)),
                Err(err) => {
                    tracing::warn!("cannot load selector pins: {err}");
                    None
                }
            }
        }
        _ => None,
    };
    let selected_output = options.output.clone();
    let mut ui = Ui {
        qh: qh.clone(),
        loop_handle: loop_handle.clone(),
        signal,
        config,
        options,
        mode,
        dmenu: dmenu_items,
        pins,
        prompt_only,
        suggest_state: crate::suggestions::State::configured(suggestion_settings),
        suggest_timer: None,
        suggest_tx,
        apps,
        images,
        hits: Vec::new(),
        previous_app_query: None,
        query: String::new(),
        cursor: 0,
        query_selected_all: false,
        undo_query: None,
        marked_rows: std::collections::BTreeSet::new(),
        selection: 0,
        scroll: 0,
        usage,
        wallpaper_state,
        selected_output,
        current_wallpaper,
        message: None,
        started,
        registry,
        compositor,
        fractional_manager,
        fractional_scale,
        text_input_manager,
        text_input,
        preedit: String::new(),
        ime_cursor: None,
        last_ime: None,
        ime_enabled: false,
        shm,
        pool: Some(pool),
        frame_pending: false,
        repaint_pending: None,
        layout_gen: 0,
        render_slots: Vec::new(),
        render_size: None,
        last_painted_selection: None,
        paint_selection_position: 0.0,
        layer,
        seats,
        outputs,
        activation,
        data_device_manager,
        data_device: None,
        paste_tx,
        keyboard: None,
        pointer: None,
        seat: None,
        width,
        height,
        scale: 1,
        configured: false,
        exit: None,
        modifiers: Modifiers::default(),
        key_serial: 0,
        pending_launch: None,
        bench_done: false,
        fade_started: false,
        fade_start: None,
        opacity: 1.0,
        closing: false,
        pending_exit: None,
        selection_anim: None,
        theme_details: false,
        last_resize: None,
        last_click: None,
        text,
        icons,
        thumbs,
        thumb_map: HashMap::new(),
        thumb_pending: HashSet::new(),
        thumb_failed: HashSet::new(),
        thumb_generation: 1,
        preview_pixmap: None,
        preview_for: None,
        preview_pending: None,
        image_dims: HashMap::new(),
        cursor_surface: None,
        cursor_buffer: None,
        cursor_theme: None,
    };

    // SCTK registers existing seats in SeatState::new without new_seat callbacks.
    // Bind clipboard and text input explicitly before the first event dispatch.
    if let Some(seat) = ui.seats.seats().next() {
        if let Some(manager) = &ui.data_device_manager {
            ui.data_device = Some(manager.get_data_device(&ui.qh, &seat));
        }
        if let Some(manager) = &ui.text_input_manager {
            ui.text_input = Some(manager.get_text_input(&seat, &ui.qh, ()));
        }
        ui.seat = Some(seat);
    }

    if let Some(search) = ui.options.search.clone() {
        ui.query = search;
        ui.cursor = ui.query.len();
    }
    ui.refresh();
    ui.select_current();
    if let Some(index) = ui.options.select_index
        && index < ui.hits.len()
    {
        ui.selection = index;
        ui.ensure_visible();
    }
    if bench {
        eprintln!("  state: {:.1} ms", phase.elapsed().as_secs_f64() * 1000.0);
    }
    if let Some(select) = ui.options.select.clone()
        && let Some(position) = ui
            .hits
            .iter()
            .position(|hit| ui.hit_title(hit).contains(&select))
    {
        ui.selection = position;
        ui.ensure_visible();
    }

    loop_handle
        .insert_source(thumb_channel, |event, _, ui: &mut Ui| {
            if let ChannelEvent::Msg(rendered) = event {
                ui.on_thumb(rendered);
            }
        })
        .map_err(|err| anyhow::anyhow!("cannot insert thumbnail channel: {err}"))?;
    loop_handle
        .insert_source(paste_channel, |event, _, ui: &mut Ui| {
            if let ChannelEvent::Msg(text) = event {
                ui.insert_pasted(text);
            }
        })
        .map_err(|err| anyhow::anyhow!("cannot insert thumbnail channel: {err}"))?;
    if ui.options.suggest_engine.is_some() {
        loop_handle
            .insert_source(suggest_rx, |event, _, ui: &mut Ui| {
                if let ChannelEvent::Msg(response) = event {
                    let current = ui.suggest_state.complete(response);
                    if current && !ui.closing && ui.exit.is_none() {
                        // Retain any explicitly highlighted suggestion if it still exists.
                        let selected = if ui.selection > 0 {
                            ui.dmenu.as_ref().and_then(|r| r.get(ui.selection)).cloned()
                        } else {
                            None
                        };
                        ui.install_suggestions();
                        if let Some(value) = selected
                            && let Some(index) = ui
                                .dmenu
                                .as_ref()
                                .and_then(|r| r.iter().position(|v| v == &value))
                        {
                            ui.selection = index;
                            ui.ensure_visible();
                        }
                        ui.redraw();
                    }
                    ui.schedule_suggestions();
                }
            })
            .map_err(|err| anyhow::anyhow!("cannot insert suggestions channel: {err}"))?;
    }
    WaylandSource::new(conn, queue)
        .insert(loop_handle)
        .map_err(|err| anyhow::anyhow!("cannot insert Wayland source: {err}"))?;

    event_loop.run(None, &mut ui, |_| {})?;
    Ok(ui.exit.unwrap_or(0))
}

impl Ui {
    fn desired_size(&self) -> (u32, u32) {
        let item_count = self
            .dmenu
            .as_ref()
            .map(|items| items.len())
            .unwrap_or(self.apps.len());
        size_for(
            &self.config,
            &self.options,
            self.mode,
            item_count,
            self.images.len(),
        )
    }

    fn kind(&self) -> LayoutKind {
        match self.mode {
            Mode::Apps => LayoutKind::List,
            Mode::Wallpapers => LayoutKind::Grid,
        }
    }

    fn geometry(&self) -> Geometry {
        let scale = self.scale.max(1) as f32;
        let metrics = Metrics {
            width: (self.width as f32 * scale).max(1.0),
            height: (self.height as f32 * scale).max(1.0),
            padding: self.config.window.padding as f32 * scale,
            border: self.config.window.border_width * scale,
            font_size: self.config.font_size * scale,
            icon_size: self.config.window.icon_size * scale,
            grid_size: self.config.wallpaper.grid_size * scale,
            grid_label: if self.config.wallpaper.label {
                let label_size = if self.config.wallpaper.label_size > 0.0 {
                    self.config.wallpaper.label_size
                } else {
                    self.config.font_size * 0.85
                };
                (label_size * 1.4 + 4.0) * scale
            } else {
                0.0
            },
            configured_columns: self.config.wallpaper.columns,
            gap: self.config.window.gap * scale,
            grid_gap: self.config.wallpaper.gap * scale,
            row_height: self.config.window.row_height * scale,
            preview_width: if self.config.wallpaper.preview {
                self.config.wallpaper.preview_width * scale
            } else {
                0.0
            },
        };
        match self.kind() {
            LayoutKind::List => {
                let mut g = Geometry::list(&metrics);
                if self.theme_picker() || self.bookmark_picker() {
                    let hint = 23.0 * scale;
                    g.content.y += hint;
                    g.content.h = (g.content.h - hint).max(1.0);
                    let gap = 12.0 * scale;
                    let pane = g.content.w * 0.41;
                    g.content.w -= pane + gap;
                    g.cell_width = g.content.w;
                    g.preview = Some(Rect {
                        x: g.content.x + g.content.w + gap,
                        y: g.content.y,
                        w: pane,
                        h: g.content.h,
                    });
                    g.grid_area = g.content;
                }
                if self.options.desktop && self.options.mesg.is_some() {
                    let hint = 23.0 * scale;
                    g.content.y += hint;
                    g.content.h = (g.content.h - hint).max(1.0);
                    g.grid_area = g.content;
                }
                if self.desktop_app_preview() {
                    let rows = self.hits.len() as f32 * g.row_height;
                    let available = g.content.h - rows - 8.0 * scale;
                    if available >= 48.0 * scale {
                        g.preview = Some(Rect {
                            x: g.content.x,
                            y: g.content.y + rows + 8.0 * scale,
                            w: g.content.w,
                            h: available,
                        });
                        g.content.h = rows;
                    }
                }
                g
            }
            LayoutKind::Grid => Geometry::grid(&metrics),
        }
    }

    fn desktop_app_preview(&self) -> bool {
        self.options.desktop
            && self.dmenu.is_none()
            && !self.prompt_only
            && self.mode == Mode::Apps
            && !self.query.is_empty()
            && (1..=3).contains(&self.hits.len())
    }
    fn paint_desktop_app_preview(&mut self, canvas: &mut Canvas, g: &Geometry, scale: f32) {
        let Some(pane) = g.preview else {
            return;
        };
        let Some(app) = self
            .hits
            .get(self.selection)
            .and_then(|hit| self.apps.get(hit.index))
        else {
            return;
        };
        let size = (pane.w.min(pane.h).min(144.0 * scale) - 8.0 * scale).max(1.0) as u32;
        let x = pane.x + (pane.w - size as f32) / 2.0;
        let y = pane.y + (pane.h - size as f32) / 2.0;
        if let Some(pixmap) = app
            .icon
            .as_deref()
            .and_then(|icon| self.icons.load(icon, size))
        {
            canvas.blit(&pixmap, x as i32, y as i32);
        } else {
            draw_monogram(&mut self.text, canvas, x, y, size as f32, &app.name, scale);
        }
    }

    fn theme_picker(&self) -> bool {
        self.config.namespace == "foto-theme-picker" && self.dmenu.is_some()
    }

    fn bookmark_picker(&self) -> bool {
        self.config.namespace == "foto-bookmark-picker" && self.dmenu.is_some()
    }

    fn paint_bookmark_preview(&mut self, canvas: &mut Canvas, g: &Geometry, scale: f32) {
        let Some(pane) = g.preview else {
            return;
        };
        let Some(hit) = self.hits.get(self.selection) else {
            return;
        };
        let Some(line) = self.dmenu.as_ref().and_then(|items| items.get(hit.index)) else {
            return;
        };
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 4 {
            return;
        }
        let c = self.config.colors.clone();
        let font = self.config.font_size * scale;
        let x = pane.x + 4.0 * scale;
        let w = pane.w - 8.0 * scale;
        let size = (120.0 * scale).min(w).max(1.0) as u32;
        let y = pane.y + 10.0 * scale;
        canvas.fill_rect(
            pane.x - 6.0 * scale,
            pane.y,
            scale,
            pane.h,
            rgba(c.selection),
        );
        if let Some(icon) = self
            .icons
            .load(fields[3], size)
            .or_else(|| self.icons.load("web-browser", size))
        {
            canvas.blit(&icon, (x + (w - size as f32) / 2.0) as i32, y as i32);
        }
        let mut ty = y + size as f32 + 16.0 * scale;
        let mut line = String::new();
        for word in fields[0].split_whitespace() {
            let next = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{} {}", line, word)
            };
            if !line.is_empty() && self.text.measure(&next, font) > w {
                self.text
                    .draw(canvas, &line, x, ty, font, rgba(c.accent), w);
                ty += font * 1.45;
                line = word.to_owned();
            } else {
                line = next;
            }
            if ty + font * 3.0 > pane.y + pane.h {
                break;
            }
        }
        if !line.is_empty() {
            self.text
                .draw(canvas, &line, x, ty, font, rgba(c.accent), w);
            ty += font * 1.8;
        }
        self.text
            .draw(canvas, fields[2], x, ty, font * 0.85, rgba(c.text), w);
    }

    fn toggle_pin(&mut self) {
        let Some(index) = self.hits.get(self.selection).map(|hit| hit.index) else {
            return;
        };
        let (Some(pins), Some(rows)) = (&mut self.pins, &self.dmenu) else {
            return;
        };
        if let Err(err) = pins.toggle(rows, index) {
            tracing::warn!("cannot toggle selector pin: {err}");
            return;
        }
        self.refresh();
        if let Some(position) = self.hits.iter().position(|hit| hit.index == index) {
            self.selection = position;
            self.ensure_visible();
        }
        self.redraw();
    }

    fn theme_command(&mut self, action: &str) {
        if action == "sync" {
            println!("sync");
            self.quit(0);
            return;
        }
        let Some(hit) = self.hits.get(self.selection) else {
            return;
        };
        let Some(line) = self.dmenu.as_ref().and_then(|items| items.get(hit.index)) else {
            return;
        };
        println!("{}\t{}", action, self.options.dmenu_accept(line));
        self.quit(0);
    }

    fn paint_theme_preview(&mut self, canvas: &mut Canvas, g: &Geometry, scale: f32) {
        let Some(pane) = g.preview else {
            return;
        };
        let Some(hit) = self.hits.get(self.selection) else {
            return;
        };
        let Some(line) = self.dmenu.as_ref().and_then(|items| items.get(hit.index)) else {
            return;
        };
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 7 {
            return;
        }
        let c = self.config.colors.clone();
        let font = self.config.font_size * scale;
        let x = pane.x + 4.0 * scale;
        let w = pane.w - 8.0 * scale;
        let mut y = pane.y + 4.0 * scale;
        canvas.fill_rect(
            pane.x - 6.0 * scale,
            pane.y,
            scale,
            pane.h,
            rgba(c.selection),
        );
        self.text
            .draw(canvas, fields[0], x, y, font * 1.1, rgba(c.accent), w);
        y += font * 1.9;
        self.text
            .draw(canvas, fields[2], x, y, font * 0.85, rgba(c.text), w);
        y += font * 1.8;
        let draw_palette = |canvas: &mut Canvas, values: &str, y: f32| {
            let sw = ((w - 7.0 * 4.0 * scale) / 8.0).min(19.0 * scale);
            for (i, hex) in values.split(',').take(16).enumerate() {
                if hex.len() == 7
                    && hex.starts_with('#')
                    && hex[1..].bytes().all(|b| b.is_ascii_hexdigit())
                    && let Ok(color) = ConfigColor::parse(hex)
                {
                    canvas.fill_round_rect(
                        x + (i % 8) as f32 * (sw + 4.0 * scale),
                        y + (i / 8) as f32 * (sw + 5.0 * scale),
                        sw,
                        sw,
                        sw / 2.0,
                        rgba(color),
                    );
                }
            }
        };
        draw_palette(canvas, fields[3], y);
        y += 32.0 * scale;
        canvas.fill_rect(x, y, w, scale, rgba(c.selection));
        y += 10.0 * scale;
        for text in [
            format!("Source: {}", fields[4]),
            format!("Author: {}", fields[5]),
        ] {
            self.text
                .draw(canvas, &text, x, y, font * 0.9, rgba(c.text), w);
            y += font * 1.55;
        }
        if self.theme_details {
            let mut details = fields[6].split(';');
            if let Some(palette) = details.next() {
                draw_palette(canvas, palette, y + 6.0 * scale);
                y += 57.0 * scale;
            }
            for row in details.take(4) {
                if y + font * 1.3 > pane.y + pane.h {
                    break;
                }
                self.text
                    .draw(canvas, row, x, y, font * 0.82, rgba(c.text), w);
                y += font * 1.4;
            }
        }
    }

    fn engine_list_visible(&self) -> bool {
        self.options.web_engine_picker && self.query.trim().is_empty()
    }

    fn install_suggestions(&mut self) {
        let mut rows = Vec::new();
        if self.engine_list_visible() {
            rows = crate::web_search::engine_labels(&self.config.search_engines);
        } else if !self.query.trim().is_empty() {
            rows.push(self.query.clone());
            rows.extend(
                self.suggest_state
                    .rows
                    .iter()
                    .filter(|s| s.as_str() != self.query)
                    .cloned(),
            );
        }
        self.hits = (0..rows.len())
            .map(|index| Hit {
                index,
                score: 0,
                ranges: Vec::new(),
            })
            .collect();
        self.dmenu = Some(rows);
        self.selection = 0;
        self.scroll = 0;
        self.selection_anim = None;
        self.apply_auto_height();
    }

    fn schedule_suggestions(&mut self) {
        if !self.suggest_state.can_request() || self.closing || self.exit.is_some() {
            if let Some((token, _)) = self.suggest_timer.take() {
                self.loop_handle.remove(token);
            }
            return;
        }
        let Some(engine) = self.options.suggest_engine.clone() else {
            return;
        };
        let deadline = self.suggest_state.deadline();
        if let Some((token, existing)) = self.suggest_timer {
            if existing <= deadline {
                // The earlier wakeup can re-check the latest quiet deadline.
                return;
            }
            // A shorter cadence or released request slot must not inherit
            // the earlier generation's longer congestion deadline.
            self.loop_handle.remove(token);
            self.suggest_timer = None;
        }
        let handle = self.loop_handle.clone();
        if let Ok(token) =
            handle.insert_source(Timer::from_deadline(deadline), move |_, _, ui: &mut Ui| {
                if !ui.closing && ui.exit.is_none() && ui.suggest_state.can_request() {
                    let now = Instant::now();
                    let deadline = ui.suggest_state.deadline();
                    if deadline > now {
                        if let Some((_, existing)) = ui.suggest_timer.as_mut() {
                            *existing = deadline;
                        }
                        return TimeoutAction::ToInstant(deadline);
                    }
                    if let Some((generation, query)) = ui.suggest_state.begin_due(now) {
                        ui.redraw();
                        let tx = ui.suggest_tx.clone();
                        let engine = engine.clone();
                        let custom = ui
                            .config
                            .search_engines
                            .engines
                            .iter()
                            .find(|e| e.key == engine)
                            .and_then(|e| e.suggest_url.clone());
                        std::thread::spawn(move || {
                            let start = Instant::now();
                            let rows =
                                crate::suggestions::fetch(&engine, &query, custom.as_deref());
                            let _ = tx.send(crate::suggestions::Response {
                                generation,
                                query,
                                rows,
                                elapsed: start.elapsed(),
                            });
                        });
                    }
                }
                ui.suggest_timer = None;
                TimeoutAction::Drop
            })
        {
            self.suggest_timer = Some((token, deadline));
        }
    }

    fn refresh(&mut self) {
        if self.options.suggest_engine.is_some() {
            self.suggest_state.edit(&self.query, Instant::now());
            self.schedule_suggestions();
            self.install_suggestions();
            return;
        }
        let query = Query::new(&self.query, &self.config.search);
        let app_search = self.mode == Mode::Apps && self.dmenu.is_none();
        let narrow = self.config.performance.incremental_search
            && app_search
            && self
                .previous_app_query
                .as_deref()
                .is_some_and(|old| search::can_narrow(old, &self.query, query.mode));
        let hits = match self.mode {
            Mode::Apps => {
                if let Some(items) = &self.dmenu {
                    let mut hits: Vec<Hit> = items
                        .iter()
                        .enumerate()
                        .filter_map(|(index, line)| {
                            let mut hit = if self.theme_picker() || self.bookmark_picker() {
                                let title = self.options.dmenu_display(line);
                                let meta = line.split('\t').nth(2).unwrap_or("");
                                if let Some(mut h) = search::score_image(&query, title) {
                                    if !query.is_empty() {
                                        h.score += 10000;
                                    }
                                    h
                                } else {
                                    let mut h = search::score_image(&query, meta)?;
                                    h.ranges.clear();
                                    h
                                }
                            } else {
                                search::score_image(&query, self.options.dmenu_match(line))?
                            };
                            hit.index = index;
                            if self.options.dmenu_match(line) != self.options.dmenu_display(line) {
                                hit.ranges.clear();
                            }
                            Some(hit)
                        })
                        .collect();
                    if !self.options.no_sort {
                        hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
                    }
                    hits
                } else {
                    if narrow {
                        let mut hits = std::mem::take(&mut self.hits);
                        search::rerank_apps(&self.apps, &query, &self.usage, &mut hits);
                        hits
                    } else {
                        search::rank_apps(&self.apps, &query, &self.usage)
                    }
                }
            }
            Mode::Wallpapers => {
                let images = &self.images;
                let mut hits: Vec<Hit> = images
                    .iter()
                    .enumerate()
                    .filter_map(|(index, image)| {
                        let mut hit = search::score_image(&query, &image.name)?;
                        hit.index = index;
                        Some(hit)
                    })
                    .collect();
                hits.sort_by(|a, b| {
                    b.score
                        .cmp(&a.score)
                        .then_with(|| images[a.index].name.cmp(&images[b.index].name))
                });
                hits
            }
        };
        self.previous_app_query = app_search.then(|| self.query.clone());
        self.hits = hits;
        if let Some(pins) = &self.pins {
            pins.prioritize(&mut self.hits);
        }
        self.selection_anim = None;
        if self.theme_picker() || self.bookmark_picker() || self.options.desktop {
            self.selection = 0;
            self.scroll = 0;
        }
        if self.options.auto_select
            && !self.options.no_mouse
            && !self.options.multi_select
            && self.hits.len() == 1
        {
            self.selection = 0;
        }
        if self.hits.is_empty() {
            self.selection = 0;
            self.scroll = 0;
        } else if self.selection >= self.hits.len() {
            self.selection = self.hits.len() - 1;
        }
        self.ensure_visible();
        self.apply_auto_height();
    }

    fn apply_auto_height(&mut self) {
        if !self.configured || !self.config.window.auto_height {
            return;
        }
        // Resize only on the picker/query transition, not for every result.
        let count = if self.options.web_engine_picker {
            if self.engine_list_visible() {
                crate::web_search::engine_count(&self.config.search_engines)
            } else {
                6
            }
        } else {
            self.hits.len()
        };
        let (width, height) = size_for(&self.config, &self.options, self.mode, count, count);
        let request = (width, height);
        if height != self.height && self.last_resize != Some(request) {
            self.last_resize = Some(request);
            self.width = width;
            self.height = height;
            self.layer.set_size(width, height);
            self.layer.commit();
        }
    }

    fn ensure_visible(&mut self) {
        if self.hits.is_empty() || self.width == 0 || self.height == 0 {
            return;
        }
        let geometry = self.geometry();
        if self.kind() == LayoutKind::Grid {
            let columns = geometry.columns.max(1);
            let visible = geometry.visible_cells().max(1);
            if self.selection < self.scroll {
                self.scroll = (self.selection / columns) * columns;
            } else if self.selection >= self.scroll + visible {
                let row = self.selection / columns;
                let visible_rows = geometry.visible_rows().max(1);
                self.scroll = row.saturating_sub(visible_rows - 1) * columns;
            }
            self.scroll = (self.scroll / columns) * columns;
        } else {
            let visible = geometry.visible_rows().max(1);
            if self.selection < self.scroll {
                self.scroll = self.selection;
            } else if self.selection >= self.scroll + visible {
                self.scroll = self.selection + 1 - visible;
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.hits.is_empty() {
            return;
        }
        let previous = self.selection;
        let previous_scroll = self.scroll;
        let next = (self.selection as isize + delta).clamp(0, self.hits.len() as isize - 1);
        if previous == next as usize {
            return;
        }
        self.selection = next as usize;
        self.ensure_visible();
        if previous_scroll == self.scroll {
            self.animate_selection(previous as f32, self.selection as f32);
        } else {
            // A changed viewport already moves every row; never animate across it.
            self.selection_anim = None;
        }
        if previous_scroll == self.scroll && self.partial_list_eligible() {
            self.request_repaint(RepaintScope::SelectionOnly {
                previous,
                current: self.selection,
            });
        } else {
            self.redraw();
        }
    }

    fn animate_selection(&mut self, from: f32, to: f32) {
        if !self.config.window.animations
            || self.config.window.animation_duration_ms == 0
            || self.options.suggest_engine.is_some()
            || self.kind() != LayoutKind::List
            || self.hits.is_empty()
            || self.options.bench_startup
        {
            return;
        }
        let now = Instant::now();
        // Retarget the in-progress slide rather than snapping to the previous
        // logical row. The compositor callback advances it at output cadence.
        let from = self.selection_anim.map_or(from, |animation| {
            selection_position(animation, now, self.config.window.animation_duration_ms)
        });
        self.selection_anim = Some((from, to, now));
    }

    fn remember_edit(&mut self) {
        if self.managed_query_editing() {
            self.undo_query = Some((self.query.clone(), self.cursor));
        }
    }

    fn erase_selected_query(&mut self) -> bool {
        if !self.query_selected_all {
            return false;
        }
        self.query_selected_all = false;
        self.query.clear();
        self.cursor = 0;
        self.selection = 0;
        true
    }

    fn insert(&mut self, text: &str) {
        if text.chars().any(char::is_control) {
            return;
        }
        self.remember_edit();
        self.erase_selected_query();
        self.query.insert_str(self.cursor, text);
        self.cursor += text.len();
        self.selection = 0;
        self.ensure_visible();
    }

    fn backspace(&mut self) {
        self.remember_edit();
        if self.erase_selected_query() {
            return;
        }
        if self.cursor == 0 {
            return;
        }
        let previous = self.query[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0);
        self.query.replace_range(previous..self.cursor, "");
        self.cursor = previous;
        self.selection = 0;
    }

    fn delete_forward(&mut self) {
        self.remember_edit();
        if self.erase_selected_query() {
            return;
        }
        if self.cursor >= self.query.len() {
            return;
        }
        let next = self.query[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| self.cursor + index)
            .unwrap_or(self.query.len());
        self.query.replace_range(self.cursor..next, "");
    }

    fn delete_word(&mut self) {
        self.remember_edit();
        if self.erase_selected_query() {
            return;
        }
        let cut = word_left(&self.query, self.cursor);
        self.query.replace_range(cut..self.cursor, "");
        self.cursor = cut;
    }

    fn toggle_mode(&mut self) {
        if self.dmenu.is_some() || self.prompt_only {
            return;
        }
        self.mode = match self.mode {
            Mode::Apps => Mode::Wallpapers,
            Mode::Wallpapers => Mode::Apps,
        };
        if self.mode == Mode::Wallpapers {
            // Images are only scanned when the picker is actually shown. Load
            // them now so pressing Tab from the app launcher does not show an
            // empty grid.
            self.images = crate::catalog::scan(
                &self.config.wallpaper.dir,
                self.config.wallpaper.recursive,
                &self.config.wallpaper.extensions,
            );
            if self.current_wallpaper.is_none() {
                let stored = WallpaperState::load().path.map(std::path::PathBuf::from);
                self.current_wallpaper = stored.or_else(|| {
                    backend::current(&self.config.wallpaper)
                        .into_iter()
                        .next()
                        .map(|(_, path)| path)
                });
            }
        }
        self.query.clear();
        self.cursor = 0;
        self.selection = 0;
        self.scroll = 0;
        self.thumb_map.clear();
        self.thumb_pending.clear();
        self.thumb_failed.clear();
        self.preview_pixmap = None;
        self.preview_for = None;
        self.preview_pending = None;
        self.thumb_generation = self.thumb_generation.wrapping_add(1);
        self.message = match self.mode {
            Mode::Wallpapers if self.images.is_empty() => Some(format!(
                "No images in {}",
                self.config.wallpaper.dir.display()
            )),
            _ => None,
        };
        let (width, height) = self.desired_size();
        self.width = width;
        self.height = height;
        self.layer.set_size(width, height);
        self.layer.commit();
        self.refresh();
        self.select_current();
    }

    fn hit_title(&self, hit: &Hit) -> String {
        match self.mode {
            Mode::Apps => {
                if let Some(items) = &self.dmenu {
                    self.options
                        .dmenu_display(items.get(hit.index).map(String::as_str).unwrap_or(""))
                        .to_string()
                } else {
                    self.apps
                        .get(hit.index)
                        .map(|app| app.name.clone())
                        .unwrap_or_default()
                }
            }
            Mode::Wallpapers => self
                .images
                .get(hit.index)
                .map(|image| image.name.clone())
                .unwrap_or_default(),
        }
    }

    fn selector_output(&mut self, code: i32) {
        // This path emits data only. Existing callers own all side effects.
        if self.prompt_only {
            println!("{}", self.query);
            self.quit(code);
            return;
        }
        let Some(items) = &self.dmenu else {
            return;
        };
        if self.options.multi_select && !self.marked_rows.is_empty() {
            for index in &self.marked_rows {
                if let Some(line) = items.get(*index)
                    && let Some(output) =
                        crate::cli::dmenu_output(&self.options, Some(line), *index, &self.query)
                {
                    println!("{output}");
                }
            }
            self.quit(code);
            return;
        }
        let index = self.hits.get(self.selection).map(|h| h.index);
        if let Some(output) = crate::cli::dmenu_output(
            &self.options,
            index.and_then(|i| items.get(i)).map(String::as_str),
            index.unwrap_or(0),
            &self.query,
        ) {
            println!("{output}");
            self.quit(code);
        }
    }

    fn activate(&mut self) {
        if self.options.multi_select {
            self.selector_output(0);
            return;
        }
        if self.theme_picker() {
            self.theme_command("apply");
            return;
        }
        if self.engine_list_visible() {
            if let Some(label) = self
                .hits
                .get(self.selection)
                .and_then(|hit| self.dmenu.as_ref()?.get(hit.index))
            {
                println!("{label}");
                self.quit(crate::web_search::ENGINE_SELECTED);
            }
            return;
        }
        if self.prompt_only {
            let value = if self.options.suggest_engine.is_some() {
                self.hits
                    .get(self.selection)
                    .and_then(|h| self.dmenu.as_ref()?.get(h.index))
                    .unwrap_or(&self.query)
            } else {
                &self.query
            };
            println!("{value}");
            self.quit(0);
            return;
        }
        let hit = self.hits.get(self.selection).cloned();
        let Some(hit) = hit else {
            if self.dmenu.is_some()
                && let Some(output) =
                    crate::cli::dmenu_output(&self.options, None, self.selection, &self.query)
            {
                // fuzzel-compatible dmenu behavior: an unmatched query is a custom entry.
                if self.options.native_bookmarks {
                    println!("{}", crate::bookmarks::url_for(&output));
                } else {
                    println!("{output}");
                }
                self.quit(0);
            }
            return;
        };
        match self.mode {
            Mode::Apps => {
                if let Some(items) = &self.dmenu {
                    if let Some(line) = items.get(hit.index)
                        && let Some(output) = crate::cli::dmenu_output(
                            &self.options,
                            Some(line),
                            hit.index,
                            &self.query,
                        )
                    {
                        if self.options.native_bookmarks {
                            println!("{}", crate::bookmarks::url_for(&output));
                        } else {
                            println!("{output}");
                        }
                        self.quit(0);
                    }
                    return;
                }
                let Some(app) = self.apps.get(hit.index).cloned() else {
                    return;
                };
                self.usage.record(&app.id);
                let mut argv = app.argv.clone();
                if app.terminal {
                    argv = self.config.terminal_command(&argv);
                }
                self.launch_with_activation(argv);
            }
            Mode::Wallpapers => {
                let Some(image) = self.images.get(hit.index).cloned() else {
                    return;
                };
                match backend::apply(&self.config, &image.path, self.selected_output.as_deref()) {
                    Ok(()) => {
                        self.wallpaper_state.record(
                            &image.path,
                            backend_name(&self.config),
                            self.selected_output.as_deref(),
                        );
                        self.current_wallpaper = Some(image.path.clone());
                        self.message = Some(format!("Wallpaper set: {}", image.name));
                        if self.config.wallpaper.close_after_apply {
                            self.quit(0);
                        } else {
                            self.redraw();
                        }
                    }
                    Err(err) => {
                        self.message = Some(err.to_string());
                        self.redraw();
                    }
                }
            }
        }
    }

    fn launch_with_activation(&mut self, argv: Vec<String>) {
        let can_activate = self.config.apps.activation
            && self.activation.is_some()
            && self.seat.is_some()
            && self.key_serial != 0;
        if !can_activate {
            if self.launch_now(&argv, None) {
                self.quit(0);
            }
            return;
        }

        self.pending_launch = Some(argv);
        let handle = self.loop_handle.clone();
        let timer = Timer::from_duration(Duration::from_millis(200));
        let _ = handle.insert_source(timer, |_, _, ui: &mut Ui| {
            if let Some(argv) = ui.pending_launch.take() {
                let launched = ui.launch_now(&argv, None);
                if launched {
                    ui.quit(0);
                } else {
                    ui.redraw();
                }
            }
            TimeoutAction::Drop
        });

        let request = RequestData {
            app_id: None,
            seat_and_serial: Some((self.seat.clone().unwrap(), self.key_serial)),
            surface: Some(self.layer.wl_surface().clone()),
            udata: (),
        };
        if let Some(activation) = &self.activation {
            activation.request_token::<Self, ()>(&self.qh, request);
        }
    }

    fn launch_now(&mut self, argv: &[String], token: Option<&str>) -> bool {
        let Some(program) = argv.first() else {
            return false;
        };
        let mut command = Command::new(program);
        command.args(&argv[1..]);
        command.stdin(Stdio::null());
        command.stdout(Stdio::null());
        command.stderr(Stdio::null());
        if let Some(token) = token {
            command.env("XDG_ACTIVATION_TOKEN", token);
        }
        unsafe {
            use std::os::unix::process::CommandExt;
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        match command.spawn() {
            Ok(_) => true,
            Err(err) => {
                self.message = Some(format!("cannot launch {program}: {err}"));
                false
            }
        }
    }

    fn quit(&mut self, code: i32) {
        if self.exit.is_some() || self.closing {
            return;
        }
        if self.config.effects.fade
            && self.config.window.animations
            && !self.options.bench_startup
            && self.configured
            && self.opacity > 0.0
        {
            self.closing = true;
            self.pending_exit = Some(code);
            self.fade_start = Some(Instant::now());
            self.schedule_fade();
            return;
        }
        self.finish_quit(code);
    }

    fn finish_quit(&mut self, code: i32) {
        self.exit = Some(code);
        self.signal.stop();
    }

    fn apply_fractional_scale(&mut self, preferred: f64) {
        if !preferred.is_finite() || preferred <= 0.0 {
            return;
        }
        let scale = preferred.ceil().max(1.0) as i32;
        if scale == self.scale {
            return;
        }
        self.scale = scale;
        self.thumb_map.clear();
        self.thumb_pending.clear();
        self.preview_pixmap = None;
        self.preview_for = None;
        self.preview_pending = None;
        self.thumb_generation = self.thumb_generation.wrapping_add(1);
        self.redraw();
    }

    fn start_fade(&mut self) {
        if !self.config.effects.fade
            || !self.config.window.animations
            || self.options.bench_startup
            || self.config.effects.fade_ms == 0
        {
            self.opacity = 1.0;
            return;
        }
        self.opacity = 0.0;
        self.fade_start = Some(Instant::now());
        self.schedule_fade();
    }

    fn schedule_fade(&mut self) {
        let handle = self.loop_handle.clone();
        let timer = Timer::from_duration(Duration::from_millis(16));
        let _ = handle.insert_source(timer, |_, _, ui: &mut Ui| {
            ui.fade_step();
            TimeoutAction::Drop
        });
    }

    fn fade_step(&mut self) {
        let Some(start) = self.fade_start else {
            self.opacity = 1.0;
            return;
        };
        let duration = self.config.effects.fade_ms.max(1) as f32;
        let elapsed = start.elapsed().as_secs_f32() * 1000.0;
        let t = (elapsed / duration).clamp(0.0, 1.0);
        let eased = t * t * (3.0 - 2.0 * t);
        if self.closing {
            self.opacity = 1.0 - eased;
            if t >= 1.0 {
                self.opacity = 0.0;
                self.fade_start = None;
                self.closing = false;
                if let Some(code) = self.pending_exit.take() {
                    self.finish_quit(code);
                }
                return;
            }
        } else {
            self.opacity = eased;
            if t >= 1.0 {
                self.opacity = 1.0;
                self.fade_start = None;
            }
        }
        self.schedule_fade();
        self.redraw();
    }

    fn redraw(&mut self) {
        self.request_repaint(RepaintScope::Full);
    }

    fn request_repaint(&mut self, scope: RepaintScope) {
        if !self.configured || self.exit.is_some() {
            return;
        }
        if scope == RepaintScope::Full {
            self.layout_gen = self.layout_gen.wrapping_add(1);
        }
        self.repaint_pending = Some(self.repaint_pending.map_or(scope, |old| old.merge(scope)));
        self.draw_pending();
    }

    fn partial_list_eligible(&self) -> bool {
        let w = &self.config.window;
        let effects = &self.config.effects;
        self.options.desktop
            && self.dmenu.is_none()
            && self.mode == Mode::Apps
            && self.kind() == LayoutKind::List
            && !self.desktop_app_preview()
            && !self.hits.is_empty()
            && self.opacity == 1.0
            && !effects.gradient
            && !effects.top_highlight
            && !effects.selection_glow
            && w.radius <= 0.0
            && !w.icon_background
            && self.config.colors.background.3 == 255
            && w.padding >= 2
            && self.options.mesg.is_none()
            && self.message.is_none()
            && self.preedit.is_empty()
            && !self.options.multi_select
            && (!w.hide_before_typing || !self.query.is_empty())
    }

    fn draw_pending(&mut self) {
        if !self.configured || self.exit.is_some() || self.frame_pending {
            return;
        }
        let Some(scope) = self.repaint_pending else {
            return;
        };
        let scale = self.scale.max(1) as u32;
        let width = (self.width * scale).max(1);
        let height = (self.height * scale).max(1);
        let Some(mut pool) = self.pool.take() else {
            return;
        };
        let format = if cfg!(target_endian = "little")
            && self.shm.formats().contains(&wl_shm::Format::Abgr8888)
        {
            wl_shm::Format::Abgr8888
        } else {
            wl_shm::Format::Argb8888
        };
        let size = (width, height, format);
        let mut slots = std::mem::take(&mut self.render_slots);
        if self.render_size != Some(size) {
            slots.clear();
            // wl_shm pools can only grow. A suggestion panel changes height
            // between the engine list and query view; replace its old pool
            // instead of retaining resident pages for the larger geometry.
            // SCTK defers destruction of busy buffers until compositor release.
            if self.options.suggest_engine.is_some()
                && let Ok(replacement) =
                    SlotPool::new(width as usize * height as usize * 4, &self.shm)
            {
                pool = replacement;
            }
            self.render_size = Some(size);
        }
        let mut index = slots
            .iter()
            .position(|slot| !slot.buffer.slot().has_active_buffers());
        if index.is_none()
            && slots.len() < 2
            && let Ok((buffer, _)) =
                pool.create_buffer(width as i32, height as i32, (width * 4) as i32, format)
        {
            index = Some(slots.len());
            slots.push(ShmSlot {
                buffer,
                layout_gen: 0,
                previous_selected: None,
            });
        }
        // If a compositor keeps both buffers busy, preserve liveness with a transient full buffer.
        // SCTK owns the release bookkeeping; never borrow an active buffer's mmap.
        let mut transient = None;
        if index.is_none()
            && let Ok((buffer, _)) =
                pool.create_buffer(width as i32, height as i32, (width * 4) as i32, format)
        {
            transient = Some(ShmSlot {
                buffer,
                layout_gen: 0,
                previous_selected: None,
            });
        }
        let partial_eligible = self.partial_list_eligible() && format == wl_shm::Format::Abgr8888;
        // Sample time once for all row bands in this frame. Different samples
        // at a band boundary would produce a visible seam.
        self.paint_selection_position = self.selection_anim.map_or(self.selection as f32, |a| {
            selection_position(a, Instant::now(), self.config.window.animation_duration_ms)
        });
        let current = (self.selection, self.paint_selection_position);
        let result = (|| {
            let slot = match index {
                Some(i) => slots.get_mut(i)?,
                None => transient.as_mut()?,
            };
            // SAFETY invariant (enforced by SCTK's safe API): canvas() returns a unique
            // writable slice only after wl_buffer.release; dimensions match the slot.
            let bytes = slot.buffer.canvas(&mut pool)?;
            let mut canvas = Canvas::from_bytes(bytes, width, height)?;
            let dirty = if partial_eligible && slot.layout_gen == self.layout_gen {
                scope.dirty_range(slot.previous_selected, self.last_painted_selection, current)
            } else {
                None
            };
            let mut damage = [(0, 0); 4];
            let partial = if let Some(rows) = dirty {
                let counter_changed = slot.previous_selected.is_none_or(|old| old.0 != current.0)
                    || self
                        .last_painted_selection
                        .is_none_or(|old| old.0 != current.0);
                self.paint_partial_list(
                    &mut canvas,
                    scale as f32,
                    rows,
                    counter_changed,
                    &mut damage,
                )
            } else {
                false
            };
            if !partial {
                self.paint(&mut canvas, scale as f32);
                canvas.multiply_alpha(self.opacity);
                if format == wl_shm::Format::Argb8888 {
                    canvas.swap_red_blue();
                }
            }
            slot.layout_gen = self.layout_gen;
            slot.previous_selected = partial_eligible.then_some(current);
            let surface = self.layer.wl_surface();
            surface.set_buffer_scale(scale as i32);
            if slot.buffer.attach_to(surface).is_err() {
                return None;
            }
            if partial {
                for (top, bottom) in damage {
                    if bottom > top {
                        surface.damage_buffer(0, top as i32, width as i32, (bottom - top) as i32);
                    }
                }
            } else {
                surface.damage_buffer(0, 0, width as i32, height as i32);
            }
            surface.frame(&self.qh, FrameCallbackData(surface.clone()));
            self.frame_pending = true;
            self.repaint_pending = None;
            self.layer.commit();
            self.last_painted_selection = Some(current);
            Some(())
        })();
        self.pool = Some(pool);
        self.render_slots = slots;
        if result.is_none() {
            tracing::warn!("cannot render or attach buffer");
            return;
        }
        self.sync_ime();
        if self.options.bench_startup && !self.bench_done {
            self.bench_done = true;
            eprintln!(
                "foto: first frame in {:.1} ms",
                self.started.elapsed().as_secs_f64() * 1000.0
            );
            self.quit(0);
        }
    }

    fn paint(&mut self, canvas: &mut Canvas, scale: f32) {
        let width = (self.width as f32 * scale).max(1.0);
        let height = (self.height as f32 * scale).max(1.0);
        let geometry = self.geometry();
        let font = self.config.font_size * scale;
        let colors = self.config.colors.clone();
        let radius = self.config.window.radius * scale;

        if !self.config.effects.gradient && radius <= 0.0 && colors.background.3 == 255 {
            canvas.fill(rgba(colors.background));
        } else if self.config.effects.gradient {
            canvas.clear();
            canvas.fill_round_rect_gradient(
                0.0,
                0.0,
                width,
                height,
                radius,
                rgba(colors.background),
                rgba(colors.background_2),
                self.config.effects.gradient_angle,
            );
        } else {
            canvas.clear();
            canvas.fill_round_rect(0.0, 0.0, width, height, radius, rgba(colors.background));
        }
        let border = self.config.window.border_width * scale;
        if border > 0.0 {
            canvas.stroke_round_rect(
                border / 2.0,
                border / 2.0,
                width - border,
                height - border,
                radius,
                border,
                rgba(colors.border),
            );
        }
        if self.config.effects.top_highlight {
            let inset = radius.max(6.0 * scale);
            canvas.fill_rect(
                inset,
                1.0 * scale,
                (width - inset * 2.0).max(1.0),
                1.0 * scale,
                Rgba(255, 255, 255, 18),
            );
        }

        if self.partial_list_eligible() {
            // Use the same bounded row/header renderer for fresh and reused buffers.
            // This makes the dirty-region invariant independent of glyph bearings.
            if self.paint_banded_list(canvas, &geometry, scale, None, true, &mut [(0, 0); 4]) {
                return;
            }
        }
        self.paint_header(canvas, &geometry, font, scale, &colors);

        if self.theme_picker() {
            let hint = if self.pins.is_some() {
                "Enter Apply  Ctrl+P Pin  Ctrl+I Info  Ctrl+R Sync  Ctrl+D Del"
            } else {
                "Enter Apply   Ctrl+I Info   Ctrl+R Sync   Ctrl+D Delete"
            };
            self.text.draw(
                canvas,
                hint,
                geometry.header.x,
                geometry.header.y + geometry.header.h + 2.0 * scale,
                font * 0.76,
                rgba(colors.text),
                geometry.header.w,
            );
            self.paint_theme_preview(canvas, &geometry, scale);
        } else if self.bookmark_picker() {
            self.text.draw(
                canvas,
                "Enter Open   Arrows / Tab Navigate",
                geometry.header.x,
                geometry.header.y + geometry.header.h + 2.0 * scale,
                font * 0.76,
                rgba(colors.text),
                geometry.header.w,
            );
            self.paint_bookmark_preview(canvas, &geometry, scale);
        } else if self.desktop_app_preview() {
            self.paint_desktop_app_preview(canvas, &geometry, scale);
        }

        if self.hits.is_empty() {
            let message = if self.options.suggest_engine.is_some() {
                "Type to search"
            } else if self.prompt_only {
                "Type your answer and press Enter"
            } else if let Some(items) = &self.dmenu {
                if items.is_empty() {
                    "No entries on stdin"
                } else {
                    "No matches"
                }
            } else if self.mode == Mode::Wallpapers {
                "No images found"
            } else {
                "No matches"
            };
            let message_width = self.text.measure(message, font);
            self.text.draw(
                canvas,
                message,
                geometry.content.x + (geometry.content.w - message_width) / 2.0,
                geometry.content.y + geometry.content.h / 2.0 - font / 2.0,
                font,
                rgba(colors.placeholder),
                geometry.content.w,
            );
            return;
        }

        if self.config.window.hide_before_typing
            && self.query.is_empty()
            && self.dmenu.is_none()
            && !self.prompt_only
        {
            return;
        }

        match self.kind() {
            LayoutKind::List => {
                let visible = geometry.visible_rows().max(1);
                let end = (self.scroll + visible).min(self.hits.len());
                self.paint_selection(canvas, &geometry, scale, &colors);
                for position in self.scroll..end {
                    self.paint_list_row(canvas, &geometry, position, font, scale, &colors);
                }
            }
            LayoutKind::Grid => {
                let columns = geometry.columns.max(1);
                let cell_width = geometry.cell_width;
                let visible_rows = geometry.visible_rows().max(1);
                let start = (self.scroll / columns) * columns;
                let end = (start + columns * visible_rows).min(self.hits.len());
                let thumbnail_size = (self.config.wallpaper.grid_size * scale) as u32;
                if let Some(panel) = geometry.preview {
                    self.prioritize_preview(panel.w as u32);
                }
                for position in start..end {
                    let hit = self.hits[position].clone();
                    let rect = geometry.cell_rect(position, self.scroll);
                    let selected = position == self.selection;
                    let Some(image) = self.images.get(hit.index) else {
                        continue;
                    };
                    if let Some(thumbnail) = self.thumb_map.get(&position) {
                        canvas.blit(thumbnail, rect.x as i32, rect.y as i32);
                    } else {
                        let failed = self.thumb_failed.contains(&position);
                        canvas.fill_round_rect(
                            rect.x,
                            rect.y,
                            cell_width,
                            cell_width,
                            6.0 * scale,
                            if failed {
                                Rgba(70, 40, 44, 255)
                            } else {
                                Rgba(35, 37, 48, 255)
                            },
                        );
                        if !failed && !self.thumb_pending.contains(&position) {
                            self.thumb_pending.insert(position);
                            self.thumbs.request(
                                position,
                                self.thumb_generation,
                                &image.path,
                                thumbnail_size,
                            );
                        }
                    }
                    if selected {
                        if self.config.effects.selection_glow {
                            canvas.stroke_round_rect(
                                rect.x - 1.0 * scale,
                                rect.y - 1.0 * scale,
                                cell_width + 2.0 * scale,
                                cell_width + 2.0 * scale,
                                8.0 * scale,
                                3.0 * scale,
                                Rgba(colors.accent.0, colors.accent.1, colors.accent.2, 55),
                            );
                        }
                        canvas.stroke_round_rect(
                            rect.x - 1.0,
                            rect.y - 1.0,
                            cell_width + 2.0,
                            cell_width + 2.0,
                            7.0 * scale,
                            2.0 * scale,
                            rgba(colors.accent),
                        );
                    }
                    if self.config.wallpaper.current_marker
                        && self.current_wallpaper.as_ref() == Some(&image.path)
                    {
                        canvas.fill_round_rect(
                            rect.x + cell_width - 15.0 * scale,
                            rect.y + 6.0 * scale,
                            9.0 * scale,
                            9.0 * scale,
                            4.5 * scale,
                            rgba(colors.accent),
                        );
                    }
                    if self.config.wallpaper.label {
                        let label_font = if self.config.wallpaper.label_size > 0.0 {
                            self.config.wallpaper.label_size * scale
                        } else {
                            font * 0.85
                        };
                        let label = self.text.fit(&image.name, label_font, cell_width);
                        let label_width = self.text.measure(&label, label_font);
                        self.text.draw(
                            canvas,
                            &label,
                            rect.x + (cell_width - label_width).max(0.0) / 2.0,
                            rect.y + cell_width + 4.0 * scale,
                            label_font,
                            if selected {
                                rgba(colors.selection_text)
                            } else {
                                rgba(colors.text)
                            },
                            cell_width,
                        );
                    }
                }
                if let Some(panel) = geometry.preview {
                    self.draw_preview(canvas, panel, scale);
                }
            }
        }

        if let Some(message) = &self.message {
            self.text.draw(
                canvas,
                message,
                geometry.content.x,
                height - self.config.window.padding as f32 * scale - font * 1.1,
                font * 0.85,
                rgba(colors.message),
                geometry.content.w,
            );
        }
        if let Some(mesg) = &self.options.mesg {
            self.text.draw(
                canvas,
                mesg,
                geometry.content.x,
                if self.options.desktop {
                    geometry.header.y + geometry.header.h + 2.0 * scale
                } else {
                    geometry.content.y + 2.0 * scale
                },
                font * 0.85,
                rgba(colors.message),
                geometry.content.w,
            );
        }
    }

    fn paint_header(
        &mut self,
        canvas: &mut Canvas,
        geometry: &Geometry,
        font: f32,
        scale: f32,
        colors: &Colors,
    ) {
        let prompt = if self.options.web_engine_picker && !self.engine_list_visible() {
            format!(
                "{} ❯ ",
                crate::web_search::engine_name(
                    &self.config.search_engines,
                    self.options.suggest_engine.as_deref().unwrap_or("google")
                )
            )
        } else if self.prompt_only {
            self.options
                .prompt_only
                .clone()
                .unwrap_or_else(|| "> ".to_string())
        } else {
            self.options
                .prompt
                .clone()
                .unwrap_or_else(|| self.config.window.prompt.clone())
        };
        let counter = if self.options.suggest_engine.is_some() && !self.engine_list_visible() {
            if self.suggest_state.in_flight > 0 && self.suggest_state.rows.is_empty() {
                "Searching…".to_owned()
            } else {
                String::new()
            }
        } else if !self.config.window.show_selection_counter {
            String::new()
        } else if self.options.multi_select {
            format!("{} selected", self.marked_rows.len())
        } else if self.hits.is_empty() {
            "0 / 0".to_string()
        } else {
            format!("{} / {}", self.selection.saturating_add(1), self.hits.len())
        };
        let counter_width = self.text.measure(&counter, font * 0.8);
        let text_y = geometry.header.y + (geometry.header.h - font * 1.25).max(0.0) / 2.0;
        let prompt_width = self.text.draw(
            canvas,
            &prompt,
            geometry.header.x,
            text_y,
            font,
            rgba(colors.prompt),
            geometry.header.w,
        );
        let query_x = geometry.header.x + prompt_width;
        let query_width =
            (geometry.header.w - prompt_width - counter_width - 10.0 * scale).max(0.0);
        let display_query = if let Some(mask) = self.options.password {
            mask.to_string().repeat(self.query.chars().count())
        } else {
            self.query.clone()
        };
        let query_end = if self.query.is_empty() {
            let placeholder = self
                .options
                .placeholder
                .clone()
                .unwrap_or_else(|| self.config.window.placeholder.clone());
            self.text.draw(
                canvas,
                &placeholder,
                query_x,
                text_y,
                font,
                rgba(colors.placeholder),
                query_width,
            );
            query_x
        } else {
            if self.query_selected_all {
                let w = self.text.measure(&display_query, font).min(query_width);
                canvas.fill_rect(query_x, text_y, w, font * 1.25, rgba(colors.selection));
            }
            let end = self.text.draw(
                canvas,
                &display_query,
                query_x,
                text_y,
                font,
                rgba(colors.input),
                query_width,
            );
            query_x + end
        };
        let cursor_x = if self.query.is_empty() {
            query_x
        } else {
            let prefix = if let Some(mask) = self.options.password {
                mask.to_string()
                    .repeat(self.query[..self.cursor].chars().count())
            } else {
                self.query[..self.cursor].to_owned()
            };
            (query_x + self.text.measure(&prefix, font)).min(query_end)
        };
        let cursor_height = font * 1.2;
        canvas.fill_rect(
            cursor_x + 1.0,
            text_y,
            (2.0 * scale).max(1.0),
            cursor_height,
            rgba(colors.prompt),
        );
        self.ime_cursor = Some((
            cursor_x as i32,
            text_y as i32,
            (2.0 * scale).max(1.0) as i32,
            cursor_height as i32,
        ));
        if !self.preedit.is_empty() {
            let preedit_x = cursor_x + 3.0 * scale;
            let preedit_width = (query_x + query_width - preedit_x).max(0.0);
            let width = self.text.draw(
                canvas,
                &self.preedit,
                preedit_x,
                text_y,
                font,
                rgba(colors.accent),
                preedit_width,
            );
            canvas.fill_rect(
                preedit_x,
                text_y + font * 1.28,
                width.max(1.0),
                1.5 * scale,
                rgba(colors.accent),
            );
        }
        if !counter.is_empty() {
            self.text.draw(
                canvas,
                &counter,
                geometry.header.x + geometry.header.w - counter_width,
                text_y,
                font * 0.8,
                rgba(colors.counter),
                counter_width,
            );
        }
    }

    fn paint_selection(
        &mut self,
        canvas: &mut Canvas,
        geometry: &Geometry,
        scale: f32,
        colors: &Colors,
    ) {
        let selection_radius = if self.config.window.selection_radius > 0.0 {
            self.config.window.selection_radius * scale
        } else {
            8.0 * scale
        };
        if self.selection < self.hits.len() {
            let index = self.paint_selection_position;
            let y = geometry.content.y + (index - self.scroll as f32) * geometry.row_height + 1.0;
            let x = geometry.content.x;
            let w = geometry.content.w;
            let h = (geometry.row_height - 2.0).max(1.0);
            if self.config.effects.selection_glow {
                let accent = colors.accent;
                canvas.stroke_round_rect(
                    x - 1.0 * scale,
                    y,
                    w + 2.0 * scale,
                    h,
                    selection_radius + 1.0 * scale,
                    1.0 * scale,
                    Rgba(accent.0, accent.1, accent.2, 40),
                );
                canvas.stroke_round_rect(
                    x,
                    y + 0.5 * scale,
                    w,
                    h - 1.0 * scale,
                    selection_radius,
                    1.0 * scale,
                    Rgba(accent.0, accent.1, accent.2, 70),
                );
            }
            canvas.fill_round_rect(x, y, w, h, selection_radius, rgba(colors.selection));
            if self.config.window.selection_bar {
                canvas.fill_round_rect(
                    x + 2.0 * scale,
                    y + 6.0 * scale,
                    3.0 * scale,
                    (h - 12.0 * scale).max(2.0),
                    1.5 * scale,
                    rgba(colors.accent),
                );
            }
        }
    }

    fn paint_list_row(
        &mut self,
        canvas: &mut Canvas,
        geometry: &Geometry,
        position: usize,
        font: f32,
        scale: f32,
        colors: &Colors,
    ) {
        let hit = self.hits[position].clone();
        let rect = geometry.list_row_rect(position, self.scroll);
        let selected = position == self.selection;
        let text_color = if selected {
            rgba(colors.selection_text)
        } else {
            rgba(colors.text)
        };
        let match_color = if selected {
            rgba(colors.selection_match)
        } else {
            rgba(colors.matched)
        };
        let icon_size = self.config.window.icon_size * scale;
        let icon_x = rect.x + 10.0 * scale;
        let icon_y = rect.y + (rect.h - icon_size) / 2.0;
        let title = self.hit_title(&hit);
        let subtitle = self.hit_subtitle(&hit);
        let mut title_x = icon_x + icon_size + 10.0 * scale;
        let mut title_width = rect.x + rect.w - title_x - 8.0 * scale;

        if !self.options.no_icons {
            let icon = if let Some(items) = &self.dmenu {
                if self.bookmark_picker() {
                    items
                        .get(hit.index)
                        .and_then(|line| line.split('\t').nth(3))
                        .and_then(|name| self.icons.load(name, icon_size as u32))
                } else if self.options.desktop {
                    items
                        .get(hit.index)
                        .and_then(|line| line.split_once('\0'))
                        .and_then(|(_, meta)| {
                            let mut fields = meta.split('\x1f');
                            while let Some(key) = fields.next() {
                                let value = fields.next()?;
                                if key == "icon" {
                                    return Some(value);
                                }
                            }
                            None
                        })
                        .and_then(|names| {
                            names
                                .split(',')
                                .find_map(|name| self.icons.load(name, icon_size as u32))
                        })
                } else {
                    None
                }
            } else if self.mode == Mode::Apps {
                self.apps
                    .get(hit.index)
                    .and_then(|app| app.icon.as_deref())
                    .and_then(|name| self.icons.load(name, icon_size as u32))
            } else {
                None
            };
            if let Some(icon) = icon {
                if self.config.window.icon_background {
                    canvas.fill_round_rect(
                        icon_x - 4.0 * scale,
                        icon_y - 4.0 * scale,
                        icon_size + 8.0 * scale,
                        icon_size + 8.0 * scale,
                        6.0 * scale,
                        rgba(colors.icon_tile),
                    );
                }
                canvas.blit(&icon, icon_x as i32, icon_y as i32);
            } else {
                draw_monogram(
                    &mut self.text,
                    canvas,
                    icon_x,
                    icon_y,
                    icon_size,
                    &title,
                    scale,
                );
            }
        } else {
            title_x = rect.x + 10.0 * scale;
            title_width = rect.w - 20.0 * scale;
        }

        if self.options.multi_select {
            let marked = self.marked_rows.contains(&hit.index);
            let check = if marked { "[x] " } else { "[ ] " };
            let w = self.text.draw(
                canvas,
                check,
                title_x,
                rect.y + (rect.h - font * 1.25) / 2.0,
                font,
                rgba(colors.accent),
                title_width,
            );
            title_x += w;
            title_width = (title_width - w).max(0.0);
        }
        if self
            .pins
            .as_ref()
            .is_some_and(|pins| pins.contains(hit.index))
        {
            // Small vector pushpin, independent of fonts and highlight offsets.
            let x = rect.x + rect.w - 14.0 * scale;
            let y = rect.y + (rect.h - 12.0 * scale) / 2.0;
            canvas.fill_rect(x, y, 8.0 * scale, 2.0 * scale, match_color);
            canvas.fill_rect(
                x + 2.0 * scale,
                y + 2.0 * scale,
                4.0 * scale,
                5.0 * scale,
                match_color,
            );
            canvas.fill_rect(
                x + 1.0 * scale,
                y + 7.0 * scale,
                6.0 * scale,
                2.0 * scale,
                match_color,
            );
            canvas.fill_rect(
                x + 3.0 * scale,
                y + 9.0 * scale,
                2.0 * scale,
                3.0 * scale,
                match_color,
            );
            title_width = (title_width - 13.0 * scale).max(0.0);
        }
        let title_y = rect.y + (rect.h - font * 1.25) / 2.0;
        if !subtitle.is_empty() && rect.h > font * 2.0 {
            let main_y = rect.y + 4.0 * scale;
            draw_highlighted(
                &mut self.text,
                canvas,
                &title,
                title_x,
                main_y,
                font,
                text_color,
                match_color,
                &hit.ranges,
                title_width,
            );
            self.text.draw(
                canvas,
                &subtitle,
                title_x,
                main_y + font * 1.1,
                font * 0.8,
                rgba(colors.placeholder),
                title_width,
            );
        } else {
            draw_highlighted(
                &mut self.text,
                canvas,
                &title,
                title_x,
                title_y,
                font,
                text_color,
                match_color,
                &hit.ranges,
                title_width,
            );
        }
    }

    fn paint_partial_list(
        &mut self,
        canvas: &mut Canvas,
        scale: f32,
        rows: (usize, usize),
        counter_changed: bool,
        damage: &mut [(u32, u32); 4],
    ) -> bool {
        let geometry = self.geometry();
        self.paint_banded_list(
            canvas,
            &geometry,
            scale,
            Some(rows),
            counter_changed,
            damage,
        )
    }

    // Header and row paint operations are clipped to disjoint, complete scanline
    // bands. Partial repaint never depends on the contents of another SHM slot.
    fn paint_banded_list(
        &mut self,
        canvas: &mut Canvas,
        geometry: &Geometry,
        scale: f32,
        dirty: Option<(usize, usize)>,
        counter_changed: bool,
        damage: &mut [(u32, u32); 4],
    ) -> bool {
        let border = (self.config.window.border_width * scale).ceil().max(0.0) as u32;
        let bottom = canvas.height.saturating_sub(border);
        let font = self.config.font_size * scale;
        let colors = self.config.colors.clone();
        let width = canvas.width.saturating_sub(border.saturating_mul(2));
        let end = (self.scroll + geometry.visible_rows().max(1)).min(self.hits.len());
        let scroll = self.scroll;
        let boundary = |pos: usize| -> u32 {
            (geometry.content.y + (pos - scroll) as f32 * geometry.row_height)
                .round()
                .clamp(0.0, bottom as f32) as u32
        };
        let first = boundary(self.scroll);
        if width == 0 || first <= border || end <= self.scroll || boundary(end) <= first {
            return false;
        }
        let clear = |band: &mut Canvas, top: u32, bottom: u32| {
            band.fill_rect(
                border as f32,
                top as f32,
                width as f32,
                (bottom - top) as f32,
                rgba(colors.background),
            );
        };
        if repaint_list_header(
            dirty.is_some(),
            self.config.window.show_selection_counter && counter_changed,
        ) {
            let Some(mut header) = canvas.band(border, first) else {
                return false;
            };
            if dirty.is_some() {
                clear(&mut header, border, first);
                damage[0] = (border, first);
            }
            self.paint_header(&mut header, geometry, font, scale, &colors);
        }
        let highlight = self.paint_selection_position;
        let (first_highlight, last_highlight) =
            (highlight.floor() as usize, highlight.ceil() as usize);
        if let Some((lo, hi)) = dirty {
            let lo = lo.max(scroll).min(end);
            let hi = hi.saturating_add(1).max(lo).min(end);
            damage[1] = (boundary(lo), boundary(hi));
        }
        for pos in self.scroll..end {
            if dirty.is_some_and(|(lo, hi)| pos < lo || pos > hi) {
                continue;
            }
            let top = boundary(pos);
            let bottom = boundary(pos + 1);
            let Some(mut band) = canvas.band(top, bottom) else {
                return false;
            };
            if dirty.is_some() {
                clear(&mut band, top, bottom);
            }
            if (first_highlight..=last_highlight).contains(&pos) {
                self.paint_selection(&mut band, geometry, scale, &colors);
            }
            self.paint_list_row(&mut band, geometry, pos, font, scale, &colors);
        }
        true
    }

    fn prioritize_preview(&mut self, size: u32) {
        let Some(hit) = self.hits.get(self.selection).cloned() else {
            return;
        };
        let Some(image) = self.images.get(hit.index) else {
            return;
        };
        if self.preview_for.as_ref() == Some(&image.path)
            || self.preview_pending.as_ref() == Some(&image.path)
        {
            return;
        }
        self.preview_pending = Some(image.path.clone());
        self.thumbs
            .request(usize::MAX, self.thumb_generation, &image.path, size);
    }

    fn draw_preview(&mut self, canvas: &mut Canvas, panel: Rect, scale: f32) {
        let Some(hit) = self.hits.get(self.selection).cloned() else {
            return;
        };
        let Some(image) = self.images.get(hit.index).cloned() else {
            return;
        };
        let font = self.config.font_size * scale;
        let colors = self.config.colors.clone();
        let radius = 10.0 * scale;
        canvas.fill_round_rect(
            panel.x,
            panel.y,
            panel.w,
            panel.h,
            radius,
            rgba(colors.icon_tile),
        );
        canvas.stroke_round_rect(
            panel.x + 0.5,
            panel.y + 0.5,
            panel.w - 1.0,
            panel.h - 1.0,
            radius,
            1.0 * scale,
            Rgba(colors.border.0, colors.border.1, colors.border.2, 80),
        );

        let text_area = 150.0 * scale;
        let image_size = panel
            .w
            .min((panel.h - text_area).max(90.0 * scale))
            .max(1.0);
        let image_x = panel.x + (panel.w - image_size) / 2.0;
        let image_y = panel.y;
        canvas.fill_round_rect(
            image_x,
            image_y,
            image_size,
            image_size,
            6.0 * scale,
            Rgba(0, 0, 0, 60),
        );

        if self.preview_for.as_ref() == Some(&image.path) {
            if let Some(pixmap) = &self.preview_pixmap {
                canvas.blit(pixmap, image_x as i32, image_y as i32);
            }
        } else {
            let label = "Loading preview…";
            let width = self.text.measure(label, font * 0.8);
            self.text.draw(
                canvas,
                label,
                image_x + (image_size - width) / 2.0,
                image_y + image_size / 2.0 - font * 0.5,
                font * 0.8,
                rgba(colors.placeholder),
                image_size,
            );
        }

        if self.current_wallpaper.as_ref() == Some(&image.path) {
            let label = "CURRENT";
            let label_width = self.text.measure(label, font * 0.7);
            let pill_width = label_width + 16.0 * scale;
            let pill_height = font * 1.35;
            canvas.fill_round_rect(
                image_x + 10.0 * scale,
                image_y + 10.0 * scale,
                pill_width,
                pill_height,
                pill_height / 2.0,
                rgba(colors.accent),
            );
            self.text.draw(
                canvas,
                label,
                image_x + 18.0 * scale,
                image_y + 13.0 * scale,
                font * 0.7,
                Rgba(18, 19, 28, 255),
                pill_width,
            );
        }

        let x = panel.x + 14.0 * scale;
        let width = (panel.w - 28.0 * scale).max(10.0);
        let mut y = image_y + image_size + 12.0 * scale;
        self.text.draw(
            canvas,
            &image.name,
            x,
            y,
            font * 0.95,
            rgba(colors.text),
            width,
        );
        y += font * 1.35;
        let extension = image
            .path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("image")
            .to_ascii_uppercase();
        let (image_width, image_height) = *self
            .image_dims
            .entry(image.path.clone())
            .or_insert_with(|| crate::catalog::images::read_dimensions(&image.path));
        let dimensions = if image_width > 0 {
            format!("{} × {}", image_width, image_height)
        } else {
            "unknown".to_string()
        };
        let folder = image
            .path
            .parent()
            .and_then(|parent| parent.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let details = [
            ("Resolution", dimensions),
            ("Format", extension),
            ("Size", human_size(image.bytes)),
            ("Folder", folder),
        ];
        for (label, value) in details {
            if value.is_empty() {
                continue;
            }
            self.text.draw(
                canvas,
                label,
                x,
                y,
                font * 0.76,
                rgba(colors.placeholder),
                width,
            );
            let label_width = self.text.measure(label, font * 0.76);
            self.text.draw(
                canvas,
                &value,
                x + label_width + 10.0 * scale,
                y,
                font * 0.76,
                rgba(colors.text),
                (width - label_width - 10.0 * scale).max(10.0),
            );
            y += font * 1.3;
        }

        let output_label = self.selected_output.as_deref().unwrap_or("all outputs");
        let hint = format!("Enter apply  ·  Output: {output_label} (Alt+O)  ·  Alt+R random");
        self.text.draw(
            canvas,
            &hint,
            x,
            panel.y + panel.h - 18.0 * scale,
            font * 0.72,
            rgba(colors.placeholder),
            width,
        );
    }

    fn enable_ime(&mut self) {
        if self.ime_enabled {
            return;
        }
        if let Some(input) = &self.text_input {
            input.enable();
            input.set_content_type(
                zwp_text_input_v3::ContentHint::None,
                zwp_text_input_v3::ContentPurpose::Normal,
            );
            input.commit();
            self.ime_enabled = true;
            self.last_ime = None;
        }
    }

    fn disable_ime(&mut self) {
        if let Some(input) = &self.text_input {
            input.disable();
            input.commit();
        }
        self.ime_enabled = false;
        self.preedit.clear();
        self.last_ime = None;
        self.redraw();
    }

    fn sync_ime(&mut self) {
        let Some(input) = &self.text_input else {
            return;
        };
        let state = (self.query.clone(), self.cursor);
        if self.last_ime.as_ref() == Some(&state) {
            return;
        }
        self.last_ime = Some(state);
        if let Some((x, y, width, height)) = self.ime_cursor {
            input.set_cursor_rectangle(x, y, width, height);
        }
        let cursor = self.cursor as i32;
        input.set_surrounding_text(self.query.clone(), cursor, cursor);
        input.commit();
    }

    fn ime_commit(&mut self, text: String) {
        self.preedit.clear();
        if text.is_empty() {
            return;
        }
        self.insert(&text);
        self.refresh();
        self.redraw();
    }

    fn ime_delete(&mut self, before: u32, after: u32) {
        let mut start = self.cursor;
        for _ in 0..before {
            start = self.query[..start]
                .char_indices()
                .next_back()
                .map(|(index, _)| index)
                .unwrap_or(0);
        }
        let mut end = self.cursor;
        for _ in 0..after {
            end = self.query[end..]
                .char_indices()
                .nth(1)
                .map(|(index, _)| end + index)
                .unwrap_or(self.query.len());
        }
        self.query.replace_range(start..end, "");
        self.cursor = start;
        self.refresh();
        self.redraw();
    }

    fn cycle_output(&mut self) {
        let mut options: Vec<Option<String>> = vec![None];
        let names: Vec<String> = self
            .outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output).and_then(|info| info.name))
            .collect();
        options.extend(names.into_iter().map(Some));
        let current = options
            .iter()
            .position(|option| option == &self.selected_output)
            .unwrap_or(0);
        let next = (current + 1) % options.len();
        self.selected_output = options[next].clone();
        self.message = Some(match &self.selected_output {
            Some(name) => format!("Wallpaper output: {name}"),
            None => "Wallpaper output: all outputs".to_string(),
        });
        self.redraw();
    }

    fn rescan_images(&mut self) {
        self.images = crate::catalog::scan(
            &self.config.wallpaper.dir,
            self.config.wallpaper.recursive,
            &self.config.wallpaper.extensions,
        );
        self.thumb_map.clear();
        self.thumb_pending.clear();
        self.thumb_failed.clear();
        self.preview_pixmap = None;
        self.preview_for = None;
        self.preview_pending = None;
        self.thumb_generation = self.thumb_generation.wrapping_add(1);
        self.message = None;
    }

    fn request_paste(&mut self) {
        let Some(device) = &self.data_device else {
            self.message = Some("Clipboard is not available on this compositor".into());
            self.redraw();
            return;
        };
        let Some(offer) = device.data().selection_offer() else {
            self.message = Some("Clipboard is empty".into());
            self.redraw();
            return;
        };
        let mime = offer.with_mime_types(|types| {
            for candidate in [
                "text/plain;charset=utf-8",
                "text/plain",
                "UTF8_STRING",
                "STRING",
            ] {
                if types.iter().any(|available| available == candidate) {
                    return Some(candidate.to_string());
                }
            }
            None
        });
        let Some(mime) = mime else {
            self.message = Some("Clipboard has no text".into());
            self.redraw();
            return;
        };
        match offer.receive(mime) {
            Ok(mut pipe) => {
                let sender = self.paste_tx.clone();
                std::thread::spawn(move || {
                    use std::io::Read;
                    let mut text = String::new();
                    if pipe.read_to_string(&mut text).is_ok() {
                        let _ = sender.send(text);
                    }
                });
            }
            Err(err) => {
                self.message = Some(format!("Cannot read clipboard: {err}"));
                self.redraw();
            }
        }
    }

    fn insert_pasted(&mut self, text: String) {
        let cleaned = text.replace(['\r', '\n', '\t'], " ").trim().to_string();
        if cleaned.is_empty() {
            return;
        }
        self.insert(&cleaned);
        self.refresh();
        self.redraw();
    }

    fn select_current(&mut self) {
        if self.mode != Mode::Wallpapers {
            return;
        }
        let Some(current) = &self.current_wallpaper else {
            return;
        };
        let position = self
            .hits
            .iter()
            .position(|hit| self.images.get(hit.index).map(|image| &image.path) == Some(current));
        if let Some(position) = position {
            self.selection = position;
            self.ensure_visible();
        }
    }

    fn hit_subtitle(&self, hit: &Hit) -> String {
        if self.mode == Mode::Apps && self.dmenu.is_none() {
            self.apps
                .get(hit.index)
                .map(|app| app.generic.clone())
                .unwrap_or_default()
        } else {
            String::new()
        }
    }

    fn on_thumb(&mut self, rendered: Rendered) {
        if rendered.generation != self.thumb_generation || self.mode != Mode::Wallpapers {
            return;
        }
        if rendered.index == usize::MAX {
            if self.preview_pending.as_deref() == Some(rendered.path.as_path()) {
                self.preview_pending = None;
                self.preview_pixmap = if rendered.width > 0 {
                    crate::wallpaper::thumbs::rgba_to_pixmap(
                        rendered.width,
                        rendered.height,
                        &rendered.rgba,
                    )
                } else {
                    None
                };
                self.preview_for = Some(rendered.path.clone());
            }
            self.redraw();
            return;
        }
        self.thumb_pending.remove(&rendered.index);
        if rendered.width == 0 {
            self.thumb_failed.insert(rendered.index);
            self.redraw();
            return;
        }
        if let Some(pixmap) = crate::wallpaper::thumbs::rgba_to_pixmap(
            rendered.width,
            rendered.height,
            &rendered.rgba,
        ) {
            self.thumb_map.insert(rendered.index, pixmap);
            self.redraw();
        }
    }

    fn update_cursor(&mut self, serial: u32, conn: &Connection) {
        if self.pointer.is_none() {
            return;
        }
        if self.cursor_surface.is_none() {
            let surface = self.compositor.create_surface(&self.qh);
            surface.commit();
            self.cursor_surface = Some(surface);
        }
        let scale = self.scale.max(1) as u32;
        if self.cursor_theme.is_none() {
            self.cursor_theme =
                CursorTheme::load_or(conn, self.shm.wl_shm().clone(), "Adwaita", 24 * scale).ok();
        }
        if let Some(theme) = self.cursor_theme.as_mut()
            && let Some(cursor) = theme.get_cursor("left_ptr")
            && cursor.image_count() > 0
        {
            let image = &cursor[0];
            let (hotspot_x, hotspot_y) = image.hotspot();
            let buffer: &WlBuffer = image;
            if let Some(surface) = &self.cursor_surface {
                surface.attach(Some(buffer), 0, 0);
                surface.set_buffer_scale(scale as i32);
                surface.commit();
                if let Some(pointer) = &self.pointer {
                    pointer.set_cursor(
                        serial,
                        Some(surface),
                        (hotspot_x / scale) as i32,
                        (hotspot_y / scale) as i32,
                    );
                }
            }
            return;
        }
        self.set_fallback_cursor(serial);
    }

    fn set_fallback_cursor(&mut self, serial: u32) {
        if self.cursor_buffer.is_none() {
            let Some(pool) = self.pool.as_mut() else {
                return;
            };
            let (buffer, canvas) = match pool.create_buffer(24, 24, 96, wl_shm::Format::Argb8888) {
                Ok(values) => values,
                Err(_) => return,
            };
            canvas.fill(0);
            for row in 0..18usize {
                let run = row / 2 + 2;
                for column in 0..run.min(12) {
                    let index = row * 96 + column * 4;
                    if index + 3 < canvas.len() {
                        canvas[index] = 255;
                        canvas[index + 1] = 255;
                        canvas[index + 2] = 255;
                        canvas[index + 3] = 255;
                    }
                }
            }
            if let Some(surface) = &self.cursor_surface
                && buffer.attach_to(surface).is_ok()
            {
                surface.commit();
                self.cursor_buffer = Some(buffer);
            }
        }
        if let (Some(pointer), Some(surface)) = (&self.pointer, &self.cursor_surface) {
            pointer.set_cursor(serial, Some(surface), 2, 2);
        }
    }

    fn action_for(&self, keysym: Keysym) -> Option<Action> {
        let modifiers = self.modifiers;
        let raw = keysym.raw();
        let matches = |list: &[KeyChord]| {
            list.iter().any(|chord| {
                chord.ctrl == modifiers.ctrl
                    && chord.alt == modifiers.alt
                    && chord.shift == modifiers.shift
                    && chord.logo == modifiers.logo
                    && chord.keysym == raw
            })
        };
        let bindings = &self.config.keybinds;
        if matches(&bindings.close) {
            return Some(Action::Close);
        }
        if matches(&bindings.accept) {
            return Some(Action::Accept);
        }
        if matches(&bindings.mode) {
            return Some(Action::Mode);
        }
        if matches(&bindings.up) {
            return Some(Action::Up);
        }
        if matches(&bindings.down) {
            return Some(Action::Down);
        }
        if matches(&bindings.page_up) {
            return Some(Action::PageUp);
        }
        if matches(&bindings.page_down) {
            return Some(Action::PageDown);
        }
        if matches(&bindings.home) {
            return Some(Action::Home);
        }
        if matches(&bindings.end) {
            return Some(Action::End);
        }
        if matches(&bindings.random) {
            return Some(Action::Random);
        }
        if matches(&bindings.rescan) {
            return Some(Action::Rescan);
        }
        if matches(&bindings.output) {
            return Some(Action::Output);
        }
        if matches(&bindings.paste) {
            return Some(Action::Paste);
        }
        if matches(&bindings.clear) {
            return Some(Action::Clear);
        }
        if matches(&bindings.delete_word) {
            return Some(Action::DeleteWord);
        }
        if matches(&bindings.cursor_home) {
            return Some(Action::CursorHome);
        }
        if matches(&bindings.cursor_end) {
            return Some(Action::CursorEnd);
        }
        if matches(&bindings.delete_backward) {
            return Some(Action::DeleteBackward);
        }
        if matches(&bindings.delete_forward) {
            return Some(Action::DeleteForward);
        }
        None
    }

    fn managed_query_editing(&self) -> bool {
        self.kind() == LayoutKind::List
            && (self.options.desktop || self.theme_picker() || self.bookmark_picker())
    }

    fn on_key(&mut self, event: KeyEvent, repeat: bool) {
        if self.closing {
            return;
        }
        let keysym = event.keysym;
        if self.pins.is_some()
            && self.modifiers.ctrl
            && !self.modifiers.alt
            && !self.modifiers.logo
            && !self.modifiers.shift
            && matches!(keysym.raw(), 0x70 | 0x50)
        {
            if !repeat {
                self.toggle_pin();
            }
            return;
        }
        // Explicit per-menu action keys precede text editing shortcuts. Never repeat.
        if self.dmenu.is_some() || self.prompt_only {
            let m = self.modifiers;
            let raw = keysym.raw();
            let normalized = if (65..=90).contains(&raw) {
                raw + 32
            } else {
                raw
            };
            if let Some(code) = self.options.custom_keys.iter().find_map(|(code, k)| {
                let key = if (65..=90).contains(&k.keysym) {
                    k.keysym + 32
                } else {
                    k.keysym
                };
                (k.ctrl == m.ctrl
                    && k.alt == m.alt
                    && k.shift == m.shift
                    && k.logo == m.logo
                    && key == normalized)
                    .then_some(*code)
            }) {
                if !repeat {
                    self.selector_output(code);
                }
                return;
            }
            if self.options.multi_select
                && keysym == Keysym::space
                && !m.alt
                && !m.logo
                && (m.ctrl || !m.shift)
            {
                if !repeat && let Some(hit) = self.hits.get(self.selection) {
                    if !self.marked_rows.remove(&hit.index) {
                        self.marked_rows.insert(hit.index);
                    }
                    self.redraw();
                }
                return;
            }
            if self.options.multi_select
                && keysym == Keysym::Return
                && m.shift
                && !m.ctrl
                && !m.alt
                && !m.logo
            {
                if !repeat {
                    self.selector_output(0);
                }
                return;
            }
        }
        if self.managed_query_editing()
            && self.modifiers.ctrl
            && !self.modifiers.alt
            && !self.modifiers.logo
        {
            match keysym {
                Keysym::a if !self.modifiers.shift => {
                    self.query_selected_all = !self.query.is_empty();
                    self.cursor = self.query.len();
                    self.redraw();
                    return;
                }
                Keysym::c if !self.modifiers.shift => {
                    if self.query_selected_all && self.options.password.is_none() && !repeat {
                        // Reuse the existing Wayland clipboard helper; no launcher daemon.
                        if let Ok(mut child) = Command::new("/usr/bin/wl-copy")
                            .args(["--type", "text/plain;charset=utf-8"])
                            .stdin(Stdio::piped())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            if let Some(mut pipe) = child.stdin.take() {
                                use std::io::Write;
                                let _ = pipe.write_all(self.query.as_bytes());
                            }
                            let _ = child.wait();
                        }
                    }
                    return;
                }
                Keysym::z if !self.modifiers.shift => {
                    if let Some((query, cursor)) = self.undo_query.take() {
                        self.query = query;
                        self.cursor = cursor;
                        self.query_selected_all = false;
                        self.refresh();
                        self.redraw();
                    }
                    return;
                }
                Keysym::f if !self.modifiers.shift => {
                    self.query_selected_all = false;
                    self.cursor_right();
                    self.redraw();
                    return;
                }
                Keysym::BackSpace => {
                    if self.modifiers.shift {
                        self.remember_edit();
                        self.query_selected_all = false;
                        self.query.clear();
                        self.cursor = 0;
                    } else {
                        self.delete_word();
                    }
                    self.refresh();
                    self.redraw();
                    return;
                }
                Keysym::Left if !self.modifiers.shift => {
                    self.query_selected_all = false;
                    self.cursor = word_left(&self.query, self.cursor);
                    self.redraw();
                    return;
                }
                Keysym::Right if !self.modifiers.shift => {
                    self.query_selected_all = false;
                    self.cursor = word_right(&self.query, self.cursor);
                    self.redraw();
                    return;
                }
                Keysym::Delete if !self.modifiers.shift => {
                    self.remember_edit();
                    if !self.erase_selected_query() {
                        let end = word_right(&self.query, self.cursor);
                        self.query.replace_range(self.cursor..end, "");
                    }
                    self.refresh();
                    self.redraw();
                    return;
                }
                _ => {}
            }
        }
        if self.theme_picker() && self.modifiers.ctrl && !self.modifiers.alt && !self.modifiers.logo
        {
            match keysym.raw() {
                0x69 | 0x49 => {
                    if !repeat {
                        self.theme_details = !self.theme_details;
                        self.redraw();
                    }
                    return;
                }
                0x72 | 0x52 => {
                    if !repeat {
                        self.theme_command("sync");
                    }
                    return;
                }
                0x64 | 0x44 => {
                    if !repeat {
                        self.theme_command("delete");
                    }
                    return;
                }
                _ => {}
            }
        }
        if (self.options.desktop || self.dmenu.is_some())
            && !self.modifiers.ctrl
            && !self.modifiers.alt
            && !self.modifiers.logo
            && matches!(keysym.raw(), 0xff09 | 0xfe20)
        {
            if !self.hits.is_empty() {
                let previous = self.selection;
                let previous_scroll = self.scroll;
                let backwards = self.modifiers.shift || keysym.raw() == 0xfe20;
                self.selection = if backwards {
                    (previous + self.hits.len() - 1) % self.hits.len()
                } else {
                    (previous + 1) % self.hits.len()
                };
                self.ensure_visible();
                if previous_scroll == self.scroll {
                    self.animate_selection(previous as f32, self.selection as f32);
                } else {
                    self.selection_anim = None;
                }
                self.redraw();
            }
            return;
        }

        if let Some(action) = self.action_for(keysym) {
            if repeat && matches!(action, Action::Close | Action::Accept | Action::Mode) {
                return;
            }
            match action {
                Action::Close => self.quit(1),
                Action::Accept => self.activate(),
                Action::Mode => {
                    self.toggle_mode();
                    self.redraw();
                }
                Action::Up => self.move_selection(-self.step()),
                Action::Down => self.move_selection(self.step()),
                Action::PageUp => self.move_selection(-(self.page() as isize)),
                Action::PageDown => self.move_selection(self.page() as isize),
                Action::Home => {
                    self.query_selected_all = false;
                    if self.kind() == LayoutKind::Grid {
                        let previous = self.selection;
                        self.selection = 0;
                        self.ensure_visible();
                        if previous != 0 {
                            self.animate_selection(previous as f32, 0.0);
                        }
                        self.redraw();
                    } else {
                        self.cursor = 0;
                        self.refresh();
                        self.redraw();
                    }
                }
                Action::End => {
                    self.query_selected_all = false;
                    if self.kind() == LayoutKind::Grid {
                        let previous = self.selection;
                        self.selection = self.hits.len().saturating_sub(1);
                        self.ensure_visible();
                        if previous != self.selection {
                            self.animate_selection(previous as f32, self.selection as f32);
                        }
                        self.redraw();
                    } else {
                        self.cursor = self.query.len();
                        self.refresh();
                        self.redraw();
                    }
                }
                Action::Random => {
                    if self.mode == Mode::Wallpapers {
                        self.apply_random();
                    }
                }
                Action::Rescan => {
                    if self.mode == Mode::Wallpapers {
                        self.rescan_images();
                        self.refresh();
                        self.redraw();
                    }
                }
                Action::Output => self.cycle_output(),
                Action::Paste => self.request_paste(),
                Action::Clear => {
                    self.remember_edit();
                    self.query_selected_all = false;
                    self.query.clear();
                    self.cursor = 0;
                    self.selection = 0;
                    self.refresh();
                    self.redraw();
                }
                Action::DeleteWord => {
                    self.delete_word();
                    self.refresh();
                    self.redraw();
                }
                Action::CursorHome => {
                    self.query_selected_all = false;
                    self.cursor = 0;
                    self.redraw();
                }
                Action::CursorEnd => {
                    self.query_selected_all = false;
                    self.cursor = self.query.len();
                    self.redraw();
                }
                Action::DeleteBackward => {
                    self.backspace();
                    self.refresh();
                    self.redraw();
                }
                Action::DeleteForward => {
                    self.delete_forward();
                    self.refresh();
                    self.redraw();
                }
            }
            return;
        }

        match keysym {
            Keysym::Left if self.kind() == LayoutKind::Grid => self.move_selection(-1),
            Keysym::Right if self.kind() == LayoutKind::Grid => self.move_selection(1),
            Keysym::Left => {
                self.cursor_left();
                self.refresh();
                self.redraw();
            }
            Keysym::Right => {
                self.cursor_right();
                self.refresh();
                self.redraw();
            }
            _ => {
                if !self.preedit.is_empty() {
                    return;
                }
                if let Some(text) = event.utf8 {
                    self.insert(&text);
                    self.refresh();
                    self.redraw();
                }
            }
        }
    }

    fn step(&self) -> isize {
        if self.kind() == LayoutKind::Grid {
            self.geometry().columns.max(1) as isize
        } else {
            1
        }
    }

    fn page(&self) -> usize {
        let geometry = self.geometry();
        if self.kind() == LayoutKind::Grid {
            geometry.visible_cells().max(1)
        } else {
            geometry.visible_rows().max(1)
        }
    }

    fn cursor_left(&mut self) {
        if self.query_selected_all {
            self.query_selected_all = false;
            self.cursor = 0;
            return;
        }
        if self.cursor == 0 {
            return;
        }
        self.cursor = self.query[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0);
    }

    fn cursor_right(&mut self) {
        if self.query_selected_all {
            self.query_selected_all = false;
            self.cursor = self.query.len();
            return;
        }
        if self.cursor >= self.query.len() {
            return;
        }
        self.cursor = self.query[self.cursor..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| self.cursor + index)
            .unwrap_or(self.query.len());
    }

    fn apply_random(&mut self) {
        if self.images.is_empty() {
            return;
        }
        let index = rand_index(self.images.len());
        let image = self.images[index].clone();
        match backend::apply(&self.config, &image.path, self.selected_output.as_deref()) {
            Ok(()) => {
                self.wallpaper_state.record(
                    &image.path,
                    backend_name(&self.config),
                    self.selected_output.as_deref(),
                );
                self.current_wallpaper = Some(image.path.clone());
                self.message = Some(format!("Wallpaper set: {}", image.name));
                if self.config.wallpaper.close_after_apply {
                    self.quit(0);
                } else {
                    self.redraw();
                }
            }
            Err(err) => {
                self.message = Some(err.to_string());
                self.redraw();
            }
        }
    }
}

fn backend_name(config: &Config) -> &'static str {
    config.wallpaper.backend.as_str()
}

fn rand_index(len: usize) -> usize {
    use rand::Rng;
    rand::rng().random_range(0..len)
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn rgba(color: ConfigColor) -> Rgba {
    Rgba(color.0, color.1, color.2, color.3)
}

fn draw_monogram(
    text: &mut TextRenderer,
    canvas: &mut Canvas,
    x: f32,
    y: f32,
    size: f32,
    name: &str,
    scale: f32,
) {
    let hash = name.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte as u32)
    });
    let palette = [
        (0x7a, 0xa2, 0xf7),
        (0xbb, 0x9a, 0xf7),
        (0x9e, 0xce, 0x6a),
        (0xff, 0x9e, 0x64),
        (0x7d, 0xcf, 0xff),
    ];
    let color = palette[hash as usize % palette.len()];
    canvas.fill_round_rect(
        x,
        y,
        size,
        size,
        7.0 * scale,
        Rgba(color.0, color.1, color.2, 255),
    );
    let initial = name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    let width = text.measure(&initial, size * 0.55);
    text.draw(
        canvas,
        &initial,
        x + (size - width) / 2.0,
        y + size * 0.2,
        size * 0.55,
        Rgba(255, 255, 255, 255),
        size,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_highlighted(
    text: &mut TextRenderer,
    canvas: &mut Canvas,
    value: &str,
    x: f32,
    y: f32,
    size: f32,
    base: Rgba,
    highlight: Rgba,
    ranges: &[(usize, usize)],
    max_width: f32,
) {
    text.draw(canvas, value, x, y, size, base, max_width);
    let mut cursor_x = x;
    let mut last = 0usize;
    for (start, end) in ranges {
        let (start, end) = (*start, *end);
        if start < last || end > value.len() || start >= end {
            continue;
        }
        if !value.is_char_boundary(start) || !value.is_char_boundary(end) {
            continue;
        }
        if start > last {
            let prefix = &value[last..start];
            cursor_x += text.measure(prefix, size);
        }
        let segment_width = text.draw(
            canvas,
            &value[start..end],
            cursor_x,
            y,
            size,
            highlight,
            (max_width - (cursor_x - x)).max(0.0),
        );
        cursor_x += segment_width;
        last = end;
    }
}

fn size_for(
    config: &Config,
    options: &Options,
    mode: Mode,
    item_count: usize,
    image_count: usize,
) -> (u32, u32) {
    let padding = config.window.padding as f32;
    let border = config.window.border_width;
    let header = (config.font_size * 1.6).max(config.window.icon_size);
    let auto_gap = (config.font_size * 0.5).max(6.0);
    let gap = if config.window.gap > 0.0 {
        config.window.gap
    } else {
        auto_gap
    };
    let chrome = padding * 2.0
        + border * 2.0
        + header
        + gap
        + if options.desktop && options.mesg.is_some() {
            23.0
        } else {
            0.0
        };

    let (default_width, default_height) = match mode {
        Mode::Apps => (config.window.width, config.window.height),
        Mode::Wallpapers => (config.wallpaper.width, config.wallpaper.height),
    };
    let width = options.width.unwrap_or(default_width);
    let max_height = options.height.unwrap_or(default_height) as f32;
    let lines_cap = options.lines.map(|lines| lines as usize);

    match mode {
        Mode::Apps => {
            let row_height = if config.window.row_height > 0.0 {
                config.window.row_height
            } else {
                config.window.icon_size.max(config.font_size * 1.35) + gap
            };
            let max_rows = (((max_height - chrome) / row_height).floor() as usize).max(1);
            let max_rows = lines_cap.map_or(max_rows, |lines| lines.min(max_rows).max(1));
            let rows = if config.window.auto_height {
                item_count.max(1).min(max_rows)
            } else {
                max_rows
            };
            let height = if config.window.auto_height {
                (chrome + rows as f32 * row_height).ceil() as u32
            } else {
                max_height as u32
            };
            (width, height.max(96))
        }
        Mode::Wallpapers => {
            let grid = config.wallpaper.grid_size;
            let grid_gap = if config.wallpaper.gap > 0.0 {
                config.wallpaper.gap
            } else {
                8.0f32.max(config.font_size * 0.5)
            };
            let label_height = if config.wallpaper.label {
                let label_size = if config.wallpaper.label_size > 0.0 {
                    config.wallpaper.label_size
                } else {
                    config.font_size * 0.85
                };
                label_size * 1.4 + 4.0
            } else {
                0.0
            };
            let cell_height = grid + label_height + grid_gap;
            let content_width = width as f32 - 2.0 * (padding + border);
            let preview_width = if config.wallpaper.preview {
                let requested = config.wallpaper.preview_width;
                if content_width > requested + 180.0 {
                    requested.min(content_width * 0.45)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let grid_width = if preview_width > 0.0 {
                content_width - preview_width - grid_gap
            } else {
                content_width
            };
            let columns = if config.wallpaper.columns > 0 {
                config.wallpaper.columns as usize
            } else {
                (((grid_width + grid_gap) / (grid + grid_gap)).floor() as usize).max(1)
            };
            let max_rows = (((max_height - chrome + grid_gap) / (cell_height + grid_gap)).floor()
                as usize)
                .max(1);
            let max_rows = lines_cap.map_or(max_rows, |lines| lines.min(max_rows).max(1));
            let total_rows = image_count.div_ceil(columns).max(1);
            let rows = if config.window.auto_height {
                total_rows.min(max_rows)
            } else {
                max_rows
            };
            let height = if config.window.auto_height {
                (chrome + rows as f32 * cell_height + rows.saturating_sub(1) as f32 * grid_gap)
                    .ceil() as u32
            } else {
                max_height as u32
            };
            (width, height.max(140))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepaintScope {
    Full,
    SelectionOnly { previous: usize, current: usize },
}

impl RepaintScope {
    fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::SelectionOnly { previous, .. }, Self::SelectionOnly { current, .. }) => {
                Self::SelectionOnly { previous, current }
            }
            _ => Self::Full,
        }
    }

    fn dirty_range(
        self,
        slot: Option<(usize, f32)>,
        presented: Option<(usize, f32)>,
        current: (usize, f32),
    ) -> Option<(usize, usize)> {
        let Self::SelectionOnly {
            previous,
            current: selected,
        } = self
        else {
            return None;
        };
        // Repaint the union of logical text colors and moving highlights in
        // both the reused buffer and the last surface commit.
        let mut lo = previous.min(selected);
        let mut hi = previous.max(selected);
        for (row, position) in [slot?, presented?, current] {
            lo = lo.min(row).min(position.floor() as usize);
            hi = hi.max(row).max(position.ceil() as usize);
        }
        Some((lo, hi))
    }
}

fn selection_position(animation: (f32, f32, Instant), now: Instant, duration_ms: u32) -> f32 {
    let (from, to, start) = animation;
    let t = (now.saturating_duration_since(start).as_secs_f32() * 1000.0
        / duration_ms.max(1) as f32)
        .clamp(0.0, 1.0);
    from + (to - from) * (t * t * (3.0 - 2.0 * t))
}

fn repaint_list_header(partial: bool, show_counter: bool) -> bool {
    !partial || show_counter
}

#[cfg(test)]
mod repaint_tests {
    use super::{RepaintScope, repaint_list_header, selection_position};
    use std::time::{Duration, Instant};

    #[test]
    fn hidden_counter_needs_no_partial_header_damage() {
        assert!(repaint_list_header(false, false));
        assert!(repaint_list_header(false, true));
        assert!(repaint_list_header(true, true));
        assert!(!repaint_list_header(true, false));
    }

    #[test]
    fn rotated_buffers_repair_stale_selection() {
        for (slot_count, show) in [(2, true), (3, true), (2, false), (3, false)] {
            let mut slots = vec![(0usize, [false; 12], show.then_some(0usize)); slot_count];
            for (_, rows, _) in &mut slots {
                rows[0] = true;
            }
            let mut previous = 0;
            for (frame, current) in [1, 2, 3, 4, 7, 11, 0, 3, 2, 1].into_iter().enumerate() {
                let (stamp, rows, header) = &mut slots[frame % slot_count];
                let scope = RepaintScope::SelectionOnly { previous, current };
                let (lo, hi) = scope
                    .dirty_range(
                        Some((*stamp, *stamp as f32)),
                        Some((previous, previous as f32)),
                        (current, current as f32),
                    )
                    .expect("valid slot stamp");
                for (index, selected) in rows.iter_mut().enumerate().take(hi + 1).skip(lo) {
                    *selected = index == current;
                }
                if repaint_list_header(true, show) {
                    *header = Some(current);
                }
                *stamp = current;
                assert_eq!(*header, show.then_some(current));
                assert_eq!(rows.iter().filter(|selected| **selected).count(), 1);
                assert!(rows[current]);
                previous = current;
            }
        }
    }

    #[test]
    fn slide_retargets_without_a_position_jump_and_settles() {
        let start = Instant::now();
        let midway = start + Duration::from_millis(50);
        let position = selection_position((0.0, 1.0, start), midway, 90);
        assert!(position > 0.0 && position < 1.0);
        let reversed = (position, 0.0, midway);
        assert_eq!(selection_position(reversed, midway, 90), position);
        assert_eq!(
            selection_position(reversed, midway + Duration::from_millis(90), 90),
            0.0
        );
        let onward = (position, 2.0, midway);
        assert!(selection_position(onward, midway + Duration::from_millis(6), 90) > position);
        assert_eq!(
            selection_position(onward, midway + Duration::from_millis(90), 90),
            2.0
        );
    }

    #[test]
    fn animated_damage_repairs_both_stale_slot_and_presented_highlight() {
        let scope = RepaintScope::SelectionOnly {
            previous: 4,
            current: 4,
        };
        assert_eq!(
            scope.dirty_range(Some((2, 1.5)), Some((3, 2.6)), (4, 3.2)),
            Some((1, 4))
        );
        assert_eq!(
            scope.dirty_range(Some((4, 4.0)), Some((4, 3.8)), (4, 4.0)),
            Some((3, 4))
        );
    }

    #[test]
    fn full_repaint_dominates_and_selection_updates_coalesce() {
        let first = RepaintScope::SelectionOnly {
            previous: 0,
            current: 1,
        };
        let next = RepaintScope::SelectionOnly {
            previous: 1,
            current: 8,
        };
        assert_eq!(
            first.merge(next),
            RepaintScope::SelectionOnly {
                previous: 0,
                current: 8
            }
        );
        assert_eq!(first.merge(RepaintScope::Full), RepaintScope::Full);
        assert_eq!(RepaintScope::Full.merge(next), RepaintScope::Full);
        assert_eq!(next.dirty_range(None, Some((0, 0.0)), (8, 8.0)), None);
        assert_eq!(
            RepaintScope::Full.dirty_range(Some((0, 0.0)), Some((0, 0.0)), (8, 8.0)),
            None
        );
    }
}

struct ShmSlot {
    buffer: SlotBuffer,
    layout_gen: u64,
    previous_selected: Option<(usize, f32)>,
}

struct Ui {
    qh: QueueHandle<Ui>,
    loop_handle: LoopHandle<'static, Ui>,
    signal: LoopSignal,
    config: Config,
    options: Options,
    mode: Mode,
    dmenu: Option<Vec<String>>,
    pins: Option<Box<crate::pins::Pins>>,
    prompt_only: bool,
    suggest_state: crate::suggestions::State,
    suggest_timer: Option<(RegistrationToken, Instant)>,
    suggest_tx: calloop::channel::Sender<crate::suggestions::Response>,
    apps: Vec<AppEntry>,
    images: Vec<ImageEntry>,
    hits: Vec<Hit>,
    previous_app_query: Option<String>,
    query: String,
    cursor: usize,
    query_selected_all: bool,
    undo_query: Option<(String, usize)>,
    marked_rows: std::collections::BTreeSet<usize>,
    selection: usize,
    scroll: usize,
    usage: Usage,
    wallpaper_state: WallpaperState,
    selected_output: Option<String>,
    current_wallpaper: Option<std::path::PathBuf>,
    message: Option<String>,
    started: Instant,
    registry: RegistryState,
    compositor: CompositorState,
    // Protocol objects are owned only to stay alive; the scale arrives via Dispatch.
    #[allow(dead_code)]
    fractional_manager: Option<WpFractionalScaleManagerV1>,
    #[allow(dead_code)]
    fractional_scale: Option<WpFractionalScaleV1>,
    #[allow(dead_code)]
    text_input_manager: Option<ZwpTextInputManagerV3>,
    text_input: Option<ZwpTextInputV3>,
    preedit: String,
    ime_cursor: Option<(i32, i32, i32, i32)>,
    last_ime: Option<(String, usize)>,
    ime_enabled: bool,
    shm: Shm,
    pool: Option<SlotPool>,
    frame_pending: bool,
    repaint_pending: Option<RepaintScope>,
    layout_gen: u64,
    render_slots: Vec<ShmSlot>,
    render_size: Option<(u32, u32, wl_shm::Format)>,
    last_painted_selection: Option<(usize, f32)>,
    paint_selection_position: f32,
    layer: LayerSurface,
    seats: SeatState,
    outputs: OutputState,
    activation: Option<ActivationState>,
    data_device_manager: Option<DataDeviceManagerState>,
    data_device: Option<DataDevice>,
    paste_tx: calloop::channel::Sender<String>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    seat: Option<wl_seat::WlSeat>,
    width: u32,
    height: u32,
    scale: i32,
    configured: bool,
    exit: Option<i32>,
    modifiers: Modifiers,
    key_serial: u32,
    pending_launch: Option<Vec<String>>,
    bench_done: bool,
    fade_started: bool,
    fade_start: Option<Instant>,
    opacity: f32,
    closing: bool,
    pending_exit: Option<i32>,
    selection_anim: Option<(f32, f32, Instant)>,
    theme_details: bool,
    last_resize: Option<(u32, u32)>,
    last_click: Option<(Instant, usize)>,
    text: TextRenderer,
    icons: IconResolver,
    thumbs: Thumbnailer,
    thumb_map: HashMap<usize, Pixmap>,
    thumb_pending: HashSet<usize>,
    thumb_failed: HashSet<usize>,
    thumb_generation: u64,
    preview_pixmap: Option<Pixmap>,
    preview_for: Option<std::path::PathBuf>,
    preview_pending: Option<std::path::PathBuf>,
    image_dims: HashMap<std::path::PathBuf, (u32, u32)>,
    cursor_surface: Option<wl_surface::WlSurface>,
    cursor_buffer: Option<SlotBuffer>,
    cursor_theme: Option<CursorTheme>,
}

impl CompositorHandler for Ui {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if surface == self.layer.wl_surface() {
            self.frame_pending = false;
            if let Some((_, _, start)) = self.selection_anim {
                if start.elapsed()
                    >= Duration::from_millis(u64::from(self.config.window.animation_duration_ms))
                {
                    self.selection_anim = None;
                }
                // One repaint per compositor callback while moving, and one
                // final settled frame. No periodic timer or idle polling.
                if self.partial_list_eligible() {
                    self.request_repaint(RepaintScope::SelectionOnly {
                        previous: self.selection,
                        current: self.selection,
                    });
                } else {
                    self.redraw();
                }
            } else {
                self.draw_pending();
            }
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        if let Some(info) = self.outputs.info(output)
            && info.scale_factor > 0
            && info.scale_factor != self.scale
        {
            self.scale = info.scale_factor;
            self.cursor_theme = None;
            self.thumb_map.clear();
            self.thumb_pending.clear();
            self.preview_pixmap = None;
            self.preview_for = None;
            self.preview_pending = None;
            self.thumb_generation = self.thumb_generation.wrapping_add(1);
            self.redraw();
        }
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for Ui {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for Ui {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.quit(0);
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let desired = self.desired_size();
        let previous_size = (self.width, self.height);
        let already_configured = self.configured;
        self.width = if configure.new_size.0 > 0 {
            configure.new_size.0
        } else {
            desired.0
        };
        self.height = if configure.new_size.1 > 0 {
            configure.new_size.1
        } else {
            desired.1
        };
        if self.last_resize == Some((self.width, self.height)) {
            self.last_resize = None;
        }
        self.configured = true;
        self.ensure_visible();
        self.apply_auto_height();
        if already_configured
            && self.options.suggest_engine.is_some()
            && previous_size == (self.width, self.height)
        {
            // LayerShellHandler is called after SCTK acknowledges configure.
            // No new pixels are needed for duplicate size notifications.
            // Pending repaint/scale changes remain owned by draw_pending.
            self.layer.commit();
            return;
        }
        if !self.fade_started {
            self.fade_started = true;
            self.start_fade();
        }
        if self.options.bench_startup {
            eprintln!(
                "  configure: {:.1} ms",
                self.started.elapsed().as_secs_f64() * 1000.0
            );
        }
        self.redraw();
    }
}

impl SeatHandler for Ui {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        if let Some(manager) = &self.data_device_manager
            && self.data_device.is_none()
        {
            self.data_device = Some(manager.get_data_device(&self.qh, &seat));
        }
        if let Some(manager) = &self.text_input_manager
            && self.text_input.is_none()
        {
            let input = manager.get_text_input(&seat, &self.qh, ());
            self.text_input = Some(input);
            self.enable_ime();
        }
        self.seat = Some(seat);
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let loop_handle = self.loop_handle.clone();
            let repeat = self.seats.get_keyboard_with_repeat(
                qh,
                &seat,
                None,
                loop_handle,
                Box::new(
                    |ui: &mut Ui, _keyboard: &wl_keyboard::WlKeyboard, event: KeyEvent| {
                        ui.on_key(event, true);
                    },
                ),
            );
            match repeat {
                Ok(keyboard) => self.keyboard = Some(keyboard),
                Err(_) => {
                    if let Ok(keyboard) = self.seats.get_keyboard(qh, &seat, None) {
                        self.keyboard = Some(keyboard);
                    }
                }
            }
        }
        if capability == Capability::Pointer
            && self.pointer.is_none()
            && let Ok(pointer) = self.seats.get_pointer(qh, &seat)
        {
            self.pointer = Some(pointer);
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for Ui {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        serial: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        if self.layer.wl_surface() == surface {
            self.key_serial = serial;
            self.enable_ime();
        }
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self.layer.wl_surface() == surface && self.config.window.close_on_focus_loss {
            let code = if self.dmenu.is_some() || self.prompt_only {
                1
            } else {
                0
            };
            self.quit(code);
        }
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event, false);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(event, true);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _event: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: Modifiers,
        _raw_modifiers: RawModifiers,
        _layout: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl PointerHandler for Ui {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        if self.closing || self.options.no_mouse {
            return;
        }
        for event in events {
            if event.surface != *self.layer.wl_surface() {
                continue;
            }
            match event.kind {
                PointerEventKind::Enter { serial } => self.update_cursor(serial, conn),
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    let (x, y) = (
                        event.position.0 as f32 * self.scale as f32,
                        event.position.1 as f32 * self.scale as f32,
                    );
                    let geometry = self.geometry();
                    if let Some(index) =
                        geometry.index_at(x, y, self.scroll, self.kind(), self.hits.len())
                    {
                        let now = Instant::now();
                        let double_click = match self.last_click {
                            Some((time, previous)) => {
                                previous == index
                                    && now.duration_since(time) < Duration::from_millis(400)
                            }
                            None => false,
                        };
                        self.last_click = Some((now, index));
                        let previous = self.selection;
                        let previous_scroll = self.scroll;
                        self.selection = index;
                        self.ensure_visible();
                        if previous_scroll != self.scroll {
                            self.selection_anim = None;
                        } else if previous != index {
                            self.animate_selection(previous as f32, index as f32);
                        }
                        if double_click {
                            self.activate();
                        } else {
                            self.redraw();
                        }
                    }
                }
                PointerEventKind::Axis { vertical, .. } => {
                    if vertical.value120 > 0 {
                        self.move_selection(-self.step());
                    } else if vertical.value120 < 0 {
                        self.move_selection(self.step());
                    }
                }
                _ => {}
            }
        }
    }
}

impl ShmHandler for Ui {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl DataDeviceHandler for Ui {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
        _: f64,
        _: f64,
        _: &wl_surface::WlSurface,
    ) {
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_data_device::WlDataDevice) {}

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
        _: f64,
        _: f64,
    ) {
    }

    fn selection(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
    ) {
    }

    fn drop_performed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_data_device::WlDataDevice,
    ) {
    }
}

impl DataOfferHandler for Ui {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

impl ActivationHandler for Ui {
    type RequestUdata = ();

    fn new_token(&mut self, token: String, _data: &RequestData<()>) {
        if let Some(argv) = self.pending_launch.take() {
            if self.launch_now(&argv, Some(&token)) {
                self.quit(0);
            } else {
                self.redraw();
            }
        }
    }
}

impl Dispatch<WpFractionalScaleManagerV1, GlobalData> for Ui {
    fn event(
        _state: &mut Self,
        _proxy: &WpFractionalScaleManagerV1,
        _event: <WpFractionalScaleManagerV1 as Proxy>::Event,
        _data: &GlobalData,
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Ui {
    fn event(
        state: &mut Self,
        _proxy: &WpFractionalScaleV1,
        event: <WpFractionalScaleV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            // The protocol sends the numerator of a fraction with denominator 120.
            state.apply_fractional_scale(scale as f64 / 120.0);
        }
    }
}

impl Dispatch<ZwpTextInputManagerV3, GlobalData> for Ui {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpTextInputManagerV3,
        _event: <ZwpTextInputManagerV3 as Proxy>::Event,
        _data: &GlobalData,
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpTextInputV3, ()> for Ui {
    fn event(
        state: &mut Self,
        _proxy: &ZwpTextInputV3,
        event: <ZwpTextInputV3 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        match event {
            zwp_text_input_v3::Event::Enter { .. } => state.enable_ime(),
            zwp_text_input_v3::Event::Leave { .. } => state.disable_ime(),
            zwp_text_input_v3::Event::PreeditString { text, .. } => {
                state.preedit = text.unwrap_or_default();
                state.redraw();
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                state.ime_commit(text.unwrap_or_default());
            }
            zwp_text_input_v3::Event::DeleteSurroundingText {
                before_length,
                after_length,
            } => state.ime_delete(before_length, after_length),
            zwp_text_input_v3::Event::Done { .. } => state.redraw(),
            _ => {}
        }
    }
}

impl ProvidesRegistryState for Ui {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Ui);

smithay_client_toolkit::delegate_dispatch2!(Ui);
