// SPDX-License-Identifier: GPL-3.0-only
//! Background thumbnail decoding and disk cache.

use std::path::{Path, PathBuf};
use std::cell::OnceCell;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use crossbeam_channel::Sender;

#[derive(Debug, Clone)]
pub struct Request {
    pub index: usize,
    pub generation: u64,
    pub path: PathBuf,
    pub size: u32,
}

#[derive(Debug)]
pub struct Rendered {
    pub index: usize,
    pub generation: u64,
    pub path: std::path::PathBuf,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Thumbnailer {
    results: calloop::channel::Sender<Rendered>,
    workers: OnceCell<Workers>,
}

struct Workers {
    jobs: Sender<Request>,
    _workers: Vec<thread::JoinHandle<()>>,
}

/// Caps the decoded pixel bytes that may be in flight at once. A single very
/// large wallpaper (an 8K JPEG needs ~200 MB as RGBA) reserves the whole
/// budget and decodes alone, so the peak stays bounded instead of stacking
/// eight decodes.
struct Budget {
    capacity: usize,
    available: Mutex<usize>,
    signal: Condvar,
}

impl Budget {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            available: Mutex::new(capacity),
            signal: Condvar::new(),
        }
    }

    fn acquire(&self, bytes: usize) -> usize {
        let reserve = bytes.min(self.capacity);
        let mut available = self.available.lock().unwrap();
        while *available < reserve {
            available = self.signal.wait(available).unwrap();
        }
        *available -= reserve;
        reserve
    }

    fn release(&self, reserved: usize) {
        if reserved == 0 {
            return;
        }
        let mut available = self.available.lock().unwrap();
        *available = (*available + reserved).min(self.capacity);
        self.signal.notify_all();
    }
}

impl Thumbnailer {
    pub fn new(results: calloop::channel::Sender<Rendered>) -> Self {
        Self { results, workers: OnceCell::new() }
    }

    pub fn request(&self, index: usize, generation: u64, path: &Path, size: u32) {
        let workers = self.workers.get_or_init(|| Workers::new(self.results.clone()));
        let _ = workers.jobs.send(Request { index, generation, path: path.to_path_buf(), size });
    }
}

impl Workers {
    fn new(results: calloop::channel::Sender<Rendered>) -> Self {
        let (jobs, receiver) = crossbeam_channel::unbounded::<Request>();
        let mut workers = Vec::new();
        let count = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);
        let receiver = Arc::new(receiver);
        let budget = Arc::new(Budget::new(128 * 1024 * 1024));
        let decode_lock = Arc::new(Mutex::new(()));
        for _ in 0..count {
            let receiver = receiver.clone();
            let results = results.clone();
            let budget = budget.clone();
            let decode_lock = decode_lock.clone();
            workers.push(thread::spawn(move || {
                while let Ok(job) = receiver.recv() {
                    let cached = cache_file(&job);
                    let hit = cached.as_ref().map(|path| path.exists()).unwrap_or(false);
                    let estimated = estimate_bytes(&job.path);
                    // Large wallpapers (8K PNG is ~200 MB as RGBA) are decoded
                    // one at a time: a single decode can hold decoder buffers
                    // plus the RGBA copy, and overlapping decodes stack both.
                    let big = estimated > 2 * 1024 * 1024;
                    let _decode_guard = if hit {
                        None
                    } else {
                        Some(decode_lock.lock().unwrap())
                    };
                    let reserved = if hit { 0 } else { budget.acquire(estimated) };
                    let rendered = decode(&job).unwrap_or_else(|| Rendered {
                        index: job.index,
                        generation: job.generation,
                        path: job.path.clone(),
                        width: 0,
                        height: 0,
                        rgba: Vec::new(),
                    });
                    budget.release(reserved);
                    drop(_decode_guard);
                    if big && !hit {
                        // Return freed decode buffers to the OS so the next big
                        // wallpaper does not stack on allocator-retained pages.
                        unsafe {
                            libc::malloc_trim(0);
                        }
                    }
                    let _ = results.send(rendered);
                }
            }));
        }
        Self {
            jobs,
            _workers: workers,
        }
    }


}

fn cache_file(job: &Request) -> Option<PathBuf> {
    let cache = crate::xdg::cache_dir().join("thumbs");
    let _ = crate::xdg::ensure_dir(&cache);
    let metadata = std::fs::metadata(&job.path).ok()?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key_material = format!(
        "{}|{}|{}|{}",
        job.path.display(),
        metadata.len(),
        modified,
        job.size
    );
    let mut key = 0xcbf2_9ce4_8422_2325u64;
    for byte in key_material.as_bytes() {
        key ^= u64::from(*byte);
        key = key.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some(cache.join(format!("{key:016x}.png")))
}

fn estimate_bytes(path: &Path) -> usize {
    image::ImageReader::open(path)
        .ok()
        .and_then(|reader| reader.with_guessed_format().ok())
        .and_then(|reader| reader.into_dimensions().ok())
        .map(|(width, height)| width as usize * height as usize * 4)
        .unwrap_or(128 * 1024 * 1024)
}

fn decode(job: &Request) -> Option<Rendered> {
    let cached = cache_file(job)?;

    let rgba = if let Ok(image) = image::open(&cached) {
        image.to_rgba8()
    } else {
        let reader = image::ImageReader::open(&job.path).ok()?;
        let reader = reader.with_guessed_format().ok()?;
        let image = match reader.decode() {
            Ok(image) => image,
            Err(err) => {
                tracing::debug!("cannot decode {}: {err}", job.path.display());
                return None;
            }
        };
        let rgba = image.into_rgba8();
        let resized = cover_crop(&rgba, job.size);
        let _ = resized.save(&cached);
        resized
    };

    Some(Rendered {
        index: job.index,
        generation: job.generation,
        path: job.path.clone(),
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

fn cover_crop(source: &image::RgbaImage, size: u32) -> image::RgbaImage {
    let (width, height) = source.dimensions();
    if width == 0 || height == 0 {
        return image::RgbaImage::new(size.max(1), size.max(1));
    }
    let scale = (size as f32 / width as f32).max(size as f32 / height as f32);
    let target_w = (width as f32 * scale).ceil() as u32;
    let target_h = (height as f32 * scale).ceil() as u32;
    let resized = image::imageops::thumbnail(source, target_w.max(1), target_h.max(1));
    let x = (target_w.saturating_sub(size)) / 2;
    let y = (target_h.saturating_sub(size)) / 2;
    image::imageops::crop_imm(&resized, x, y, size.min(target_w), size.min(target_h)).to_image()
}

pub fn rgba_to_pixmap(width: u32, height: u32, rgba: &[u8]) -> Option<tiny_skia::Pixmap> {
    if rgba.len() != (width as usize * height as usize * 4) {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let data = pixmap.data_mut();
    for (source, target) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(data.as_chunks_mut::<4>().0)
    {
        let alpha = source[3] as u32;
        target[0] = (source[0] as u32 * alpha / 255) as u8;
        target[1] = (source[1] as u32 * alpha / 255) as u8;
        target[2] = (source[2] as u32 * alpha / 255) as u8;
        target[3] = alpha as u8;
    }
    Some(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_rgba_to_premultiplied_pixmap() {
        let pixmap = rgba_to_pixmap(1, 1, &[200, 100, 50, 128]).unwrap();
        assert_eq!(pixmap.data(), &[100, 50, 25, 128]);
        assert!(rgba_to_pixmap(2, 2, &[0, 0, 0, 255]).is_none());
    }

    #[test]
    fn cover_crop_is_square() {
        let source = image::RgbaImage::from_pixel(200, 100, image::Rgba([1, 2, 3, 255]));
        let cropped = cover_crop(&source, 64);
        assert_eq!(cropped.dimensions(), (64, 64));
    }
}
