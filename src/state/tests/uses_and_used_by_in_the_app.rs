//! A model's row offers Uses, which lists what `openrage-cli depends` says its
//! file uses and opens each, and Placed by, which lists the maps placing it;
//! the install is read once, as a job, the first time either asks.
//!
//! ⚠ The install is built here, its `.ytyp` and `.ymap` written as PSO from
//! the schema [`library`] declares, so a clean checkout with no schema
//! snapshot reads them as a retail install's are read.

use egui::accesskit::Role;

use crate::state::document_io::empty_file_bytes_for_kind;
use crate::state::tests::support::archives::archive;
use crate::state::tests::support::uses::{
    clis_set, cold, listed, opened_entries, placing, types, Screen, PROPS,
};
use crate::state::{AppState, DocumentKind, Prefs};
const MAP: &str = "x64e.rpf/levels/gta5/hw_props.ymap";
/// What the jobs list calls the install's read.
const JOB: &str = "Uses and Placed by";

/// `hw_props.ymap`, placing `prop_bench` twice.
fn map() -> Vec<u8> {
    placing("hw_props")
}

/// An install: `common.rpf`, which a mount needs, and `x64e.rpf`, holding the
/// map and `props.rpf`, which holds the two drawables, a texture dictionary
/// and the type file declaring them.
fn install() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("an install folder");
    let ydr = empty_file_bytes_for_kind(DocumentKind::Ydr).expect("a blank drawable");
    let ytd = empty_file_bytes_for_kind(DocumentKind::Ytd).expect("a blank texture dictionary");
    let props = archive(&[
        ("prop_bench.ydr", &ydr),
        ("prop_lamp.ydr", &ydr),
        ("props_txd.ytd", &ytd),
        ("v_props.ytyp", &types()),
    ]);
    let x64e = archive(&[
        ("levels/gta5/props.rpf", &props),
        ("levels/gta5/hw_props.ymap", &map()),
    ]);
    let common = archive(&[("data/readme.txt", b"common")]);
    std::fs::write(dir.path().join("common.rpf"), common).expect("common.rpf");
    std::fs::write(dir.path().join("x64e.rpf"), x64e).expect("x64e.rpf");
    dir
}

fn reading(state: &AppState) -> bool {
    (state.running_jobs().iter()).any(|job| job.kind.label() == JOB)
}

fn read(state: &AppState) -> bool {
    (state.jobs.ended().iter()).any(|job| job.kind.label() == JOB)
}

const LOOKING: &str = "Looking for what it uses…";

#[test]
fn a_drawables_uses_lists_its_texture_dictionary_and_opens_it() {
    let root = install();
    let clis = clis_set(root.path(), "prop_bench.ydr");
    assert!(
        clis.contains(&"props_txd.ytd".to_string()),
        "the command's set has the dictionary: {clis:?}"
    );
    let (mut state, tree) = cold(root.path());
    let screen = Screen::new();

    let bench = format!("{PROPS}/prop_bench.ydr");
    let first = screen.submenu(&mut state, tree, root.path(), &bench, "Uses");
    assert!(
        first.iter().any(|d| d.label == LOOKING),
        "the menu says it is looking until the install is read: {:?}",
        first.iter().map(|d| &d.label).collect::<Vec<_>>()
    );
    let drawn = screen.until(
        &mut state,
        "Uses never listed the dictionary",
        |_, drawn| {
            listed(drawn)
                .iter()
                .any(|d| d.label.starts_with("props_txd.ytd"))
        },
    );
    assert!(
        read(&state) && !reading(&state),
        "the install was read as a job of the jobs list: {:?}",
        state.jobs.ended()
    );
    let mut shown: Vec<String> = (listed(&drawn).iter())
        .filter_map(|d| d.label.split(' ').next())
        .map(String::from)
        .collect();
    shown.sort();
    let others: Vec<String> = clis.into_iter().filter(|f| f != "prop_bench.ydr").collect();
    assert_eq!(
        shown, others,
        "Uses lists what the command exports with the drawable, the drawable aside"
    );

    let txd = (listed(&drawn).into_iter())
        .find(|d| d.label.starts_with("props_txd.ytd"))
        .map(|d| d.at)
        .expect("listed above");
    screen.click(&mut state, txd, egui::PointerButton::Primary);
    let opened = format!("{PROPS}/props_txd.ytd");
    screen.until(&mut state, "the dictionary never opened", |state, _| {
        opened_entries(state, tree).contains(&opened)
    });
}

#[test]
fn a_dependency_the_install_does_not_hold_shows_disabled_with_the_reason() {
    let root = install();
    let (mut state, tree) = cold(root.path());
    let screen = Screen::new();

    let bench = format!("{PROPS}/prop_bench.ydr");
    screen.submenu(&mut state, tree, root.path(), &bench, "Uses");
    screen.until(&mut state, "Uses never answered", |_, drawn| {
        !listed(drawn).is_empty()
    });

    let lamp = format!("{PROPS}/prop_lamp.ydr");
    let drawn = screen.submenu(&mut state, tree, root.path(), &lamp, "Uses");
    assert!(
        !drawn.iter().any(|d| d.label == LOOKING),
        "the install is read once, so a second menu answers at once"
    );
    let missing = format!("{:#010X}.ytd", or_io::string_hash(b"lamp_txd"));
    let item = (drawn.iter())
        .find(|d| d.role == Role::Button && d.label.starts_with(&missing))
        .unwrap_or_else(|| {
            panic!(
                "no {missing}: {:?}",
                drawn.iter().map(|d| &d.label).collect::<Vec<_>>()
            )
        });
    assert!(
        item.disabled && item.label.contains("not in this install"),
        "a dependency the install lacks is offered disabled with the reason: {item:?}"
    );
    assert!(
        (drawn.iter()).any(|d| d.label.starts_with("v_props.ytyp") && !d.disabled),
        "what the install holds is still offered"
    );
}

#[test]
fn a_drawable_in_a_loose_folder_says_why_uses_cannot_answer() {
    let folder = tempfile::tempdir().expect("a loose folder");
    let ydr = empty_file_bytes_for_kind(DocumentKind::Ydr).expect("a blank drawable");
    std::fs::write(folder.path().join("prop_bench.ydr"), ydr).expect("a drawable");
    let mut state = AppState::from_prefs(Prefs::default());
    state.prefs.explorer = Default::default();
    state.open_folder(folder.path().to_path_buf());
    let doc = state.active_document.expect("the folder opens");
    let screen = Screen::new();

    let drawn = screen.submenu(&mut state, doc, folder.path(), "prop_bench.ydr", "Uses");
    assert!(
        (drawn.iter()).any(|d| d
            .label
            .starts_with("Only a game install says what a file uses")),
        "Uses says why it cannot answer: {:?}",
        drawn.iter().map(|d| &d.label).collect::<Vec<_>>()
    );
    assert!(!reading(&state), "nothing is read for a file in no install");
}

#[test]
fn placed_by_lists_the_map_placing_a_drawable_and_opens_it() {
    let root = install();
    let (mut state, tree) = cold(root.path());
    let screen = Screen::new();

    let bench = format!("{PROPS}/prop_bench.ydr");
    screen.submenu(&mut state, tree, root.path(), &bench, "Placed by");
    let drawn = screen.until(&mut state, "Placed by never listed the map", |_, drawn| {
        listed(drawn)
            .iter()
            .any(|d| d.label.starts_with("hw_props.ymap"))
    });
    let map = (listed(&drawn).into_iter())
        .find(|d| d.label.starts_with("hw_props.ymap"))
        .expect("listed above");
    assert!(
        map.label.contains("2 placements"),
        "the map places it twice: {map:?}"
    );
    screen.click(&mut state, map.at, egui::PointerButton::Primary);
    screen.until(&mut state, "the map never opened", |state, _| {
        opened_entries(state, tree).contains(&MAP.to_string())
    });
}
