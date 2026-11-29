use std::sync::Arc;

use glam::Vec3;
use or_job::{Cancel, Progress};

use super::*;
use crate::contract::{Keys, Opening, Worker, WorldInstall, WorldTitle};
use crate::driver::Selected;
use crate::fake::{self, FakeTitle};
use crate::kept;
use crate::model::{Index, Model, Moment, Semantic, Switched};
use crate::streaming::NodeState;

struct Opened {
    install: Arc<dyn WorldInstall>,
    index: Arc<Index>,
    _folder: tempfile::TempDir,
}

fn open() -> Opened {
    let title = FakeTitle::new();
    let folder = tempfile::tempdir().expect("a scratch folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config: folder.path(),
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let world = FakeTitle::spec();
    let install = title.open(&world, &opening).expect("the fake world opens");
    let file = kept::file_for(folder.path(), title.id(), &world);
    let (index, _) = kept::refresh(title.id(), &world, &*install, &file).expect("the index builds");
    Opened {
        install,
        index: Arc::new(index),
        _folder: folder,
    }
}

impl Opened {
    /// A driver that streamed and selected from `eye`, every model ready.
    fn seen_from(&self, eye: Vec3) -> (Driver<'static>, Selected) {
        let mut driver = Driver::new(Arc::clone(&self.install), Arc::clone(&self.index));
        let view = (driver.policy()).view(eye, Vec3::ZERO, std::f32::consts::FRAC_PI_4);
        let (at, none) = (Moment::noon(fake::WEATHER), Switched::default());
        driver.stream(&view, &at, &none, None, usize::MAX);
        let selected = driver.select(&view, &at, &|_| NodeState::Ready);
        (driver, selected)
    }

    /// The model `key` as the fake title reads it, as the triangles a pick tests.
    fn shape(&self, key: AssetKey) -> Shape {
        let mut read = Vec::new();
        let models = self.install.models();
        models.models(&self.index, &[key], &mut Worker::new(), &mut read);
        let (_, model) = read.pop().expect("the fake reads its models");
        shape_of(&model)
    }

    fn node(&self, map: u64, place: u32) -> NodeId {
        let map = self.index.named(map).expect("a map of the fake world");
        (map.key(), place)
    }
}

/// `model` as triangles, its positions read as the three numbers the fake title stores them as.
fn shape_of(model: &Model) -> Shape {
    let lods = model.lods.iter().map(|lod| {
        let mut out = ShapeLod::until(lod.distance);
        for mesh in &lod.meshes {
            let position = (mesh.layout.elements.iter())
                .find(|element| element.semantic == Semantic::Position)
                .expect("a mesh of the fake title states a position");
            let stride = mesh.layout.stride as usize;
            let positions = mesh.vertices.chunks_exact(stride).map(|vertex| {
                let number = |n: usize| {
                    let at = position.offset as usize + n * 4;
                    f32::from_le_bytes(vertex[at..at + 4].try_into().expect("four bytes"))
                };
                Vec3::new(number(0), number(1), number(2))
            });
            out.push(positions, &mesh.indices);
        }
        out
    });
    Shape {
        lods: lods.collect(),
    }
}

/// Two upright strips in the plane x = 0, a mesh each, with a gap between them about y = 0.
fn gapped() -> Shape {
    let mut lod = ShapeLod::until(1000.0);
    for (from, to) in [(-0.5, -0.1), (0.1, 0.5)] {
        let corners = [(from, -0.5), (to, -0.5), (to, 0.5), (from, 0.5)];
        let positions = corners.map(|(y, z)| Vec3::new(0.0, y, z));
        lod.push(positions, &[0, 1, 2, 0, 2, 3]);
    }
    Shape { lods: vec![lod] }
}

fn ray(origin: [f32; 3], along: [f32; 3]) -> Ray {
    Ray::along(Vec3::from(origin), Vec3::from(along)).expect("a direction")
}

#[test]
fn a_ray_meets_the_nearer_of_two_instances_by_the_triangles_of_their_model() {
    let opened = open();
    let (_, selected) = opened.seen_from(fake::NEAR_EYE);
    let cube = opened.shape(fake::CUBE);
    assert_eq!(cube.lods[0].triangles(), 12);
    let shaped = |_| Shaped::Mesh(&cube);
    // The two children of the ladder stand 10 m either side of the origin, each a cube of side 1.
    let (west, east) = (opened.node(fake::NEAR, 0), opened.node(fake::NEAR, 1));
    let from_east = pick(
        &ray([30.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        &selected.instances,
        shaped,
    )
    .expect("the ray runs through both");
    assert_eq!((from_east.node, from_east.by), (east, By::Triangles));
    assert!(
        (from_east.distance - 19.5).abs() < 1e-4,
        "{}",
        from_east.distance
    );
    let from_west = pick(
        &ray([-30.0, 0.2, 0.2], [1.0, 0.0, 0.0]),
        &selected.instances,
        shaped,
    )
    .expect("the ray runs through both");
    assert_eq!(from_west.node, west);
    assert!((from_west.distance - 19.5).abs() < 1e-4);
    assert_eq!(selected.instances.node[from_west.at], west);
}

#[test]
fn a_ray_passes_through_an_instance_the_world_names_none_for_and_meets_what_stands_behind() {
    let opened = open();
    let (_, selected) = opened.seen_from(fake::NEAR_EYE);
    let cube = opened.shape(fake::CUBE);
    let shaped = |_| Shaped::Mesh(&cube);
    let (west, east) = (opened.node(fake::NEAR, 0), opened.node(fake::NEAR, 1));
    let along = ray([30.0, 0.0, 0.0], [-1.0, 0.0, 0.0]);
    // The nearer of the two is an instance of a list, which has no address: the one behind it is met, where it stands.
    let behind = pick_named(&along, &selected.instances, shaped, |node| node != east)
        .expect("the ray runs on to the one behind");
    assert_eq!((behind.node, behind.by), (west, By::Triangles));
    assert!((behind.distance - 39.5).abs() < 1e-4, "{}", behind.distance);
    // With nothing named along the ray, nothing is met.
    assert_eq!(
        pick_named(&along, &selected.instances, shaped, |_| false),
        None
    );
}

#[test]
fn a_ray_through_a_gap_between_two_meshes_of_a_model_meets_what_stands_behind() {
    let opened = open();
    let (_, selected) = opened.seen_from(fake::NEAR_EYE);
    let gapped = gapped();
    let shaped = |_| Shaped::Mesh(&gapped);
    let (west, east) = (opened.node(fake::NEAR, 0), opened.node(fake::NEAR, 1));
    // Through y = 0 at the western instance, which is its gap, and y = 0.3 at the eastern, which is a strip.
    let slanted = ray([-30.0, -0.3, 0.0], [40.0, 0.6, 0.0]);
    let met = pick(&slanted, &selected.instances, shaped).expect("the eastern strip");
    assert_eq!((met.node, met.by), (east, By::Triangles));
    // The same ray against the spheres alone stops at the western instance, whose sphere it enters first.
    let by_sphere = pick(&slanted, &selected.instances, |_| Shaped::Sphere);
    assert_eq!(
        by_sphere.map(|met| (met.node, met.by)),
        Some((west, By::Sphere))
    );
    // Along the gap of both, nothing is met.
    let level = ray([-30.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(pick(&level, &selected.instances, shaped), None);
}

#[test]
fn a_ray_that_meets_nothing_says_so_and_a_model_not_drawn_is_never_met() {
    let opened = open();
    let (_, selected) = opened.seen_from(fake::NEAR_EYE);
    let cube = opened.shape(fake::CUBE);
    let up = ray([0.0, 50.0, 0.0], [0.0, 0.0, 1.0]);
    assert_eq!(
        pick(&up, &selected.instances, |_| Shaped::Mesh(&cube)),
        None
    );
    assert_eq!(pick(&up, &selected.instances, |_| Shaped::Sphere), None);
    // Past the cube's top and inside its sphere: met by the sphere and not by the triangles.
    let grazing = ray([10.0, 50.0, 0.7], [0.0, -1.0, 0.0]);
    assert_eq!(
        pick(&grazing, &selected.instances, |_| Shaped::Mesh(&cube)),
        None
    );
    let met = pick(&grazing, &selected.instances, |_| Shaped::Sphere).expect("the sphere");
    let radius = selected.instances.sphere[met.at][3];
    let enters = 50.0 - (radius * radius - 0.7 * 0.7).sqrt();
    assert!((met.distance - enters).abs() < 1e-4, "{}", met.distance);
    let straight = ray([10.0, 50.0, 0.0], [0.0, -1.0, 0.0]);
    assert!(pick(&straight, &selected.instances, |_| Shaped::Mesh(&cube)).is_some());
    assert_eq!(
        pick(&straight, &selected.instances, |_| Shaped::Unseen),
        None
    );
    // A ray that starts inside a sphere meets it at its far side, so what stands before that is met first.
    let inside = ray([10.0, 0.0, 0.0], [-1.0, 0.0, 0.0]);
    let met = pick(&inside, &selected.instances, |_| Shaped::Sphere).expect("its own sphere");
    assert!((met.distance - radius).abs() < 1e-4, "{}", met.distance);
    assert_eq!(Ray::along(Vec3::ZERO, Vec3::ZERO), None);
    assert_eq!(Ray::along(Vec3::splat(f32::NAN), Vec3::X), None);
}

#[test]
fn what_a_pick_met_is_named_by_an_address_the_title_reads_back_to_it() {
    let opened = open();
    let (driver, selected) = opened.seen_from(fake::NEAR_EYE);
    let cube = opened.shape(fake::CUBE);
    let met = pick(
        &ray([30.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        &selected.instances,
        |_| Shaped::Mesh(&cube),
    )
    .expect("the eastern child");
    let picked = describe(&driver, &selected.instances, &met).expect("its body is in the forest");
    let east = opened.node(fake::NEAR, 1);
    assert_eq!(picked.node, east);
    assert_eq!(Some(picked.map), opened.index.named(fake::NEAR));
    assert_eq!(
        (picked.name.file.as_str(), picked.name.place),
        ("near", 1),
        "{:?}",
        picked.name
    );
    assert_eq!(driver.node_at(&picked.name.address).ok(), Some(east));
    assert_eq!(picked.name.archetype, fake::CUBE.0);
    assert_eq!(picked.model, fake::CUBE);
    assert_eq!(picked.position, Vec3::new(10.0, 0.0, 0.0));
    assert!(picked.scale.distance(Vec3::ONE) < 1e-6 && picked.rotation.is_near_identity());
    assert_eq!(picked.level, Level::Hd);
    // Its parent is the far model of the ladder, in another map, named too.
    let (parent, named) = picked.parent.expect("a child of the ladder");
    assert_eq!(parent, opened.node(fake::FAR, 0));
    let named = named.expect("the parent's map is in the forest");
    assert_eq!(driver.node_at(&named.address).ok(), Some(parent));
    assert_ne!(named.address, picked.name.address);
    assert_eq!(picked.twins, []);
    // A second instance of its model laid exactly where it stands is told as its twin, by its own name.
    let mut twice = selected.instances.clone();
    twice.push(crate::model::Instance {
        node: parent,
        model: fake::CUBE,
        rows: selected.instances.rows[met.at],
        sphere: selected.instances.sphere[met.at],
        fade: 1.0,
        words: &[0, 0],
    });
    let twinned = describe(&driver, &twice, &met).expect("its body is in the forest");
    assert_eq!(twinned.twins, std::slice::from_ref(&named));
    // One of another model there, or of its model elsewhere, is no twin.
    let last = twice.len() - 1;
    twice.rows[last][0][3] += 0.5;
    assert_eq!(
        describe(&driver, &twice, &met).expect("described").twins,
        []
    );

    // A node of an interior is named through the instance that places it, and is read back under the interior's key.
    let (driver, selected) = opened.seen_from(fake::YARD_EYE);
    let yard = opened.index.named(fake::YARD).expect("the yard");
    let within = (selected.instances.node.iter())
        .position(|node| crate::model::is_interior_key(node.0))
        .expect("the interior draws from the yard");
    let met = Met {
        at: within,
        node: selected.instances.node[within],
        distance: 1.0,
        by: By::Sphere,
    };
    let picked = describe(&driver, &selected.instances, &met).expect("the interior is in");
    assert_eq!(picked.map, yard);
    assert_eq!(driver.node_at(&picked.name.address).ok(), Some(met.node));
    assert!(picked.parent.is_none());
    for bad in ["", "near", "near:x", "nowhere:0", "yard:0/x"] {
        assert!(driver.node_at(bad).is_err(), "`{bad}` names no node");
    }
    // A node whose body left the forest is not described.
    let gone = Met {
        node: (met.node.0, 99),
        ..met
    };
    assert!(describe(&driver, &selected.instances, &gone).is_err());
}

#[test]
fn a_model_is_tested_by_the_level_drawn_at_its_distance_and_by_its_own_box() {
    let quad = |half: f32, until: f32| {
        let mut lod = ShapeLod::until(until);
        let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
        lod.push(
            corners.map(|(y, z)| Vec3::new(0.0, y, z)),
            &[0, 1, 2, 0, 2, 3],
        );
        lod
    };
    // The near level is a small square and the far one a large: a ray 2 m off the middle meets the far one alone.
    let shape = Shape {
        lods: vec![quad(1.0, 50.0), quad(3.0, 500.0)],
    };
    let mut instances = Instances::of_width(0);
    // ⚠ Its sphere is stated about a place 40 m from where its model is drawn, as a title may state one.
    let at = Vec3::new(0.0, 0.0, 0.0);
    instances.push(crate::model::Instance {
        node: (0, 0),
        model: AssetKey(7),
        rows: crate::model::rows_at(at),
        sphere: [0.0, 40.0, 0.0, 0.5],
        fade: 1.0,
        words: &[],
    });
    let shaped = |_| Shaped::Mesh(&shape);
    let off = |x: f32| ray([x, 0.0, 2.0], [-1.0, 0.0, 0.0]);
    // From 20 m the near level draws, which the ray passes over; from 200 m the far level, which it meets.
    assert_eq!(pick(&off(20.0), &instances, shaped), None);
    let met = pick(&off(200.0), &instances, shaped).expect("the far level");
    assert!((met.distance - 200.0).abs() < 1e-3, "{}", met.distance);
    // Past the last level's distance, the last level.
    assert!(pick(&off(900.0), &instances, shaped).is_some());
    // An instance faded out wholly is not met, and one scaled to nothing has no triangle to meet.
    instances.fade[0] = 0.0;
    assert_eq!(pick(&off(200.0), &instances, shaped), None);
    instances.fade[0] = -0.5;
    assert!(pick(&off(200.0), &instances, shaped).is_some());
    instances.rows[0] = [[0.0; 4]; 3];
    assert_eq!(pick(&off(200.0), &instances, shaped), None);
}

#[test]
fn a_triangle_that_names_a_vertex_its_mesh_lacks_is_left_out_of_a_shape() {
    let mut lod = ShapeLod::until(10.0);
    let corners = [Vec3::ZERO, Vec3::X, Vec3::Y];
    lod.push(corners, &[0, 1, 2, 0, 1, 3, 0, 1]);
    assert_eq!(lod.triangles(), 1);
    // A second mesh's indices count from its own first vertex.
    lod.push(corners.map(|p| p + Vec3::Z), &[0, 1, 2]);
    assert_eq!(lod.triangles(), 2);
    let shape = Shape { lods: vec![lod] };
    let down = |z: f32| ray([0.2, 0.2, z], [0.0, 0.0, -1.0]);
    let mut instances = Instances::of_width(0);
    instances.push(crate::model::Instance {
        node: (0, 0),
        model: AssetKey(1),
        rows: crate::model::rows_at(Vec3::ZERO),
        sphere: [0.0, 0.0, 0.0, 2.0],
        fade: 1.0,
        words: &[],
    });
    let met = pick(&down(5.0), &instances, |_| Shaped::Mesh(&shape)).expect("the upper triangle");
    assert!((met.distance - 4.0).abs() < 1e-5, "{}", met.distance);
    assert!(shape.bytes() > 0);
    lod = ShapeLod::until(10.0);
    lod.push([Vec3::ZERO, Vec3::X, Vec3::splat(f32::NAN)], &[0, 1, 2]);
    assert_eq!(lod.triangles(), 0);
}

#[test]
fn a_model_whose_box_is_entered_first_is_not_met_before_a_nearer_triangle_of_another() {
    let square = |x: f32, y: f32, half: f32| {
        let corners = [(-half, -half), (half, -half), (half, half), (-half, half)];
        corners.map(|(dy, z)| Vec3::new(x, y + dy, z))
    };
    // One model of two pieces 10 m apart, the nearer of them off the ray, and another model between them.
    let mut around = ShapeLod::until(1000.0);
    around.push(square(-5.0, 0.0, 1.0), &[0, 1, 2, 0, 2, 3]);
    around.push(square(5.0, 8.0, 1.0), &[0, 1, 2, 0, 2, 3]);
    let mut between = ShapeLod::until(1000.0);
    between.push(square(0.0, 0.0, 1.0), &[0, 1, 2, 0, 2, 3]);
    let shapes = [
        Shape { lods: vec![around] },
        Shape {
            lods: vec![between],
        },
    ];
    let mut instances = Instances::of_width(0);
    for model in 0..2u32 {
        instances.push(crate::model::Instance {
            node: (0, model),
            model: AssetKey(u64::from(model)),
            rows: crate::model::rows_at(Vec3::ZERO),
            sphere: [0.0, 0.0, 0.0, 12.0],
            fade: 1.0,
            words: &[],
        });
    }
    let met = pick(
        &ray([20.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        &instances,
        |model| Shaped::Mesh(&shapes[model.0 as usize]),
    )
    .expect("the square between");
    assert_eq!(met.node, (0, 1));
    assert!((met.distance - 20.0).abs() < 1e-4, "{}", met.distance);
}

/// A square of side 1 in the plane x = `x` of a model's own space, about the X axis.
fn facing(x: f32) -> [Vec3; 4] {
    let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)];
    corners.map(|(y, z)| Vec3::new(x, y, z))
}

#[test]
fn an_instance_turned_and_scaled_is_met_where_its_rows_put_its_triangles() {
    let mut lod = ShapeLod::until(1000.0);
    lod.push(facing(1.0), &[0, 1, 2, 0, 2, 3]);
    let shape = Shape { lods: vec![lod] };
    // Scaled by 3 along its own X, turned a quarter about Z, which carries +X to +Y, then stood at x = 10.
    let turn = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let (scale, stands) = (Vec3::new(3.0, 1.0, 1.0), Vec3::new(10.0, 0.0, 0.0));
    let placed = Affine3A::from_scale_rotation_translation(scale, turn, stands);
    let (m, t) = (placed.matrix3, placed.translation);
    let mut instances = Instances::of_width(0);
    instances.push(crate::model::Instance {
        node: (0, 0),
        model: AssetKey(1),
        rows: [
            [m.x_axis.x, m.y_axis.x, m.z_axis.x, t.x],
            [m.x_axis.y, m.y_axis.y, m.z_axis.y, t.y],
            [m.x_axis.z, m.y_axis.z, m.z_axis.z, t.z],
        ],
        sphere: [10.0, 0.0, 0.0, 4.0],
        fade: 1.0,
        words: &[],
    });
    let shaped = |_| Shaped::Mesh(&shape);
    // The square stands in the plane y = 3, from x = 9.5 to 10.5.
    let south = |x: f32| ray([x, 20.0, 0.2], [0.0, -1.0, 0.0]);
    let met = pick(&south(10.3), &instances, shaped).expect("the square, turned to face +Y");
    assert!((met.distance - 17.0).abs() < 1e-4, "{}", met.distance);
    assert_eq!(pick(&south(10.7), &instances, shaped), None);
    // Where the rows read the other way about would put it, there is nothing.
    let west = ray([30.0, 0.0, 0.2], [-1.0, 0.0, 0.0]);
    assert_eq!(pick(&west, &instances, shaped), None);
}

#[test]
fn a_triangle_behind_where_the_ray_starts_is_not_met() {
    // One model of two squares 10 m apart, and a ray that starts between them, inside the model's box.
    let mut lod = ShapeLod::until(1000.0);
    lod.push(facing(-5.0), &[0, 1, 2, 0, 2, 3]);
    lod.push(facing(5.0), &[0, 1, 2, 0, 2, 3]);
    let shape = Shape { lods: vec![lod] };
    let mut instances = Instances::of_width(0);
    instances.push(crate::model::Instance {
        node: (0, 0),
        model: AssetKey(1),
        rows: crate::model::rows_at(Vec3::ZERO),
        sphere: [0.0, 0.0, 0.0, 6.0],
        fade: 1.0,
        words: &[],
    });
    let shaped = |_| Shaped::Mesh(&shape);
    let between = pick(&ray([2.0, 0.0, 0.0], [1.0, 0.0, 0.0]), &instances, shaped);
    let met = between.expect("the square ahead");
    assert!((met.distance - 3.0).abs() < 1e-5, "{}", met.distance);
    // Past both, looking away, nothing is ahead.
    let past = ray([8.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(pick(&past, &instances, shaped), None);
}
