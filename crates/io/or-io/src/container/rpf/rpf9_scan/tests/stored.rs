//! An archive whose header states a platform that stores bodies as they are: what a scan lists of
//! it, and that the same bytes under the other platform's letter go to the zlib strategy.

use super::*;
use crate::gta6::platform::PlatformFacts;
use crate::platform::Platform;

/// A head as `rpf9_head` writes it, with the letter and the header word of `platform`.
fn head_of(platform: Platform, entries: u32, seed: u32) -> Vec<u8> {
    let facts = PlatformFacts::of(platform).expect("a measured platform");
    let mut head = rpf9_head(entries, TABLE, seed);
    head[0x19] = facts.platform.extension_letter() as u8;
    head[0x2E] = facts.header_word;
    head
}

/// The archive `head` starts, which holds every rule of its platform, listed at the end of `l`.
fn archive(l: &mut Layout, head: &[u8]) {
    let find = Rpf9ScanFind {
        offset: l.at(),
        kind: Rpf9BodyKind::Archive(Rpf9Header::parse(head).expect("a head")),
        span: u64::from(TABLE),
        stored_len: None,
        inflated_len: None,
        container: None,
    };
    l.claim(find, head);
}

/// The row of a body stored as it is at `offset`, of `len` bytes where its bytes state them.
fn stored(
    offset: u64,
    content: Rpf9Content,
    signature: Option<Rpf9Signature>,
    len: Option<u64>,
) -> Rpf9ScanFind {
    let run = Rpf9ZlibRun {
        content,
        chunks: 0,
        stored_pieces: len.map_or(0, |len| len.div_ceil(PIECE) as u32),
        first_chunk_len: 0,
        first_chunk_inflated: 0,
        inflated: len.unwrap_or(0),
        signature,
        resource: None,
    };
    Rpf9ScanFind {
        offset,
        kind: Rpf9BodyKind::Zlib(run),
        span: len.map_or(16, |len| len.next_multiple_of(16)),
        stored_len: len,
        inflated_len: len,
        container: None,
    }
}

/// `body`, which states no end, at the end of `l`: its first slot listed and the rest unclaimed.
fn endless(l: &mut Layout, content: Rpf9Content, signature: Option<Rpf9Signature>, body: &[u8]) {
    l.claim(stored(l.at(), content, signature, None), &body[..16]);
    l.unclaimed(&body[16..]);
    l.pad();
}

#[test]
fn a_ps5_archive_lists_its_stored_bodies_and_the_same_bytes_under_the_xbox_letter_list_none() {
    let mut l = Layout::default();
    archive(&mut l, &head_of(Platform::Ps5, 6, 1));
    // Packed from the table's end: a document of two 64 KiB pieces that states its end.
    let document = pso(0x1_2345);
    let document_at = l.at();
    l.claim(
        stored(document_at, Rpf9Content::Pso, None, Some(0x1_2345)),
        &document,
    );
    let mut text = BOM.to_vec();
    text.extend(xml(0x321));
    endless(&mut l, Rpf9Content::Xml, None, &text);
    let mut rbf = noise(0x150, 3);
    rbf[..8].copy_from_slice(b"RBF0\xFB\xFF\x01\0");
    endless(&mut l, Rpf9Content::Rbf, None, &rbf);
    // A resource behind its zero slot, whose root the measured layouts place as a bound.
    l.unclaimed(&[0; 16]);
    let mut section = virtual_section(0x300, (1, 1));
    section[0x18..0x20].fill(0);
    let signature = Rpf9Signature::of(&section, section.len() as u64);
    assert_eq!(signature.and_then(|s| s.role()), Some(Rpf9Role::Bound));
    let section_at = l.at();
    endless(&mut l, Rpf9Content::ResourceShaped, signature, &section);
    // A nested archive of the same platform, and a document after its table.
    archive(&mut l, &head_of(Platform::Ps5, 2, 2));
    l.claim(
        stored(l.at(), Rpf9Content::Pso, None, Some(0x400)),
        &pso(0x400),
    );

    let finds = scan_all(&l.bytes).0;
    assert_eq!(finds, l.finds);
    assert_eq!(scan_in_slices(&l.bytes, 0x400).0, l.finds);
    let Rpf9BodyKind::Zlib(run) = finds[1].kind else {
        panic!("a document, not {:?}", finds[1].kind);
    };
    assert_eq!((run.chunks, run.stored_pieces), (0, 2));
    assert_eq!(Rpf9Family::of(&finds[4]), Rpf9Family::Collision);

    let read = |at| read_rpf9_body(Cursor::new(&l.bytes), at, u64::MAX);
    assert_eq!(
        read(document_at).expect("it states its end"),
        (finds[1], document)
    );
    assert!(matches!(
        read(section_at),
        Err(Rpf9ScanError::ResourceRefused { offset, .. }) if offset == section_at
    ));

    // The top header alone states the platform: under the Xbox's, no stored body is listed.
    let mut xbox = l.bytes.clone();
    xbox[..RPF9_HEADER_SIZE]
        .copy_from_slice(&head_of(Platform::XboxSeries, 6, 1)[..RPF9_HEADER_SIZE]);
    let finds = scan_all(&xbox).0;
    let archives = |finds: &[Rpf9ScanFind]| {
        (finds.iter())
            .filter(|f| matches!(f.kind, Rpf9BodyKind::Archive(_)))
            .count()
    };
    assert_eq!(archives(&finds), 2);
    assert!(!finds
        .iter()
        .any(|f| matches!(f.kind, Rpf9BodyKind::Zlib(_))));
}
