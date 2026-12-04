//! The Builds window as it is drawn: the matrix is there only when there is something to choose between, a cell
//! that a kind of build cannot ship is locked and says why, and the controls change the project's builds.

use egui::accesskit::Role;
use or_project::OutputKind;

use crate::state::ThemeChoice;
use crate::ui::commands::{self, Action};
use crate::ui::tests::support::project_screens::{a_project_shell, until};
use crate::ui::tests::support::shell::{key, names, shows, Shell};
use crate::ui::theme;

fn open_the_window(shell: &mut Shell) {
    commands::run_action(&mut shell.state, &shell.ctx.clone(), Action::EditBuild);
    shell.settled();
}

/// Where the widget called `name` is, whole or the start of its name.
fn bounds_of(shell: &Shell, name: &str) -> Option<egui::Rect> {
    (shell.described.iter())
        .find(|w| w.name.as_deref().is_some_and(|n| n.starts_with(name)))
        .map(|w| w.bounds)
}

/// Turn the wheel over the window until the widget called `name` is above the Done button, as a person does when the form is longer than the window.
fn scroll_to(shell: &mut Shell, name: &str) {
    for _ in 0..12 {
        let (Some(widget), Some(done)) = (bounds_of(shell, name), bounds_of(shell, "Done")) else {
            return;
        };
        if widget.max.y < done.min.y - 4.0 {
            return;
        }
        let over = egui::pos2(widget.center().x, widget.min.y - 200.0);
        shell.draw(vec![
            egui::Event::PointerMoved(over),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, -2.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ]);
        shell.settled();
    }
}

fn click_on(shell: &mut Shell, name: &str) {
    scroll_to(shell, name);
    // ⚠ A field and the label beside it can say the same, and the order they are described in is the order of their ids: the field is the one to click.
    let widget = (shell.described.iter())
        .find(|w| w.name.as_deref() == Some(name) && w.role != Role::Label)
        .or_else(|| (shell.described.iter()).find(|w| w.name.as_deref() == Some(name)))
        .or_else(|| {
            (shell.described.iter())
                .find(|w| w.name.as_deref().is_some_and(|n| n.starts_with(name)))
        })
        .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)));
    let at = widget.bounds.center();
    shell.click(at);
    shell.settled();
}

/// Open the section that holds the words and the options of the build, which starts closed.
fn open_the_options(shell: &mut Shell) {
    click_on(shell, "Author, version and options");
}

fn build_named(shell: &Shell, name: &str) -> or_project::Output {
    (shell.state.project_carried.container.outputs.iter())
        .find(|o| o.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("no build named {name}"))
}

#[test]
fn the_author_the_version_and_the_description_are_kept_as_they_are_entered_and_a_bad_version_is_said(
) {
    let _serial = theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    open_the_window(&mut shell);
    open_the_options(&mut shell);
    let build = "tshirts";

    let type_into = |shell: &mut Shell, field: &str, text: &str| {
        click_on(shell, field);
        shell.draw(vec![egui::Event::Text(text.to_string())]);
        shell.draw(vec![key(egui::Key::Tab)]);
        shell.settled();
    };
    type_into(&mut shell, "Author", "Ann O'Neil");
    type_into(&mut shell, "Description", "Uniforms");
    let output = build_named(&shell, build);
    assert_eq!(output.extra["author"], "Ann O'Neil");
    assert_eq!(output.extra["description"], "Uniforms");
    assert!(shell.state.project_carried.changed);

    // A package states major.minor; anything else is said and not kept.
    shell
        .state
        .edit_build(&output.id, "A package".to_string(), |o| {
            o.kind = OutputKind::OivPackage
        })
        .unwrap();
    shell.settled();
    type_into(&mut shell, "Version", "one point two");
    assert!(shows(&shell, "is not major.minor"), "{:?}", names(&shell));
    assert!(build_named(&shell, build).extra.get("version").is_none());
}

#[test]
fn a_clothing_content_is_locked_in_no_kind_of_build_because_it_is_laid_out_for_each() {
    let _serial = theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    shell
        .state
        .add_build("tshirts_dlc", OutputKind::SingleplayerDlc, None)
        .unwrap();
    until(&mut shell, "the lock of the script", |s| {
        s.state
            .workbench
            .cannot_ship("files", &OutputKind::SingleplayerDlc)
            .is_some()
    });
    let clothing = (shell.state.project_carried.container.modules.iter())
        .find(|m| m.kind == or_project::ModuleKind::Clothing)
        .map(|m| m.id.clone())
        .expect("the project holds clothing");
    for kind in [
        OutputKind::SingleplayerDlc,
        OutputKind::OivPackage,
        OutputKind::FivemResource,
    ] {
        assert_eq!(
            shell.state.workbench.cannot_ship(&clothing, &kind),
            None,
            "{kind:?}"
        );
    }
}
