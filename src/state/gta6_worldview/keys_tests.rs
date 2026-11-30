//! The keys of GTA VI's World view, through real frames of the view with no window: a field that holds the keyboard takes its
//! keys, and letting go is the command of the World place, on the key a person bound it to. Delete's key is held by `whole`.
//!
//! ⚠ The view flies the viewer of the process, and the selection is the session's: the session here is a shell over a viewer of
//! this test's own, of the same install, so the view keeps it.

use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use or_world_gta6::index::MapRow;

use super::index::tests_support::index_with;
use super::pick::{camera, cube, made_up_map, pixel_of, ASPECT, LAMP, MAP, OFFSET, TREE, TREE_AT};
use super::stream::World;
use super::Viewer;
use crate::state::prefs::Game;
use crate::state::the_world_screen_has_a_manipulator::{key, moved, SIZE};
use crate::state::world_session::gta6::Gta6Session;
use crate::state::world_session::{ray_through, Picking, WorldKey};
use crate::state::AppState;
use crate::ui::panels::world_viewer::draw_view;
use crate::ui::shortcuts::{self, ShortcutMods};

/// Where the pointer rests over the view, clear of the panel beside it.
pub(super) const OVER_THE_VIEW: Vec2 = Vec2::new(40.0, 500.0);
/// What the field beside the view is known to egui by.
const FIELD: &str = "a_field_beside_the_gta_vi_view";

fn made_up_viewer() -> MutexGuard<'static, Viewer> {
    static VIEWER: LazyLock<Mutex<Viewer>> = LazyLock::new(Mutex::default);
    VIEWER.lock().unwrap_or_else(|p| p.into_inner())
}

/// One frame of GTA VI's view with a panel beside it that holds a field of text, with `events`.
pub(super) fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    text: &mut String,
    events: Vec<egui::Event>,
) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(SIZE.x, SIZE.y),
        )),
        events,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |ui| {
        egui::Panel::right("a_panel_beside_the_gta_vi_view")
            .exact_size(280.0)
            .show_inside(ui, |ui| {
                ui.add(egui::TextEdit::singleline(text).id(egui::Id::new(FIELD)));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| draw_view(ui, state, None));
    });
}

/// An app whose World screen shows the GTA VI build at `install`, an empty folder.
pub(super) fn showing(install: &std::path::Path) -> AppState {
    let mut state = AppState::new();
    (state.prefs.game_paths).set(Game::GtaVI, Some(install.to_path_buf()));
    state.prefs.active_game = Some(Game::GtaVI);
    assert!(
        !crate::ui::panels::world_viewer::fed(&state),
        "GTA VI's own view"
    );
    state
}

/// Puts the viewer of the process back at rest when the test that drew GTA VI's view ends.
// ⚠ The view opens that viewer on the test's folder, and the index it began stays a running job of the whole process until a frame polls it: every test that counts the jobs would list it. Held after the serial lock, so it goes first.
pub(super) struct AtRest;

impl Drop for AtRest {
    fn drop(&mut self) {
        *super::viewer() = Viewer::default();
    }
}

fn flown() -> Vec3 {
    super::viewer().camera.position
}

#[test]
fn a_letter_typed_into_a_field_beside_gta_vis_view_is_the_fields_and_flies_the_camera_only_once_no_field_holds_the_keyboard(
) {
    let _serial = crate::ui::theme::serial();
    let _rest = AtRest;
    let dir = tempfile::tempdir().expect("a scratch folder");
    let mut state = showing(dir.path());
    let (ctx, mut text) = (egui::Context::default(), String::new());
    frame(&ctx, &mut state, &mut text, vec![moved(OVER_THE_VIEW)]);
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new(FIELD)));
    frame(&ctx, &mut state, &mut text, Vec::new());
    assert!(ctx.egui_wants_keyboard_input(), "the field holds the keys");
    let stood = flown();

    // W goes down and stays down for some frames, with the pointer over the view all the while.
    let w = vec![key(egui::Key::W), egui::Event::Text("w".to_owned())];
    frame(&ctx, &mut state, &mut text, w);
    frame(&ctx, &mut state, &mut text, Vec::new());
    frame(&ctx, &mut state, &mut text, Vec::new());
    assert_eq!(text, "w");
    assert_eq!(
        flown(),
        stood,
        "a letter typed into a field flew the camera"
    );

    // The field lets the keyboard go with the key still down: the view takes it, and no letter more is typed.
    ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::new(FIELD)));
    frame(&ctx, &mut state, &mut text, Vec::new());
    frame(&ctx, &mut state, &mut text, Vec::new());
    assert_eq!(text, "w");
    assert_ne!(flown(), stood);
}

/// Poll the session `state` holds until `done` says so.
fn until(state: &mut AppState, what: &str, done: impl Fn(&mut AppState) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        state.world.session().expect("a session").poll();
        let wanted = made_up_viewer().selected(&mut Vec::new());
        for (_, model) in wanted.iter().flat_map(|s| s.wanted.iter()) {
            let mut viewer = made_up_viewer();
            viewer.hold_shape(*model, cube());
            viewer.selected(&mut vec![(*model, Some(true))]);
        }
        if done(state) {
            return;
        }
        assert!(Instant::now() < limit, "{what} did not come");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_key_of_letting_go_bound_again_lets_go_of_what_gta_vis_view_has_selected_and_escape_no_longer_does(
) {
    let _serial = crate::ui::theme::serial();
    let _rest = AtRest;
    let _english = crate::i18n::pin("en");
    let dir = tempfile::tempdir().expect("a scratch folder");
    let mut state = showing(dir.path());
    // The session of that install, over a world built by hand, in place of the one the view would open.
    let mut row: MapRow = bytemuck::Zeroable::zeroed();
    (row.name, row.offset, row.modes) = (MAP, OFFSET, 1);
    row.boxes = [
        -500.0, -500.0, -500.0, 500.0, 500.0, 500.0, -100.0, -100.0, -100.0, 100.0, 100.0, 100.0,
    ];
    let index = Arc::new(index_with(
        vec![PathBuf::from("made-up-keys.rpf")],
        &[(TREE, 400.0, Some(0x1000)), (LAMP, 400.0, Some(0x2000))],
        vec![row],
        Vec::new(),
    ));
    let install = dir.path().to_path_buf();
    *made_up_viewer() = Viewer {
        root: Some(install.clone()),
        world: Some(World::of_maps(
            Arc::clone(&index),
            Vec3::ZERO,
            1.0,
            vec![made_up_map()],
        )),
        index: Some(index),
        camera: camera(),
        ..Viewer::default()
    };
    let key_of = WorldKey {
        game: Game::GtaVI,
        install,
        options: Vec::new(),
    };
    let session = Gta6Session::over(key_of, made_up_viewer);
    state.world.hold(Box::new(session));
    let click = |state: &mut AppState| {
        let session = state.world.session().expect("a session");
        let (across, down) = pixel_of(&session.camera(), TREE_AT);
        let ray = ray_through(&session.camera(), ASPECT, across, down).expect("a ray");
        session.click(ray);
        until(state, "the answer of a click", |state| {
            !state.world.session().expect("a session").pick_pending()
        });
        state.world.session().expect("a session").picking()
    };
    until(&mut state, "the tree drawn", |_| {
        let selected = made_up_viewer().selected(&mut Vec::new());
        selected.is_some_and(|s| s.instances.iter().any(|i| i.node == (MAP, 0)))
    });
    assert!(matches!(click(&mut state), Picking::Picked(_)));

    // The pointer over the view, and the key of letting go as a person bound it: Escape no longer lets go, the new key does.
    let (ctx, mut text) = (egui::Context::default(), String::new());
    frame(&ctx, &mut state, &mut text, vec![moved(OVER_THE_VIEW)]);
    let picked = |state: &mut AppState| {
        let session = state.world.session().expect("the session the view kept");
        session.picking().picked().is_some()
    };
    assert!(
        picked(&mut state),
        "the view kept the session of its install"
    );
    let none = ShortcutMods::none();
    shortcuts::set_binding(
        &mut state.prefs,
        crate::ui::commands::Action::WorldLetGo,
        none,
        egui::Key::G,
    )
    .expect("no command holds G");
    frame(&ctx, &mut state, &mut text, vec![key(egui::Key::Escape)]);
    assert!(picked(&mut state), "Escape, bound to nothing, let go");
    frame(&ctx, &mut state, &mut text, vec![key(egui::Key::G)]);
    assert!(!picked(&mut state), "the key of letting go let nothing go");
}
