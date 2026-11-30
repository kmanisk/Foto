// SPDX-License-Identifier: GPL-3.0-only
//! Thin drawing helpers over tiny-skia.

use tiny_skia::{Paint, PathBuilder, Pixmap, PixmapMut, Rect, Stroke};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub fn to_color(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.0, self.1, self.2, self.3)
    }
}

pub struct Canvas<'a> {
    pixmap: PixmapMut<'a>,
    pub width: u32,
    pub height: u32,
    origin_y: i32,
}

impl<'a> Canvas<'a> {
    /// Borrow the compositor's writable SHM slot directly.
    pub fn from_bytes(bytes: &'a mut [u8], width: u32, height: u32) -> Option<Self> {
        let pixmap = PixmapMut::from_bytes(bytes, width, height)?;
        Some(Self {
            pixmap,
            width,
            height,
            origin_y: 0,
        })
    }

    /// Borrow complete scanlines of this canvas, preserving global drawing coordinates.
    /// The checked range and exclusive borrow prevent aliasing or touching a busy SHM slot.
    pub fn band(&mut self, top: u32, bottom: u32) -> Option<Canvas<'_>> {
        if self.origin_y != 0 || top >= bottom || bottom > self.height {
            return None;
        }
        let stride = (self.width as usize).checked_mul(4)?;
        let start = (top as usize).checked_mul(stride)?;
        let end = (bottom as usize).checked_mul(stride)?;
        let bytes = self.pixmap.data_mut().get_mut(start..end)?;
        let mut canvas = Canvas::from_bytes(bytes, self.width, bottom - top)?;
        canvas.origin_y = i32::try_from(top).ok()?;
        Some(canvas)
    }

    #[cfg(test)]
    pub fn data(&self) -> &[u8] {
        self.pixmap.as_ref().data()
    }

    /// ARGB8888 on little-endian systems stores bytes as BGRA.
    pub fn swap_red_blue(&mut self) {
        for pixel in self.pixmap.data_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }

    pub fn fill(&mut self, color: Rgba) {
        self.pixmap.fill(color.to_color());
    }

    pub fn clear(&mut self) {
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
    }

    pub fn fill_round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Rgba) {
        let y = y - self.origin_y as f32;
        if w <= 0.0 || h <= 0.0 || color.3 == 0 {
            return;
        }
        if let Some(path) = round_rect(x, y, w, h, radius) {
            let mut paint = Paint::default();
            paint.set_color(color.to_color());
            paint.anti_alias = true;
            self.pixmap.fill_path(
                &path,
                &paint,
                tiny_skia::FillRule::Winding,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fill_round_rect_gradient(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        start_color: Rgba,
        end_color: Rgba,
        angle_degrees: f32,
    ) {
        debug_assert_eq!(self.origin_y, 0, "gradient requires full canvas");
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(path) = round_rect(x, y, w, h, radius) else {
            return;
        };
        let angle = angle_degrees.to_radians();
        let (sin, cos) = angle.sin_cos();
        let center_x = x + w / 2.0;
        let center_y = y + h / 2.0;
        let length = (w * w + h * h).sqrt();
        let start =
            tiny_skia::Point::from_xy(center_x - cos * length / 2.0, center_y - sin * length / 2.0);
        let end =
            tiny_skia::Point::from_xy(center_x + cos * length / 2.0, center_y + sin * length / 2.0);
        let stops = vec![
            tiny_skia::GradientStop::new(0.0, start_color.to_color()),
            tiny_skia::GradientStop::new(1.0, end_color.to_color()),
        ];
        let Some(shader) = tiny_skia::LinearGradient::new(
            start,
            end,
            stops,
            tiny_skia::SpreadMode::Pad,
            tiny_skia::Transform::identity(),
        ) else {
            self.fill_round_rect(x, y, w, h, radius, start_color);
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        self.pixmap.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::Winding,
            tiny_skia::Transform::identity(),
            None,
        );
    }

    pub fn multiply_alpha(&mut self, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity >= 1.0 {
            return;
        }
        let factor = (opacity * 255.0) as u32;
        for pixel in self.pixmap.data_mut().as_chunks_mut::<4>().0 {
            pixel[0] = (pixel[0] as u32 * factor / 255) as u8;
            pixel[1] = (pixel[1] as u32 * factor / 255) as u8;
            pixel[2] = (pixel[2] as u32 * factor / 255) as u8;
            pixel[3] = (pixel[3] as u32 * factor / 255) as u8;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_round_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        width: f32,
        color: Rgba,
    ) {
        let y = y - self.origin_y as f32;
        if w <= 0.0 || h <= 0.0 || width <= 0.0 {
            return;
        }
        if let Some(path) = round_rect(x, y, w, h, radius) {
            let mut paint = Paint::default();
            paint.set_color(color.to_color());
            paint.anti_alias = true;
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            self.pixmap.stroke_path(
                &path,
                &paint,
                &stroke,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgba) {
        if w <= 0.0 || h <= 0.0 || color.3 == 0 {
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y - self.origin_y as f32, w, h) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(color.to_color());
        self.pixmap
            .fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
    }

    /// Composite a premultiplied RGBA pixmap at the given position.
    pub fn blit(&mut self, source: &Pixmap, x: i32, y: i32) {
        let y = y.saturating_sub(self.origin_y);
        let sw = source.width() as i32;
        let sh = source.height() as i32;
        let dw = self.width as i32;
        let dh = self.height as i32;
        let src = source.data();
        let dst = self.pixmap.data_mut();
        for sy in 0..sh {
            let ty = y + sy;
            if ty < 0 || ty >= dh {
                continue;
            }
            for sx in 0..sw {
                let tx = x + sx;
                if tx < 0 || tx >= dw {
                    continue;
                }
                let si = ((sy * sw + sx) * 4) as usize;
                let di = ((ty * dw + tx) * 4) as usize;
                let a = src[si + 3] as u32;
                if a == 0 {
                    continue;
                }
                if a == 255 {
                    dst[di] = src[si];
                    dst[di + 1] = src[si + 1];
                    dst[di + 2] = src[si + 2];
                    dst[di + 3] = 255;
                    continue;
                }
                let inv = 255 - a;
                dst[di] = (src[si] as u32 + dst[di] as u32 * inv / 255) as u8;
                dst[di + 1] = (src[si + 1] as u32 + dst[di + 1] as u32 * inv / 255) as u8;
                dst[di + 2] = (src[si + 2] as u32 + dst[di + 2] as u32 * inv / 255) as u8;
                dst[di + 3] = (a + dst[di + 3] as u32 * inv / 255) as u8;
            }
        }
    }

    /// Blend one straight-alpha pixel onto the premultiplied canvas.
    pub fn blend_pixel(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8, a: u8) {
        let y = y.saturating_sub(self.origin_y);
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || a == 0 {
            return;
        }
        let dst = self.pixmap.data_mut();
        let index = ((y as u32 * self.width + x as u32) * 4) as usize;
        let alpha = a as u32;
        let inv = 255 - alpha;
        dst[index] = ((r as u32 * alpha + dst[index] as u32 * inv) / 255) as u8;
        dst[index + 1] = ((g as u32 * alpha + dst[index + 1] as u32 * inv) / 255) as u8;
        dst[index + 2] = ((b as u32 * alpha + dst[index + 2] as u32 * inv) / 255) as u8;
        dst[index + 3] = (alpha + dst[index + 3] as u32 * inv / 255) as u8;
    }
}

pub fn round_rect(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<tiny_skia::Path> {
    let r = radius.max(0.0).min(w / 2.0).min(h / 2.0);
    let mut builder = PathBuilder::new();
    builder.move_to(x + r, y);
    builder.line_to(x + w - r, y);
    if r > 0.0 {
        builder.quad_to(x + w, y, x + w, y + r);
    }
    builder.line_to(x + w, y + h - r);
    if r > 0.0 {
        builder.quad_to(x + w, y + h, x + w - r, y + h);
    }
    builder.line_to(x + r, y + h);
    if r > 0.0 {
        builder.quad_to(x, y + h, x, y + h - r);
    }
    builder.line_to(x, y + r);
    if r > 0.0 {
        builder.quad_to(x, y, x + r, y);
    }
    builder.close();
    builder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_and_blends_inside_bounds_only() {
        let mut pixels = [0; 400];
        let mut canvas = Canvas::from_bytes(&mut pixels, 10, 10).unwrap();
        canvas.fill_rect(-5.0, -5.0, 40.0, 40.0, Rgba(255, 0, 0, 255));
        let pixel = &canvas.data()[0..4];
        assert_eq!(pixel, &[255, 0, 0, 255]);
        canvas.blend_pixel(-1, 0, 0, 255, 0, 255);
        canvas.blend_pixel(100, 100, 0, 255, 0, 255);
        assert_eq!(&canvas.data()[0..4], &[255, 0, 0, 255]);
        canvas.blend_pixel(0, 0, 0, 0, 255, 255);
        assert_eq!(&canvas.data()[0..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn borrowed_raster_channel_conversion_preserves_alpha() {
        let mut bytes = [0; 8];
        let mut canvas = Canvas::from_bytes(&mut bytes, 2, 1).unwrap();
        canvas.fill(Rgba(255, 64, 0, 255));
        canvas.swap_red_blue();
        assert_eq!(bytes, [0, 64, 255, 255, 0, 64, 255, 255]);
    }

    #[test]
    fn round_rect_path_exists_for_small_radius() {
        assert!(round_rect(0.0, 0.0, 10.0, 10.0, 20.0).is_some());
    }
}
