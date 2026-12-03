//! What a launch opens: the remembered install with no click, else the start
//! page and its one click; switching the game; and what a new session and an
//! opened project keep mounted.
//!
//! ⚠ Built with `AppState::from_prefs`, not `new`: `new` reads `prefs.json`, and a remembered
//! install is exactly what these cases vary.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::state::document::{Document, TextDocument};
use crate::state::project::{load_project, save_project, ProjectDocument, ProjectFile};
use crate::state::rpf_session::RpfEntryBinding;
use crate::state::Workspace;
use crate::state::{AppState, CloseAnswer, DocPayload, DocumentKind, Game, LoadingState, Prefs};
use crate::ui::dock::WorkspaceDocks;

fn remembering(game: Game, root: &Path) -> Prefs {
    let mut prefs = Prefs::default();
    prefs.game_paths.set(game, Some(root.to_path_buf()));
    prefs.active_game = Some(game);
    prefs
}

fn install(state: &AppState) -> Option<&Document> {
    state
        .documents
        .iter()
        .find(|d| d.kind() == DocumentKind::GameRoot)
}

/// Every labelled widget one frame of `draw` lays out on a 1600×900 screen, and its centre.
fn labelled(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
    draw: fn(&mut egui::Ui, &mut AppState),
) -> Vec<(String, egui::Pos2)> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| draw(ui, state));
    output
        .platform_output
        .accesskit_update
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let text = node.label().or_else(|| node.value())?;
                    let b = node.bounds()?;
                    let centre =
                        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
                    Some((text.to_string(), centre))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn document_panel(ui: &mut egui::Ui, state: &mut AppState) {
    crate::ui::panels::document_view::draw(ui, state, None);
}

fn click(ctx: &egui::Context, state: &mut AppState, at: egui::Pos2) {
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    labelled(
        ctx,
        state,
        vec![egui::Event::PointerMoved(at), press(true)],
        document_panel,
    );
    labelled(ctx, state, vec![press(false)], document_panel);
}

#[test]
fn a_restart_opens_the_remembered_install_in_browse_with_its_tree_open() {
    let dir = tempfile::tempdir().expect("an install folder");
    std::fs::write(dir.path().join("commandline.txt"), b"-windowed").expect("a file in it");
    let mut prefs = remembering(Game::GtaVLegacy, dir.path());
    prefs.dock_layouts =
        crate::ui::dock_layout::capture(&WorkspaceDocks::default(), Workspace::Model);

    let mut state = AppState::from_prefs(prefs);
    let (id, root) = match install(&state) {
        Some(doc) => match &doc.payload {
            DocPayload::Rpf(rpf) => (doc.id, rpf.session.root_id()),
            _ => panic!("an install mounts as an archive tree"),
        },
        None => panic!("the remembered install is not open"),
    };
    assert_eq!(state.active_document, Some(id), "the install is not active");
    assert_eq!(
        state.active_workspace,
        Workspace::Browse,
        "the install opens in Browse, whatever workspace was last on screen"
    );

    let deadline = Instant::now() + Duration::from_secs(30);
    while state.bg.expander.is_in_flight(id, root) {
        assert!(
            Instant::now() < deadline,
            "the install's folder was never read"
        );
        state.poll_expansions();
        std::thread::sleep(Duration::from_millis(5));
    }
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let rows = labelled(
        &ctx,
        &mut state,
        Vec::new(),
        crate::ui::panels::hierarchy::draw,
    );
    assert!(
        rows.iter()
            .any(|(text, _)| text.contains("commandline.txt")),
        "the Files view does not show the install's files with no click: {rows:?}"
    );
}

#[test]
fn a_launch_with_no_install_to_open_starts_on_the_start_page() {
    let gone = tempfile::tempdir().expect("a scratch folder");
    let launches = [
        ("a first run", Prefs::default()),
        (
            "a remembered install that is gone",
            remembering(Game::GtaVLegacy, &gone.path().join("moved")),
        ),
    ];
    for (launch, prefs) in launches {
        let mut state = AppState::from_prefs(prefs);
        assert!(state.documents.is_empty(), "{launch} opened something");
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let shown: Vec<String> = labelled(&ctx, &mut state, Vec::new(), document_panel)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        for offer in ["Open an install", "Open file…", "Open folder…"] {
            assert!(
                shown.iter().any(|text| text.contains(offer)),
                "{launch}: the start page does not offer `{offer}`: {shown:?}"
            );
        }
    }
}

#[test]
fn a_first_run_reaches_the_install_it_found_in_one_click() {
    let dir = tempfile::tempdir().expect("an install folder");
    let found = dir.path().to_path_buf();
    let mut prefs = Prefs::default();
    prefs.game_paths.set(Game::GtaVLegacy, Some(found.clone()));
    let mut state = AppState::from_prefs(prefs);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();

    let open = labelled(&ctx, &mut state, Vec::new(), document_panel)
        .into_iter()
        .find(|(text, _)| text == "Open")
        .map(|(_, at)| at)
        .expect("the start page offers no Open for the install discovery found");
    click(&ctx, &mut state, open);
    // ⚠ Gone at once: the click saved it as the remembered install, and a
    // parallel test's `AppState::new` must not find it there.
    drop(dir);

    let opened = install(&state).expect("one click did not open the install");
    assert_eq!(opened.path.as_deref(), Some(found.as_path()));
    assert_eq!(state.active_document, Some(opened.id));
    assert_eq!(state.active_workspace, Workspace::Browse);
    assert_eq!(state.prefs.active_game, Some(Game::GtaVLegacy));
}

#[test]
fn switching_the_game_asks_before_it_closes_a_file_opened_from_the_old_install() {
    let dir = tempfile::tempdir().expect("an install folder");
    let mut state = AppState::from_prefs(remembering(Game::GtaVLegacy, dir.path()));
    let old = install(&state).expect("the Legacy install is open").id;
    let file = state.insert_document(
        dir.path().join("commandline.txt"),
        DocPayload::Text(TextDocument::decode(b"-windowed")),
        Some(RpfEntryBinding {
            parent_doc_id: old,
            entry_id: crate::state::RpfNodeId(1),
        }),
        None,
    );
    state.document_mut(file).expect("open").mark_edited();
    // ⚠ Not on disk: the switch saves it as the remembered install, and a
    // parallel test's `AppState::new` must not mount it.
    let enhanced = dir.path().join("enhanced");

    state.request_game_switch(Game::GtaVEnhanced, enhanced.clone());
    let pending = state
        .prompts
        .close
        .clone()
        .expect("the switch asked nothing");
    assert_eq!(state.unsaved_documents(&pending.documents), [file]);
    assert!(
        state.document(old).is_some() && state.document(file).is_some(),
        "the switch closed something before the user answered"
    );
    state.answer_close(CloseAnswer::Cancel);
    assert!(state.document(file).is_some_and(|d| d.dirty));
    assert_eq!(
        state.prefs.active_game,
        Some(Game::GtaVLegacy),
        "Cancel switched"
    );

    state.request_game_switch(Game::GtaVEnhanced, enhanced.clone());
    state.answer_close(CloseAnswer::DontSave);
    assert!(
        state.document(old).is_none() && state.document(file).is_none(),
        "the old install or the file opened from it is still open"
    );
    let new = install(&state).expect("the Enhanced install did not open");
    assert_eq!(new.path.as_deref(), Some(enhanced.as_path()));
    assert_eq!(state.active_document, Some(new.id));
    assert_eq!(state.prefs.active_game, Some(Game::GtaVEnhanced));
}

#[test]
fn a_new_session_and_an_opened_project_keep_the_install_mounted() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let root = dir.path().join("install");
    std::fs::create_dir(&root).expect("an install folder");
    let mut state = AppState::from_prefs(Prefs::default());
    let mounted = state.open_game_root(root.clone());
    state.set_active_document(mounted);
    let notes = state.insert_document(
        dir.path().join("notes.txt"),
        DocPayload::Text(TextDocument::empty()),
        None,
        None,
    );

    state.new_project();
    assert!(state.document(notes).is_none(), "New session kept the file");
    assert_eq!(
        install(&state).map(|d| d.id),
        Some(mounted),
        "New session dropped the install"
    );
    assert_eq!(state.active_document, Some(mounted));

    let project = dir.path().join("p.openrage-proj");
    state
        .save_project_to(project.clone())
        .expect("the project saved");
    let members = load_project(&project).expect("it reads").project.documents;
    assert!(
        members.is_empty(),
        "the install is not a file of the project: {members:?}"
    );

    let older = ProjectFile {
        documents: vec![ProjectDocument::new(
            root.clone(),
            Some(DocumentKind::GameRoot),
        )],
        open: vec![0],
        ..ProjectFile::default()
    };
    save_project(&project, &older).expect("a project an older build wrote");
    state.load_project_from(project);
    assert_eq!(
        install(&state).map(|d| d.id),
        Some(mounted),
        "opening a project dropped the install"
    );
    assert_eq!(
        state.loading,
        LoadingState::Idle,
        "the install's folder was read as a file"
    );
}

fn a_project_on_disk(dir: &Path, name: &str, workspace: Workspace) -> std::path::PathBuf {
    let file = dir.join(name).join(format!("{name}.openrage-proj"));
    let project = ProjectFile {
        workspace,
        ..ProjectFile::default()
    };
    save_project(&file, &project).expect("a project on disk");
    file
}

#[test]
fn removing_a_project_from_the_list_forgets_it_and_keeps_its_files() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let file = a_project_on_disk(dir.path(), "police", Workspace::Project);
    let mut prefs = Prefs::default();
    prefs.touch_recent_project(file.clone());
    let mut state = AppState::from_prefs(prefs);

    state.forget_recent_project(&file);

    assert!(state.prefs.recent_projects.is_empty());
    assert_eq!(state.prefs.last_project, None);
    assert!(file.is_file(), "Remove never deletes a file");
}
