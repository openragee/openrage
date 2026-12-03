use super::super::scenes::{scene, Scene};
use super::super::{AccelError, Arena, Instance, Structure, Triangle};

/// `scene` with every corner where `pose` puts it and every instance as `moved` gives it, each
/// structure rewritten where it is.
fn refitted(
    scene: &Scene,
    pose: &dyn Fn([f32; 3]) -> [f32; 3],
    moved: &dyn Fn(usize, &Instance) -> Instance,
) -> Scene {
    let mut arena = scene.arena.clone();
    let triangles = scene.triangles.clone().map(|list| {
        let posed = |triangle: Triangle| Triangle {
            corners: triangle.corners.map(pose),
            ..triangle
        };
        list.into_iter().map(posed).collect::<Vec<_>>()
    });
    let bottoms = [0, 1, 2].map(|k| {
        (arena.refit_bottom(&scene.bottoms[k], &triangles[k])).expect("a bottom level refitted")
    });
    let instances: Vec<Instance> = (scene.instances.iter().enumerate())
        .map(|(number, instance)| {
            let of = |bottom: &Structure| instance.bottom.base == bottom.base;
            let k = scene.bottoms.iter().position(of).expect("a bottom level");
            Instance {
                bottom: bottoms[k],
                ..moved(number, instance)
            }
        })
        .collect();
    let top = (arena.refit_top(&scene.top, &instances)).expect("a top level refitted");
    Scene {
        arena,
        top,
        triangles,
        bottoms,
        instances,
    }
}

/// The triangles and instances of `posed` built anew, in the same order.
fn rebuilt(posed: &Scene, was: &Scene) -> Scene {
    let mut arena = Arena::new();
    let bottoms =
        [0, 1, 2].map(|k| (arena.bottom_level(&posed.triangles[k])).expect("a bottom level"));
    let instances: Vec<Instance> = (posed.instances.iter())
        .map(|instance| {
            let of = |bottom: &Structure| instance.bottom.base == bottom.base;
            let k = was.bottoms.iter().position(of).expect("a bottom level");
            Instance {
                bottom: bottoms[k],
                ..*instance
            }
        })
        .collect();
    let top = arena.top_level(&instances).expect("a top level");
    Scene {
        arena,
        top,
        triangles: posed.triangles.clone(),
        bottoms,
        instances,
    }
}

#[test]
fn a_refit_of_a_pose_that_keeps_the_tree_is_a_rebuild_to_the_byte() {
    // Every position doubled: a float doubles exactly, so every compare the builder makes
    // falls as it fell, and a rebuild of the posed positions is the same tree.
    let was = scene();
    let twice = |instance: &Instance| {
        let mut moved = *instance;
        for row in &mut moved.object_to_world {
            row[3] *= 2.0;
        }
        moved
    };
    let posed = refitted(&was, &|corner| corner.map(|x| 2.0 * x), &|_, i| twice(i));
    let anew = rebuilt(&posed, &was);
    assert_eq!((posed.top, posed.bottoms), (anew.top, anew.bottoms));
    assert!(
        posed.arena.words() == anew.arena.words(),
        "the arenas differ"
    );
    // What a refit wrote lies in the nodes of the structures it was given, and nowhere else.
    let ranges: Vec<_> = (was.bottoms.iter().chain([&was.top]))
        .map(|structure| was.arena.node_bytes(structure))
        .collect();
    let (before, after) = (was.arena.words(), posed.arena.words());
    let changed: Vec<u32> = (0..before.len() as u32)
        .filter(|at| before[*at as usize] != after[*at as usize])
        .map(|at| at * 4)
        .collect();
    let within = |at: &u32| ranges.iter().any(|range| range.contains(at));
    assert!(changed.len() > 1000 && changed.iter().all(within));
    let nodes: u32 = ranges.iter().map(|range| range.end - range.start).sum();
    println!(
        "{} of the {} dwords of the nodes were rewritten, of {} dwords in the arena",
        changed.len(),
        nodes / 4,
        before.len()
    );
}

#[test]
fn a_pose_a_structure_cannot_take_is_refused() {
    let was = scene();
    let grid = &was.triangles[0];
    let refit = |triangles: &[Triangle]| {
        was.arena
            .clone()
            .refit_bottom(&was.bottoms[0], triangles)
            .map(|_| ())
    };
    assert_eq!(refit(grid), Ok(()));
    // The grid's triangles share their nodes two by two: one moved alone tears its node.
    let mut torn = grid.clone();
    torn[0].corners = torn[0].corners.map(|corner| corner.map(|x| x + 0.5));
    assert!(
        matches!(refit(&torn), Err(AccelError::Torn(_))),
        "{:?}",
        refit(&torn)
    );
    let (geometry, primitive) = (grid[7].geometry, grid[7].primitive);
    let mut fewer = grid.clone();
    fewer.remove(7);
    assert_eq!(refit(&fewer), Err(AccelError::Unposed(geometry, primitive)));
    let mut endless = grid.clone();
    endless[3].corners[1][2] = f32::NAN;
    assert_eq!(refit(&endless), Err(AccelError::NotFinite(3)));

    let top = |instances: &[Instance]| was.arena.clone().refit_top(&was.top, instances).map(|_| ());
    assert_eq!(top(&was.instances), Ok(()));
    let last = was.instances.len() - 1;
    assert_eq!(top(&was.instances[..last]), Err(AccelError::Unplaced(last)));
    let mut flat = was.instances.clone();
    flat[2].object_to_world[1] = [0.0; 4];
    assert_eq!(top(&flat), Err(AccelError::Singular(2)));
}
