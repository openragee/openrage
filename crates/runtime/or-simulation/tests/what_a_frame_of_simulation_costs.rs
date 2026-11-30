use or_io::gta5::particle::PtxFxList;
use or_simulation::point::PointBuffer;
use or_simulation::{build, PreviewTarget, PtfxManager};

mod synthetic;
fn snapshot_bytes(p: &PointBuffer) -> usize {
    fn col<T>(v: &[T]) -> usize {
        std::mem::size_of_val(v)
    }
    col(&p.init_rotation)
        + col(&p.coln_pos)
        + col(&p.coln_speed)
        + col(&p.coln_normal)
        + col(&p.pause_timer)
        + col(&p.one_over_life)
        + col(&p.emitter_life_ratio)
        + col(&p.playback_rate)
        + col(&p.sort_val)
        + col(&p.flags)
        + col(&p.coln_mtl_id)
        + col(&p.rand_index)
        + col(&p.prev_pos)
        + col(&p.curr_pos)
        + col(&p.spawn_pos)
        + col(&p.matrix_weight)
        + col(&p.curr_vel)
        + col(&p.tex_frame_ratio)
        + col(&p.dimensions)
        + col(&p.curr_rot)
        + col(&p.curr_angle)
        + col(&p.color)
        + col(&p.emissive_intensity)
        + col(&p.tex_frame_a)
        + col(&p.tex_frame_b)
        + col(&p.init_tex_frame)
        + col(&p.alpha_mult)
        + col(&p.is_dead)
        + col(&p.is_broken_trail)
        + col(&p.life_ratio)
        + col(&p.uv_offset)
        + col(&p.evo_values)
        + col(&p.velocity_noise_extra)
        + col(&p.age_atmos_extra)
        + col(&p.colour_tint_extra)
        + col(&p.collision_bounce_extra)
        + col(&p.attractor_orbit_extra)
        + col(&p.prev_in_chain)
        + col(&p.next_in_chain)
}
fn live_capacity_bytes(p: &PointBuffer) -> usize {
    let len = p.curr_pos.len();
    if len == 0 {
        return 0;
    }
    let cap = p.curr_pos.capacity();
    snapshot_bytes(p) * cap / len
}

fn synthetic(num_events: usize, spawn_rate: f32, life: f32) -> PtxFxList {
    synthetic::list_of(num_events, 600.0, spawn_rate, life, &[])
}

fn warmed(num_events: usize, spawn_rate: f32, life: f32) -> PtfxManager {
    let asset = synthetic(num_events, spawn_rate, life);
    let inst = build(&asset, PreviewTarget::Effect(0)).expect("build effect");
    let mut mgr = PtfxManager::new();
    mgr.set_effect(inst);
    mgr.clock.play();
    let ticks = ((life * 2.0) * 60.0).ceil() as usize + 30;
    for _ in 0..ticks {
        mgr.tick(1.0 / 60.0);
    }
    mgr
}

#[test]
fn a_snapshot_is_a_deep_clone_of_every_live_particle() {
    // One emitter, a pool near the per-emitter soft cap, so the
    // per-particle figure is measured over a buffer big enough that the
    // fixed overhead is not what is being read.
    let mgr = warmed(1, 4000.0, 1.0);
    let eff = mgr.effect.as_ref().expect("effect");
    let em = eff.emitters.first().expect("emitter");
    let n = em.points.len();
    assert!(n > 500, "pool too small to measure: {n} particles");

    let bytes = snapshot_bytes(&em.points);
    let per_particle = bytes as f64 / n as f64;
    let cap_bytes = live_capacity_bytes(&em.points);

    println!("--- what one particle occupies ---");
    println!("  live particles              {n}");
    println!("  snapshot bytes (len)        {bytes}");
    println!("  live bytes     (capacity)   {cap_bytes}");
    println!("  bytes per particle          {per_particle:.1}");

    assert!(
        (200.0..600.0).contains(&per_particle),
        "bytes per particle moved out of the measured band: {per_particle:.1}"
    );

    const RETAINED: usize = 80;
    println!("--- what the retained cache costs, per emitter ---");
    for pool in [64usize, 256, 1024, 4096] {
        let per_snapshot = per_particle * pool as f64;
        println!(
            "  {pool:>5} particles: {:>8.1} KB per snapshot, {:>8.1} MB retained",
            per_snapshot / 1024.0,
            per_snapshot * RETAINED as f64 / (1024.0 * 1024.0)
        );
    }
    println!(
        "  per-emitter soft cap is 4096, so one emitter's worst case is \
         {:.0} MB and an effect's is that times its emitter count",
        per_particle * 4096.0 * RETAINED as f64 / (1024.0 * 1024.0)
    );
}

#[test]
fn the_snapshot_cache_is_capped_at_80() {
    let mut mgr = warmed(1, 600.0, 0.5);
    let before = mgr.snapshots.len();
    for _ in 0..(30 * 60) {
        mgr.tick(1.0 / 60.0);
    }
    println!(
        "after 30 s of play: {} snapshots (was {before} after warm-up), \
         interval {} s",
        mgr.snapshots.len(),
        mgr.snapshot_interval
    );
    assert_eq!(
        mgr.snapshots.len(),
        80,
        "the retention cap moved; the memory figures above scale with it"
    );
}
