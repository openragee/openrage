//! The start page drawn through real frames, on a first launch and on a project.

use crate::state::front_door::{NewProject, Template};
use crate::state::ThemeChoice;
use crate::ui::dock::Workspace;
use crate::ui::tests::support::shell::{names, shows, Shell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A shell with nothing open: the start page is what a first launch shows.
pub(crate) fn a_first_launch() -> Shell {
    let mut shell = Shell::new(ThemeChoice::Dark);
    shell.state.documents.clear();
    shell.state.active_document = None;
    shell.state.active_workspace = Workspace::Browse;
    shell.settled();
    shell
}

/// Draw frames until `text` is on screen; the cards of the start page are read on a worker.
pub(crate) fn waits_for(shell: &mut Shell, text: &str) {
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

/// Click the widget named exactly `name`, or with `name` in its name when none is named so.
pub(crate) fn click_on(shell: &mut Shell, name: &str) {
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

pub(crate) fn a_project(dir: &Path, name: &str, template: Template) -> PathBuf {
    let mut draft = NewProject::new(template, dir.to_path_buf());
    draft.set_name(name.to_string());
    draft.create().expect("a project").file
}
