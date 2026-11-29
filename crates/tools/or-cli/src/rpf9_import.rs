//! `rpf9 import`: a folder `rpf9 export --as open` wrote, edited, taken back into patched copies of
//! the archives it was exported from, and the same changed bodies packed as a GTA VI mod.
//!
//! Each row is exported again into a scratch folder and compared with the folder's files: a row
//! whose files are what the export writes today is left as it is, and only a changed row's body is
//! made again, through the replace each kind has (a picture through the texture replace, a glTF
//! through the geometry replace, a WAV through the audio replace, JSON through the text table
//! writer, XML through the metadata import, any other file as its bytes).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

use or_io::authoring::{encode_texture_with_options, texture_import, TextureBuildOptions};
use or_io::container::rpf::gta6_kinds::entry_kinds;
use or_io::container::rpf::gta6_patch::{plan_patch_with, write_planned_copy_with, OPTIMAL_CAP};
use or_io::container::rpf::{
    open_at, read_rpf9_body, write_rpf9_resource, BodyPatch, Gta6Entry, Gta6Mount, GtaViKeys,
    NameResolver, PatchPlan, PatchRefusal, Rpf9BodyKind, Rpf9Role, Rpf9ScanFind, Rpf9Sections,
    Rpf9ZlibRun, RPF9_SLOT,
};
use or_io::gta6::hash::name_hash64;
use or_io::gta6::headerless::{
    read_dictionary, write_dictionary_textures, Dictionary, Entry, HeldTexture,
};
use or_io::gta6::text::{key_of, read as read_text, TextItem, TextTable};
use or_io::meta::binary::layout::ContainerLayout;
use or_io::meta::binary::pso::table_strings::write_adding_strings;
use or_io::meta::binary::{parse_meta_binary_full, write_meta_binary};
use or_io::meta::{BinaryFormat, Diagnostics, MetaDocument};
use or_job::{Cancel, Progress};
use or_project::gta6_mod::{ModFile, ModPackage, PATCHED_NOTE};

use super::export::{in_a_game_folder, lies_in, roots_of, BulkExport, BulkRoot};
use super::{
    load_keys, load_resolver, safe_out_name, sanitize_component, take_common, usage, Common,
    CENSUS_MAX_DEPTH,
};

/// The most one body inflates to before it is refused, as the export refuses it.
const LIMIT: u64 = 1 << 30;

/// The class byte of a 24-byte row that holds a headerless resource.
const RESOURCE_CLASS: u8 = 0x0B;

/// One row whose files changed, and the body made again from them.
pub(crate) struct ChangedRow {
    /// The top archive's file and its path under the folder the export was made from.
    pub file: PathBuf,
    pub label: String,
    /// The row's parts, one per nesting level, each a name or `hash_` and 16 hex digits.
    pub parts: Vec<String>,
    /// Its path as the export writes it.
    pub path: String,
    pub patch: BodyPatch,
    /// What its body was made from.
    pub how: &'static str,
    /// Whether no level of its parts shares its hash with another row of that table.
    pub unique: bool,
}

/// What a folder holds against the archives it was exported from.
#[derive(Default)]
pub(crate) struct Taken {
    pub rows: Vec<ChangedRow>,
    /// Rows or tables whose change is not taken back, and why.
    pub refused: Vec<String>,
    /// Files no row's export writes.
    pub unrowed: Vec<String>,
    /// Rows whose files are what the export writes today.
    pub untouched: u64,
}

impl Taken {
    /// A line for each refusal and each file of no row.
    fn lines(&self) -> Vec<String> {
        let refused = self
            .refused
            .iter()
            .map(|why| format!("not taken back: {why}"));
        let unrowed = self.unrowed.iter().map(|file| {
            format!("{file}: names no row an export writes; a patch adds no row, so it is left out")
        });
        refused.chain(unrowed).collect()
    }
}

/// What `rpf9 import` is asked.
pub(crate) struct Import<'a> {
    pub source: &'a Path,
    pub from: &'a Path,
    pub out: Option<&'a Path>,
    pub dry_run: bool,
    pub skip_unfit: bool,
    pub quiet: bool,
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let (mut source, mut from, mut out): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) =
        (None, None, None);
    let (mut dry_run, mut skip_unfit, mut quiet) = (false, false, false);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--skip-unfit" => skip_unfit = true,
            "--quiet" => quiet = true,
            "--from" | "--out" => {
                let Some(value) = it.next() else {
                    return usage(&format!("{arg} needs a folder"));
                };
                match arg.as_str() {
                    "--from" => from = Some(PathBuf::from(value)),
                    _ => out = Some(PathBuf::from(value)),
                }
            }
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                if source.replace(PathBuf::from(other)).is_some() {
                    return usage("give one archive or install folder");
                }
            }
        }
    }
    let Some(source) = source else {
        return usage("give the archive or install folder the export was made from");
    };
    let Some(from) = from else {
        return usage("--from names the folder rpf9 export --as open wrote");
    };
    if !dry_run && out.is_none() {
        return usage("--out names the folder the patched copies are written into");
    }
    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());
    let cancel = crate::jobs::on_interrupt();
    let ask = Import {
        source: &source,
        from: &from,
        out: out.as_deref(),
        dry_run,
        skip_unfit,
        quiet,
    };
    match import(&ask, &keys, &resolver, &cancel) {
        Ok((report, ok)) => {
            println!("{report}");
            match ok {
                true => ExitCode::SUCCESS,
                false => ExitCode::FAILURE,
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Refused where `out` lies in the folder `source` is, or is in, or in a game's folder.
fn refuse_out(source: &Path, out: &Path) -> Result<(), String> {
    let folder = match source.is_dir() {
        true => source,
        false => source.parent().unwrap_or(source),
    };
    if lies_in(out, folder) || in_a_game_folder(out) {
        return Err(format!(
            "{} is in the game folder; an import writes only outside it",
            out.display()
        ));
    }
    Ok(())
}

/// `rpf9 import`: every changed row planned, then one patched copy per changed top archive written
/// under `ask.out`, only when each row fits or with `skip_unfit` the rows that fit. The flag is
/// whether every row was taken back and fits.
pub(crate) fn import(
    ask: &Import<'_>,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    cancel: &Cancel,
) -> Result<(String, bool), String> {
    if let Some(out) = ask.out {
        refuse_out(ask.source, out)?;
    }
    let roots = roots_of(ask.source, None)?;
    let mut tenths = Tenths::new(ask.quiet);
    let taken = changed_bodies(&roots, ask.from, keys, resolver, cancel, &mut tenths)?;
    let mut lines = taken.lines();
    let mut ok = taken.refused.is_empty() && taken.unrowed.is_empty();
    if taken.rows.is_empty() {
        lines.push(format!(
            "Nothing to import: no file of {} differs from what an export writes today ({} row(s) \
             unchanged); nothing was written.",
            ask.from.display(),
            taken.untouched
        ));
        return Ok((lines.join("\n"), ok));
    }

    let mut archives: BTreeMap<String, (PathBuf, Vec<ChangedRow>)> = BTreeMap::new();
    for row in taken.rows {
        let (_, rows) =
            (archives.entry(row.label.clone())).or_insert_with(|| (row.file.clone(), Vec::new()));
        rows.push(row);
    }
    let (mut fit, mut unfit) = (0usize, 0usize);
    let mut planned: Vec<(String, PathBuf, Vec<PatchPlan>)> = Vec::new();
    for (label, (path, rows)) in archives {
        let mut file = File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut plans = Vec::new();
        let count = rows.len() as u64;
        for (n, row) in rows.iter().enumerate() {
            tenths.say("planning", &row.path, n as u64 + 1, count);
            let plan = plan_patch_with(&mut file, keys, &row.patch, OPTIMAL_CAP, &mut |_, _| {
                !cancel.is_set()
            });
            match plan {
                Ok(plan) => {
                    fit += 1;
                    let changed = plan.chunks.iter().filter(|c| c.changed).count();
                    lines.push(format!(
                        "{}: {}, fits in place, {changed} chunk(s) changed, {} bytes to write",
                        row.path,
                        row.how,
                        plan.bytes_written()
                    ));
                    plans.push(plan);
                }
                Err(refusal @ PatchRefusal::Stopped { .. }) => {
                    return Err(format!("{refusal}; nothing was written"))
                }
                Err(refusal) => {
                    unfit += 1;
                    let by = over(&refusal).map_or_else(String::new, |n| format!(" by {n} bytes"));
                    lines.push(format!(
                        "{}: {}, does not fit in place{by}: {refusal}",
                        row.path, row.how
                    ));
                }
            }
        }
        planned.push((label, path, plans));
    }

    let counts = format!(
        "{} row(s) changed: {fit} fit in place, {unfit} do not; {} unchanged, {} not taken back, \
         {} file(s) of no row.",
        fit + unfit,
        taken.untouched,
        taken.refused.len(),
        taken.unrowed.len()
    );
    ok &= unfit == 0;
    let out = match ask.out {
        Some(out) if !ask.dry_run => out,
        _ => {
            lines.push(format!(
                "{counts} Nothing was written. {}",
                super::patch::PATCHED
            ));
            return Ok((lines.join("\n"), ok));
        }
    };
    if unfit > 0 && !ask.skip_unfit {
        lines.push(format!(
            "{counts} Nothing was written: {unfit} row(s) do not fit in place. --skip-unfit writes \
             the rows that fit; rpf9 replace rebuilds an archive instead, and the game refuses a \
             rebuilt archive."
        ));
        return Ok((lines.join("\n"), false));
    }
    let taken_place = (planned.iter())
        .filter(|(_, _, plans)| !plans.is_empty())
        .map(|(label, _, _)| out.join(label))
        .find(|target| target.exists());
    if let Some(target) = taken_place {
        return Err(format!(
            "{}: exists; an import writes a new file, so nothing was written",
            target.display()
        ));
    }
    let mut written = 0usize;
    for (label, path, plans) in planned {
        if plans.is_empty() {
            continue;
        }
        let target = out.join(&label);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let name = target.display().to_string();
        let report = write_planned_copy_with(&path, &target, keys, plans, &mut |done, total| {
            tenths.say("writing", &name, done, total);
            !cancel.is_set()
        })
        .map_err(|e| e.to_string())?;
        written += 1;
        lines.push(format!(
            "{name}: a patched copy of {label}, {} chunk(s) changed, {} bytes written",
            report.chunks_changed, report.bytes_written
        ));
    }
    lines.push(format!(
        "{counts} {written} patched copy(ies) written under {}. {}",
        out.display(),
        super::patch::PATCHED
    ));
    Ok((lines.join("\n"), ok))
}

/// The changed bodies of a folder an export of `against` wrote, written as a mod package into the
/// new folder `out`, its manifest `package` with one file per changed row.
pub(crate) fn pack_from_export(
    dir: &Path,
    against: &Path,
    out: &Path,
    mut package: ModPackage,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    cancel: &Cancel,
) -> Result<String, String> {
    refuse_out(against, out)?;
    if out.exists() {
        return Err(format!(
            "{}: exists; a package is written into a new folder",
            out.display()
        ));
    }
    let roots = roots_of(against, None)?;
    let prefix = match against.is_file() {
        true => under_install(against),
        false => String::new(),
    };
    let taken = changed_bodies(&roots, dir, keys, resolver, cancel, &mut Tenths::new(false))?;
    let mut lines = taken.lines();
    if taken.rows.is_empty() {
        lines.push(format!(
            "Nothing was packed: no file of {} differs from what an export writes today.",
            dir.display()
        ));
        return Ok(lines.join("\n"));
    }
    for row in &taken.rows {
        if !row.unique {
            lines.push(format!(
                "not packed: {}: a row of its table shares its hash, so a package, which names a \
                 row by its hash, cannot tell them apart; rpf9 import writes it by its place",
                row.path
            ));
            continue;
        }
        let body = format!("bodies/{}", rel_of(&row.path));
        let at = out.join(&body);
        if let Some(parent) = at.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&at, &row.patch.body).map_err(|e| format!("{}: {e}", at.display()))?;
        lines.push(format!("{}: {}, as {body}", row.path, row.how));
        package.files.push(ModFile {
            archive: format!("{prefix}{}", row.label),
            row: row.parts.clone(),
            body,
        });
    }
    package.write(out).map_err(|e| e.to_string())?;
    let read = ModPackage::read(out).map_err(|e| e.to_string())?;
    lines.push(format!(
        "{}: the package {} with {} row(s). Whether each body fits its row is planned against an \
         install by gta6 mod install --dry-run. {PATCHED_NOTE}",
        out.display(),
        read.name,
        read.files.len()
    ));
    Ok(lines.join("\n"))
}

/// The folder of the lone archive `archive` under the GTA VI install that holds it, with a trailing
/// `/`, as `gta6 mod install` names an archive; empty where it lies at an install's root or in none.
fn under_install(archive: &Path) -> String {
    let path = std::path::absolute(archive).unwrap_or_else(|_| archive.to_path_buf());
    let Some(folder) = path.parent() else {
        return String::new();
    };
    let install = (folder.ancestors())
        .find(|a| or_title::Game::detect_from_root(a).is_some_and(or_title::Game::is_gta_vi));
    let Some(rel) = install.and_then(|root| folder.strip_prefix(root).ok()) else {
        return String::new();
    };
    (rel.components())
        .map(|c| format!("{}/", c.as_os_str().to_string_lossy()))
        .collect()
}

/// The bytes the shortest stream, or the body itself, runs past its row, where that is the refusal.
fn over(refusal: &PatchRefusal) -> Option<u64> {
    match refusal {
        PatchRefusal::ChunkDoesNotFit {
            deflated,
            optimal,
            ceiling,
            ..
        } => Some((*deflated).min(*optimal).saturating_sub(*ceiling as usize) as u64),
        PatchRefusal::Length { got, want, .. } if got > want => Some(got - want),
        _ => None,
    }
}

/// Where the import says how far it is on stderr: a line a tenth of each stage, none when quiet.
struct Tenths {
    quiet: bool,
    last: Option<(&'static str, u64)>,
}

impl Tenths {
    fn new(quiet: bool) -> Self {
        Self { quiet, last: None }
    }

    fn say(&mut self, stage: &'static str, what: &str, done: u64, total: u64) {
        if self.quiet {
            return;
        }
        let tenth = done.saturating_mul(10).checked_div(total).unwrap_or(10);
        if self.last.is_some_and(|(s, t)| s == stage && t >= tenth) {
            return;
        }
        self.last = Some((stage, tenth));
        eprintln!("{stage} {what}, {done} of {total}");
    }
}

/// A leaf row as the export walks it: the path of the table it lies in, its own path, its parts,
/// the base of its table and its entry.
struct Row {
    parent: String,
    path: String,
    parts: Vec<String>,
    base: u64,
    entry: Gta6Entry,
    unique: bool,
}

/// Every row of `roots` whose files under `dir` differ from what an export of it writes today,
/// with its body made again from them; nothing is written outside a scratch folder it removes.
fn changed_bodies(
    roots: &[BulkRoot],
    dir: &Path,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    cancel: &Cancel,
    tenths: &mut Tenths,
) -> Result<Taken, String> {
    let mut left = folder_files(dir)?;
    if left.is_empty() {
        return Err(format!("{}: holds no file", dir.display()));
    }
    let mut scratch = Scratch::new()?;
    let mut taken = Taken::default();
    for root in roots {
        let mut file =
            File::open(&root.file).map_err(|e| format!("{}: {e}", root.file.display()))?;
        let rows = rows_of(&mut file, root, keys, resolver, &mut taken.refused);
        let count = rows.len() as u64;
        for (n, row) in rows.iter().enumerate() {
            if cancel.is_set() {
                return Err("stopped while comparing; nothing was written".into());
            }
            let owned = owned_files(&mut left, &rel_of(&row.path));
            if owned.is_empty() {
                continue;
            }
            tenths.say("comparing", &row.path, n as u64 + 1, count);
            // ponytail: each row present is exported again alone, opening its table each time, and
            // a dictionary's export prints its textures; export a table's rows in one walk if a
            // whole export takes too long to import.
            let compared = Compare {
                file: &mut file,
                root,
                row,
                dir,
                keys,
                resolver,
                cancel,
            }
            .changed(&owned, scratch.fresh());
            match compared {
                Ok(None) => taken.untouched += 1,
                Ok(Some((body, how))) => taken.rows.push(ChangedRow {
                    file: root.file.clone(),
                    label: root.label.clone(),
                    parts: row.parts.clone(),
                    path: row.path.clone(),
                    patch: BodyPatch {
                        base: row.base,
                        entry: row.entry.index,
                        body,
                    },
                    how,
                    unique: row.unique,
                }),
                Err(why) => taken.refused.push(format!("{}: {why}", row.path)),
            }
        }
    }
    taken.unrowed = left.into_iter().collect();
    Ok(taken)
}

/// One row compared with what its export writes today.
struct Compare<'a> {
    file: &'a mut File,
    root: &'a BulkRoot,
    row: &'a Row,
    dir: &'a Path,
    keys: &'a GtaViKeys,
    resolver: &'a NameResolver,
    cancel: &'a Cancel,
}

impl Compare<'_> {
    /// `None` where the row's files `owned` are what its export into the empty folder `out`
    /// writes today, else its new body and what it was made from; `out` is removed after.
    fn changed(
        &mut self,
        owned: &BTreeSet<String>,
        out: PathBuf,
    ) -> Result<Option<(Vec<u8>, &'static str)>, String> {
        let compared = self.compared(owned, &out);
        let _ = fs::remove_dir_all(&out);
        compared
    }

    fn compared(
        &mut self,
        owned: &BTreeSet<String>,
        out: &Path,
    ) -> Result<Option<(Vec<u8>, &'static str)>, String> {
        let ask = BulkExport {
            out: out.to_path_buf(),
            open: true,
            dds: owned
                .iter()
                .any(|f| f.to_ascii_lowercase().ends_with(".dds")),
            jobs: 1,
            ..BulkExport::default()
        };
        let one = BulkRoot {
            file: self.root.file.clone(),
            base: self.row.base,
            entry: Some(self.row.entry.index),
            label: self.row.parent.clone(),
            under: None,
        };
        let progress = Progress::new();
        let summary = super::export::run(
            &[one],
            &ask,
            self.keys,
            self.resolver,
            self.cancel,
            &progress,
        )?;
        if summary.total().failed > 0 || summary.refused > 0 {
            return Err(format!(
                "its export today fails ({}), so it is not compared",
                summary.failures.join("; ")
            ));
        }
        let fresh = folder_files(out)?;
        let mut differ = Vec::new();
        for rel in owned.union(&fresh) {
            match (owned.contains(rel), fresh.contains(rel)) {
                (true, false) => {
                    return Err(format!(
                        "{rel} is a file the export does not write for this row, so it is not \
                         taken back"
                    ))
                }
                (false, true) => {
                    return Err(format!(
                        "{rel} is gone from the folder; a patch removes nothing of a row"
                    ))
                }
                _ => {}
            }
            let ours = fs::read(self.dir.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
            let today = fs::read(out.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
            if ours != today {
                differ.push(rel.clone());
            }
        }
        if differ.is_empty() {
            return Ok(None);
        }
        self.new_body(&fresh, &differ).map(Some)
    }

    /// The row's body made again from its files `differ`, the export today writing `fresh`.
    fn new_body(
        &mut self,
        fresh: &BTreeSet<String>,
        differ: &[String],
    ) -> Result<(Vec<u8>, &'static str), String> {
        let t = rel_of(&self.row.path);
        let read = |rel: &str| {
            let at = self.dir.join(rel);
            fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))
        };
        if fresh.contains(&t) {
            return Ok((read(&t)?, "its file as stored"));
        }
        let mount = Gta6Mount {
            base: self.row.base,
            archive: open_at(&mut *self.file, self.row.base, self.keys)
                .map_err(|e| e.to_string())?,
        };
        let (find, body) = read_row(self.file, &mount, &self.row.entry, self.keys)?;
        let (json, xml) = (format!("{t}.json"), format!("{t}.xml"));
        if fresh.contains(&json) {
            let sections = sections_of(find.as_ref(), &body)?;
            return Ok((
                text_body(sections, &read(&json)?)?,
                "a text table from JSON",
            ));
        }
        if fresh.contains(&xml) {
            let xml = read(&xml)?;
            return match find.as_ref() {
                Some(find) => Ok((
                    rbm_body(sections_of(Some(find), &body)?, xml)?,
                    "metadata from XML",
                )),
                None => Ok((meta_body(&body, xml, self.keys)?, "metadata from XML")),
            };
        }
        let prefix = format!("{t}/");
        let inner: Vec<String> = (differ.iter())
            .filter_map(|f| f.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        let folder = self.dir.join(&t);
        if body.starts_with(b"ADAT") {
            return Ok((audio_body(&body, &folder, &inner)?, "audio from WAV"));
        }
        let find = find.ok_or("its export writes a folder, and its body is no resource")?;
        let sections = sections_of(Some(&find), &body)?;
        match role_of(&find) {
            Some(role @ (Rpf9Role::Drawable | Rpf9Role::DrawableWithBound)) => {
                let stem = stem_of(&t);
                if let Some(other) = (inner.iter())
                    .find(|f| **f != format!("{stem}.gltf") && **f != format!("{stem}.bin"))
                {
                    return Err(format!(
                        "{other} changed: an import takes back a drawable's glTF and its buffer, \
                         and rpf scan-texture replaces a texture it embeds"
                    ));
                }
                let scene = load_scene(&folder.join(format!("{stem}.gltf")))?;
                let (out, _) =
                    crate::gta6_import::replace_gta6_mesh(&sections, role, None, &scene)?;
                Ok((stored(&out)?, "geometry from glTF"))
            }
            Some(Rpf9Role::Dictionary) => Ok((
                dictionary_body(sections, &folder, &inner)?,
                "a dictionary from pictures and glTF",
            )),
            _ => Err("its export writes a folder of a kind an import does not take back".into()),
        }
    }
}

/// A scratch folder under the system's temporary folder, removed with everything in it when dropped.
struct Scratch {
    root: PathBuf,
    n: u64,
}

/// The scratch folders of one process, numbered so two never share one.
static SCRATCHES: AtomicU64 = AtomicU64::new(0);

impl Scratch {
    fn new() -> Result<Self, String> {
        let n = SCRATCHES.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("openrage-import-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
        Ok(Self { root, n: 0 })
    }

    /// A folder inside it no export has written to.
    fn fresh(&mut self) -> PathBuf {
        self.n += 1;
        self.root.join(self.n.to_string())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Every leaf row of `root`'s table and of each archive nested in it, as the export walks them.
fn rows_of(
    file: &mut File,
    root: &BulkRoot,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    refused: &mut Vec<String>,
) -> Vec<Row> {
    let mut walker = Walker {
        file,
        keys,
        resolver,
        rows: Vec::new(),
        refused,
    };
    match open_at(&mut *walker.file, root.base, keys) {
        Ok(archive) => {
            let mut mount = Gta6Mount {
                base: root.base,
                archive,
            };
            mount.archive.resolve_names(resolver);
            walker.walk(&mount, &root.label, &[], true, 0);
        }
        Err(e) => walker.refused.push(format!("{}: {e}", root.label)),
    }
    walker.rows
}

struct Walker<'a> {
    file: &'a mut File,
    keys: &'a GtaViKeys,
    resolver: &'a NameResolver,
    rows: Vec<Row>,
    refused: &'a mut Vec<String>,
}

impl Walker<'_> {
    fn walk(&mut self, mount: &Gta6Mount, rel: &str, parts: &[String], unique: bool, depth: usize) {
        let kinds = entry_kinds(&mount.archive);
        let mut hashes: HashMap<u64, usize> = HashMap::new();
        for entry in &mount.archive.entries {
            *hashes.entry(entry.name64).or_default() += 1;
        }
        // Rows of one name are numbered as the export numbers them.
        let mut seen = HashSet::new();
        for (entry, kind) in mount.archive.entries.iter().zip(kinds) {
            let unique = unique && hashes.get(&entry.name64) == Some(&1);
            let mut path = format!("{rel}/{}", entry_name(entry, &kind));
            if !seen.insert(path.to_lowercase()) {
                path = numbered(&path, entry.index);
                seen.insert(path.to_lowercase());
            }
            let mut at = parts.to_vec();
            at.push(row_part(entry));
            match mount.entry_begins_archive(&mut *self.file, entry) {
                Err(e) => self
                    .refused
                    .push(format!("{path} (row {}): {e}", entry.index)),
                Ok(false) => self.rows.push(Row {
                    parent: rel.to_owned(),
                    path,
                    parts: at,
                    base: mount.base,
                    entry: entry.clone(),
                    unique,
                }),
                Ok(true) if depth >= CENSUS_MAX_DEPTH => self.refused.push(format!(
                    "{path}: nested deeper than {CENSUS_MAX_DEPTH} archives"
                )),
                Ok(true) => match mount.open_nested(&mut *self.file, entry, self.keys) {
                    Ok(mut child) => {
                        child.archive.resolve_names(self.resolver);
                        self.walk(&child, &path, &at, unique, depth + 1);
                    }
                    Err(e) => self
                        .refused
                        .push(format!("{path} (row {}): {e}", entry.index)),
                },
            }
        }
    }
}

/// A row's part as a mod package names it: its name where it hashes to its key, else its hash.
fn row_part(entry: &Gta6Entry) -> String {
    match &entry.name {
        Some(name) if name_hash64(name.as_bytes()) == entry.name64 => name.clone(),
        _ => format!("hash_{:016x}", entry.name64),
    }
}

/// The path under the folder of `entry` of kind `kind`, as the export names it.
fn entry_name(entry: &Gta6Entry, kind: &str) -> String {
    match entry.name {
        Some(_) => safe_out_name(entry),
        None => format!("hash_{:016x}.{}", entry.name64, kind_extension(kind)),
    }
}

/// `path` with `#` and `index` after its last part's stem, as the export numbers a repeated path.
fn numbered(path: &str, index: u32) -> String {
    let leaf = path.rfind('/').map_or(0, |at| at + 1);
    match path[leaf..].rfind('.') {
        Some(dot) if dot > 0 => {
            let dot = leaf + dot;
            format!("{}#{index}{}", &path[..dot], &path[dot..])
        }
        _ => format!("{path}#{index}"),
    }
}

/// The extension the export gives a file of no name.
fn kind_extension(kind: &str) -> String {
    match kind {
        "file" => "bin".to_string(),
        "archive" => "rpf".to_string(),
        other => (other.chars())
            .map(|c| match c.is_ascii_alphanumeric() {
                true => c.to_ascii_lowercase(),
                false => '_',
            })
            .collect(),
    }
}

/// `path`'s parts kept to what a path component may hold, as the export writes them, joined by `/`.
fn rel_of(path: &str) -> String {
    (path.split('/'))
        .map(sanitize_component)
        .filter(|p| !p.is_empty() && p != "." && p != "..")
        .collect::<Vec<_>>()
        .join("/")
}

/// The stem the export gives a converted file: its name to its first dot.
fn stem_of(rel: &str) -> String {
    let name = rel.rsplit('/').next().unwrap_or_default();
    match name.split('.').next() {
        Some(stem) if !stem.is_empty() => stem.to_string(),
        _ => "file".to_string(),
    }
}

/// Each of `left` the export writes for the row at `t`, taken out of it: the file, its XML or
/// JSON, and everything in its folder.
fn owned_files(left: &mut BTreeSet<String>, t: &str) -> BTreeSet<String> {
    let prefix = format!("{t}/");
    let mut owned: BTreeSet<String> = (left.range(prefix.clone()..))
        .take_while(|f| f.starts_with(&prefix))
        .cloned()
        .collect();
    for name in [t.to_owned(), format!("{t}.xml"), format!("{t}.json")] {
        if left.contains(&name) {
            owned.insert(name);
        }
    }
    for f in &owned {
        left.remove(f);
    }
    owned
}

/// Every file under `dir`, by its path from `dir` with `/` between parts; a stage the export left
/// is not one. A folder that is not there holds none.
fn folder_files(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut files = BTreeSet::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let listed = match fs::read_dir(&folder) {
            Ok(listed) => listed,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && folder == dir => continue,
            Err(e) => return Err(format!("{}: {e}", folder.display())),
        };
        for item in listed {
            let path = item
                .map_err(|e| format!("{}: {e}", folder.display()))?
                .path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with('.') && name.ends_with(".part") {
                continue;
            }
            let relative = path.strip_prefix(dir).map_err(|e| e.to_string())?;
            let parts: Vec<String> = (relative.components())
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.insert(parts.join("/"));
        }
    }
    Ok(files)
}

/// `entry`'s body as a patch takes it, with the scan's find where it is a headerless resource:
/// deciphered where enciphered, a resource's two sections end to end, any other body inflated.
fn read_row(
    file: &mut File,
    mount: &Gta6Mount,
    entry: &Gta6Entry,
    keys: &GtaViKeys,
) -> Result<(Option<Rpf9ScanFind>, Vec<u8>), String> {
    if entry.cipher.is_some() {
        let body = mount.read_entry_decrypted(&mut *file, entry, keys);
        return body.map(|b| (None, b)).map_err(|e| e.to_string());
    }
    let start = (mount.absolute_start(entry)).ok_or("the row states no start")?;
    if entry.stored.is_none() || entry.class == Some(RESOURCE_CLASS) {
        let at = start + if entry.stored.is_none() { RPF9_SLOT } else { 0 };
        if let Ok((find, read)) = read_rpf9_body(&mut *file, at, LIMIT) {
            let resource = matches!(
                find.kind,
                Rpf9BodyKind::Zlib(Rpf9ZlibRun {
                    resource: Some(_),
                    ..
                })
            );
            if resource {
                return Ok((Some(find), read));
            }
        }
    }
    let body = mount.read_entry(&mut *file, entry);
    body.map(|b| (None, b)).map_err(|e| e.to_string())
}

/// The sections of a resource body.
fn sections_of(find: Option<&Rpf9ScanFind>, body: &[u8]) -> Result<Rpf9Sections, String> {
    find.and_then(|find| Rpf9Sections::of(find, body))
        .ok_or_else(|| "its body is no headerless resource".to_string())
}

fn role_of(find: &Rpf9ScanFind) -> Option<Rpf9Role> {
    match find.kind {
        Rpf9BodyKind::Zlib(run) => run.signature.and_then(|s| s.role()),
        _ => None,
    }
}

/// The body a resource's row stores for `sections`: its loose form read back from its start.
fn stored(sections: &Rpf9Sections) -> Result<Vec<u8>, String> {
    let loose = write_rpf9_resource(sections).map_err(|e| e.to_string())?;
    let (find, bytes) = read_rpf9_body(Cursor::new(&loose), 0, u64::MAX)
        .map_err(|e| format!("the written resource does not read back: {e}"))?;
    match Rpf9Sections::of(&find, &bytes) {
        Some(_) => Ok(bytes),
        None => Err("the written resource does not read back as one".into()),
    }
}

/// A text table's resource with the texts the export's JSON `text` states: each label's text or
/// forms set, a label added with its text, a label left out removed.
fn text_body(sections: Rpf9Sections, text: &[u8]) -> Result<Vec<u8>, String> {
    let (mut table, _) = read_text(&sections.virtual_section).map_err(|e| e.to_string())?;
    let json: serde_json::Value =
        serde_json::from_slice(text).map_err(|e| format!("its JSON does not read: {e}"))?;
    let map = json.as_object().ok_or("its JSON is no object of labels")?;
    texts_into(&mut table, map)?;
    let rewritten = table
        .rewrite(&sections.virtual_section)
        .map_err(|e| e.to_string())?;
    stored(&Rpf9Sections {
        virtual_section: rewritten.section,
        ..sections
    })
}

/// `table` holding what `json` states, as the export writes a table: label to text or to forms.
fn texts_into(
    table: &mut TextTable,
    json: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    use serde_json::Value;
    let mut given = BTreeSet::new();
    for (label, value) in json {
        let key = key_of(label);
        given.insert(key);
        let at = table.entries.iter().position(|e| e.key == key);
        match (at, value) {
            (Some(at), Value::String(text)) => match &mut table.entries[at].item {
                TextItem::Text(t) => *t = text.clone(),
                TextItem::Variants(_) => {
                    return Err(format!(
                        "{label} holds grammatical forms, so it takes the list of forms the export \
                         wrote"
                    ))
                }
            },
            (Some(at), Value::Array(forms)) => {
                let TextItem::Variants(v) = &mut table.entries[at].item else {
                    return Err(format!("{label} holds one text, so it takes a string"));
                };
                if forms.len() != v.forms.len() {
                    return Err(format!(
                        "{label} holds {} forms and the file gives {}",
                        v.forms.len(),
                        forms.len()
                    ));
                }
                for (form, said) in v.forms.iter_mut().zip(forms) {
                    let text = said.get("text").and_then(Value::as_str);
                    form.text = text
                        .ok_or_else(|| format!("{label}: a form gives no text"))?
                        .to_owned();
                    for (field, slot) in [
                        ("gender", &mut form.gender),
                        ("plurality", &mut form.plurality),
                        ("case", &mut form.case),
                    ] {
                        if let Some(n) = said.get(field) {
                            *slot = (n.as_u64())
                                .and_then(|n| u8::try_from(n).ok())
                                .ok_or_else(|| format!("{label}: a form's {field} is no byte"))?;
                        }
                    }
                }
            }
            (None, Value::String(text)) => table
                .insert(key, TextItem::Text(text.clone()))
                .map_err(|e| e.to_string())?,
            (None, _) => return Err(format!("{label} is new, so it takes a string")),
            (Some(_), _) => return Err(format!("{label} takes a string or a list of forms")),
        }
    }
    let gone: Vec<u32> = (table.entries.iter())
        .map(|e| e.key)
        .filter(|k| !given.contains(k))
        .collect();
    for key in gone {
        table.remove(key);
    }
    Ok(())
}

/// A headerless metadata body with the tree the XML `xml` states written in, its arrays grown or
/// shrunk to it, as `rpf scan-from-xml` writes it.
fn rbm_body(sections: Rpf9Sections, xml: Vec<u8>) -> Result<Vec<u8>, String> {
    use or_io::meta::binary::rbm::gta6::open;
    use or_io::meta::binary::rbm::gta6_grow_tree::write_grown;
    let schema = crate::meta::schema();
    let (_, layout) = open(&sections.virtual_section, &sections.physical)
        .map_err(|e| format!("GTA VI's RBM reader does not read this body: {e}"))?;
    let ContainerLayout::Rbm(rbm) = layout.container else {
        return Err("GTA VI's RBM reader gave this body no headerless layout".to_string());
    };
    let tree =
        MetaDocument::parse(schema, xml).map_err(|e| format!("the XML does not parse: {e}"))?;
    let grown = write_grown(&rbm, &tree.instance).map_err(|e| e.to_string())?;
    stored(&Rpf9Sections {
        form: sections.form,
        virtual_section: grown.0,
        physical: grown.1,
    })
}

/// A PSO or RBF body read from the XML `xml` in the layout of `donor`, the row's body, as
/// `meta from-xml --like` writes it; a table form's new texts enciphered with `keys`.
fn meta_body(donor: &[u8], xml: Vec<u8>, keys: &GtaViKeys) -> Result<Vec<u8>, String> {
    let schema = crate::meta::schema();
    let format =
        or_io::meta::detect_binary_format(donor).ok_or("the row's body is no binary metadata")?;
    if format == BinaryFormat::Rbf {
        return or_io::meta::canonical::import(schema, &xml, format, None)
            .map_err(|e| e.to_string());
    }
    let mut diags = Diagnostics::lenient();
    let (_, layout) =
        parse_meta_binary_full(schema, donor, &mut diags).map_err(|e| e.to_string())?;
    let table_form = matches!(&layout.container, ContainerLayout::Pso(p) if p.is_table_form());
    let instance = match table_form {
        true => or_io::meta::instance::parse_schemaless(&xml).map_err(|e| e.to_string())?,
        false => {
            let typed = or_io::meta::canonical::typed_by(schema, Some(&layout));
            or_io::meta::canonical::parse(&typed, &xml)
                .map_err(|e| e.to_string())?
                .1
        }
    };
    match table_form {
        false => {
            write_meta_binary(layout.format, Some(&layout), &instance).map_err(|e| e.to_string())
        }
        true => write_adding_strings(&layout, &instance, Some(keys)).map_err(|e| e.to_string()),
    }
}

/// An audio container with each stream whose WAV in `folder` changed (`inner`, named by the
/// stream's id) replaced at its own length, laid where the container held every chunk.
fn audio_body(body: &[u8], folder: &Path, inner: &[String]) -> Result<Vec<u8>, String> {
    use or_io::awc::{AwcFile, AwcKey, AwcStream};
    use or_media::replace::{replaced, Length};
    let key = AwcKey::default();
    let original = AwcFile::parse(body, key).map_err(|e| e.to_string())?;
    let samples = |s: &AwcStream| {
        s.format().is_some()
            || s.stream_format().is_some()
            || s.opus_format().is_ok_and(|f| f.is_some())
            || s.coded_format().is_ok_and(|f| f.is_some())
    };
    let mut file = original.clone();
    for name in inner {
        let id = (name.strip_suffix(".wav"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .ok_or_else(|| {
                format!("{name} changed, and an import takes back a stream's WAV only")
            })?;
        let at = (file.streams.iter())
            .position(|s| s.id == id && samples(s))
            .ok_or_else(|| format!("{name}: no stream {id:08X} with samples"))?;
        let path = folder.join(name);
        let wave = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        file = replaced(&file, at, &wave, key, Length::Own, &|_, _| true)
            .map_err(|e| format!("{name}: {e}"))?
            .file;
    }
    let laid = original.in_extent(&file).map_err(|e| {
        format!("the container no longer keeps where its chunks lie ({e}), so a patched copy cannot hold it")
    })?;
    laid.to_bytes(key).map_err(|e| e.to_string())
}

/// A glTF read with its buffers beside it.
fn load_scene(path: &Path) -> Result<or_interchange::Scene, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    or_interchange::gltf::read::load(path, &bytes)
        .map_err(|e| format!("{} is not a mesh this can read: {e}", path.display()))
}

/// Each texture of `dict` that reads, by the stem the export names its picture with, its name, and
/// whether it is one 2D slice, which a picture replaces.
fn texture_stems(dict: &Dictionary) -> Vec<(String, String, bool)> {
    let mut taken = HashSet::new();
    let mut out = Vec::new();
    for (_, entry) in &dict.entries {
        let Ok(Entry::Texture(t)) = entry else {
            continue;
        };
        let Ok(texture) = &t.texture else {
            continue;
        };
        let named: String = (t.name.chars())
            .map(|c| match c.is_ascii_alphanumeric() || "_-.".contains(c) {
                true => c,
                false => '_',
            })
            .collect();
        let (mut stem, mut n) = (named.clone(), 1);
        while !taken.insert(stem.to_ascii_lowercase()) {
            n += 1;
            stem = format!("{named}_{n}");
        }
        out.push((stem, t.name.clone(), texture.faces == 1 && t.dimension != 3));
    }
    out
}

/// Each drawable of a dictionary by the stem the export names its glTF with.
fn member_stems(members: &[(u32, String)]) -> Vec<(u32, String)> {
    let mut taken = HashSet::new();
    (members.iter())
        .map(|(code, name)| {
            let base: String = (name.split('.').next().unwrap_or_default().chars())
                .map(|c| match c.is_ascii_alphanumeric() || "_-".contains(c) {
                    true => c,
                    false => '_',
                })
                .collect();
            let base = match base.is_empty() {
                true => format!("{code:08X}"),
                false => base,
            };
            let stem = match taken.insert(base.to_ascii_lowercase()) {
                true => base,
                false => format!("{base}_{code:08X}"),
            };
            (*code, stem)
        })
        .collect()
}

/// A dictionary with each texture whose picture in `folder` changed replaced from it, and each
/// drawable whose glTF changed replaced through the geometry replace.
fn dictionary_body(
    sections: Rpf9Sections,
    folder: &Path,
    inner: &[String],
) -> Result<Vec<u8>, String> {
    let dict = read_dictionary(&sections.virtual_section, Some(&sections.physical))
        .map_err(|e| e.to_string())?;
    let pictures = texture_stems(&dict);
    let members: Vec<(u32, String)> = (dict.entries.iter())
        .filter_map(|(code, e)| match e {
            Ok(Entry::Drawable(d)) => Some((*code, d.name.clone())),
            _ => None,
        })
        .collect();
    let members = member_stems(&members);
    let (mut images, mut meshes) = (Vec::new(), BTreeSet::new());
    for file in inner {
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file.as_str(), ""));
        let ext = ext.to_ascii_lowercase();
        if matches!(ext.as_str(), "png" | "dds") {
            if let Some((_, name, single)) = pictures.iter().find(|(s, ..)| s == stem) {
                if !*single {
                    return Err(format!(
                        "{file}: {name} is no texture of one 2D slice, which a picture replaces"
                    ));
                }
                images.push((name.clone(), folder.join(file)));
                continue;
            }
        }
        if matches!(ext.as_str(), "gltf" | "bin") {
            if let Some((code, _)) = members.iter().find(|(_, s)| s == stem) {
                meshes.insert(*code);
                continue;
            }
        }
        return Err(format!(
            "{file} changed, and an import takes back a dictionary's pictures and its drawables' \
             glTF only"
        ));
    }
    let mut out = sections;
    if !images.is_empty() {
        out = with_textures(out, &images)?;
    }
    for code in meshes {
        let stem = (members.iter())
            .find(|(c, _)| *c == code)
            .map(|(_, s)| s.clone())
            .unwrap_or_default();
        let scene = load_scene(&folder.join(format!("{stem}.gltf")))?;
        out =
            crate::gta6_import::replace_gta6_mesh(&out, Rpf9Role::Dictionary, Some(code), &scene)?
                .0;
    }
    stored(&out)
}

/// A side of a picture as a texture's 16-bit side.
fn side(pixels: u32) -> Result<u16, String> {
    u16::try_from(pixels).map_err(|_| format!("a side of {pixels} does not fit a texture"))
}

/// A dictionary of textures alone with each of `images` (a texture's name and its picture) put in
/// its texture: at its own size in its own format and mips, else at the picture's size anew.
fn with_textures(
    mut sections: Rpf9Sections,
    images: &[(String, PathBuf)],
) -> Result<Rpf9Sections, String> {
    let dict = read_dictionary(&sections.virtual_section, Some(&sections.physical))
        .map_err(|e| e.to_string())?;
    let mut held = Vec::new();
    for (_, entry) in dict.entries {
        match entry {
            Ok(Entry::Texture(t)) => {
                let read = t.texture.ok();
                let format = read.as_ref().map(|x| x.format);
                held.push(HeldTexture {
                    name: t.name,
                    width: t.width,
                    height: t.height,
                    format: format.map(|f| f.format()).unwrap_or_default(),
                    srgb: format.is_some_and(|f| f.is_srgb()),
                    mips: read.as_ref().map_or(t.mip_levels, |x| x.levels as u8),
                    pixels: read.map(|x| x.pixels).unwrap_or_default(),
                });
            }
            Ok(_) => {
                return Err(
                    "the dictionary holds drawables too, and a picture replaces a texture only in \
                     a dictionary of textures alone"
                        .into(),
                )
            }
            // An entry that does not read is kept as the body holds it.
            Err(_) => {}
        }
    }
    for (name, path) in images {
        let h = (held.iter_mut())
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("no texture named {name}"))?;
        if h.pixels.is_empty() {
            return Err(format!(
                "{name} does not read, so its pixels are not replaced"
            ));
        }
        let image = texture_import::load(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let same = (image.width, image.height) == (u32::from(h.width), u32::from(h.height));
        let options = TextureBuildOptions {
            mip_levels: same.then_some(u32::from(h.mips)),
            allow_npot: same,
            srgb: h.srgb,
            ..TextureBuildOptions::default()
        };
        let encoded =
            encode_texture_with_options(h.format, image.width, image.height, &image, &options)
                .map_err(|e| format!("{name}: {e}"))?;
        if same && encoded.data.len() != h.pixels.len() {
            return Err(format!(
                "{name} encodes to other mips than it holds, which would move the sections"
            ));
        }
        (h.width, h.height) = (side(image.width)?, side(image.height)?);
        (h.mips, h.pixels) = (encoded.mip_count, encoded.data);
    }
    write_dictionary_textures(&mut sections, &held).map_err(|e| e.to_string())?;
    Ok(sections)
}

// Shared with the `rpf9` tests, which use parts of it this file does not.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

#[cfg(test)]
#[path = "rpf9_import_tests.rs"]
mod tests;
