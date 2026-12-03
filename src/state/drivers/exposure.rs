use or_particle_model::rules::EvolutionList;

pub const EXPOSURE_EVOLUTION_NAMES: &[&str] = &["exposure", "hdrexposure", "luminance"];

pub const DEFAULT_EXPOSURE: f32 = 0.5;

#[derive(Debug, Clone)]
pub struct ExposureDriver {
    pub value: f32,
    pub enabled: bool,
}

impl Default for ExposureDriver {
    fn default() -> Self {
        Self {
            value: DEFAULT_EXPOSURE,
            enabled: true,
        }
    }
}

impl ExposureDriver {
    pub fn set_value(&mut self, v: f32) {
        self.value = v.clamp(0.0, 1.0);
    }

    pub(crate) fn apply(&self, list: &EvolutionList, evo_values: &mut [f32]) {
        if !self.enabled {
            return;
        }
        super::write_named_evolutions(list, EXPOSURE_EVOLUTION_NAMES, self.value, evo_values);
    }
}
