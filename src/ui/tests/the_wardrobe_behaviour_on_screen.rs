//! How a garment behaves, as a person meets it in the Garment panel: each control has a name a screen reader can speak,
//! a flag ticked is a bit of the garment that Undo takes back, and a set made from the garment is a set of the pack.
//!
//! ⚠ Read through AccessKit from whole frames of the shell and clicked where the names are.

use crate::ui::tests::support::shell::{shows, Shell};
use crate::ui::tests::support::wardrobe::{a_shell_with_two_jackets, click_on, until};
use crate::ui::theme;
use or_wardrobe::flags::{self, Flag};

fn first_garment(shell: &Shell) -> or_wardrobe::Garment {
    (shell.state.wardrobe_pack())
        .and_then(|p| p.read.as_ref().ok())
        .map(|read| read.wardrobe.garments[0].clone())
        .expect("the pack is read")
}

#[test]
fn a_flag_ticked_is_a_bit_of_the_garment_and_undo_takes_it_back() {
    let _serial = theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let (mut shell, _) = a_shell_with_two_jackets(dir.path());
    assert_eq!(flags::word(&first_garment(&shell)), 0);
    click_on(&mut shell, "Behaviour");
    click_on(&mut shell, "Behaviour flags");
    click_on(&mut shell, "Remove in vehicle");
    until(&mut shell, "the flag", |s| {
        flags::has(&first_garment(s), Flag::NotInCar)
    });
    until(&mut shell, "its step", |s| shows(s, "Undo behaviour"));
    assert_eq!(flags::word(&first_garment(&shell)), Flag::NotInCar.mask());
    click_on(&mut shell, "Undo behaviour");
    until(&mut shell, "the undo", |s| {
        flags::word(&first_garment(s)) == 0
    });
}
