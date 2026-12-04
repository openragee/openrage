//! A row added to the table of task screens is a second task screen in every place that shows one, with no line of its own in any of them.
//!
//! The row stands in for a screen of a kind of content the build does not have: `widgets`, shown on the Animation workspace, which the row makes a task screen for the length of
//! the test and on its thread alone. Each test names a place and fails when that place still decides by the Wardrobe.

use or_project::{Module, ModuleKind};

use super::super::task_screens::{with_a_second_row, TaskScreen};
use crate::state::front_door::Template;
use crate::ui::commands::Action;
use crate::ui::dock::{Tab, Workspace};
use crate::ui::tests::support::front_door::{a_first_launch, a_project};
use crate::ui::tests::support::shell::Shell;

const OTHER: &str = "Only widget content is shown in the Animation workspace";

fn widgets() -> TaskScreen {
    TaskScreen {
        workspace: Workspace::Animation,
        kind: ModuleKind::Unknown("widgets".into()),
        edits_files: false,
        label: "Animation",
        tooltip: "The bench of widgets",
        content: "Widgets",
        count: "widget",
        other_content: OTHER,
        its_rows: "A widget is shown in the Animation workspace",
        empty: "No widgets in this project",
        add: Action::ImportFolder,
        add_button: "Add a widget bench to this project",
        landing_note: "An empty bench, with the Animation workspace to fill it.",
        drop_hint: "Drop widgets here",
        drop: Action::ImportFolder,
        menu: &[Action::ImportFolder],
        undo: None,
        details: None,
        bar: None,
        layout: || egui_dock::DockState::new(vec![Tab::DOCUMENT]),
        must_dock: &[],
        starts: None,
        data_sources: Some("data/widgets/"),
        held: None,
        on_disk: |_, _| Some(2),
        showing: |_| None,
        show: |state, id| state.workbench.selected_output = Some(id.to_string()),
        offered_by: |_| false,
    }
}

fn widget_module() -> Module {
    Module {
        id: "bench".into(),
        kind: ModuleKind::Unknown("widgets".into()),
        extra: Default::default(),
    }
}

/// A shell on a Files project, which holds widgets when `with_widgets`.
fn a_shell(dir: &std::path::Path, with_widgets: bool) -> Shell {
    let file = a_project(dir, "gadgets", Template::Files);
    let mut shell = a_first_launch();
    shell.state.load_project_from(file);
    if with_widgets {
        shell
            .state
            .project_carried
            .container
            .modules
            .push(widget_module());
    }
    shell.state.active_workspace = Workspace::Project;
    shell.settled();
    shell
}

#[test]
fn the_window_leaves_a_second_rows_screen_when_its_content_goes_and_comes_back_with_it() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    with_a_second_row(widgets(), || {
        let mut shell = a_shell(dir.path(), true);
        shell.state.active_workspace = Workspace::Animation;
        shell.state.project_carried.container.modules.pop();
        shell.state.poll_workbench();
        assert_eq!(shell.state.active_workspace, Workspace::Project);
        shell
            .state
            .project_carried
            .container
            .modules
            .push(widget_module());
        shell.state.poll_workbench();
        assert_eq!(shell.state.active_workspace, Workspace::Animation);
    });
}
