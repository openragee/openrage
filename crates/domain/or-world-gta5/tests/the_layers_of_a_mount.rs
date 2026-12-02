//! The layers of a GTA V install built by hand, with one or two items of each layer at a known
//! place by the yard: each layer gives its item inside the radius and not outside, an answer is
//! cut nearest first and says what it left out, and the same question asked again opens no file.

mod compare;

use or_world_gta5::test_fixtures::{forest_fixture, hand_built, world_fixture};

use std::sync::Arc;

use glam::Vec3;
use or_world::contract::{Worker, WorldInstall, WorldSpec};
use or_world::kept;
use or_world::layers::{LayerAnswer, LayerAsk, LayerId, LayersAnswer, Shape};
use or_world::model::Index;
use or_world_gta5::layers;
use or_world_gta5::{Gta5World, LEGACY, TITLE};

use forest_fixture::install;
use hand_built::layers::AT;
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

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-3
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
