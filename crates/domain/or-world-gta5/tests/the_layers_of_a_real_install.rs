//! The layers of a real GTA V install at three fixed places, a city crossroads, open country and
//! the coast: what each layer gives, the files opened, the time a first and a second question
//! take, and the readings no file states held to what the install does state.
//!
//! ⚠ Needs an install: without one the test records a skip and has checked nothing. It reads
//! every map, type file and bound of the install where no index of it is kept under the build's
//! scratch folder, which is why the suite is in the slow tier.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use glam::Vec3;
use or_job::{Cancel, Progress};
use or_world::collision::GroundProbe;
use or_world::contract::{GameId, Keys, Opening, Worker, WorldInstall, WorldSpec, WorldTitle};
use or_world::kept;
use or_world::layers::{LayerAsk, LayerKind, LayersAnswer, Shape};
use or_world::model::Index;
use or_world_gta5::content_flags::content;
use or_world_gta5::layers::{self, cell_of_navmesh, cell_of_path_region};
use or_world_gta5::{linked, Gta5Title, Gta5World, MapData, ENHANCED, LEGACY, TITLE};

/// A city crossroads, open country and the coast, each as the column it is asked in.
const PLACES: [(&str, f32, f32); 3] = [
    ("a city crossroads", 228.0, -860.0),
    ("open country", 1700.0, 3250.0),
    ("the coast", -1850.0, -1230.0),
];

const WHAT: &str = "the_layers_of_a_real_install_at_three_places";

fn install() -> Option<(PathBuf, GameId, PathBuf)> {
    let roots = or_test_support::game_roots();
    let Some(root) = roots.first() else {
        or_test_support::skip_install(
            WHAT,
            format_args!("set {} to an install root", or_test_support::GAME_ROOT_ENV),
        );
        return None;
    };
    let Some(game) = or_title::Game::detect_from_root(root) else {
        or_test_support::skip_install(WHAT, "the folder holds no game");
        return None;
    };
    let Some(exe) = game.find_executable(root) else {
        or_test_support::skip_install(WHAT, "no executable, so no keys");
        return None;
    };
    let id = [LEGACY, ENHANCED]
        .into_iter()
        .find(|id| id.0 == game.profile().id());
    let Some(id) = id else {
        or_test_support::skip_install(WHAT, "the install is no GTA V");
        return None;
    };
    let root = std::fs::canonicalize(root).expect("the install's folder");
    Some((root, id, exe))
}

/// Where the index of the install is kept from one run to the next: under the build's own scratch folder.
fn config() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("gta5-over-a-real-install")
}

fn ask(install: &dyn WorldInstall, index: &Index, at: Vec3, asks: &[LayerAsk]) -> LayersAnswer {
    let mut worker = Worker::new();
    (install.layers(index, at, asks, &mut worker)).expect("the layers answer")
}

fn stem(logical: &str) -> String {
    let leaf = logical.rsplit('/').next().unwrap_or(logical);
    let stem = leaf.rsplit_once('.').map_or(leaf, |(stem, _)| stem);
    stem.to_ascii_lowercase()
}

#[test]
fn the_layers_of_a_real_install_at_three_places() {
    let Some((root, id, exe)) = install() else {
        return;
    };
    let (cancel, progress, config) = (Cancel::new(), Progress::new(), config());
    let opening = Opening {
        config: &config,
        keys: Keys::Executable(&exe),
        cancel: &cancel,
        progress: &progress,
    };
    let spec = WorldSpec::of(id, &root);
    let began = Instant::now();
    let install: Arc<dyn WorldInstall> = Gta5Title.open(&spec, &opening).expect("the world opens");
    let file = kept::file_for(&config, TITLE, &spec);
    let (index, report) = kept::refresh(TITLE, &spec, &*install, &file).expect("the index builds");
    let mut said = format!(
        "{} ({}): opened and indexed in {:.1} s, kept index {:?}\n",
        root.display(),
        id.0,
        began.elapsed().as_secs_f32(),
        report.verdict
    );
    let kinds = layers::kinds();
    let own = install
        .own()
        .and_then(|own| own.downcast_ref::<Gta5World>());
    let own = own.expect("the world is GTA V's own");
    let world = &linked(&index).expect("a GTA V link").world;
    let mut worker = Worker::new();
    let mut wrong: Vec<String> = Vec::new();
    // Maps near the places that hold occluders or state where far lights stand, with and without the flag that says so.
    let mut flagged = BTreeMap::from([("occluders", (0usize, 0usize)), ("far lights", (0, 0))]);
    let (mut nodes_in_cell, mut nodes_out, mut corners_in_cell, mut corners_out) = (0, 0, 0, 0);
    let (mut on_the_ground, mut off_the_ground, mut no_ground) = (0usize, 0usize, 0usize);
    // The navmesh polygons within 30 m whose middle has ground within a metre, further, or over none: what holds a corner's height.
    let mut walked = (0usize, 0usize, 0usize);
    for (name, x, y) in PLACES {
        let down = GroundProbe {
            max_rise: 0.0,
            max_drop: 3000.0,
            max_slope: 1.0,
        };
        // A node is asked from 3 m over it, down to 3 m under it.
        let probe = GroundProbe {
            max_drop: 6.0,
            ..down
        };
        let top = Vec3::new(x, y, 2000.0);
        let ground = (install.ground(&index, top, &down, &mut worker)).expect("the ground answers");
        let Some(ground) = ground else {
            wrong.push(format!("{name}: no ground under ({x}, {y})"));
            continue;
        };
        let at = Vec3::new(x, y, ground.position.z + 2.0);
        writeln!(said, "\n{name}, asked 2 m over the ground at {at}").expect("a line");
        for kind in &kinds {
            let one = [LayerAsk {
                layer: kind.id,
                radius: kind.radius as f32,
                most: None,
            }];
            let began = Instant::now();
            let first = ask(&*install, &index, at, &one);
            let first_took = began.elapsed();
            let began = Instant::now();
            let second = ask(&*install, &index, at, &one);
            let second_took = began.elapsed();
            let answer = &first.layers[0];
            writeln!(
                said,
                "  {:<17} within {:>4} m: {:>6} item(s), {:>6} left out, {:>4} lost, {:>3} file(s) opened, {:>2} unread, {:>2} categories; first {:>8.1} ms, second {:>7.1} ms",
                kind.word,
                kind.radius,
                answer.items.len(),
                answer.left_out,
                answer.unsound,
                first.opened.len(),
                first.unread.len(),
                first.categories.len(),
                first_took.as_secs_f64() * 1e3,
                second_took.as_secs_f64() * 1e3,
            )
            .expect("a line");
            if !second.opened.is_empty() || second.layers != first.layers {
                wrong.push(format!(
                    "{name}: `{}` asked again opens {} file(s), or answers otherwise",
                    kind.word,
                    second.opened.len()
                ));
            }
            let ordered = answer
                .items
                .windows(2)
                .all(|pair| pair[0].distance <= pair[1].distance);
            let within = (answer.items.iter())
                .all(|item| item.shape.sound() && item.distance <= kind.radius as f32);
            if !ordered || !within || answer.items.len() > kind.most {
                wrong.push(format!(
                    "{name}: `{}` is not cut, ordered and within",
                    kind.word
                ));
            }
            measure(kind, &first, |cell| match cell {
                Cell::Path(true) => nodes_in_cell += 1,
                Cell::Path(false) => nodes_out += 1,
                Cell::Nav(true) => corners_in_cell += 1,
                Cell::Nav(false) => corners_out += 1,
            });
            if kind.id == layers::NAVMESH {
                for item in answer.items.iter().filter(|item| item.distance <= 30.0) {
                    let middle = item.shape.anchor();
                    let from = middle + Vec3::Z * 3.0;
                    let under = install.ground(&index, from, &probe, &mut worker);
                    match under.expect("the ground answers") {
                        Some(hit) if (hit.position.z - middle.z).abs() <= 1.0 => walked.0 += 1,
                        Some(_) => walked.1 += 1,
                        None => walked.2 += 1,
                    }
                }
            }
            if kind.id == layers::ROAD_NODES {
                // The vehicle nodes within 100 m, each held to the ground under it.
                let vehicle = first.categories.iter().position(|c| c == "vehicle");
                for item in answer.items.iter().filter(|item| item.distance <= 100.0) {
                    if Some(item.category as usize) != vehicle {
                        continue;
                    }
                    let node = item.shape.anchor();
                    let from = node + Vec3::Z * 3.0;
                    let under = install.ground(&index, from, &probe, &mut worker);
                    match under.expect("the ground answers") {
                        Some(hit) if (hit.position.z - node.z).abs() <= 1.0 => on_the_ground += 1,
                        Some(_) => off_the_ground += 1,
                        None => no_ground += 1,
                    }
                }
            }
        }
        // What the flags of the maps near say against what the maps hold.
        for map in world.maps_near_column(x, y, 300.0) {
            let Some(bytes) = own.source().open(map.archive, &map.logical) else {
                continue;
            };
            let Some(root) = or_world_gta5::world_index::parse(&bytes) else {
                continue;
            };
            let Some(data) = MapData::new(&root) else {
                continue;
            };
            let holds = [
                (
                    "occluders",
                    data.box_occluders().count() + data.occlude_model_count() > 0,
                    content::OCCLUSION,
                ),
                (
                    "far lights",
                    data.distant_lod_lights().is_some_and(|l| !l.is_empty()),
                    content::DISTANT_LOD_LIGHTS,
                ),
            ];
            for (what, holds, flag) in holds {
                if holds {
                    let counts = flagged.get_mut(what).expect("a count");
                    match map.content_flags & flag != 0 {
                        true => counts.0 += 1,
                        false => counts.1 += 1,
                    }
                }
            }
        }
        // Every layer at once, and again.
        let every: Vec<LayerAsk> = (kinds.iter())
            .map(|kind| LayerAsk {
                layer: kind.id,
                radius: kind.radius as f32,
                most: None,
            })
            .collect();
        let again = ask(&*install, &index, at, &every);
        if !again.opened.is_empty() {
            wrong.push(format!(
                "{name}: every layer asked again opens {:?}",
                again.opened
            ));
        }
        if let Some((_, why)) = again.unread.first() {
            writeln!(said, "  the first unread file: {why}").expect("a line");
        }
        writeln!(said, "  unread files in all: {}", again.unread.len()).expect("a line");
    }
    writeln!(
        said,
        "\nroad nodes in the cell their region's name states: {nodes_in_cell} of {}; navmesh corners in the cell their mesh's name states: {corners_in_cell} of {}",
        nodes_in_cell + nodes_out,
        corners_in_cell + corners_out
    )
    .expect("a line");
    writeln!(
        said,
        "vehicle nodes within 100 m with ground within 1 m of them: {on_the_ground} of {} ({off_the_ground} further, {no_ground} over none)",
        on_the_ground + off_the_ground + no_ground
    )
    .expect("a line");
    writeln!(
        said,
        "navmesh polygons within 30 m with ground within 1 m of their middle: {} of {} ({} further, {} over none)",
        walked.0,
        walked.0 + walked.1 + walked.2,
        walked.1,
        walked.2
    )
    .expect("a line");
    writeln!(
        said,
        "maps within 300 m that hold a record, with and without the flag that says so: {flagged:?}"
    )
    .expect("a line");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("layers-{}.txt", id.0));
    std::fs::write(&out, &said).expect("the measures are written");
    println!("{said}");
    // What the layers rest on that no file states.
    if nodes_out > 0 || corners_out > 0 {
        wrong.push(format!("{nodes_out} road node(s) and {corners_out} navmesh corner(s) lie outside the cell their file's name states"));
    }
    for (what, (_, unflagged)) in &flagged {
        if *unflagged > 0 {
            wrong.push(format!(
                "{unflagged} map(s) hold {what} and do not state the flag the layer asks by"
            ));
        }
    }
    if nodes_in_cell == 0 || corners_in_cell == 0 {
        wrong.push("no road node or no navmesh corner was read at any place".into());
    }
    // ⚠ A polygon over no static bound is in an interior or on a prop, whose bounds this asks nothing of: it is told and not judged.
    if walked.0 == 0 || walked.0 * 10 < (walked.0 + walked.1) * 9 {
        wrong.push(
            "fewer than nine navmesh polygons in ten of those over ground stand within a metre of it"
                .into(),
        );
    }
    if on_the_ground * 10 < (on_the_ground + off_the_ground + no_ground) * 9 {
        wrong
            .push("fewer than nine vehicle nodes in ten stand within a metre of the ground".into());
    }
    assert!(wrong.is_empty(), "{}\n{said}", wrong.join("\n"));
}

/// What one item says of a reading no file states.
enum Cell {
    /// A road node, in the cell its region's name states or not.
    Path(bool),
    /// A corner of a navmesh polygon, in the cell its mesh's name states or not.
    Nav(bool),
}

fn measure(kind: &LayerKind, whole: &LayersAnswer, mut said: impl FnMut(Cell)) {
    let inside = |(min, max): (Vec3, Vec3), p: Vec3, slack: f32| {
        p.x >= min.x - slack && p.x <= max.x + slack && p.y >= min.y - slack && p.y <= max.y + slack
    };
    for item in &whole.layers[0].items {
        let stem = stem(&whole.files[item.file as usize]);
        match (&item.shape, kind.id) {
            (Shape::Point { at, .. }, layers::ROAD_NODES) => {
                let cell = cell_of_path_region(&stem).expect("a region's name states its cell");
                said(Cell::Path(inside(cell, *at, 0.0)));
            }
            (Shape::Polygon(corners), layers::NAVMESH) => {
                let cell = cell_of_navmesh(&stem).expect("a navmesh's name states its cell");
                for corner in corners {
                    said(Cell::Nav(inside(cell, *corner, 0.01)));
                }
            }
            _ => {}
        }
    }
}
