//! The previews' shared playback position, range and loop mode, and in [`clock`] the frame clock and
//! random source a shots run fixes.

pub mod clock;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeRange {
    pub start: f32,
    pub end: f32,
}

impl TimeRange {
    pub const fn new(start: f32, end: f32) -> Self {
        Self { start, end }
    }

    pub const fn from_duration(duration: f32) -> Self {
        Self {
            start: 0.0,
            end: duration,
        }
    }

    pub fn span(&self) -> f32 {
        (self.end - self.start).max(0.0)
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn contains(&self, t: f32) -> bool {
        t >= self.start && t <= self.end
    }

    pub fn clamp(&self, t: f32) -> f32 {
        if self.is_empty() {
            self.start
        } else {
            t.clamp(self.start, self.end)
        }
    }

    pub fn ratio_of(&self, t: f32) -> f32 {
        let span = self.span();
        if span <= 0.0 {
            0.0
        } else {
            ((t - self.start) / span).clamp(0.0, 1.0)
        }
    }

    pub fn at_ratio(&self, ratio: f32) -> f32 {
        self.start + self.span() * ratio.clamp(0.0, 1.0)
    }

    pub fn clamped_into(self, outer: &TimeRange) -> Self {
        if outer.is_empty() {
            return Self::new(outer.start, outer.start);
        }
        let start = self.start.clamp(outer.start, outer.end);
        let end = self.end.clamp(start, outer.end);
        Self { start, end }
    }
}

impl Default for TimeRange {
    fn default() -> Self {
        Self::new(0.0, 0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoopMode {
    #[default]
    Off,
    Wrap,
}

impl LoopMode {
    pub fn from_bool(looping: bool) -> Self {
        if looping {
            LoopMode::Wrap
        } else {
            LoopMode::Off
        }
    }

    pub fn is_looping(self) -> bool {
        matches!(self, LoopMode::Wrap)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transport {
    pub time: f32,
    pub playing: bool,
    pub rate: f32,
    pub loop_mode: LoopMode,
    pub range: TimeRange,
    pub bounds: TimeRange,
    pub frame_rate: Option<f32>,
    pub seek_pending: Option<f32>,
}

impl Default for Transport {
    fn default() -> Self {
        let range = TimeRange::from_duration(5.0);
        Self {
            time: 0.0,
            playing: false,
            rate: 1.0,
            loop_mode: LoopMode::Wrap,
            range,
            bounds: range,
            frame_rate: None,
            seek_pending: None,
        }
    }
}

impl Transport {
    pub fn with_duration(duration: f32) -> Self {
        let range = TimeRange::from_duration(duration.max(0.0));
        Self {
            range,
            bounds: range,
            ..Default::default()
        }
    }

    pub fn play(&mut self) {
        self.playing = true;
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        self.playing = !self.playing;
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.seek(self.range.start);
    }

    pub fn seek(&mut self, t: f32) {
        let t = self.range.clamp(t).max(0.0);
        self.time = t;
        self.seek_pending = Some(t);
    }

    pub fn take_seek(&mut self) -> Option<f32> {
        self.seek_pending.take()
    }

    pub fn seek_ratio(&mut self, ratio: f32) {
        self.seek(self.range.at_ratio(ratio));
    }

    pub fn ratio(&self) -> f32 {
        self.range.ratio_of(self.time)
    }

    pub fn is_looping(&self) -> bool {
        self.loop_mode.is_looping()
    }

    pub fn set_looping(&mut self, looping: bool) {
        self.loop_mode = LoopMode::from_bool(looping);
    }

    pub fn set_duration(&mut self, duration: f32) {
        let range = TimeRange::from_duration(duration.max(0.0));
        self.bounds = range;
        self.range = range;
        self.time = range.clamp(self.time);
    }

    pub fn set_range(&mut self, range: TimeRange) {
        self.range = range.clamped_into(&self.bounds);
        self.time = self.range.clamp(self.time);
    }

    pub fn reset_range(&mut self) {
        self.range = self.bounds;
    }

    pub fn frame_step(&self) -> Option<f32> {
        self.frame_rate
            .filter(|fps| *fps > 0.0)
            .map(|fps| 1.0 / fps)
    }

    pub fn frame(&self) -> Option<f32> {
        self.frame_rate
            .filter(|fps| *fps > 0.0)
            .map(|fps| (self.time - self.bounds.start) * fps)
    }

    pub fn frame_count(&self) -> Option<f32> {
        self.frame_rate
            .filter(|fps| *fps > 0.0)
            .map(|fps| self.bounds.span() * fps)
    }

    pub fn step_frames(&mut self, frames: i32, fallback: f32) {
        if frames == 0 {
            return;
        }
        let delta = match self.frame_step() {
            Some(step) => step * frames as f32,
            None => fallback * frames as f32,
        };
        let target = self.time + delta;
        let span = self.range.span();
        if self.is_looping() && span > 0.0 {
            let wrapped = (target - self.range.start).rem_euclid(span) + self.range.start;
            self.seek(wrapped);
        } else {
            self.seek(target);
        }
    }

    /// Advance the playhead by `real_dt` seconds of wall clock and return the simulated
    /// delta that elapsed.
    ///
    /// ⚠ The two boundary cases are load-bearing for the particle simulation's
    /// replay accounting: on a wrap the caller gets the *pre-wrap* elapsed time
    /// so the residual is replayed inside the wrapped section, and on a clamp
    /// only the portion of `dt` that fit before the end.
    pub fn tick(&mut self, real_dt: f32) -> f32 {
        if !self.playing {
            return 0.0;
        }
        let dt = (real_dt * self.rate).max(0.0);
        let new_time = self.time + dt;
        let end = self.range.end;
        let start = self.range.start;
        let span = self.range.span();

        if span <= 0.0 || new_time < end {
            self.time = new_time;
            return dt;
        }

        if self.is_looping() {
            let wrapped = start + (new_time - end);
            self.time = wrapped;
            self.seek_pending = Some(wrapped);
            span + (wrapped - start)
        } else {
            self.time = end;
            self.playing = false;
            end - (new_time - dt)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looping_wraps_at_range_end_and_flags_a_seek() {
        let mut t = Transport {
            playing: true,
            ..Transport::with_duration(1.0)
        };
        t.set_looping(true);
        let _ = t.tick(0.7);
        let _ = t.tick(0.5);
        assert!(t.time < 1.0);
        assert!(t.seek_pending.is_some());
    }

    #[test]
    fn nonlooping_tick_returns_only_the_dt_that_fit() {
        let mut t = Transport {
            playing: true,
            time: 0.8,
            ..Transport::with_duration(1.0)
        };
        t.set_looping(false);
        let elapsed = t.tick(0.5);
        assert!((elapsed - 0.2).abs() < 1e-5, "elapsed was {elapsed}");
    }

    #[test]
    fn stepping_back_from_zero_wraps_when_looping() {
        let mut t = Transport {
            frame_rate: Some(10.0),
            ..Transport::with_duration(1.0)
        };
        t.set_looping(true);
        t.seek(0.0);
        t.step_frames(-1, 0.1);
        assert!((t.time - 0.9).abs() < 1e-5, "time was {}", t.time);
    }
}
