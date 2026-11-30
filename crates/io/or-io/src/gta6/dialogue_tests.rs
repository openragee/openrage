use super::*;
use crate::gta6::text::{Variant, Variants};

const KEY: &str = "MIS1_INTAU_AB12";

fn line(number: usize, label: &str) -> DialogueLine {
    DialogueLine {
        key: KEY.to_string(),
        number,
        label: label.to_string(),
    }
}

/// A one-group table of `texts`, each under its label's hash.
fn table(texts: &[(&str, TextItem)]) -> TextTable {
    let entries = (texts.iter().enumerate())
        .map(|(slot, (label, item))| TextEntry {
            key: name_hash32(label.as_bytes()),
            group: 0,
            slot: slot as u8,
            item: item.clone(),
        })
        .collect();
    TextTable { groups: 1, entries }
}

#[test]
fn a_line_joins_its_text_in_each_table_that_holds_its_label() {
    let forms = TextItem::Variants(Variants {
        gender: 0,
        plurality: 0,
        hash_27d7357f: 0,
        hash_e0237fcf: 0,
        forms: vec![Variant {
            text: "eine Form".into(),
            gender: 0,
            plurality: 0,
            case: 0,
            hash_34a643c5: [[0; 2]; 9],
        }],
    });
    let text = |t: &str| TextItem::Text(t.to_string());
    let english = table(&[
        ("MIS1_INT_JD_1", text("~z~Hello,~n~you.")),
        ("UNRELATED", text("x")),
    ]);
    let french = table(&[("mis1_int_jd_1", text("Bonjour."))]);
    let german = table(&[("MIS1_INT_JD_1", forms)]);
    let other = table(&[("UNRELATED", text("x"))]);
    let spoken = line(1, "MIS1_INT_JD_1");

    assert_eq!(spoken.subtitle(&english), Some("~z~Hello,~n~you."));
    assert_eq!(spoken.subtitle(&french), Some("Bonjour."));
    assert_eq!(spoken.subtitle(&german), Some("eine Form"));
    assert_eq!(spoken.subtitle(&other), None);

    let wanted = BTreeSet::from([spoken.label_hash()]);
    let found: Vec<_> = subtitles_in(&english, &wanted).collect();
    assert_eq!(found, [(spoken.label_hash(), "~z~Hello,~n~you.")]);
    assert_eq!(subtitles_in(&other, &wanted).count(), 0);
}
