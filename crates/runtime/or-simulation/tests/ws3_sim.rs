use or_io::gta5::particle::PtxFxList;
use or_particle_model::behaviour::Behaviour;
use or_simulation::{build, PreviewTarget, PtfxManager};

mod synthetic;

fn synthetic_asset_multi(num_events: usize, behaviours: Vec<Behaviour>) -> PtxFxList {
    synthetic::list_of(num_events, 60.0, 60.0, 0.5, &behaviours)
}

#[test]
fn parallel_tick_matches_serial_tick() {
    let asset = synthetic_asset_multi(6, vec![]);
    let inst_a = build(&asset, PreviewTarget::Effect(0)).unwrap();
    let inst_b = build(&asset, PreviewTarget::Effect(0)).unwrap();

    let mut mgr_a = PtfxManager::new();
    mgr_a.set_effect(inst_a);
    mgr_a.clock.play();

    let mut mgr_b = PtfxManager::new();
    mgr_b.set_effect(inst_b);
    mgr_b.clock.play();

    let serial_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("build single-thread rayon pool");
    let parallel_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .expect("build multi-thread rayon pool");

    let dt = 1.0 / 60.0;
    for _ in 0..120 {
        serial_pool.install(|| mgr_a.tick(dt));
        parallel_pool.install(|| mgr_b.tick(dt));
    }

    let emitters_a: Vec<_> = mgr_a.emitters().collect();
    let emitters_b: Vec<_> = mgr_b.emitters().collect();
    assert_eq!(
        emitters_a.len(),
        emitters_b.len(),
        "emitter count diverged across serial / parallel runs"
    );
    for (i, (em_a, em_b)) in emitters_a.iter().zip(emitters_b.iter()).enumerate() {
        let pa = &em_a.points;
        let pb = &em_b.points;
        assert_eq!(pa.len(), pb.len(), "emitter {i} live count diverged");
        for j in 0..pa.len() {
            assert_eq!(
                pa.curr_pos[j], pb.curr_pos[j],
                "emitter {i} particle {j} curr_pos"
            );
            assert_eq!(
                pa.prev_pos[j], pb.prev_pos[j],
                "emitter {i} particle {j} prev_pos"
            );
            assert_eq!(
                pa.curr_vel[j], pb.curr_vel[j],
                "emitter {i} particle {j} curr_vel"
            );
            assert_eq!(
                pa.life_ratio[j], pb.life_ratio[j],
                "emitter {i} particle {j} life_ratio"
            );
            assert_eq!(
                pa.rand_index[j], pb.rand_index[j],
                "emitter {i} particle {j} rand_index"
            );
            assert_eq!(pa.color[j], pb.color[j], "emitter {i} particle {j} color");
            assert_eq!(
                pa.dimensions[j], pb.dimensions[j],
                "emitter {i} particle {j} dimensions"
            );
        }
    }
}
