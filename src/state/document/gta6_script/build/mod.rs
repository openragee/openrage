//! A project built from every program of the GTA VI archive a script was read from, and written
//! as the names folder's `project.json`, which every script opened after it is decompiled with.

use std::cmp::Reverse;
use std::fs::File;
use std::io::Read as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use or_io::container::rpf::{Gta6Mount, GtaViKeys, RPF9_MAGIC};
use or_io::gta6::script::lift::Progress;
use or_io::gta6::script::par;
use or_io::gta6::script::program::Program;
use or_io::gta6::script::project::{index, signatures};
use or_io::gta6::script::{Names, Project};

use super::lists::PROJECT_FILE;

/// The nested archives followed below the archive: a ring of them must end.
const MAX_DEPTH: usize = 8;

/// The file a project is written to before it takes the place of the one there; the folder's reader passes over a name with a leading dot.
const PART_FILE: &str = ".project.json.part";

/// Held while a project is written: two builds at once would write one part file.
#[derive(Clone, Default)]
pub(in super::super) struct BuildState {
    writing: Arc<Mutex<()>>,
}

/// How far a build has come, as the thread doing it says.
#[derive(Debug, Default)]
pub struct Building {
    found: AtomicUsize,
    read: AtomicUsize,
    all: AtomicUsize,
    built: AtomicBool,
}

impl Building {
    /// The programs found in the archive so far.
    pub fn found(&self) -> usize {
        self.found.load(Ordering::Relaxed)
    }

    /// The reads of a program for the project done so far.
    pub fn read(&self) -> usize {
        self.read.load(Ordering::Relaxed)
    }

    /// The reads of a program the project takes, a first and one a reading for each program found; 0 until every program is found.
    pub fn all(&self) -> usize {
        self.all.load(Ordering::Relaxed)
    }

    /// Whether the project is written.
    pub fn built(&self) -> bool {
        self.built.load(Ordering::Relaxed)
    }
}

/// Whether the file at `path` starts as a GTA VI archive does.
pub(super) fn is_archive(path: &Path) -> bool {
    let mut head = [0u8; 4];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut head));
    read.is_ok() && head == RPF9_MAGIC.to_le_bytes()
}

/// Builds the project of every program of the archive at `archive` and writes it into `folder` as `project.json`, in place of the one there; the file written.
// ⚠ A worker's call, never the UI thread's: every enciphered entry is deciphered to tell.
pub(super) fn build(
    state: &BuildState,
    rpf9: &crate::state::rpf::Rpf9Session,
    archive: &Path,
    folder: &Path,
    building: &Building,
    progress: &Progress,
) -> Result<PathBuf, String> {
    let keys = crate::state::rpf9_scan::rpf9_table::keys(rpf9)?;
    let (bodies, unread) = programs(archive, &keys, building, progress)?;
    // The natives lists the names folder holds, whose word types what they state, graded so.
    let shipped = or_io::container::rpf::shipped_script_names_dir();
    let mut names = super::lists::supplied_over(shipped.as_deref(), Some(folder)).names;
    let built = Built {
        unread,
        names: &names,
    };
    let project = project_of(&bodies, built, building, progress)?;
    // ⚠ A stop asked while the project settles or is saved still writes nothing.
    if progress.stopped() {
        return Err(stopped());
    }
    let parsed: Vec<Program> = bodies
        .iter()
        .filter_map(|bytes| Program::read(bytes).ok())
        .collect();
    let derived = or_io::gta6::script::names::slots::derive(
        &mut names,
        parsed.iter(),
        &project,
        &or_io::gta6::script::Options::default(),
    );
    if progress.stopped() {
        return Err(stopped());
    }
    let bytes = index::save(&project).map_err(|e| e.to_string())?;
    if progress.stopped() {
        return Err(stopped());
    }
    let written = put(state, folder, &bytes)?;
    if derived.named > 0 || !names.methods.is_empty() {
        let slots = or_io::gta6::script::names::slots::table(&names);
        let _ = put_file(
            state,
            folder,
            "slot-names.tsv",
            ".slot-names.tsv.part",
            slots.as_bytes(),
        );
    }
    building.built.store(true, Ordering::Relaxed);
    Ok(written)
}

/// What a build stopped by its user ends with.
fn stopped() -> String {
    tr!("the build was stopped").to_string()
}

/// A walk of an archive and those nested in it, and the programs it found.
struct Walk<'a> {
    file: File,
    keys: &'a GtaViKeys,
    building: &'a Building,
    progress: &'a Progress,
    bodies: Vec<Vec<u8>>,
    /// Whether an entry did not decipher, a nested archive did not open, or a body that starts as a program does did not read.
    unread: bool,
}

impl Walk<'_> {
    /// Keeps each enciphered entry of `mount` that deciphers to a program, and walks each archive nested in it to `depth` levels.
    // Recursion ends at `depth`, which starts at `MAX_DEPTH`.
    fn walk(&mut self, mount: &Gta6Mount, depth: usize) {
        for entry in &mount.archive.entries {
            if self.progress.stopped() {
                return;
            }
            if entry.cipher.is_some() {
                // An entry that does not decipher, or is no program, is no part of the project.
                let read = mount.read_entry_decrypted(&mut self.file, entry, self.keys);
                match read {
                    Ok(bytes) if bytes.starts_with(&[0; 8]) => match Program::read(&bytes) {
                        Ok(_) => {
                            self.building.found.fetch_add(1, Ordering::Relaxed);
                            self.bodies.push(bytes);
                        }
                        Err(_) => self.unread = true,
                    },
                    Ok(_) => {}
                    Err(_) => self.unread = true,
                }
            } else if depth > 0 {
                let nested = mount.entry_begins_archive(&mut self.file, entry);
                if !nested.unwrap_or(false) {
                    continue;
                }
                match mount.open_nested(&mut self.file, entry, self.keys) {
                    Ok(nested) => self.walk(&nested, depth - 1),
                    Err(_) => self.unread = true,
                }
            }
        }
    }
}

/// The body of each program of the archive at `archive` and of the archives nested in it, in the order of their entries, and whether some entry did not read.
fn programs(
    archive: &Path,
    keys: &GtaViKeys,
    building: &Building,
    progress: &Progress,
) -> Result<(Vec<Vec<u8>>, bool), String> {
    let mut file = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mount = Gta6Mount::open_root(&mut file, keys).map_err(|e| e.to_string())?;
    let mut walk = Walk {
        file,
        keys,
        building,
        progress,
        bodies: Vec::new(),
        unread: false,
    };
    walk.walk(&mount, MAX_DEPTH);
    match progress.stopped() {
        true => Err(stopped()),
        false => Ok((walk.bodies, walk.unread)),
    }
}

/// What a build of a project is told beside the programs: whether an entry of the archive did not read, and the lists of the names folder.
#[derive(Clone, Copy)]
struct Built<'a> {
    unread: bool,
    names: &'a Names,
}

/// The project of the programs `bodies` are, as an export builds it: what they state of each other, the natives lists' word on what natives yield, then what their code shows once that is settled.
// ⚠ A program whose part does not read, or faults, gives the project only that its code may call
// anything; the rest are read. Slot names are derived and written beside `project.json` in `build`.
fn project_of(
    bodies: &[Vec<u8>],
    built: Built<'_>,
    building: &Building,
    progress: &Progress,
) -> Result<Project, String> {
    if bodies.is_empty() {
        return Err(tr!("no entry of this archive is a GTA VI program").to_string());
    }
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    par::pooled(threads, || {
        pooled_project_of(bodies, built, building, progress)
    })
}

/// [`project_of`] on the threads of the pool it runs in.
fn pooled_project_of(
    bodies: &[Vec<u8>],
    built: Built<'_>,
    building: &Building,
    progress: &Progress,
) -> Result<Project, String> {
    building
        .all
        .store(bodies.len() * (1 + index::READINGS), Ordering::Relaxed);
    let tables = index::tables(bodies.iter().map(Vec::as_slice));
    let table_index = or_io::gta6::script::lift::Index::of(tables.project());
    let parts = each(bodies, building, progress, |bytes| {
        let mut program = or_io::gta6::script::program::Program::read(bytes).ok()?;
        Some(index::of_program_in_program(
            &mut program,
            &tables,
            &table_index,
        ))
    });
    drop(table_index);
    if progress.stopped() {
        return Err(stopped());
    }
    let mut whole = Vec::with_capacity(parts.len());
    for (part, bytes) in parts.into_iter().zip(bodies) {
        let part = part.or_else(|| {
            catch_unwind(AssertUnwindSafe(|| index::unread_part(bytes)))
                .ok()
                .flatten()
        });
        whole.extend(part);
    }
    // ⚠ An entry that did not read may be a program that calls or stores into any other.
    if built.unread {
        let programs: Vec<u32> = (whole.iter())
            .flat_map(|part| part.programs.keys().copied())
            .collect();
        whole.push(index::unread_entry(&programs));
    }
    let mut project = index::merge(whole);
    signatures::state_natives(&mut project, built.names);
    for _ in 0..index::READINGS {
        let reading = index::for_reading(&project);
        let reading_index = or_io::gta6::script::lift::Index::of(&reading);
        let typed = each(bodies, building, progress, |bytes| {
            index::typed_part_with_index(
                bytes,
                &tables,
                &reading,
                &project,
                built.names,
                &reading_index,
            )
            .ok()
        });
        drop(reading_index);
        drop(reading);
        if progress.stopped() {
            return Err(stopped());
        }
        index::refine(&mut project, typed.into_iter().flatten().collect());
    }
    if built.unread {
        index::left_unread(&mut project);
    }
    project.trim_scratch();
    Ok(project)
}

/// What `work` gives of each body, in their order, the largest started first on the threads of the pool the caller runs in, else one after another; a body whose work faults gives `None`, and so does each body left once a stop is asked.
fn each<T: Send>(
    bodies: &[Vec<u8>],
    building: &Building,
    progress: &Progress,
    work: impl Fn(&[u8]) -> Option<T> + Sync,
) -> Vec<Option<T>> {
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    // Stable, so that bodies of one size keep their own order.
    order.sort_by_key(|n| Reverse(bodies.get(*n).map_or(0, Vec::len)));
    let made = par::map(order.clone(), |n| {
        let made = match (bodies.get(n), progress.stopped()) {
            (Some(bytes), false) => catch_unwind(AssertUnwindSafe(|| work(bytes)))
                .ok()
                .flatten(),
            _ => None,
        };
        building.read.fetch_add(1, Ordering::Relaxed);
        made
    });
    let mut placed: Vec<Option<T>> = (0..bodies.len()).map(|_| None).collect();
    for (n, made) in order.into_iter().zip(made) {
        if let Some(place) = placed.get_mut(n) {
            *place = made;
        }
    }
    placed
}

/// Writes `bytes` into `folder` as `project.json` in place of the one there, through a file the folder's reader passes over, so that no reader sees half of it.
fn put(state: &BuildState, folder: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    put_file(state, folder, PROJECT_FILE, PART_FILE, bytes)
}

/// Writes `bytes` into `folder` as `name` atomically via `part`.
fn put_file(
    state: &BuildState,
    folder: &Path,
    name: &str,
    part_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let _writing = state.writing.lock().unwrap_or_else(PoisonError::into_inner);
    let failed = |at: &Path, e: std::io::Error| format!("{}: {e}", at.display());
    std::fs::create_dir_all(folder).map_err(|e| failed(folder, e))?;
    let (part, file) = (folder.join(part_name), folder.join(name));
    std::fs::write(&part, bytes).map_err(|e| failed(&part, e))?;
    if let Err(e) = std::fs::rename(&part, &file) {
        let _ = std::fs::remove_file(&part);
        return Err(failed(&file, e));
    }
    Ok(file)
}

#[cfg(test)]
mod tests;
