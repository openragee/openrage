//! What the texture streamer finds of every geometry of a sample of a build's drawables, and a
//! geometry replaced by itself: each drawable's per-geometry table is layout version 3, its walk
//! through rows 1 to 3 places each geometry at its place among all geometries in level order, no
//! geometry's first row 4 element holds 0xFF at +0x0C, and `replace_geometry` of a geometry with
//! its own vertices and triangles writes the body it was, byte for byte, or refuses by name.
//!
//! Install-gated, game-derived and slow (it walks nested archives); it skips without:
//!   `OPENRAGE_GTA6_KEYS`   the `gtavi_magic.dat` key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf` and `pack/*/*.rpf`
//! It only reads the build.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_chunk_table::entry_chunks;
use or_io::container::rpf::{
    read_rpf9_body, Gta6Class, Gta6Mount, GtaViKeys, Rpf9Role, Rpf9Sections, GTA6_SNAPSHOT_ENV,
};
use or_io::gta6::headerless::{
    read_drawable, replace_geometry, streamed_geometry, GeometryAt, GeometryEdit,
};
use or_test_support::skip_install;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
/// The drawable resource type of a 20-byte row.
const DRAWABLE: u32 = 0x02;
/// The 16-byte zero slot a headerless body begins with.
const SLOT: u64 = 16;
/// A body larger than this is not sampled.
const CAP: u64 = 4 << 20;
const MAX_DEPTH: usize = 8;
/// One clear drawable in this many is read, until this many are.
const STRIDE: usize = 7;
const DRAWABLES: usize = 100;

#[derive(Default)]
struct Tally {
    seen: usize,
    drawables: usize,
    tabled: usize,
    geometries: usize,
    /// Geometries whose walk read, and those it placed elsewhere than their level order.
    placed: usize,
    misplaced: Vec<String>,
    old_layout: usize,
    unstreamed: Vec<String>,
    /// Self-replaces that wrote the body it was, ones that wrote another, and refusals by name.
    same: usize,
    changed: Vec<String>,
    refused: BTreeMap<String, usize>,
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

/// A message with its digits masked, so reasons that differ only by an offset tally together.
fn masked(message: impl std::fmt::Display) -> String {
    (message.to_string().chars())
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect()
}

fn tally(s: &Rpf9Sections, place: &str, t: &mut Tally) {
    let Ok(d) = read_drawable(&s.virtual_section, Some(s.physical.as_slice())) else {
        return;
    };
    t.drawables += 1;
    let mut order = 0;
    let mut tabled = false;
    for (level, models) in d.levels.iter().enumerate() {
        for (model, m) in models.iter().flatten().enumerate() {
            for (geometry, g) in m.geometries.iter().enumerate() {
                let at = GeometryAt {
                    level,
                    model,
                    geometry,
                };
                let here = format!("{place}, level {level} model {model} geometry {geometry}");
                let expected = order;
                order += 1;
                t.geometries += 1;
                match streamed_geometry(&s.virtual_section, Rpf9Role::Drawable, None, at) {
                    Ok(Some(streamed)) => {
                        tabled = true;
                        t.placed += 1;
                        t.old_layout += usize::from(streamed.version < 3);
                        if streamed.place != expected {
                            t.misplaced.push(here.clone());
                        }
                        if streamed.unstreamed {
                            t.unstreamed.push(here.clone());
                        }
                    }
                    Ok(None) => {}
                    Err(e) => t.misplaced.push(format!("{here}: {e}")),
                }
                let Ok(g) = g else {
                    continue;
                };
                let Ok(held) = g.positions.as_ref() else {
                    continue;
                };
                let edit = GeometryEdit {
                    positions: held.clone(),
                    triangles: g.triangles.clone(),
                    ..GeometryEdit::default()
                };
                let mut written = s.clone();
                match replace_geometry(&mut written, Rpf9Role::Drawable, None, at, &edit) {
                    Ok(_) if written == *s => t.same += 1,
                    Ok(_) => t.changed.push(here),
                    Err(e) => *t.refused.entry(masked(e)).or_default() += 1,
                }
            }
        }
    }
    t.tabled += usize::from(tabled);
}

fn visit(
    file: &mut File,
    keys: &GtaViKeys,
    (mount, label, depth): (&Gta6Mount, &str, usize),
    t: &mut Tally,
) {
    let extras = mount.archive.entry_extras();
    for (entry, extra) in mount.archive.entries.iter().zip(&extras) {
        if t.drawables >= DRAWABLES {
            return;
        }
        if entry.kind() == Some(Gta6Class::NestedArchive) {
            if depth < MAX_DEPTH {
                if let Ok(child) = mount.open_nested(&mut *file, entry, keys) {
                    visit(file, keys, (&child, label, depth + 1), t);
                }
            }
            continue;
        }
        let (None, Some(start), Some(row)) =
            (&entry.cipher, mount.absolute_start(entry), extra.nested)
        else {
            continue;
        };
        if row.resource_type != DRAWABLE
            || row.stored_size() > CAP
            || !matches!(
                entry_chunks(&mount.archive, entry.index as usize),
                Ok(Some(_))
            )
        {
            continue;
        }
        t.seen += 1;
        if !t.seen.is_multiple_of(STRIDE) {
            continue;
        }
        let sections = read_rpf9_body(&mut *file, start + SLOT, CAP)
            .ok()
            .and_then(|(find, bytes)| Rpf9Sections::of(&find, &bytes));
        if let Some(sections) = sections {
            let place = format!("{label}, entry {} at depth {depth}", entry.index);
            tally(&sections, &place, t);
        }
    }
}

#[test]
fn every_sampled_geometry_streams_at_its_place_and_a_self_replace_writes_the_same_body() {
    let what = "GTA VI geometries' per-geometry table places and self-replaces over a build";
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let archives = build_archives(&build);
    assert!(!archives.is_empty(), "the build root holds no archive");
    let mut t = Tally::default();
    for path in &archives {
        if t.drawables >= DRAWABLES {
            break;
        }
        let label = (path.file_name()).map_or_else(String::new, |n| n.to_string_lossy().into());
        let mut file = File::open(path).expect("open the archive");
        let mount = Gta6Mount::open_root(&mut file, &keys).expect("the archive opens");
        visit(&mut file, &keys, (&mount, &label, 0), &mut t);
    }
    println!(
        "{} drawables ({} with a table), {} geometries, {} placed; self-replace: {} the same, \
         {} another body, {} refused",
        t.drawables,
        t.tabled,
        t.geometries,
        t.placed,
        t.same,
        t.changed.len(),
        t.refused.values().sum::<usize>()
    );
    for (why, n) in &t.refused {
        println!("  refused {n} x {why}");
    }
    let first = |list: &[String]| list.iter().take(5).cloned().collect::<Vec<_>>();
    assert_eq!(
        t.drawables, DRAWABLES,
        "the sample reads {DRAWABLES} drawables"
    );
    assert!(t.placed > 0, "no sampled geometry has a per-geometry table");
    assert_eq!(t.old_layout, 0, "a table of a layout before version 3");
    assert!(
        t.misplaced.is_empty(),
        "elsewhere: {:?}",
        first(&t.misplaced)
    );
    assert!(
        t.unstreamed.is_empty(),
        "unstreamed: {:?}",
        first(&t.unstreamed)
    );
    assert!(t.changed.is_empty(), "rewritten: {:?}", first(&t.changed));
    assert!(t.same > 0, "no self-replace was written");
}
