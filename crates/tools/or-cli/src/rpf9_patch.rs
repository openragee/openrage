//! `rpf9 patch` and `rpf9 fits`: entry bodies changed chunk by chunk into a new archive whose every
//! table is the source's byte for byte, or only whether each change would go in so.
//!
//!   `rpf9 patch <archive> --entry <path> --with <file> [...] --out <new>`
//!   `rpf9 fits <archive> --entry <path> --with <file> [...]`   writes nothing
//!   `rpf9 patch <archive> --from <folder> --out <new> [--skip-unfit]`
//!   `rpf9 fits <archive> --from <folder>`   writes nothing
//!
//! With `--from`, each file under the folder is the row of its path from the folder, a nested
//! archive's rows lying in a folder of its name; a file naming no row refuses the folder, and a
//! nested archive written whole is accepted only unchanged. Every row is planned before anything is
//! written, and the copy is written only when each fits, or with `--skip-unfit` those that fit.
//!
//! An entry's path walks nested archives, each part named as `rpf9 extract` names an entry (a
//! recovered name, a `0x…`/`hash_…` hash or a decimal index); a part may itself hold slashes, so the
//! longest leading part that names a nested archive is walked into. `--with` is the inflated body
//! `rpf9 extract` writes, deciphered where the row is enciphered: the bytes go in as they are.
//!
//! Both say on stderr how far they are, planning row by row and then writing the copy, and
//! `--quiet` says nothing there; stdout holds only the report. Ctrl-C stops between chunks, and a
//! stopped patch leaves no file.

use std::fs::File;
use std::io::{IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::container::rpf::gta6_patch::{plan_patch_with, write_planned_copy_with, OPTIMAL_CAP};
use or_io::container::rpf::{
    plan_patch, BodyPatch, Gta6Entry, Gta6Mount, GtaViKeys, NameResolver, PatchPlan, PatchRefusal,
    PatchReport,
};
use or_job::Cancel;

use super::{find_entry, load_resolver, take_common, usage, Common};

/// What `patch` and `fits` say of a patched copy.
pub(crate) const PATCHED: &str = "A patched copy keeps every table byte-identical to the \
source's, so its table signature still matches, and no check read in the game's code rejects a \
body changed chunk by chunk; no run of the game was made with one, so whether the game loads it \
is not known.";

/// What `rpf9 replace` adds when its change would have gone in place.
const WOULD_FIT: &str = " The change would have fitted in place: rpf9 patch writes it as a \
patched copy, whose tables stay byte-identical.";

/// Why a `--from` file holding a changed nested archive whole is not put in place.
const NESTED_CHANGED: &str =
    "a nested archive changed as one file: give the rows it holds in a folder of its name";

/// One `--entry`/`--with` pair: the row's path and the file holding its new inflated body.
type Pair = (String, PathBuf);

/// A pair's row and new body, with the plan of putting it in place or why it cannot go.
type Planned = (BodyPatch, Result<PatchPlan, PatchRefusal>);

pub(super) fn run(verb: &str, args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let (mut entries, mut withs) = (Vec::new(), Vec::new());
    let (mut out, mut archive): (Option<PathBuf>, Option<PathBuf>) = (None, None);
    let (mut from, mut skip_unfit): (Option<PathBuf>, bool) = (None, false);
    let mut quiet = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            "--skip-unfit" => skip_unfit = true,
            "--quiet" => quiet = true,
            "--entry" | "--with" | "--out" | "--from" => {
                let Some(value) = it.next() else {
                    return usage(&format!("{arg} needs a value"));
                };
                match arg.as_str() {
                    "--entry" => entries.push(value.clone()),
                    "--with" => withs.push(PathBuf::from(value)),
                    "--from" => from = Some(PathBuf::from(value)),
                    _ => out = Some(PathBuf::from(value)),
                }
            }
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => {
                if archive.replace(PathBuf::from(other)).is_some() {
                    return usage("give one archive");
                }
            }
        }
    }
    let Some(archive) = archive else {
        return usage(&format!("give an archive to {verb}"));
    };
    if from.is_some() && !(entries.is_empty() && withs.is_empty()) {
        return usage("give --from or --entry/--with pairs, not both");
    }
    if from.is_none() && (entries.is_empty() || entries.len() != withs.len()) {
        return usage("give each --entry its --with, in pairs");
    }
    if skip_unfit && (from.is_none() || verb == "fits") {
        return usage("--skip-unfit is for rpf9 patch --from");
    }
    if verb == "fits" && out.is_some() {
        return usage("fits writes nothing, so it takes no --out");
    }
    let pairs: Vec<Pair> = entries.into_iter().zip(withs).collect();
    let keys = match crate::gta6_keys::load(common.keys_path.as_deref(), common.exe_path.as_deref())
    {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());
    let mut err = std::io::stderr();
    let live = err.is_terminal();
    let stop = crate::jobs::on_interrupt();
    let mut meter = Meter::new(&mut err, live, quiet, Some(stop));
    let result = match (from.as_deref(), verb) {
        (Some(dir), "patch") => patch_from(
            &archive,
            dir,
            out.as_deref(),
            skip_unfit,
            &keys,
            &resolver,
            &mut meter,
        ),
        (Some(dir), _) => fits_from(&archive, dir, &keys, &resolver, &mut meter),
        (None, "patch") => patch(
            &archive,
            &pairs,
            out.as_deref(),
            &keys,
            &resolver,
            &mut meter,
        )
        .map(|r| (r, true)),
        (None, _) => fits(&archive, &pairs, &keys, &resolver, &mut meter),
    };
    meter.end();
    match result {
        Ok((report, all_fit)) => {
            println!("{report}");
            if all_fit {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `rpf9 patch`: every pair put in place into the new file `out`, or nothing written.
fn patch(
    archive: &Path,
    pairs: &[Pair],
    out: Option<&Path>,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    meter: &mut Meter<'_>,
) -> Result<String, String> {
    let out = new_out(archive, out)?;
    let planned = plan_pairs(archive, pairs, keys, resolver, meter)?;
    let mut plans = Vec::with_capacity(planned.len());
    for ((path, _), (_, plan)) in pairs.iter().zip(planned) {
        match plan {
            Ok(plan) => plans.push(plan),
            Err(refusal) => {
                return Err(format!(
                    "{path} does not fit in place ({refusal}); nothing was written. rpf9 replace \
                     rebuilds the archive instead, and the game refuses a rebuilt archive"
                ));
            }
        }
    }
    let report = write_copy(archive, out, keys, plans, meter)?;
    Ok(format!(
        "{}: {} chunk(s) changed, {} bytes written. {PATCHED}",
        out.display(),
        report.chunks_changed,
        report.bytes_written,
    ))
}

/// The planned copy written to the new file `out`, saying how far it is; a stop leaves no file.
fn write_copy(
    archive: &Path,
    out: &Path,
    keys: &GtaViKeys,
    plans: Vec<PatchPlan>,
    meter: &mut Meter<'_>,
) -> Result<PatchReport, String> {
    let name = out.display().to_string();
    write_planned_copy_with(archive, out, keys, plans, &mut |done, total| {
        meter.writing(&name, done, total)
    })
    .map_err(|e| e.to_string())
}

/// Where `patch` and `fits` say how far they are: one line rewritten in place on a terminal, a line
/// a tenth elsewhere, nothing when quiet; a set `stop` ends the work between chunks.
struct Meter<'a> {
    sink: Option<&'a mut dyn Write>,
    live: bool,
    stop: Option<Cancel>,
    /// The last line said, which a live line is padded over.
    last: String,
    /// Off a terminal: whether the last line was of the writing, and the tenth of its stage.
    tenth: Option<(bool, u64)>,
}

impl<'a> Meter<'a> {
    fn new(sink: &'a mut dyn Write, live: bool, quiet: bool, stop: Option<Cancel>) -> Self {
        Self {
            sink: (!quiet).then_some(sink),
            live,
            stop,
            last: String::new(),
            tenth: None,
        }
    }

    /// Row `n` of `count` is being planned; `false` once the stop is set.
    fn planning(&mut self, path: &str, n: usize, count: usize) -> bool {
        let tenth = (n.saturating_sub(1) * 10 / count.max(1)) as u64;
        self.say(false, tenth, format!("planning {path}, {n} of {count}"));
        self.go()
    }

    /// `done` bytes of `total` copied into `file`; `false` once the stop is set.
    fn writing(&mut self, file: &str, done: u64, total: u64) -> bool {
        let tenth = match total {
            0 => 10,
            _ => done.saturating_mul(10) / total,
        };
        let line = format!("writing {file}, {} of {}", size(done), size(total));
        self.say(true, tenth, line);
        self.go()
    }

    fn go(&self) -> bool {
        !self.stop.as_ref().is_some_and(Cancel::is_set)
    }

    fn say(&mut self, writing: bool, tenth: u64, line: String) {
        let Some(sink) = self.sink.as_mut() else {
            return;
        };
        if self.live {
            if line == self.last {
                return;
            }
            let pad = self
                .last
                .chars()
                .count()
                .saturating_sub(line.chars().count());
            let _ = write!(sink, "\r{line}{}", " ".repeat(pad));
            let _ = sink.flush();
        } else {
            if self
                .tenth
                .is_some_and(|(stage, said)| stage == writing && said >= tenth)
            {
                return;
            }
            self.tenth = Some((writing, tenth));
            let _ = writeln!(sink, "{line}");
        }
        self.last = line;
    }

    /// The live line ended, so what is printed next starts a line of its own.
    fn end(&mut self) {
        if let Some(sink) = self.sink.as_mut() {
            if self.live && !self.last.is_empty() {
                let _ = writeln!(sink);
            }
        }
    }
}

/// `bytes` in B, KiB, MiB, GiB or TiB, to a tenth past bytes.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let (mut value, mut unit) = (bytes as f64 / 1024.0, 0);
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// `out` when it names a new file, which is not the source archive.
fn new_out<'a>(archive: &Path, out: Option<&'a Path>) -> Result<&'a Path, String> {
    let out = out.ok_or("--out names the new archive to write")?;
    if crate::rpf9_write::same_file(archive, out) {
        return Err("--out must name a new file; the source archive is never written".into());
    }
    if out.exists() {
        return Err(format!(
            "{}: exists; a patch writes a new file",
            out.display()
        ));
    }
    Ok(out)
}

/// A file of a `--from` folder: its path inside the archive and what putting it in place would do,
/// `Ok(None)` for an unchanged nested archive, which is left as it is.
struct FolderRow {
    path: String,
    plan: Result<Option<PatchPlan>, String>,
}

/// `rpf9 patch --from`: every row the folder's files name planned, then the copy written only when
/// each fits, or with `skip_unfit` the rows that fit. The flag is whether a copy was written.
fn patch_from(
    archive: &Path,
    dir: &Path,
    out: Option<&Path>,
    skip_unfit: bool,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    meter: &mut Meter<'_>,
) -> Result<(String, bool), String> {
    let out = new_out(archive, out)?;
    let rows = plan_folder(archive, dir, keys, resolver, meter)?;
    let mut lines = folder_table(&rows);
    let unfit: Vec<String> = rows
        .iter()
        .filter(|row| row.plan.is_err())
        .map(|row| row.path.clone())
        .collect();
    if !unfit.is_empty() && !skip_unfit {
        lines.push(format!(
            "Nothing was written: {} row(s) do not fit in place. --skip-unfit patches the rows \
             that fit; rpf9 replace rebuilds the archive instead, and the game refuses a rebuilt \
             archive.",
            unfit.len()
        ));
        return Ok((lines.join("\n"), false));
    }
    let plans: Vec<PatchPlan> = rows
        .into_iter()
        .filter_map(|row| row.plan.ok().flatten())
        .collect();
    if plans.is_empty() {
        lines.push("Nothing was written: no row of the folder goes in place.".into());
        return Ok((lines.join("\n"), false));
    }
    let count = plans.len();
    let report = write_copy(archive, out, keys, plans, meter)?;
    lines.push(format!(
        "{}: {count} row(s) put in place, {} chunk(s) changed, {} bytes written. {PATCHED}",
        out.display(),
        report.chunks_changed,
        report.bytes_written,
    ));
    if !unfit.is_empty() {
        lines.push(format!(
            "Not patched, as they do not fit in place: {}",
            unfit.join(", ")
        ));
    }
    Ok((lines.join("\n"), true))
}

/// `rpf9 fits --from`: the table `patch --from` prints, with nothing written. The flag is whether
/// every row fits.
fn fits_from(
    archive: &Path,
    dir: &Path,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    meter: &mut Meter<'_>,
) -> Result<(String, bool), String> {
    let rows = plan_folder(archive, dir, keys, resolver, meter)?;
    let mut lines = folder_table(&rows);
    lines.push(format!("Nothing was written. {PATCHED}"));
    Ok((lines.join("\n"), rows.iter().all(|row| row.plan.is_ok())))
}

/// One line per row: whether it fits, what it would write, or the refusal with its bytes.
fn folder_table(rows: &[FolderRow]) -> Vec<String> {
    rows.iter()
        .map(|row| match &row.plan {
            Ok(None) => format!("{}: an unchanged nested archive, left as it is", row.path),
            Ok(Some(plan)) => match plan.chunks.iter().filter(|c| c.changed).count() {
                0 => format!("{}: fits in place, unchanged", row.path),
                changed => format!(
                    "{}: fits in place, {changed} chunk(s) changed, {} bytes to write",
                    row.path,
                    plan.bytes_written()
                ),
            },
            Err(why) => format!("{}: does not fit in place: {why}", row.path),
        })
        .collect()
}

/// Every file under `dir` matched to the row of its path, through nested archives, and planned;
/// nothing is written. A file naming no row refuses the whole folder by its name.
fn plan_folder(
    archive: &Path,
    dir: &Path,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    meter: &mut Meter<'_>,
) -> Result<Vec<FolderRow>, String> {
    let files = folder_files(dir)?;
    if files.is_empty() {
        return Err(format!("{}: holds no file", dir.display()));
    }
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let (mut rows, mut pairs) = (Vec::new(), Vec::new());
    for (path, on_disk) in files {
        let (mount, entry) = locate(&mut file, &path, keys, resolver).map_err(|e| {
            format!(
                "{}: {e}; a patch changes the rows an archive holds and adds none, so nothing was \
                 written",
                on_disk.display()
            )
        })?;
        if mount
            .entry_begins_archive(&mut file, &entry)
            .map_err(|e| e.to_string())?
        {
            let plan = if same_extent(&mut file, &mount, &entry, &on_disk)? {
                Ok(None)
            } else {
                Err(NESTED_CHANGED.to_owned())
            };
            rows.push(FolderRow { path, plan });
        } else {
            pairs.push((path, on_disk));
        }
    }
    // ponytail: each row's tables are opened again by plan_pairs; cache mounts by base if a
    // folder of thousands of rows plans too slowly.
    let planned = plan_pairs(archive, &pairs, keys, resolver, meter)?;
    for ((path, _), (_, plan)) in pairs.into_iter().zip(planned) {
        let plan = plan.map(Some).map_err(|refusal| refusal.to_string());
        rows.push(FolderRow { path, plan });
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(rows)
}

/// Every file under `dir`, by its path from `dir` with `/` between parts, sorted.
fn folder_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut files = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let listed =
            std::fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        for item in listed {
            let path = item
                .map_err(|e| format!("{}: {e}", folder.display()))?
                .path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let relative = path.strip_prefix(dir).map_err(|e| e.to_string())?;
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.push((parts.join("/"), path));
        }
    }
    files.sort();
    Ok(files)
}

/// Whether the file at `on_disk` holds exactly the nested archive `entry` states, the extent
/// `rpf9 extract` writes for it.
fn same_extent(
    file: &mut File,
    mount: &Gta6Mount,
    entry: &Gta6Entry,
    on_disk: &Path,
) -> Result<bool, String> {
    let said = |e: std::io::Error| format!("{}: {e}", on_disk.display());
    let (Some(start), Some(stored)) = (mount.absolute_start(entry), entry.stored) else {
        return Ok(false);
    };
    if std::fs::metadata(on_disk).map_err(said)?.len() != stored {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut ours = File::open(on_disk).map_err(said)?;
    let (mut a, mut b) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    let mut left = stored;
    while left > 0 {
        let n = left.min(a.len() as u64) as usize;
        file.read_exact(&mut a[..n]).map_err(|e| e.to_string())?;
        ours.read_exact(&mut b[..n]).map_err(said)?;
        if a[..n] != b[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

/// `rpf9 fits`: per pair and per chunk, whether the new body goes in place; nothing is written. The
/// flag is whether every pair fits.
fn fits(
    archive: &Path,
    pairs: &[Pair],
    keys: &GtaViKeys,
    resolver: &NameResolver,
    meter: &mut Meter<'_>,
) -> Result<(String, bool), String> {
    let (mut lines, mut all_fit) = (Vec::new(), true);
    let planned = plan_pairs(archive, pairs, keys, resolver, meter)?;
    for ((path, _), (_, plan)) in pairs.iter().zip(planned) {
        match plan {
            Ok(plan) => {
                lines.push(format!("{path}: fits in place"));
                for (i, chunk) in plan.chunks.iter().enumerate() {
                    lines.push(if chunk.changed {
                        format!(
                            "  chunk {i}: {} bytes inflated, {} stored under a {}-byte ceiling, {} \
                             to spare",
                            chunk.inflated,
                            chunk.new_stored,
                            chunk.ceiling,
                            chunk.ceiling.saturating_sub(chunk.new_stored),
                        )
                    } else {
                        format!("  chunk {i}: unchanged, its stored bytes kept")
                    });
                }
            }
            Err(refusal) => {
                all_fit = false;
                lines.push(format!("{path}: does not fit in place: {refusal}"));
            }
        }
    }
    lines.push(format!("Nothing was written. {PATCHED}"));
    Ok((lines.join("\n"), all_fit))
}

/// Each pair's row found, its body read and its plan made, in the order given, saying which row is
/// planned; a stop refuses them all.
fn plan_pairs(
    archive: &Path,
    pairs: &[Pair],
    keys: &GtaViKeys,
    resolver: &NameResolver,
    meter: &mut Meter<'_>,
) -> Result<Vec<Planned>, String> {
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut planned: Vec<Planned> = Vec::with_capacity(pairs.len());
    let count = pairs.len();
    for (at, (path, with)) in pairs.iter().enumerate() {
        let (mount, entry) = find_row(&mut file, path, keys, resolver)?;
        if planned
            .iter()
            .any(|(p, _)| p.base == mount.base && p.entry == entry.index)
        {
            return Err(format!("{path} names a row another --entry names"));
        }
        let body = std::fs::read(with).map_err(|e| format!("{}: {e}", with.display()))?;
        let patch = BodyPatch {
            base: mount.base,
            entry: entry.index,
            body,
        };
        let n = at + 1;
        if !meter.planning(path, n, count) {
            return Err(format!(
                "stopped before planning {path}; nothing was written"
            ));
        }
        let plan = plan_patch_with(&mut file, keys, &patch, OPTIMAL_CAP, &mut |_, _| {
            meter.planning(path, n, count)
        });
        if let Err(refusal) = &plan {
            if matches!(refusal, PatchRefusal::Stopped { .. }) {
                return Err(refusal.to_string());
            }
        }
        planned.push((patch, plan));
    }
    Ok(planned)
}

/// The row `path` names and the mount holding it, refused where the row is a nested archive.
fn find_row(
    file: &mut File,
    path: &str,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<(Gta6Mount, Gta6Entry), String> {
    let (mount, entry) = locate(file, path, keys, resolver)?;
    if mount
        .entry_begins_archive(file, &entry)
        .map_err(|e| e.to_string())?
    {
        return Err(format!(
            "{path:?} is a nested archive: patch the entries inside it"
        ));
    }
    Ok((mount, entry))
}

/// The row `path` names and the mount holding it: while the rest of the path names no entry, the
/// longest leading part of it that names a nested archive is walked into.
fn locate(
    file: &mut File,
    path: &str,
    keys: &GtaViKeys,
    resolver: &NameResolver,
) -> Result<(Gta6Mount, Gta6Entry), String> {
    let mut mount = Gta6Mount::open_root(file, keys).map_err(|e| e.to_string())?;
    mount.archive.resolve_names(resolver);
    let mut rest = path.trim_matches(['/', '\\']);
    loop {
        if let Some(entry) = find_entry(&mount, rest) {
            return Ok((mount, entry));
        }
        let mut step = None;
        for (at, _) in rest.rmatch_indices(['/', '\\']) {
            if let Some(entry) = find_entry(&mount, &rest[..at]) {
                if mount
                    .entry_begins_archive(file, &entry)
                    .map_err(|e| e.to_string())?
                {
                    step = Some((at, entry));
                    break;
                }
            }
        }
        let Some((at, nested)) = step else {
            return Err(format!("no entry {path:?} in the archive"));
        };
        mount = mount
            .open_nested(file, &nested, keys)
            .map_err(|e| e.to_string())?;
        mount.archive.resolve_names(resolver);
        rest = &rest[at + 1..];
    }
}

/// The sentence `rpf9 replace` adds when the body it puts at `path` (entry indices from the top
/// table) would have gone in place; empty otherwise.
pub(crate) fn replace_note(file: &mut File, path: &[u32], body: &[u8], keys: &GtaViKeys) -> String {
    match fits_in_place(file, path, body, keys) {
        Some(true) => WOULD_FIT.to_owned(),
        _ => String::new(),
    }
}

/// Whether `body` at `path` goes in place and changes a chunk; `None` where it cannot be planned.
fn fits_in_place(file: &mut File, path: &[u32], body: &[u8], keys: &GtaViKeys) -> Option<bool> {
    let (&last, nested) = path.split_last()?;
    let mut mount = Gta6Mount::open_root(file, keys).ok()?;
    for &index in nested {
        let entry = mount.archive.entries.get(index as usize)?.clone();
        mount = mount.open_nested(file, &entry, keys).ok()?;
    }
    let patch = BodyPatch {
        base: mount.base,
        entry: last,
        body: body.to_vec(),
    };
    let plan = plan_patch(file, keys, &patch).ok()?;
    Some(plan.chunks.iter().any(|chunk| chunk.changed))
}

// Shared with the `rpf9` tests, which use parts of it this file does not.
#[cfg(test)]
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "rpf9_fixture.rs"]
mod fixture;

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::fixture::{self, Body};
    use super::*;
    use or_io::gta6::hash::name_hash64;

    /// Bytes no DEFLATE level shrinks much.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x9E37_79B9u32;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect()
    }

    fn resolver_of(names: &[&str]) -> NameResolver {
        let mut resolver = NameResolver::new();
        for name in names {
            resolver.insert(name_hash64(name.as_bytes()), *name);
        }
        resolver
    }

    /// A meter that says nothing and is never stopped.
    fn hushed() -> Meter<'static> {
        Meter {
            sink: None,
            live: false,
            stop: None,
            last: String::new(),
            tenth: None,
        }
    }

    #[test]
    fn sizes_are_said_in_binary_units_to_a_tenth() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(5 << 20), "5.0 MiB");
        assert_eq!(size(3 << 30), "3.0 GiB");
    }

    #[test]
    fn off_a_terminal_the_copy_is_said_once_a_tenth() {
        let mut said = Vec::new();
        let mut meter = Meter::new(&mut said, false, false, None);
        for done in 0..=100u64 {
            assert!(meter.writing("b.rpf", done, 100));
        }
        meter.end();
        let said = String::from_utf8(said).expect("text");
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 11, "{said}");
        assert_eq!(lines[0], "writing b.rpf, 0 B of 100 B");
        assert_eq!(lines[1], "writing b.rpf, 10 B of 100 B");
        assert_eq!(lines[10], "writing b.rpf, 100 B of 100 B");
    }

    #[test]
    fn a_patch_says_each_row_it_plans_then_how_far_the_copy_is_ending_at_the_total() {
        let (dir, source, named) = folder_source();
        let folder = dir.path().join("mod");
        put(&folder.join("data/body.bin"), &zeros_then_tail());
        put(
            &folder.join("maps/inner.rpf/data/deep.bin"),
            &zeros_then_tail(),
        );
        let out = dir.path().join("b.rpf");
        let keys = fixture::keys();
        let mut said = Vec::new();
        let mut meter = Meter::new(&mut said, false, false, None);
        let (report, written) = patch_from(
            &source,
            &folder,
            Some(&out),
            false,
            &keys,
            &named,
            &mut meter,
        )
        .expect("it patches");
        meter.end();
        assert!(written, "{report}");

        let said = String::from_utf8(said).expect("text");
        let lines: Vec<String> = said.lines().map(str::to_owned).collect();
        assert!(lines.len() >= 4, "{said}");
        assert_eq!(lines[0], "planning data/body.bin, 1 of 2", "{said}");
        assert_eq!(
            lines[1], "planning maps/inner.rpf/data/deep.bin, 2 of 2",
            "{said}"
        );
        let name = out.display().to_string();
        let total = size(std::fs::metadata(&source).unwrap().len());
        assert_eq!(
            lines[2],
            format!("writing {name}, 0 B of {total}"),
            "{said}"
        );
        let writing = format!("writing {name}, ");
        assert!(lines[2..].iter().all(|l| l.starts_with(&writing)), "{said}");
        assert_eq!(
            lines[lines.len() - 1],
            format!("writing {name}, {total} of {total}"),
            "{said}"
        );
    }

    #[test]
    fn on_a_terminal_the_line_is_rewritten_in_place_and_ended_once() {
        let (dir, source, with) = staged(roomy(), &zeros_then_tail());
        let out = dir.path().join("b.rpf");
        let pairs = [("1".to_owned(), with)];
        let none = NameResolver::new();
        let mut said = Vec::new();
        let mut meter = Meter::new(&mut said, true, false, None);
        patch(
            &source,
            &pairs,
            Some(&out),
            &fixture::keys(),
            &none,
            &mut meter,
        )
        .expect("it patches");
        meter.end();

        let said = String::from_utf8(said).expect("text");
        assert_eq!(said.matches('\n').count(), 1, "{said:?}");
        assert!(said.ends_with('\n'), "{said:?}");
        assert!(said.starts_with("\rplanning 1, 1 of 1"), "{said:?}");
        let total = size(std::fs::metadata(&source).unwrap().len());
        let last = said.rsplit('\r').next().unwrap_or_default().trim_end();
        assert_eq!(
            last,
            format!("writing {}, {total} of {total}", out.display())
        );
    }

    #[test]
    fn quiet_says_nothing_and_still_writes_the_copy() {
        let (dir, source, with) = staged(roomy(), &zeros_then_tail());
        let pairs = [("1".to_owned(), with)];
        let (keys, none) = (fixture::keys(), NameResolver::new());
        for live in [false, true] {
            let out = dir.path().join(format!("b-{live}.rpf"));
            let mut said = Vec::new();
            let mut meter = Meter::new(&mut said, live, true, None);
            patch(&source, &pairs, Some(&out), &keys, &none, &mut meter).expect("it patches");
            meter.end();
            assert!(said.is_empty(), "{:?}", String::from_utf8_lossy(&said));
            assert!(out.exists());
        }
    }

    #[test]
    fn a_stop_ends_the_patch_and_leaves_no_file() {
        let (dir, source, with) = staged(roomy(), &zeros_then_tail());
        let out = dir.path().join("b.rpf");
        let pairs = [("1".to_owned(), with)];
        let stop = Cancel::new();
        stop.set();
        let mut said = Vec::new();
        let mut meter = Meter::new(&mut said, false, false, Some(stop));
        let none = NameResolver::new();
        let refused = patch(
            &source,
            &pairs,
            Some(&out),
            &fixture::keys(),
            &none,
            &mut meter,
        )
        .unwrap_err();
        assert!(refused.contains("stopped"), "{refused}");
        assert!(refused.contains("nothing was written"), "{refused}");
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|n| n.to_string_lossy().starts_with("b.rpf"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// A folder holding `a.rpf`, whose entry 1 is `data/body.bin` with `chunks`, and `body.bin`
    /// holding `with`.
    fn staged(chunks: Vec<(Vec<u8>, bool)>, with: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("a temp dir");
        let source = dir.path().join("a.rpf");
        let archive = fixture::archive(&[
            ("first.bin", Body::Raw(b"one".to_vec())),
            ("data/body.bin", Body::Chunked(chunks)),
        ]);
        std::fs::write(&source, archive).unwrap();
        let body = dir.path().join("body.bin");
        std::fs::write(&body, with).unwrap();
        (dir, source, body)
    }

    fn tail() -> Vec<u8> {
        b"kept".repeat(8)
    }

    /// A first chunk of noise that zeros re-deflate far under, and a stored chunk left as it is.
    fn roomy() -> Vec<(Vec<u8>, bool)> {
        vec![(noise(4096), true), (tail(), false)]
    }

    fn zeros_then_tail() -> Vec<u8> {
        let mut body = vec![0u8; 4096];
        body.extend(tail());
        body
    }

    #[test]
    fn a_patch_that_fits_writes_a_copy_that_reads_back_and_leaves_the_source() {
        let new = zeros_then_tail();
        let (dir, source, with) = staged(roomy(), &new);
        let before = std::fs::read(&source).unwrap();
        let out = dir.path().join("b.rpf");
        let keys = fixture::keys();
        let pairs = [("data/body.bin".to_owned(), with)];
        let report = patch(
            &source,
            &pairs,
            Some(&out),
            &keys,
            &resolver_of(&["data/body.bin"]),
            &mut hushed(),
        )
        .expect("the body goes in place");
        assert!(report.contains(PATCHED), "{report}");
        assert_eq!(std::fs::read(&source).unwrap(), before);

        let bytes = std::fs::read(&out).unwrap();
        let mount = Gta6Mount::open_root(&mut Cursor::new(&bytes[..]), &keys).expect("it reopens");
        let read = mount
            .read_entry(Cursor::new(&bytes[..]), &mount.archive.entries[1])
            .expect("the body reads");
        assert_eq!(read, new);
        assert_eq!(bytes.len(), before.len());
    }

    #[test]
    fn fits_writes_no_file_and_says_what_a_patched_copy_is() {
        let (dir, source, with) = staged(roomy(), &zeros_then_tail());
        let listed = || {
            let mut names: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = listed();
        let pairs = [("1".to_owned(), with)];
        let none = NameResolver::new();
        let (report, all_fit) =
            fits(&source, &pairs, &fixture::keys(), &none, &mut hushed()).expect("it plans");
        assert!(all_fit, "{report}");
        assert!(report.contains("1: fits in place"), "{report}");
        assert!(report.contains("chunk 0: "), "{report}");
        assert!(report.contains("Nothing was written."), "{report}");
        assert!(report.contains(PATCHED), "{report}");
        assert_eq!(listed(), before);
    }

    #[test]
    fn a_body_that_cannot_fit_is_reported_by_fits_and_refused_by_patch() {
        let (dir, source, with) = staged(vec![(vec![0u8; 4096], true)], &noise(4096));
        let keys = fixture::keys();
        let pairs = [("1".to_owned(), with)];
        let none = NameResolver::new();
        let (report, all_fit) =
            fits(&source, &pairs, &keys, &none, &mut hushed()).expect("it plans");
        assert!(!all_fit, "{report}");
        assert!(report.contains("1: does not fit in place: "), "{report}");

        let out = dir.path().join("b.rpf");
        let refused = patch(&source, &pairs, Some(&out), &keys, &none, &mut hushed()).unwrap_err();
        assert!(refused.contains("does not fit in place"), "{refused}");
        assert!(!out.exists());
    }

    #[test]
    fn an_out_equal_to_the_archive_is_refused_and_the_archive_is_untouched() {
        let (_dir, source, with) = staged(roomy(), &zeros_then_tail());
        let before = std::fs::read(&source).unwrap();
        let pairs = [("1".to_owned(), with)];
        let refused = patch(
            &source,
            &pairs,
            Some(&source),
            &fixture::keys(),
            &NameResolver::new(),
            &mut hushed(),
        )
        .unwrap_err();
        assert!(refused.contains("never written"), "{refused}");
        assert_eq!(std::fs::read(&source).unwrap(), before);
    }

    #[test]
    fn a_nested_archive_is_mounted_by_a_recovered_name_that_holds_slashes() {
        let inner = fixture::archive(&[("a.bin", Body::Raw(b"a".to_vec()))]);
        let outer = fixture::archive(&[
            ("top.bin", Body::Raw(b"top".to_vec())),
            ("models/models", Body::Nested(inner)),
        ]);
        let dir = tempfile::tempdir().expect("a temp dir");
        let source = dir.path().join("a.rpf");
        std::fs::write(&source, outer).unwrap();
        let keys = fixture::keys();
        let named = resolver_of(&["models/models"]);
        let mut file = File::open(&source).unwrap();
        let path = ["models".to_owned(), "models".to_owned()];
        let mount = super::super::mount_path(&mut file, &path, &keys, &named).expect("mounted");
        assert!(mount.base > 0, "the nested archive, not the top one");
        let missing = ["models".to_owned()];
        let refused = super::super::mount_path(&mut file, &missing, &keys, &named).unwrap_err();
        assert!(refused.contains("no entry"), "{refused}");
    }

    #[test]
    fn a_nested_row_is_found_by_its_path_through_the_archives() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let source = dir.path().join("a.rpf");
        let inner = fixture::archive(&[
            ("a.bin", Body::Raw(b"a".to_vec())),
            ("data/deep.bin", Body::Chunked(roomy())),
        ]);
        let outer = fixture::archive(&[
            ("top.bin", Body::Raw(b"top".to_vec())),
            ("maps/inner.rpf", Body::Nested(inner)),
        ]);
        std::fs::write(&source, outer).unwrap();
        let keys = fixture::keys();
        let mut file = File::open(&source).unwrap();

        let named = resolver_of(&["maps/inner.rpf", "data/deep.bin"]);
        let (mount, entry) =
            find_row(&mut file, "maps/inner.rpf/data/deep.bin", &keys, &named).expect("found");
        assert!(mount.base > 0);
        assert_eq!(entry.index, 1);

        let hashed = format!("0x{:016x}/1", name_hash64(b"maps/inner.rpf"));
        let (by_hash, entry) =
            find_row(&mut file, &hashed, &keys, &NameResolver::new()).expect("found");
        assert_eq!((by_hash.base, entry.index), (mount.base, 1));

        let refused = find_row(&mut file, "maps/inner.rpf", &keys, &named).unwrap_err();
        assert!(refused.contains("nested archive"), "{refused}");
        assert!(find_row(&mut file, "maps/inner.rpf/missing", &keys, &named).is_err());

        let new = zeros_then_tail();
        let with = dir.path().join("deep.bin");
        std::fs::write(&with, &new).unwrap();
        let out = dir.path().join("b.rpf");
        let pairs = [("maps/inner.rpf/data/deep.bin".to_owned(), with)];
        patch(&source, &pairs, Some(&out), &keys, &named, &mut hushed())
            .expect("the body goes in place");
        let bytes = std::fs::read(&out).unwrap();
        let root = Gta6Mount::open_root(&mut Cursor::new(&bytes[..]), &keys).expect("it reopens");
        let child = root
            .open_nested(
                &mut Cursor::new(&bytes[..]),
                &root.archive.entries[1],
                &keys,
            )
            .expect("the nested table reopens");
        let read = child
            .read_entry(Cursor::new(&bytes[..]), &child.archive.entries[1])
            .expect("the body reads");
        assert_eq!(read, new);
    }

    #[test]
    fn replace_names_patch_only_when_its_change_would_have_fitted() {
        let (_dir, source, _) = staged(roomy(), &[]);
        let keys = fixture::keys();
        let mut file = File::open(&source).unwrap();
        let note = replace_note(&mut file, &[1], &zeros_then_tail(), &keys);
        assert!(note.contains("rpf9 patch"), "{note}");
        let mut longer = zeros_then_tail();
        longer.push(0);
        assert_eq!(replace_note(&mut file, &[1], &longer, &keys), "");
    }

    /// Over the smallest archive at a real build's root that holds one, a clear chunk-tabled row
    /// given its own body fits with every chunk unchanged, and patched with it writes a copy equal
    /// to the source. Install-gated: it needs the key snapshot and the build, and fails where no
    /// root archive of at most 64 MiB holds such a row.
    #[test]
    fn a_gta6_build_row_given_its_own_body_fits_unchanged_and_patches_to_an_equal_copy() {
        const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
        let what = "rpf9 fits and patch over a build's row";
        let env = |var: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.exists())
        };
        let snapshot_env = or_io::container::rpf::GTA6_SNAPSHOT_ENV;
        let (Some(snapshot), Some(build)) = (env(snapshot_env), env(BUILD_ENV)) else {
            or_test_support::skip_install(what, format_args!("set {snapshot_env} and {BUILD_ENV}"));
            return;
        };
        let exe = env(or_io::container::rpf::GTA6_EXE_ENV);
        let keys = crate::gta6_keys::load(Some(&snapshot), exe.as_deref()).expect("the keys open");
        // ⚠ The smallest root archives of the build hold no such row: every row of the smallest is
        // content-ciphered and the next holds only rows with no chunk table. Their root tables are
        // read in size order, which is cheap, and the first archive holding one is taken.
        let mut archives: Vec<(u64, PathBuf)> = crate::rpf9::build_archives(&build)
            .into_iter()
            .filter(|p| p.parent() == Some(build.as_path()))
            .filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p)))
            .filter(|(len, _)| *len <= 64 << 20)
            .collect();
        archives.sort();
        let found = archives.into_iter().find_map(|(_, source)| {
            let mut file = File::open(&source).ok()?;
            let mount = Gta6Mount::open_root(&mut file, &keys).ok()?;
            let row = mount.archive.entries.iter().find_map(|entry| {
                let small = entry.real.is_some_and(|n| n <= 4 << 20);
                let chunked = or_io::container::rpf::gta6_chunk_table::entry_chunks(
                    &mount.archive,
                    entry.index as usize,
                )
                .is_ok_and(|t| t.is_some());
                if !small || !chunked || entry.cipher.is_some() {
                    return None;
                }
                let body = mount.read_entry(&mut file, entry).ok()?;
                Some((entry.index, entry.name64, body))
            });
            row.map(|(index, name64, body)| (source, index, name64, body))
        });
        let Some((source, index, name64, body)) = found else {
            panic!("{what}: no root archive of at most 64 MiB holds a clear chunk-tabled row");
        };
        let dir = tempfile::tempdir().expect("a temp dir");
        let with = dir.path().join("body.bin");
        std::fs::write(&with, &body).unwrap();
        let pairs = [(index.to_string(), with)];
        let resolver = NameResolver::new();
        let (report, all_fit) =
            fits(&source, &pairs, &keys, &resolver, &mut hushed()).expect("it plans");
        assert!(all_fit, "{report}");
        assert!(
            !report.contains(" stored under a "),
            "a chunk changed: {report}"
        );

        let out = dir.path().join("copy.rpf");
        patch(&source, &pairs, Some(&out), &keys, &resolver, &mut hushed()).expect("it patches");
        assert!(std::fs::read(&out).unwrap() == std::fs::read(&source).unwrap());

        // The row given back as a folder, named as `rpf9 extract` names a row with no name.
        let folder = dir.path().join("mod");
        put(&folder.join(format!("hash_{name64:016x}")), &body);
        let (table, all_fit) =
            fits_from(&source, &folder, &keys, &resolver, &mut hushed()).expect("it plans");
        assert!(all_fit, "{table}");
        assert!(table.contains(": fits in place, unchanged"), "{table}");
        let from_out = dir.path().join("from.rpf");
        let (report, written) = patch_from(
            &source,
            &folder,
            Some(&from_out),
            false,
            &keys,
            &resolver,
            &mut hushed(),
        )
        .expect("it patches");
        assert!(written, "{report}");
        assert!(std::fs::read(&from_out).unwrap() == std::fs::read(&source).unwrap());
    }

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// A body of the archive at `bytes`: entry `inner` of the nested archive at top entry `nested`,
    /// or top entry `inner` when `nested` is `None`.
    fn body_of(bytes: &[u8], nested: Option<usize>, inner: usize) -> Vec<u8> {
        let keys = fixture::keys();
        let mut mount = Gta6Mount::open_root(&mut Cursor::new(bytes), &keys).expect("it reopens");
        if let Some(at) = nested {
            let entry = mount.archive.entries[at].clone();
            mount = mount
                .open_nested(&mut Cursor::new(bytes), &entry, &keys)
                .expect("the nested table reopens");
        }
        mount
            .read_entry(Cursor::new(bytes), &mount.archive.entries[inner])
            .expect("the body reads")
    }

    /// `a.rpf` holding `data/body.bin` and `maps/inner.rpf`, whose entry 1 is `data/deep.bin`, both
    /// with room to take [`zeros_then_tail`], and `data/tight.bin`, which takes no noise.
    fn folder_source() -> (tempfile::TempDir, PathBuf, NameResolver) {
        let inner = fixture::archive(&[
            ("a.bin", Body::Raw(b"a".to_vec())),
            ("data/deep.bin", Body::Chunked(roomy())),
        ]);
        let outer = fixture::archive(&[
            ("data/body.bin", Body::Chunked(roomy())),
            ("maps/inner.rpf", Body::Nested(inner)),
            (
                "data/tight.bin",
                Body::Chunked(vec![(vec![0u8; 4096], true)]),
            ),
        ]);
        let dir = tempfile::tempdir().expect("a temp dir");
        let source = dir.path().join("a.rpf");
        std::fs::write(&source, outer).unwrap();
        let names = [
            "data/body.bin",
            "maps/inner.rpf",
            "data/tight.bin",
            "a.bin",
            "data/deep.bin",
        ];
        (dir, source, resolver_of(&names))
    }

    #[test]
    fn a_folder_of_two_edited_rows_patches_both_through_a_nested_archive() {
        let (dir, source, named) = folder_source();
        let folder = dir.path().join("mod");
        let new = zeros_then_tail();
        put(&folder.join("data/body.bin"), &new);
        put(&folder.join("maps/inner.rpf/data/deep.bin"), &new);
        let out = dir.path().join("b.rpf");
        let keys = fixture::keys();

        let (report, written) = patch_from(
            &source,
            &folder,
            Some(&out),
            false,
            &keys,
            &named,
            &mut hushed(),
        )
        .expect("it patches");
        assert!(written, "{report}");
        assert!(
            report.contains("data/body.bin: fits in place, 1 chunk(s) changed"),
            "{report}"
        );
        assert!(
            report.contains("maps/inner.rpf/data/deep.bin: fits in place"),
            "{report}"
        );
        assert!(report.contains("2 row(s) put in place"), "{report}");
        assert!(report.contains(PATCHED), "{report}");

        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(body_of(&bytes, None, 0), new);
        assert_eq!(body_of(&bytes, Some(1), 1), new);
    }

    #[test]
    fn a_file_naming_no_row_is_refused_by_its_name_and_nothing_is_written() {
        let (dir, source, named) = folder_source();
        let folder = dir.path().join("mod");
        put(&folder.join("data/body.bin"), &zeros_then_tail());
        put(&folder.join("data/added.bin"), b"new");
        let out = dir.path().join("b.rpf");
        let keys = fixture::keys();

        let refused = patch_from(
            &source,
            &folder,
            Some(&out),
            true,
            &keys,
            &named,
            &mut hushed(),
        )
        .unwrap_err();
        assert!(refused.contains("added.bin"), "{refused}");
        assert!(refused.contains("adds none"), "{refused}");
        assert!(!out.exists());
        assert!(fits_from(&source, &folder, &keys, &named, &mut hushed()).is_err());
    }

    #[test]
    fn one_unfit_row_stops_the_write_unless_skip_unfit_patches_the_rest() {
        let (dir, source, named) = folder_source();
        let folder = dir.path().join("mod");
        let new = zeros_then_tail();
        put(&folder.join("data/body.bin"), &new);
        put(&folder.join("data/tight.bin"), &noise(4096));
        let keys = fixture::keys();

        let (table, all_fit) =
            fits_from(&source, &folder, &keys, &named, &mut hushed()).expect("it plans");
        assert!(!all_fit, "{table}");
        assert!(
            table.contains("data/body.bin: fits in place, 1 chunk(s) changed"),
            "{table}"
        );
        let tight = table
            .lines()
            .find(|line| line.starts_with("data/tight.bin: does not fit in place: "))
            .unwrap_or_else(|| panic!("no refusal of data/tight.bin: {table}"));
        assert!(tight.contains("-byte stored size"), "{tight}");
        assert!(table.contains("Nothing was written."), "{table}");

        let out = dir.path().join("b.rpf");
        let (report, written) = patch_from(
            &source,
            &folder,
            Some(&out),
            false,
            &keys,
            &named,
            &mut hushed(),
        )
        .expect("it plans");
        assert!(!written, "{report}");
        assert!(report.contains("Nothing was written: 1 row(s)"), "{report}");
        assert!(!out.exists());

        let (report, written) = patch_from(
            &source,
            &folder,
            Some(&out),
            true,
            &keys,
            &named,
            &mut hushed(),
        )
        .expect("it patches");
        assert!(written, "{report}");
        assert!(report.contains("1 row(s) put in place"), "{report}");
        assert!(
            report.contains("Not patched, as they do not fit in place: data/tight.bin"),
            "{report}"
        );
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(body_of(&bytes, None, 0), new);
        assert_eq!(body_of(&bytes, None, 2), vec![0u8; 4096]);
    }

    #[test]
    fn a_nested_archive_extracted_whole_is_left_only_while_unchanged() {
        let (dir, source, named) = folder_source();
        let folder = dir.path().join("mod");
        put(&folder.join("data/body.bin"), &zeros_then_tail());
        let whole = folder.join("maps/inner.rpf");
        let keys = fixture::keys();
        let mut file = File::open(&source).unwrap();
        let mount = Gta6Mount::open_root(&mut file, &keys).unwrap();
        let nested = mount.archive.entries[1].clone();
        super::super::write_nested(&mount, &mut file, &nested, &whole).expect("extracted");

        let (table, all_fit) =
            fits_from(&source, &folder, &keys, &named, &mut hushed()).expect("it plans");
        assert!(all_fit, "{table}");
        assert!(
            table.contains("maps/inner.rpf: an unchanged nested archive"),
            "{table}"
        );

        let mut changed = std::fs::read(&whole).unwrap();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        std::fs::write(&whole, changed).unwrap();
        let (table, all_fit) =
            fits_from(&source, &folder, &keys, &named, &mut hushed()).expect("it plans");
        assert!(!all_fit, "{table}");
        assert!(
            table.contains("maps/inner.rpf: does not fit in place: a nested archive changed"),
            "{table}"
        );
    }

    #[test]
    fn from_takes_no_pairs_and_skip_unfit_is_only_for_patch_from() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let both = args(&["a.rpf", "--from", "d", "--entry", "1", "--with", "x"]);
        assert_eq!(run("fits", &both), ExitCode::from(2));
        let skip = args(&["a.rpf", "--from", "d", "--skip-unfit"]);
        assert_eq!(run("fits", &skip), ExitCode::from(2));
        let skip_pairs = args(&["a.rpf", "--entry", "1", "--with", "x", "--skip-unfit"]);
        assert_eq!(run("patch", &skip_pairs), ExitCode::from(2));
    }

    #[test]
    fn an_entry_without_its_with_is_a_usage_error() {
        let args: Vec<String> = ["a.rpf", "--entry", "1", "--out", "b.rpf"]
            .map(String::from)
            .to_vec();
        assert_eq!(run("patch", &args), ExitCode::from(2));
        let args: Vec<String> = ["a.rpf", "--entry", "1", "--with", "x", "--out", "b.rpf"]
            .map(String::from)
            .to_vec();
        assert_eq!(run("fits", &args), ExitCode::from(2));
    }
}
