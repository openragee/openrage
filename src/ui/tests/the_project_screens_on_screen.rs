//! The Project workspace's screens and the questions it asks, as they are drawn: what Escape does to a question,
//! what the Builds window and Clean say, what Problems names on each row, and the menu Open in, read through AccessKit
//! from whole frames of the shell.

use egui::epaint::ClippedShape;
use egui::Shape;

use crate::state::ThemeChoice;
use crate::ui::tests::support::project_screens::{a_project_shell, write};
use crate::ui::tests::support::shell::{names, shows};

/// Whether some text of `shapes` that ends with `text` is set in `colour`.
fn paints(shapes: &[ClippedShape], text: &str, colour: egui::Color32) -> bool {
    fn walk(shape: &Shape, text: &str, colour: egui::Color32) -> bool {
        match shape {
            Shape::Vec(shapes) => shapes.iter().any(|s| walk(s, text, colour)),
            Shape::Text(shape) => {
                shape.galley.text().ends_with(text)
                    && (shape.galley.job.sections.iter()).any(|s| s.format.color == colour)
            }
            _ => false,
        }
    }
    shapes
        .iter()
        .any(|clipped| walk(&clipped.shape, text, colour))
}

#[test]
fn clean_is_marked_destructive_and_states_how_many_files_and_how_much_it_removes() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    let builds = dir.path().join("tshirts").join("build");
    write(&builds.join("old_name/fxmanifest.lua"), b"x");
    write(&builds.join("old_name/data/a.meta"), b"yy");
    write(&builds.join(".old_name.openrage-build"), b"marker");
    write(
        &builds.join("theirs/fxmanifest.lua"),
        b"not ours, never counted",
    );

    shell.state.ask_to_clean();
    let shapes = shell.settled();

    assert!(
        shows(&shell, "2 file(s)") && shows(&shell, &or_job::human_bytes(3)),
        "the question counts what it would remove: {:?}",
        names(&shell)
    );
    assert!(
        paints(&shapes, "Clean", crate::ui::theme::ERROR.get()),
        "the button that deletes is marked as the danger it is"
    );
}
