// SPDX-License-Identifier: GPL-3.0-only
//! Text shaping and rasterization with cosmic-text.
use super::canvas::{Canvas, Rgba};
use super::font_bundle::FontSources;
use cosmic_text::{
    Attrs, Buffer, Color as CosmicColor, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
};
use std::collections::VecDeque;

// Per-invocation bounds. Cache layout, not RGBA pixels or per-color rasters.
const LAYOUT_LIMIT: usize = 24;
const MEASURE_LIMIT: usize = 64;
const MAX_CACHE_TEXT: usize = 96;

struct Layout {
    text: String,
    size: u32,
    width: u32,
    buffer: Buffer,
}
pub struct TextRenderer {
    font_system: FontSystem,
    sources: FontSources,
    swash: SwashCache,
    families: Vec<String>,
    bold: bool,
    layouts: VecDeque<Layout>,
    measures: VecDeque<(String, u32, f32)>,
}
impl TextRenderer {
    pub fn new(families: Vec<String>, bold: bool, file: Option<&std::path::Path>) -> Self {
        let (font_system, sources) = FontSources::new(&families, bold, file);
        Self {
            font_system,
            sources,
            swash: SwashCache::new(),
            families,
            bold,
            layouts: VecDeque::new(),
            measures: VecDeque::new(),
        }
    }
    fn ensure_fonts(&mut self, text: &str) {
        if self.sources.ensure(&mut self.font_system, text) {
            self.layouts.clear();
            self.measures.clear();
        }
    }

    fn attrs(&self) -> Attrs<'_> {
        let family = self
            .families
            .first()
            .map(|name| Family::Name(name.as_str()))
            .unwrap_or(Family::SansSerif);
        Attrs::new().family(family).weight(if self.bold {
            Weight::BOLD
        } else {
            Weight::NORMAL
        })
    }
    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        if text.is_empty() || !self.sources.usable() {
            return 0.0;
        }
        self.ensure_fonts(text);
        let key = size.to_bits();
        if let Some(index) = self
            .measures
            .iter()
            .position(|(s, k, _)| *k == key && s == text)
            && let Some(hit) = self.measures.remove(index)
        {
            let width = hit.2;
            self.measures.push_front(hit);
            return width;
        }
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(size, size * 1.25));
        buffer.set_text(text, &self.attrs(), Shaping::Advanced, None);
        buffer.set_size(None, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let width = buffer
            .layout_runs()
            .next()
            .map(|run| run.line_w)
            .unwrap_or(0.0);
        if text.len() <= MAX_CACHE_TEXT && size <= 64.0 {
            if self.measures.len() >= MEASURE_LIMIT {
                self.measures.pop_back();
            }
            self.measures.push_front((text.to_owned(), key, width));
        }
        width
    }
    /// Fit text to max_width, truncating with an ellipsis when needed.
    pub fn fit(&mut self, text: &str, size: f32, max_width: f32) -> String {
        if max_width <= 0.0 {
            return String::new();
        }
        if self.measure(text, size) <= max_width {
            return text.to_string();
        }
        let mut chars: Vec<char> = text.chars().take(256).collect();
        while !chars.is_empty() {
            chars.pop();
            let candidate = format!("{}…", chars.iter().collect::<String>());
            if self.measure(&candidate, size) <= max_width {
                return candidate;
            }
        }
        "…".to_string()
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        color: Rgba,
        max_width: f32,
    ) -> f32 {
        if text.is_empty() || max_width <= 0.0 || !self.sources.usable() {
            return 0.0;
        }
        self.ensure_fonts(text);
        let size_key = size.to_bits();
        let width_key = max_width.to_bits();
        let cacheable = text.len() <= MAX_CACHE_TEXT && size <= 64.0 && max_width <= 2048.0;
        let cached = if cacheable {
            self.layouts
                .iter()
                .position(|e| e.size == size_key && e.width == width_key && e.text == text)
                .and_then(|i| self.layouts.remove(i))
        } else {
            None
        };
        // Move cached buffers rather than cloning their shaped glyph vectors.
        let (mut buffer, key) = if let Some(entry) = cached {
            (entry.buffer, Some(entry.text))
        } else {
            let fitted = self.fit(text, size, max_width);
            let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(size, size * 1.25));
            buffer.set_text(&fitted, &self.attrs(), Shaping::Advanced, None);
            buffer.set_size(Some(max_width), Some(size * 1.6));
            (buffer, cacheable.then(|| text.to_owned()))
        };
        let cosmic = CosmicColor::rgba(color.0, color.1, color.2, color.3);
        let origin_x = x.round() as i32;
        let origin_y = y.round() as i32;
        buffer.draw(
            &mut self.font_system,
            &mut self.swash,
            cosmic,
            |gx, gy, _w, _h, pixel| {
                let (r, g, b, a) = pixel.as_rgba_tuple();
                if a != 0 {
                    canvas.blend_pixel(origin_x + gx, origin_y + gy, r, g, b, a);
                }
            },
        );
        let advance = buffer
            .layout_runs()
            .next()
            .map(|run| run.line_w)
            .unwrap_or(0.0)
            .min(max_width);
        if let Some(text) = key {
            if self.layouts.len() >= LAYOUT_LIMIT {
                self.layouts.pop_back();
            }
            self.layouts.push_front(Layout {
                text,
                size: size_key,
                width: width_key,
                buffer,
            });
        }
        advance
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn cached_unicode_layout_matches_uncached_pixels_and_tint() {
        let mut renderer = TextRenderer::new(vec!["Iosevka Nerd Font Mono".into()], false, None);
        for text in [
            "office ffi",
            "é cafe",
            "日本語",
            "😀 family",
            "a very long application name with 日本語",
        ] {
            let mut warm = vec![0u8; 160 * 48 * 4];
            let mut warm_canvas = Canvas::from_bytes(&mut warm, 160, 48).expect("canvas");
            renderer.draw(
                &mut warm_canvas,
                text,
                2.0,
                1.0,
                20.0,
                Rgba(255, 255, 255, 255),
                100.0,
            );
            for color in [Rgba(230, 220, 210, 255), Rgba(30, 100, 220, 255)] {
                let mut cached = vec![0u8; 160 * 48 * 4];
                let mut uncached = cached.clone();
                let mut a = Canvas::from_bytes(&mut cached, 160, 48).expect("canvas");
                let mut b = Canvas::from_bytes(&mut uncached, 160, 48).expect("canvas");
                let width = renderer.draw(&mut a, text, 2.0, 1.0, 20.0, color, 100.0);
                renderer.layouts.clear();
                renderer.measures.clear();
                let expected = renderer.draw(&mut b, text, 2.0, 1.0, 20.0, color, 100.0);
                assert_eq!(width, expected, "{text}");
                assert_eq!(a.data(), b.data(), "{text}");
            }
            let fitted = renderer.fit(text, 20.0, 30.0);
            assert!(fitted == text || fitted.ends_with('…'));
        }
    }
}
