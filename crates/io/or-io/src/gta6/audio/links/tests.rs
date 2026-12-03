use super::*;
use crate::gta6::audio_data::STAMP;
use crate::gta6::hash::name_hash32;

/// A body of `kind` whose items (key, bytes) lie back to back after the stamp, with the field
/// tables given as data offsets.
fn data(
    kind: AudioDataKind,
    items: &[(u32, Vec<u8>)],
    wave: &[u32],
    group: &[u32],
    reference: &[u32],
) -> AudioData {
    let mut block = STAMP.to_le_bytes().to_vec();
    let mut index = Vec::new();
    for (key, bytes) in items {
        index.push((*key, block.len() as u32));
        block.extend(bytes);
    }
    let body = |fields: &[u32]| fields.iter().map(|f| f + 8).collect();
    AudioData {
        schema: 0,
        kind,
        data: block,
        groups: vec![(0, 1)],
        group_hashes: vec![0x0BAD_CAFE],
        names: 0,
        name_bytes: 0,
        index,
        index_y: Vec::new(),
        hash_fields: Vec::new(),
        wave_fields: body(wave),
        group_fields: body(group),
        references: vec![(0x0101_0101, 2), (0x0202_0202, 0x20)],
        reference_fields: body(reference),
    }
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn sounds_items_of_classes_12_8_and_6_lay_out_and_break_rules_refuse() {
    let (bank, wave, duration) = (0xB0B0_0001, 0xE000_0B02, 0x0000_1F40);
    // Class 12 at 4: a 5-byte header, bank, wave, two zero bytes, one row.
    let mut simple = vec![12, 0x11, 0x00, 0x40, 0x04];
    simple.extend(words(&[bank, wave]));
    simple.extend([0, 0, 1]);
    simple.extend(words(&[1]));
    // Class 8 at 24: a 4-byte header, duration, child class, one row.
    let mut streaming = vec![8, 0x10, 0x40, 0x07];
    streaming.extend(words(&[duration]));
    streaming.extend([12, 1]);
    streaming.extend(words(&[0]));
    // Class 6 at 38: no field mask, a row, group slot 0, no second row.
    let mut class6 = vec![6, 0x00];
    class6.extend(words(&[1, 0, u32::MAX]));
    let items = [
        (0x0101_0101, simple),
        (0x0303_0303, streaming),
        (0x0404_0404, class6),
    ];
    let body = data(AudioDataKind::Sounds, &items, &[9], &[44], &[20, 34, 40]);
    let laid: Vec<_> = (body.items().iter()).map(|i| layout(&body, i)).collect();
    assert_eq!(
        laid,
        [
            Some(ItemLayout::SimpleSound {
                mask: 1 << 38,
                bank,
                wave,
                rows: vec![1]
            }),
            Some(ItemLayout::StreamingSound {
                mask: 1 << 38,
                duration,
                child_class: 12,
                rows: vec![0]
            }),
            Some(ItemLayout::Class6 {
                mask: 0,
                first_row: Some(1),
                group_slot: Some(0),
                second_row: None
            }),
        ]
    );

    let mut broken = body.clone();
    broken.data[4 + 13] = 7;
    assert_eq!(layout(&broken, &broken.items()[0]), None, "a zero byte set");
    let refused = |wave: &[u32], group: &[u32], reference: &[u32], item: usize| {
        let broken = data(AudioDataKind::Sounds, &items, wave, group, reference);
        layout(&broken, &broken.items()[item]).is_none()
    };
    assert!(
        refused(&[9], &[44], &[20, 40], 1),
        "a child word is no reference field"
    );
    assert!(
        refused(&[9], &[], &[20, 34, 40], 2),
        "the slot is no group field"
    );
    assert!(
        refused(&[13], &[44], &[20, 34, 40], 0),
        "the bank is not at the header's end"
    );
}

#[test]
fn an_audio_configuration_body_names_its_items_from_the_pool_or_refuses_it() {
    let pool = b"Alpha_Mix\0beta_scene\0".to_vec();
    let item = |at: u8| vec![1, at, 0, 0, 0xAA, 0xAA, 0xAA, 0xAA];
    let config = |items: &[(u32, Vec<u8>)]| data(AudioDataKind::AudioConfig, items, &[], &[], &[]);
    let (alpha, beta) = (name_hash32(b"alpha_mix"), name_hash32(b"beta_scene"));
    let body = config(&[(beta, item(10)), (alpha, item(0))]);
    let names = config_names(&body, &pool).expect("every name hashes to its key");
    assert_eq!(names.get(&alpha).map(String::as_str), Some("Alpha_Mix"));
    assert_eq!(names.get(&beta).map(String::as_str), Some("beta_scene"));

    let mid = config(&[(beta, item(11))]);
    assert!(
        config_names(&mid, &pool).is_err(),
        "an offset inside a name"
    );
    let wrong = config(&[(alpha ^ 1, item(0))]);
    assert!(
        config_names(&wrong, &pool).is_err(),
        "a name of another key"
    );
    let twice = config(&[(alpha, item(0)), (alpha, item(0))]);
    assert!(
        config_names(&twice, &pool).is_err(),
        "one entry named twice"
    );
    let sounds = data(AudioDataKind::Sounds, &[(alpha, item(0))], &[], &[], &[]);
    assert!(
        config_names(&sounds, &pool).is_err(),
        "not an audio configuration body"
    );
}
