use or_simulation::PtfxManager;

#[derive(Debug, Clone)]
pub struct LodDistanceDriver {
    pub value: f32,
    pub enabled: bool,
}

impl Default for LodDistanceDriver {
    fn default() -> Self {
        Self {
            value: 1.0,
            enabled: false,
        }
    }
}

impl LodDistanceDriver {
    pub fn apply(&self, manager: &mut PtfxManager) {
        manager.env.lod_distance_override = if self.enabled {
            Some(self.value.clamp(0.0, 1.0))
        } else {
            None
        };
    }
}
