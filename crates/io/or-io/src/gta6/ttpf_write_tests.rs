//! Packs built here, replaced and saved, then read back.

use super::*;

/// Elements of `element` bytes, none zero, that differ from one position and seed to the next.
fn elements(count: usize, element: usize, seed: usize) -> Vec<u8> {
    (0..count * element)
        .map(|i| (1 + (i * 7 + seed * 31) % 251) as u8)
        .collect()
}

/// A one-tile BC1 texture of one stored body, which nothing here replaces.
fn filler() -> Spec {
    spec(128, 64, 0x238, 1, 1, vec![Body::Stored(vec![0x77; 0x1000])])
}

fn saved(pack: &TexturePack) -> Vec<u8> {
    let mut bytes = Vec::new();
    pack.save_to(&mut bytes).expect("the pack saves");
    bytes
}

/// Every row's stored bytes, read from the file.
fn stored_rows(pack: &TexturePack) -> Vec<Vec<u8>> {
    let mut file = File::open(pack.path()).expect("opens");
    (0..pack.rows.len() - 1)
        .map(|row| pack.stored(&mut file, row).expect("on disk"))
        .collect()
}

#[test]
fn an_unchanged_pack_plans_its_own_table_and_saves_to_a_fixed_point_with_the_same_textures() {
    let (mut specs, _) = textures();
    specs.push(spec(
        128,
        64,
        0x238,
        1,
        1,
        vec![Body::Coded {
            kind: 3,
            decoded: 0x1000,
        }],
    ));
    let (_dir, pack) = pack_of(&specs);
    let layout = pack.save_layout().expect("plans");
    assert_eq!(
        layout.rows, pack.rows,
        "an unchanged pack plans its own table"
    );
    assert!(layout.undecided.contains(&1) && layout.undecided.contains(&(pack.rows.len() - 1)));

    let once = saved(&pack);
    let (_dir, again) = open(&once);
    let again = again.expect("the saved pack opens");
    assert_eq!(again.rows, pack.rows);
    assert_eq!(again.entries, pack.entries, "keys and entries");
    assert_eq!(stored_rows(&again), stored_rows(&pack));
    for index in 0..pack.entries.len() {
        match (pack.texture(index), again.texture(index)) {
            (Ok(was), Ok(now)) => assert_eq!(was, now, "texture {index}"),
            (Err(was), Err(now)) => assert_eq!(was.to_string(), now.to_string()),
            _ => panic!("texture {index} reads in one pack only"),
        }
    }
    assert!(
        saved(&again) == once,
        "saving a saved pack is byte-identical"
    );
}

#[test]
fn replacing_one_texture_leaves_every_other_row_byte_for_byte_and_coded_rows_survive() {
    let coded = || {
        spec(
            128,
            64,
            0x238,
            1,
            1,
            vec![Body::Coded {
                kind: 3,
                decoded: 0x1000,
            }],
        )
    };
    let (_dir, pack) = pack_of(&[filler(), coded(), filler(), coded()]);
    let before = stored_rows(&pack);
    let mut replaced = pack.clone();
    // A texture whose only row is of a codec nothing reads is written readable.
    replaced
        .replace_levels(1, &[elements(32 * 16, 8, 3)])
        .expect("replaces");
    assert!(replaced.texture(1).is_ok());

    let (_dir, saved) = open(&saved(&replaced));
    let saved = saved.expect("opens");
    let after = stored_rows(&saved);
    for row in (1..pack.rows.len() - 1).filter(|&row| row != 2) {
        assert!(
            after[row] == before[row],
            "row {row} is carried byte for byte"
        );
        assert_eq!(
            saved.rows[row].kind, pack.rows[row].kind,
            "row {row}'s kind"
        );
    }
    assert!(after[2] != before[2] && saved.rows[2].kind == KIND_ZLIB);
    assert!(matches!(
        saved.texture(3),
        Err(TtpfError::UnidentifiedCodec { kind: 3, .. })
    ));
    assert_eq!(
        saved.texture(0).expect("reads"),
        pack.texture(0).expect("reads")
    );
}
