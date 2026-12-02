//! A file changed and saved: text typed and undone, a texture replaced, a model converted and exported, and what a close asks of unsaved work.

use std::path::PathBuf;

use super::{corpus, run, Flow, Step};

const HANDLING: &str =
    "<?xml version=\"1.0\"?>\n<Item>\n  <fMass value=\"1500.0\" />\n  <handlingName>ADDER</handlingName>\n</Item>\n";

/// A metadata text file of the flow's own, open in front.
fn a_text_file(at: &mut Flow) -> Result<PathBuf, String> {
    let file = at.scratch.path().join("handling.meta");
    std::fs::write(&file, HANDLING).unwrap();
    at.open_file(&file)?;
    Ok(file)
}

fn dirty(at: &Flow) -> bool {
    (at.shell.state.active_document()).is_some_and(|d| d.dirty)
}

/// The text editor given the keyboard and `text` typed at the caret.
fn type_into_the_text(at: &mut Flow, text: &str) -> Step {
    // A metadata file opens on its fields: its text is the tab behind them.
    at.click("Text")?;
    // The editor is the one text field named Text: its tab is a button of the same name.
    let editor = (at.shell.described.iter())
        .find(|w| w.role == egui::accesskit::Role::TextInput && w.name.as_deref() == Some("Text"))
        .cloned()
        .ok_or_else(|| {
            format!(
                "the text editor is no text field a screen reader can find: {:?}",
                at.names()
            )
        })?;
    at.say("click the text editor");
    at.press(editor.bounds.center(), egui::PointerButton::Primary, 1);
    at.type_text(text);
    Ok(())
}

#[test]
fn f60_text_is_typed_into_a_file_and_saved() {
    run("f60_edit_text_and_save", |at| {
        let file = a_text_file(at)?;
        type_into_the_text(at, "<!-- tuned -->")?;
        if !dirty(at) {
            return Err("typing left the document clean".into());
        }
        at.menu("File", super::SAVE)?;
        at.wait("the file saved", |flow| !dirty(flow))?;
        let written = std::fs::read_to_string(&file).unwrap();
        if !written.contains("<!-- tuned -->") {
            return Err(format!("the file on disk lacks what was typed: {written}"));
        }
        Ok(())
    });
}

#[test]
fn f62_closing_a_changed_file_asks_and_dont_save_drops_the_change() {
    run("f62_close_dirty", |at| {
        let file = a_text_file(at)?;
        type_into_the_text(at, "ZZZ")?;
        at.click("Close")?;
        at.look("the close question");
        at.click("Don't save")?;
        at.wait("the file closed", |flow| {
            flow.shell.state.documents.is_empty()
        })?;
        if std::fs::read_to_string(&file).unwrap() != HANDLING {
            return Err("Don't save wrote the file".into());
        }
        Ok(())
    });
}

#[test]
fn f63_closing_a_changed_file_and_cancelling_keeps_it_open() {
    run("f63_close_dirty_cancel", |at| {
        a_text_file(at)?;
        type_into_the_text(at, "ZZZ")?;
        at.click("Close")?;
        at.click("Cancel")?;
        if at.shell.state.documents.is_empty() || !dirty(at) {
            return Err("Cancel closed the file or dropped its change".into());
        }
        Ok(())
    });
}

#[test]
fn f64_a_changed_file_is_saved_under_another_name() {
    run("f64_save_as_text", |at| {
        let file = a_text_file(at)?;
        type_into_the_text(at, "<!-- tuned -->")?;
        let copy = at.scratch.path().join("handling_tuned.meta");
        if !at.save_as(&copy)? {
            return Err("Save as… is greyed on a text file".into());
        }
        if std::fs::read_to_string(&file).unwrap() != HANDLING {
            return Err("Save as… wrote the first file too".into());
        }
        if at.active_name() != "handling_tuned.meta" {
            at.note(format!(
                "after Save as… the tab is still named {}",
                at.active_name()
            ));
        }
        Ok(())
    });
}

#[test]
fn f66_a_model_is_converted_to_enhanced_and_the_copy_opened() {
    run("f66_convert_to_enhanced", |at| {
        at.open_file(&corpus("ydr")?)?;
        let copy = at.scratch.path().join("enhanced.ydr");
        let out = copy.clone();
        at.click("Convert to Enhanced…")?;
        at.wait_for("Convert…")?;
        at.pick(&out);
        at.click("Convert…")?;
        at.settle();
        at.look("after Convert…");
        let written = copy.clone();
        at.wait("the Enhanced copy written", move |_| written.exists())?;
        at.pick(&copy);
        at.menu("File", "Open file…")?;
        at.wait_for("switch to GTA V (Enhanced)")?;
        at.say("a file of the other edition asks before it mounts that edition's install");
        at.click("switch to GTA V (Enhanced)")?;
        at.wait("the Enhanced copy open", move |flow| {
            (flow.shell.state.active_document()).is_some_and(|d| d.path.as_ref() == Some(&copy))
        })?;
        at.expect("Enhanced, version")
    });
}
