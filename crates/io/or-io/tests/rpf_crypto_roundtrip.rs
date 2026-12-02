use std::sync::Arc;

use or_io::container::{
    Gta5Keys, Gta5RetailCryptoProvider, RpfArchive, RpfBuilder, RpfCryptoProvider, RpfEncryption,
};

fn synthetic_keys() -> Gta5Keys {
    let mut k = Gta5Keys::empty();
    k.aes_key = [0xA5u8; 32];
    for (i, b) in k.lut.iter_mut().enumerate() {
        *b = i as u8;
    }
    k.ng_keys = vec![[0u8; 0x110]; 101];
    k.ng_decrypt_tables = vec![[[0u32; 256]; 16]; 17];
    k.provenance = or_io::container::rpf::crypto::KeyProvenance::all_from_executable();
    k
}

#[test]
fn aes_archive_roundtrips_through_retail_provider() {
    let keys = Arc::new(synthetic_keys());
    let provider: Arc<dyn RpfCryptoProvider> =
        Arc::new(Gta5RetailCryptoProvider::new(Arc::clone(&keys)));

    let bytes = RpfBuilder::default()
        .encrypted(RpfEncryption::Aes, Arc::clone(&provider))
        .insert_with(
            "readme.txt",
            b"hello, retail RPF! ".repeat(64).to_vec(),
            true,
        )
        .unwrap()
        .insert_with(
            "data/inner.bin",
            b"binary-payload-x".repeat(32).to_vec(),
            true,
        )
        .unwrap()
        .to_bytes()
        .expect("save aes");

    // Header magic intact, encryption tag is the AES key id.
    assert_eq!(
        u32::from_le_bytes(bytes[..4].try_into().unwrap()),
        or_io::container::rpf::RPF7_MAGIC
    );
    assert_eq!(
        u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
        or_io::container::rpf::RPF_AES_MAGIC
    );

    let archive =
        RpfArchive::from_bytes_with(bytes.clone(), Some("synthetic.rpf"), Arc::clone(&provider))
            .expect("read with retail provider");
    assert_eq!(archive.file_count(), 2);

    let cases: &[(&str, &[u8])] = &[
        ("readme.txt", &b"hello, retail RPF! ".repeat(64)),
        ("data/inner.bin", &b"binary-payload-x".repeat(32)),
    ];
    for (path, expected) in cases {
        let bytes = archive.read(path).expect("extract");
        assert_eq!(
            bytes.as_slice(),
            *expected,
            "AES roundtrip mismatch for {}",
            path
        );
    }
}

// Body decryption picks an NG sub-key by hashing the **filename**; the full
// path (`data/action/branches.meta`) selects a different NG sub-key.
#[test]
fn nested_path_uses_filename_for_per_entry_crypto() {
    let keys = Arc::new(synthetic_keys());
    let payload = b"<?xml version=\"1.0\"?>".repeat(64);
    let provider: Arc<dyn RpfCryptoProvider> =
        Arc::new(Gta5RetailCryptoProvider::new(Arc::clone(&keys)));
    let bytes = RpfBuilder::default()
        .encrypted(RpfEncryption::Aes, Arc::clone(&provider))
        .insert_with("data/action/branches.meta", payload.clone(), true)
        .unwrap()
        .to_bytes()
        .expect("save");

    let archive =
        RpfArchive::from_bytes_with(bytes, Some("synthetic.rpf"), provider).expect("TOC parse");

    let entry_idx = archive
        .find("data/action/branches.meta")
        .expect("entry not found");

    // The bare name, not the path, is what NG key derivation hashes.
    assert_eq!(
        archive.entry_name(entry_idx).as_deref(),
        Some("branches.meta"),
        "entry_name must strip the parent path"
    );

    let extracted = archive
        .read_entry(entry_idx)
        .expect("extract nested-path entry");
    assert_eq!(extracted, payload, "round-trip body must match");
}
