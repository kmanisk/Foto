// SPDX-License-Identifier: GPL-3.0-only
//! Lazy icon-theme lookup and rasterization to tiny-skia pixmaps.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use tiny_skia::Pixmap;

use crate::xdg;

pub struct IconResolver {
    theme: String,
    roots: Vec<PathBuf>,
    paths: HashMap<u32, HashMap<String, Option<Rc<Path>>>>,
    cache: IconCache,
    context_dirs: HashMap<PathBuf, bool>,
}

impl IconResolver {
    #[cfg(test)]
    pub fn new(theme: &str) -> Self {
        Self::with_limits(theme, CACHE_BYTES, CACHE_ENTRIES)
    }

    pub fn with_limits(theme: &str, max_bytes: usize, max_entries: usize) -> Self {
        let mut roots = Vec::new();
        for data in xdg::data_dirs() {
            roots.push(data.join("icons"));
        }
        roots.push(PathBuf::from("/usr/share/pixmaps"));
        Self {
            theme: theme.to_string(),
            roots,
            paths: HashMap::new(),
            cache: IconCache {
                max_bytes,
                max_entries,
                ..IconCache::default()
            },
            context_dirs: HashMap::new(),
        }
    }

    fn lookup(&mut self, name: &str, size: u32) -> Option<Rc<Path>> {
        if let Some(cached) = self.paths.get(&size).and_then(|paths| paths.get(name)) {
            return cached.clone();
        }
        let resolved = self
            .resolve(name, size)
            .or_else(|| self.resolve_context(name, size))
            .map(|path| {
                // Preserve the original format choice for symlinks whose suffix
                // differs from their target (render_icon dispatches by suffix).
                let canonical = path
                    .canonicalize()
                    .ok()
                    .filter(|target| target.extension() == path.extension());
                Rc::<Path>::from(canonical.unwrap_or(path))
            });
        self.paths
            .entry(size)
            .or_default()
            .insert(name.to_owned(), resolved.clone());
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
        // Prefer a nearby source at or above the requested size. Preserve
        // the larger fallback before undersized raster assets: render_png
        // intentionally does not upscale small originals.
        let mut sizes = [size, 16, 24, 32, 36, 48, 64, 96, 128, 256, 512];
        sizes.sort_unstable_by_key(|&candidate| (candidate < size, candidate.abs_diff(size)));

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
                let mut previous = None;
                for size in &sizes {
                    if previous == Some(*size) {
                        continue;
                    }
                    previous = Some(*size);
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

    // Preserve the application-icon fast path. Only misses visit other
    // standard icon contexts, and directory existence is memoized per session.
    fn resolve_context(&mut self, name: &str, size: u32) -> Option<PathBuf> {
        if name.is_empty() || name.starts_with('/') {
            return None;
        }
        let file = name.rsplit('/').next().unwrap_or(name);
        let stem = file
            .strip_suffix(".png")
            .or_else(|| file.strip_suffix(".svg"))
            .unwrap_or(file);
        let mut sizes = [size, 16, 22, 24, 32, 36, 48, 64, 96, 128, 256, 512];
        sizes.sort_unstable_by_key(|&n| (n < size, n.abs_diff(size)));
        let contexts = [
            "devices",
            "categories",
            "actions",
            "places",
            "status",
            "mimetypes",
            "emblems",
            "legacy",
        ];
        for theme in [self.theme.as_str(), "hicolor"] {
            for root in &self.roots {
                let theme_root = root.join(theme);
                if !*self
                    .context_dirs
                    .entry(theme_root.clone())
                    .or_insert_with(|| theme_root.is_dir())
                {
                    continue;
                }
                let mut previous = None;
                for n in sizes {
                    if previous == Some(n) {
                        continue;
                    }
                    previous = Some(n);
                    let dir = theme_root.join(format!("{n}x{n}"));
                    for context in contexts {
                        let path = dir.join(context);
                        if !*self
                            .context_dirs
                            .entry(path.clone())
                            .or_insert_with(|| path.is_dir())
                        {
                            continue;
                        }
                        for extension in ["png", "svg"] {
                            let icon = path.join(format!("{stem}.{extension}"));
                            if icon.is_file() {
                                return Some(icon);
                            }
                        }
                    }
                }
                for context in contexts {
                    let path = theme_root.join("scalable").join(context);
                    if !*self
                        .context_dirs
                        .entry(path.clone())
                        .or_insert_with(|| path.is_dir())
                    {
                        continue;
                    }
                    for extension in ["svg", "png"] {
                        let icon = path.join(format!("{stem}.{extension}"));
                        if icon.is_file() {
                            return Some(icon);
                        }
                    }
                }
            }
        }
        None
    }

    pub fn load(&mut self, name: &str, size: u32) -> Option<Rc<Pixmap>> {
        let path = self.lookup(name, size)?;
        self.cache
            .load(path, size, |path, size| render_icon(path, size).ok())
    }
}

const CACHE_BYTES: usize = 2 * 1024 * 1024;
const CACHE_ENTRIES: usize = 128;

struct CachedIcon {
    path: Rc<Path>,
    size: u32,
    pixels: Option<Rc<Pixmap>>,
}

impl CachedIcon {
    fn bytes(&self) -> usize {
        self.pixels.as_ref().map_or(0, |pixels| pixels.data().len())
    }
}

/// Per-invocation LRU. Pixmap owns the final, exact-size premultiplied RGBA
/// raster; retaining it avoids copying to a second boxed pixel allocation.
/// Negative decode results share the same canonical path key.
struct IconCache {
    max_bytes: usize,
    max_entries: usize,
    entries: VecDeque<CachedIcon>,
    current_bytes: usize,
}

impl Default for IconCache {
    fn default() -> Self {
        Self {
            max_bytes: CACHE_BYTES,
            max_entries: CACHE_ENTRIES,
            entries: VecDeque::new(),
            current_bytes: 0,
        }
    }
}
impl IconCache {
    fn load(
        &mut self,
        path: Rc<Path>,
        size: u32,
        decode: impl FnOnce(&Path, u32) -> Option<Pixmap>,
    ) -> Option<Rc<Pixmap>> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.size == size && entry.path == path)
            && let Some(entry) = self.entries.remove(index)
        {
            let pixels = entry.pixels.clone();
            self.entries.push_back(entry);
            return pixels;
        }
        let pixels = decode(&path, size).map(Rc::new);
        let entry = CachedIcon {
            path,
            size,
            pixels: pixels.clone(),
        };
        let bytes = entry.bytes();
        // An oversized preview must not evict any of the row icons.
        if self.max_entries == 0 || self.max_bytes == 0 || bytes > self.max_bytes {
            return pixels;
        }
        while self.current_bytes + bytes > self.max_bytes || self.entries.len() >= self.max_entries
        {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.current_bytes -= old.bytes();
        }
        self.current_bytes += bytes;
        self.entries.push_back(entry);
        pixels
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
    // resvg is built without default features (including text/system-fonts).
    // Parse once and render directly into the requested-size pixmap.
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
        image::imageops::FilterType::Triangle,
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
    fn bounded_lru_reuses_hits_and_evicts_oldest() {
        use std::cell::Cell;
        let mut cache = IconCache::default();
        let calls = Cell::new(0);
        let decode = |_: &Path, size| {
            calls.set(calls.get() + 1);
            Pixmap::new(size, size)
        };
        let path = |name: &str| Rc::<Path>::from(Path::new(name));
        for name in ["a", "b"] {
            cache.load(path(name), 512, decode).expect("raster");
        }
        assert_eq!(cache.current_bytes, CACHE_BYTES);
        let a = cache.load(path("a"), 512, decode).expect("hit");
        assert_eq!(calls.get(), 2);
        cache.load(path("c"), 512, decode).expect("raster");
        assert_eq!(cache.current_bytes, CACHE_BYTES);
        assert!(Rc::ptr_eq(
            &a,
            &cache.load(path("a"), 512, decode).expect("hit")
        ));
        assert_eq!(calls.get(), 3);
        cache.load(path("b"), 512, decode).expect("evicted");
        assert_eq!(calls.get(), 4);
        assert!(cache.current_bytes <= CACHE_BYTES);
        let before = cache.current_bytes;
        cache
            .load(path("oversize"), 1024, decode)
            .expect("transient raster");
        assert_eq!(cache.current_bytes, before);
    }

    #[test]
    fn missing_icon_decodes_are_cached_and_bounded() {
        let mut cache = IconCache::default();
        let path = Rc::<Path>::from(Path::new("missing"));
        assert!(cache.load(path.clone(), 36, |_, _| None).is_none());
        assert!(
            cache
                .load(path, 36, |_, _| panic!("negative hit must not decode"))
                .is_none()
        );
        for i in 0..256 {
            cache.load(
                Rc::<Path>::from(PathBuf::from(i.to_string())),
                36,
                |_, _| None,
            );
        }
        assert_eq!(cache.current_bytes, 0);
        assert_eq!(cache.entries.len(), CACHE_ENTRIES);
    }

    #[test]
    fn aliases_share_scaled_raster_at_same_size() {
        let root = tempfile::tempdir().expect("temporary directory");
        let target = root.path().join("original.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([10, 20, 30, 255]))
            .save(&target)
            .expect("fixture");
        let alias = root.path().join("alias.png");
        std::os::unix::fs::symlink(&target, &alias).expect("alias");
        let mut resolver = IconResolver::new("Test");
        let first = resolver
            .load(target.to_str().expect("path"), 16)
            .expect("icon");
        let second = resolver
            .load(alias.to_str().expect("path"), 16)
            .expect("icon");
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(resolver.cache.current_bytes, 16 * 16 * 4);
    }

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
    fn near_size_raster_precedes_oversized_fallback() {
        let root = tempfile::tempdir().expect("temp dir");
        for size in [48, 256, 512] {
            let dir = root.path().join(format!("TestTheme/{size}x{size}/apps"));
            std::fs::create_dir_all(&dir).expect("fixture directory");
            image::RgbaImage::from_pixel(size, size, image::Rgba([25, 50, 75, 255]))
                .save(dir.join("demo.png"))
                .expect("fixture");
        }
        let resolver = IconResolver {
            theme: "TestTheme".into(),
            roots: vec![root.path().to_owned()],
            paths: HashMap::new(),
            cache: IconCache::default(),
            context_dirs: HashMap::new(),
        };
        assert!(
            resolver
                .resolve("demo", 36)
                .expect("near")
                .ends_with("48x48/apps/demo.png")
        );
        assert!(
            resolver
                .resolve("demo", 136)
                .expect("preview")
                .ends_with("256x256/apps/demo.png")
        );
    }

    #[test]
    fn device_icons_resolve_at_row_and_preview_sizes() {
        let root = tempfile::tempdir().expect("temp dir");
        let dir = root.path().join("TestTheme/48x48/devices");
        std::fs::create_dir_all(&dir).expect("fixture dir");
        std::fs::write(dir.join("audio-speakers.svg"), br#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="red"/></svg>"#).expect("fixture");
        let mut resolver = IconResolver {
            theme: "TestTheme".into(),
            roots: vec![root.path().to_owned()],
            paths: HashMap::new(),
            cache: IconCache::default(),
            context_dirs: HashMap::new(),
        };
        for size in [18, 136] {
            let icon = resolver.load("audio-speakers", size).expect("device icon");
            assert_eq!((icon.width(), icon.height()), (size, size));
            assert!(icon.data().as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        }
        assert!(resolver.load("absent", 18).is_none());
        let count = resolver.context_dirs.len();
        assert!(resolver.load("absent", 18).is_none());
        assert_eq!(resolver.context_dirs.len(), count);
    }

    #[test]
    fn svg_renders_at_requested_size() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"><rect width="512" height="512" fill="red"/></svg>"#;
        let icon = render_svg(svg, 36).expect("valid SVG");
        assert_eq!((icon.width(), icon.height()), (36, 36));
        assert_eq!(&icon.data()[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn malformed_and_missing_icons_return_none() {
        let root = tempfile::tempdir().expect("temp dir");
        let mut resolver = IconResolver::new("TestTheme");
        for name in ["bad.svg", "bad.png"] {
            let path = root.path().join(name);
            std::fs::write(&path, b"invalid icon").expect("fixture");
            let name = path.to_str().expect("path");
            assert!(resolver.load(name, 36).is_none());
            assert!(resolver.load(name, 36).is_none());
        }
        assert!(
            resolver
                .load(root.path().join("absent.png").to_str().expect("path"), 36)
                .is_none()
        );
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
            cache: IconCache::default(),
            context_dirs: HashMap::new(),
        };
        let path = resolver.lookup("demo", 48).unwrap();
        assert!(path.ends_with("48x48/apps/demo.png"));
        assert!(resolver.lookup("missing", 48).is_none());
        assert!(resolver.load("demo", 48).is_some());
    }
}
