//! Recents say when a file was last opened, skip what is gone and hold archive
//! entries; the viewport's look survives a restart; a question leaves the
//! shell behind it inert; and a game switch never drops or opens a file the
//! user did not answer for.

use std::path::Path;

use crate::state::prefs::{Game, Prefs};
use crate::state::{
    AppState, CloseAnswer, DocPayload, DocumentId, DocumentKind, RpfEntryBinding, TextDocument,
};
use crate::ui::commands::{self, Action};

/// Draws the editor's shell and its overlays as its frame does, and says where each labelled widget is.
struct Shell {
    ctx: egui::Context,
    time: f64,
}

impl Shell {
    fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Self { ctx, time: 0.0 }
    }

    fn frame(
        &mut self,
        state: &mut AppState,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Pos2)> {
        self.time += 0.05;
        self.ctx.begin_pass(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 900.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        });
        crate::ui::draw(&self.ctx, state, None);
        crate::app::modals::draw_editor_overlays(&self.ctx, state);
        let output = self.ctx.end_pass();
        output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let b = node.bounds()?;
                        let centre =
                            egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
                        Some((node.label()?.to_string(), centre))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Clicks the widget labelled `label` and says what the next frame draws.
    fn click(&mut self, state: &mut AppState, label: &str) -> Vec<String> {
        let at = self
            .frame(state, Vec::new())
            .into_iter()
            .find(|(l, _)| l == label)
            .unwrap_or_else(|| panic!("nothing labelled {label} is drawn"))
            .1;
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(state, vec![egui::Event::PointerMoved(at), press(true)]);
        self.frame(state, vec![press(false)]);
        self.frame(state, Vec::new())
            .into_iter()
            .map(|(l, _)| l)
            .collect()
    }
}

/// Leaves a question waiting on a state.
type Ask = Box<dyn Fn(&mut AppState)>;

/// Each question the shell can ask, by name, with what leaves it waiting.
fn questions() -> Vec<(&'static str, Ask)> {
    use crate::state::delete_prompt::{DeleteFrom, PendingDelete};
    use crate::state::extract_job::{ExtractClash, PendingExportFixes, TypeFilter};
    use crate::state::{PendingEnhancedOpen, PendingRetailEdit, PendingRetailEditPrompt};

    vec![
        (
            "unsaved changes",
            Box::new(|state: &mut AppState| {
                let id = state.new_empty_document(DocumentKind::Text);
                state.close_document(id);
            }),
        ),
        (
            "changed on disk",
            Box::new(|state: &mut AppState| state.prompts.reload_conflicts.push("a.ypt".into())),
        ),
        (
            "a delete",
            Box::new(|state: &mut AppState| {
                state.prompts.delete = Some(PendingDelete {
                    doc_id: crate::state::DocumentId(0),
                    node_id: crate::state::RpfNodeId(0),
                    name: "old.ydr".into(),
                    files: 1,
                    folders: 0,
                    bytes: 4,
                    from: DeleteFrom::Disk,
                })
            }),
        ),
        (
            "an extraction's clash",
            Box::new(|state: &mut AppState| {
                state.bg.extract_jobs.clash = Some(ExtractClash {
                    doc_id: crate::state::DocumentId(0),
                    nodes: Vec::new(),
                    dest: "out".into(),
                    form: or_io::container::rpf::BodyForm::Decoded,
                    filter: TypeFilter::All,
                    fixes: false,
                    clashes: 1,
                    planned: 1,
                    first: "a.ydr".into(),
                })
            }),
        ),
        (
            "a base-game write",
            Box::new(|state: &mut AppState| {
                state.prompts.retail_edit = Some(PendingRetailEditPrompt {
                    action: PendingRetailEdit::SaveLooseFile {
                        doc_id: crate::state::DocumentId(0),
                    },
                    target_path: "x64a.rpf".into(),
                    verb: "save",
                })
            }),
        ),
        (
            "the export fixes",
            Box::new(|state: &mut AppState| {
                state.prompts.export_fixes = Some(PendingExportFixes::DragOut)
            }),
        ),
        (
            "an Enhanced file",
            Box::new(|state: &mut AppState| {
                state.prompts.enhanced_open = Some(PendingEnhancedOpen {
                    path: "enhanced.ydr".into(),
                    game: Game::GtaVEnhanced,
                    version: 0,
                    enhanced_root_known: false,
                })
            }),
        ),
        (
            "the keys",
            Box::new(|state: &mut AppState| state.keys.show_prompt = true),
        ),
        (
            "a refused write",
            Box::new(|state: &mut AppState| state.prompts.refused_write = Some("x64a.rpf".into())),
        ),
        (
            "an error",
            Box::new(|state: &mut AppState| {
                state.set_error("Could not open the file", "not a drawable".into())
            }),
        ),
    ]
}

/// Falsified by drawing a question as a window the shell keeps working behind:
/// the File menu then opens and a key's command runs while it waits.
#[test]
fn every_question_leaves_the_shell_behind_it_inert_until_it_is_answered() {
    let fresh = || {
        let mut state = AppState::from_prefs(Prefs::default());
        state.documents.clear();
        state.active_document = None;
        state
    };
    let mut state = fresh();
    let mut shell = Shell::new();
    shell.frame(&mut state, Vec::new());
    assert!(
        shell.click(&mut state, "File").iter().any(|l| l == "Exit"),
        "with nothing asked the File menu does not open, so this cannot tell"
    );

    let mut failures = Vec::new();
    for (question, ask) in questions() {
        let mut state = fresh();
        let mut shell = Shell::new();
        ask(&mut state);
        shell.frame(&mut state, Vec::new());
        shell.frame(&mut state, Vec::new());
        if shell.click(&mut state, "File").iter().any(|l| l == "Exit") {
            failures.push(format!("{question}: the File menu opened"));
        }
        let grid = state.prefs.viewport.show_grid;
        commands::run_action(&mut state, &shell.ctx, Action::ShowGrid);
        if state.prefs.viewport.show_grid != grid {
            failures.push(format!("{question}: a key's command ran"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The Legacy install at `dir/legacy` open, with a file opened from it left unsaved, and an Enhanced install beside it.
fn an_install_with_unsaved_work(dir: &Path) -> (AppState, DocumentId, DocumentId) {
    let (legacy, enhanced) = (dir.join("legacy"), dir.join("enhanced"));
    for root in [&legacy, &enhanced] {
        std::fs::create_dir(root).expect("an install folder");
    }
    let mut prefs = Prefs::default();
    prefs.game_paths.set(Game::GtaVLegacy, Some(legacy.clone()));
    prefs.game_paths.set(Game::GtaVEnhanced, Some(enhanced));
    prefs.active_game = Some(Game::GtaVLegacy);
    let mut state = AppState::from_prefs(prefs);
    let install = state
        .documents
        .iter()
        .find(|d| d.kind() == DocumentKind::GameRoot)
        .expect("the Legacy install is open")
        .id;
    let file = state.insert_document(
        legacy.join("commandline.txt"),
        DocPayload::Text(TextDocument::decode(b"-windowed")),
        Some(RpfEntryBinding {
            parent_doc_id: install,
            entry_id: crate::state::RpfNodeId(1),
        }),
        None,
    );
    state.document_mut(file).expect("open").mark_edited();
    (state, install, file)
}

#[test]
fn clearing_the_active_games_folder_closes_its_install_once_its_unsaved_work_is_answered() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let (mut state, install, file) = an_install_with_unsaved_work(dir.path());

    state.set_game_install_folder(Game::GtaVLegacy, None);
    assert!(
        state.document(file).is_some_and(|d| d.dirty),
        "Clear dropped a file opened from the install before the user answered"
    );
    assert!(state.prompts.close.is_some(), "Clear asked nothing");
    state.answer_close(CloseAnswer::Cancel);
    assert!(state.document(install).is_some());
    assert!(
        state.prefs.game_paths.get(Game::GtaVLegacy).is_some(),
        "Cancel still cleared the folder"
    );

    state.set_game_install_folder(Game::GtaVLegacy, None);
    state.answer_close(CloseAnswer::DontSave);
    assert!(
        !state
            .documents
            .iter()
            .any(|d| d.kind() == DocumentKind::GameRoot),
        "the cleared folder's install is still open"
    );
    assert!(state.prefs.game_paths.get(Game::GtaVLegacy).is_none());
}
