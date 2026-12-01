use std::io::Write;

use super::*;

fn hash(s: &str) -> u32 {
    name_hash32(s.as_bytes())
}

fn name(s: &str) -> Vec<u8> {
    let mut out = vec![s.len() as u8 + 1];
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    out
}

fn le(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A stand-in for a DXIL container: the magic, and its total size at 24.
fn container(len: usize) -> Vec<u8> {
    let mut out: Vec<u8> = (0..len).map(|i| (i * 7) as u8).collect();
    out[..4].copy_from_slice(b"DXBC");
    out[24..28].copy_from_slice(&(len as u32).to_le_bytes());
    out
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).expect("deflated");
    e.finish().expect("deflated")
}

fn record(code: u8, slot: u16, members: u8, first: u16, size: u32, hash: u32) -> Vec<u8> {
    let mut r = vec![code, 0];
    r.extend_from_slice(&slot.to_le_bytes());
    r.extend_from_slice(&[members, 0]);
    r.extend_from_slice(&first.to_le_bytes());
    r.extend_from_slice(&le(&[0, size, hash, hash]));
    r
}

/// `record` naming itself by the string `offset` bytes after its start.
fn named(mut record: Vec<u8>, offset: usize) -> Vec<u8> {
    record[8..10].copy_from_slice(&(offset as u16).to_le_bytes());
    record
}

/// A constant whose record states `hash` at +0x10 and `key` at +0x14.
fn constant(code: u8, count: u16, offset: u16, hash: u32, key: u32) -> Vec<u8> {
    let mut r = vec![code, 0];
    r.extend_from_slice(&count.to_le_bytes());
    r.extend_from_slice(&offset.to_le_bytes());
    r.extend_from_slice(&[0; 10]);
    r.extend_from_slice(&le(&[hash, key]));
    r
}

/// The bound-name section of [`effect`]'s one pass: its texture, then its constant buffer.
fn bound_words() -> Vec<u32> {
    vec![1, hash("diffusetex"), 0, 0, 1, hash("locals")]
}

/// A variable table with its u32 size first.
fn table(
    resources: &[Vec<u8>],
    constants: &[Vec<u8>],
    annotations: &[(u32, u32)],
    pool: &[u8],
) -> Vec<u8> {
    let mut t = Vec::new();
    for n in [resources.len(), constants.len(), annotations.len(), 0] {
        t.extend_from_slice(&(n as u16).to_le_bytes());
    }
    resources
        .iter()
        .chain(constants)
        .for_each(|r| t.extend_from_slice(r));
    annotations
        .iter()
        .for_each(|(h, v)| t.extend_from_slice(&le(&[*h, *v])));
    t.extend_from_slice(pool);
    let size = t.len() as u16;
    t[6..8].copy_from_slice(&size.to_le_bytes());
    let mut out = le(&[t.len() as u32]);
    out.extend(t);
    out
}

/// A binding layout of `records` records with its u32 size first.
fn layout(id: u32, records: u8) -> Vec<u8> {
    let mut l = le(&[24 + 8 * u32::from(records)]);
    l.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
    l.extend_from_slice(&u16::from(records).to_le_bytes());
    l.extend_from_slice(&[0, records, 0, 0, 0, 0]);
    l.extend_from_slice(&le(&[id, 0]));
    for k in 0..u16::from(records) {
        l.extend_from_slice(&le(&[0xA000 + u32::from(k)]));
        l.extend_from_slice(&[1, 0]);
        l.extend_from_slice(&k.to_le_bytes());
    }
    l
}

fn program(name_: &str, key: u64, inflated: &[u8]) -> Vec<u8> {
    let stream = deflate(inflated);
    let size = 12 + stream.len() as u32;
    let mut p = name(name_);
    p.push(0x32);
    p.extend_from_slice(&le(&[size, FRAME, size, inflated.len() as u32]));
    p.extend_from_slice(&stream);
    let mut state = vec![0u8; PROGRAM_STATE];
    state[..8].copy_from_slice(&key.to_le_bytes());
    p.extend_from_slice(&state);
    p.extend_from_slice(&table(&[], &[], &[], &[]));
    p
}

const HEAD_ID: u32 = 0x0BAD_F00D;

fn effect() -> Vec<u8> {
    let mut e = name("fx");
    e.extend_from_slice(&le(&[0x111C]));
    for list in [&[0u32][..], &[0], &[], &[], &[], &[0]] {
        e.extend_from_slice(&le(&[list.len() as u32]));
        e.extend_from_slice(&le(list));
    }
    e.extend_from_slice(&[0; EFFECT_STATE]);
    e.extend_from_slice(&le(&[0, 0, 0, 0, 1]));
    // One technique named at 1 with one pass; the pass named at 6.
    e.extend_from_slice(&[1, 0, 0, 1]);
    let mut pass = vec![1, 1, 0, 0, 0, 1];
    pass.resize(PASS, 0xFF);
    pass[14..16].copy_from_slice(&6u16.to_le_bytes());
    e.extend_from_slice(&le(&[1]));
    e.extend_from_slice(&pass);
    let bound = bound_words();
    e.extend_from_slice(&le(&[bound.len() as u32]));
    e.extend_from_slice(&le(&bound));
    e.extend_from_slice(&le(&[LAYOUT_REFERENCE]));
    // A sampler, a texture and a constant buffer whose two members follow it; the second member
    // states another hash at +0x14 than at +0x10. The sampler names itself by the pool's first
    // string, past the five records from its own start.
    let resources = [
        named(record(0x23, 3, 0, 0, 0, hash("DiffuseSampler")), 5 * RECORD),
        record(0x02, 72, 0, 0, 0, hash("diffusetex")),
        record(CONSTANT_BUFFER, 1, 2, RECORD as u16, 0x40, hash("locals")),
    ];
    let constants = [
        constant(0x0C, 0, 0x30, hash("gloss"), hash("gloss")),
        constant(0x09, 0, 0x20, hash("shader_glowScale"), hash("GlowScale")),
    ];
    e.extend(table(&resources, &constants, &[], b"DiffuseSampler\0"));
    e.extend(table(&[], &[], &[(hash("UIName"), 7)], b"\0"));
    e.extend_from_slice(&le(&[0x0800_0002, LAYOUT_REFERENCE, HEAD_ID]));
    e.extend(layout(0x5150, 2));
    let names = b"\0Tech\0Pass\0";
    e.extend_from_slice(&le(&[names.len() as u32]));
    e.extend_from_slice(names);
    e
}

struct Built {
    bytes: Vec<u8>,
    effect_count: usize,
}

/// A container of three programs in banks 0, 1 and 5, `extra` more in bank 0, and one effect.
fn built(extra: usize) -> Built {
    let mut b = b"SGD5".to_vec();
    b.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
    b.extend_from_slice(&le(&[1]));
    b.extend(layout(HEAD_ID, 3));
    b.extend(table(
        &[record(0x02, 0, 0, 0, 0, hash("gbuffer"))],
        &[],
        &[],
        b"\0",
    ));
    for (bank, n) in [1 + extra, 1, 0, 0, 0, 1].into_iter().enumerate() {
        b.extend_from_slice(&le(&[n as u32]));
        for k in 0..n {
            let key = (bank * 100 + k) as u64;
            b.extend(program(
                &format!("P{bank}_{k}"),
                key,
                &container(300 + 50 * k),
            ));
        }
    }
    let effect_count = b.len();
    b.extend_from_slice(&le(&[1]));
    b.extend(effect());
    b.push(TRAILER);
    b.resize(b.len().next_multiple_of(TRAILER_PAGE), 0);
    Built {
        bytes: b,
        effect_count,
    }
}

#[test]
fn a_container_reads_its_head_banks_programs_and_effects() {
    let built = built(0);
    let f = Sgd5File::open(&built.bytes, Platform::XboxSeries).expect("read");
    assert_eq!(f.head_word, 0x0102_0304_0506_0708);
    assert_eq!(f.layouts.len(), 1);
    assert_eq!((f.layouts[0].id, f.layouts[0].bindings.len()), (HEAD_ID, 3));
    assert_eq!(f.globals.resources[0].name_hash, hash("gbuffer"));
    assert_eq!(
        f.bank_counts,
        [Some(1), Some(1), Some(0), Some(0), Some(0), Some(1)]
    );
    assert!(f.gaps.is_empty());
    let banks: Vec<_> = f
        .programs
        .iter()
        .map(|p| (p.bank, p.index, p.key))
        .collect();
    assert_eq!(
        banks,
        [
            (Some(0), Some(0), 0),
            (Some(1), Some(0), 100),
            (Some(5), Some(0), 500)
        ]
    );
    let p = f.program(1, 0).expect("bank 1's program");
    assert_eq!(p.name, "P1_0");
    assert_eq!(p.dxil(&built.bytes).expect("inflated"), container(300));

    assert_eq!(f.effect_count, Some(1));
    let e = &f.effects[0];
    assert_eq!((e.name.as_str(), e.word), ("fx", 0x111C));
    assert_eq!(e.programs[5], [0]);
    assert_eq!(
        e.techniques,
        [Sgd5Technique {
            name: "Tech".into(),
            flag: false,
            index: 0,
            passes: 1
        }]
    );
    assert_eq!(
        e.passes,
        [Sgd5Pass {
            name: "Pass".into(),
            programs: [1, 1, 0, 0, 0, 1]
        }]
    );
    assert_eq!(
        (e.layout_flag, e.layout_refs.as_slice(), e.layouts.len()),
        (8, &[HEAD_ID][..], 1)
    );
    let t = &e.parameters;
    assert_eq!(t.name_of(hash("diffusesampler")), Some("DiffuseSampler"));
    assert_eq!(t.name_of(hash("diffusetex")), None);
    assert_eq!(t.constants[0].cbuffer, Some(hash("locals")));
    assert_eq!(e.second.annotations, [(hash("UIName"), 7)]);
}

#[test]
fn every_cut_of_a_container_is_refused_and_none_panics() {
    let built = built(0);
    let trailer = built
        .bytes
        .iter()
        .rposition(|b| *b == TRAILER)
        .expect("a trailer");
    for len in 0..=trailer {
        assert!(
            Sgd5File::open(&built.bytes[..len], Platform::XboxSeries).is_err(),
            "cut at {len}"
        );
    }
    let mut huge = built.bytes.clone();
    let list = built.effect_count + 4 + name("fx").len() + 4;
    huge[list..list + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        Sgd5File::open(&huge, Platform::XboxSeries),
        Err(Sgd5Error::Invalid { .. })
    ));
    assert_eq!(
        Sgd5File::open(&built.bytes, Platform::Ps5),
        Err(Sgd5Error::PlatformNotMeasured {
            platform: Platform::Ps5,
        })
    );
}
