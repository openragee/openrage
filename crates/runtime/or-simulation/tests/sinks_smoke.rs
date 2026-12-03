mod synthetic;

use glam::{Mat3, Mat4, Vec3, Vec4};
use or_particle_model::behaviour::{FogVolumeBehaviour, LightBehaviour, LiquidBehaviour};
use or_simulation::{
    behaviour::{AttractorGeometry, BehaviourImpl, BehaviourParams, EmitSink},
    behaviours::{DrawFogVolume, DrawLight, Liquid},
    point::{PointBuffer, PointFlags},
    random::RandomTable,
    random_table::PtxRandomTable,
    sinks::{AudioEvent, AudioSink, FogVolumeInfo, FogVolumeSink, LightInfo, LightSink, PtfxSinks},
};
use std::sync::Mutex;

#[derive(Debug, Default)]
struct CountingSink {
    fog: Mutex<Vec<FogVolumeInfo>>,
    light: Mutex<Vec<LightInfo>>,
    audio: Mutex<Vec<String>>,
}
impl FogVolumeSink for CountingSink {
    fn add_fog_volume(&self, info: FogVolumeInfo) {
        self.fog.lock().unwrap().push(info);
    }
}
impl LightSink for CountingSink {
    fn add_light(&self, info: LightInfo) {
        self.light.lock().unwrap().push(info);
    }
}
impl AudioSink for CountingSink {
    fn on_event(&self, event: AudioEvent<'_>) {
        let s = match event {
            AudioEvent::Start { name, .. } => format!("start:{name}"),
            AudioEvent::Stop { name, .. } => format!("stop:{name}"),
            AudioEvent::Recycle { name, .. } => format!("recycle:{name}"),
        };
        self.audio.lock().unwrap().push(s);
    }
}

fn one_alive_point() -> PointBuffer {
    let mut buf = PointBuffer::default();
    let _ = buf.spawn(0);
    buf.curr_pos[0] = Vec3::new(1.0, 2.0, 3.0);
    buf.curr_vel[0] = Vec3::new(0.5, 0.0, 0.0);
    buf.life_ratio[0] = 0.3;
    buf.one_over_life[0] = 0.5;
    buf.color[0] = Vec4::ONE;
    buf.dimensions[0] = Vec4::ONE;
    buf.alpha_mult[0] = 1.0;
    buf.flags[0].remove(PointFlags::IS_BEING_INITIALISED);
    buf
}

fn make_params<'a>(
    rule: &'a or_io::gta5::particle::PtxParticleRule<or_io::decl::Gen8>,
    eff: &'a or_io::gta5::particle::PtxEffectRule<or_io::decl::Gen8>,
    em: &'a or_io::gta5::particle::PtxEmitterRule,
    rand: &'a RandomTable,
    ptx: &'a PtxRandomTable,
    evo: &'a [f32],
    sinks: PtfxSinks<'a>,
) -> BehaviourParams<'a> {
    BehaviourParams {
        dt: 1.0 / 60.0,
        effect_time_ratio: 0.0,
        emitter_time_ratio: 0.0,
        effect_zoom: 1.0,
        emitter_zoom: 1.0,
        effect_matrix: Mat4::IDENTITY,
        emitter_matrix: Mat4::IDENTITY,
        effect_velocity: Vec3::ZERO,
        emitter_velocity: Vec3::ZERO,
        gravity: 0.0,
        wind_velocity: Vec3::ZERO,
        random: rand,
        ptx_random_table: ptx,
        evo_list: None,
        evo_values: evo,
        particle_rule: rule,
        shader_vars: &[],
        effect_rule: eff,
        emitter_rule: em,
        camera_pos: Vec3::ZERO,
        camera_basis: Mat3::IDENTITY,
        emitter_colour_tint: Vec4::ONE,
        emitter_attractor_pos: Vec3::ZERO,
        attractor_geometry: AttractorGeometry::default(),
        effect_colour_tint_override: Vec4::ONE,
        effect_rgba_rand_index: 0,
        collision_bvh: None,
        river_field: None,
        wind_field: None,
        wall_time_seconds: 0.0,
        real_dt: 1.0 / 60.0,
        water_field: None,
        water_z_camera: 0.0,
        air_resistance: 1.0,
        lod_alpha_mult: 1.0,
        sinks,
        effect_spawner_trigger_ratio: -1.0,
    }
}

#[test]
fn a_liquid_that_collides_is_drained_as_an_emit_where_it_struck() {
    let mut buf = one_alive_point();
    buf.flags[0].insert(PointFlags::HAS_COLLIDED);
    buf.coln_pos[0] = Vec3::new(2.0, 3.0, 4.0);
    buf.coln_normal[0] = Vec3::Z;
    buf.curr_vel[0] = Vec3::new(5.0, 0.0, 0.0);
    let pr = or_io::gta5::particle::PtxParticleRule::<or_io::decl::Gen8>::default();
    let ef = or_io::gta5::particle::PtxEffectRule::<or_io::decl::Gen8>::default();
    let em = or_io::gta5::particle::PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx = PtxRandomTable::default();
    let evo: Vec<f32> = vec![];
    let params = make_params(&pr, &ef, &em, &rand, &ptx, &evo, PtfxSinks::none());
    let beh = Liquid::from_data(LiquidBehaviour::default());
    beh.update_point(0, &mut buf, &params);
    let mut drained = EmitSink::default();
    beh.drain_emits(&mut drained);
    let [emit] = drained.liquid[..] else {
        panic!("one emit expected: {:?}", drained.liquid);
    };
    assert_eq!(emit.pos, Vec3::new(2.0, 3.0, 4.0));
    assert_eq!(emit.normal, Vec3::Z);
}

/// A curve that holds `value` for the whole of a life.
fn held(value: [f32; 4]) -> Option<or_particle_model::keyframe::KeyframePropData> {
    Some(or_particle_model::keyframe::KeyframePropData {
        entries: vec![or_io::gta5::particle::RawKeyframeEntry {
            time: [0.0; 4],
            value,
        }],
        property_id: 0,
        rand_index: 0,
        invert_bias_link: 0,
    })
}

fn fog_of(data: FogVolumeBehaviour) -> Vec<FogVolumeInfo> {
    fog_of_particle(data, Vec4::ONE)
}

/// [`fog_of`] for a particle of `colour`.
fn fog_of_particle(data: FogVolumeBehaviour, colour: Vec4) -> Vec<FogVolumeInfo> {
    let sink = CountingSink::default();
    let mut buf = one_alive_point();
    buf.color[0] = colour;
    let pr = or_io::gta5::particle::PtxParticleRule::<or_io::decl::Gen8>::default();
    let ef = or_io::gta5::particle::PtxEffectRule::<or_io::decl::Gen8>::default();
    let em = or_io::gta5::particle::PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx = PtxRandomTable::default();
    let evo: Vec<f32> = vec![];
    let bundle = PtfxSinks {
        fog_volume: Some(&sink),
        light: None,
        audio: None,
    };
    let params = make_params(&pr, &ef, &em, &rand, &ptx, &evo, bundle);
    DrawFogVolume::from_data(data).update_point(0, &mut buf, &params);
    let made = sink.fog.lock().unwrap().clone();
    made
}

#[test]
fn a_fog_volume_with_no_range_or_no_density_is_not_one() {
    for density_range in [[0.8, 0.8, 0.0, 0.0], [0.0, 0.0, 12.0, 12.0]] {
        let made = fog_of(FogVolumeBehaviour {
            density_range_keyframes: held(density_range),
            ..FogVolumeBehaviour::default()
        });
        assert!(made.is_empty(), "{density_range:?}: {made:?}");
    }
}

fn light_of(data: LightBehaviour, effect: Mat4, emitter: Mat4) -> Vec<LightInfo> {
    let sink = CountingSink::default();
    let mut buf = one_alive_point();
    let pr = or_io::gta5::particle::PtxParticleRule::<or_io::decl::Gen8>::default();
    let ef = or_io::gta5::particle::PtxEffectRule::<or_io::decl::Gen8>::default();
    let em = or_io::gta5::particle::PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx = PtxRandomTable::default();
    let evo: Vec<f32> = vec![];
    let bundle = PtfxSinks {
        fog_volume: None,
        light: Some(&sink),
        audio: None,
    };
    let mut params = make_params(&pr, &ef, &em, &rand, &ptx, &evo, bundle);
    params.effect_matrix = effect;
    params.emitter_matrix = emitter;
    DrawLight::from_data(data).update_point(0, &mut buf, &params);
    let made = sink.light.lock().unwrap().clone();
    made
}

fn lamp(light_type: u32) -> LightBehaviour {
    LightBehaviour {
        intensity_keyframes: held([2.0, 2.0, 4.0, 4.0]),
        range_keyframes: held([6.0, 6.0, 35.0, 35.0]),
        light_type,
        ..LightBehaviour::default()
    }
}

#[test]
fn a_spot_light_points_along_the_axis_its_type_names_and_opens_by_the_angle_its_range_curve_states()
{
    let turned = Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let emitter = Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
    // Types one to three follow the effect's axes, four to six the emitter's
    for (light_type, from, want) in [
        (1, turned, Vec3::Y),
        (2, turned, -Vec3::X),
        (3, turned, Vec3::Z),
        (4, emitter, Vec3::X),
        (5, emitter, Vec3::Z),
        (6, emitter, -Vec3::Y),
    ] {
        let (effect, emitter) = if light_type < 4 {
            (from, Mat4::IDENTITY)
        } else {
            (Mat4::IDENTITY, from)
        };
        let [light] = light_of(lamp(light_type), effect, emitter)[..] else {
            panic!("one light expected");
        };
        assert!(
            (light.direction - want).length() < 1e-5,
            "type {light_type}: {:?}",
            light.direction
        );
        assert_eq!(light.cone_half_angle, 35.0, "type {light_type}");
    }
}
