//! Every archive generation reads and writes through the same calls RPF7 does.
//!
//! A round trip passes when the reader and the writer are wrong the same way, so each version also
//! has a small archive assembled here byte by byte from its published layout: the reader must
//! open it, and the writer must produce it.

use or_io::container::{RpfArchive, RpfBuilder, RpfVersion};
use or_io::hash::string_hash;

const SECTOR: usize = 2048;

fn open(bytes: Vec<u8>) -> RpfArchive {
    RpfArchive::from_bytes(bytes).expect("opens")
}

fn index_of(archive: &RpfArchive, path: &str) -> u32 {
    archive.find(path).unwrap_or_else(|| {
        let paths: Vec<_> = archive.nodes.iter().map(|n| n.path()).collect();
        panic!("{path} is not in {paths:?}")
    })
}

/// A name as `version` keeps it, which is the text, a hash of it, or only the file's own name.
fn kept(version: RpfVersion, path: &str) -> String {
    match version {
        RpfVersion::Rpf3 => path
            .split('/')
            .map(|c| format!("hash_{:08X}", string_hash(c.as_bytes())))
            .collect::<Vec<_>>()
            .join("/"),
        RpfVersion::Img1 | RpfVersion::Img2 | RpfVersion::Img3 => {
            path.rsplit('/').next().unwrap_or(path).to_string()
        }
        _ => path.to_string(),
    }
}

fn payload(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_mul(seed)).collect()
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("data/levels/map.txt", b"the same words again ".repeat(300)),
        ("data/small.bin", b"tiny".to_vec()),
        ("audio/one.dat", payload(7, 5000)),
        ("zeta.cfg", payload(3, 70)),
    ]
}

fn build(version: RpfVersion, files: &[(&str, Vec<u8>)]) -> RpfBuilder {
    let mut builder = RpfBuilder::new(version);
    for (path, bytes) in files {
        builder
            .insert_with(path, bytes.clone(), true)
            .expect("adds");
    }
    builder
}

fn built(version: RpfVersion, files: &[(&str, Vec<u8>)]) -> RpfArchive {
    build(version, files).build().expect("saves and opens")
}

const SINGLE_FILE_VERSIONS: [RpfVersion; 9] = [
    RpfVersion::Rpf0,
    RpfVersion::Rpf2,
    RpfVersion::Rpf3,
    RpfVersion::Rpf4,
    RpfVersion::Rpf6,
    RpfVersion::Rpf7,
    RpfVersion::Rpf8,
    RpfVersion::Img2,
    RpfVersion::Img3,
];

#[test]
fn every_version_reads_back_the_files_it_was_given() {
    for version in SINGLE_FILE_VERSIONS {
        let given = files();
        let archive = built(version, &given);
        assert_eq!(archive.version, version, "{version}");
        assert_eq!(archive.file_count(), given.len(), "{version}");

        for (path, bytes) in &given {
            let index = index_of(&archive, &kept(version, path));
            let got = archive.read_entry(index).expect("extracts");
            // An image keeps sectors, not lengths: the file comes back with its padding.
            if matches!(version, RpfVersion::Img2) {
                assert_eq!(got.len(), bytes.len().next_multiple_of(SECTOR), "{version}");
                assert!(got[bytes.len()..].iter().all(|&b| b == 0), "{version}");
                assert_eq!(&got[..bytes.len()], bytes.as_slice(), "{version} {path}");
            } else {
                assert_eq!(&got, bytes, "{version} {path}");
            }
        }
    }
}

/// The smallest archive of each version, assembled by hand: one file, `hello`, stored.
fn by_hand(version: RpfVersion) -> (Vec<u8>, &'static str, usize) {
    let put32 = |b: &mut Vec<u8>, at: usize, words: &[u32], big: bool| {
        for (i, w) in words.iter().enumerate() {
            let bytes = if big {
                w.to_be_bytes()
            } else {
                w.to_le_bytes()
            };
            b[at + 4 * i..at + 4 * i + 4].copy_from_slice(&bytes);
        }
    };
    let magic = version.magic().expect("a magic");
    let mut b: Vec<u8>;
    match version {
        RpfVersion::Rpf0 => {
            b = vec![0; 0x840];
            put32(&mut b, 0, &[magic, 35, 2], false);
            put32(
                &mut b,
                0x800,
                &[0x8000_0000, 1, 1, 1, 1, 0x830, 5, 5],
                false,
            );
            b[0x820..0x823].copy_from_slice(b"\0a\0");
            b[0x830..0x835].copy_from_slice(b"hello");
            (b, "a", 5)
        }
        RpfVersion::Rpf2 | RpfVersion::Rpf3 | RpfVersion::Rpf4 => {
            let (root, file) = if version == RpfVersion::Rpf3 {
                (string_hash(b""), string_hash(b"a"))
            } else {
                (0, 1)
            };
            let (heap, shift, at) = match version {
                RpfVersion::Rpf3 => (0, 0, 0x900),
                RpfVersion::Rpf2 => (3, 0, 0x900),
                _ => (3, 3, 0x1000),
            };
            b = vec![0; at + if shift == 3 { 2048 } else { 256 }];
            put32(&mut b, 0, &[magic, 32 + heap, 2, 0, 0, 0], false);
            put32(&mut b, 0x800, &[root, 0, 0x8000_0001, 1], false);
            put32(&mut b, 0x810, &[file, 5, (at >> shift) as u32, 5], false);
            if heap != 0 {
                b[0x820..0x823].copy_from_slice(b"\0a\0");
            }
            b[at..at + 5].copy_from_slice(b"hello");
            (
                b,
                if version == RpfVersion::Rpf3 {
                    "hash"
                } else {
                    "a"
                },
                5,
            )
        }
        RpfVersion::Rpf6 => {
            b = vec![0; 0x1013];
            b[..4].copy_from_slice(b"RPF6");
            put32(&mut b, 4, &[2, 0x200, 0], true);
            put32(&mut b, 16, &[string_hash(b""), 0, 0x8000_0001, 1, 0], true);
            put32(&mut b, 36, &[string_hash(b"a"), 5, 0x800 >> 3, 0, 0], true);
            b[0x800..0x805].copy_from_slice(b"hello");
            put32(&mut b, 0x1000, &[0, 0, 1, 0], true);
            b[0x1010..0x1013].copy_from_slice(b"\0a\0");
            (b, "a", 5)
        }
        RpfVersion::Rpf8 => {
            b = vec![0; 0x14A];
            put32(&mut b, 0, &[magic, 1, 10], false);
            b[12..16].copy_from_slice(&[0xFF, 0, b'y', 0]);
            let hash = u64::from(string_hash(b"a.txt")) | 0xFF << 40 | 0xFF << 48;
            b[272..280].copy_from_slice(&hash.to_le_bytes());
            b[280..288].copy_from_slice(&(1u64 | 19 << 28).to_le_bytes());
            b[288..296].copy_from_slice(&5u64.to_le_bytes());
            b[0x130..0x135].copy_from_slice(b"hello");
            b[0x140..0x145].copy_from_slice(b"a.txt");
            (b, "a.txt", 5)
        }
        RpfVersion::Img2 => {
            b = vec![0; 2 * SECTOR];
            put32(&mut b, 0, &[magic, 1, 1], false);
            b[12..14].copy_from_slice(&1u16.to_le_bytes());
            b[16..21].copy_from_slice(b"a.txt");
            b[SECTOR..SECTOR + 5].copy_from_slice(b"hello");
            (b, "a.txt", SECTOR)
        }
        RpfVersion::Img3 => {
            b = vec![0; 2 * SECTOR];
            put32(&mut b, 0, &[magic, 3, 1, 22], false);
            b[16..18].copy_from_slice(&16u16.to_le_bytes());
            put32(&mut b, 0x14, &[5, 1, 1], false);
            b[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
            b[0x22..0x24].copy_from_slice(&((SECTOR - 5) as u16).to_le_bytes());
            b[0x24..0x2A].copy_from_slice(b"a.txt\0");
            b[SECTOR..SECTOR + 5].copy_from_slice(b"hello");
            (b, "a.txt", 5)
        }
        _ => unreachable!("{version} has its own test"),
    }
}

#[test]
fn an_archive_assembled_by_hand_opens_and_is_what_the_writer_writes() {
    for version in SINGLE_FILE_VERSIONS
        .into_iter()
        .filter(|v| *v != RpfVersion::Rpf7)
    {
        let (bytes, name, len) = by_hand(version);
        let archive = open(bytes.clone());
        assert_eq!(archive.version, version, "{version}");
        let file = archive
            .nodes
            .iter()
            .find(|n| !n.is_dir())
            .expect("one file");
        assert!(file.path().starts_with(name), "{version}: {}", file.path());
        let got = archive.read_entry(file.entry_index()).expect("extracts");
        assert_eq!(got.len(), len, "{version}");
        assert_eq!(&got[..5], b"hello", "{version}");

        let named = if matches!(
            version,
            RpfVersion::Rpf8 | RpfVersion::Img2 | RpfVersion::Img3
        ) {
            "a.txt"
        } else {
            "a"
        };
        assert_eq!(
            RpfBuilder::new(version)
                .insert_with(named, b"hello".to_vec(), false)
                .expect("adds")
                .to_bytes()
                .expect("saves"),
            bytes,
            "{version}: the writer is not the layout assembled by hand"
        );
    }
}

#[test]
fn a_table_that_asks_for_more_than_the_file_holds_is_refused_before_anything_is_allocated() {
    let heads: [(RpfVersion, Vec<(usize, u32)>); 5] = [
        (RpfVersion::Rpf0, vec![(4, u32::MAX), (8, u32::MAX)]),
        (RpfVersion::Rpf2, vec![(4, 100), (8, 2)]),
        (RpfVersion::Rpf6, vec![(4, u32::MAX)]),
        (RpfVersion::Rpf8, vec![(4, u32::MAX)]),
        (RpfVersion::Img2, vec![(4, u32::MAX)]),
    ];
    for (version, words) in heads {
        let mut bytes = vec![0u8; 64];
        bytes[..4].copy_from_slice(&version.magic().expect("magic").to_le_bytes());
        for (at, word) in words {
            let word = if version == RpfVersion::Rpf6 {
                word.to_be_bytes()
            } else {
                word.to_le_bytes()
            };
            bytes[at..at + 4].copy_from_slice(&word);
        }
        let outcome = RpfArchive::from_bytes(bytes);
        assert!(outcome.is_err(), "{version} opened a table it cannot hold");
    }
}

#[test]
fn a_directory_that_lists_itself_is_refused_in_a_classic_table() {
    let mut bytes = vec![0u8; 0x900];
    let put = |b: &mut Vec<u8>, at: usize, words: [u32; 4]| {
        for (i, w) in words.iter().enumerate() {
            b[at + 4 * i..at + 4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
    };
    put(
        &mut bytes,
        0,
        [RpfVersion::Rpf2.magic().expect("magic"), 33, 2, 0],
    );
    put(&mut bytes, 0x800, [0, 0, 0x8000_0001, 1]);
    put(&mut bytes, 0x810, [0, 0, 0x8000_0001, 1]);
    assert!(RpfArchive::from_bytes(bytes).is_err());
}
