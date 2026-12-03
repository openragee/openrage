use super::*;

/// A set reading two facial controls, of 1 and 2 components, and one track of the unnamed word.
fn expression_section() -> Vec<u8> {
    let put = |bytes: &mut Vec<u8>, at: usize, word: &[u8]| {
        bytes[at..at + word.len()].copy_from_slice(word);
    };
    let pointer = |to: u64| (0x5000_0000 + to).to_le_bytes();
    let mut bytes = vec![0; 0x400];
    put(&mut bytes, 0x08, &pointer(0x3F0));
    put(
        &mut bytes,
        0x10,
        &[0x31, 0x32, 0x33, 0x34, 0x31, 0x32, 0x33, 0x34],
    );
    let records = [
        (0x18, 2u32, 0x1C0),
        (0x28, 3, 0x1D0),
        (0x38, 2, 0x1D8),
        (0x98, 1, 0x1E0),
        (0xA8, 1, 0x1E8),
        (0xB8, 1, 0x1F0),
    ];
    for (at, n, to) in records {
        put(&mut bytes, at, &n.to_le_bytes());
        put(&mut bytes, at + 4, &n.to_le_bytes());
        put(&mut bytes, at + 8, &pointer(to));
    }
    put(&mut bytes, 0x4C, &1u32.to_le_bytes());
    put(&mut bytes, 0x50, &1u32.to_le_bytes());
    let facial = name_hash32(b"facialTranslation");
    for (k, id) in [0xA1u32, 0xA2].into_iter().enumerate() {
        put(&mut bytes, 0x1C0 + 8 * k, &id.to_le_bytes());
        put(&mut bytes, 0x1C4 + 8 * k, &facial.to_le_bytes());
    }
    put(&mut bytes, 0x1D0, &[0, 0, 1, 0, 2, 0]);
    put(&mut bytes, 0x1D8, &[1, 2]);
    put(&mut bytes, 0x1E0, &0xC1u32.to_le_bytes());
    put(&mut bytes, 0x1E4, &0x8332_88FBu32.to_le_bytes());
    put(&mut bytes, 0x1E8, &[3, 0]);
    put(&mut bytes, 0x1F0, &[5]);
    bytes
}

#[test]
fn an_expression_set_is_learned_as_its_set_and_a_body_the_reader_refuses_as_lines() {
    let _serial = crate::ui::theme::serial();
    let anim = AnimSession::default();
    let mut section = expression_section();
    let len = section.len() as u64;
    let signature = Rpf9Signature::of(&section, len).expect("a head");
    assert_eq!(signature.to_string(), EXPRESSIONS_SIGNATURE);
    let path = Path::new("learned/0x10.rsc");
    let Some(Learned::Expressions(set)) = learn(&anim, path, signature, &section) else {
        panic!("the set is not learned as one");
    };
    let set = *set;
    assert_eq!(Some(set.clone()), read_expressions(&section).ok());
    assert_eq!(expression_set(&anim, path), Some(set));

    // The key stated a second time differs, so the reader refuses the body and it opens as lines.
    section[0x14] ^= 1;
    let refused = Path::new("refused/0x10.rsc");
    let Some(Learned::Facts(text)) = learn(&anim, refused, signature, &section) else {
        panic!("a refused set is not its lines");
    };
    assert!(text.contains("does not read this body"), "{text}");
    assert!(!is_expression_set(&anim, refused));
}
