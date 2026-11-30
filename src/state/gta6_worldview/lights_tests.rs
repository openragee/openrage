use super::*;
use lights_lod::Distant;
use or_io::gta6::map::light_ext::{Light, LightKind};

const ALL_HOURS: u32 = 0x00FF_FFFF;

const REACH: LodReach = LodReach {
    range: [500.0; 3],
    fadeout: [100.0; 3],
};

fn placed_at(x: f32) -> Lamp {
    Lamp {
        light: Light {
            kind: LightKind::Point,
            position: [x, 0.0, 0.0],
            direction: [0.0, 0.0, -1.0],
            colour: [1.0; 3],
            intensity: 10.0,
            radius: 5.0,
            falloff_exponent: 8.0,
            hours: ALL_HOURS,
            flags: 0,
            cone_inner: 0.0,
            cone_outer: 0.0,
            length: 0.0,
            corona: [0.0; 3],
        },
        reach: None,
        room: None,
    }
}

fn lod_map(parent: u32, falloff: &[f32]) -> MapLights {
    let n = falloff.len();
    MapLights {
        parent,
        placed: Vec::new(),
        inside: Vec::new(),
        rooms: HashMap::new(),
        lod: MapLod {
            direction: vec![[0.0, 0.0, -1.0]; n],
            falloff: falloff.to_vec(),
            falloff_exponent: vec![1.0; n],
            cone_inner: vec![0; n],
            cone_outer: vec![0; n],
            ..MapLod::default()
        },
    }
}

/// A map of distant lights of type point at `xs`, which also places a light of its own at 200.
fn distant_map(xs: &[f32]) -> MapLights {
    let light = |x: &f32| Distant {
        position: [*x, 0.0, 0.0],
        rgb: [255, 0, 51],
        intensity: 80.0,
        light_type: 1,
        flags: 0,
    };
    MapLights {
        lod: MapLod {
            distant: xs.iter().map(light).collect(),
            ..MapLod::default()
        },
        placed: vec![placed_at(200.0)],
        ..MapLights::default()
    }
}

#[test]
fn lists_that_do_not_pair_light_for_light_draw_nothing() {
    let alone = HashMap::from([(7, lod_map(8, &[3.0]))]);
    assert!(lamps_of(&alone, &REACH, &mut HashMap::new()).is_empty());
    let uneven = HashMap::from([(7, lod_map(8, &[3.0])), (8, distant_map(&[1.0, 2.0]))]);
    assert_eq!(
        lamps_of(&uneven, &REACH, &mut HashMap::new()).len(),
        1,
        "the placed light alone"
    );
}
