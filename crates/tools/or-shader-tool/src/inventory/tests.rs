use super::*;

fn dwords(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A container of `(tag, data)` parts, each padded to whole dwords.
fn container(parts: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let table_end = CONTAINER_HEADER + parts.len() * 4;
    let mut offsets = Vec::new();
    let mut body = Vec::new();
    for (tag, data) in parts {
        offsets.push((table_end + body.len()) as u32);
        body.extend_from_slice(*tag);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
    }
    let mut out = DXBC_MAGIC.to_vec();
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&[1, 0, 0, 0]);
    out.extend_from_slice(&((table_end + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
    for offset in offsets {
        out.extend_from_slice(&offset.to_le_bytes());
    }
    out.extend(body);
    out
}

/// The tokens of a `ps_5_0` that moves four dwords and returns.
const PS_5_0_MOV_RET: [u32; 8] = [0x0000_0050, 8, 0x0500_0036, 1, 2, 3, 4, 0x0100_003e];

fn scanned(name: &str, bytes: &[u8]) -> Inventory {
    let mut inventory = Inventory::default();
    inventory.scan(name, bytes);
    inventory
}

#[test]
fn an_instruction_that_overruns_or_has_no_length_marks_the_program_malformed() {
    let overrun = [0x0000_0050, 4, 0x0500_0036, 1];
    assert!(!walk_instructions(&dwords(&overrun)).1);
    let empty = [0x0000_0050, 3, 0x0000_0036];
    assert!(!walk_instructions(&dwords(&empty)).1);
    let short = [0x0000_0050, 9, 0x0100_003e];
    assert!(!walk_instructions(&dwords(&short)).1);
}

#[test]
fn a_dxbc_container_is_counted_by_stage_model_and_parts() {
    let bytes = container(&[
        (b"RDEF", vec![0; 8]),
        (b"ISGN", vec![0; 8]),
        (b"SHEX", dwords(&PS_5_0_MOV_RET)),
    ]);
    let inventory = scanned("a.fxc", &bytes);
    let profile = Profile {
        kind: Kind::Dxbc,
        stage: Some(0),
        model: Some((5, 0)),
    };
    let tally = &inventory.profiles[&profile];
    assert_eq!(inventory.shaders(), 1);
    assert_eq!((tally.shaders, tally.malformed), (1, 0));
    assert_eq!(tally.parts[b"RDEF"], 1);
    assert_eq!(tally.opcode_shaders[&0x36], 1);
    assert_eq!(inventory.sources[0].containers, 1);
}

#[test]
fn a_container_with_an_offset_outside_itself_is_refused() {
    let mut bytes = container(&[(b"SHEX", dwords(&PS_5_0_MOV_RET))]);
    bytes[CONTAINER_HEADER..CONTAINER_HEADER + 4].copy_from_slice(&0xffffu32.to_le_bytes());
    assert_eq!(scanned("x", &bytes).shaders(), 0);
}

#[test]
fn feature_names_sit_on_the_bits_the_flags_are_documented_at() {
    assert_eq!(1u64 << 14, 0x4000);
    assert_eq!(feature_name(14), "WaveOps");
    assert_eq!(1u64 << 15, 0x8000);
    assert_eq!(feature_name(15), "Int64Ops");
    assert_eq!(1u64 << 20, 0x10_0000);
    assert_eq!(feature_name(20), "Raytracing_Tier_1_1");
    assert_eq!(1u64 << 25, 0x200_0000);
    assert_eq!(feature_name(25), "ResourceDescriptorHeapIndexing");
    assert_eq!(feature_name(27), "bit_27");
    let bits: BTreeSet<u32> = FEATURES.iter().map(|(bit, _)| *bit).collect();
    assert_eq!(bits.len(), FEATURES.len());
}
