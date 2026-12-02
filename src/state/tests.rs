use super::*;

fn fresh_state() -> AppState {
    let mut state = AppState::new();
    state.documents.clear();
    state.active_document = None;
    state
}

#[test]
fn a_fresh_state_starts_in_browse() {
    use crate::ui::dock_layout::restored_workspace;
    let dir = tempfile::tempdir().expect("a temp dir");
    let first_run = load_prefs_from(&dir.path().join("prefs.json"));
    assert_eq!(
        restored_workspace(&first_run.dock_layouts),
        Workspace::Browse,
        "a first run has no preferences to restore a workspace from"
    );
    // The workspace this thread's own preferences restore, which a draw of the shell may have saved.
    let state = AppState::default();
    assert_eq!(
        state.active_workspace,
        restored_workspace(&state.prefs.dock_layouts),
        "a state starts in the workspace its preferences restore"
    );
}

#[test]
fn every_registered_resource_extension_opens() {
    for ext in crate::state::format_handlers::known_extensions() {
        let path = format!("some_file.{ext}");
        assert!(
            DocumentKind::from_path(std::path::Path::new(&path)).is_some(),
            "`.{ext}` — the registry knows it and the app does not"
        );
    }
}

#[test]
fn test_save_entry_backed_doc_writes_to_parent_rpf_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let parent_path = dir.path().join("parent.rpf");
    let mut state = fresh_state();
    let mut session = RpfEditSession::empty();
    let root = session.root_id();
    // ⚠ **A text child, not a `.ypt`, and the swap is the point.** This test
    // is about the entry binding — that saving a document opened from inside
    // an archive writes back into its parent archive, chosen as its destination,
    // and nothing in it is about a particle list.
    //
    // A format's payload would tie it to that format's save path: a save that
    // refused would leave the parent unwritten, and the test would fail for a
    // reason that has nothing to do with what it measures.
    let entry_id = session
        .add_file_copy(root, "child.txt", b"before".to_vec())
        .expect("add child");
    let parent_id = state.alloc_doc_id();
    let mut parent = Document::new(
        parent_id,
        Some(parent_path.clone()),
        DocPayload::Rpf(RpfDocument {
            session,
            expanded: Default::default(),
            focused_node: None,
            tree_kind: Default::default(),
            entry_documents: Default::default(),
        }),
    );
    parent.dirty = false;
    state.documents.push(parent);

    let child_id = state.alloc_doc_id();
    let mut child = Document::new(
        child_id,
        Some(PathBuf::from("parent.rpf/child.txt")),
        DocPayload::Text(crate::state::document::TextDocument::decode(b"after")),
    );
    child.rpf_entry_binding = Some(RpfEntryBinding {
        parent_doc_id: parent_id,
        entry_id,
    });
    child.mark_edited();
    state.documents.push(child);
    state.active_document = Some(child_id);

    assert!(state.save_active_document());
    state.choose_save_destination(save_destination::SaveDestination::Archive);

    let parent_after = state.document(parent_id).expect("parent present");
    let DocPayload::Rpf(rpf) = &parent_after.payload else {
        panic!("expected rpf payload");
    };
    let updated = rpf.session.bytes_for(entry_id).expect("bytes updated");
    assert!(!updated.is_empty(), "saved payload should not be empty");
    assert!(parent_path.exists(), "the parent archive is written");

    let child_after = state.document(child_id).expect("child present");
    assert!(
        !child_after.dirty,
        "entry-backed child should be clean after save"
    );
}

const UI_TYPED_BY_DESIGN: &[(&str, &str)] = &[
    (
        "active_workspace",
        "which preset the editor is in — read by document activation, the dock \
         and the tick, none of which is a panel",
    ),
    (
        "workspace_docks",
        "persisted dock layouts, one per workspace. Saved to disk and restored \
         at startup, so it outlives every panel it positions",
    ),
    (
        "panels",
        "the store itself. This is where a panel's state goes instead of here",
    ),
];

fn type_names_declared_in_ui() -> std::collections::BTreeSet<String> {
    fn walk(dir: &Path, out: &mut std::collections::BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                let line = line.trim();
                for kw in [
                    "pub struct ",
                    "pub enum ",
                    "pub type ",
                    "pub(crate) struct ",
                ] {
                    let Some(rest) = line.strip_prefix(kw) else {
                        continue;
                    };
                    let name: String = rest
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    if !name.is_empty() {
                        out.insert(name);
                    }
                }
            }
        }
    }
    let mut out = std::collections::BTreeSet::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui"),
        &mut out,
    );
    out
}

fn app_state_fields() -> Vec<(String, String)> {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("state")
            .join("mod.rs"),
    )
    .expect("src/state/mod.rs");
    let start = text
        .find("pub struct AppState {")
        .expect("`pub struct AppState {` — if this was renamed, so was this test");
    let body = &text[start..];

    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut field = String::new();
    for line in body.lines().skip(1) {
        let trimmed = line.trim();
        if depth == 0 && trimmed == "}" {
            break;
        }
        if trimmed.starts_with("//") || trimmed.starts_with("#[") {
            continue;
        }
        field.push_str(trimmed);
        depth += trimmed.matches(['<', '(']).count() as i32;
        depth -= trimmed.matches(['>', ')']).count() as i32;
        if depth > 0 || !field.ends_with(',') {
            field.push(' ');
            continue;
        }
        let decl = field.trim_end_matches(',').to_string();
        field.clear();
        let Some((name, ty)) = decl.split_once(':') else {
            continue;
        };
        let name = name.trim().trim_start_matches("pub(super) ").trim();
        let name = name.trim_start_matches("pub ").trim();
        out.push((name.to_string(), ty.trim().to_string()));
    }
    out
}

fn ui_typed_fields<'a>(
    fields: &'a [(String, String)],
    ui_types: &std::collections::BTreeSet<String>,
) -> Vec<(&'a str, &'a str, String)> {
    fields
        .iter()
        .filter_map(|(name, ty)| {
            let hit = ui_types.iter().find(|t| {
                ty.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|word| word == t.as_str())
            })?;
            Some((name.as_str(), ty.as_str(), hit.clone()))
        })
        .collect()
}

#[test]
fn no_panel_reserves_a_field_on_app_state() {
    let ui_types = type_names_declared_in_ui();
    let fields = app_state_fields();
    assert!(
        fields.len() > 30,
        "parsed {} field(s) out of AppState, which cannot be right — the \
         parser is looking at the wrong text and would pass on anything",
        fields.len()
    );
    assert!(
        ui_types.len() > 50,
        "found {} type(s) declared under src/ui/, which is too few to be the \
         UI layer",
        ui_types.len()
    );

    let flagged = ui_typed_fields(&fields, &ui_types);
    let allowed_seen = flagged
        .iter()
        .filter(|(name, _, _)| UI_TYPED_BY_DESIGN.iter().any(|(f, _)| f == name))
        .count();
    let breaches: Vec<String> = flagged
        .iter()
        .filter(|(name, _, _)| !UI_TYPED_BY_DESIGN.iter().any(|(f, _)| f == name))
        .map(|(name, ty, hit)| format!("  {name}: {ty}  (`{hit}` is declared under src/ui/)"))
        .collect();

    println!(
        "AppState: {} field(s); {} declared under src/ui/ and allowed by name; \
         {} type(s) declared under src/ui/",
        fields.len(),
        allowed_seen,
        ui_types.len()
    );

    assert!(
        breaches.is_empty(),
        "docs/reference/Crate_Reference.md: `AppState` holds application state; no panel \
         reserves a field on it.\n{}\n\n\
         Put it in `crate::ui::panel_state` keyed by the surface instead — \
         `PanelStore::get` for a value touched at one point, `take`/`put` for \
         one interleaved with `state` across a draw. If it genuinely is \
         application state that happens to be spelled in the UI layer, add it \
         to UI_TYPED_BY_DESIGN with the reason.",
        breaches.join("\n")
    );

    let stale: Vec<&str> = UI_TYPED_BY_DESIGN
        .iter()
        .map(|(f, _)| *f)
        .filter(|f| !fields.iter().any(|(name, _)| name == f))
        .collect();
    assert!(
        stale.is_empty(),
        "UI_TYPED_BY_DESIGN names field(s) AppState no longer has: {stale:?}. \
         Delete the entries."
    );
}
