//! The far lights a session hands the frames: those of the bodies in the forest that are lit in the hour, gathered again only when the hour or a body's count of lights changes.

use std::sync::Arc;

use or_world::contract::MapBody;
use or_world::model::{Light, Moment, SkyFacts};

/// The sky of the session's hour and its far lights with how many times they changed, as the frames take them.
#[derive(Clone)]
pub(super) struct Handed {
    pub(super) sky: Option<SkyFacts>,
    pub(super) lights: (u64, Arc<[Light]>),
}

impl Default for Handed {
    fn default() -> Self {
        Self {
            sky: None,
            lights: (0, Arc::from(Vec::new())),
        }
    }
}

impl Handed {
    /// Take what `from` holds, its lights only where they changed.
    pub(super) fn take(&mut self, from: &Self) {
        self.sky = from.sky;
        if self.lights.0 != from.lights.0 {
            self.lights.clone_from(&from.lights);
        }
    }
}

/// What the far lights of a turn were gathered for: the hour of the day, and each body with how many lights it states.
type LitFor = (u32, Vec<(u64, usize)>);

/// The far lights a session's thread gathered last, and how many times they changed.
#[derive(Default)]
pub(super) struct Gathered {
    was: Option<LitFor>,
    changed: u64,
}

impl Gathered {
    /// The far lights of `bodies` lit in the hour of `at` with their new number, where they changed since the last turn.
    pub(super) fn of(
        &mut self,
        bodies: &[(u64, Arc<dyn MapBody>)],
        at: &Moment,
    ) -> Option<(u64, Arc<[Light]>)> {
        let lights = lights_of(bodies, at, &mut self.was)?;
        self.changed += 1;
        Some((self.changed, lights))
    }
}

/// The far lights of `bodies` that are lit in the hour of `at`; `None` where they are those gathered for `was`.
fn lights_of(
    bodies: &[(u64, Arc<dyn MapBody>)],
    at: &Moment,
    was: &mut Option<LitFor>,
) -> Option<Arc<[Light]>> {
    let hour = at.hour_of_day();
    let stated = bodies.iter().map(|(key, body)| (*key, body.lights().len()));
    let now = (hour, stated.filter(|(_, lights)| *lights > 0).collect());
    if was.as_ref() == Some(&now) {
        return None;
    }
    *was = Some(now);
    let lit = |light: &&Light| light.hours & (1 << hour) != 0;
    let all = bodies.iter().flat_map(|(_, body)| body.lights());
    Some(all.filter(lit).copied().collect())
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use or_world::model::Instances;

    use super::*;

    /// A body of no node that states `0` as its far lights.
    struct Lit(Vec<Light>, or_world::model::Occluders);

    impl MapBody for Lit {
        fn nodes(&self) -> &[or_world::streaming::Node] {
            &[]
        }
        fn draws(&self, _: &Moment, _: &mut Vec<or_world::model::Draws>) {}
        fn lights(&self) -> &[Light] {
            &self.0
        }
        fn occluders(&self) -> &or_world::model::Occluders {
            &self.1
        }
        fn interiors(&self) -> &[or_world::model::InteriorPlaced] {
            &[]
        }
        fn lay(&self, _: &or_world::model::Drawn<'_>, _: &Moment, _: &mut Instances) {}
        fn bytes(&self) -> u64 {
            0
        }
    }

    #[test]
    fn the_far_lights_of_the_bodies_streamed_are_handed_for_the_hours_their_files_light_them_in() {
        let light = |x: f32, hours: u32| Light {
            kind: or_world::model::LightKind::Point,
            position: Vec3::new(x, 0.0, 0.0),
            direction: Vec3::ZERO,
            colour: [1.0, 0.5, 0.25],
            intensity: 1.0,
            range: 10.0,
            fade: (f32::MAX, f32::MAX),
            hours,
        };
        // One lit every hour and one from 20 h to 5 h, in one body; a second body states none.
        let by_night = 0b1111 << 20 | 0b11_1111;
        let lit = Lit(
            vec![
                light(1.0, or_world::model::EVERY_HOUR),
                light(2.0, by_night),
            ],
            Default::default(),
        );
        let dark = Lit(Vec::new(), Default::default());
        let bodies: Vec<(u64, Arc<dyn MapBody>)> = vec![(1, Arc::new(lit)), (2, Arc::new(dark))];
        let at = |hour: f32| Moment { hour, weather: 0 };
        let places = |lights: &[Light]| -> Vec<f32> {
            lights.iter().map(|light| light.position.x).collect()
        };
        let mut was = None;
        let midnight = lights_of(&bodies, &at(0.0), &mut was).expect("the first turn hands them");
        assert_eq!(places(&midnight), [1.0, 2.0]);
        assert_eq!(
            midnight[0].colour,
            [1.0, 0.5, 0.25],
            "as its file colours it"
        );
        // Nothing changed within the hour: the frames keep what they hold.
        assert!(lights_of(&bodies, &at(0.9), &mut was).is_none());
        // At noon the one lit by night is hidden.
        let noon = lights_of(&bodies, &at(12.0), &mut was).expect("another hour");
        assert_eq!(places(&noon), [1.0]);
        assert_eq!(
            places(&lights_of(&bodies, &at(20.0), &mut was).expect("the evening")),
            [1.0, 2.0]
        );
        // The body that states them leaves the forest, and its lights with it.
        let left = lights_of(&bodies[1..], &at(20.0), &mut was).expect("a body left");
        assert!(left.is_empty());
        // The thread numbers what it hands, and a frame takes the lights only where the number changed.
        let mut gathered = Gathered::default();
        let (first, lights) = gathered.of(&bodies, &at(0.0)).expect("the first turn");
        assert_eq!((first, lights.len()), (1, 2));
        assert!(gathered.of(&bodies, &at(0.5)).is_none());
        assert_eq!(
            gathered.of(&bodies, &at(12.0)).map(|(number, _)| number),
            Some(2)
        );
        let mut frames = Handed::default();
        frames.take(&Handed {
            sky: None,
            lights: (first, lights),
        });
        assert_eq!((frames.lights.0, frames.lights.1.len()), (1, 2));
    }
}
