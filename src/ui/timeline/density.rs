//! Per-pixel event density, for when there are more keys than pixels.
//!
//! Above a keys-per-pixel threshold the timeline stops drawing keys and paints
//! one mesh whose cost is proportional to pixels: event times are bucketed into
//! one bin per pixel column, blurred so a sparse region does not alias into a
//! dotted line, and normalized. egui rebuilds every widget every frame, and a
//! 600-frame clip across 300 bones is roughly 180,000 glyphs per frame.
//!
//! ⚠ Normalization is against a *smoothed running maximum* rather than this
//! frame's peak: the instantaneous peak makes the whole graph flicker in
//! brightness while panning, because the tallest column keeps changing.
//! Carrying the previous maximum forward with exponential smoothing follows
//! Rerun's `data_density_graph`, at the cost of a one-frame lag.

use egui::{Color32, Mesh, Painter, Rect, Shape};

pub const DENSITY_THRESHOLD: f32 = 1.0;

const BLUR_RADIUS: usize = 2;

const MAX_SMOOTHING: f32 = 0.9;

#[derive(Debug, Default, Clone)]
pub struct DensityGraph {
    bins: Vec<f32>,
    blurred: Vec<f32>,
    running_max: f32,
}

impl DensityGraph {
    pub fn should_aggregate(key_count: usize, pixel_width: f32) -> bool {
        if pixel_width <= 0.0 {
            return false;
        }
        key_count as f32 / pixel_width > DENSITY_THRESHOLD
    }

    fn begin(&mut self, width: usize) {
        self.bins.clear();
        self.bins.resize(width, 0.0);
    }

    fn add(&mut self, x: f32) {
        if self.bins.is_empty() || !x.is_finite() {
            return;
        }
        let last = self.bins.len() - 1;
        if x < -1.0 || x > last as f32 + 1.0 {
            return;
        }
        let floor = x.floor();
        let fraction = x - floor;
        let low = floor as isize;
        if low >= 0 && (low as usize) <= last {
            self.bins[low as usize] += 1.0 - fraction;
        }
        let high = low + 1;
        if high >= 0 && (high as usize) <= last {
            self.bins[high as usize] += fraction;
        }
    }

    fn blur(&mut self) {
        let width = self.bins.len();
        self.blurred.clear();
        self.blurred.resize(width, 0.0);
        if width == 0 {
            return;
        }
        let radius = BLUR_RADIUS.min(width);
        let window = (radius * 2 + 1) as f32;
        for i in 0..width {
            let mut sum = 0.0;
            for offset in 0..=(radius * 2) {
                let index = i as isize + offset as isize - radius as isize;
                if index >= 0 && (index as usize) < width {
                    sum += self.bins[index as usize];
                }
            }
            self.blurred[i] = sum / window;
        }
    }

    fn normalize_against(&mut self) -> Option<f32> {
        let peak = self
            .blurred
            .iter()
            .copied()
            .fold(0.0f32, |acc, v| acc.max(v));
        if peak <= 0.0 && self.running_max <= 0.0 {
            return None;
        }
        self.running_max = if peak > self.running_max {
            peak
        } else {
            self.running_max * MAX_SMOOTHING + peak * (1.0 - MAX_SMOOTHING)
        };
        if self.running_max <= 0.0 {
            None
        } else {
            Some(self.running_max)
        }
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        rect: Rect,
        screen_positions: impl IntoIterator<Item = f32>,
        colour: Color32,
    ) -> bool {
        let width = rect.width().floor().max(0.0) as usize;
        if width == 0 || rect.height() <= 0.0 {
            return false;
        }
        self.begin(width);
        for x in screen_positions {
            self.add(x - rect.min.x);
        }
        self.blur();
        let Some(max) = self.normalize_against() else {
            return false;
        };

        let mut mesh = Mesh::default();
        for (index, value) in self.blurred.iter().enumerate() {
            let normalized = (value / max).clamp(0.0, 1.0);
            if normalized <= 0.0 {
                continue;
            }
            let height = (rect.height() * normalized).max(1.0);
            let x = rect.min.x + index as f32;
            let column = Rect::from_min_max(
                egui::pos2(x, rect.max.y - height),
                egui::pos2(x + 1.0, rect.max.y),
            );
            let alpha = (60.0 + 195.0 * normalized) as u8;
            mesh.add_colored_rect(column, colour.gamma_multiply(alpha as f32 / 255.0));
        }
        if mesh.is_empty() {
            return false;
        }
        painter.add(Shape::mesh(mesh));
        true
    }
}
