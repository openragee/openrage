//! The Garment panel edits what a cloth is simulated in and what the shop says of a texture: the wind scale of the linked cloth,
//! and the price, the restriction tags and the forced components of a texture's entry, each a control with a name a screen
//! reader speaks and each one step of Undo, read through AccessKit from whole frames of the shell and driven where the names are.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_wardrobe::shop_edit;

use super::every_control_has_a_name_a_screen_reader_can_speak::mute;
use super::frames_of_the_shell::{key, Shell};
use crate::state::front_door::{NewProject, Template};
use crate::state::ThemeChoice;

const C: &str = "mp_m_freemode_01_mp_m_demo";

fn a_clothing_shell(dir: &Path) -> Shell {
    let mut draft = NewProject::new(Template::Clothing, dir.to_path_buf());
    draft.set_name("demo".into());
    let file = draft.create().expect("a clothing project").file;
    let mut shell = Shell::new(ThemeChoice::Dark);
    shell.state.load_project_from(file);
    shell.settled();
    shell
}

fn names(shell: &Shell) -> Vec<String> {
    (shell.described.iter())
        .filter_map(|widget| widget.name.clone())
        .collect()
}

fn shows(shell: &Shell, text: &str) -> bool {
    names(shell).iter().any(|name| name.contains(text))
}

/// A window tall enough for the whole Garment panel with an entry open, so that no control is below the edge of the screen.
const TALL: (u32, u32) = (1600, 2600);

fn until(shell: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    until_in(shell, TALL, what, done);
}

fn until_in(shell: &mut Shell, size: (u32, u32), what: &str, done: impl Fn(&Shell) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        shell.state.poll_workbench();
        shell.draw_sized(size, Vec::new());
        if done(shell) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what} never happened: {:?}",
            names(shell)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click_on(shell: &mut Shell, name: &str) {
    let widget = (shell.described.iter())
        .find(|w| w.name.as_deref() == Some(name))
        .or_else(|| {
            (shell.described.iter()).find(|w| w.name.as_deref().is_some_and(|n| n.contains(name)))
        })
        .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)));
    let at = widget.bounds.center();
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    shell.draw_sized(TALL, vec![egui::Event::PointerMoved(at), button(true)]);
    shell.draw_sized(TALL, vec![button(false)]);
    shell.settled_sized(TALL);
}

/// Click the control named `name`, type `text` and press Enter, as a person does.
fn type_into(shell: &mut Shell, name: &str, text: &str) {
    click_on(shell, name);
    shell.draw_sized(TALL, vec![egui::Event::Text(text.to_string())]);
    shell.draw_sized(TALL, vec![key(egui::Key::Enter)]);
    shell.settled_sized(TALL);
}

fn the_pack(shell: &Shell) -> &or_wardrobe::Wardrobe {
    &(shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .expect("the pack was read")
        .wardrobe
}

fn files(dir: &Path, list: &[(&str, &[u8])]) -> Vec<PathBuf> {
    list.iter()
        .map(|(name, body)| {
            let path = dir.join("drop").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, or_source::sample::as_a_game_file(name, body)).unwrap();
            path
        })
        .collect()
}

/// A shell with a jacket of two textures in the pack and the jacket selected.
fn with_a_jacket_selected(dir: &Path) -> (Shell, String) {
    let mut shell = a_clothing_shell(dir);
    until_in(&mut shell, crate::app::EDITOR_SIZE, "the pack", |s| {
        s.state.wardrobe_pack().is_some_and(|p| p.read.is_ok())
    });
    let panel = crate::ui::panels::wardrobe::drop_rect(&shell.state).expect("drawn");
    shell.drop_files(
        panel.center(),
        files(
            dir,
            &[
                (&format!("{C}^jbib_000_u.ydd"), b"a jacket"),
                (&format!("{C}^jbib_diff_000_a_uni.ytd"), b"red"),
                (&format!("{C}^jbib_diff_000_b_uni.ytd"), b"blue"),
            ],
        ),
    );
    until_in(&mut shell, crate::app::EDITOR_SIZE, "the garment", |s| {
        shows(s, "Tops")
    });
    let module = shell.state.wardrobe_module_id().unwrap();
    let id = the_pack(&shell).garments[0].id.clone();
    shell.state.show_garment(&module, id.clone());
    shell.settled_sized(TALL);
    (shell, id)
}

#[test]
fn a_texture_s_shop_entry_is_edited_from_the_shop_section_and_each_edit_is_a_step_of_undo() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let (mut shell, id) = with_a_jacket_selected(dir.path());

    // The entry is folded under a header that says what it states, and says the build's own while it states nothing.
    assert!(
        shows(&shell, "Entry of texture a: the build's own"),
        "{:?}",
        names(&shell)
    );
    click_on(&mut shell, "Entry of texture a");
    // The elements the entry has no field for are folded away until they are asked for.
    assert!(!shows(&shell, "Name of a new element of texture a"));
    click_on(&mut shell, "Other elements");
    for control in [
        "Price of texture a",
        "New restriction tag of texture a",
        "Add a forced component to texture a",
        "Name of a new element of texture a",
        "XML of a new element of texture a",
    ] {
        assert!(shows(&shell, control), "`{control}`: {:?}", names(&shell));
    }
    let mut found = std::collections::BTreeMap::new();
    mute(&shell, "the Shop section with an entry open", &mut found);
    assert!(found.is_empty(), "{found:?}");

    let entry = |shell: &Shell, texture: usize| {
        the_pack(shell).garment(&id).unwrap().variations[texture]
            .shop
            .clone()
    };
    type_into(&mut shell, "Price of texture a", "250");
    until(&mut shell, "the price", |s| {
        entry(s, 0).is_some_and(|e| e.cost.as_deref() == Some("250"))
    });
    assert!(
        entry(&shell, 1).is_none(),
        "the other texture states nothing"
    );
    until(&mut shell, "the header", |s| {
        shows(s, "Entry of texture a: price 250")
    });

    type_into(&mut shell, "New restriction tag of texture a", "HAT");
    until(&mut shell, "the tag", |s| {
        entry(s, 0).is_some_and(|e| shop_edit::tags(&e) == ["HAT"])
    });
    until(&mut shell, "the tag to be listed", |s| {
        shows(s, "Take the restriction tag HAT off texture a")
    });

    click_on(&mut shell, "Add a forced component to texture a");
    until(&mut shell, "the forced component", |s| {
        entry(s, 0).is_some_and(|e| shop_edit::forced(&e).is_some_and(|f| f.len() == 1))
    });
    until(&mut shell, "its controls", |s| {
        shows(s, "Number of forced component 1 of texture a")
            && shows(s, "Remove forced component 1 of texture a")
    });

    // An element no staged file states is typed as the XML it is written in.
    type_into(&mut shell, "Name of a new element of texture a", "lockHash");
    type_into(
        &mut shell,
        "XML of a new element of texture a",
        "<lockHash>LOCK_ME</lockHash>",
    );
    click_on(&mut shell, "Add the element to texture a");
    // Undo takes the newest step there is: the scan that shows the element can come before the worker's answer, which makes its step.
    until(&mut shell, "the element", |s| {
        entry(s, 0).is_some_and(|e| shop_edit::others(&e).len() == 1)
            && s.state.workbench.wardrobe.is_idle()
    });
    mute(
        &shell,
        "the Shop section with an entry that states things",
        &mut found,
    );
    assert!(found.is_empty(), "{found:?}");

    // Each is a step: Undo takes the element, the forced component, the tag and the price back in turn.
    for gone in ["element", "forced", "tag", "price"] {
        shell.state.undo_last_change();
        until(&mut shell, gone, |s| s.state.workbench.wardrobe.is_idle());
    }
    until(&mut shell, "the pack read again", |s| entry(s, 0).is_none());
}
