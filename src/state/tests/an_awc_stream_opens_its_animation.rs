//! A GTA VI animation resource an audio stream stores beside its audio opens in the app, as
//! `rpf scan-open` reads it.

/// A lone animation set named `dict_a` with no animation, stored whole in an RSC8 of version 65.
pub(in crate::state) fn stored_set() -> Vec<u8> {
    let mut root = vec![0u8; 0xC0];
    root[0x38..0x3E].copy_from_slice(b"dict_a");
    root[0x47] = 0x80 | 6;
    root[0x5F] = 1;
    root[0x68..0x6C].copy_from_slice(&or_io::gta6::hash::name_hash32(b"dict_a").to_le_bytes());
    root[0x08..0x10].copy_from_slice(&0x5000_00B0u64.to_le_bytes());
    root[0xB8] = 1;
    let mut stored = b"RSC8".to_vec();
    for word in [0x1F41u32, root.len() as u32 | 4, 1] {
        stored.extend(word.to_le_bytes());
    }
    stored.extend_from_slice(&root);
    stored
}

/// An `ADAT` container of one stream, id 0x123, whose one chunk is `animation`.
pub(in crate::state) fn adat(animation: &[u8]) -> Vec<u8> {
    let tables = 16 + 4 + 8;
    let mut bytes = b"ADAT".to_vec();
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(0xFF02u16.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.extend((tables as u32).to_le_bytes());
    bytes.extend((1u32 << 29 | 0x123).to_le_bytes());
    let entry = 0x5Cu64 << 56 | (animation.len() as u64) << 28 | tables as u64;
    bytes.extend(entry.to_le_bytes());
    bytes.extend_from_slice(animation);
    bytes
}
