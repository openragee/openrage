//! The list of rules a person or a script is given is the one the code holds, and says each rule's limit and whether a reason sets it aside.

use or_wardrobe::rules::{export, read_export, Exported};
use or_wardrobe::RULES;

#[test]
fn the_list_written_out_reads_back_as_rules_row_for_row() {
    let written = export();
    let rows = read_export(&written).expect("what is exported reads back");
    let want: Vec<Exported> = RULES.iter().map(Exported::from).collect();
    assert_eq!(rows, want);
    assert!(
        rows.len() >= 30,
        "the list is the whole of RULES, not a part of it"
    );
}
