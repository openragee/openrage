use super::*;

fn harvested(body: &[u8], prefix: usize) -> Vec<(String, Option<[u8; 2]>)> {
    let mut found = Vec::new();
    harvest(body, prefix, &mut |h| {
        found.push((h.name.to_string(), h.kind))
    });
    found
}

/// A made-up binary body: structure bytes around NUL-ended strings.
fn binary_body() -> Vec<u8> {
    let mut body = vec![0u8, 0, 0, 0, 1, 2, 3, 0xFF];
    for part in [
        &b"Zq_Shed_07.#dr\0"[..],
        b"\x01\x02",
        b"zq_crane.#FT\0",
        b"zq:/props/zq_lamp_02.#td\0",
        b"\xFE",
        b"zq_plain_name\0",
        // No NUL ends it: chance bytes, not a string.
        b"zq_cut\x01",
        // A sentence is no name, but the resource it mentions is one.
        b"see zq_door.#dd here\0",
        // Not NUL-ended, and still a resource name.
        b"zq_loose.#bn\x02",
        b"ab\0",
        b"1234\0",
    ] {
        body.extend_from_slice(part);
    }
    body
}

#[test]
fn a_binary_body_gives_its_resource_names_and_its_nul_ended_plain_names() {
    let found = harvested(&binary_body(), HARVEST_PREFIX);
    assert_eq!(
        found,
        [
            ("Zq_Shed_07", Some(*b"dr")),
            ("zq_crane", Some(*b"ft")),
            ("props", None),
            ("zq_lamp_02", Some(*b"td")),
            ("zq_plain_name", None),
            ("zq_door", Some(*b"dd")),
            ("zq_loose", Some(*b"bn")),
        ]
        .map(|(name, kind)| (name.to_string(), kind))
    );
}

#[test]
fn a_32_bit_hash_two_names_share_names_neither_and_the_64_bit_word_tells_them_apart() {
    let mut vocabulary = Vocabulary::default();
    let mut first: HashMap<u32, String> = HashMap::new();
    // Among names of 32-bit hashes, two share one within some hundred thousand.
    let (a, b) = (0..2_000_000u32)
        .find_map(|k| {
            let name = format!("zq_name_{k}");
            vocabulary.add(&name, None);
            let hash = name_hash32(name.as_bytes());
            first
                .insert(hash, name.clone())
                .map(|earlier| (earlier, name))
        })
        .expect("two of two million names share a 32-bit hash");
    let hash = name_hash32(a.as_bytes());
    assert_eq!(hash, name_hash32(b.as_bytes()));
    assert_eq!(vocabulary.name32(hash), None);
    assert_eq!(vocabulary.confirmed(hash, 0), None);
    for name in [&a, &b] {
        let word = name_hash64(name.as_bytes());
        assert_eq!(vocabulary.confirmed(hash, word), Some(name.as_str()));
    }
    let counts = vocabulary.counts();
    assert_eq!(counts.shared32, 1);
    assert_eq!(counts.hashes32, counts.names - 1);
}
