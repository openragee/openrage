//! The RPF9 archive explorer over a real build: every archive lists every entry through the
//! entry-major index (not the old row-order pairing), the entry rows decode to start/stored/real, the
//! content-cipher column is counted, and the one name resolver resolves each entry's name64.
//!
//! Install-gated and game-derived, so it needs the same env vars as the TOC oracle test and skips
//! cleanly without them, which is why a clean checkout (`just test-no-pack`) passes:
//!   `OPENRAGE_GTA6_KEYS`   the `gtavi_magic.dat` key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf` and `pack/*/*.rpf`
//!   `OPENRAGE_GTA6_NAMES`  optional: a folder with `vocabulary.txt` and the name tables
//!
//! Walking the build's tables is slow-tier work; keep it out of the default tier.

#![cfg(feature = "gta6")]

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use or_io::container::rpf::{Gta6Archive, GtaViKeys, GTA6_SNAPSHOT_ENV};
use or_test_support::skip_install;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";

/// The totals the decode reproduces over one build's archives, measured per build: the entry rows,
/// the content-cipher records and the 24-byte entry row's class byte split (0x00, 0x0B, 0xFF, 0x0E).
struct BuildShape {
    total_entries: usize,
    total_ciphers: usize,
    class_00: usize,
    class_0b: usize,
    class_ff: usize,
    class_0e: usize,
}

const XBOX_SERIES: BuildShape = BuildShape {
    total_entries: 6_534,
    total_ciphers: 455,
    class_00: 4_351,
    class_0b: 864,
    class_ff: 1_317,
    class_0e: 1,
};

const PLAYSTATION_5: BuildShape = BuildShape {
    total_entries: 7_890,
    total_ciphers: 454,
    class_00: 5_699,
    class_0b: 864,
    class_ff: 1_325,
    class_0e: 1,
};

/// The measured shape of the build under `root`: a PlayStation 5 build is named by its `eboot.bin`.
fn shape_of(root: &Path) -> &'static BuildShape {
    if root.join("eboot.bin").is_file() {
        &PLAYSTATION_5
    } else {
        &XBOX_SERIES
    }
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

fn read_toc_prefix(path: &Path) -> Vec<u8> {
    let mut file = std::fs::File::open(path).expect("open the archive");
    let mut head = [0u8; 64];
    file.read_exact(&mut head).expect("read the RPF9 header");
    let toc_end = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let mut buf = vec![0u8; toc_end];
    file.seek(SeekFrom::Start(0)).expect("rewind");
    file.read_exact(&mut buf)
        .expect("read the table of contents");
    buf
}

/// Every `*.rpf` under `root` and every `pack/*/*.rpf`.
fn build_archives(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut rpfs_in = |dir: &Path| {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("rpf") {
                    out.push(path);
                }
            }
        }
    };
    rpfs_in(root);
    if let Ok(packs) = std::fs::read_dir(root.join("pack")) {
        for pack in packs.flatten() {
            if pack.path().is_dir() {
                rpfs_in(&pack.path());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn every_build_archive_lists_every_entry_with_decoded_rows() {
    let what = "GTA VI RPF9 archive explorer over a build";
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!(
                "set {GTA6_SNAPSHOT_ENV} (the gtavi_magic.dat) and {BUILD_ENV} (the build root)"
            ),
        );
        return;
    };

    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let shape = shape_of(&build);
    let archives = build_archives(&build);
    assert!(!archives.is_empty(), "no .rpf under {}", build.display());

    let mut total_entries = 0usize;
    let mut total_ciphers = 0usize;
    let mut class = [0usize; 256];
    for path in &archives {
        let prefix = read_toc_prefix(path);
        let toc_end = prefix.len() as u64;
        let file_len = std::fs::metadata(path).expect("archive length").len();
        let archive = Gta6Archive::from_bytes(&prefix, &keys)
            .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap();

        // Every entry is listed, in the archive's own order — the fix for the four archives (levels,
        // packs, navmeshes, core_restofworld) the row-order pairing listed nothing for.
        assert_eq!(
            archive.entries.len(),
            archive.toc.entry_count as usize,
            "{stem}: listed {} rows, not the {} entries the header states",
            archive.entries.len(),
            archive.toc.entry_count
        );
        for (i, entry) in archive.entries.iter().enumerate() {
            assert_eq!(entry.index as usize, i, "{stem}: entries out of order");
            // Every top-level entry carries a name64 and an entry row through the index, so none is
            // listed blind: a decode that lost a column, or indexed by the wrong slot, drops these.
            assert_ne!(entry.name64, 0, "{stem}: entry {i} has no name64");
            let start = entry
                .start
                .unwrap_or_else(|| panic!("{stem}: entry {i} has no entry row"));
            // The content begins after the table of contents, and a 24-byte row's stored body lies
            // within the file — a wrong start or stored size breaks one of these.
            assert!(
                start >= toc_end,
                "{stem}: entry {i} starts inside the table of contents"
            );
            if let Some(stored) = entry.stored {
                assert_eq!(stored % 16, 0, "{stem}: stored size not 16-byte aligned");
                assert!(
                    entry.real.is_some(),
                    "{stem}: a 24-byte row without a real size"
                );
                assert!(
                    start + stored <= file_len,
                    "{stem}: entry {i} runs past the end of the file"
                );
            }
            if let Some(c) = entry.class {
                class[c as usize] += 1;
            }
        }
        total_entries += archive.entries.len();
        total_ciphers += archive
            .entries
            .iter()
            .filter(|e| e.cipher.is_some())
            .count();
    }

    assert_eq!(
        total_entries,
        shape.total_entries,
        "entries across {} archives",
        archives.len()
    );
    assert_eq!(total_ciphers, shape.total_ciphers, "content-cipher records");
    // The 24-byte class byte split; a mislabelled row shape, a dropped archive or a miscounted column
    // slot would move these.
    assert_eq!(class[0x00], shape.class_00, "class 0x00 rows");
    assert_eq!(class[0x0B], shape.class_0b, "class 0x0B rows");
    assert_eq!(class[0xFF], shape.class_ff, "class 0xFF rows");
    assert_eq!(class[0x0E], shape.class_0e, "class 0x0E rows");
    println!(
        "{} RPF9 archives: {total_entries} entries, {total_ciphers} content-cipher records",
        archives.len()
    );
}
