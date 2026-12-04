//! The words of the project screens, and the options the Build tab and the project settings offer, as they are drawn.

use crate::state::ThemeChoice;
use crate::ui::dock::Workspace;
use crate::ui::tests::support::project_screens::{a_project_shell, until};
use crate::ui::tests::support::shell::{names, shows};

/// The names of the widgets of a frame that are a rule's code: kebab-case, as `RULES` spells them.
fn codes_drawn(names: &[String]) -> Vec<String> {
    let codes: Vec<&str> = or_wardrobe::RULES
        .iter()
        .map(|r| r.code)
        .filter(|c| c.contains('-'))
        .collect();
    names
        .iter()
        .filter(|name| codes.iter().any(|code| name.contains(code)))
        .cloned()
        .collect()
}

fn the_clothing_content(shell: &crate::ui::tests::support::shell::Shell) -> String {
    (shell.state.project_carried.container.modules.iter())
        .find(|m| m.kind == or_project::ModuleKind::Clothing)
        .expect("a clothing content")
        .id
        .clone()
}

#[test]
fn the_rules_window_says_each_rule_in_words_and_keeps_its_code_for_the_tooltip() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    let module = the_clothing_content(&shell);
    shell.state.ask_about_rules(module);
    shell.settled();
    assert!(
        shows(&shell, "Rules of the clothing"),
        "{:?}",
        names(&shell)
    );
    assert!(
        shows(&shell, "Apply"),
        "the window is drawn: {:?}",
        names(&shell)
    );
    let drawn = codes_drawn(&names(&shell));
    assert!(
        drawn.is_empty(),
        "a rule's code is read as a label: {drawn:?}"
    );

    // The rules no reason mends are listed under a header that starts closed, at the foot of a list that scrolls.
    let bounds = |shell: &crate::ui::tests::support::shell::Shell, name: &str| {
        (shell.described.iter())
            .find(|w| w.name.as_deref().is_some_and(|n| n.starts_with(name)))
            .map(|w| w.bounds)
            .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)))
    };
    for _ in 0..40 {
        let (header, apply) = (bounds(&shell, "Always on"), bounds(&shell, "Apply"));
        if header.max.y < apply.min.y - 4.0 {
            break;
        }
        let over = egui::pos2(header.center().x, apply.min.y - 60.0);
        shell.draw(vec![
            egui::Event::PointerMoved(over),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, -3.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ]);
        shell.settled();
    }
    let at = bounds(&shell, "Always on").center();
    shell.click(at);
    shell.settled();
    let drawn = codes_drawn(&names(&shell));
    assert!(
        drawn.is_empty(),
        "a rule's code is read in the list of the rules that are always on: {drawn:?}"
    );
    assert!(
        shows(&shell, "A garment has no ped or no slot"),
        "the sentence of a rule that is always on is drawn: {:?}",
        names(&shell)
    );
}

#[test]
fn the_waivers_list_says_the_rule_in_words() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    let module = the_clothing_content(&shell);
    shell.state.waive_finding(
        module,
        "duplicate-content".into(),
        None,
        "the same jacket in two colours".into(),
    );
    shell.state.active_workspace = Workspace::Wardrobe;
    shell.state.select_asset(None);
    until(&mut shell, "the waivers list", |s| shows(s, "Waivers (1)"));
    assert!(
        shows(&shell, "the same jacket in two colours"),
        "the reason is drawn: {:?}",
        names(&shell)
    );
    let drawn = codes_drawn(&names(&shell));
    assert!(
        drawn.is_empty(),
        "a rule's code is read as a label: {drawn:?}"
    );
}
