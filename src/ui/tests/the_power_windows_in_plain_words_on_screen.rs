//! The power windows of the Wardrobe say what they act on and what they do in plain words: the Fix menu groups its commands by scope, the optimiser asks which
//! garments and calls nothing by an engine word, the credit is offered where the garment is and its fields and the review's two choices start at one edge, and
//! the sharing check can show the folder it talks about.
//!
//! ⚠ Read through AccessKit from whole frames of the shell and clicked where the names are, as a person meets it.

use super::frames_of_the_shell::{names, shows, Shell};
use super::the_wardrobe_list_ergonomics_on_screen::{id_at, with_jackets};
use super::the_wardrobe_operations_on_screen::click_on;
use crate::ui::theme;

/// A shell on `n` jackets with the first one selected.
fn with_the_first_selected(dir: &std::path::Path, n: u32) -> Shell {
    let mut shell = with_jackets(dir, n);
    let module = shell.state.wardrobe_module_id().unwrap();
    let first = id_at(&shell, 0);
    shell.state.show_garment(&module, first);
    shell.settled();
    shell
}

#[test]
fn the_filter_says_what_it_understands_and_a_term_clicked_goes_in_the_field_with_its_value_to_type_over(
) {
    let _serial = theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = with_the_first_selected(dir.path(), 2);

    click_on(&mut shell, "Filter terms");
    for term in [
        "tag:wool",
        "slot:jbib",
        "polys>5000",
        "is:duplicate",
        "-tag:wool",
    ] {
        let name = format!("Add {term} to the filter");
        assert!(shows(&shell, &name), "`{name}`: {:?}", names(&shell));
    }
    click_on(&mut shell, "Add tag:wool to the filter");
    let filter = |shell: &mut Shell| {
        shell
            .state
            .panels
            .get_or_default_mut::<crate::ui::panels::wardrobe::WardrobeUi>()
            .filter
            .clone()
    };
    assert_eq!(filter(&mut shell), "tag:wool");
    // The keyboard is in the field with the value chosen, so the next letters replace it.
    let (_, focused) = shell.focused().expect("the keyboard is in a field");
    assert_eq!(focused, "Filter garments");
    shell.draw(vec![egui::Event::Text("silk".into())]);
    assert_eq!(filter(&mut shell), "tag:silk");
}
