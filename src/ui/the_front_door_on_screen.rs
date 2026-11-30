//! The front door as it is drawn: the start page with the installs, the recent projects as cards, the chips that start a project and the ways in;
//! the New project dialog; the project menu of the status bar; and the banner over an opened folder.
//!
//! Read through AccessKit from whole frames of the shell, and clicked where the names are.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::frames_of_the_shell::Shell;
use crate::platform::file_dialogs;
use crate::state::front_door::{NewProject, Template};
use crate::state::ThemeChoice;
use crate::ui::dock::Workspace;

/// A shell with nothing open: the start page is what a first launch shows.
pub(super) fn a_first_launch() -> Shell {
    let mut shell = Shell::new(ThemeChoice::Dark);
    shell.state.documents.clear();
    shell.state.active_document = None;
    shell.state.active_workspace = Workspace::Browse;
    shell.settled();
    shell
}

pub(super) fn names(shell: &Shell) -> Vec<String> {
    shell
        .described
        .iter()
        .filter_map(|widget| widget.name.clone())
        .collect()
}

pub(super) fn shows(shell: &Shell, text: &str) -> bool {
    names(shell).iter().any(|name| name.contains(text))
}

/// Draw frames until `text` is on screen; the cards of the start page are read on a worker.
pub(super) fn waits_for(shell: &mut Shell, text: &str) {
    let until = Instant::now() + Duration::from_secs(30);
    while !shows(shell, text) {
        assert!(
            Instant::now() < until,
            "`{text}` never came on screen: {:?}",
            names(shell)
        );
        std::thread::sleep(Duration::from_millis(10));
        shell.draw(Vec::new());
    }
}

/// Draw frames until the project the dialog is making on a worker has opened.
pub(super) fn until_the_project_opens(shell: &mut Shell) {
    let until = Instant::now() + Duration::from_secs(30);
    while shell.state.project_path.is_none() {
        assert!(Instant::now() < until, "the project was never made");
        std::thread::sleep(Duration::from_millis(5));
        shell.draw(Vec::new());
    }
}

/// Click the widget named exactly `name`, or with `name` in its name when none is named so.
pub(super) fn click_on(shell: &mut Shell, name: &str) {
    let widget = shell
        .described
        .iter()
        .find(|w| w.name.as_deref() == Some(name))
        .or_else(|| {
            (shell.described.iter()).find(|w| w.name.as_deref().is_some_and(|n| n.contains(name)))
        })
        .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)));
    let at = widget.bounds.center();
    shell.click(at);
    shell.settled();
}

pub(super) fn a_project(dir: &Path, name: &str, template: Template) -> PathBuf {
    let mut draft = NewProject::new(template, dir.to_path_buf());
    draft.set_name(name.to_string());
    draft.create().expect("a project").file
}

#[test]
fn nothing_is_written_while_the_dialog_is_open_and_create_makes_exactly_the_tree_it_shows() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let mut shell = a_first_launch();
    shell.state.start_new_project(Template::Files);
    shell.settled();
    click_on(&mut shell, "Next");
    let draft = shell.state.front_door.new_project.as_mut().expect("open");
    draft.place = dir.path().display().to_string();
    shell.settled();
    shell.draw(vec![egui::Event::Text("police".into())]);
    shell.settled();

    let draft = shell.state.front_door.new_project.as_ref().expect("open");
    assert_eq!(draft.name, "police", "the name was typed");
    assert_eq!(draft.resource, "police", "and the resource name follows it");
    for line in ["police/", "sources/", "police.openrage-proj"] {
        assert!(
            shows(&shell, line),
            "the tree does not show `{line}`: {:?}",
            names(&shell)
        );
    }
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("a folder").count(),
        0,
        "the dialog wrote something before Create"
    );

    click_on(&mut shell, "Create");

    until_the_project_opens(&mut shell);

    let file = dir.path().join("police").join("police.openrage-proj");
    assert!(file.is_file());
    assert!(dir.path().join("police").join("sources").is_dir());
    assert_eq!(shell.state.project_path.as_deref(), Some(file.as_path()));
    assert_eq!(shell.state.active_workspace, Workspace::Project);
    assert!(
        shell.state.front_door.new_project.is_none(),
        "the dialog closed"
    );
}

#[test]
fn a_project_that_moved_is_listed_as_not_found_and_remove_forgets_it_and_keeps_its_files() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let kept = a_project(dir.path(), "kept", Template::Empty);
    let gone = dir.path().join("gone").join("gone.openrage-proj");
    let mut shell = a_first_launch();
    shell.state.prefs.touch_recent_project(kept.clone());
    shell.state.prefs.touch_recent_project(gone.clone());
    shell.draw(Vec::new());

    waits_for(&mut shell, "Locate…");
    for text in ["Locate…", "Remove from list", "gone"] {
        assert!(shows(&shell, text), "`{text}`: {:?}", names(&shell));
    }

    click_on(&mut shell, "Remove from list");

    assert_eq!(
        shell.state.prefs.recent_projects,
        std::slice::from_ref(&kept)
    );
    assert!(kept.is_file(), "Remove deleted a file");
    waits_for(&mut shell, "kept");
    assert!(!shows(&shell, "Locate…"), "{:?}", names(&shell));
}

#[test]
fn making_an_opened_folder_a_project_moves_nothing_in_it() {
    let mut shell = Shell::new(ThemeChoice::Dark);
    let folder = shell.open_a_folder();
    shell.settled();

    click_on(&mut shell, "Make this a project");
    until_the_project_opens(&mut shell);

    let name = folder
        .path()
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .trim_start_matches('.')
        .to_string();
    let file = folder.path().join(format!("{name}.openrage-proj"));
    assert_eq!(shell.state.project_path.as_deref(), Some(file.as_path()));
    assert_eq!(
        std::fs::read(folder.path().join("notes.txt")).expect("a file"),
        b"hello",
        "a file of the folder changed"
    );
    assert!(folder.path().join("blob.bin").is_file() && folder.path().join("folder").is_dir());
}

#[test]
fn a_template_file_is_read_into_the_gallery_and_its_content_and_builds_are_said() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let made = a_project(dir.path(), "police", Template::Files);
    let mut shell = a_first_launch();
    shell.state.load_project_from(made);
    let file = dir.path().join("police.openrage-template");
    shell
        .state
        .save_project_as_template(&file)
        .expect("the project is saved as a template");
    shell.state.close_project();
    shell.state.hide_start_page();

    shell.state.start_new_project(Template::Empty);
    shell.settled();
    file_dialogs::answer_next(file);
    click_on(&mut shell, "Template file…");

    assert!(shows(&shell, "police"), "{:?}", names(&shell));
    assert!(
        // The dialog named the project after the template, and the resource after the project.
        shows(&shell, "FiveM resource named police"),
        "the builds the template starts the project with: {:?}",
        names(&shell)
    );
    assert!(shows(&shell, "Files (files)"), "{:?}", names(&shell));
}
