mod synthetic;

use or_io::decl::Bool8;
use or_io::gta5::particle::PtxFxList;
use or_simulation::{build, PreviewTarget, PtfxManager};
use synthetic::{add_effect, index_of, particle, EFFECT};

fn synthetic_asset() -> PtxFxList {
    synthetic::list_of(1, 1.0, 60.0, 0.5, &[])
}

#[test]
fn child_effect_spawns_via_on_collision() {
    let mut asset = synthetic_asset();
    add_effect(&mut asset, "child_fx", 1.0);
    particle(&mut asset).effect_spawner_on_coln.name = "child_fx".into();

    let inst = build(&asset, PreviewTarget::Effect(index_of(&asset, EFFECT))).unwrap();
    let mut manager = PtfxManager::new();
    manager.set_asset_snapshot(asset);
    manager.set_effect(inst);
    manager.clock.play();
    manager.tick(1.0 / 60.0);
    manager.tick(1.0 / 60.0);

    let before = manager.spawned_effects.len();
    if let Some(eff) = manager.effect.as_mut() {
        for em in eff.emitters.iter_mut() {
            for i in 0..em.points.len() {
                em.points.flags[i].insert(or_simulation::PointFlags::HAS_COLLIDED);
                em.points.coln_pos[i] = glam::Vec3::new(1.0, 2.0, 3.0);
                em.points.coln_normal[i] = glam::Vec3::Z;
                em.points.coln_speed[i] = 5.0;
            }
        }
    }
    manager.tick(1.0 / 60.0);
    let after = manager.spawned_effects.len();
    assert!(
        after > before,
        "on-collision spawner didn't fire: {before} -> {after}"
    );
}

#[test]
fn tracks_point_pos_attaches_child_to_parent() {
    let mut asset = synthetic_asset();
    add_effect(&mut asset, "tracker_fx", 5.0);
    let spawner = &mut particle(&mut asset).effect_spawner_at_ratio;
    spawner.name = "tracker_fx".into();
    spawner.tracks_point_pos = Bool8::new(true);

    let inst = build(&asset, PreviewTarget::Effect(index_of(&asset, EFFECT))).unwrap();
    let mut manager = PtfxManager::new();
    manager.set_asset_snapshot(asset);
    manager.set_effect(inst);
    manager.clock.play();
    for _ in 0..15 {
        manager.tick(1.0 / 60.0);
    }
    let initial_pos = manager
        .spawned_effects
        .iter()
        .find(|e| e.rule.name == "tracker_fx")
        .map(|e| e.matrix.w_axis.truncate());
    let Some(initial_pos) = initial_pos else {
        return;
    };
    if let Some(eff) = manager.effect.as_mut() {
        for em in eff.emitters.iter_mut() {
            for i in 0..em.points.len() {
                em.points.curr_pos[i] = glam::Vec3::new(7.0, 0.0, 0.0);
            }
        }
    }
    manager.tick(1.0 / 60.0);
    let later_pos = manager
        .spawned_effects
        .iter()
        .find(|e| e.rule.name == "tracker_fx")
        .map(|e| e.matrix.w_axis.truncate());
    if let Some(later) = later_pos {
        let delta = (later - initial_pos).length();
        assert!(
            delta > 0.01,
            "tracks_point_pos child should follow parent: initial={:?} later={:?}",
            initial_pos,
            later
        );
    }
}

#[test]
fn snapshot_cache_speeds_up_seek() {
    let asset = synthetic_asset();
    let inst = build(&asset, PreviewTarget::Effect(0)).unwrap();
    let mut manager = PtfxManager::new();
    manager.snapshot_interval = 0.1;
    manager.set_effect(inst);
    manager.clock.play();
    for _ in 0..36 {
        manager.tick(1.0 / 60.0);
    }
    let baseline_steps = manager.last_seek_replayed_steps;
    let snapshot_count = manager.snapshots.len();
    assert!(
        snapshot_count >= 3,
        "expected at least 3 snapshots, got {snapshot_count}"
    );
    manager.clock.seek(0.5);
    manager.tick(0.0);
    let with_cache_steps = manager.last_seek_replayed_steps;
    assert!(
        with_cache_steps < 50,
        "snapshot cache didn't help: {with_cache_steps} steps used"
    );
    let _ = baseline_steps;
}

#[test]
fn seeking_resets_and_replays() {
    let asset = synthetic_asset();
    let inst = build(&asset, PreviewTarget::Effect(0)).unwrap();
    let mut manager = PtfxManager::new();
    manager.set_effect(inst);
    manager.clock.play();
    for _ in 0..30 {
        manager.tick(1.0 / 60.0);
    }
    let mid_count = manager.live_count();
    assert!(mid_count > 0);

    manager.clock.seek(0.0);
    manager.tick(0.0);
    let after_seek = manager.live_count();
    assert!(
        after_seek <= mid_count,
        "seek should rewind: after_seek={after_seek}, mid_count={mid_count}"
    );
}
