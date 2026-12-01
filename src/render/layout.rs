// SPDX-License-Identifier: GPL-3.0-only
//! Geometric layout for the list and grid modes.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutKind {
    List,
    Grid,
}

#[derive(Debug, Clone)]
pub struct Geometry {
    pub header: Rect,
    pub content: Rect,
    pub row_height: f32,
    pub cell_width: f32,
    pub cell_height: f32,
    pub gap: f32,
    pub columns: usize,
    pub grid_area: Rect,
    pub preview: Option<Rect>,
}

pub struct Metrics {
    pub width: f32,
    pub height: f32,
    pub padding: f32,
    pub border: f32,
    pub font_size: f32,
    pub icon_size: f32,
    pub grid_size: f32,
    pub grid_label: f32,
    pub configured_columns: u32,
    pub gap: f32,
    pub grid_gap: f32,
    pub row_height: f32,
    pub preview_width: f32,
}

impl Geometry {
    pub fn list(metrics: &Metrics) -> Self {
        let inner_x = metrics.padding + metrics.border;
        let inner_y = metrics.padding + metrics.border;
        let inner_w = (metrics.width - inner_x * 2.0).max(1.0);
        let header_h = (metrics.font_size * 1.6).max(metrics.icon_size);
        let header = Rect {
            x: inner_x,
            y: inner_y,
            w: inner_w,
            h: header_h,
        };
        let gap = if metrics.gap > 0.0 {
            metrics.gap
        } else {
            (metrics.font_size * 0.5).max(6.0)
        };
        let content_y = header.y + header.h + gap;
        let content = Rect {
            x: inner_x,
            y: content_y,
            w: inner_w,
            h: (metrics.height - content_y - inner_y).max(1.0),
        };
        let row_height = if metrics.row_height > 0.0 {
            metrics.row_height.max(1.0)
        } else {
            (metrics.icon_size.max(metrics.font_size * 1.35) + gap).max(1.0)
        };
        Self {
            header,
            content,
            row_height,
            cell_width: inner_w,
            cell_height: row_height,
            // List rows are contiguous; the header gap is already included
            // in content_y. Only grid cells have an additional stride gap.
            gap: 0.0,
            columns: 1,
            grid_area: content,
            preview: None,
        }
    }

    pub fn grid(metrics: &Metrics) -> Self {
        let inner_x = metrics.padding + metrics.border;
        let inner_y = metrics.padding + metrics.border;
        let inner_w = (metrics.width - inner_x * 2.0).max(1.0);
        let header_h = (metrics.font_size * 1.6).max(metrics.icon_size);
        let header = Rect {
            x: inner_x,
            y: inner_y,
            w: inner_w,
            h: header_h,
        };
        let gap = if metrics.grid_gap > 0.0 {
            metrics.grid_gap
        } else {
            8.0f32.max(metrics.font_size * 0.5)
        };
        let content_y = header.y + header.h + gap;
        let content = Rect {
            x: inner_x,
            y: content_y,
            w: inner_w,
            h: (metrics.height - content_y - inner_y).max(1.0),
        };
        let cell_width = metrics.grid_size.max(32.0);
        let cell_height = cell_width + metrics.grid_label + gap;
        let preview_width =
            if metrics.preview_width > 0.0 && content.w > metrics.preview_width + 180.0 {
                Some(metrics.preview_width.min(content.w * 0.45))
            } else {
                None
            };
        let grid_width = preview_width
            .map(|preview| content.w - preview - gap)
            .unwrap_or(content.w);
        let grid_area = Rect {
            x: content.x,
            y: content.y,
            w: grid_width,
            h: content.h,
        };
        let preview = preview_width.map(|preview| Rect {
            x: grid_area.x + grid_area.w + gap,
            y: content.y,
            w: preview,
            h: content.h,
        });
        let columns = if metrics.configured_columns > 0 {
            metrics.configured_columns as usize
        } else {
            (((grid_area.w + gap) / (cell_width + gap)).floor() as usize).max(1)
        };
        let used_width = columns as f32 * cell_width + columns.saturating_sub(1) as f32 * gap;
        let offset = ((grid_area.w - used_width) / 2.0).max(0.0);
        let grid_area = Rect {
            x: grid_area.x + offset,
            y: grid_area.y,
            w: used_width.min(grid_area.w).max(1.0),
            h: grid_area.h,
        };
        Self {
            header,
            content,
            row_height: cell_height,
            cell_width,
            cell_height,
            gap,
            columns,
            grid_area,
            preview,
        }
    }

    pub fn visible_rows(&self) -> usize {
        (((self.content.h + self.gap) / (self.cell_height + self.gap)).floor() as usize).max(1)
    }

    pub fn visible_cells(&self) -> usize {
        self.visible_rows() * self.columns.max(1)
    }

    pub fn cell_rect(&self, index: usize, scroll: usize) -> Rect {
        let column = (index - scroll) % self.columns.max(1);
        let row = (index - scroll) / self.columns.max(1);
        Rect {
            x: self.grid_area.x + column as f32 * (self.cell_width + self.gap),
            y: self.content.y + row as f32 * (self.cell_height + self.gap),
            w: self.cell_width,
            h: self.cell_height,
        }
    }

    pub fn list_row_rect(&self, index: usize, scroll: usize) -> Rect {
        Rect {
            x: self.content.x,
            y: self.content.y + (index - scroll) as f32 * self.row_height,
            w: self.content.w,
            h: self.row_height,
        }
    }

    pub fn index_at(
        &self,
        x: f32,
        y: f32,
        scroll: usize,
        kind: LayoutKind,
        count: usize,
    ) -> Option<usize> {
        if !self.content.contains(x, y) {
            return None;
        }
        if kind == LayoutKind::Grid && !self.grid_area.contains(x, y) {
            return None;
        }
        match kind {
            LayoutKind::List => {
                let row = ((y - self.content.y) / self.row_height).floor() as usize;
                let index = scroll + row;
                (row < self.visible_rows() && index < count).then_some(index)
            }
            LayoutKind::Grid => {
                let column =
                    ((x - self.grid_area.x) / (self.cell_width + self.gap)).floor() as usize;
                if column >= self.columns {
                    return None;
                }
                let local_x = (x - self.grid_area.x) - column as f32 * (self.cell_width + self.gap);
                if local_x > self.cell_width {
                    return None;
                }
                let row = ((y - self.content.y) / (self.cell_height + self.gap)).floor() as usize;
                let index = scroll + row * self.columns + column;
                (index < count).then_some(index)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics {
            width: 640.0,
            height: 440.0,
            padding: 16.0,
            border: 2.0,
            font_size: 15.0,
            icon_size: 24.0,
            grid_size: 112.0,
            grid_label: 20.0,
            configured_columns: 0,
            gap: 8.0,
            grid_gap: 8.0,
            row_height: 0.0,
            preview_width: 0.0,
        }
    }

    #[test]
    fn list_geometry_is_inside_window() {
        let geometry = Geometry::list(&metrics());
        assert!(geometry.header.y > 0.0);
        assert!(geometry.content.y + geometry.content.h <= 440.0);
        assert!(geometry.row_height >= 24.0);
    }

    #[test]
    fn list_preview_keeps_every_matching_row_visible() {
        for scale in [1.0, 1.35, 2.0] {
            let mut m = metrics();
            m.row_height = 25.0 * scale;
            m.gap = 2.0 * scale;
            let mut g = Geometry::list(&m);
            for count in 1..=3 {
                g.content.h = count as f32 * g.row_height;
                assert_eq!(g.visible_rows(), count);
                for row in 0..count {
                    let rect = g.list_row_rect(row, 0);
                    assert_eq!(
                        g.index_at(
                            rect.x + 1.0,
                            rect.y + rect.h / 2.0,
                            0,
                            LayoutKind::List,
                            count
                        ),
                        Some(row)
                    );
                }
            }
        }
    }

    #[test]
    fn list_incomplete_row_is_not_clickable() {
        let mut g = Geometry::list(&metrics());
        g.content.h = 2.5 * g.row_height;
        assert_eq!(g.visible_rows(), 2);
        assert_eq!(
            g.index_at(
                g.content.x + 1.0,
                g.content.y + 2.25 * g.row_height,
                0,
                LayoutKind::List,
                10
            ),
            None
        );
    }

    #[test]
    fn grid_columns_fit_content() {
        let geometry = Geometry::grid(&metrics());
        assert!(geometry.columns >= 3);
        let last_x =
            geometry.content.x + geometry.columns as f32 * (geometry.cell_width + geometry.gap);
        assert!(last_x <= 640.0);
    }

    #[test]
    fn grid_hit_testing_maps_cells() {
        let geometry = Geometry::grid(&metrics());
        let first = geometry.cell_rect(0, 0);
        let index = geometry.index_at(first.x + 2.0, first.y + 2.0, 0, LayoutKind::Grid, 90);
        assert_eq!(index, Some(0));
        assert_eq!(
            geometry.index_at(
                geometry.content.x - 5.0,
                geometry.content.y,
                0,
                LayoutKind::Grid,
                90
            ),
            None
        );
    }

    #[test]
    fn list_hit_testing_maps_rows() {
        let geometry = Geometry::list(&metrics());
        let row = geometry.list_row_rect(3, 0);
        assert_eq!(
            geometry.index_at(row.x + 4.0, row.y + 4.0, 0, LayoutKind::List, 10),
            Some(3)
        );
        assert_eq!(
            geometry.index_at(row.x + 4.0, row.y + 4.0, 0, LayoutKind::List, 1),
            None
        );
    }
}
