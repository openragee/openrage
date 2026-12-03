use super::*;

/// `table` with `key` placed as the game places it: the first free slot of the first group with
/// room, from its home group on.
fn insert(table: &mut TextTable, key: u32, item: TextItem) {
    let mask = table.groups - 1;
    let mut group = (key >> 7) & mask;
    loop {
        let used = table.entries.iter().filter(|e| e.group == group).count();
        if used < SLOTS {
            let at = table.entries.partition_point(|e| e.group <= group);
            table.entries.insert(
                at,
                TextEntry {
                    key,
                    group,
                    slot: used as u8,
                    item,
                },
            );
            return;
        }
        group = (group + 1) & mask;
    }
}

fn text(t: &str) -> TextItem {
    TextItem::Text(t.to_string())
}

fn forms() -> TextItem {
    let form = |text: &str, gender, plurality, case, seed: u8| Variant {
        text: text.to_string(),
        gender,
        plurality,
        case,
        hash_34a643c5: std::array::from_fn(|i| [seed + i as u8, seed + 2 * i as u8]),
    };
    TextItem::Variants(Variants {
        gender: 2,
        plurality: 1,
        hash_27d7357f: 10,
        hash_e0237fcf: 1,
        forms: vec![
            form("le chien ~a~", 1, 1, 0, 3),
            form("la chienne", 2, 3, 12, 40),
        ],
    })
}

/// A table of 4 groups whose home group 1 overflows into group 2, with a label-hashed key, a
/// variant entry and texts in several scripts.
fn table() -> TextTable {
    let mut t = TextTable {
        groups: 4,
        entries: Vec::new(),
    };
    for i in 0..17u32 {
        let key = 0x4A00_0000 | 1 << 7 | i << 9 | (i * 5 + 3) & 0x7F;
        insert(
            &mut t,
            key,
            text(&format!("Ligne {i} — 東京 {}", "é".repeat(i as usize))),
        );
    }
    insert(
        &mut t,
        string_hash(b"MADE_UP_LABEL_ONE"),
        text("~INPUT_JUMP~ to jump"),
    );
    insert(&mut t, 0x0000_0181, forms());
    insert(&mut t, 0x7FFF_FE7F, text(""));
    t
}

#[test]
fn a_written_table_reads_back_to_itself_and_writes_again_byte_identical() {
    let t = table();
    assert!(
        t.entries
            .iter()
            .any(|e| e.group == 2 && (e.key >> 7) & 3 == 1),
        "one key is displaced"
    );
    let section = t.to_section().expect("written");
    let (back, layout) = read(&section).expect("it reads");
    assert_eq!(back, t);
    assert_eq!(back.to_section().expect("again"), section);
    assert_eq!(layout.virtual_blocks, 1);
    assert_eq!(layout.length % 16, 0);
    assert!(layout.length <= STREAM);
    let kinds: Vec<u32> = layout.blocks.iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [GROUP, MAP, ENTRY, VARIANT_ENTRY, VARIANT, CHARS]);
    let get = |label: &str| back.get(label).map(|e| &e.item);
    assert_eq!(
        get("made_up_label_one"),
        Some(&text("~INPUT_JUMP~ to jump"))
    );
    assert_eq!(get("MADE_UP_LABEL_TWO"), None);
    let displaced = back
        .entries
        .iter()
        .find(|e| e.group == 2)
        .expect("displaced");
    assert_eq!(back.find(displaced.key), Some(displaced));
    assert_eq!(back.find(0x0000_0181).map(|e| &e.item), Some(&forms()));
}

/// `table()` without its variant entry, which is the last key of its group.
fn plain_table() -> TextTable {
    let mut t = table();
    t.entries.retain(|e| matches!(e.item, TextItem::Text(_)));
    t
}

/// `t`, a table of plain texts, with its blocks numbered as the game numbers them (entries, map,
/// groups, characters) and a byte no rule reads set after the block map.
fn as_the_game_lays_it(t: &TextTable) -> Vec<u8> {
    let (chars, places) = t.pack(usize::MAX).expect("packed");
    let records = t.record_blocks();
    let size = |kind| records.iter().find(|k| k.0 == kind).expect("a block").1;
    let mut kinds = vec![(ENTRY, size(ENTRY)), (MAP, 16), (GROUP, size(GROUP))];
    kinds.extend(chars.iter().map(|c| (CHARS, c.len())));
    let data = t.data_blocks(&kinds, &chars, &places).expect("blocks");
    let mut section = lay_out(&kinds, &data, false, 0).expect("laid out");
    let bm = (u64::from_le_bytes(section[0x08..0x10].try_into().unwrap()) - VBASE) as usize;
    section[bm + 16] = 0xAB;
    section
}

#[test]
fn an_edit_that_changes_a_block_s_size_is_refused_over_the_section() {
    let t = plain_table();
    let game = as_the_game_lays_it(&t);
    let mut longer = t.clone();
    longer.entries[0].item = text("Ligne 0 — 東京, longer");
    let err = longer.to_section_over(&game).expect_err("refused");
    assert!(err.to_string().contains("character blocks"), "{err}");

    let mut added = t.clone();
    insert(&mut added, 0x0000_0201, text(""));
    let err = added.to_section_over(&game).expect_err("refused");
    assert!(
        err.to_string().contains("as many as the section holds"),
        "{err}"
    );
    assert!(matches!(
        t.to_section_over(&game[..0x40]),
        Err(TextTableError::NotText(_))
    ));
}
