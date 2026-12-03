use or_particle_model::rules::EvolutionList;

pub const TOD_EVOLUTION_NAMES: &[&str] = &["timeofday", "tod", "time_of_day", "hour"];

/// How fast a running day goes: a whole one in 24 seconds.
const HOURS_PER_SECOND: f32 = 1.0;

#[derive(Debug, Clone)]
pub struct TimeOfDayDriver {
    pub hour: f32,
    pub enabled: bool,
    /// Whether the day runs.
    pub playing: bool,
    /// The whole days the running day has gone through, which the moon's phase and the clouds follow.
    pub days: f32,
}

impl Default for TimeOfDayDriver {
    fn default() -> Self {
        Self {
            hour: 12.0,
            enabled: true,
            playing: false,
            days: 0.0,
        }
    }
}

impl TimeOfDayDriver {
    pub fn set_hour(&mut self, h: f32) {
        self.hour = h.clamp(0.0, 24.0);
    }

    /// Let `seconds` of a running day go by: the hour moves on, and the day after the last hour is the next one.
    pub fn advance(&mut self, seconds: f32) {
        if !self.playing {
            return;
        }
        let hour = self.hour + seconds * HOURS_PER_SECOND;
        self.days += (hour / 24.0).floor();
        self.hour = hour.rem_euclid(24.0);
    }

    pub fn value(&self) -> f32 {
        (self.hour / 24.0).clamp(0.0, 1.0)
    }

    pub fn ambient_scales(&self) -> (f32, f32, bool) {
        let t = ((self.hour - 12.0) / 24.0) * std::f32::consts::TAU;
        let day = (t.cos() + 1.0) * 0.5;
        let natural = 0.05 + day * 0.95;
        let artificial = 0.1 + (1.0 - day) * 0.9;
        (natural, artificial, false)
    }

    pub(crate) fn apply(&self, list: &EvolutionList, evo_values: &mut [f32]) {
        if !self.enabled {
            return;
        }
        super::write_named_evolutions(list, TOD_EVOLUTION_NAMES, self.value(), evo_values);
    }
}
