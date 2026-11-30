//! The layers of the World screen over the install `or-world-gta5` builds by hand, with no window: with no layer on nothing is
//! asked, a layer switched on is answered about the camera and its section says the answer's own counts, and a click on an item
//! of a layer that is shown takes the item and never asks what stands behind it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use or_world::contract::Worker;
use or_world::gizmo::View;
use or_world::layers::{LayerAsk, LayerId};
use or_world_gta5::layers::{MAP_BOXES, ROAD_LINKS, ROAD_NODES};

use super::the_world_screen_edits_a_project::{session, world};
use super::the_world_screen_has_a_manipulator::{button, frame, moved, SIZE};
use super::world_session::layers::{LayerPicture, SCREEN_MOST};
use super::world_session::Picking;
use super::AppState;
use crate::hand_built::layers::{NODES, REGION};
use crate::ui::panels::world_viewer_layers::{count_line, counts_of, legend_rows, selection_lines};

/// Where the camera stands over the yard: 20 m south of the first road node and 10 m over it, looking at it.
const EYE: Vec3 = Vec3::new(-5000.0, -20.0, 13.0);
const PATIENCE: Duration = Duration::from_secs(20);

/// The app over the hand-built world with the camera at [`EYE`], looking down at the first road node.
fn over_the_yard(dir: &std::path::Path) -> (AppState, [tempfile::TempDir; 2]) {
    let (mut state, folders) = world(dir, false);
    let session = session(&mut state);
    let mut camera = session.camera();
    let towards = Vec3::from(NODES[0]) - EYE;
    (camera.position, camera.yaw) = (EYE, 0.0);
    camera.pitch = towards.z.atan2(towards.truncate().length());
    session.set_camera(camera);
    (state, folders)
}

fn polled(state: &mut AppState, times: usize) {
    for _ in 0..times {
        session(state).poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn answered(state: &mut AppState) -> u64 {
    let layers = session(state)
        .layers()
        .expect("a GTA V world states layers");
    layers.answered()
}

/// Show `shown`, and the picture that answers it.
fn shown(state: &mut AppState, shown: &[(LayerId, f32)]) -> Arc<LayerPicture> {
    let layers = session(state)
        .layers()
        .expect("a GTA V world states layers");
    layers.show(shown.to_vec());
    let started = Instant::now();
    loop {
        session(state).poll();
        let layers = session(state).layers().expect("layers");
        let eye = EYE;
        let answers = |picture: &&Arc<LayerPicture>| {
            let asked: Vec<(LayerId, f32)> = (picture.question.asks.iter())
                .map(|ask| (ask.layer, ask.radius))
                .collect();
            asked == shown && picture.question.at.distance(eye) < 500.0
        };
        if let Some(picture) = layers.picture().filter(answers) {
            return Arc::clone(picture);
        }
        assert!(started.elapsed() < PATIENCE, "the layers were not answered");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn with_no_layer_on_nothing_is_asked_and_a_layer_switched_on_is_answered_about_the_camera() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (mut state, _folders) = over_the_yard(dir.path());
    polled(&mut state, 30);
    let layers = session(&mut state)
        .layers()
        .expect("a GTA V world states layers");
    assert_eq!(layers.kinds.len(), or_world_gta5::layers::kinds().len());
    assert!(layers.picture().is_none() && !layers.pending());
    assert_eq!(
        answered(&mut state),
        0,
        "nothing is on, and nothing was asked"
    );

    let picture = shown(&mut state, &[(ROAD_NODES, 300.0)]);
    assert_eq!(picture.question.at, EYE);
    // The answer is the world's own to the same question.
    let (install, index) = session(&mut state).opened().expect("an open world");
    let ask = LayerAsk {
        layer: ROAD_NODES,
        radius: 300.0,
        most: Some(SCREEN_MOST),
    };
    let direct = (install.layers(&index, EYE, &[ask], &mut Worker::new())).expect("an answer");
    let held = picture.answer.as_ref().expect("the layers answered");
    assert_eq!(held.layers, direct.layers);
    // The section says the answer's own counts.
    assert_eq!(counts_of(&picture, ROAD_NODES), Some((NODES.len(), 0)));
    assert_eq!(
        count_line(Some(&picture), ROAD_NODES, 300.0),
        tr!(
            "Within {radius} m: {count}",
            radius = 300,
            count = NODES.len()
        )
    );
    assert_eq!(
        counts_of(&picture, ROAD_LINKS),
        None,
        "a layer that is off has no count"
    );
    let rows: Vec<(String, usize)> = (legend_rows(held).into_iter())
        .map(|(category, _, count)| (category, count))
        .collect();
    assert_eq!(
        rows,
        [("vehicle".to_owned(), 2), ("pedestrian".to_owned(), 1)]
    );

    // A step of the camera well inside the radius asks nothing again; one past a quarter of it does.
    let before = answered(&mut state);
    let mut camera = session(&mut state).camera();
    camera.position += Vec3::X * 2.0;
    session(&mut state).set_camera(camera.clone());
    polled(&mut state, 30);
    assert_eq!(answered(&mut state), before);
    camera.position += Vec3::X * 100.0;
    session(&mut state).set_camera(camera);
    let started = Instant::now();
    while answered(&mut state) == before {
        polled(&mut state, 1);
        assert!(
            started.elapsed() < PATIENCE,
            "the layers were not asked again"
        );
    }

    // Switched off, the picture goes and nothing more is asked.
    let layers = session(&mut state).layers().expect("layers");
    layers.show(Vec::new());
    assert!(layers.picture().is_none());
    polled(&mut state, 5);
    let before = answered(&mut state);
    let mut camera = session(&mut state).camera();
    camera.position += Vec3::X * 300.0;
    session(&mut state).set_camera(camera);
    polled(&mut state, 30);
    assert_eq!(answered(&mut state), before);
}

#[test]
fn a_layer_switched_off_leaves_the_picture_at_once_and_the_rest_is_not_asked_again() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (mut state, _folders) = over_the_yard(dir.path());
    let both = shown(&mut state, &[(ROAD_NODES, 300.0), (MAP_BOXES, 300.0)]);
    assert!(counts_of(&both, MAP_BOXES).is_some_and(|(count, _)| count > 0));
    let before = answered(&mut state);
    // No poll between: the frame that follows the switch draws and picks from what is held.
    let layers = session(&mut state).layers().expect("layers");
    layers.show(vec![(ROAD_NODES, 300.0)]);
    let held = Arc::clone(layers.picture().expect("the road nodes stay"));
    assert_eq!(counts_of(&held, MAP_BOXES), None);
    assert_eq!(counts_of(&held, ROAD_NODES), counts_of(&both, ROAD_NODES));
    let asked: Vec<LayerId> = held.question.asks.iter().map(|ask| ask.layer).collect();
    assert_eq!(asked, [ROAD_NODES]);
    // What is held answers what is shown, so the world is not asked again.
    polled(&mut state, 30);
    assert_eq!(answered(&mut state), before);
    // An answer that comes for layers since switched off is not taken as the picture.
    let layers = session(&mut state).layers().expect("layers");
    layers.show(vec![(ROAD_NODES, 300.0), (ROAD_LINKS, 300.0)]);
    session(&mut state).poll();
    let layers = session(&mut state).layers().expect("layers");
    layers.show(vec![(MAP_BOXES, 300.0)]);
    let started = Instant::now();
    while answered(&mut state) == before {
        std::thread::sleep(Duration::from_millis(5));
        assert!(started.elapsed() < PATIENCE, "the layers were not answered");
    }
    session(&mut state).poll();
    let layers = session(&mut state).layers().expect("layers");
    let drawn = layers.picture().map(|picture| {
        let asks = picture.question.asks.iter();
        asks.map(|ask| ask.layer).collect::<Vec<_>>()
    });
    assert!(
        drawn.as_ref().is_none_or(|drawn| drawn == &[MAP_BOXES]),
        "{drawn:?} is held while the map boxes alone are shown"
    );
}

#[test]
fn an_answer_cut_at_the_screens_count_says_how_many_it_left_out() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (mut state, _folders) = over_the_yard(dir.path());
    let picture = shown(&mut state, &[(MAP_BOXES, 300.0)]);
    let (count, left) = counts_of(&picture, MAP_BOXES).expect("the layer answered");
    assert!(count > 0 && left == 0);
    // The same answer with one item more than it gave is said as cut.
    let mut cut = picture.answer.clone().expect("an answer");
    cut.layers[0].left_out = 7;
    let cut = LayerPicture {
        question: picture.question.clone(),
        answer: Ok(cut),
    };
    assert_eq!(
        count_line(Some(&cut), MAP_BOXES, 300.0),
        tr!(
            "Within {radius} m: {count} nearest drawn, {left} more left out",
            radius = 300,
            count = count,
            left = 7
        )
    );
    assert_eq!(count_line(None, MAP_BOXES, 300.0), tr!("Being read…"));
}

/// The view as the frames draw it.
fn screen(state: &mut AppState) -> View {
    View {
        view_proj: session(state).camera().view_proj(SIZE.x / SIZE.y),
        origin: Vec2::ZERO,
        size: SIZE,
    }
}

fn click(ctx: &egui::Context, state: &mut AppState, at: Vec2) {
    frame(ctx, state, vec![moved(at)]);
    frame(ctx, state, vec![button(at, true)]);
    frame(ctx, state, vec![button(at, false)]);
}

#[test]
fn a_click_on_an_item_of_a_layer_that_is_shown_takes_the_item_and_asks_nothing_of_what_stands_behind(
) {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (mut state, _folders) = over_the_yard(dir.path());
    let ctx = egui::Context::default();
    frame(&ctx, &mut state, Vec::new());
    let node = screen(&mut state)
        .project(Vec3::from(NODES[0]))
        .expect("the node is in view");
    assert!(node.x > 0.0 && node.x < SIZE.x && node.y > 0.0 && node.y < SIZE.y);

    // With the layer off the click is the world's: the ray is asked of what stands there.
    click(&ctx, &mut state, node);
    assert!(session(&mut state)
        .layers()
        .expect("layers")
        .picked()
        .is_none());
    assert!(
        session(&mut state).pick_pending()
            || !matches!(session(&mut state).picking(), Picking::Nothing),
        "a click with no layer on asks the world what stands under it"
    );
    session(&mut state).clear_pick();
    polled(&mut state, 20);

    shown(&mut state, &[(ROAD_NODES, 300.0)]);
    click(&ctx, &mut state, node);
    let held = session(&mut state).layers().expect("layers");
    let picked = held
        .picked()
        .cloned()
        .expect("the node under the click is taken");
    let file = format!("platform:/levels/paths/nodes{REGION}.ynd");
    assert_eq!(picked.address, format!("road-nodes@{file}#0"));
    assert_eq!(
        (picked.layer, picked.file.as_str()),
        (ROAD_NODES, file.as_str())
    );
    assert_eq!(picked.at, Vec3::from(NODES[0]));
    assert!(
        !session(&mut state).pick_pending(),
        "nothing is asked of what stands behind"
    );
    assert!(matches!(session(&mut state).picking(), Picking::Nothing));
    // The Selection section says what it is and where its file is.
    let kinds = or_world_gta5::layers::kinds();
    let lines = selection_lines(&picked, &kinds);
    assert_eq!(
        lines[0],
        tr!(
            "{layer}: {category}",
            layer = tr!("Road nodes"),
            category = "vehicle"
        )
    );
    assert!(lines.contains(&tr!("Stated by {file}", file = file)));
    assert!(lines.contains(&tr!("Address: {address}", address = picked.address)));

    // A click where no item is lets the item go and is the world's again.
    let off = Vec2::new(SIZE.x * 0.1, SIZE.y * 0.1);
    click(&ctx, &mut state, off);
    assert!(session(&mut state)
        .layers()
        .expect("layers")
        .picked()
        .is_none());
}
