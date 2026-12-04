//! A control the Workbench guide explains says which section does in its tooltip, and Shift+F1 with the pointer on it opens the guide there.

use super::super::guide_links::CHECK_ON_THE_PED;
use crate::state::ThemeChoice;
use crate::ui::dock::Workspace;
use crate::ui::tests::support::project_screens::{a_project_shell, centre_of};
use crate::ui::tests::support::shell::Shell;

/// Shift+F1 pressed with the pointer at `at`.
fn shift_f1_over(shell: &mut Shell, at: egui::Pos2) {
    let press = egui::Event::Key {
        key: egui::Key::F1,
        physical_key: Some(egui::Key::F1),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    };
    shell.draw(vec![egui::Event::PointerMoved(at)]);
    shell.draw(vec![egui::Event::PointerMoved(at), press]);
}

#[test]
fn shift_f1_on_a_tool_of_the_dressed_ped_opens_the_guide_where_it_is_explained() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    shell.state.active_workspace = Workspace::Wardrobe;
    shell.settled();
    assert!(shell.state.front_door.guide.is_none());

    // F1 alone is the command palette's and with no pointer on a control opens no guide.
    let before = centre_of(&shell, "Before");
    shell.draw(vec![egui::Event::PointerMoved(egui::pos2(2.0, 2.0))]);
    assert!(shell.state.front_door.guide.is_none());

    shift_f1_over(&mut shell, before);

    let guide = shell
        .state
        .front_door
        .guide
        .as_ref()
        .expect("the guide opens");
    assert_eq!(guide.section, CHECK_ON_THE_PED);
}
