use crate::behaviour::{order, BehaviourImpl, BehaviourParams};
use crate::point::PointBuffer;
use glam::Vec4;
use or_particle_model::behaviour::DecalBehaviour;
#[derive(Debug, Clone)]
pub struct DrawDecal {
    pub data: DecalBehaviour,
}

impl DrawDecal {
    pub fn from_data(data: DecalBehaviour) -> Self {
        Self { data }
    }
}

impl BehaviourImpl for DrawDecal {
    fn order(&self) -> f32 {
        order::DRAW_DECAL
    }
    fn name(&self) -> &'static str {
        "ptxu_Decal"
    }

    fn update_point(&self, idx: usize, buf: &mut PointBuffer, params: &BehaviourParams<'_>) {
        let dims = params.query_kpd(
            &self.data.dimensions_keyframes,
            buf.life_ratio[idx],
            Vec4::ONE,
        );
        let alpha = params
            .query_kpd(&self.data.alpha_keyframes, buf.life_ratio[idx], Vec4::ONE)
            .x;
        buf.dimensions[idx] = dims;
        buf.alpha_mult[idx] *= alpha;
    }
}
