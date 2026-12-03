#![allow(clippy::field_reassign_with_default)]

use glam::{Mat4, Vec3, Vec4};
use or_io::decl::Gen8;
use or_io::gta5::particle::{PtxEffectRule, PtxEmitterRule, PtxParticleRule};
use or_simulation::behaviour::{AttractorGeometry, BehaviourImpl, BehaviourParams};
use or_simulation::behaviours::{Age, Pause};
use or_simulation::point::{PointBuffer, PointFlags};
use or_simulation::random::RandomTable;
use or_simulation::random_table::PtxRandomTable;
fn one_point(life_ratio: f32) -> PointBuffer {
    let mut buf = PointBuffer::default();
    buf.spawn(0);
    buf.life_ratio[0] = life_ratio;
    buf.emitter_life_ratio[0] = life_ratio;
    buf.one_over_life[0] = 1.0;
    buf.playback_rate[0] = 1.0;
    buf.flags[0].remove(PointFlags::IS_BEING_INITIALISED);
    buf
}

fn make_params<'a>(
    rule: &'a PtxParticleRule<Gen8>,
    effect: &'a PtxEffectRule<Gen8>,
    emitter: &'a PtxEmitterRule,
    rand: &'a RandomTable,
    ptx_table: &'a PtxRandomTable,
    dt: f32,
) -> BehaviourParams<'a> {
    BehaviourParams {
        dt,
        effect_time_ratio: 0.5,
        emitter_time_ratio: 0.5,
        effect_zoom: 1.0,
        emitter_zoom: 1.0,
        effect_matrix: Mat4::IDENTITY,
        emitter_matrix: Mat4::IDENTITY,
        effect_velocity: Vec3::ZERO,
        emitter_velocity: Vec3::ZERO,
        gravity: 0.0,
        wind_velocity: Vec3::ZERO,
        random: rand,
        ptx_random_table: ptx_table,
        evo_list: None,
        evo_values: &[],
        particle_rule: rule,
        shader_vars: &[],
        effect_rule: effect,
        emitter_rule: emitter,
        camera_pos: Vec3::ZERO,
        camera_basis: glam::Mat3::IDENTITY,
        emitter_colour_tint: Vec4::ONE,
        emitter_attractor_pos: Vec3::ZERO,
        attractor_geometry: AttractorGeometry::default(),
        effect_colour_tint_override: Vec4::ONE,
        effect_rgba_rand_index: 0,
        collision_bvh: None,
        river_field: None,
        wind_field: None,
        wall_time_seconds: 0.0,
        real_dt: dt,
        water_field: None,
        water_z_camera: 0.0,
        air_resistance: 1.0,
        lod_alpha_mult: 1.0,
        sinks: or_simulation::PtfxSinks::none(),
        effect_spawner_trigger_ratio: -1.0,
    }
}

#[test]
fn age_advances_life_by_one_over_life_times_dt() {
    let buf = one_point(0.0);
    let particle_life = 2.0_f32;
    let mut buf2 = buf.clone();
    buf2.one_over_life[0] = 1.0 / particle_life;
    buf2.playback_rate[0] = 2.0;
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let emitter = PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 0.5);
    let age = Age::from_data(or_particle_model::behaviour::AgeBehaviour::default());
    age.update_point(0, &mut buf2, &params);
    assert!(
        (buf2.life_ratio[0] - 0.25).abs() < 1e-5,
        "got {}",
        buf2.life_ratio[0]
    );
}

#[test]
fn pause_clamps_life_on_transition_frame() {
    let mut buf = one_point(0.6);
    let mut data = or_particle_model::behaviour::PauseBehaviour::default();
    data.pause_life_ratio = 0.5;
    data.unpause_time = 100.0;
    let p = Pause::from_data(data);
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let emitter = PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 0.016);
    p.update_point(0, &mut buf, &params);
    assert!(buf.flags[0].contains(PointFlags::LIFE_PAUSED));
    assert!(
        (buf.life_ratio[0] - 0.5).abs() < 1e-5,
        "life not clamped: {}",
        buf.life_ratio[0]
    );
}

#[test]
fn ptx_random_table_cursor_wraps_at_256() {
    let table = PtxRandomTable::default();
    table.set_cursor(254);
    assert_eq!(table.next_index(), 254);
    assert_eq!(table.next_index(), 255);
    assert_eq!(table.next_index(), 0);
    assert_eq!(table.next_index(), 1);
}

use or_io::gta5::particle::ReferenceSpace;
use or_particle_model::behaviour::{WindBehaviour, ZCullingBehaviour};
use or_simulation::behaviours::{Dampening, Wind, ZCulling};
fn zcull_data(mode: u32, refspace: ReferenceSpace) -> ZCullingBehaviour {
    let mut d = ZCullingBehaviour::default();
    d.mode = mode;
    d.reference_space = refspace;
    d
}

#[test]
fn zcull_cull_under_kills_below_world_plane() {
    let zc = ZCulling::from_data(zcull_data(0, ReferenceSpace::WORLD));
    let mut buf = one_point(0.0);
    buf.curr_pos[0] = Vec3::new(0.0, 0.0, -1.0);
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let emitter = PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 1.0 / 60.0);
    zc.update_point(0, &mut buf, &params);
    assert!(
        buf.is_dead[0],
        "particle below plane should die in CULL_UNDER"
    );
}

#[test]
fn wind_outside_low_lod_is_no_op() {
    let mut buf = one_point(0.5);
    buf.curr_pos[0] = Vec3::new(100.0, 0.0, 0.0);
    let initial_vel = Vec3::new(2.0, 0.0, 0.0);
    buf.curr_vel[0] = initial_vel;
    let mut data = WindBehaviour::default();
    data.high_lod_range = 5.0;
    data.low_lod_range = 10.0;
    let w = Wind::from_data(data);
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let emitter = PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let mut params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 1.0 / 60.0);
    params.wind_velocity = Vec3::new(50.0, 0.0, 0.0);
    params.camera_pos = Vec3::ZERO;
    w.update_point(0, &mut buf, &params);
    assert_eq!(
        buf.curr_vel[0], initial_vel,
        "particle outside low_lod_range must not be touched by wind"
    );
}

use or_particle_model::behaviour::DampeningBehaviour as DampB;

#[test]
fn dampening_effect_space_scales_matrix_columns_not_vector() {
    use glam::EulerRot;
    let mut buf = one_point(0.5);
    buf.curr_vel[0] = Vec3::new(5.0, 0.0, 0.0);
    let mut data = DampB::default();
    data.xyz_min = or_particle_model::domain::Vec3::new(0.0, 1.0, 0.0);
    data.xyz_max = or_particle_model::domain::Vec3::new(0.0, 1.0, 0.0);
    data.reference_space = ReferenceSpace::EFFECT;
    data.enable_air_resistance = false;
    let d = Dampening::from_data(data);
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let mut emitter = PtxEmitterRule::default();
    emitter.dampening_scalar_kfp = or_particle_model::keyframe::constant([100.0; 4]);
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let mut params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 0.1);
    params.effect_matrix = Mat4::from_euler(EulerRot::ZYX, std::f32::consts::FRAC_PI_2, 0.0, 0.0);
    d.update_point(0, &mut buf, &params);
    assert!(
        buf.curr_vel[0].x.abs() < 5.0,
        "EFFECT-space damping must shrink world X, got {}",
        buf.curr_vel[0].x
    );
}

#[test]
fn update_culled_effect_freezes_clock() {
    use or_simulation::EffectInst;
    let mut rule = PtxEffectRule::<Gen8>::default();
    rule.duration_min = 1.0;
    rule.duration_max = 1.0;
    rule.distance_culling_cull_dist = 1.0;
    rule.update_when_distance_culled = or_io::decl::Bool8::new(false);
    rule.emit_when_distance_culled = or_io::decl::Bool8::new(false);
    let mut eff = EffectInst::new(rule, vec![]);
    let random = RandomTable::default();
    let ptx = PtxRandomTable::default();
    eff.set_camera_pos(Vec3::new(100.0, 0.0, 0.0));
    eff.update_with_world(0.5, &random, &ptx, 0.0, Vec3::ZERO, None, None);
    assert!(eff.is_update_culled, "should be update-culled");
    assert!(
        eff.time_seconds < 1e-5,
        "engine: culled effect freezes; expected time_seconds = 0, got {}",
        eff.time_seconds
    );
}

#[test]
fn size_sprite_tblr_layout_matches_engine_swizzle() {
    use or_io::gta5::particle::KeyframeMode;
    use or_particle_model::behaviour::SizeBehaviour;
    use or_simulation::behaviours::Size as SizeSim;
    let mut buf = one_point(0.5);
    buf.curr_vel[0] = Vec3::ZERO;
    let mut data = SizeBehaviour::default();
    data.is_proportional = true;
    data.keyframe_mode = KeyframeMode::Point;
    data.whd_min_keyframes = Some(or_particle_model::KeyframePropData {
        entries: vec![or_io::gta5::particle::RawKeyframeEntry {
            time: [0.0, 0.0, 0.0, 0.0],
            value: [4.0, 8.0, 0.0, 0.0],
        }],
        ..Default::default()
    });
    data.whd_max_keyframes = data.whd_min_keyframes.clone();
    let s = SizeSim::from_data(data);
    let mut rule = PtxParticleRule::default();
    rule.draw_type = 0;
    let effect = PtxEffectRule::default();
    let mut emitter = PtxEmitterRule::default();
    emitter.size_scalar_kfp = or_particle_model::keyframe::constant([100.0; 4]);
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 0.016);
    s.update_point(0, &mut buf, &params);
    let dim = buf.dimensions[0];
    assert!(
        (dim.x - 4.0).abs() < 0.5
            && (dim.y - 4.0).abs() < 0.5
            && (dim.z - 2.0).abs() < 0.5
            && (dim.w - 2.0).abs() < 0.5,
        "expected sprite TBLR ≈ (4, 4, 2, 2), got {:?}",
        dim
    );
}

#[test]
fn query_kpd_point_uses_per_particle_snapshot_not_live_slider() {
    use or_io::gta5::particle::RawKeyframeEntry;
    use or_particle_model::keyframe::KeyframePropData;
    use or_particle_model::rules::{EvolutionList, EvolvedKeyframe, EvolvedKeyframeProp};
    let mut buf = PointBuffer::default();
    buf.spawn(0);
    buf.set_evo_snapshot(0, &[0.25_f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);

    let kpd = Some(KeyframePropData {
        property_id: 0xDEAD_BEEF,
        ..Default::default()
    });
    let evo_list = EvolutionList {
        evolutions: vec![or_particle_model::rules::Evolution {
            name: "TestSlider".into(),
            name_hash: 0,
            override_value: 0.0,
            is_overridden: false,
        }],
        evolved_keyframe_props: vec![EvolvedKeyframeProp {
            property_id: 0xDEAD_BEEF,
            blend_mode: 0,
            evolved_keyframes: vec![EvolvedKeyframe {
                evolution_index: 0,
                is_lod_evolution: false,
                entries: vec![RawKeyframeEntry {
                    time: [0.0; 4],
                    value: [1.0, 0.0, 0.0, 0.0],
                }],
            }],
        }],
    };

    let rand = RandomTable::default();
    let ptx_table = PtxRandomTable::default();
    let rule = PtxParticleRule::default();
    let eff = PtxEffectRule::default();
    let emit = PtxEmitterRule::default();
    let live_evo: Vec<f32> = vec![1.0; 8];
    let mut params = make_params(&rule, &eff, &emit, &rand, &ptx_table, 0.016);
    params.evo_list = Some(&evo_list);
    params.evo_values = &live_evo;

    let v = params.query_kpd_point(&buf, 0, &kpd, 0.0, Vec4::ZERO);
    assert!(
        (v.x - 0.25).abs() < 1e-5,
        "expected snapshot=0.25 to drive query, got {}",
        v.x
    );

    let v_live = params.query_kpd(&kpd, 0.0, Vec4::ZERO);
    assert!(
        (v_live.x - 1.0).abs() < 1e-5,
        "live-slider path must still see slider=1.0, got {}",
        v_live.x
    );
}

#[test]
fn colour_folds_lod_alpha_mult_and_resets_alpha_mult() {
    use or_io::gta5::particle::KeyframeMode;
    use or_particle_model::behaviour::ColourBehaviour;
    use or_simulation::behaviours::Colour as ColourSim;
    let mut buf = one_point(0.5);
    buf.alpha_mult[0] = 0.5;
    let mut data = ColourBehaviour::default();
    data.rgba_min.r = 1.0;
    data.rgba_min.g = 1.0;
    data.rgba_min.b = 1.0;
    data.rgba_min.a = 1.0;
    data.rgba_max_enable = false;
    data.keyframe_mode = KeyframeMode::Point;
    let c = ColourSim::from_data(data);
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let emitter = PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let mut params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 1.0 / 60.0);
    params.lod_alpha_mult = 0.5;
    c.update_point(0, &mut buf, &params);
    assert!(
        (buf.color[0].w - 0.25).abs() < 1e-3,
        "expected alpha 0.25 (1*0.5*0.5), got {}",
        buf.color[0].w
    );
    assert!((buf.alpha_mult[0] - 1.0).abs() < 1e-5);
}

/// The position fix must happen before the kill-chance roll, otherwise dead
/// particles stay embedded in the surface.
#[test]
fn collision_kill_chance_runs_after_position_fix() {
    use or_particle_model::behaviour::CollisionBehaviour;
    use or_simulation::behaviours::Collision as CollisionSim;
    let mut data = CollisionBehaviour::default();
    data.collision_chance = 100;
    data.kill_chance = 100;
    data.rest_speed = 0.0;
    let c = CollisionSim::from_data(data);
    let mut buf = one_point(0.0);
    buf.curr_pos[0] = Vec3::new(0.0, 0.0, -1.0);
    buf.prev_pos[0] = Vec3::new(0.0, 0.0, 1.0);
    buf.curr_vel[0] = Vec3::new(0.0, 0.0, -5.0);
    buf.flags[0].insert(or_simulation::point::PointFlags::COLLIDES);
    let rule = PtxParticleRule::default();
    let effect = PtxEffectRule::default();
    let emitter = PtxEmitterRule::default();
    let rand = RandomTable::new();
    let ptx_table = PtxRandomTable::default();
    let params = make_params(&rule, &effect, &emitter, &rand, &ptx_table, 1.0 / 60.0);
    c.update_point(0, &mut buf, &params);
    assert!(
        buf.flags[0].contains(or_simulation::point::PointFlags::HAS_COLLIDED),
        "HAS_COLLIDED must be set even when killing"
    );
    assert!(buf.is_dead[0], "kill_chance=100 must kill");
    assert!(
        buf.curr_pos[0].z >= -1e-4,
        "kill must happen AFTER position fix; got z = {}",
        buf.curr_pos[0].z
    );
}
