//! A write that holds the extraction's one slot says what it is, every question the app asks fits
//! a window narrower than it is, and the jobs list's test is held to every kind of job.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use or_interchange::Scene;
use or_io::gta5::File as _;

use crate::state::delete_prompt::{DeleteFrom, PendingDelete};
use crate::state::extract_job::ExtractClash;
use crate::state::gltf::{Asked, Import, ImportChoice};
use crate::state::jobs::JobKind;
use crate::state::payload_handlers::handler_for_payload;
use crate::state::tests::support::convert::{question_frame_on, question_labels};
use crate::state::tests::support::jobs::exported;
use crate::state::{AppState, DocPayload, Prefs};

fn told(state: &AppState, what: &str) -> bool {
    state.toasts.iter().any(|t| t.message.contains(what))
}

/// A job of `kind` holding the one slot, that runs until it is stopped.
fn holding_the_slot(state: &mut AppState, kind: JobKind, dest: &std::path::Path) {
    state.bg.extract_jobs.start(
        kind,
        "prop.glb".into(),
        dest.to_path_buf(),
        Vec::new(),
        |cancel, progress| {
            or_job::run(0..1_000_000u32, &cancel, &progress, |_| {
                std::thread::sleep(Duration::from_millis(1));
                or_job::Step::Done(0)
            })
        },
    );
}

#[test]
fn a_second_write_names_the_job_that_holds_the_slot_as_the_list_does() {
    for (kind, noun) in [
        (JobKind::Export, "An export"),
        (JobKind::Conversion, "A conversion"),
        (JobKind::Extraction, "An extraction"),
    ] {
        let mut state = AppState::from_prefs(Prefs::default());
        let scratch = tempfile::tempdir().expect("a scratch folder");
        holding_the_slot(&mut state, kind, scratch.path());

        state.bg.gltf.asked = Some(exported(Scene::default()));
        state.write_gltf(scratch.path().join("again.glb"));
        assert!(
            told(&state, &format!("{noun} is running")),
            "a glTF write under {kind:?} says: {:?}",
            state.toasts.iter().map(|t| &t.message).collect::<Vec<_>>()
        );
        state.cancel_job(kind);
    }
}

/// Each question the app asks, opened in a state of its own.
fn questions() -> Vec<(&'static str, AppState)> {
    let mut all = Vec::new();

    let mut state = AppState::from_prefs(Prefs::default());
    state.bg.gltf.asked = Some(exported(Scene::default()));
    all.push(("the glTF export's", state));

    let mut state = AppState::from_prefs(Prefs::default());
    let payload = DocPayload::Resource(or_io::Asset::Drawable(Default::default()));
    state.bg.gltf.asked = Some(Asked::Import(Import {
        doc: crate::state::DocumentId(1),
        name: "prop.ydr".into(),
        mesh: PathBuf::from("prop.glb"),
        bytes: Arc::new(Vec::new()),
        handler: Some(handler_for_payload(&payload).expect("a drawable has a handler")),
        gta6: None,
        edits: 0,
        choice: ImportChoice::default(),
        drawables: vec![(0, "prop".into())],
        made: Some(Err("the mesh has no triangles".into())),
    }));
    all.push(("the glTF import's", state));

    let mut state = AppState::from_prefs(Prefs::default());
    state.prompts.delete = Some(PendingDelete {
        doc_id: crate::state::DocumentId(1),
        node_id: crate::state::RpfNodeId(1),
        name: "a_file_with_a_name.ytd".into(),
        files: 3,
        folders: 1,
        bytes: 4096,
        from: DeleteFrom::Disk,
    });
    all.push(("the delete's", state));

    let mut state = AppState::from_prefs(Prefs::default());
    state.bg.extract_jobs.clash = Some(ExtractClash {
        doc_id: crate::state::DocumentId(1),
        nodes: vec![crate::state::RpfNodeId(1)],
        dest: PathBuf::from("C:/somewhere/out"),
        form: or_io::container::rpf::BodyForm::Decoded,
        filter: crate::state::extract_job::TypeFilter::All,
        fixes: false,
        clashes: 2,
        planned: 5,
        first: "models/prop.ydr".into(),
    });
    all.push(("the clash's", state));
    all
}

#[test]
fn every_question_fits_a_window_narrower_than_it_is() {
    let narrow = egui::vec2(300.0, 700.0);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, narrow);
    for (which, mut state) in questions() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        for _ in 0..3 {
            question_frame_on(&ctx, &mut state, narrow, Vec::new());
        }
        let shown = question_labels(&question_frame_on(&ctx, &mut state, narrow, Vec::new()));
        assert!(!shown.is_empty(), "{which} question draws nothing");
        for (text, rect) in &shown {
            assert!(
                screen.contains_rect(*rect),
                "{which} question: `{text}` is not within a window {} wide: {rect:?}",
                narrow.x
            );
        }
    }
}

#[test]
fn convert_with_files_focused_and_nothing_chosen_says_to_choose_in_files() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    std::fs::write(scratch.path().join("notes.txt"), b"a note").expect("a file to list");
    let (mut state, _) =
        crate::state::tests::support::convert::browsing(scratch.path(), &Default::default());
    let ws = state.active_workspace;
    crate::ui::dock_commands::reveal(
        state.workspace_docks.get_mut(ws),
        crate::state::panel_ids::FILES,
    );
    assert_eq!(
        state.workspace_docks.focused(ws),
        Some(crate::state::panel_ids::FILES),
        "Files is not the focused panel, so the test shows nothing"
    );
    let convert = crate::ui::commands::of(&state, crate::ui::commands::Action::Convert)
        .expect("Convert is a command");
    assert_eq!(
        convert.enabled,
        Err("Select a file or folder in Files first"),
        "Convert blames the open folder when the user is in Files with nothing chosen"
    );
}

#[test]
fn a_conversion_written_while_another_job_holds_the_slot_names_it_and_keeps_the_question() {
    for (kind, noun) in [
        (JobKind::Export, "An export"),
        (JobKind::Extraction, "An extraction"),
    ] {
        let mut state = AppState::from_prefs(Prefs::default());
        let scratch = tempfile::tempdir().expect("a scratch folder");
        holding_the_slot(&mut state, kind, scratch.path());

        let bytes = crate::state::tests::support::convert::a_ytd_holding("paint")
            .to_bytes()
            .expect("a Legacy .ytd saves");
        let made = or_io::gta5::retarget::retarget_file("paint.ytd", &bytes, &Default::default());
        state.bg.convert.done = Some(crate::state::convert::Converted {
            files: vec![crate::state::convert::ConvertedFile {
                name: "paint.ytd".into(),
                outcome: Ok(made.expect("it converts")),
            }],
            without_database: false,
            of_document: false,
        });
        let dest = scratch.path().join("paint.ytd");
        state.write_conversion(dest.clone(), None);
        assert!(
            told(&state, &format!("{noun} is running")),
            "a conversion written under {kind:?} says: {:?}",
            state.toasts.iter().map(|t| &t.message).collect::<Vec<_>>()
        );
        assert!(
            state.bg.convert.done.is_some() && !dest.exists(),
            "a refused write must keep the question and write nothing"
        );
        state.cancel_job(kind);
    }
}
