//! `rpf9`: the GTA VI (RPF9) archive explorer, over the decrypted table of contents.
//!
//!   `rpf9 list <archive> [inner/path]`     one row per entry: index, name64, size, kind, name
//!   `rpf9 tree …`                          an alias of `list`, kept for the earlier name
//!   `rpf9 extract <archive> <dest> …`      write entry bodies to disk, inflated, at their exact extent
//!                                          (with `--decrypt`, a content-ciphered body is deciphered first);
//!                                          a nested archive is written as its row's extent;
//!                                          `--kind` keeps one kind, `--dry-run` writes nothing
//!   `rpf9 export <archive|install> --out …` every file written out as people open it, or as stored
//!   `rpf9 tree-install <build-root>`       every path of the install merged across its archives in
//!                                          mount order, each from the last archive that names it
//!   `rpf9 pack <archive>`                  every row of one archive, nested archives indented
//!   `rpf9 find <install-dir> …`            every entry of every archive, nested ones included, whose
//!                                          name, hash or kind matches
//!   `rpf9 catalogue archetypes|clips|peds <install-dir>`  every archetype of the map types, every clip of
//!                                          the clip dictionaries or every character of the ped
//!                                          catalogues, of an install, as tab-separated lines
//!   `rpf9 census <build-root>`             walk every archive and nested table, count them, and
//!                                          classify each flagged body by its inflated head
//!   `rpf9 patch|fits <archive> --entry …`  bodies changed chunk by chunk, the tables kept byte for
//!                                          byte; `fits` writes nothing
//!   `rpf9 verify-patch <source> <copy>`    whether a copy is a patched copy of its source
//!
//! With `--strings`, `list` and `extract` show the strings a PSO document carries, its enciphered runs
//! deciphered with the key snapshot. `--exe` names the game executable a masked snapshot opens with.
//!
//! An `inner/path` of slash-separated components navigates nested archives from the entry table:
//! `data.rpf common.rpf` lists the `common.rpf` held inside `data.rpf`, recursively. A component is
//! matched against an entry by its recovered name, its `0x…`/`hash_…` hash or its decimal index.
//!
//! Names are bundled and supplemented by an external names folder and the local vocabulary. The
//! key snapshot is read at runtime; without it the archive cannot be deciphered.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::gta6_kinds::entry_kinds;
use or_io::container::rpf::{Gta6Archive, Gta6Entry, Gta6Mount, GtaViKeys, NameResolver};
use or_io::meta::binary::pso::string_names;

#[path = "rpf9_catalogue.rs"]
mod catalogue;
#[path = "rpf9_export.rs"]
pub(crate) mod export;
#[path = "rpf9_find.rs"]
mod find;
#[path = "rpf9_import.rs"]
pub(crate) mod import;
#[path = "rpf9_install.rs"]
mod install;
#[path = "rpf9_patch.rs"]
pub(crate) mod patch;
#[path = "rpf9_verify.rs"]
mod verify;

pub(crate) fn run(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("list" | "tree") => list(&args[1..]),
        Some("extract") => extract(&args[1..]),
        Some("export") => export::run_cli(&args[1..]),
        Some("find") => find::run(&args[1..]),
        Some("catalogue") => catalogue::run(&args[1..]),
        Some("tree-install") => install::tree_install(&args[1..]),
        Some("pack") => install::pack(&args[1..]),
        Some("census") => census(&args[1..]),
        Some(verb @ ("copy" | "replace" | "remove" | "rename" | "defrag")) => {
            crate::rpf9_write::run(verb, &args[1..])
        }
        Some(verb @ ("add" | "build")) => crate::rpf9_write::run(verb, &args[1..]),
        Some(verb @ ("patch" | "fits")) => patch::run(verb, &args[1..]),
        Some("verify-patch") => verify::run(&args[1..]),
        Some("import") => import::run(&args[1..]),
        Some("diff") => crate::rpf9_diff::run(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

const USAGE: &str = "\
usage:
  openrage-cli rpf9 list <archive.rpf> [inner/path] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>] [--groups] [--nested] [--strings] [--json]
  openrage-cli rpf9 extract <archive.rpf> <dest-dir> [inner/path] [--entry <selector>] [--filter <substr>] [--kind <archive|resource|media|0xNN|kind label>] [--dry-run] [--decrypt] [--strings] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
  openrage-cli rpf9 export <archive.rpf|install-dir> --out <dir> [--kind <kind label|0xNN>]... [--under <path>] [--as native|open] [--dds] [--jobs <n>] [--memory <MiB>] [--overwrite] [--dry-run] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (every file under <dir> at its archive path, a file of no name as hash_<hex>.<kind>; with --as open, the default, a texture dictionary's textures as PNG (DDS with --dds), a drawable and each drawable of a dictionary as glTF with its embedded textures beside it, an audio container's streams as WAV, a text table as JSON and metadata as XML, anything else as the archive stores it; --jobs files are read side by side, never holding more than --memory MiB of bodies at once, by default a quarter of physical memory and at most 4096 MiB (1024 where it cannot be asked), a body larger than that read alone; a plain file no converter takes is written chunk by chunk; a file already there is skipped unless --overwrite; nothing is written into an archive)
  openrage-cli rpf9 import <archive.rpf|install-dir> --from <dir> --out <dir2> [--dry-run] [--skip-unfit] [--quiet] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (the way back from rpf9 export --as open: each row is exported again and compared with its files under <dir>, an unchanged row left as it is; a changed row's body is made again, a picture through the texture replace, a glTF through the geometry replace, a WAV through the audio replace, JSON through the text table writer, XML through the metadata import, any other file as its bytes; a file no row's export writes is named, left out and fails the run; then one patched copy per changed top archive is written under <dir2>, planned as rpf9 patch --from plans, a line per row saying whether it fits or by how many bytes it does not, only when every row fits or with --skip-unfit the rows that fit; --dry-run plans and writes nothing; nothing is written under the install)
  openrage-cli rpf9 tree-install <build-root> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (mount order: the archives at the build root by path, then the folders under pack/ by the type, order and minorOrder their setups state, a folder of no setup last, though where the game mounts one was not read; packs whose type, order and minorOrder tie mount in the order of the game's pack lists, every dlclist.xml an archive at the build root holds whose name is resolved, else by path; each pack mounts under its own device name, so a pack's path is listed as <deviceName>:/path and never replaces a base file of the same path here; whether the game uses the pack's copy instead is decided by its data files, which this does not read; a path two archives at one device name is listed once, from the later)
  openrage-cli rpf9 pack <archive.rpf> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
  openrage-cli rpf9 find <install-dir> [--name <substr>] [--hash <hex>] [--kind <archive|resource|media|0xNN|kind label>] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
  openrage-cli rpf9 catalogue <archetypes|clips|peds> <install-dir|archive.rpf> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (a header line, then one tab-separated line per archetype of every map types body, per clip of every clip dictionary, or per character set of every ped catalogue, with the kits it wears and the drawable each takes up its templates; only a clear headerless body is read, and the rest are counted)
  openrage-cli rpf9 census <build-root> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>] [--out <dir>] [--top-only]
  openrage-cli rpf9 verify-patch <source.rpf> <copy.rpf> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (whether the copy is a patched copy of the source: the same length, every header, table and names span of every archive byte-identical, every differing byte inside a row that reads through its table; exits 0 only for a patched copy)
  openrage-cli rpf9 diff <a.rpf> <b.rpf> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>] [--json]
  openrage-cli rpf9 diff --installed <install> [--keys <snapshot>] [--exe <game.exe>] [--names <dir>] [--archive NAME] [--rows] [<package folder>...]
      (--installed: for each archive a mod install changed, the rows whose inflated body differs from the original the installer kept, how many bytes differ, and the package that changed each, named from the package folders given; it only reads)
  openrage-cli rpf9 copy <archive.rpf> --out <new.rpf> [--keys <snapshot>]
  openrage-cli rpf9 replace <archive.rpf> [inner/path] --entry <selector> --with <file> --out <new.rpf> [--names <dir>] [--keys <snapshot>]
  openrage-cli rpf9 remove <archive.rpf> [inner/path] --entry <selector> --out <new.rpf> [--names <dir>] [--keys <snapshot>]
  openrage-cli rpf9 rename <archive.rpf> [inner/path] --entry <selector> --name <path> --out <new.rpf> [--names <dir>] [--keys <snapshot>]
  openrage-cli rpf9 defrag <archive.rpf> --out <new.rpf> [--keys <snapshot>]
  openrage-cli rpf9 add <archive.rpf> [inner/path] --name <path> --with <file> [--type <code>] --out <new.rpf> [--names <dir>] [--keys <snapshot>]
  openrage-cli rpf9 build <folder> --key-from <archive.rpf> --out <new.rpf> [--keys <snapshot>]
  openrage-cli rpf9 patch <archive.rpf> --entry <path> --with <file> [--entry <path> --with <file> ...] --out <new.rpf> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
  openrage-cli rpf9 fits <archive.rpf> --entry <path> --with <file> [--entry <path> --with <file> ...] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (patch changes bodies chunk by chunk into a new file whose tables stay byte-identical; fits says per chunk whether each would, and writes nothing)
      (patch and fits say on stderr how far they are, a line rewritten in place on a terminal and a line each tenth elsewhere; --quiet says nothing there; Ctrl-C stops between chunks and leaves no file)
  openrage-cli rpf9 patch <archive.rpf> --from <folder> --out <new.rpf> [--skip-unfit] [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
  openrage-cli rpf9 fits <archive.rpf> --from <folder> [--names <dir>] [--keys <snapshot>] [--exe <game.exe>]
      (--from: each file is the row of its path in the folder, a nested archive's rows in a folder of its path; rpf9 extract writes a nested archive as one file, taken only unchanged, so extract its rows with rpf9 extract <archive.rpf> <folder>/<inner/path> <inner/path> to edit them; a file naming no row is refused and nothing is written; the copy is written only when every row fits, or with --skip-unfit the rows that fit)";

fn usage(msg: &str) -> ExitCode {
    eprintln!("Error: {msg}");
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

// --- shared option parsing --------------------------------------------------

/// The options every verb shares: the names folder, the key snapshot override and the executable a
/// masked snapshot opens with.
#[derive(Default)]
struct Common {
    names_dir: Option<PathBuf>,
    keys_path: Option<PathBuf>,
    exe_path: Option<PathBuf>,
}

/// Consume a `--names`/`--keys`/`--exe` option from `arg`, reading its value from `it`; `Ok(true)`
/// when it was one of them, `Ok(false)` when `arg` is for the caller to handle, `Err` on a missing
/// value.
fn take_common<'a>(
    common: &mut Common,
    arg: &str,
    it: &mut impl Iterator<Item = &'a String>,
) -> Result<bool, ExitCode> {
    match arg {
        "--names" => match it.next() {
            Some(dir) => common.names_dir = Some(PathBuf::from(dir)),
            None => return Err(usage("--names needs a folder")),
        },
        "--keys" => match it.next() {
            Some(path) => common.keys_path = Some(PathBuf::from(path)),
            None => return Err(usage("--keys needs a snapshot file")),
        },
        "--exe" => match it.next() {
            Some(path) => common.exe_path = Some(PathBuf::from(path)),
            None => return Err(usage("--exe needs the GTA VI executable")),
        },
        _ => return Ok(false),
    }
    Ok(true)
}

/// The keys every GTA VI verb reads with, of either build: the one loader, in `gta6_keys`.
pub(crate) use crate::gta6_keys::load as load_keys;

/// Bundled names supplemented by `dir` or `OPENRAGE_GTA6_NAMES`, and the local vocabulary.
pub(crate) fn load_resolver(dir: Option<&Path>) -> NameResolver {
    crate::gta6_name_sources::load(dir)
}

// --- mounting and the inner path --------------------------------------------

/// Open the top-level archive at `path` and walk `inner` (slash-separated nested-archive selectors)
/// into it, returning the mount reached. Each run of components must name a nested archive, the
/// longest first, as a recovered name may hold slashes; the file stays open for later body reads.
fn mount_path(
    file: &mut File,
    inner: &[String],
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<Gta6Mount, String> {
    let mut mount = Gta6Mount::open_root(file, keys).map_err(|e| e.to_string())?;
    mount.archive.resolve_names(resolver);
    let mut at = 0;
    while at < inner.len() {
        let (entry, next) = ((at + 1..=inner.len()).rev())
            .find_map(|end| find_entry(&mount, &inner[at..end].join("/")).map(|e| (e, end)))
            .ok_or_else(|| format!("no entry {:?} in the archive", inner[at..].join("/")))?;
        let component = inner[at..next].join("/");
        at = next;
        if !mount
            .entry_begins_archive(file, &entry)
            .map_err(|e| e.to_string())?
        {
            return Err(format!("{component:?} is an entry, not a nested archive"));
        }
        mount = mount
            .open_nested(file, &entry, keys)
            .map_err(|e| e.to_string())?;
        mount.archive.resolve_names(resolver);
    }
    Ok(mount)
}

/// The entry of `mount` a path component or selector names: by recovered name, by `0x…`/`hash_…`
/// hash, or by decimal index. Names are matched first, so a real path wins over a numeric name.
fn find_entry(mount: &Gta6Mount, selector: &str) -> Option<Gta6Entry> {
    mount
        .archive
        .entries
        .iter()
        .find(|e| entry_matches(e, selector))
        .cloned()
}

/// Whether `entry` is named by `selector`: its recovered name, its `0x{hash}` or `hash_{hash}` form,
/// or its decimal index.
pub(crate) fn entry_matches(entry: &Gta6Entry, selector: &str) -> bool {
    if entry.name.as_deref() == Some(selector) {
        return true;
    }
    let hex = format!("{:016x}", entry.name64);
    if selector.eq_ignore_ascii_case(&format!("0x{hex}"))
        || selector.eq_ignore_ascii_case(&format!("hash_{hex}"))
    {
        return true;
    }
    selector.parse::<u32>().ok() == Some(entry.index)
}

// --- list -------------------------------------------------------------------

fn list(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let mut positionals: Vec<&str> = Vec::new();
    let (mut show_groups, mut nested, mut json) = (false, false, false);
    let mut strings = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--groups" => show_groups = true,
            "--nested" => nested = true,
            "--json" => json = true,
            "--strings" => strings = true,
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => positionals.push(other),
        }
    }
    let Some((&archive, inner)) = positionals.split_first() else {
        return usage("give an archive to list");
    };
    let inner: Vec<String> = inner.iter().flat_map(|p| split_inner(p)).collect();

    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());
    if resolver.is_empty() {
        eprintln!("(no recovered names found; entries show as their hash)");
    }
    if strings && !keys.has_content_keys() {
        eprintln!("(the key snapshot has no content keys; enciphered bodies show no strings)");
    }

    let show = Show {
        groups: show_groups,
        nested,
        json,
        strings,
    };
    match do_list(Path::new(archive), &inner, &keys, &resolver, &show) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What a listing shows beside the entry rows.
struct Show {
    groups: bool,
    nested: bool,
    json: bool,
    strings: bool,
}

fn do_list(
    path: &Path,
    inner: &[String],
    keys: &GtaViKeys,
    resolver: &NameResolver,
    show: &Show,
) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mount = mount_path(&mut file, inner, keys, resolver)?;
    let strings = if show.strings {
        mount_strings(&mount, &mut file, keys)
    } else {
        Strings::new()
    };

    if show.json {
        let mut value = entries_json(&mount.archive.entries);
        let kinds = entry_kinds(&mount.archive);
        for (row, kind) in value.as_array_mut().into_iter().flatten().zip(&kinds) {
            row["kind"] = serde_json::json!(kind);
        }
        if show.strings {
            add_strings_json(&mut value, &mount.archive.entries, &strings);
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    let label = display_path(path, inner);
    println!("{label}: {}", counts(&mount));
    print_listing(&mount.archive, show.groups, 1, &strings);

    if show.nested {
        // One level of nested archives, mounted from the table (no scan). Deeper nesting is reached
        // with a longer inner path.
        let children: Vec<Gta6Entry> = mount
            .archive
            .entries
            .iter()
            .filter(|e| mount.entry_begins_archive(&mut file, e).unwrap_or(false))
            .cloned()
            .collect();
        println!("  {} nested RPF9 archive(s):", children.len());
        for entry in &children {
            let mut child = mount
                .open_nested(&mut file, entry, keys)
                .map_err(|e| e.to_string())?;
            child.archive.resolve_names(resolver);
            let child_strings = if show.strings {
                mount_strings(&child, &mut file, keys)
            } else {
                Strings::new()
            };
            println!("  {}: {}", entry.display_name(), counts(&child));
            print_listing(&child.archive, show.groups, 2, &child_strings);
        }
    }
    Ok(())
}

/// The PSO strings of a mount's entries by entry index: the strings, or why they were refused.
type Strings = BTreeMap<u32, Result<Vec<String>, String>>;

/// Bodies larger than this are not read for their PSO strings.
const STRINGS_CAP: u64 = 32 << 20;

/// The strings every leaf entry of `mount` carries as a PSO document; an entry whose body does not
/// read (an enciphered body without content keys among them) or is not a PSO is left out.
fn mount_strings(mount: &Gta6Mount, file: &mut File, keys: &GtaViKeys) -> Strings {
    let mut out = Strings::new();
    for entry in &mount.archive.entries {
        if entry.real.or(entry.stored).is_some_and(|n| n > STRINGS_CAP)
            || mount
                .entry_begins_archive(&mut *file, entry)
                .unwrap_or(true)
        {
            continue;
        }
        let read = if entry.cipher.is_some() {
            mount.read_entry_decrypted(&mut *file, entry, keys)
        } else {
            mount.read_entry(&mut *file, entry)
        };
        let Ok(body) = read else { continue };
        match body_strings(&body, keys) {
            Ok(Some(strings)) => {
                out.insert(entry.index, Ok(strings));
            }
            Ok(None) => {}
            Err(e) => {
                out.insert(entry.index, Err(e));
            }
        }
    }
    out
}

/// The strings a PSO `body` carries, enciphered runs deciphered with `keys`; `None` for a body that is
/// not a PSO document or holds no string.
fn body_strings(body: &[u8], keys: &GtaViKeys) -> Result<Option<Vec<String>>, String> {
    if !body.starts_with(b"PSIN") {
        return Ok(None);
    }
    let strings = string_names::document_strings(body, Some(keys)).map_err(|e| e.to_string())?;
    Ok((!strings.is_empty()).then_some(strings))
}

/// Add each listed entry's strings (or the reason they were refused) to its JSON row.
fn add_strings_json(value: &mut serde_json::Value, entries: &[Gta6Entry], strings: &Strings) {
    let Some(rows) = value.as_array_mut() else {
        return;
    };
    for (row, entry) in rows.iter_mut().zip(entries) {
        let (key, item) = match strings.get(&entry.index) {
            Some(Ok(list)) => ("strings", serde_json::json!(list)),
            Some(Err(e)) => ("strings_refused", serde_json::json!(e)),
            None => continue,
        };
        if let Some(object) = row.as_object_mut() {
            object.insert(key.to_string(), item);
        }
    }
}

/// The entry-count line for a mount: how many entries the table lists and the index key.
fn counts(mount: &Gta6Mount) -> String {
    format!(
        "{} entries, index key {:#010X}",
        mount.archive.entries.len(),
        mount.archive.toc.key_id,
    )
}

fn display_path(path: &Path, inner: &[String]) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive");
    if inner.is_empty() {
        name.to_string()
    } else {
        format!("{name}/{}", inner.join("/"))
    }
}

fn print_listing(archive: &Gta6Archive, show_groups: bool, depth: usize, strings: &Strings) {
    let indent = "  ".repeat(depth);
    if show_groups {
        println!("{indent}groups:");
        for group in archive.groups() {
            println!(
                "{indent}  {:#018X}  count {:>6}  width {:>3}  {}  [{}, {})",
                group.name_hash,
                group.count,
                group.width,
                if group.external { "ext " } else { "main" },
                group.data.start,
                group.data.end,
            );
        }
        println!("{indent}entries:");
    }
    for (entry, kind) in archive.entries.iter().zip(entry_kinds(archive)) {
        let size = size_cell(entry.real);
        let cipher = if entry.cipher.is_some() {
            " [cipher]"
        } else {
            ""
        };
        println!(
            "{indent}  {:>6}  {:#018X}  {size}  {kind:<22}  {}{cipher}",
            entry.index,
            entry.name64,
            entry.display_name(),
        );
        match strings.get(&entry.index) {
            Some(Ok(list)) => {
                for text in list {
                    println!("{indent}          string  {text}");
                }
            }
            Some(Err(e)) => println!("{indent}          strings refused: {e}"),
            None => {}
        }
    }
}

/// A listing's size column: the real size, a row past 4 GiB included, or `-` where the row states none.
fn size_cell(real: Option<u64>) -> String {
    real.map_or_else(|| format!("{:>10}", "-"), |s| format!("{s:>10}"))
}

/// The JSON array for a listing: one object per entry with its name, hash, extent and cipher flag.
fn entries_json(entries: &[Gta6Entry]) -> serde_json::Value {
    serde_json::Value::Array(entries.iter().map(entry_json).collect())
}

fn entry_json(entry: &Gta6Entry) -> serde_json::Value {
    serde_json::json!({
        "index": entry.index,
        "name": entry.name,
        "hash": format!("{:#018x}", entry.name64),
        "name32": entry.name32.map(|h| format!("{h:#010x}")),
        "start": entry.start,
        "stored": entry.stored,
        "real": entry.real,
        "cipher": entry.cipher.is_some(),
    })
}

// --- extract ----------------------------------------------------------------

fn extract(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let mut positionals: Vec<&str> = Vec::new();
    let (mut entry_sel, mut filter): (Option<String>, Option<String>) = (None, None);
    let (mut decrypt, mut strings) = (false, false);
    let mut scope = Scope::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--strings" => strings = true,
            "--dry-run" => scope.dry_run = true,
            "--kind" => match it.next().map(|v| find::parse_kind(v)) {
                Some(Ok(kind)) => scope.kind = Some(kind),
                Some(Err(e)) => return usage(&e),
                None => return usage("--kind needs archive, a kind label or a class byte"),
            },
            "--entry" => match it.next() {
                Some(v) => entry_sel = Some(v.clone()),
                None => return usage("--entry needs a selector"),
            },
            "--filter" => match it.next() {
                Some(v) => filter = Some(v.clone()),
                None => return usage("--filter needs a substring"),
            },
            "--decrypt" => decrypt = true,
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => positionals.push(other),
        }
    }
    let [archive, dest, inner @ ..] = positionals.as_slice() else {
        return usage("give an archive and a destination directory");
    };
    let inner: Vec<String> = inner.iter().flat_map(|p| split_inner(p)).collect();

    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());

    let pick = Pick {
        entry: entry_sel.as_deref(),
        filter: filter.as_deref(),
        decrypt,
        strings,
    };
    match extract_entries(
        Path::new(archive),
        Path::new(dest),
        &inner,
        &pick,
        &scope,
        &keys,
        &resolver,
    ) {
        Ok(n) => {
            let entries = if n == 1 { "entry" } else { "entries" };
            match scope.dry_run {
                true => println!("Would extract {n} {entries} to {dest}; nothing was written"),
                false => println!("Extracted {n} {entries} to {dest}"),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Which entries an extract writes and how.
struct Pick<'a> {
    entry: Option<&'a str>,
    filter: Option<&'a str>,
    decrypt: bool,
    strings: bool,
}

/// What an extract keeps beyond [`Pick`], as GTA V's `rpf extract` takes it: only the entries of
/// one kind, as `rpf9 find --kind` names it, and with `dry_run`, nothing written.
#[derive(Default)]
struct Scope {
    kind: Option<find::Kind>,
    dry_run: bool,
}

/// [`extract_entries`] of every kind, written.
#[cfg(test)]
fn do_extract(
    path: &Path,
    dest: &Path,
    inner: &[String],
    pick: &Pick<'_>,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<usize, String> {
    extract_entries(path, dest, inner, pick, &Scope::default(), keys, resolver)
}

/// Write the entries `pick` and `scope` choose into `dest`; the count written, or with
/// `scope.dry_run` the count that would be, with no file or folder made.
fn extract_entries(
    path: &Path,
    dest: &Path,
    inner: &[String],
    pick: &Pick<'_>,
    scope: &Scope,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<usize, String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mount = mount_path(&mut file, inner, keys, resolver)?;

    let kinds = entry_kinds(&mount.archive);
    let mut of_kind = Vec::new();
    for (entry, label) in mount.archive.entries.iter().zip(&kinds) {
        let keep = scope.kind.is_none_or(|kind| {
            let is_archive = kind == find::Kind::Archive
                && mount
                    .entry_begins_archive(&mut file, entry)
                    .unwrap_or(false);
            let query = find::Query {
                kind: Some(kind),
                ..find::Query::default()
            };
            find::matches(&query, entry, label, is_archive)
        });
        if keep {
            of_kind.push(entry.clone());
        }
    }
    let chosen: Vec<Gta6Entry> = select_entries(&of_kind, pick.entry, pick.filter);
    if chosen.is_empty() {
        return Err("no entry matched".to_string());
    }
    if !scope.dry_run {
        std::fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }

    let mut written = 0usize;
    for entry in &chosen {
        let out = dest.join(safe_out_name(entry));
        if crate::rpf9_write::same_file(&out, path) {
            eprintln!(
                "  skipped {} (it would be written over the archive it is read from)",
                entry.display_name()
            );
            continue;
        }
        // A content-ciphered body is written only with `--decrypt`, deciphered and inflated; without
        // the flag it is skipped, as the clear reader would write ciphertext. A clear entry reads the
        // same either way.
        if entry.cipher.is_some() && !pick.decrypt {
            eprintln!(
                "  skipped {} (enciphered body; pass --decrypt to decipher it)",
                entry.display_name()
            );
            continue;
        }
        if scope.dry_run {
            written += 1;
            continue;
        }
        if entry.cipher.is_none()
            && mount
                .entry_begins_archive(&mut file, entry)
                .unwrap_or(false)
        {
            match write_nested(&mount, &mut file, entry, &out) {
                Ok(()) => written += 1,
                Err(e) => eprintln!("  skipped {} ({e})", entry.display_name()),
            }
            continue;
        }
        let read = if entry.cipher.is_some() {
            mount.read_entry_decrypted(&mut file, entry, keys)
        } else {
            mount.read_entry(&mut file, entry)
        };
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(e) => {
                eprintln!("  skipped {} ({e})", entry.display_name());
                continue;
            }
        };
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
        written += 1;
        if pick.strings {
            match body_strings(&bytes, keys) {
                Ok(Some(strings)) => {
                    let side = strings_file(&out);
                    std::fs::write(&side, strings.join("\n") + "\n")
                        .map_err(|e| format!("{}: {e}", side.display()))?;
                }
                Ok(None) => {}
                Err(e) => eprintln!("  strings of {} refused ({e})", entry.display_name()),
            }
        }
    }
    Ok(written)
}

/// Where an extracted body's PSO strings are written: beside it, `.strings.txt` appended.
fn strings_file(body: &Path) -> PathBuf {
    let mut name = body.as_os_str().to_owned();
    name.push(".strings.txt");
    PathBuf::from(name)
}

/// Write the nested archive `entry` holds to `out` as its row states it, `[start, start + stored)`:
/// its entries' starts are relative to its own header, so the file opens as an archive on its own.
fn write_nested(
    mount: &Gta6Mount,
    file: &mut File,
    entry: &Gta6Entry,
    out: &Path,
) -> Result<(), String> {
    let (Some(start), Some(stored)) = (mount.absolute_start(entry), entry.stored) else {
        return Err("a nested archive whose row states no stored size".to_string());
    };
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut sink = File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let copied = std::io::copy(&mut file.by_ref().take(stored), &mut sink)
        .map_err(|e| format!("{}: {e}", out.display()))?;
    if copied != stored {
        drop(sink);
        // A short copy is not the nested archive; leave no partial file behind.
        let _ = std::fs::remove_file(out);
        return Err(format!(
            "the archive ends {copied} bytes into the {stored}-byte nested archive"
        ));
    }
    Ok(())
}

/// The entries to extract: the one `--entry` names, those whose name holds `--filter`, or, with
/// neither, every entry.
fn select_entries(
    entries: &[Gta6Entry],
    entry_sel: Option<&str>,
    filter: Option<&str>,
) -> Vec<Gta6Entry> {
    entries
        .iter()
        .filter(|e| match (entry_sel, filter) {
            (Some(sel), _) => entry_matches(e, sel),
            (None, Some(sub)) => e.display_name().contains(sub),
            (None, None) => true,
        })
        .cloned()
        .collect()
}

/// A destination-relative path for `entry`, built from its display name so a game path cannot escape
/// the destination: back-slashes become slashes, and empty, `.` and `..` components are dropped.
fn safe_out_name(entry: &Gta6Entry) -> String {
    let name = entry.display_name().replace('\\', "/");
    let mut parts: Vec<&str> = name
        .split('/')
        .filter(|c| !c.is_empty() && *c != "." && *c != "..")
        .collect();
    // A name64-only fallback (`hash_…`) already has no separators; a wholly-stripped name (e.g. "..")
    // falls back to the hash so a file is still written.
    if parts.is_empty() {
        return format!("hash_{:016x}", entry.name64);
    }
    // Strip a Windows drive prefix such as "C:" that a stray name could carry.
    if let Some(first) = parts.first_mut() {
        if let Some((_, rest)) = first.split_once(':') {
            *first = rest;
        }
    }
    parts.retain(|c| !c.is_empty());
    if parts.is_empty() {
        return format!("hash_{:016x}", entry.name64);
    }
    // Map the characters Windows forbids in a path component to '_' in every component, so a ':' in a
    // later component cannot open an NTFS alternate data stream and a '?'/'*' cannot glob.
    parts
        .iter()
        .map(|c| sanitize_component(c))
        .collect::<Vec<_>>()
        .join("/")
}

/// A path component with the characters Windows forbids mapped to '_'; entry names are untrusted.
fn sanitize_component(component: &str) -> String {
    component
        .chars()
        .map(|c| {
            if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

// --- census -----------------------------------------------------------------

#[derive(Default)]
struct CensusCounts {
    entries: usize,
    nested: usize,
    leaf: usize,
    cipher: usize,
    resolved: usize,
    /// Nested tables that could not be probed or opened, or that exceeded the depth cap: a count the
    /// report shows rather than silently dropping from the totals.
    refused: usize,
    /// The inflated-head classes of the content-ciphered (type 17) entries this mount holds.
    heads: HeadCounts,
}

/// How many content-ciphered bodies inflate to each recognised head: a PSO (`PSIN`), an `RBF0`, a
/// text/XML body (a `<` or UTF-8-BOM start, or a plain-text list), a headerless resource (a leading
/// 8-byte zero slot then a pointer — the script programs), anything else, and the bodies that would
/// not decrypt.
#[derive(Default)]
struct HeadCounts {
    psin: usize,
    rbf0: usize,
    text: usize,
    headerless: usize,
    other: usize,
    unreadable: usize,
}

impl HeadCounts {
    fn add(&mut self, other: &HeadCounts) {
        self.psin += other.psin;
        self.rbf0 += other.rbf0;
        self.text += other.text;
        self.headerless += other.headerless;
        self.other += other.other;
        self.unreadable += other.unreadable;
    }

    /// Classify one inflated body by its head, bumping the matching class.
    fn classify(&mut self, body: &[u8]) {
        if body.starts_with(b"PSIN") {
            self.psin += 1;
        } else if body.starts_with(b"RBF0") {
            self.rbf0 += 1;
        } else if body.len() >= 8 && body[..8].iter().all(|&b| b == 0) {
            // A headerless resource (a script program) opens with an 8-byte zero slot, then a pointer.
            self.headerless += 1;
        } else if is_text_head(body) {
            self.text += 1;
        } else {
            self.other += 1;
        }
    }
}

/// Whether a body's head reads as text: a `<` start, a UTF-8 BOM, or a run of printable ASCII (a
/// plain-text list). A binary head (a script program's different leading bytes) is not text.
fn is_text_head(body: &[u8]) -> bool {
    if body.first() == Some(&b'<') || body.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return true;
    }
    let n = body.len().min(32);
    n > 0
        && body[..n]
            .iter()
            .all(|&c| matches!(c, b'\t' | b'\r' | b'\n') || (0x20..=0x7E).contains(&c))
}

/// A self-referential or cyclic mount would recurse forever; real nesting is shallow, so a depth past
/// this is counted as a refusal rather than followed.
const CENSUS_MAX_DEPTH: usize = 8;

fn census(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let mut root: Option<&str> = None;
    let mut out: Option<PathBuf> = None;
    let mut top_only = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--out" => match it.next() {
                Some(dir) => out = Some(PathBuf::from(dir)),
                None => return usage("--out needs a folder"),
            },
            "--top-only" => top_only = true,
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                if root.replace(other).is_some() {
                    return usage("give one build root");
                }
            }
        }
    }
    let Some(root) = root else {
        return usage("give a build root to census");
    };
    // The default output folder is the gitignored parity notes directory; the census never writes
    // into the tracked tree. The folder is created if absent.
    let out = out.unwrap_or_else(|| PathBuf::from("docs/extra/gta6/parity"));

    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());

    match do_census(Path::new(root), &out, top_only, &keys, &resolver) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn do_census(
    root: &Path,
    out: &Path,
    top_only: bool,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<String, String> {
    let archives = build_archives(root);
    if archives.is_empty() {
        return Err(format!("no .rpf under {}", root.display()));
    }

    let mut report = String::new();
    report.push_str("# RPF9 install census\n\n");
    report.push_str(
        "Counts only, from the decrypted entry tables; no name, path or listing is written.\n\n",
    );
    report.push_str("| archive | entries | nested | leaf | cipher | names | refused |\n");
    report.push_str("|---|--:|--:|--:|--:|--:|--:|\n");

    // Flagged bodies are decoded only when the snapshot carries content keys; without them every
    // flagged entry would otherwise be counted "would not decode" with no hint why.
    let decode = keys.has_content_keys();

    let mut total = CensusCounts::default();
    for path in &archives {
        let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut per = CensusCounts::default();
        match Gta6Mount::open_root(&mut file, keys) {
            Ok(mut mount) => {
                mount.archive.resolve_names(resolver);
                census_mount(
                    &mut file, &mount, top_only, decode, keys, resolver, 0, &mut per,
                );
            }
            Err(e) => {
                eprintln!("  {}: {e}", path.display());
                total.refused += 1;
                continue;
            }
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        report.push_str(&format!(
            "| {name} | {} | {} | {} | {} | {} | {} |\n",
            per.entries, per.nested, per.leaf, per.cipher, per.resolved, per.refused
        ));
        total.entries += per.entries;
        total.nested += per.nested;
        total.leaf += per.leaf;
        total.cipher += per.cipher;
        total.resolved += per.resolved;
        total.refused += per.refused;
        total.heads.add(&per.heads);
    }
    report.push_str(&format!(
        "| **total ({} top-level + nested)** | {} | {} | {} | {} | {} | {} |\n",
        archives.len(),
        total.entries,
        total.nested,
        total.leaf,
        total.cipher,
        total.resolved,
        total.refused,
    ));

    let h = &total.heads;
    let scope = if top_only {
        "top-level archives only"
    } else {
        "all archives, nested included"
    };
    report.push_str(&format!(
        "\n## Flagged (content-ciphered) bodies by inflated head ({scope})\n\n"
    ));
    if !decode {
        report.push_str(
            "_The key snapshot carries no content keys, so flagged bodies were not decoded._\n\n",
        );
    }
    report.push_str("| head | count |\n|---|--:|\n");
    report.push_str(&format!("| PSIN (PSO) | {} |\n", h.psin));
    report.push_str(&format!("| RBF0 | {} |\n", h.rbf0));
    report.push_str(&format!("| text / XML | {} |\n", h.text));
    report.push_str(&format!(
        "| headerless (script programs) | {} |\n",
        h.headerless
    ));
    report.push_str(&format!("| other | {} |\n", h.other));
    report.push_str(&format!("| would not decode | {} |\n", h.unreadable));

    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let file = out.join("rpf9-census.md");
    std::fs::write(&file, &report).map_err(|e| format!("{}: {e}", file.display()))?;

    Ok(format!(
        "{} top-level archives, {} nested, {} entries ({} cipher, {} named, {} refused); flagged \
         heads PSIN {} RBF0 {} text {} headerless {} other {} unreadable {}; wrote {}",
        archives.len(),
        total.nested,
        total.entries,
        total.cipher,
        total.resolved,
        total.refused,
        h.psin,
        h.rbf0,
        h.text,
        h.headerless,
        h.other,
        h.unreadable,
        file.display(),
    ))
}

/// Count one mount's entries and, unless `top_only`, recurse into every nested archive it holds. A
/// nested table that cannot be probed or opened, or that would nest past [`CENSUS_MAX_DEPTH`], is
/// counted as a refusal rather than silently dropped.
#[allow(clippy::too_many_arguments)]
fn census_mount(
    file: &mut File,
    mount: &Gta6Mount,
    top_only: bool,
    decode: bool,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    depth: usize,
    acc: &mut CensusCounts,
) {
    for entry in &mount.archive.entries {
        acc.entries += 1;
        if let Some(cipher) = entry.cipher {
            acc.cipher += 1;
            // With content keys, decrypt and inflate the flagged body and classify its head; a body
            // that will not decode is counted as unreadable rather than dropped. Without them the
            // body is left unclassified (the report says the keys were absent).
            if cipher.cipher_type == 17 && decode {
                match mount.read_entry_decrypted(&mut *file, entry, keys) {
                    Ok(body) => acc.heads.classify(&body),
                    Err(_) => acc.heads.unreadable += 1,
                }
            }
        }
        if entry.name.is_some() {
            acc.resolved += 1;
        }
        match mount.entry_begins_archive(file, entry) {
            Ok(true) => {
                acc.nested += 1;
                if top_only {
                    continue;
                }
                if depth >= CENSUS_MAX_DEPTH {
                    acc.refused += 1;
                    continue;
                }
                match mount.open_nested(file, entry, keys) {
                    Ok(mut child) => {
                        child.archive.resolve_names(resolver);
                        census_mount(
                            file,
                            &child,
                            top_only,
                            decode,
                            keys,
                            resolver,
                            depth + 1,
                            acc,
                        );
                    }
                    Err(_) => acc.refused += 1,
                }
            }
            Ok(false) => acc.leaf += 1,
            Err(_) => acc.refused += 1,
        }
    }
}

// --- shared helpers ---------------------------------------------------------

/// Split an inner-path argument into components on either slash. Empty components are dropped, so a
/// combined `nested.rpf/deeper.rpf` and separate arguments reach the same list.
fn split_inner(path: &str) -> Vec<String> {
    path.split(['/', '\\'])
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
        .collect()
}

// The build's archive set: every `*.rpf` directly under the root and every `pack/*/*.rpf`.
pub(crate) use or_title::install::gta6_files::mounted as build_archives;

#[cfg(test)]
#[path = "rpf9_tests.rs"]
mod tests;
