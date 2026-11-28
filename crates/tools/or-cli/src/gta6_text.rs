//! `rpf scan-open` of a GTA VI text table and of audio game data: their structure and counts, and
//! with `--texts` a table's texts; `rpf scan-body --gxt2` and `--rewrite` of a text table; and
//! `gta6 text`: a search of every text table of an install, and one key of a table set, added or
//! removed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::{
    plan_patch, read_rpf9_body, write_planned_copy, write_rpf9_resource, BodyPatch, GtaViKeys,
    Rpf9ArchiveWriter, Rpf9BodyKind, Rpf9Content, Rpf9Form, Rpf9ScanFind, Rpf9Sections,
    Rpf9ZlibRun,
};
use or_io::gta5::text::Gxt2;
use or_io::gta5::File as _;
use or_io::gta6::audio_data::{AudioData, AudioFields};
use or_io::gta6::text::{key_of, read, Rewrite, Rewritten, TextItem, TextQuery, TextTable};
use or_io::gta6::text_language::{read_table, tables_of};

/// A text table's header, map, blocks, probe distances and text counts.
pub fn print_table(virtual_section: &[u8]) -> Result<(), String> {
    let (table, layout) = read(virtual_section).map_err(|e| e.to_string())?;
    let sets = (table.entries.iter())
        .filter(|e| matches!(e.item, TextItem::Variants(_)))
        .count();
    println!(
        "  text table    {}, {} bytes, {} virtual block(s)",
        if sets > 0 {
            "with grammatical variants"
        } else {
            "plain"
        },
        layout.length,
        layout.virtual_blocks
    );
    println!(
        "  header        0x4E u16 {}; root block {}",
        layout.word_4e, layout.root
    );
    println!(
        "  map           {} groups, {} entries",
        table.groups,
        table.entries.len()
    );
    for (i, b) in layout.blocks.iter().enumerate() {
        println!(
            "  block {:<2}      type {:08x} at {:#x} size {}",
            i + 1,
            b.kind,
            b.offset,
            b.size
        );
    }
    let mut probe = BTreeMap::new();
    for e in &table.entries {
        let home = (e.key >> 7) & (table.groups - 1);
        *probe
            .entry(e.group.wrapping_sub(home) & (table.groups - 1))
            .or_insert(0) += 1;
    }
    println!("  probe         group distance -> keys {probe:?}");
    let texts: Vec<usize> = table.texts().map(|(_, t)| t.len() + 1).collect();
    let chars = (layout.blocks.iter()).filter(|b| b.kind == 0x10).count();
    println!(
        "  texts         {} ({} of them variants, in {sets} variant entries) in {} bytes, {chars} block(s)",
        texts.len(),
        texts.len() + sets - table.entries.len(),
        texts.iter().sum::<usize>(),
    );
    let keys: Vec<String> = (table.entries.iter().take(8))
        .map(|e| format!("{:08x}", e.key))
        .collect();
    println!("  keys          first 8 in slot order: {}", keys.join(" "));
    Ok(())
}

/// Every text of the text table at `offset` of `path`, a line each: key, variant form, text.
pub fn print_texts(path: &str, offset: u64, limit: u64) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("open({path}): {e}"))?;
    let (find, bytes) = read_rpf9_body(&file, offset, limit).map_err(|e| e.to_string())?;
    let table = table_at(&find, &bytes)?;
    for e in &table.entries {
        match &e.item {
            TextItem::Text(t) => println!("{:#010X}      {}", e.key, t.escape_debug()),
            TextItem::Variants(v) => {
                for (i, form) in v.forms.iter().enumerate() {
                    println!("{:#010X} [{i}]  {}", e.key, form.text.escape_debug());
                }
            }
        }
    }
    Ok(())
}

/// A text table's plain texts as GTA V's text table with `gxt2`, else the table written again.
pub fn converted(find: &Rpf9ScanFind, bytes: &[u8], gxt2: bool) -> Result<Vec<u8>, String> {
    let (original, physical) = sections_at(find, bytes)?;
    let (table, _) = read(original).map_err(|e| e.to_string())?;
    if gxt2 {
        return to_gxt2(&table);
    }
    let (virtual_section, rebuilt) = written(&table, original)?;
    match rebuilt {
        None => println!(
            "  the table is written over the section it was read from, every block at its size, so the body keeps its length"
        ),
        Some(why) => println!("  {why}"),
    }
    let sections = Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section,
        physical: physical.to_vec(),
    };
    write_rpf9_resource(&sections).map_err(|e| e.to_string())
}

/// `table` over `original`, the section it was read from, at its length; else laid out again, and why.
fn written(table: &TextTable, original: &[u8]) -> Result<(Vec<u8>, Option<String>), String> {
    let rewritten = table.rewrite(original).map_err(|e| e.to_string())?;
    let said = (rewritten.how != Rewrite::Over).then(|| rewrite_said(&rewritten, original.len()));
    Ok((rewritten.section, said))
}

/// What writing a table again as `rewritten` did to its section of `len` bytes, in one sentence.
fn rewrite_said(rewritten: &Rewritten, len: usize) -> String {
    let why = &rewritten.why;
    match rewritten.how {
        Rewrite::Over => "the table is written over the section it was read from, every block at its size, so the body keeps its length".to_owned(),
        Rewrite::Within => format!(
            "the table is laid out again within the {len} bytes of its section ({why}), so its row keeps its size and a patched copy can take it where each changed chunk still fits"
        ),
        Rewrite::Grown => format!(
            "the table is laid out again at another length ({why}), so its row grows and an archive that takes it is rebuilt, which the game refuses because only its maker can sign the table"
        ),
    }
}

/// The most bytes a text table read for a verb inflates to.
const LIMIT: u64 = 256 << 20;

const USAGE: &str = "\
usage:
  openrage-cli gta6 text find <install-dir|archive.rpf> <words...> [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
      (every text table of every archive, nested ones included, read for the keys whose label or 0x hash is given or one of whose texts holds every word, case and accents ignored; each key with its text in every table that holds it, a line per language)
  openrage-cli gta6 text set <table> KEY TEXT --out <new> [--entry <path>] [--keys <snapshot>] [--exe <game.exe>] [--names <dir>]
  openrage-cli gta6 text add <table> KEY TEXT --out <new> [--entry <path>] [...]
  openrage-cli gta6 text remove <table> KEY --out <new> [--entry <path>] [...]
      (KEY is a label, hashed as the game hashes one, or 0x and its hash. <table> is a loose text table, written again as the new loose file --out. With --entry it is an archive and --entry the path of its text table row, as find prints it: --out is a patched copy where the table still fits its row's chunks, which no check read in the game's code rejects though no run of the game was made with one; else a rebuilt archive, which the game refuses because only its maker can sign the table. An added or removed key changes the table's blocks, so its row is laid out again)";

/// What a verb does to one key of a table.
enum Change {
    Set(String),
    Add(String),
    Remove,
}

/// `gta6 text`: find across an install, or set, add or remove one key of a table.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let Some((verb, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let mut options = Options::default();
    let mut words: Vec<&str> = Vec::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        let slot = match arg.as_str() {
            "--keys" => &mut options.keys,
            "--exe" => &mut options.exe,
            "--names" => &mut options.names,
            "--entry" => &mut options.entry,
            "--out" => &mut options.out,
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                words.push(other);
                continue;
            }
        };
        match it.next() {
            Some(value) => *slot = Some(PathBuf::from(value)),
            None => return usage(&format!("{arg} needs a value")),
        }
    }
    let done = match (verb.as_str(), words.as_slice()) {
        ("find", [root, query @ ..]) if !query.is_empty() => {
            find(Path::new(root), &query.join(" "), &options)
        }
        ("set", [table, key, text]) => edit(table, key, Change::Set((*text).to_owned()), &options),
        ("add", [table, key, text]) => edit(table, key, Change::Add((*text).to_owned()), &options),
        ("remove", [table, key]) => edit(table, key, Change::Remove, &options),
        _ => return usage(&format!("`gta6 text {verb}` takes other arguments")),
    };
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage(msg: &str) -> ExitCode {
    eprintln!("Error: {msg}");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

#[derive(Default)]
struct Options {
    keys: Option<PathBuf>,
    exe: Option<PathBuf>,
    names: Option<PathBuf>,
    entry: Option<PathBuf>,
    out: Option<PathBuf>,
}

impl Options {
    fn keys(&self) -> Result<GtaViKeys, String> {
        crate::gta6_keys::load(self.keys.as_deref(), self.exe.as_deref())
    }
}

/// A key's texts as a line shows them: its text, or its forms between bars.
fn shown(item: &TextItem) -> String {
    match item {
        TextItem::Text(t) => t.escape_debug().to_string(),
        TextItem::Variants(v) => (v.forms.iter())
            .map(|f| f.text.escape_debug().to_string())
            .collect::<Vec<_>>()
            .join(" | "),
    }
}

/// One table's text of a key found: the table's language, archive and path, and the text.
type Line = (String, PathBuf, String, String);

/// The keys `query` finds in every text table under `root`, each with a line per table holding it.
fn find(root: &Path, query: &str, options: &Options) -> Result<String, String> {
    let query = TextQuery::new(query);
    if query.is_empty() {
        return Err("give the words, the label or the hash to find".into());
    }
    let keys = options.keys()?;
    let resolver = crate::rpf9::load_resolver(options.names.as_deref());
    let archives = match root.is_file() {
        true => vec![root.to_path_buf()],
        false => or_title::install::gta6_files::list(root).archive_paths(),
    };
    let mut refused = 0;
    let mut listed = Vec::new();
    for path in archives {
        let Ok(mut file) = File::open(&path) else {
            refused += 1;
            continue;
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase());
        let root = stem.unwrap_or_default();
        match tables_of(&mut file, &keys, &resolver, &[], &root, &|| false) {
            Ok(found) => {
                refused += found.refused;
                listed.push((path, found.tables));
            }
            Err(_) => refused += 1,
        }
    }
    let tables: usize = listed.iter().map(|(_, t)| t.len()).sum();
    // The keys are found first, then each one's text is read from every table that holds it.
    let mut found: BTreeSet<u32> = BTreeSet::new();
    let mut lines: BTreeMap<u32, Vec<Line>> = BTreeMap::new();
    for pass in 0..2 {
        for (path, tables) in &listed {
            let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
            for table in tables {
                let Ok((text, _)) = read_table(&mut file, &keys, table, LIMIT) else {
                    refused += usize::from(pass == 0);
                    continue;
                };
                for e in &text.entries {
                    if pass == 0 && query.finds(e) {
                        found.insert(e.key);
                    } else if pass == 1 && found.contains(&e.key) {
                        let line = (
                            table.language.clone(),
                            path.clone(),
                            table.path.clone(),
                            shown(&e.item),
                        );
                        lines.entry(e.key).or_default().push(line);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for (key, mut held) in lines {
        held.sort();
        out.push(format!("{key:#010X}"));
        for (language, archive, path, text) in held {
            out.push(format!(
                "  {language}\t{}\t{path}\t{text}",
                archive.display()
            ));
        }
    }
    out.push(format!(
        "{} key(s) found in {tables} text table(s); {refused} table(s) or archive(s) could not be read",
        found.len()
    ));
    Ok(out.join("\n"))
}

/// `change` made to the key `label` of `table`.
fn changed(table: &mut TextTable, label: &str, change: Change) -> Result<(), String> {
    let key = key_of(label);
    match change {
        Change::Set(text) => table.set_text(key, &text).map_err(|e| e.to_string()),
        Change::Add(text) => (table.insert(key, TextItem::Text(text))).map_err(|e| e.to_string()),
        Change::Remove => match table.remove(key) {
            Some(_) => Ok(()),
            None => Err(format!("the table holds no key {key:#010X}")),
        },
    }
}

/// `change` made to a loose table, or with `--entry` to a table row of an archive, into `--out`.
fn edit(table: &str, label: &str, change: Change, options: &Options) -> Result<String, String> {
    let source = Path::new(table);
    let out = options
        .out
        .as_deref()
        .ok_or("--out names the new file to write")?;
    if crate::rpf9_write::same_file(source, out) || out.exists() {
        return Err(format!(
            "{}: --out must name a new file, and the source is never written",
            out.display()
        ));
    }
    match options.entry.as_deref() {
        None => edit_loose(source, label, change, out),
        Some(entry) => {
            let entry = entry.to_string_lossy().replace('\\', "/");
            edit_in_archive(source, &entry, label, change, out, options)
        }
    }
}

fn edit_loose(source: &Path, label: &str, change: Change, out: &Path) -> Result<String, String> {
    let bytes = std::fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let (find, body) = read_rpf9_body(Cursor::new(bytes), 0, LIMIT).map_err(|e| e.to_string())?;
    let sections = Rpf9Sections::of(&find, &body)
        .ok_or_else(|| format!("{}: holds no resource", source.display()))?;
    let (mut table, _) = read(&sections.virtual_section).map_err(|e| e.to_string())?;
    changed(&mut table, label, change)?;
    let rewritten = table
        .rewrite(&sections.virtual_section)
        .map_err(|e| e.to_string())?;
    let said = rewrite_said(&rewritten, sections.virtual_section.len());
    let loose = write_rpf9_resource(&Rpf9Sections {
        form: sections.form,
        virtual_section: rewritten.section,
        physical: sections.physical,
    })
    .map_err(|e| e.to_string())?;
    new_file(out, &loose)?;
    Ok(format!("{}: {said}", out.display()))
}

/// Write `bytes` to the new file `out`, never over one that exists.
fn new_file(out: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| format!("{}: {e}", out.display()))?;
    file.write_all(bytes)
        .map_err(|e| format!("{}: {e}", out.display()))
}

fn edit_in_archive(
    archive: &Path,
    entry: &str,
    label: &str,
    change: Change,
    out: &Path,
    options: &Options,
) -> Result<String, String> {
    let keys = options.keys()?;
    let resolver = crate::rpf9::load_resolver(options.names.as_deref());
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let listed =
        tables_of(&mut file, &keys, &resolver, &[], "", &|| false).map_err(|e| e.to_string())?;
    let wanted = entry.trim_matches('/');
    let Some(table) = (listed.tables.iter()).find(|t| t.path.eq_ignore_ascii_case(wanted)) else {
        return Err(format!(
            "no text table {entry} in {}, which holds {} text table(s): gta6 text find prints their paths",
            archive.display(),
            listed.tables.len()
        ));
    };
    let (mut text, section) =
        read_table(&mut file, &keys, table, LIMIT).map_err(|e| e.to_string())?;
    changed(&mut text, label, change)?;
    let rewritten = text.rewrite(&section).map_err(|e| e.to_string())?;
    let said = rewrite_said(&rewritten, section.len());
    let loose = write_rpf9_resource(&Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: rewritten.section,
        physical: Vec::new(),
    })
    .map_err(|e| e.to_string())?;
    // The row stores the inflated body: the sections end to end, as a read of the loose form gives.
    let (_, body) = read_rpf9_body(Cursor::new(&loose), 0, LIMIT).map_err(|e| e.to_string())?;
    let patch = BodyPatch {
        base: table.base,
        entry: table.entry,
        body,
    };
    match plan_patch(&mut file, &keys, &patch) {
        Ok(plan) => {
            drop(file);
            let report =
                write_planned_copy(archive, out, &keys, vec![plan]).map_err(|e| e.to_string())?;
            Ok(format!(
                "{said}. {}: a patched copy, {} chunk(s) changed, {} bytes written. {}",
                out.display(),
                report.chunks_changed,
                report.bytes_written,
                crate::rpf9::patch::PATCHED
            ))
        }
        Err(refusal) => {
            let mut writer = Rpf9ArchiveWriter::new();
            writer.replace_resource(&table.chain, loose, None);
            let plan = writer.plan(&mut file, &keys).map_err(|e| e.to_string())?;
            let created = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(out)
                .map_err(|e| format!("{}: {e}", out.display()))?;
            let mut sink = std::io::BufWriter::new(created);
            let written = (plan
                .write_to(&mut file, &mut sink)
                .map_err(|e| e.to_string()))
            .and_then(|_| sink.flush().map_err(|e| e.to_string()));
            drop(sink);
            if let Err(e) = written {
                let _ = std::fs::remove_file(out);
                return Err(format!("{}: {e}", out.display()));
            }
            Ok(format!(
                "{said}. The table does not fit its row in place ({refusal}), so {} is a rebuilt archive, which the game refuses because only its maker can sign the table.",
                out.display()
            ))
        }
    }
}

/// The virtual and the physical section of the text table `find` reads in `bytes`.
fn sections_at<'a>(find: &Rpf9ScanFind, bytes: &'a [u8]) -> Result<(&'a [u8], &'a [u8]), String> {
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        content: Rpf9Content::TextTable,
        resource: Some(resource),
        ..
    }) = find.kind
    else {
        return Err(format!("the body at {:#X} is no text table", find.offset));
    };
    Ok(resource.sections(bytes))
}

fn table_at(find: &Rpf9ScanFind, bytes: &[u8]) -> Result<TextTable, String> {
    let (table, _) = read(sections_at(find, bytes)?.0).map_err(|e| e.to_string())?;
    Ok(table)
}

/// The plain texts of `table` as GTA V's text table, which holds no grammatical variants.
fn to_gxt2(table: &TextTable) -> Result<Vec<u8>, String> {
    let mut gxt2 = Gxt2::new();
    let mut variants = 0;
    for e in &table.entries {
        match &e.item {
            TextItem::Text(t) => {
                gxt2.insert(e.key, t.clone());
            }
            TextItem::Variants(_) => variants += 1,
        }
    }
    if variants > 0 {
        return Err(format!(
            "GTA V's text table holds one text per key, and {variants} key(s) of this table hold grammatical variants"
        ));
    }
    gxt2.to_bytes().map_err(|e| e.to_string())
}

/// Audio game data's tables and its items' classes, laid out or not.
pub fn print_audio(body: &[u8]) -> Result<(), String> {
    let data = AudioData::read(body).map_err(|e| e.to_string())?;
    println!(
        "  audio data    schema {} ({}), a data block of {} bytes",
        data.schema,
        data.kind.label(),
        data.data.len()
    );
    println!(
        "  groups        {} groups of {} hashes",
        data.groups.len(),
        data.group_hashes.len()
    );
    println!(
        "  names         {} names in {} bytes, encrypted and not read",
        data.names, data.name_bytes
    );
    println!(
        "  index         {} items; a second index of {} rows",
        data.index.len(),
        data.index_y.len()
    );
    println!(
        "  fields        hash {}, wave {}, group {}, reference rows {}, reference fields {}",
        data.hash_fields.len(),
        data.wave_fields.len(),
        data.group_fields.len(),
        data.references.len(),
        data.reference_fields.len()
    );
    let mut classes: BTreeMap<Option<u8>, (usize, usize)> = BTreeMap::new();
    for item in data.items() {
        let row = classes.entry(item.class).or_default();
        row.0 += 1;
        row.1 += usize::from(item.fields != AudioFields::Opaque);
    }
    for (class, (items, laid_out)) in classes {
        let class = class.map_or("none".to_string(), |c| c.to_string());
        println!("  class {class:<4}    {items} items, {laid_out} laid out");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta6::text::{TextEntry, Variant, Variants};

    fn table(with_variants: bool) -> TextTable {
        let mut entries = vec![
            TextEntry {
                key: 0x0000_0101,
                group: 0,
                slot: 0,
                item: TextItem::Text("une ligne".into()),
            },
            TextEntry {
                key: 0x0000_0182,
                group: 1,
                slot: 0,
                item: TextItem::Text("another line".into()),
            },
        ];
        if with_variants {
            let form = |text: &str| Variant {
                text: text.into(),
                gender: 1,
                plurality: 2,
                case: 3,
                hash_34a643c5: [[4, 5]; 9],
            };
            entries.push(TextEntry {
                key: 0x0000_0183,
                group: 1,
                slot: 1,
                item: TextItem::Variants(Variants {
                    gender: 0,
                    plurality: 1,
                    hash_27d7357f: 2,
                    hash_e0237fcf: 0,
                    forms: vec![form("one form"), form("another form")],
                }),
            });
        }
        TextTable { groups: 2, entries }
    }

    /// What a read at offset 0 makes of `file`, a loose resource.
    fn read_loose(file: Vec<u8>) -> (Rpf9ScanFind, Vec<u8>) {
        read_rpf9_body(std::io::Cursor::new(file), 0, u64::MAX).expect("it reads")
    }

    /// `table` as the loose resource a text table saves as, read at offset 0.
    fn loose(table: &TextTable) -> (Rpf9ScanFind, Vec<u8>) {
        let sections = Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section: table.to_section().expect("written"),
            physical: Vec::new(),
        };
        read_loose(write_rpf9_resource(&sections).expect("a loose resource"))
    }

    fn texts(table: &TextTable) -> Vec<(u32, String)> {
        table.texts().map(|(k, t)| (k, t.to_string())).collect()
    }

    #[test]
    fn a_text_table_converts_to_gta_v_s_and_rewrites_as_a_table_that_reads_back() {
        let (find, bytes) = loose(&table(false));
        let gxt2 = converted(&find, &bytes, true).expect("converted");
        let gxt2 = Gxt2::from_bytes(&gxt2).expect("a GXT2");
        assert_eq!(gxt2.get(0x101), Some("une ligne"));
        assert_eq!(gxt2.get(0x182), Some("another line"));
        assert_eq!(gxt2.len(), 2);

        let (find, bytes) = loose(&table(true));
        let refused = converted(&find, &bytes, true).expect_err("refused");
        assert!(refused.contains("1 key(s)"), "{refused}");
        let (find, bytes) = read_loose(converted(&find, &bytes, false).expect("rewritten"));
        let again = table_at(&find, &bytes).expect("a text table");
        assert_eq!(texts(&again), texts(&table(true)));
        assert_eq!(again.entries[..2], table(true).entries[..2]);
    }

    #[test]
    fn a_same_length_edit_keeps_the_section_s_length_and_a_longer_one_is_laid_out_again() {
        let (find, bytes) = loose(&table(true));
        let original = sections_at(&find, &bytes).expect("a text table").0.to_vec();
        let (find, bytes) = read_loose(converted(&find, &bytes, false).expect("rewritten"));
        assert_eq!(
            sections_at(&find, &bytes).expect("a text table").0,
            original,
            "an unedited table is written back as it was"
        );

        let mut edited = table(true);
        edited.entries[1].item = TextItem::Text("anOther line".into());
        let (same, said) = written(&edited, &original).expect("written");
        assert_eq!(said, None);
        assert_eq!(same.len(), original.len());
        assert_eq!(texts(&read(&same).expect("it reads").0), texts(&edited));

        edited.entries[1].item = TextItem::Text("a line longer than the one it was".into());
        let (longer, said) = written(&edited, &original).expect("written");
        assert_ne!(longer.len(), original.len());
        let said = said.expect("it says why");
        assert!(said.contains("rebuilt"), "{said}");
        assert_eq!(texts(&read(&longer).expect("it reads").0), texts(&edited));
    }

    #[test]
    fn a_key_set_added_and_removed_in_a_loose_table_writes_new_files_that_read_back() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let first = dir.path().join("first.rsc");
        let sections = Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section: table(true).to_section().expect("written"),
            physical: Vec::new(),
        };
        let bytes = write_rpf9_resource(&sections).expect("a loose resource");
        std::fs::write(&first, &bytes).expect("written");
        let opened = |path: &Path| {
            let (find, bytes) = read_loose(std::fs::read(path).expect("it reads"));
            table_at(&find, &bytes).expect("a text table")
        };

        let set = dir.path().join("set.rsc");
        let said =
            edit_loose(&first, "0x00000101", Change::Set("une lignE".into()), &set).expect("set");
        assert!(said.contains("written over"), "{said}");
        let item = opened(&set).find(0x101).map(|e| e.item.clone());
        assert_eq!(item, Some(TextItem::Text("une lignE".into())));

        let added = dir.path().join("added.rsc");
        let said = edit_loose(
            &first,
            "MADE_UP_NEW_LABEL",
            Change::Add("a new line".into()),
            &added,
        )
        .expect("added");
        assert!(said.contains("laid out again"), "{said}");
        let key = key_of("made_up_new_label");
        assert!(opened(&added).find(key).is_some(), "the key added is found");

        let removed = dir.path().join("removed.rsc");
        edit_loose(&added, "made_up_new_label", Change::Remove, &removed).expect("removed");
        let back = opened(&removed);
        assert!(back.find(key).is_none());
        assert_eq!(texts(&back), texts(&table(true)));
        let refused = edit_loose(
            &first,
            "0x0BADF00D",
            Change::Remove,
            &dir.path().join("x.rsc"),
        );
        assert!(refused.expect_err("no such key").contains("0x0BADF00D"));
        assert_eq!(
            std::fs::read(&first).expect("it reads"),
            bytes,
            "the source is kept"
        );
    }

    /// A same-length edit of a text table of the build, written over its section, plans as a
    /// patched copy of its archive. Install-gated: `OPENRAGE_GTA6_KEYS` and `OPENRAGE_GTA6_BUILD`.
    #[test]
    fn a_same_length_edit_of_a_build_table_plans_as_a_patched_copy() {
        use std::fs::File;
        use std::io::{Cursor, Read, Seek, SeekFrom};
        use std::path::{Path, PathBuf};
        use std::time::{Duration, Instant};

        use or_io::container::rpf::gta6_chunk_table::entry_chunks;
        use or_io::container::rpf::{
            plan_patch, BodyPatch, Gta6Class, Gta6Entry, Gta6Mount, GtaViKeys, GTA6_SNAPSHOT_ENV,
        };

        const TEXT_TABLE: u32 = 0x6F;
        /// The zero slot a 20-byte row's body begins with.
        const SLOT: u64 = 16;
        const MOST_STORED: u64 = 64 << 10;
        const TRIES: usize = 4;
        const DEPTH: usize = 3;
        const DEADLINE: Duration = Duration::from_secs(120);

        struct Walk<'a> {
            file: File,
            keys: &'a GtaViKeys,
            refused: Vec<String>,
            patched: bool,
            started: Instant,
        }

        fn rpfs_under(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    rpfs_under(&path, out);
                } else if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("rpf"))
                {
                    out.push(path);
                }
            }
        }

        /// One plain text of `original`'s table changed by a letter, written over it and planned.
        fn tried(
            w: &mut Walk,
            mount: &Gta6Mount,
            e: &Gta6Entry,
            original: &[u8],
        ) -> Result<(), String> {
            let (mut table, _) = read(original).map_err(|e| format!("unread: {e}"))?;
            let letter = table
                .entries
                .iter_mut()
                .find_map(|entry| match &mut entry.item {
                    TextItem::Text(t) => {
                        Some((t.bytes().position(|b| b.is_ascii_alphabetic())?, t))
                    }
                    TextItem::Variants(_) => None,
                });
            let Some((at, text)) = letter else {
                return Err("no plain text holds a letter".into());
            };
            let swapped = if text.as_bytes()[at] == b'a' {
                "b"
            } else {
                "a"
            };
            text.replace_range(at..at + 1, swapped);
            let (section, rebuilt) =
                written(&table, original).map_err(|e| format!("unwritten: {e}"))?;
            if let Some(why) = rebuilt {
                return Err(format!("laid out again: {why}"));
            }
            let mut body = (mount.read_entry_decrypted(&mut w.file, e, w.keys))
                .map_err(|e| format!("the inflated body is unread: {e}"))?;
            if !body.starts_with(original) {
                return Err(
                    "laid out otherwise: the inflated body does not begin with its virtual section"
                        .into(),
                );
            }
            body[..section.len()].copy_from_slice(&section);
            let patch = BodyPatch {
                base: mount.base,
                entry: e.index,
                body,
            };
            plan_patch(&mut w.file, w.keys, &patch)
                .map(|_| ())
                .map_err(|why| why.to_string())
        }

        fn walk(w: &mut Walk, mount: &Gta6Mount, depth: usize) {
            let extras = mount.archive.entry_extras();
            for (e, extra) in mount.archive.entries.iter().zip(&extras) {
                if w.patched || w.refused.len() >= TRIES || w.started.elapsed() > DEADLINE {
                    return;
                }
                if e.kind() == Some(Gta6Class::NestedArchive) {
                    if depth < DEPTH {
                        if let Ok(child) = mount.open_nested(&mut w.file, e, w.keys) {
                            walk(w, &child, depth + 1);
                        }
                    }
                    continue;
                }
                let row = (extra.nested)
                    .filter(|r| r.resource_type == TEXT_TABLE && r.stored_size() <= MOST_STORED);
                let Some(row) = row else {
                    continue;
                };
                let Ok(Some(chunks)) = entry_chunks(&mount.archive, e.index as usize) else {
                    continue;
                };
                // A body whose content key the snapshot lacks is not tried.
                let stored = match (e.cipher, mount.absolute_start(e)) {
                    (Some(_), _) => mount
                        .read_entry_deciphered_stored(&mut w.file, e, w.keys)
                        .ok(),
                    (None, Some(start)) => {
                        let mut body = vec![0u8; row.stored_size().saturating_sub(SLOT) as usize];
                        let read = (w.file.seek(SeekFrom::Start(start + SLOT)))
                            .and_then(|_| w.file.read_exact(&mut body));
                        read.ok().map(|()| body)
                    }
                    (None, None) => None,
                };
                let Some(stored) = stored else {
                    continue;
                };
                let limit = chunks.iter().map(|c| u64::from(c.inflated)).sum();
                let sections = (read_rpf9_body(Cursor::new(&stored), 0, limit).ok())
                    .and_then(|(find, bytes)| Rpf9Sections::of(&find, &bytes));
                let Some(sections) = sections else {
                    continue;
                };
                match tried(w, mount, e, &sections.virtual_section) {
                    Ok(()) => w.patched = true,
                    Err(why) => w
                        .refused
                        .push(format!("entry {} at {:#x}: {why}", e.index, mount.base)),
                }
            }
        }

        let what = "a same-length text edit of a GTA VI build planned in place";
        let present = |var: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.exists())
        };
        let (Some(snapshot), Some(build)) =
            (present(GTA6_SNAPSHOT_ENV), present("OPENRAGE_GTA6_BUILD"))
        else {
            or_test_support::skip_install(
                what,
                format_args!("set {GTA6_SNAPSHOT_ENV} and OPENRAGE_GTA6_BUILD"),
            );
            return;
        };
        let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
        let mut archives = Vec::new();
        rpfs_under(&build, &mut archives);
        archives.sort();
        let started = Instant::now();
        let mut refused = Vec::new();
        let mut patched = false;
        for path in archives {
            if patched || refused.len() >= TRIES || started.elapsed() > DEADLINE {
                break;
            }
            let mut file = File::open(&path).expect("the archive opens");
            let Ok(root) = Gta6Mount::open_root(&mut file, &keys) else {
                continue;
            };
            let mut w = Walk {
                file,
                keys: &keys,
                refused: std::mem::take(&mut refused),
                patched,
                started,
            };
            walk(&mut w, &root, 0);
            (refused, patched) = (w.refused, w.patched);
        }
        if !patched && refused.is_empty() {
            or_test_support::skip_install(
                what,
                format_args!("no text table was met in its bounds"),
            );
            return;
        }
        assert!(
            !refused.iter().any(|why| why.contains("laid out")),
            "a same-length edit changed the table's layout: {refused:?}"
        );
        assert!(
            patched,
            "no same-length text edit planned as a patched copy: {refused:?}"
        );
    }
}
