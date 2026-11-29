//! Install-gated, read only: over the motion dictionaries of a sample of a build, every motion's
//! clip list at 0x60 holds the count its u16 at 0x68 states, its type at 0x58 is 0, 1 or 2, and its
//! word at 0x54 holds bit 2 clear, the bit the game sets at load; how many motions hold bit 0, the
//! loop, is counted.
//!   `OPENRAGE_GTA6_KEYS`   the `gtavi_magic.dat` key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf` and `pack/*/*.rpf`

use std::cell::Cell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_test_support::skip_install;

use super::*;
use crate::container::rpf::gta6_chunk_table::entry_chunks;
use crate::container::rpf::{
    read_rpf9_body, Gta6Class, Gta6Mount, GtaViKeys, Rpf9Form, Rpf9Sections, GTA6_SNAPSHOT_ENV,
};
use crate::decl::{Aligned, Image};

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
/// The row resource type the motion matcher store registers.
const MOTION_TYPE: u32 = 0x66;
/// The 16-byte zero slot a headerless body begins with.
const SLOT: u64 = 16;
const CAP: u64 = 4 << 20;
const MAX_DEPTH: usize = 8;
/// Motion dictionaries read from each archive of the build's root.
const PER_ARCHIVE: usize = 200;
/// The walk stops at this many seconds, whatever it has read.
const BUDGET: Duration = Duration::from_secs(180);
/// The bit the game sets in a motion's word at 0x54 as it places the motion.
const PLACED: u32 = 4;

#[derive(Default)]
struct Tally {
    dictionaries: usize,
    motions: usize,
    looped: usize,
    /// Every bit any motion's word at 0x54 holds.
    bits: u32,
    /// Bodies of rows of the motion type that did not read as a motion dictionary.
    unread: usize,
    misses: Vec<String>,
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// Every `*.rpf` directly under `root`, then every `pack/*/*.rpf`, sorted.
fn build_archives(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut rpfs_in = |dir: &Path| {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("rpf") {
                out.push(path);
            }
        }
    };
    rpfs_in(root);
    for pack in std::fs::read_dir(root.join("pack"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if pack.path().is_dir() {
            rpfs_in(&pack.path());
        }
    }
    out.sort();
    out
}

fn tally(sections: Rpf9Sections, at: &str, t: &mut Tally) {
    let bytes = &sections.virtual_section;
    let read = match sections.form {
        Rpf9Form::StoredRsc8 { .. } => read_stored(bytes),
        Rpf9Form::BlockMapped => read(bytes),
    };
    let resource = match read {
        Ok(r) if r.root == RootKind::MotionDictionary => r,
        _ => {
            t.unread += 1;
            return;
        }
    };
    let aligned = Aligned::from_bytes(bytes);
    let s = Section {
        image: Image::new(aligned.bytes(), bytes.len()),
        left: Cell::new(bytes.len().saturating_mul(2)),
    };
    let offsets = match s.motion_offsets() {
        Ok(o) if o.len() == resource.motions.len() => o,
        other => {
            t.misses.push(format!("{at}: motion offsets {other:?}"));
            return;
        }
    };
    t.dictionaries += 1;
    for (motion, at_motion) in resource.motions.iter().zip(offsets) {
        let word = |o: usize| s.u32("motion", at_motion + o);
        let words = (word(0x54), word(0x58), s.u16("motion", at_motion + 0x68));
        let (Ok(flags), Ok(kind), Ok(count)) = words else {
            t.misses
                .push(format!("{at} {}: its words do not read", motion.name));
            continue;
        };
        t.motions += 1;
        t.bits |= flags;
        t.looped += usize::from(flags & 1 == 1);
        if flags & PLACED != 0 || kind > 2 || usize::from(count) != motion.clips.len() {
            t.misses.push(format!(
                "{at} {}: word at 0x54 {flags:#X}, type {kind}, count {count} for {} clips",
                motion.name,
                motion.clips.len()
            ));
        }
        if motion.looped != (flags & 1 == 1) {
            t.misses.push(format!(
                "{at} {}: read looped {}",
                motion.name, motion.looped
            ));
        }
    }
}

fn visit(
    file: &mut File,
    keys: &GtaViKeys,
    mount: &Gta6Mount,
    (depth, until): (usize, Instant),
    t: &mut Tally,
) {
    let extras = mount.archive.entry_extras();
    for (entry, extra) in mount.archive.entries.iter().zip(&extras) {
        if t.dictionaries == PER_ARCHIVE || Instant::now() > until {
            return;
        }
        if entry.kind() == Some(Gta6Class::NestedArchive) {
            if depth < MAX_DEPTH {
                if let Ok(child) = mount.open_nested(&mut *file, entry, keys) {
                    visit(file, keys, &child, (depth + 1, until), t);
                }
            }
            continue;
        }
        let (None, Some(start), Some(row)) =
            (&entry.cipher, mount.absolute_start(entry), extra.nested)
        else {
            continue;
        };
        if row.resource_type != MOTION_TYPE
            || row.stored_size() > CAP
            || !matches!(
                entry_chunks(&mount.archive, entry.index as usize),
                Ok(Some(_))
            )
        {
            continue;
        }
        let sections = read_rpf9_body(&mut *file, start + SLOT, CAP)
            .ok()
            .and_then(|(find, bytes)| Rpf9Sections::of(&find, &bytes));
        if let Some(sections) = sections {
            tally(sections, &format!("entry {}", entry.index), t);
        }
    }
}

#[test]
fn the_motions_of_a_sample_of_the_build_state_their_loop_where_the_game_reads_it() {
    let what = "GTA VI motion loops over a sample of a build";
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let until = Instant::now() + BUDGET;
    let mut total = Tally::default();
    for path in build_archives(&build) {
        if Instant::now() > until {
            break;
        }
        let mut file = File::open(&path).expect("open the archive");
        let mount = Gta6Mount::open_root(&mut file, &keys).expect("the archive opens");
        let mut t = Tally::default();
        visit(&mut file, &keys, &mount, (0, until), &mut t);
        total.dictionaries += t.dictionaries;
        total.motions += t.motions;
        total.looped += t.looped;
        total.bits |= t.bits;
        total.unread += t.unread;
        total.misses.extend(t.misses);
    }
    let t = total;
    println!(
        "{} motion dictionaries, {} motions, {} looped, bits at 0x54 {:#X}, {} bodies of the type unread",
        t.dictionaries, t.motions, t.looped, t.bits, t.unread
    );
    assert!(
        t.misses.is_empty(),
        "{:?}",
        &t.misses[..t.misses.len().min(20)]
    );
    assert!(t.motions > 0, "the sample read no motion");
}
