//! A plugin that writes several files of the project writes all of them or none, as one step of the
//! project's History: Undo takes every file back together and Redo puts them all back, a file changed
//! since is not overwritten, and a refused set or a write that fails leaves the project as it was.
//!
//! ⚠ The guest is the sample built with its `writes` feature by a nested `cargo build` for
//! wasm32-unknown-unknown, as the other plugin suites build theirs; it writes `notes/first.txt` and
//! `notes/second.txt` when it runs on the open document.

use std::path::{Path, PathBuf};

use or_plugin::{Capability, FileWrite, Manifest, Transaction, ABI_VERSION};

use super::{Consent, InstalledPlugin};
use crate::state::a_plugin_asks_before_it_runs::built_sample;
use crate::state::importing_game_files_from_the_app::project;
use crate::state::{AppState, Document, DocumentKind};

const ID: &str = "writer";

fn guest() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| built_sample("writes", "openrage-plugin-sample-writes"))
        .clone()
}

fn writer() -> InstalledPlugin {
    InstalledPlugin {
        manifest: Manifest {
            id: ID.into(),
            name: "Writer".into(),
            abi: ABI_VERSION,
            wants: vec![Capability::WriteFiles],
        },
        wasm: guest(),
        refused: None,
    }
}

/// A blank declared resource open, which is the document a plugin of the `go` kind runs on.
fn blank(id: u64) -> Document {
    let kind = DocumentKind::Ybn;
    let resource = kind.resource_type().expect("a paged format");
    let handler = crate::state::payload_handlers::handler_for(resource, or_io::Generation::Gen8)
        .expect("a payload handler");
    let payload = (handler.empty)();
    let bytes = handler.save(&payload).expect("a blank serializes");
    // A path that names no folder of any install, and nothing is written there.
    let path = PathBuf::from(format!("writer{id}.ybn"));
    let mut doc = Document::new(crate::state::DocumentId(id), Some(path), payload);
    doc.set_resource(crate::state::document_io::resource_image_for(kind, &bytes));
    doc
}

/// A project in `dir` and a document open, with the writer installed and answered yes for.
fn state_in(dir: &Path) -> (AppState, PathBuf) {
    let (mut state, folder) = project(dir);
    let plugin = writer();
    state.plugins.scanned = Some(vec![plugin.clone()]);
    state.prefs.plugin_consent.insert(
        ID.into(),
        Consent::Granted(
            plugin
                .manifest
                .wants
                .iter()
                .map(|c| c.key().to_string())
                .collect(),
        ),
    );
    state.documents.push(blank(1));
    state.active_document = Some(crate::state::DocumentId(1));
    (state, folder)
}

fn read(folder: &Path, path: &str) -> Option<Vec<u8>> {
    std::fs::read(folder.join(path)).ok()
}

#[test]
fn a_write_that_fails_part_way_puts_back_what_it_had_written_and_makes_no_step() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = state_in(dir.path());
    std::fs::create_dir_all(folder.join("notes")).unwrap();
    std::fs::write(folder.join("notes/first.txt"), b"mine").unwrap();
    // The check cannot see this: writing `second.txt` goes through `second.txt.tmp`, which is a folder.
    std::fs::create_dir_all(folder.join("notes/second.txt.tmp")).unwrap();
    let label_before = state.project_undo_label();

    state.request_plugin_run(ID);

    assert_eq!(
        read(&folder, "notes/first.txt").as_deref(),
        Some(&b"mine"[..]),
        "the first file was written and not put back"
    );
    assert_eq!(read(&folder, "notes/second.txt"), None);
    assert_eq!(state.project_undo_label(), label_before);
    let said: Vec<String> = (state.plugin_report(ID).unwrap().iter())
        .map(|d| d.message.clone())
        .collect();
    assert!(
        said.iter().any(|m| m.contains("No file was written")),
        "{said:?}"
    );
}

#[test]
fn a_game_file_or_the_projects_own_files_are_not_written_by_a_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let (state, folder) = state_in(dir.path());
    let check = super::transaction::ProjectFiles::of(&state).expect("a project is open");

    for (path, why) in [
        ("models/jacket.ydd", "game file"),
        ("a.rpf", "game file"),
        (".openrage/history/000001.snapshot", "keeps for itself"),
        ("build/x/y.txt", "keeps for itself"),
        ("police_pack.openrage-proj", "project file"),
        ("data/broken.json", "JSON"),
        ("clothing/wardrobe.json", "pack"),
    ] {
        let bytes: &[u8] = if path.ends_with(".json") { b"{" } else { b"x" };
        let refused = check
            .problem(&[(path, bytes)])
            .unwrap_or_else(|| panic!("{path} was accepted"));
        assert!(refused.contains(why), "{path}: {refused}");
    }
    let fine: [(&str, &[u8]); 2] = [("notes/a.txt", b"fine"), ("data/ok.json", b"{}")];
    assert_eq!(check.problem(&fine), None);
    assert!(folder.exists());
}

#[test]
fn a_step_whose_record_names_a_place_a_plugin_may_not_write_is_not_moved() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = project(dir.path());
    let set = Transaction {
        files: vec![FileWrite {
            path: "notes/a.txt".into(),
            bytes: b"one".to_vec(),
        }],
    };
    state
        .apply_plugin_files("Writer wrote a file", &set)
        .expect("a file of the project");
    let step = state.workbench.step_here().expect("the files are a step");
    state.undo_project().expect("Undo takes the file back");
    assert_eq!(read(&folder, "notes/a.txt"), None);
    let aside = state.workbench.step_aside(step).expect("history is kept");

    // A record made by hand: Redo would write what the step kept at the path it names.
    for forged in [
        "../outside.txt",
        "notes/../../outside.txt",
        ".GIT/hooks/pre-commit",
        ".OpenRage/projects/x/history/000001.attached",
    ] {
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(aside.join("0.after"), b"planted").unwrap();
        let record = serde_json::json!({ "plugin_files": [{ "path": forged, "before": false }] });
        state
            .workbench
            .attach_to_step(step, &serde_json::to_vec(&record).unwrap())
            .unwrap();

        let why = state.redo_project().expect_err(forged);

        assert!(why.contains("nothing was changed"), "{forged}: {why}");
        assert!(!dir.path().join("outside.txt").exists(), "{forged}");
        assert_eq!(read(&folder, ".git/hooks/pre-commit"), None, "{forged}");
        assert_eq!(read(&folder, "notes/a.txt"), None, "{forged}");
    }
}
