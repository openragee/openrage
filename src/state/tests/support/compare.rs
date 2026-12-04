//! Files staged for a comparison, and the comparison run and read back.

use crate::state::compare::{By, Change, Comparison, FieldChange, Found};
use crate::state::jobs::JobKind;
use crate::state::tests::support::archives::archive as archive_bytes;
use crate::state::tests::support::resources::node_at;
use crate::state::{AppState, DocPayload, DocumentId, DocumentKind, Prefs, RpfNodeId};
use crate::ui::commands::{self, Action, Target};
use or_io::decl::Gen8;
use or_io::gta5::bounds::build::BoundMesh;
use or_io::gta5::bounds::PhMaterialMgrId;
use or_io::gta5::{File as _, GrmModel, GtaDrawable, RmcLod};
use or_test_support::game_roots;
use or_title::game::Game;
use or_title::install::discovery::{discover_installs, DiscoveredInstall};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A changed field as the tab lists it: where, which field, how, and both values.
pub(crate) type Row = (String, String, Change, String, String);

pub(crate) fn row(record: &str, field: &str, change: Change, left: &str, right: &str) -> Row {
    let text = |s: &str| s.to_string();
    (text(record), text(field), change, text(left), text(right))
}

pub(crate) fn rows(comparison: &Comparison) -> Vec<Row> {
    let (_, changes) = fields(comparison);
    (changes.into_iter())
        .map(|c| (c.record, c.field, c.change, c.left, c.right))
        .collect()
}

/// `a` and `b`, files of a scratch folder, compared from their rows' menus: the tab that opens.
pub(crate) fn compare_files(a: (&str, &[u8]), b: (&str, &[u8])) -> (Comparison, String) {
    let dir = tempfile::tempdir().expect("a scratch folder");
    std::fs::write(dir.path().join(a.0), a.1).expect("the first file");
    std::fs::write(dir.path().join(b.0), b.1).expect("the second file");
    let mut state = state();
    state.open_folder(dir.path().to_path_buf());
    let folder = state.active_document.expect("the folder opens");
    let (left, right) = (
        node_at(&mut state, folder, a.0),
        node_at(&mut state, folder, b.0),
    );
    run(&mut state, Action::SelectForCompare, folder, left);
    run(&mut state, Action::CompareWithSelected, folder, right);
    shown(&state)
}

pub(crate) fn drawable(name: &str, distance: f32, radius: f32) -> GtaDrawable<Gen8> {
    let mut d = GtaDrawable::<Gen8>::default();
    d.base.name = name.to_string();
    d.base.lod_group.lod_distances[0] = distance;
    d.base.lod_group.bounds_sphere.center_and_radius.w = radius;
    d
}

pub(crate) fn saved(d: &GtaDrawable<Gen8>) -> Vec<u8> {
    d.to_bytes().expect("a drawable saves")
}

/// A drawable whose first level of detail holds one model for each of `flags`.
pub(crate) fn with_models(flags: &[u8]) -> Vec<u8> {
    let models = (flags.iter())
        .map(|&flags| {
            let model = GrmModel::<Gen8> {
                flags,
                ..Default::default()
            };
            Box::new(model)
        })
        .collect();
    let mut d = GtaDrawable::<Gen8>::default();
    d.base.lod_group.lods[0] = RmcLod {
        models,
        ..Default::default()
    }
    .into();
    saved(&d)
}

/// A quad whose two triangles are of the materials `surface` names, the second being `last`.
pub(crate) fn quad_mesh(surface: [u8; 2], last: [u16; 3]) -> BoundMesh {
    let corner = |x: f32, y: f32| [x, y, 0.0];
    let mut mesh = BoundMesh::new(
        vec![
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ],
        vec![[0, 1, 2], last],
    );
    mesh.materials = vec![PhMaterialMgrId::default(); 2];
    mesh.triangle_materials = surface.to_vec();
    mesh
}

/// An unencrypted archive written at `path`, with the folders above it.
pub(crate) fn write(path: &std::path::Path, files: &[(&str, &[u8])]) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
    std::fs::write(path, archive_bytes(files)).expect("the archive");
}

pub(crate) fn state() -> AppState {
    AppState::from_prefs(Prefs::default())
}

/// The command `action` on `row` of `doc`, as the row's menu offers it.
pub(crate) fn command(
    state: &AppState,
    action: Action,
    doc: DocumentId,
    row: RpfNodeId,
) -> commands::Command {
    let target = Target::rows(state, doc, vec![row], false).expect("a row of an open tree");
    commands::on(state, action, target).expect("a command that acts on a row")
}

/// Run `action` on `row` of `doc` from its menu, and wait for the comparison it starts.
pub(crate) fn run(state: &mut AppState, action: Action, doc: DocumentId, row: RpfNodeId) {
    let command = command(state, action, doc, row);
    assert_eq!(command.enabled, Ok(()), "{action:?} is not offered");
    commands::run(state, &egui::Context::default(), &command);
    let deadline = Instant::now() + Duration::from_secs(60);
    while state
        .running_jobs()
        .iter()
        .any(|job| job.kind == JobKind::Compare)
    {
        assert!(Instant::now() < deadline, "the comparison did not end");
        state.poll_jobs();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The comparison the active tab shows, and its tab's title.
pub(crate) fn shown(state: &AppState) -> (Comparison, String) {
    let doc = state.active_document().expect("a document is active");
    assert_eq!(
        doc.kind(),
        DocumentKind::Compare,
        "the active tab is not a comparison"
    );
    assert!(
        state.tab_order().contains(&doc.id),
        "the comparison has no tab"
    );
    let DocPayload::Compare(compared) = &doc.payload else {
        unreachable!("a comparison's payload");
    };
    (compared.clone(), state.tab_title(doc))
}

pub(crate) fn fields(compared: &Comparison) -> (By, Vec<FieldChange>) {
    match &compared.found {
        Found::Fields { by, changes, .. } => (*by, changes.clone()),
        other => panic!("not compared field by field: {other:?}"),
    }
}

/// The install roots a test reads: those `told` names, else those `found` says the app finds.
pub(crate) fn install_roots_told_else_found(
    told: Vec<PathBuf>,
    found: impl FnOnce() -> Vec<DiscoveredInstall>,
) -> Vec<PathBuf> {
    if !told.is_empty() {
        return told;
    }
    let gta5 = |install: &DiscoveredInstall| {
        install.game == Game::GtaVLegacy || install.game == Game::GtaVEnhanced
    };
    (found().into_iter().filter(gta5))
        .map(|install| install.install_dir)
        .collect()
}

/// The installs an install-gated test reads, `OPENRAGE_GAME_ROOT` or none named and then the app's own discovery.
pub(crate) fn install_roots() -> Vec<PathBuf> {
    install_roots_told_else_found(game_roots(), discover_installs)
}
