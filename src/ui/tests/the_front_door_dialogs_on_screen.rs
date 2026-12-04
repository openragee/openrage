//! The front door at the windows people use: the start page's chips and recent cards, and the New project dialog, drawn at 1600×900,
//! 1100×800 and 700×600 and read through AccessKit.

use crate::state::front_door::{Step, Template};
use crate::ui::tests::support::front_door::{a_first_launch, click_on};
use crate::ui::tests::support::shell::{names, shows, Shell};

/// A wide window, a laptop and a narrow one, in points.
const WINDOWS: [(u32, u32); 3] = [(1600, 900), (1100, 800), (700, 600)];

fn dialog_id() -> egui::Id {
    egui::Id::new(("question", "New project"))
}

/// Where the New project dialog is on screen.
fn dialog_rect(shell: &Shell) -> Option<egui::Rect> {
    shell.ctx.memory(|m| m.area_rect(dialog_id()))
}

/// Frames in a window of `size`, enough for a modal to size itself and hold.
fn settle(shell: &mut Shell, size: (u32, u32)) {
    for _ in 0..12 {
        shell.draw_sized(size, Vec::new());
    }
}

/// The widget AccessKit called `name`, inside the dialog while it is on screen: the screen behind it has a Back button of its own.
fn widget<'a>(shell: &'a Shell, name: &str) -> &'a crate::ui::tests::support::shell::Described {
    let inside = dialog_rect(shell).map(|rect| rect.expand(1.0));
    (shell.described.iter())
        .find(|w| {
            w.name.as_deref() == Some(name)
                && inside.is_none_or(|rect| rect.contains_rect(w.bounds))
        })
        .unwrap_or_else(|| panic!("nothing is called `{name}`: {:?}", names(shell)))
}

/// Click the widget called `name` inside the dialog, in a window of `size`.
fn click_in_dialog(shell: &mut Shell, size: (u32, u32), name: &str) {
    let at = widget(shell, name).bounds.center();
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    shell.draw_sized(size, vec![egui::Event::PointerMoved(at), button(true)]);
    shell.draw_sized(size, vec![button(false)]);
    settle(shell, size);
}

#[test]
fn the_chips_stand_on_the_line_of_new_project_at_the_height_of_its_button() {
    for size in WINDOWS {
        let mut shell = a_first_launch();
        settle(&mut shell, size);
        // The glyph of a button is the start of its name.
        let new = (shell.described.iter())
            .find(|w| {
                w.name
                    .as_deref()
                    .is_some_and(|n| n.ends_with("New project…"))
            })
            .unwrap_or_else(|| panic!("no New project…: {:?}", names(&shell)))
            .bounds;
        for chip in ["Files project", "Clothing pack", "Weapon pack"] {
            let bounds = widget(&shell, chip).bounds;
            assert!(
                (bounds.min.y - new.min.y).abs() < 0.5 && (bounds.max.y - new.max.y).abs() < 0.5,
                "{size:?}: `{chip}` is not on the line of New project…: {bounds:?} beside {new:?}"
            );
        }
    }
}

#[test]
fn a_chip_opens_the_dialog_on_its_details_and_back_reaches_the_gallery() {
    for (action, template) in [
        ("Files project", Template::Files),
        ("Clothing pack", Template::Clothing),
        ("Project from a folder", Template::Adopt),
    ] {
        let mut shell = a_first_launch();
        click_on(&mut shell, action);
        let draft = shell
            .state
            .front_door
            .new_project
            .as_ref()
            .expect("the dialog is open");
        assert_eq!(draft.template, template);
        assert_eq!(
            draft.step,
            Step::Details,
            "{action} asked which template it is"
        );
        // The dialog names the project after its template, so Create does not wait for a name; a folder to adopt names its own.
        assert_eq!(
            draft.name.is_empty(),
            template == Template::Adopt,
            "{action}: the dialog opened with the name `{}`",
            draft.name
        );
        // What is typed next goes to the name.
        let id = shell.ctx.memory(|m| m.focused());
        assert!(id.is_some(), "{action}: nothing has the keyboard");
        shell.draw(vec![egui::Event::Text("harbor".into())]);
        shell.settled();
        let draft = shell.state.front_door.new_project.as_ref().expect("open");
        assert_eq!(
            draft.name, "harbor",
            "{action}: what was typed did not reach the name"
        );
    }
    // The gallery stays one click away.
    let mut shell = a_first_launch();
    click_on(&mut shell, "Clothing pack");
    click_in_dialog(&mut shell, WINDOWS[0], "Back");
    assert!(
        shows(&shell, "Search templates"),
        "Back did not reach the gallery: {:?}",
        names(&shell)
    );
}
