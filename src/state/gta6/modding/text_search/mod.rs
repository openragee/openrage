//! Every text table of a GTA VI install searched from a text table's document, as a job the list
//! shows and stops: the keys a label, a hash or words find, each with its text in every language
//! that holds it, and one key edited in several languages saved, each language into its own row,
//! as a new copy of each archive: patched where every table fits its row, else rebuilt.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use or_io::container::rpf::{
    write_rpf9_resource, GtaViKeys, NameResolver, Rpf9ArchiveWriter, Rpf9Form, Rpf9Place,
    Rpf9Sections,
};
use or_io::gta6::text::{TextItem, TextQuery};
use or_io::gta6::text_language::{read_table, tables_of, LanguageTable};
use or_job::{Cancel, Progress};

use crate::state::jobs::{file_name, JobKind, Outcome, RunningJob, Then};
use crate::state::rpf9_scan::{body_path, rpf9_table, scanned_body, View};
use crate::state::rpf_archive_open::tree_verbs::{
    as_read_said, patched_said, plan_save, with_kept, write_planned, Found as RowAt, Replaced,
    Saved,
};
use crate::state::{AppState, DocumentId, GateOutcome};

/// The most bytes a text table read by the search inflates to.
const LIMIT: u64 = 256 << 20;
/// The most keys a search keeps: a common word finds more than a list is read for.
pub(crate) const MOST_KEYS: usize = 2_000;

/// One table's text of a key found.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    pub language: String,
    pub archive: PathBuf,
    pub table: LanguageTable,
    pub text: String,
    /// Whether the key holds grammatical variants, whose forms are edited in the table itself.
    pub variants: bool,
    /// The text the view changed it to, still to be saved.
    pub edit: Option<String>,
}

/// A key found, with a line per table that holds it.
#[derive(Debug, Clone)]
pub(crate) struct Group {
    pub key: u32,
    pub lines: Vec<Line>,
}

/// What the last search found, and how it ended.
#[derive(Debug, Default)]
pub(crate) struct Searched {
    pub query: String,
    pub root: PathBuf,
    pub groups: Vec<Group>,
    pub tables: usize,
    pub refused: usize,
    /// Whether more keys were found than [`MOST_KEYS`].
    pub cut: bool,
    /// How the search ended; `None` while it runs.
    pub ended: Option<Result<(), String>>,
    stopped: bool,
    said: bool,
}

/// The search or save running, as the job list draws it.
struct Running {
    doing: String,
    cancel: Cancel,
    progress: Progress,
}

/// Per-session text search & text edit save state.
#[derive(Clone, Default)]
pub(super) struct TextSearchCache {
    running: std::sync::Arc<Mutex<Option<Running>>>,
    found: std::sync::Arc<Mutex<Option<Searched>>>,
    /// How each archive of a save of edits ended, said once by the poll.
    saved: std::sync::Arc<Mutex<Vec<Result<String, String>>>>,
    /// The body a line opened and the key to show in it, until its view is drawn.
    focus: std::sync::Arc<Mutex<Option<(PathBuf, u32)>>>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why a search or a save is not started while one runs.
fn busy() -> String {
    tr!("A search or a save of the GTA VI texts runs: stop it first").to_string()
}

/// What the last search found, which the view reads and edits.
pub(crate) fn found(modding: &super::ModdingSession) -> MutexGuard<'_, Option<Searched>> {
    lock(&modding.text_search.found)
}

/// Whether a search or a save runs.
pub(crate) fn running(modding: &super::ModdingSession) -> bool {
    lock(&modding.text_search.running).is_some()
}

/// The key to show in the body opened at `path`, once: the one the line that opened it holds.
pub(crate) fn take_focus(modding: &super::ModdingSession, path: &Path) -> Option<u32> {
    let mut focus = lock(&modding.text_search.focus);
    let key = focus
        .as_ref()
        .filter(|(at, _)| at == path)
        .map(|(_, key)| *key)?;
    *focus = None;
    Some(key)
}

/// The search or save running, as the job list draws it.
pub(in crate::state) fn job(modding: &super::ModdingSession) -> Option<RunningJob> {
    let running = lock(&modding.text_search.running);
    let run = running.as_ref()?;
    let now = run.progress.snapshot();
    Some(RunningJob {
        kind: JobKind::TextSearch,
        doing: run.doing.clone(),
        fraction: (now.total > 0).then(|| now.fraction()),
        detail: now.item,
        stopping: run.cancel.is_set(),
    })
}

/// Ask the search or save running to stop: it ends at the next table.
pub(in crate::state) fn stop(modding: &super::ModdingSession) {
    if let Some(run) = lock(&modding.text_search.running).as_ref() {
        run.cancel.set();
    }
}

/// The languages a change set registers, as the dialogue index read them; none where it has not.
fn registered_languages(audio: &crate::state::gta6::audio::AudioSession) -> Vec<String> {
    let languages = crate::state::gta6_dialogue::lines(audio).languages();
    languages
        .into_iter()
        .filter(|l| !l.starts_with('#'))
        .collect()
}

/// The texts of `item` as a line shows them: its text, or its forms between bars.
fn shown(item: &TextItem) -> (String, bool) {
    match item {
        TextItem::Text(t) => (t.clone(), false),
        TextItem::Variants(v) => {
            let forms: Vec<&str> = v.forms.iter().map(|f| f.text.as_str()).collect();
            (forms.join(" | "), true)
        }
    }
}

/// The keys `query` finds in the text tables of `archives`, at most `most`, each with a line per
/// table that holds it; the tables are read twice, for the keys and then for their texts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search_archives(
    archives: &[PathBuf],
    query: &TextQuery,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    registered: &[String],
    most: usize,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<Searched, String> {
    let stopped = || tr!("Stopped before it finished").to_string();
    let mut searched = Searched::default();
    let mut listed: Vec<(&PathBuf, Vec<LanguageTable>)> = Vec::new();
    for (n, path) in archives.iter().enumerate() {
        if cancel.is_set() {
            return Err(stopped());
        }
        progress.now_on(file_name(path));
        progress.reached(n as u64, archives.len() as u64 * 3);
        let Ok(mut file) = File::open(path) else {
            searched.refused += 1;
            continue;
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase());
        let root = stem.unwrap_or_default();
        let stop = || cancel.is_set();
        match tables_of(&mut file, keys, resolver, registered, &root, &stop) {
            Ok(found) => {
                searched.refused += found.refused;
                listed.push((path, found.tables));
            }
            Err(_) => searched.refused += 1,
        }
    }
    let tables: usize = listed.iter().map(|(_, t)| t.len()).sum();
    searched.tables = tables;
    let total = (archives.len() + 2 * tables) as u64;
    let mut done = archives.len() as u64;
    let mut wanted: BTreeSet<u32> = BTreeSet::new();
    let mut lines: BTreeMap<u32, Vec<Line>> = BTreeMap::new();
    for pass in 0..2 {
        for (path, held) in &listed {
            let Ok(mut file) = File::open(path) else {
                searched.refused += usize::from(pass == 0);
                continue;
            };
            for table in held {
                if cancel.is_set() {
                    return Err(stopped());
                }
                progress.now_on(format!("{} {}", file_name(path), table.path));
                progress.reached(done, total);
                done += 1;
                let Ok((text, _)) = read_table(&mut file, keys, table, LIMIT) else {
                    searched.refused += usize::from(pass == 0);
                    continue;
                };
                for e in &text.entries {
                    if pass == 0 && query.finds(e) {
                        if wanted.len() < most {
                            wanted.insert(e.key);
                        } else if !wanted.contains(&e.key) {
                            searched.cut = true;
                        }
                    } else if pass == 1 && wanted.contains(&e.key) {
                        let (said, variants) = shown(&e.item);
                        lines.entry(e.key).or_default().push(Line {
                            language: table.language.clone(),
                            archive: (*path).clone(),
                            table: table.clone(),
                            text: said,
                            variants,
                            edit: None,
                        });
                    }
                }
            }
        }
    }
    progress.reached(total, total);
    searched.groups = (lines.into_iter())
        .map(|(key, mut lines)| {
            lines.sort_by(|a, b| (&a.language, &a.archive).cmp(&(&b.language, &b.archive)));
            Group { key, lines }
        })
        .collect();
    Ok(searched)
}

/// One key's new text in one table.
#[derive(Debug, Clone)]
pub(crate) struct Edit {
    pub archive: PathBuf,
    pub table: LanguageTable,
    pub key: u32,
    pub text: String,
}

/// A name in `folder` for the copy of `archive` that no file holds yet.
fn new_copy(folder: &Path, archive: &Path) -> PathBuf {
    let stem = (archive.file_stem()).map_or_else(|| "archive".into(), |s| s.to_string_lossy());
    let mut n = 1;
    loop {
        let name = match n {
            1 => format!("{stem}_text.rpf"),
            _ => format!("{stem}_text_{n}.rpf"),
        };
        let path = folder.join(name);
        if !path.exists() {
            return path;
        }
        n += 1;
    }
}

/// The copy an archive's edits were written into and how, or why they were not.
type Written = Result<(PathBuf, Saved), String>;
/// A table and the edits of its keys, each a key hash and its new text.
type Edited<'a> = (&'a LanguageTable, Vec<(u32, &'a str)>);

/// Each archive's `edits` written into a new copy of it in `folder`, each table into its own row:
/// a patched copy where every table fits its row's chunks, else a rebuilt archive; the copy and
/// how it was written, or why it was not, per archive.
pub(crate) fn write_edits(
    edits: &[Edit],
    folder: &Path,
    keys: &GtaViKeys,
) -> Vec<(PathBuf, Written)> {
    let mut by_archive: BTreeMap<&Path, Vec<&Edit>> = BTreeMap::new();
    for edit in edits {
        by_archive.entry(&edit.archive).or_default().push(edit);
    }
    (by_archive.into_iter())
        .map(|(archive, edits)| {
            let written = write_archive(archive, &edits, folder, keys);
            (archive.to_path_buf(), written)
        })
        .collect()
}

fn write_archive(archive: &Path, edits: &[&Edit], folder: &Path, keys: &GtaViKeys) -> Written {
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    // Each table's edits, by its row: a key edited twice keeps the last.
    let mut tables: BTreeMap<(u64, u32), Edited<'_>> = BTreeMap::new();
    for edit in edits {
        let t = &edit.table;
        let held = tables.entry((t.base, t.entry)).or_insert((t, Vec::new()));
        held.1.push((edit.key, edit.text.as_str()));
    }
    let (mut rows, mut writer) = (Vec::new(), Rpf9ArchiveWriter::new());
    for (table, changes) in tables.values() {
        let refused = |e: String| format!("{}: {e}", table.path);
        let (mut text, section) =
            read_table(&mut file, keys, table, LIMIT).map_err(|e| refused(e.to_string()))?;
        for (key, new) in changes {
            text.set_text(*key, new)
                .map_err(|e| refused(e.to_string()))?;
        }
        let rewritten = text.rewrite(&section).map_err(|e| refused(e.to_string()))?;
        let loose = write_rpf9_resource(&Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section: rewritten.section,
            physical: Vec::new(),
        })
        .map_err(|e| refused(e.to_string()))?;
        writer.replace_resource(&table.chain, loose.clone(), None);
        rows.push(Replaced {
            name: format!("{} ({})", table.path, table.language),
            at: RowAt {
                chain: table.chain.clone(),
                headerless: true,
                base: table.base,
                real: None,
            },
            body: loose,
        });
    }
    drop(file);
    let planned = plan_save(archive, keys, &rows, Vec::new(), writer)?;
    let out = new_copy(folder, archive);
    let saved = write_planned(archive, &out, keys, &planned)?;
    Ok((out, saved))
}

/// What a copy at `out` written as `saved` is, in one sentence.
fn saved_said(out: &Path, saved: &Saved) -> String {
    let file = out.display().to_string();
    match saved {
        Saved::AsRead => as_read_said(&file),
        Saved::Patched => patched_said(&file),
        Saved::Rebuilt { kept, .. } => with_kept(
            tr!(
                "{file} is a rebuilt archive with the edited texts, which the game refuses because only its maker can sign the table it changed.",
                file = file
            ),
            kept,
        ),
    }
}

impl AppState {
    /// The install the text table `doc_id` was read from: the nearest folder above its archive
    /// that holds GTA VI, else the archive's own folder.
    pub(crate) fn text_install_root(&self, doc_id: DocumentId) -> Option<PathBuf> {
        let path = self.document(doc_id)?.path.as_deref()?;
        let (archive, _) = scanned_body(path)?;
        let is_gta_vi = |dir: &Path| {
            or_title::Game::detect_from_root(dir).is_some_and(crate::state::gta_vi::read_by_scan)
        };
        let install = archive.ancestors().skip(1).find(|&dir| is_gta_vi(dir));
        install.or(archive.parent()).map(Path::to_path_buf)
    }

    /// Search every text table of the install the text table `doc_id` was read from for `query`,
    /// on a worker, as a job the list shows and stops.
    pub(crate) fn search_gta6_texts(
        &mut self,
        doc_id: DocumentId,
        query: &str,
    ) -> Result<(), String> {
        if running(&self.gta6.modding) {
            return Err(busy());
        }
        let parsed = TextQuery::new(query);
        if parsed.is_empty() {
            return Err(tr!("Type a label, a hash or words to find").to_string());
        }
        let root = self.text_install_root(doc_id).ok_or_else(|| {
            let why = tr!(
                "This table was not read out of a GTA VI archive, so there is no install to search"
            );
            why.to_string()
        })?;
        let registered = registered_languages(&self.gta6.audio);
        let cache = self.gta6.modding.text_search.clone();
        *lock(&cache.found) = Some(Searched {
            query: query.trim().to_string(),
            root: root.clone(),
            ..Searched::default()
        });
        let (cancel, progress) = (Cancel::new(), Progress::new());
        *lock(&cache.running) = Some(Running {
            doing: tr!(
                "Searching every GTA VI text table under {folder}",
                folder = root.display()
            ),
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        let rpf9 = self.gta6.rpf9.clone();
        std::thread::spawn(move || {
            // A panic still ends the job, or the view waits on it for ever.
            let ran = std::panic::catch_unwind(AssertUnwindSafe(|| {
                let keys = rpf9_table::keys(&rpf9)?;
                let resolver = rpf9_table::resolver();
                let archives = or_title::install::gta6_files::list(&root).archive_paths();
                let (most, stop, tick) = (MOST_KEYS, &cancel, &progress);
                search_archives(
                    &archives,
                    &parsed,
                    &keys,
                    &resolver,
                    &registered,
                    most,
                    stop,
                    tick,
                )
            }))
            .unwrap_or_else(|_| Err(tr!("It stopped on an internal error").to_string()));
            if let Some(held) = lock(&cache.found).as_mut() {
                held.stopped = cancel.is_set();
                match ran {
                    Ok(searched) => {
                        held.groups = searched.groups;
                        held.tables = searched.tables;
                        held.refused = searched.refused;
                        held.cut = searched.cut;
                        held.ended = Some(Ok(()));
                    }
                    Err(why) => held.ended = Some(Err(why)),
                }
            }
            *lock(&cache.running) = None;
        });
        Ok(())
    }

    /// Open the table `line` names, showing the key `key` once its view is drawn.
    pub(crate) fn open_gta6_text_line(&mut self, line: &Line, key: u32) {
        let table = &line.table;
        let place = Rpf9Place {
            file: line.archive.clone(),
            base: table.base,
            offset: table.offset,
            entry: table.entry,
            ciphered: table.ciphered,
        };
        let path = body_path(&line.archive, table.offset, View::Bytes);
        let rpf9 = self.gta6.rpf9.clone();
        crate::state::rpf_archive_open::tree_open::leave(
            &self.gta6.rpf9,
            &path,
            &place,
            table.start,
            move || rpf9_table::keys(&rpf9),
            None,
        );
        *lock(&self.gta6.modding.text_search.focus) = Some((path.clone(), key));
        self.load_file(path);
    }

    /// Save every edited line of the last search into new copies of their archives in `folder`, on
    /// a worker: each table into its own row, each archive into one copy. `Err` says why it did not
    /// start, except a refusal of the write gate, which says so itself.
    pub(crate) fn save_gta6_text_edits(&mut self, folder: PathBuf) -> Result<(), String> {
        if running(&self.gta6.modding) {
            return Err(busy());
        }
        let searched = found(&self.gta6.modding).as_ref().map(|s| s.root.clone());
        // ⚠ The folder searched is the game's even with no title's marker, which the gate cannot see.
        if searched.is_some_and(|root| super::mod_package::inside(&root, &folder)) {
            return Err(super::mod_package::in_game_folder(&folder));
        }
        let edits: Vec<Edit> = (found(&self.gta6.modding)
            .as_ref()
            .map(|s| s.groups.as_slice())
            .unwrap_or_default())
        .iter()
        .flat_map(|g| g.lines.iter().map(move |l| (g.key, l)))
        .filter_map(|(key, l)| {
            let text = l.edit.clone().filter(|t| *t != l.text)?;
            Some(Edit {
                archive: l.archive.clone(),
                table: l.table.clone(),
                key,
                text,
            })
        })
        .collect();
        if edits.is_empty() {
            return Err(tr!("No text of the keys found is edited").to_string());
        }
        match self.gate_permits(Some(&folder)) {
            GateOutcome::Proceed => {}
            GateOutcome::Refused => return Ok(()),
            GateOutcome::Confirm(_) => return Err(super::mod_package::in_game_folder(&folder)),
        }
        let cache = self.gta6.modding.text_search.clone();
        let (cancel, progress) = (Cancel::new(), Progress::new());
        *lock(&cache.running) = Some(Running {
            doing: tr!("Saving the edited GTA VI texts into new copies of their archives")
                .to_string(),
            cancel,
            progress,
        });
        let rpf9 = self.gta6.rpf9.clone();
        std::thread::spawn(move || {
            let written = std::panic::catch_unwind(AssertUnwindSafe(|| {
                let keys = rpf9_table::keys(&rpf9)?;
                Ok::<_, String>(write_edits(&edits, &folder, &keys))
            }))
            .unwrap_or_else(|_| Err(tr!("It stopped on an internal error").to_string()));
            let mut said = Vec::new();
            match written {
                Ok(archives) => {
                    for (archive, ended) in archives {
                        match ended {
                            Ok((out, saved)) => {
                                saved_edits(&cache, &archive, &edits);
                                said.push(Ok(saved_said(&out, &saved)));
                            }
                            Err(why) => said.push(Err(tr!(
                                "The texts of {file} were not saved: {reason}",
                                file = file_name(&archive),
                                reason = why
                            ))),
                        }
                    }
                }
                Err(why) => said.push(Err(why)),
            }
            lock(&cache.saved).extend(said);
            *lock(&cache.running) = None;
        });
        Ok(())
    }

    /// Say in the job list how the last search ended, once, and each save of edits in a toast.
    pub(in crate::state) fn poll_gta6_text_search(&mut self) {
        let told = {
            let mut found = found(&self.gta6.modding);
            match found.as_mut() {
                Some(s) if !s.said && s.ended.is_some() => {
                    s.said = true;
                    Some((s.ended.clone(), s.stopped, s.groups.len(), s.tables))
                }
                _ => None,
            }
        };
        if let Some((ended, stopped, keys, tables)) = told {
            let (outcome, said) = match ended {
                _ if stopped => (
                    Outcome::Stopped(Then::Nothing),
                    tr!("Stopped before it finished").to_string(),
                ),
                Some(Err(why)) => (Outcome::Failed, why),
                _ => (
                    Outcome::Done(Then::Nothing),
                    tr!(
                        "{keys} keys found in {tables} GTA VI text tables",
                        keys = keys,
                        tables = tables
                    ),
                ),
            };
            self.jobs.record(JobKind::TextSearch, outcome, said);
        }
        let saved: Vec<Result<String, String>> =
            std::mem::take(&mut *lock(&self.gta6.modding.text_search.saved));
        for said in saved {
            match said {
                Ok(said) => self.show_toast(said),
                Err(why) => self.show_error_toast(why),
            }
        }
    }
}

/// The lines of `archive` saved as `edits` wrote them: each takes the text written, and keeps an
/// edit typed since that differs from it.
fn saved_edits(cache: &TextSearchCache, archive: &Path, edits: &[Edit]) {
    let mut found = lock(&cache.found);
    let Some(searched) = found.as_mut() else {
        return;
    };
    for group in &mut searched.groups {
        let key = group.key;
        for line in group.lines.iter_mut().filter(|l| l.archive == archive) {
            let written = edits.iter().rev().find(|e| {
                e.archive == archive
                    && e.key == key
                    && (e.table.base, e.table.entry) == (line.table.base, line.table.entry)
            });
            if let Some(written) = written {
                if line.edit.as_deref() == Some(written.text.as_str()) {
                    line.edit = None;
                }
                line.text = written.text.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests;
