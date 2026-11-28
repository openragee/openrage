use super::*;
use crate::gta6::text::{read, Rewrite, Variant, Variants};

/// A key whose home group is `home` of a table of `groups`, told apart by `n`.
fn homed(home: u32, n: u32) -> u32 {
    0x1000_0000 | n << 16 | home << 7 | (n & 0x7F)
}

fn text(t: &str) -> TextItem {
    TextItem::Text(t.to_string())
}

/// A table of 4 groups: three keys of their own groups and a group 1 that overflows into group 2.
fn table() -> TextTable {
    let mut t = TextTable {
        groups: 4,
        entries: Vec::new(),
    };
    for n in 0..17 {
        t.insert(homed(1, n), text(&format!("ligne {n}")))
            .expect("inserted");
    }
    t.insert(homed(0, 40), text("Élan vital, déjà vu"))
        .expect("inserted");
    t.insert(string_hash(b"MADE_UP_LABEL"), text("~INPUT_JUMP~ to jump"))
        .expect("inserted");
    t.insert(homed(3, 41), text("ГОРОД Ёлка"))
        .expect("inserted");
    t
}

#[test]
fn a_key_added_then_removed_gives_the_first_bytes_back() {
    let original = table().to_section().expect("written");
    let (mut t, _) = read(&original).expect("it reads");
    let key = homed(2, 50);
    t.insert(key, text("a new line the table did not hold"))
        .expect("added");
    assert!(t.find(key).is_some(), "probing finds the key added");
    let grown = t.rewrite(&original).expect("written");
    assert_ne!(grown.how, Rewrite::Over, "a row more changes the blocks");
    let (back, _) = read(&grown.section).expect("the grown table reads");
    assert_eq!(back, t);
    assert!(t.insert(key, text("again")).is_err(), "a key is added once");

    assert_eq!(
        t.remove(key),
        Some(text("a new line the table did not hold"))
    );
    assert_eq!(t.remove(key), None);
    let again = t.rewrite(&original).expect("written");
    assert_eq!(again.how, Rewrite::Over);
    assert_eq!(again.section, original, "the first bytes");
}

#[test]
fn a_key_removed_from_a_full_group_brings_back_the_key_probing_put_past_it() {
    let mut t = table();
    let past = (t.entries.iter())
        .find(|e| e.group == 2 && (e.key >> 7) & 3 == 1)
        .map(|e| e.key)
        .expect("a key of group 1 lies in group 2");
    assert_eq!(t.remove(homed(1, 3)), Some(text("ligne 3")));
    let moved = (t.entries.iter()).find(|e| e.key == past).expect("kept");
    assert_eq!((moved.group, moved.slot), (1, 3), "into the slot left");
    let section = t.to_section().expect("written");
    let (back, _) = read(&section).expect("probing holds for every key");
    for e in &back.entries {
        assert!(back.find(e.key).is_some(), "{:#010X} is found", e.key);
    }
}

#[test]
fn a_table_with_every_slot_taken_doubles_its_groups_for_a_key_more() {
    let mut t = TextTable {
        groups: 1,
        entries: Vec::new(),
    };
    for n in 0..16 {
        t.insert(homed(0, n) | (n & 1) << 7, text(&n.to_string()))
            .expect("inserted");
    }
    t.insert(homed(1, 99), text("seventeen")).expect("inserted");
    assert_eq!(t.groups, 2);
    let (back, _) = read(&t.to_section().expect("written")).expect("it reads");
    assert_eq!(back.entries.len(), 17);
    for e in &back.entries {
        assert!(back.find(e.key).is_some(), "{:#010X} is found", e.key);
    }
}

#[test]
fn a_search_finds_a_key_by_label_by_hash_and_by_a_word_without_case_or_accent() {
    let t = table();
    let found = |q: &str| -> Vec<u32> {
        let query = TextQuery::new(q);
        (t.entries.iter())
            .filter(|e| query.finds(e))
            .map(|e| e.key)
            .collect()
    };
    let label = string_hash(b"MADE_UP_LABEL");
    assert_eq!(found("made_up_label"), [label]);
    assert_eq!(found(&format!("0x{label:08X}")), [label]);
    assert_eq!(found(&format!("{label:08x}")), [label]);
    assert_eq!(found("ELAN deja"), [homed(0, 40)]);
    assert_eq!(found("город елка"), [homed(3, 41)]);
    assert_eq!(found("ligne 7"), [homed(1, 7)]);
    assert_eq!(found("ligne").len(), 17);
    assert!(found("nowhere").is_empty());
    assert!(TextQuery::new("  ").is_empty());
    assert_eq!(fold("Ça Œuvre ß"), "ca oeuvre ss");
    assert_eq!(fold("e\u{301}te\u{301}"), "ete");
}

#[test]
fn a_text_is_set_by_its_key_and_a_key_with_forms_refuses() {
    let mut t = table();
    let label = key_of("MADE_UP_LABEL");
    assert_eq!(label, string_hash(b"made_up_label"));
    assert_eq!(key_of("0x0000ABCD"), 0xABCD);
    t.set_text(label, "changed").expect("set");
    assert_eq!(t.find(label).map(|e| &e.item), Some(&text("changed")));
    assert!(t.set_text(homed(2, 77), "x").is_err(), "no such key");
    let form = Variant {
        text: "une forme".into(),
        gender: 0,
        plurality: 0,
        case: 0,
        hash_34a643c5: [[0; 2]; 9],
    };
    let forms = TextItem::Variants(Variants {
        gender: 0,
        plurality: 0,
        hash_27d7357f: 0,
        hash_e0237fcf: 0,
        forms: vec![form],
    });
    t.insert(homed(3, 60), forms).expect("inserted");
    assert!(
        t.set_text(homed(3, 60), "x").is_err(),
        "forms are set one by one"
    );
    assert!(TextQuery::new("forme").finds(t.find(homed(3, 60)).expect("held")));
}
