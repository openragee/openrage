//! A headerless row edited in a GTA VI tree plans as a patched copy where its body fits its chunks,
//! and the tree becomes the copy its Save as… wrote; hermetic, with one install-gated check.

use or_io::container::rpf::gta6_kinds::kind_label;
use or_io::container::rpf::{open_at, Gta6Class, GTA6_SNAPSHOT_ENV};
use or_io::gta6::text::{read as read_text, TextItem};

use super::*;

/// The span of a build's archive a text table's row ends within.
const SPAN: u64 = 64 << 20;

/// A text table's row of a build archive, nested at most three deep, whose body ends in the first
/// [`SPAN`] bytes of its file: the file, its body's offset and where its body ends.
fn text_table_row(build: &Path, keys: &GtaViKeys) -> Option<(PathBuf, u64, u64)> {
    let mut archives: Vec<PathBuf> = (std::fs::read_dir(build).into_iter().flatten())
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("rpf"))
        .collect();
    archives.sort();
    for path in archives {
        let Ok(mut file) = File::open(&path) else {
            continue;
        };
        let Ok(root) = Gta6Mount::open_root(&mut file, keys) else {
            continue;
        };
        let mut stack = vec![(root, 0)];
        while let Some((mount, depth)) = stack.pop() {
            for e in &mount.archive.entries {
                let Some(start) = mount.absolute_start(e).filter(|&s| s < SPAN) else {
                    continue;
                };
                if e.kind() == Some(Gta6Class::NestedArchive) {
                    let inner = (depth < 3).then(|| mount.open_nested(&mut file, e, keys));
                    if let Some(Ok(inner)) = inner {
                        stack.push((inner, depth + 1));
                    }
                    continue;
                }
                let extra = mount.archive.entry_extra(e.index as usize);
                let Some(row) = extra.and_then(|x| x.nested) else {
                    continue;
                };
                let (at, len) = row.ciphered_body_extent(start);
                if kind_label(None, Some(row.resource_type)) == "text table" && at + len <= SPAN {
                    return Some((path, at, at + len));
                }
            }
        }
    }
    None
}

/// The first text of a real text table holding a letter, that letter's case changed so the text
/// keeps its length, saved from the table's loose form as the tree saves a row: a patched copy that
/// reads back as the edit. Install-gated: it needs the key snapshot and the build, and copies the
/// first bytes of one archive, up to the row's end and at most 64 MiB.
#[test]
fn a_real_text_tables_first_text_changed_at_its_length_saves_as_a_patched_copy() {
    const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
    const WHAT: &str = "gta6 text table saved through the tree as a patched copy";
    let env = |var: &str| (std::env::var_os(var).map(PathBuf::from)).filter(|p| p.exists());
    let (Some(snapshot), Some(build)) = (env(GTA6_SNAPSHOT_ENV), env(BUILD_ENV)) else {
        let why = format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}");
        or_test_support::skip_install(WHAT, why);
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let Some((file, offset, end)) = text_table_row(&build, &keys) else {
        or_test_support::skip_install(WHAT, "no text table in the first 64 MiB of an archive");
        return;
    };
    let dir = tempfile::tempdir().expect("a scratch directory");
    let span = dir.path().join("span.rpf");
    let mut from = File::open(&file).expect("the archive opens");
    let mut to = File::create(&span).expect("the span is written");
    std::io::copy(&mut (&mut from).take(end), &mut to).expect("the span is copied");
    drop(to);

    let mut src = File::open(&span).expect("the span opens");
    let mut found = chains(&mut src, &BTreeSet::from([offset]), &keys).expect("the row is found");
    let at = found.remove(&offset).expect("the row");
    assert!(at.headerless, "a text table's row is a 20-byte one");
    let index = *at.chain.last().expect("an entry");
    let mount = Gta6Mount {
        base: at.base,
        archive: open_at(&mut src, at.base, &keys).expect("its archive opens"),
    };
    let e = &mount.archive.entries[index as usize];
    // The stored bytes past the slot, deciphered, read as the tree reads the row's loose form.
    let stored = match e.cipher {
        Some(_) => (mount.read_entry_deciphered_stored(&mut src, e, &keys)).expect("deciphered"),
        None => {
            let mut stored = vec![0u8; (end - offset) as usize];
            (src.seek(std::io::SeekFrom::Start(offset)))
                .and_then(|_| src.read_exact(&mut stored))
                .expect("the stored bytes");
            stored
        }
    };
    let (find, bytes) = read_rpf9_body(Cursor::new(&stored), 0, u64::MAX).expect("a resource");
    let sections = Rpf9Sections::of(&find, &bytes).expect("its sections");
    let (mut table, _) = read_text(&sections.virtual_section).expect("the text table reads");
    let text = (table.entries.iter_mut())
        .find_map(|entry| match &mut entry.item {
            TextItem::Text(text) if text.bytes().any(|b| b.is_ascii_alphabetic()) => Some(text),
            _ => None,
        })
        .expect("a text holding a letter");
    let letter = text
        .bytes()
        .position(|b| b.is_ascii_alphabetic())
        .expect("a letter");
    let mut changed = std::mem::take(text).into_bytes();
    // A letter's case is its 0x20 bit, so the text keeps its byte length.
    changed[letter] ^= 0x20;
    *text = String::from_utf8(changed).expect("an ASCII letter's case keeps UTF-8");
    let virtual_section = (table.to_section_over(&sections.virtual_section)).expect("rewritten");
    let edited = Rpf9Sections {
        virtual_section,
        ..sections.clone()
    };
    let loose = write_rpf9_resource(&edited).expect("a loose form");
    let row = Replaced {
        name: "text table".into(),
        at,
        body: loose.clone(),
    };
    let writer = Rpf9ArchiveWriter::new();
    let planned = plan_save(&span, &keys, &[row], Vec::new(), writer).expect("the save plans");
    assert_eq!(planned.writes(), Writes::Patched, "{:?}", planned.kept);
    let out = dir.path().join("copy.rpf");
    let saved = write_planned(&span, &out, &keys, &planned).expect("the copy is written");
    assert_eq!(saved, Saved::Patched);

    let mut copy = File::open(&out).expect("the copy opens");
    let reopened = Gta6Mount {
        base: mount.base,
        archive: open_at(&mut copy, mount.base, &keys).expect("its archive reopens"),
    };
    let e = &reopened.archive.entries[index as usize];
    let read = (reopened.read_entry_decrypted(&mut copy, e, &keys)).expect("the row reads");
    assert_eq!(Some(read), stored_body(&loose));
}

#[path = "gta6_app_saves_per_kind_tests.rs"]
pub(crate) mod saves_per_kind;
