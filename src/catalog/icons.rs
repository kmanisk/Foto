// SPDX-License-Identifier: GPL-3.0-only
//! Lazy icon-theme lookup and rasterization to tiny-skia pixmaps.

use std::collections::HashMap;
use std::rc::Rc;
use std::path::{Path, PathBuf};

use tiny_skia::Pixmap;

use crate::xdg;

pub struct IconResolver {
    theme: String,
    roots: Vec<PathBuf>,
    paths: HashMap<String, Option<PathBuf>>,
    cache: HashMap<(String, u32), Option<Rc<Pixmap>>>,
    cache_bytes: usize,
}

impl IconResolver {
    pub fn new(theme: &str) -> Self {
        let mut roots = Vec::new();
        for data in xdg::data_dirs() {
            roots.push(data.join("icons"));
        }
        roots.push(PathBuf::from("/usr/share/pixmaps"));
        Self {
            theme: theme.to_string(),
            roots,
            paths: HashMap::new(),
            cache: HashMap::new(),
            cache_bytes: 0,
        }
    }

    pub fn lookup(&mut self, name: &str, size: u32) -> Option<PathBuf> {
        let key = format!("{name}|{size}");
        if let Some(cached) = self.paths.get(&key) {
            return cached.clone();
        }
        let resolved = self.resolve(name, size);
        self.paths.insert(key, resolved.clone());
        resolved
    }

    fn resolve(&self, name: &str, size: u32) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        if name.starts_with('/') {
            let path = PathBuf::from(name);
            return path.is_file().then_some(path);
        }
        let file_name = name.rsplit('/').next().unwrap_or(name);
        let stem = file_name
            .strip_suffix(".png")
            .or_else(|| file_name.strip_suffix(".svg"))
            .unwrap_or(file_name);
        let mut sizes = vec![size];
        for candidate in [512, 256, 128, 96, 64, 48, 32, 24, 16] {
            if candidate != size {
                sizes.push(candidate);
            }
        }

        for theme in [self.theme.as_str(), "hicolor"] {
            for root in &self.roots {
                if root.file_name().and_then(|name| name.to_str()) == Some("pixmaps") {
                    for extension in ["png", "svg"] {
                        let path = root.join(format!("{stem}.{extension}"));
                        if path.is_file() {
                            return Some(path);
                        }
                    }
                    continue;
                }
                for size in &sizes {
                    for subdirectory in ["apps", ""] {
                        for extension in ["png", "svg"] {
                            let path = if subdirectory.is_empty() {
                                root.join(theme)
                                    .join(format!("{size}x{size}"))
                                    .join(format!("{stem}.{extension}"))
                            } else {
                                root.join(theme)
                                    .join(format!("{size}x{size}"))
                                    .join(subdirectory)
                                    .join(format!("{stem}.{extension}"))
                            };
                            if path.is_file() {
                                return Some(path);
                            }
                        }
                    }
                }
                for subdirectory in ["apps", ""] {
                    for extension in ["svg", "png"] {
                        let path = if subdirectory.is_empty() {
                            root.join(theme)
                                .join("scalable")
                                .join(format!("{stem}.{extension}"))
                        } else {
                            root.join(theme)
                                .join("scalable")
                                .join(subdirectory)
                                .join(format!("{stem}.{extension}"))
                        };
                        if path.is_file() {
                            return Some(path);
                        }
                    }
                }
            }
        }
        None
    }

    pub fn load(&mut self, name: &str, size: u32) -> Option<Rc<Pixmap>> {
        let key = (name.to_string(), size);
        if let Some(cached) = self.cache.get(&key) {
            return cached.as_ref().map(Rc::clone);
        }
        let pixmap = self
            .lookup(name, size)
            .and_then(|path| render_icon(&path, size).ok()).map(Rc::new);
        let bytes = pixmap.as_ref().map_or(0, |p| p.data().len());
        // Bound per-invocation raster storage, including large previews.
        if self.cache_bytes.saturating_add(bytes) > 4 * 1024 * 1024 || self.cache.len() >= 512 {
            self.cache.clear();
            self.cache_bytes = 0;
        }
        if bytes <= 4 * 1024 * 1024 {
            self.cache_bytes += bytes;
            self.cache.insert(key, pixmap.as_ref().map(Rc::clone));
        }
        pixmap
    }
}

fn render_icon(path: &Path, size: u32) -> Result<Pixmap, String> {
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    if path.extension().and_then(|extension| extension.to_str()) == Some("svg") {
        render_svg(&bytes, size)
    } else {
        render_png(&bytes, size)
    }
}

fn render_svg(bytes: &[u8], size: u32) -> Result<Pixmap, String> {
    let tree = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default())
        .map_err(|err| err.to_string())?;
    let mut pixmap = Pixmap::new(size, size).ok_or_else(|| "cannot allocate icon".to_string())?;
    let tree_size = tree.size();
    let scale = (size as f32 / tree_size.width().max(tree_size.height())).max(0.01);
    let scaled_w = tree_size.width() * scale;
    let scaled_h = tree_size.height() * scale;
    let dx = (size as f32 - scaled_w) / 2.0;
    let dy = (size as f32 - scaled_h) / 2.0;
    let transform = tiny_skia::Transform::from_translate(dx, dy).post_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Ok(pixmap)
}

fn render_png(bytes: &[u8], size: u32) -> Result<Pixmap, String> {
    let decoded = image::load_from_memory(bytes).map_err(|err| err.to_string())?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    let scale = (size as f32 / width.max(height) as f32).min(1.0);
    let target_w = ((width as f32 * scale).round() as u32).max(1);
    let target_h = ((height as f32 * scale).round() as u32).max(1);
    let resized = image::imageops::resize(
        &rgba,
        target_w,
        target_h,
        image::imageops::FilterType::Lanczos3,
    );
    let mut pixmap = Pixmap::new(size, size).ok_or_else(|| "cannot allocate icon".to_string())?;
    let dx = (size - target_w) / 2;
    let dy = (size - target_h) / 2;
    let data = pixmap.data_mut();
    let stride = size as usize * 4;
    for y in 0..target_h {
        for x in 0..target_w {
            let pixel = resized.get_pixel(x, y).0;
            let alpha = pixel[3] as u32;
            let offset = ((y + dy) as usize * stride) + ((x + dx) as usize * 4);
            data[offset] = (pixel[0] as u32 * alpha / 255) as u8;
            data[offset + 1] = (pixel[1] as u32 * alpha / 255) as u8;
            data[offset + 2] = (pixel[2] as u32 * alpha / 255) as u8;
            data[offset + 3] = alpha as u8;
        }
    }
    Ok(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_system_svg_when_present() {
        let svg = Path::new("/usr/share/icons/hicolor/scalable/apps/kitty.svg");
        if !svg.exists() {
            return;
        }
        let mut resolver = IconResolver::new("Adwaita");
        let pixmap = resolver.load("kitty", 48).expect("svg icon should render");
        assert_eq!(pixmap.width(), 48);
        assert_eq!(pixmap.height(), 48);
    }

    #[test]
    fn finds_icon_in_theme_tree() {
        let root = tempfile::tempdir().unwrap();
        let theme = root.path().join("icons/TestTheme/48x48/apps");
        std::fs::create_dir_all(&theme).unwrap();
        let image = image::RgbaImage::from_pixel(48, 48, image::Rgba([10, 20, 30, 255]));
        image.save(theme.join("demo.png")).unwrap();

        let mut resolver = IconResolver {
            theme: "TestTheme".into(),
            roots: vec![root.path().join("icons")],
            paths: HashMap::new(),
            cache: HashMap::new(),
            cache_bytes: 0,
        };
        let path = resolver.lookup("demo", 48).unwrap();
        assert!(path.ends_with("48x48/apps/demo.png"));
        assert!(resolver.lookup("missing", 48).is_none());
        assert!(resolver.load("demo", 48).is_some());
    }
}
