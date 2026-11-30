//! `openrage-cli navmesh disable|delete` over a scanned or loose GTA VI cell: one polygon proper
//! cut off or deleted as the editor does it, the cell written as a loose resource that
//! `rpf scan-open` reads at offset 0, and each `--neighbour` body whose special links it renumbered
//! written beside it as `<offset>.rsc`.

use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::process::ExitCode;

use or_io::container::rpf::{
    navigation_cells, read_rpf9_body, write_rpf9_resource, Gta6Mount, GtaViKeys, Rpf9BodyKind,
    Rpf9Role, Rpf9Sections,
};
use or_io::gta6::headerless::{
    cut_edges, delete_polygon, deletion, disable_polygon, disabling, links_into, polygon_cut,
    read_navmesh, relinked, write_links, Border, NavMesh, NavRebuild, NOWHERE,
};

const USAGE: &str = "navmesh disable|delete <archive.rpf|file> <offset> <polygon> <out> \
                     [--neighbour <offset>]... [--limit <bytes>]";

pub(crate) fn run(verb: &str, args: &[String]) -> ExitCode {
    let (limit, neighbours, path, offset, polygon, out) = match parse(args) {
        Ok(parsed) => parsed,
        Err(why) => return super::usage_error(&why),
    };
    if super::navmesh_edit::same_file(&path, &out) {
        return super::usage_error(&format!(
            "the output is the input {path}: name another file"
        ));
    }
    // With no key the table is not read, and every neighbouring cell may hold a body.
    let keys = super::gta6_keys::load(None, None).ok();
    let edited = edit_body(
        verb,
        &path,
        offset,
        polygon,
        &neighbours,
        limit,
        keys.as_ref(),
    );
    let (saved, lines, beside) = match edited {
        Ok(edited) => edited,
        Err(why) => {
            eprintln!("Error: {path} at {offset:#X}: {why}");
            return ExitCode::FAILURE;
        }
    };
    let mut files = vec![(out.clone(), saved)];
    for (at, bytes) in beside {
        let to = Path::new(&out).with_file_name(format!("{at:#X}.rsc"));
        let to = to.to_string_lossy().into_owned();
        let same = super::navmesh_edit::same_file;
        if same(&path, &to) || same(&out, &to) {
            eprintln!(
                "Error: the neighbouring body at {at:#X} would be written over {to}: name another output"
            );
            return ExitCode::FAILURE;
        }
        files.push((to, bytes));
    }
    for line in lines {
        println!("{line}");
    }
    if let Err(why) = write_all(&files) {
        eprintln!("Error: {why}");
        return ExitCode::FAILURE;
    }
    for (to, bytes) in &files {
        println!("wrote {to} ({} bytes)", bytes.len());
    }
    println!("This checks the cells' bytes. It does not test that GTA VI loads them.");
    ExitCode::SUCCESS
}

/// Each of `files` written, every one first beside its place, so a write that fails changes none:
/// a cell renumbered alone names polygons its neighbours' links do not.
fn write_all(files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let part = |to: &str| format!("{to}.part");
    for (i, (to, bytes)) in files.iter().enumerate() {
        if let Err(e) = std::fs::write(part(to), bytes) {
            for (written, _) in &files[..i] {
                let _ = std::fs::remove_file(part(written));
            }
            return Err(format!("write {to}: {e}; no file was changed"));
        }
    }
    for (i, (to, _)) in files.iter().enumerate() {
        if let Err(e) = std::fs::rename(part(to), to) {
            let done: Vec<&str> = files[..i].iter().map(|(to, _)| to.as_str()).collect();
            return Err(format!(
                "write {to}: {e}; [{}] hold the edit, and the rest are left as .part files",
                done.join(", ")
            ));
        }
    }
    Ok(())
}

/// The cell written, what the edit did, and each neighbouring body it changed by its offset.
type Edited = (Vec<u8>, Vec<String>, Vec<(u64, Vec<u8>)>);

type Parsed = (u64, Vec<u64>, String, u64, u64, String);

/// The `--limit`, every `--neighbour` offset, the path, the offset, the polygon and the output.
fn parse(args: &[String]) -> Result<Parsed, String> {
    let (limit, mut rest) = super::rpf::split_limit(args)?;
    let mut neighbours = Vec::new();
    while let (Some(word), next) = super::rpf::split_value(&rest, "--neighbour")? {
        neighbours.push(super::rpf::parse_offset(&word)?);
        rest = next;
    }
    let [path, offset, polygon, out] = rest.as_slice() else {
        return Err(USAGE.to_string());
    };
    let at = super::rpf::parse_offset(offset)?;
    let Ok(number) = polygon.parse::<u64>() else {
        return Err(format!("'{polygon}' is not a polygon number"));
    };
    Ok((limit, neighbours, path.clone(), at, number, out.clone()))
}

/// The cell body at `offset` of the file at `path` and its sections.
fn cell_at(file: &File, offset: u64, limit: u64) -> Result<(Rpf9Sections, NavMesh), String> {
    let (find, bytes) = read_rpf9_body(file, offset, limit).map_err(|e| e.to_string())?;
    let role = match find.kind {
        Rpf9BodyKind::Zlib(run) => run.signature.and_then(|s| s.role()),
        _ => None,
    };
    if role != Some(Rpf9Role::NavMesh) {
        return Err(format!(
            "the body at {offset:#X} is no GTA VI navigation cell"
        ));
    }
    let sections = Rpf9Sections::of(&find, &bytes)
        .ok_or_else(|| format!("the body at {offset:#X} is not a resource"))?;
    let mesh = read_navmesh(&sections.virtual_section).map_err(|e| e.to_string())?;
    Ok((sections, mesh))
}

/// Indices as a person reads a list of them.
fn listed(items: impl IntoIterator<Item = impl ToString>) -> String {
    let items: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    items.join(", ")
}

/// The loose resource the edit makes of the cell at `offset`, read back, what it did, and each
/// neighbouring body whose special links it renumbered, as a loose resource.
fn edit_body(
    verb: &str,
    path: &str,
    offset: u64,
    polygon: u64,
    neighbours: &[u64],
    limit: u64,
    keys: Option<&GtaViKeys>,
) -> Result<Edited, String> {
    let file = File::open(path).map_err(|e| format!("open({path}): {e}"))?;
    let (mut sections, cell) = cell_at(&file, offset, limit)?;
    let polygon = usize::try_from(polygon).map_err(|_| format!("no polygon {polygon}"))?;
    let (mut near, mut stored) = (Vec::new(), Vec::new());
    for &at in neighbours {
        let (s, body) = cell_at(&file, at, limit).map_err(|e| format!("--neighbour: {e}"))?;
        if !across(&cell).any(|c| c == body.cell) {
            return Err(format!(
                "--neighbour {at:#X} is cell {}, which is not across a border or at a corner of cell {}",
                body.cell, cell.cell
            ));
        }
        near.push(body);
        stored.push((at, s));
    }
    let bodied = |missing: Vec<u32>| Ok::<_, String>(with_bodies(&file, missing, keys));
    let (mut lines, made) = match verb {
        "disable" => disable(&mut sections, &cell, polygon, &near, &bodied)?,
        _ => delete(&mut sections, &cell, polygon, &near, &bodied)?,
    };
    let saved = loose(&sections)?;
    let mut beside = Vec::new();
    if let Some(made) = made {
        for ((at, mut s), body) in stored.into_iter().zip(&near) {
            let renumbered = relinked(body, &cell, &made).map_err(|e| e.to_string())?;
            let Some(links) = renumbered else { continue };
            write_links(&mut s, links).map_err(|e| format!("--neighbour {at:#X}: {e}"))?;
            let said = format!(
                "special links of the neighbouring cell {} renumbered",
                body.cell
            );
            lines.push(said);
            beside.push((at, loose(&s)?));
        }
    }
    Ok((saved, lines, beside))
}

/// `s` as a loose resource, once it reads back as a cell.
fn loose(s: &Rpf9Sections) -> Result<Vec<u8>, String> {
    let saved = write_rpf9_resource(s).map_err(|e| e.to_string())?;
    let (find, bytes) = read_rpf9_body(Cursor::new(&saved), 0, u64::MAX)
        .map_err(|e| format!("the written resource does not read back: {e}"))?;
    let back = Rpf9Sections::of(&find, &bytes).ok_or("the written resource does not read back")?;
    read_navmesh(&back.virtual_section)
        .map_err(|e| format!("the written cell does not read back: {e}"))?;
    Ok(saved)
}

/// What an edit said, and the cell it made again where it removed a record.
type Said = (Vec<String>, Option<NavRebuild>);

/// Which of the cells it is given the input holds a body of.
type Bodied<'a> = &'a dyn Fn(Vec<u32>) -> Result<Vec<u32>, String>;

/// The cells of `missing` the table of the archive `file` may hold a navigation row of, ciphered
/// rows and nested archives among them, as no special link names a cell with no body; every one
/// where no key opens a table or `file` is no archive. A byte scan sees no ciphered body, so none
/// is made.
// A body only in a sized class-0x0B row would go uncounted: on the build every such row beside a
// navigation row is metadata, which an install-gated test below holds.
fn with_bodies(file: &File, missing: Vec<u32>, keys: Option<&GtaViKeys>) -> Vec<u32> {
    let mut f = file;
    let Some(keys) = keys.filter(|_| !missing.is_empty()) else {
        return missing;
    };
    let Ok(mount) = Gta6Mount::open_root(&mut f, keys) else {
        return missing;
    };
    held_of(&mut f, &mount, keys, missing)
}

/// The cells of `missing` the table `mount` holds a navigation row of; every one where a row's
/// cell does not read, as it may be any of them.
fn held_of<R: Read + Seek>(
    src: &mut R,
    mount: &Gta6Mount,
    keys: &GtaViKeys,
    missing: Vec<u32>,
) -> Vec<u32> {
    match navigation_cells(src, mount, keys) {
        Ok(cells) => missing.into_iter().filter(|c| cells.contains(c)).collect(),
        Err(e) => {
            tracing::warn!(
                "whether the archive holds the neighbouring cells {} is not known: {e}",
                listed(&missing)
            );
            missing
        }
    }
}

/// That the archive's table holds no navigation row of the cells `none`, where there are any.
fn bodiless_line(none: &[u32]) -> Option<String> {
    (!none.is_empty()).then(|| {
        format!(
            "the archive's table holds no navigation row of the neighbouring cells {}, so no special link of theirs ends in this cell",
            listed(none)
        )
    })
}

/// Polygon proper `polygon` cut off as the editor cuts it: every edge into or out of it that names a
/// polygon of this cell written as leading nowhere, and the side records naming it chained again.
fn disable(
    sections: &mut Rpf9Sections,
    cell: &NavMesh,
    polygon: usize,
    near: &[NavMesh],
    bodied: Bodied<'_>,
) -> Result<Said, String> {
    let cut = polygon_cut(cell, polygon).map_err(|e| e.to_string())?;
    let others: Vec<&NavMesh> = near.iter().collect();
    // A body of no cell has no side record to chain again.
    let made = (cell.cell != 0)
        .then(|| disabling(cell, polygon, &others))
        .transpose()
        .map_err(|e| e.to_string())?;
    let reaching = |m: &NavMesh| m.edges.iter().filter(|e| e.mesh == m.cell).count();
    // A side record that drops a corner moves the arrays after it.
    let rechained = made.filter(|m| m.mesh.indices.len() != cell.indices.len());
    let mut removed = None;
    // Whether the archive was found to hold no body of each cell not given.
    let mut bodiless = false;
    let cuts = if let Some(made) = rechained {
        let removes = made.records.len() < cell.polygons.len();
        if removes {
            let given: Vec<u32> = near.iter().map(|b| b.cell).collect();
            let missing: Vec<u32> = across(cell).filter(|c| !given.contains(c)).collect();
            let held = bodied(missing)?;
            if !held.is_empty() {
                return Err(format!(
                    "polygon {polygon} is not disabled while the bodies of the neighbouring cells {} are not given with --neighbour <offset>: a side record it empties goes, and their special links may number the records after it",
                    listed(&held)
                ));
            }
            bodiless = true;
        }
        disable_polygon(sections, polygon, &others).map_err(|e| e.to_string())?;
        let cuts = reaching(cell).saturating_sub(reaching(&made.mesh));
        removed = removes.then_some(made);
        cuts
    } else {
        let edges: Vec<usize> = (cut.edges.iter().copied())
            .filter(|&j| cell.edges.get(j).is_some_and(|e| e.mesh == cell.cell))
            .collect();
        cut_edges(&mut sections.virtual_section, &edges).map_err(|e| e.to_string())?;
        edges.len()
    };
    let mut lines = vec![match cuts {
        0 => format!("polygon {polygon} has no edge into or out of it left to cut"),
        n => format!("polygon {polygon} disabled: {n} edges now lead nowhere"),
    }];
    if !cut.links.is_empty() {
        lines.push(format!(
            "special links {} of this cell still end in it",
            listed(&cut.links)
        ));
    }
    for body in near {
        let links = links_into(body, cell.cell, polygon);
        if !links.is_empty() {
            lines.push(format!(
                "special links {} of the neighbouring cell {} still end in it",
                listed(&links),
                body.cell
            ));
        }
    }
    let read: Vec<u32> = near.iter().map(|b| b.cell).collect();
    let unread = across(cell).filter(|c| !read.contains(c));
    let unread: Vec<u32> = unread.collect();
    if bodiless {
        lines.extend(bodiless_line(&unread));
    } else if !unread.is_empty() {
        lines.push(format!(
            "the bodies of the neighbouring cells {} were not given with --neighbour, so whether their special links end in it is not known",
            listed(&unread)
        ));
    }
    Ok((lines, removed))
}

/// The cells across `cell`'s borders and at its corners; none for a body of no cell, which no other
/// body links into.
fn across(cell: &NavMesh) -> impl Iterator<Item = u32> {
    let cells = match cell.cell {
        0 => Vec::new(),
        c => Border::around(c),
    };
    cells.into_iter()
}

/// Polygon proper `polygon` deleted as the editor deletes it, once every cell across a border or at
/// a corner that the archive holds a body of is given, since their special links number this
/// cell's polygons.
fn delete(
    sections: &mut Rpf9Sections,
    cell: &NavMesh,
    polygon: usize,
    near: &[NavMesh],
    bodied: Bodied<'_>,
) -> Result<Said, String> {
    let given: Vec<u32> = near.iter().map(|b| b.cell).collect();
    let missing: Vec<u32> = across(cell).filter(|c| !given.contains(c)).collect();
    let held = bodied(missing.clone())?;
    if !held.is_empty() {
        return Err(format!(
            "polygon {polygon} is not deleted while the bodies of the neighbouring cells {} are not given with --neighbour <offset>: their special links may number this cell's polygons",
            listed(&held)
        ));
    }
    let all: Vec<u32> = across(cell).collect();
    for (i, l) in cell.special_links.iter().enumerate() {
        for mesh in [l.from_mesh, l.to_mesh] {
            if mesh != cell.cell && mesh != NOWHERE && !all.contains(&mesh) {
                return Err(format!(
                    "polygon {polygon} is not deleted: special link {i} ends in cell {mesh}, which is not across a border or at a corner of this one"
                ));
            }
        }
    }
    let others: Vec<&NavMesh> = near.iter().collect();
    let made = deletion(cell, polygon, &others).map_err(|e| e.to_string())?;
    let after = delete_polygon(sections, polygon, &others).map_err(|e| e.to_string())?;
    let mut lines = vec![format!(
        "polygon {polygon} deleted: {} polygons remain",
        after.polygons.len()
    )];
    let gone = (cell.special_links.len()).saturating_sub(after.special_links.len());
    if gone > 0 {
        lines.push(format!(
            "{gone} special links of this cell ended in a record that went, and were deleted"
        ));
    }
    lines.extend(bodiless_line(&missing));
    Ok((lines, Some(made)))
}

// Shared with the `rpf9` tests, which use parts of it this file does not.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::container::rpf::{navigation_cell, Rpf9Form, NAVIGATION_MESH};

    /// The cell's grid place, which the built cell states at 0xC8.
    const CELL: u32 = 256 + 512 * 256;

    #[test]
    fn a_neighbour_that_cannot_be_written_leaves_the_cell_unwritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let files = [
            (at("cell.rsc"), b"cell".to_vec()),
            (at("no such folder/0x10.rsc"), b"neighbour".to_vec()),
        ];
        let why = write_all(&files).expect_err("the neighbour's folder is missing");
        assert!(why.contains("no file was changed"), "{why}");
        let left: Vec<_> = std::fs::read_dir(dir.path()).expect("listed").collect();
        assert!(left.is_empty(), "{left:?}");
        let files = [(at("cell.rsc"), b"cell".to_vec())];
        write_all(&files).expect("written");
        assert_eq!(std::fs::read(at("cell.rsc")).expect("read"), b"cell");
    }

    fn put(v: &mut [u8], at: usize, bytes: &[u8]) {
        v[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn pointer(v: &mut [u8], at: usize, to: usize) {
        put(v, at, &(0x5000_0000 + to as u64).to_le_bytes());
    }

    /// The virtual section of a cell of one water triangle over 128 m, at grid place `cell`, whose
    /// first edge leads back into the triangle.
    fn cell_section(cell: u32) -> Vec<u8> {
        let mut v = vec![0u8; 0x360];
        // A split array at `at` of one chunk: header, chunk row, start, then the items.
        let list = |v: &mut Vec<u8>, at: usize, items: &[u8], stride: usize| {
            let count = (items.len() / stride) as u64;
            put(v, at + 8, &count.to_le_bytes());
            pointer(v, at + 0x10, at + 0x30);
            pointer(v, at + 0x18, at + 0x40);
            put(v, at + 0x20, &1u64.to_le_bytes());
            pointer(v, at + 0x30, at + 0x50);
            put(v, at + 0x38, &count.to_le_bytes());
            put(v, at + 0x50, items);
        };
        pointer(&mut v, 0x08, 0xF0);
        v[0xF8] = 1;
        put(&mut v, 0x10, &9u32.to_le_bytes());
        put(&mut v, 0x14, &0x0001_0015u32.to_le_bytes());
        for at in [0x20, 0x34, 0x48] {
            put(&mut v, at, &1.0f32.to_le_bytes());
        }
        let vertices: Vec<u8> = [0u16, 0, 0, 65535, 0, 0, 0, 65535, 0]
            .iter()
            .flat_map(|q| q.to_le_bytes())
            .collect();
        list(&mut v, 0x100, &vertices, 6);
        list(&mut v, 0x170, &[0, 0, 1, 0, 2, 0], 2);
        let edges = [[0xFF; 4], [0; 4], [0; 4]].repeat(3).concat();
        list(&mut v, 0x1D0, &edges, 12);
        let mut polygon = [0u8; 44];
        polygon[4] = 3;
        polygon[8] = 0x80;
        list(&mut v, 0x250, &polygon, 44);
        for (slot, at) in [
            (0x70, 0x100),
            (0x80, 0x170),
            (0x88, 0x1D0),
            (0x98, 0x250),
            (0xA0, 0x2D0),
        ] {
            pointer(&mut v, slot, at);
        }
        put(&mut v, 0x90, &3u32.to_le_bytes());
        for (at, x) in [(0x2E0, 128.0f32), (0x2E4, 128.0), (0x2E8, 4.0)] {
            put(&mut v, at, &x.to_le_bytes());
        }
        pointer(&mut v, 0x2D0 + 0x2C, 0x330);
        pointer(&mut v, 0x330 + 0x08, 0x350);
        v[0x330 + 0x18] = 1;
        for (at, word) in [
            (0xC0, 3),
            (0xC4, 1),
            (0xC8, cell),
            (0xCC, 6 * 3 + 14 * 3 + 44),
        ] {
            put(&mut v, at, &word.to_le_bytes());
        }
        // The adjacency list's items start 0x50 into its header at 0x1D0.
        put(&mut v, 0x220, &cell.to_le_bytes());
        put(&mut v, 0x224, &0u16.to_le_bytes());
        put(&mut v, 0x226, &0x1207u16.to_le_bytes());
        v
    }

    /// The cell at `cell` as a loose resource in `dir`.
    fn loose(dir: &std::path::Path, cell: u32) -> String {
        let sections = Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section: cell_section(cell),
            physical: Vec::new(),
        };
        let path = dir.join(format!("cell{cell}.rsc"));
        std::fs::write(&path, write_rpf9_resource(&sections).expect("written")).expect("saved");
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn a_deletion_without_every_neighbouring_cell_is_refused_naming_them() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let path = loose(dir.path(), CELL);
        let why = edit_body("delete", &path, 0, 0, &[], u64::MAX, None).expect_err("refused");
        let cells = [CELL + 1, CELL - 1, CELL + 512, CELL - 512].map(|c| c.to_string());
        let corners = [CELL + 513, CELL - 511, CELL + 511, CELL - 513].map(|c| c.to_string());
        let named = format!("{}, {}", cells.join(", "), corners.join(", "));
        assert!(why.contains(&named), "{why}");
    }

    #[test]
    fn a_neighbour_not_across_a_border_a_side_record_and_an_output_that_is_the_input_are_refused() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let path = loose(dir.path(), CELL);
        let why = edit_body("disable", &path, 0, 0, &[0], u64::MAX, None).expect_err("refused");
        assert!(why.contains("not across a border"), "{why}");
        let why = edit_body("disable", &path, 0, 1, &[], u64::MAX, None).expect_err("refused");
        assert!(why.contains("side record"), "{why}");
        let words = ["disable", path.as_str(), "0", "0", path.as_str()].map(String::from);
        assert_eq!(super::super::navmesh_edit::run(&words), ExitCode::from(2));
        let words = [path.as_str(), "0", "x", "out.rsc"].map(String::from);
        assert!(parse(&words)
            .expect_err("refused")
            .contains("polygon number"));
    }

    /// Navigation rows of the build, ciphered or not, each read as the cell they state.
    #[test]
    fn the_build_s_navigation_rows_each_state_a_cell() {
        const MOST: usize = 40;
        let set = ["OPENRAGE_GTA6_KEYS", "OPENRAGE_GTA6_EXE"].map(std::env::var_os);
        let build = std::env::var_os("OPENRAGE_GTA6_BUILD").map(std::path::PathBuf::from);
        let build = build.filter(|p| p.is_dir() && set.iter().all(Option::is_some));
        let keys = build
            .as_ref()
            .and_then(|_| crate::gta6_keys::load(None, None).ok());
        let (Some(build), Some(keys)) = (build, keys) else {
            or_test_support::skip_install(
                "gta6 navigation rows",
                "set OPENRAGE_GTA6_KEYS, OPENRAGE_GTA6_EXE and OPENRAGE_GTA6_BUILD",
            );
            return;
        };
        let listed = std::fs::read_dir(&build).expect("the build lists");
        let mut archives: Vec<_> = (listed.flatten().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "rpf"))
            .collect();
        archives.sort();
        let mut read = 0usize;
        for disk in archives {
            let mut file = File::open(&disk).expect("opened");
            let Ok(root) = Gta6Mount::open_root(&mut file, &keys) else {
                continue;
            };
            let mut stack = vec![(root, 0usize)];
            while let Some((mount, depth)) = stack.pop() {
                let extras = mount.archive.entry_extras();
                for (i, entry) in mount.archive.entries.iter().enumerate() {
                    if read == MOST {
                        return;
                    }
                    if mount
                        .entry_begins_archive(&mut file, entry)
                        .unwrap_or(false)
                    {
                        if depth < 3 {
                            if let Ok(child) = mount.open_nested(&mut file, entry, &keys) {
                                stack.push((child, depth + 1));
                            }
                        }
                        continue;
                    }
                    let row = extras.get(i).and_then(|x| x.nested);
                    if row.is_some_and(|r| r.resource_type == NAVIGATION_MESH) {
                        navigation_cell(&mut file, &mount, entry, &keys)
                            .unwrap_or_else(|e| panic!("{}: {e}", disk.display()));
                        read += 1;
                    }
                }
            }
        }
        if read == 0 {
            or_test_support::skip_install("gta6 navigation rows", "no navigation row was met");
        }
    }
}
