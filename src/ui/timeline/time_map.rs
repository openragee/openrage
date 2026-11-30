use or_transport::TimeRange;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeMap {
    view: TimeRange,
    screen_min: f32,
    screen_max: f32,
}

// The timeline is a widget shared by the particle and animation timelines, so
// what it offers stays whether both callers use it today or not. ⚠ The allow
// covers the whole block; narrow it to the item if one arrives that the widget
// does not offer.
#[allow(dead_code)]
impl TimeMap {
    pub const MIN_SPAN: f32 = 1e-4;

    pub fn new(view: TimeRange, screen_min: f32, screen_max: f32) -> Self {
        Self {
            view,
            screen_min,
            screen_max: screen_max.max(screen_min),
        }
    }

    pub fn fit(bounds: TimeRange, screen_min: f32, screen_max: f32) -> Self {
        Self::new(bounds, screen_min, screen_max)
    }

    pub fn view(&self) -> TimeRange {
        self.view
    }

    pub fn screen_min(&self) -> f32 {
        self.screen_min
    }

    pub fn screen_max(&self) -> f32 {
        self.screen_max
    }

    pub fn screen_width(&self) -> f32 {
        self.screen_max - self.screen_min
    }

    pub fn pixels_per_second(&self) -> f32 {
        let span = self.view.span();
        if span <= 0.0 || self.screen_width() <= 0.0 {
            0.0
        } else {
            self.screen_width() / span
        }
    }

    pub fn seconds_per_pixel(&self) -> f32 {
        let width = self.screen_width();
        if width <= 0.0 {
            0.0
        } else {
            self.view.span() / width
        }
    }

    pub fn time_to_x(&self, time: f32) -> f32 {
        let span = self.view.span();
        if span <= 0.0 {
            return self.screen_min;
        }
        self.screen_min + (time - self.view.start) / span * self.screen_width()
    }

    pub fn x_to_time(&self, x: f32) -> f32 {
        let width = self.screen_width();
        if width <= 0.0 {
            return self.view.start;
        }
        self.view.start + (x - self.screen_min) / width * self.view.span()
    }

    pub fn is_visible(&self, time: f32) -> bool {
        self.view.contains(time)
    }

    pub fn pan(&self, delta_px: f32) -> Self {
        let seconds = delta_px * self.seconds_per_pixel();
        Self {
            view: TimeRange::new(self.view.start - seconds, self.view.end - seconds),
            ..*self
        }
    }

    pub fn zoom_at(&self, anchor_px: f32, factor: f32) -> Self {
        if !(factor.is_finite() && factor > 0.0) {
            return *self;
        }
        let anchor_time = self.x_to_time(anchor_px);
        let span = self.view.span();
        if span <= 0.0 {
            return *self;
        }
        let new_span = (span / factor).max(Self::MIN_SPAN);
        let fraction = if span > 0.0 {
            ((anchor_time - self.view.start) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let start = anchor_time - fraction * new_span;
        Self {
            view: TimeRange::new(start, start + new_span),
            ..*self
        }
    }

    pub fn clamped_to(&self, bounds: TimeRange) -> Self {
        if bounds.is_empty() {
            return *self;
        }
        let span = self.view.span();
        if span >= bounds.span() {
            return Self {
                view: bounds,
                ..*self
            };
        }
        let mut start = self.view.start;
        if start < bounds.start {
            start = bounds.start;
        }
        if start + span > bounds.end {
            start = bounds.end - span;
        }
        Self {
            view: TimeRange::new(start, start + span),
            ..*self
        }
    }

    pub fn zoom_to(&self, range: TimeRange, margin_fraction: f32) -> Self {
        if range.is_empty() {
            return *self;
        }
        let margin = range.span() * margin_fraction.max(0.0);
        Self {
            view: TimeRange::new(range.start - margin, range.end + margin),
            ..*self
        }
    }

    pub fn with_screen(&self, screen_min: f32, screen_max: f32) -> Self {
        Self::new(self.view, screen_min, screen_max)
    }
}
