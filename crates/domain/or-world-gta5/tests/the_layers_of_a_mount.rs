//! The layers of a GTA V install built by hand, with one or two items of each layer at a known
//! place by the yard: each layer gives its item inside the radius and not outside, an answer is
//! cut nearest first and says what it left out, and the same question asked again opens no file.

mod compare;
mod forest_fixture;
mod hand_built;
mod world_fixture;

use std::sync::Arc;

use glam::Vec3;
use or_world::contract::{Worker, WorldInstall, WorldSpec};
use or_world::kept;
use or_world::layers::{LayerAnswer, LayerAsk, LayerId, LayerItem, LayersAnswer, Shape};
use or_world::model::Index;
use or_world_gta5::layers::{self, NODE_UNITS};
use or_world_gta5::{Gta5World, LEGACY, TITLE};

use forest_fixture::install;
use hand_built::layers::{AT, NAVMESH, NODES, REGION};
use world_fixture::mount;

/// The hand-built install, opened, with what keeps it on disk.
struct Scene {
    world: Arc<Gta5World>,
    index: Arc<Index>,
    _keeps: (tempfile::TempDir, tempfile::TempDir),
}

fn scene() -> Scene {
    let dir = install(&[("x64a.rpf", hand_built::files())]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let world = Arc::new(Gta5World::over(mount(dir.path()), dir.path().to_path_buf()));
    let spec = WorldSpec::of(LEGACY, dir.path());
    let file = kept::file_for(scratch.path(), TITLE, &spec);
    let install: &dyn WorldInstall = &*world;
    let (index, _) = kept::refresh(TITLE, &spec, install, &file).expect("the index builds");
    Scene {
        world,
        index: Arc::new(index),
        _keeps: (dir, scratch),
    }
}

impl Scene {
    fn ask(&self, at: Vec3, asks: &[LayerAsk]) -> LayersAnswer {
        let mut worker = Worker::new();
        let install: &dyn WorldInstall = &*self.world;
        (install.layers(&self.index, at, asks, &mut worker)).expect("the layers answer")
    }

    /// The whole answer and the one layer of it, `layer` asked within `radius` metres of `at`.
    fn one(&self, layer: LayerId, at: Vec3, radius: f32) -> (LayersAnswer, LayerAnswer) {
        let ask = LayerAsk {
            layer,
            radius,
            most: None,
        };
        let whole = self.ask(at, &[ask]);
        let of = whole.layers[0].clone();
        (whole, of)
    }
}

fn word(layer: LayerId) -> &'static str {
    let kinds = layers::kinds();
    kinds
        .iter()
        .find(|kind| kind.id == layer)
        .expect("a layer")
        .word
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-3
}

/// The categories and the addresses of `answer`, in its order.
fn named(whole: &LayersAnswer, answer: &LayerAnswer) -> Vec<(String, String)> {
    let name = |item: &LayerItem| {
        (
            whole.category(item).to_owned(),
            whole.address(word(answer.layer), item),
        )
    };
    answer.items.iter().map(name).collect()
}

#[test]
fn the_static_collision_is_the_triangles_of_the_floor_by_their_material() {
    let scene = scene();
    let (whole, floor) = scene.one(layers::COLLISION, AT, 40.0);
    // The floor is a level square of two triangles 2 m under the place asked.
    assert_eq!(floor.items.len(), 2, "{floor:?}");
    for item in &floor.items {
        let Shape::Polygon(corners) = &item.shape else {
            panic!("a piece of the floor is {:?}", item.shape);
        };
        assert_eq!(corners.len(), 3);
        assert!(corners.iter().all(|corner| corner.z == hand_built::FLOOR));
        assert!((item.distance - (AT.z - hand_built::FLOOR)).abs() < 1e-3);
        assert_eq!(whole.category(item), "material 33");
    }
    let addresses: Vec<String> = named(&whole, &floor).into_iter().map(|(_, a)| a).collect();
    assert_eq!(
        addresses,
        [
            "collision@platform:/levels/m_yard_0.ybn#0.0",
            "collision@platform:/levels/m_yard_0.ybn#0.1"
        ]
    );
    assert_eq!(whole.opened, ["platform:/levels/m_yard_0.ybn"]);
    // 2 m is out of a radius of 1.5 m, and a place 200 m off is out of the bound's box: no file is opened for it.
    assert!(scene.one(layers::COLLISION, AT, 1.5).1.items.is_empty());
    let (far, none) = scene.one(layers::COLLISION, AT + Vec3::X * 200.0, 40.0);
    assert!(none.items.is_empty() && far.opened.is_empty() && far.reused == 0);
}

#[test]
fn the_road_nodes_and_links_are_where_their_region_states_them_by_their_kind() {
    let scene = scene();
    let (whole, nodes) = scene.one(layers::ROAD_NODES, AT, 300.0);
    let file = format!("platform:/levels/paths/nodes{REGION}.ynd");
    let expected =
        |place: usize, kind: &str| (kind.to_owned(), format!("road-nodes@{file}#{place}"));
    // Nearest first: the node under the place asked, the pedestrian node 8 m off, the node 10 m off.
    assert_eq!(
        named(&whole, &nodes),
        [
            expected(0, "vehicle"),
            expected(2, "pedestrian"),
            expected(1, "vehicle")
        ]
    );
    let places: Vec<Vec3> = (nodes.items.iter())
        .map(|item| item.shape.anchor())
        .collect();
    let at = |node: usize| Vec3::from(NODES[node]);
    assert!(near(places[0], at(0)) && near(places[1], at(2)) && near(places[2], at(1)));
    // A node stores quarters of a metre across and thirty-seconds of one in height.
    assert_eq!(NODE_UNITS, (4.0, 32.0));
    assert_eq!(whole.opened, std::slice::from_ref(&file));

    let (whole, links) = scene.one(layers::ROAD_LINKS, AT, 300.0);
    assert_eq!(whole.opened, Vec::<String>::new(), "the region is held");
    assert_eq!(whole.reused, 1);
    let ends: Vec<(Vec3, Vec3)> = (links.items.iter())
        .map(|item| match &item.shape {
            Shape::Segment { from, to } => (*from, *to),
            other => panic!("a link is {other:?}"),
        })
        .collect();
    assert_eq!(ends.len(), 2, "one link each way");
    assert!(near(ends[0].0, at(0)) && near(ends[0].1, at(1)));
    assert!(near(ends[1].0, at(1)) && near(ends[1].1, at(0)));
    assert_eq!(
        named(&whole, &links)[1],
        ("vehicle".to_owned(), format!("road-links@{file}#1.0"))
    );
    // The cell of the region is 3,192 m from a place 2 km west of the grid's corner: nothing is opened.
    let off = Vec3::new(-8192.0 - 2000.0, 0.0, 0.0);
    let (far, none) = scene.one(layers::ROAD_NODES, off, 300.0);
    assert!(none.items.is_empty() && far.opened.is_empty() && far.reused == 0);
    // Inside the cell and 9 m from the nearest node: the file is asked and gives nothing within 5 m.
    let (_, none) = scene.one(layers::ROAD_NODES, AT + Vec3::new(0.0, -9.0, -2.0), 5.0);
    assert!(none.items.is_empty());
}

#[test]
fn the_occluders_are_the_boxes_and_the_triangles_their_map_states() {
    let scene = scene();
    let (whole, boxes) = scene.one(layers::OCCLUDER_BOXES, AT, 300.0);
    assert_eq!(boxes.items.len(), hand_built::boxes().len());
    assert_eq!(whole.opened, ["platform:/levels/m_hides.ymap"]);
    // The first box: 10 by 4 by 2 m about (-5000, 10, 3), unturned.
    let [x, y, z, _, length, width, height, _] = hand_built::boxes()[0].map(|n| f32::from(n) / 4.0);
    let first = (boxes.items.iter())
        .find(|item| item.place == 0)
        .expect("the first box");
    let Shape::Box { centre, half, turn } = &first.shape else {
        panic!("an occluder is {:?}", first.shape);
    };
    assert!(near(*centre, Vec3::new(x, y, z)));
    assert!(near(*half, Vec3::new(length, width, height) * 0.5));
    assert!(near(*turn * Vec3::X, Vec3::X), "it states no turn");
    // The second states a sine of 4 and a cosine of 3: its length runs along (4, 3) over 5.
    let second = (boxes.items.iter())
        .find(|item| item.place == 1)
        .expect("the second box");
    let Shape::Box { turn, .. } = &second.shape else {
        panic!("an occluder is {:?}", second.shape);
    };
    assert!(near(*turn * Vec3::X, Vec3::new(0.8, 0.6, 0.0)));
    assert_eq!(whole.category(first), "box occluder");

    let (whole, models) = scene.one(layers::OCCLUDE_MODELS, AT, 300.0);
    // The one model whose bytes are whole is a square of two triangles, named by its place in the file; the two that are not give none and are counted.
    let parts: Vec<(u32, Option<u32>)> = (models.items.iter())
        .map(|item| (item.place, item.part))
        .collect();
    let square = hand_built::SQUARE as u32;
    assert_eq!(parts.len(), 2);
    assert!(parts.contains(&(square, Some(0))) && parts.contains(&(square, Some(1))));
    assert_eq!(models.unsound, hand_built::occlude_models().len() - 1);
    assert!(
        whole.opened.is_empty() && whole.reused == 1,
        "the map is held"
    );
    assert!(scene
        .one(layers::OCCLUDER_BOXES, AT, 2.0)
        .1
        .items
        .is_empty());
}

#[test]
fn the_far_lights_the_parked_vehicles_and_the_time_cycle_zones_are_their_maps_records() {
    let scene = scene();
    let (whole, lights) = scene.one(layers::FAR_LIGHTS, AT, 1000.0);
    let stated = hand_built::far_lights();
    assert_eq!(lights.items.len(), stated.len());
    // Nearest first, and the map that states where they stand is the one opened.
    assert!(near(
        lights.items[0].shape.anchor(),
        Vec3::from(stated[0].at)
    ));
    assert_eq!(whole.opened, ["platform:/levels/m_lights_far.ymap"]);
    assert_eq!(whole.category(&lights.items[0]), "category 0");
    assert!(scene.one(layers::FAR_LIGHTS, AT, 3.0).1.items.is_empty());

    let (whole, parked) = scene.one(layers::PARKED_VEHICLES, AT, 150.0);
    let (at, _, _, model) = hand_built::PARKED;
    let [car] = parked.items.as_slice() else {
        panic!("one parked vehicle, and {parked:?}");
    };
    let Shape::Box { centre, half, turn } = &car.shape else {
        panic!("a parked vehicle is {:?}", car.shape);
    };
    assert!(near(*centre, Vec3::from(at)));
    assert!(
        near(*turn * Vec3::X, Vec3::Y),
        "its length runs the way it heads"
    );
    assert!(
        half.x > half.y && half.y > half.z,
        "longer than wide, wider than high"
    );
    let hashed = format!("{:#010x}", or_io::string_hash(model.as_bytes()));
    assert_eq!(
        named(&whole, &parked),
        [(
            hashed,
            "parked-vehicles@platform:/levels/m_hides.ymap#0".to_owned()
        )]
    );
    assert!(scene
        .one(layers::PARKED_VEHICLES, AT, 4.0)
        .1
        .items
        .is_empty());

    let (whole, zones) = scene.one(layers::TIME_CYCLE_ZONES, AT, 500.0);
    let (name, (min, max)) = hand_built::ZONE;
    let [zone] = zones.items.as_slice() else {
        panic!("one zone, and {zones:?}");
    };
    let Shape::Box { centre, half, .. } = &zone.shape else {
        panic!("a zone is {:?}", zone.shape);
    };
    assert!(near(*centre, (Vec3::from(min) + Vec3::from(max)) * 0.5));
    assert!(near(*half, (Vec3::from(max) - Vec3::from(min)) * 0.5));
    assert_eq!(zone.distance, 0.0, "the place asked is inside it");
    let hashed = format!("{:#010x}", or_io::string_hash(name.as_bytes()));
    assert_eq!(whole.category(zone), hashed);
}

#[test]
fn the_navmesh_is_found_by_the_cell_its_name_states() {
    let scene = scene();
    let (whole, mesh) = scene.one(layers::NAVMESH, AT, 75.0);
    let [polygon] = mesh.items.as_slice() else {
        panic!("one polygon, and {mesh:?} of {whole:?}");
    };
    let Shape::Polygon(corners) = &polygon.shape else {
        panic!("a polygon is {:?}", polygon.shape);
    };
    let stated = hand_built::layers::navmesh_corners();
    assert_eq!(corners.len(), 3);
    assert!(corners.iter().zip(stated).all(|(a, b)| near(*a, b)));
    assert_eq!(
        whole.opened,
        [format!("platform:/levels/navmeshes/{NAVMESH}.ynv")]
    );
    // Each edge of the one polygon states a polygon across it, so it is none the mesh has shut off.
    assert_eq!(whole.category(polygon), "open");
    let (far, none) = scene.one(layers::NAVMESH, AT - Vec3::X * 300.0, 75.0);
    assert!(none.items.is_empty() && far.opened.is_empty());
}

#[test]
fn the_boxes_of_the_maps_that_stream_are_named_and_open_no_file() {
    let scene = scene();
    let (whole, maps) = scene.one(layers::MAP_BOXES, AT, 300.0);
    let names: Vec<String> = named(&whole, &maps).into_iter().map(|(_, a)| a).collect();
    for map in ["m_yard", "m_hides", "m_lights", "m_lights_far"] {
        let address = format!("map-boxes@platform:/levels/{map}.ymap#0");
        assert!(names.contains(&address), "{map} of {names:?}");
    }
    assert!(!names.iter().any(|name| name.contains("m_night")));
    assert!(whole.opened.is_empty() && whole.reused == 0);
    assert!(maps.items.iter().all(|item| item.distance == 0.0));
    // 5 km over the yard is in the column of every map and within reach of none: no box is given, and no map is opened for its records.
    let over = AT + Vec3::Z * 5000.0;
    assert!(scene.one(layers::MAP_BOXES, over, 300.0).1.items.is_empty());
    for layer in [layers::OCCLUDER_BOXES, layers::PARKED_VEHICLES] {
        let (whole, none) = scene.one(layer, over, 300.0);
        assert!(none.items.is_empty());
        assert_eq!(whole.opened, Vec::<String>::new());
    }
}

#[test]
fn an_answer_is_cut_nearest_first_says_what_it_left_out_and_a_second_opens_no_file() {
    let scene = scene();
    let every: Vec<LayerAsk> = (layers::kinds().iter())
        .map(|kind| LayerAsk {
            layer: kind.id,
            radius: kind.radius as f32,
            most: None,
        })
        .collect();
    let first = scene.ask(AT, &every);
    assert!(first.unread.is_empty(), "{:?}", first.unread);
    assert!(first.layers.iter().all(|layer| !layer.items.is_empty()));
    assert!(!first.opened.is_empty());
    let second = scene.ask(AT, &every);
    assert_eq!(second.opened, Vec::<String>::new());
    assert_eq!(second.reused, first.opened.len());
    assert_eq!(second.layers, first.layers);

    let cut = LayerAsk {
        layer: layers::ROAD_NODES,
        radius: 300.0,
        most: Some(2),
    };
    let answer = &scene.ask(AT, &[cut]).layers[0];
    let distances: Vec<f32> = answer.items.iter().map(|item| item.distance).collect();
    assert_eq!(distances.len(), 2);
    assert!((distances[0] - 2.0).abs() < 1e-3 && distances[0] < distances[1]);
    assert_eq!((answer.left_out, answer.most), (1, 2));
}

#[test]
fn a_layer_the_world_does_not_state_is_refused_and_a_radius_that_is_none_reads_nothing() {
    let scene = scene();
    let mut worker = Worker::new();
    let install: &dyn WorldInstall = &*scene.world;
    let ask = |layer, radius| LayerAsk {
        layer,
        radius,
        most: None,
    };
    let unstated = install.layers(&scene.index, AT, &[ask(LayerId(999), 10.0)], &mut worker);
    assert!(unstated.is_err());
    for radius in [f32::NAN, -1.0, f32::INFINITY] {
        let none = scene.ask(
            AT,
            &[ask(layers::COLLISION, radius), ask(layers::NAVMESH, radius)],
        );
        assert!(none.layers.iter().all(|layer| layer.items.is_empty()));
        assert!(none.opened.is_empty(), "{radius}: {:?}", none.opened);
    }
}
