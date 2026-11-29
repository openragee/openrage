//! The index of a folder on disk kept between runs under the configuration folder, so the next
//! start lists every file before an archive is opened; an archive is read again only when its size
//! or the hash of its table differs from what was kept.
//!
//! ⚠ Refused whole, and the folder walked again, when its format, its folder or whether keys were
//! held differ, or a line does not read: a kept index is never taken in part. One save writes at a
//! time, to a partial file renamed into place, and one asked before a newer save is dropped.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use or_io::container::rpf::RpfVersion;

use super::facts::{kind_id, Facts};
use super::{Listing, Stamp};

/// The first line of a kept index; another version is refused.
const FORMAT: &str = "openrage-file-index 1";

/// The most of an archive's table its hash reads.
const TABLE_CAP: u64 = 64 << 20;

/// What is hashed of an archive whose table this does not measure: its head.
const OTHER_HEAD: u64 = 64 << 10;

/// The bytes of one RPF7 row, and the mask of the header word whose low bits are its names' length.
const RPF7_ROW: u64 = 16;
const RPF7_NAMES_MASK: u64 = 0x0FFF_FFFF;
const RPF7_HEADER: u64 = 16;

const FNV_OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01B3;

#[derive(Debug, thiserror::Error)]
pub enum KeptError {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}: line {line}: {why}", path.display())]
    Malformed {
        path: PathBuf,
        line: usize,
        why: String,
    },
    #[error("{}: {why}", path.display())]
    Refused { path: PathBuf, why: String },
}

fn fnv64(hash: u64, bytes: &[u8]) -> u64 {
    (bytes.iter()).fold(hash, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

/// Where the index of the folder `root` is kept under the configuration folder `config`.
pub fn path_for(config: &Path, root: &Path) -> PathBuf {
    let name = fnv64(FNV_OFFSET, root.to_string_lossy().as_bytes());
    config.join("file_index").join(format!("{name:016x}.txt"))
}

/// What an archive on disk is now: its size and time, and its table's hash, which is read again
/// unless `trust_time` and the size and time are those of `before`.
pub(super) fn stamp_of(path: &Path, before: Option<&Stamp>, trust_time: bool) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    let (len, modified) = (meta.len(), meta.modified().ok());
    let same_time = trust_time
        && before.is_some_and(|b| b.len == len && b.modified.is_some() && b.modified == modified);
    let table = match before {
        Some(before) if same_time => before.table,
        _ => table_hash(path).ok(),
    };
    Some(Stamp {
        len,
        modified,
        table,
    })
}

/// How many bytes from its start an archive of `len` bytes whose first 16 bytes are `head` keeps
/// its table in: an RPF7's header, rows and names, an RPF9's table end, another's head.
fn table_span(head: &[u8; 16], len: u64) -> u64 {
    let word = |at: usize| {
        let bytes = [head[at], head[at + 1], head[at + 2], head[at + 3]];
        u64::from(u32::from_le_bytes(bytes))
    };
    let span = match RpfVersion::detect([head[0], head[1], head[2], head[3]]) {
        Some(RpfVersion::Rpf7) => RPF7_HEADER + RPF7_ROW * word(4) + (word(8) & RPF7_NAMES_MASK),
        Some(RpfVersion::Rpf9) => word(4),
        _ => OTHER_HEAD,
    };
    span.min(len).min(TABLE_CAP)
}

/// The hash of the file's size and of the bytes its table is stored in.
pub(super) fn table_hash(path: &Path) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut start = Vec::with_capacity(16);
    Read::by_ref(&mut file).take(16).read_to_end(&mut start)?;
    let mut head = [0u8; 16];
    head[..start.len()].copy_from_slice(&start);
    let span = table_span(&head, len);
    let mut hash = fnv64(fnv64(FNV_OFFSET, &len.to_le_bytes()), &span.to_le_bytes());
    file.seek(SeekFrom::Start(0))?;
    let mut table = file.take(span);
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = table.read(&mut buffer)?;
        if read == 0 {
            return Ok(hash);
        }
        hash = fnv64(hash, &buffer[..read]);
    }
}

/// The index kept at `path` for `root`, or `None` when none is or it is refused, which is logged.
pub(super) fn take(path: &Path, root: &Path, keys: bool) -> Option<Listing> {
    match load(path, root, keys) {
        Ok(listing) => Some(listing),
        Err(KeptError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => None,
        Err(refused) => {
            tracing::info!("the kept file index is walked again: {refused}");
            None
        }
    }
}

/// Write `listing` as the index of `root` at `path`, off the thread that asks; a save asked
/// after it and written first leaves it unwritten.
pub(super) fn save_in_background(path: PathBuf, root: PathBuf, keys: bool, listing: Arc<Listing>) {
    let ticket = ask_save(&path);
    std::thread::spawn(
        move || match save_if_newest(ticket, &path, &root, keys, &listing) {
            Ok(true) => {}
            Ok(false) => tracing::debug!("a newer save of the file index was asked first"),
            Err(failed) => tracing::warn!("the file index was not kept: {failed}"),
        },
    );
}

/// The newest save asked of each kept index, by its path.
static NEWEST: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

/// Held while a save checks it is the newest and writes, so one writer runs at a time.
// ponytail: one lock for every kept index; per path if several roots save at once and it matters.
static WRITING: Mutex<()> = Mutex::new(());

/// A ticket for a save of the index at `path`, newer than every one asked before it.
pub(super) fn ask_save(path: &Path) -> u64 {
    static TICKETS: AtomicU64 = AtomicU64::new(1);
    let mut newest = NEWEST.lock().unwrap_or_else(PoisonError::into_inner);
    let ticket = TICKETS.fetch_add(1, Ordering::Relaxed);
    newest.insert(path.to_path_buf(), ticket);
    ticket
}

/// Write `listing` as [`save`] does unless a save was asked of `path` after `ticket`; whether it was written.
pub(super) fn save_if_newest(
    ticket: u64,
    path: &Path,
    root: &Path,
    keys: bool,
    listing: &Listing,
) -> Result<bool, KeptError> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let newest = NEWEST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(path)
        .copied();
    if newest != Some(ticket) {
        return Ok(false);
    }
    save(path, root, keys, listing).map(|()| true)
}

pub(super) fn save(
    path: &Path,
    root: &Path,
    keys: bool,
    listing: &Listing,
) -> Result<(), KeptError> {
    if listing.files.iter().any(|file| file.contains(['\n', '\r'])) {
        return Err(KeptError::Refused {
            path: path.to_path_buf(),
            why: "a path holds a line break".into(),
        });
    }
    static SAVES: AtomicU64 = AtomicU64::new(0);
    let saving = SAVES.fetch_add(1, Ordering::Relaxed);
    let partial = path.with_extension(format!("{}.{saving}.part", std::process::id()));
    let io = |at: &Path| {
        let at = at.to_path_buf();
        move |source| KeptError::Io { path: at, source }
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(io(folder))?;
    }
    let mut out = BufWriter::new(File::create(&partial).map_err(io(&partial))?);
    let written = write_listing(&mut out, root, keys, listing).and_then(|()| out.flush());
    drop(out);
    if let Err(source) = written {
        let _ = std::fs::remove_file(&partial);
        return Err(KeptError::Io {
            path: partial,
            source,
        });
    }
    std::fs::rename(&partial, path).map_err(io(path))
}

fn write_listing(
    out: &mut impl Write,
    root: &Path,
    keys: bool,
    listing: &Listing,
) -> std::io::Result<()> {
    let plain = |text: &str| text.replace(['\t', '\n', '\r'], " ");
    writeln!(out, "{FORMAT}")?;
    writeln!(out, "root\t{}", root.display())?;
    writeln!(out, "keys\t{}", u8::from(keys))?;
    for (archive, stamp) in &listing.stamps {
        let table = stamp
            .table
            .map_or("-".to_string(), |hash| format!("{hash:016x}"));
        writeln!(out, "a\t{}\t{table}\t{archive}", stamp.len)?;
    }
    for archive in &listing.rpf9 {
        writeln!(out, "g\t{archive}")?;
    }
    let mut kinds: HashMap<u16, usize> = HashMap::new();
    for (at, file) in listing.files.iter().enumerate() {
        let facts = listing.facts.get(at).copied().unwrap_or(Facts::UNKNOWN);
        let kind = match (facts.kind_id(), facts.kind()) {
            (Some(id), Some(name)) => {
                let next = kinds.len();
                let local = *kinds.entry(id).or_insert(next);
                if local == next {
                    writeln!(out, "k\t{local}\t{}", plain(name))?;
                }
                local.to_string()
            }
            _ => "-".to_string(),
        };
        let size = facts
            .size()
            .map_or("-".to_string(), |size| size.to_string());
        let name64 = facts
            .name64()
            .map_or("-".to_string(), |hash| format!("{hash:016x}"));
        writeln!(out, "r\t{size}\t{kind}\t{name64}\t{file}")?;
    }
    for warning in &listing.warnings {
        writeln!(out, "w\t{}", plain(warning))?;
    }
    writeln!(out, "end")
}

/// The index kept at `path`, if it is one of `root` walked with keys or without as `keys` says.
pub(super) fn load(path: &Path, root: &Path, keys: bool) -> Result<Listing, KeptError> {
    let io = |source| KeptError::Io {
        path: path.to_path_buf(),
        source,
    };
    let file = File::open(path).map_err(io)?;
    let mut reader = BufReader::with_capacity(1 << 20, file);
    let expected = [
        FORMAT.to_string(),
        format!("root\t{}", root.display()),
        format!("keys\t{}", u8::from(keys)),
    ];
    let (mut listing, mut kinds) = (Listing::default(), HashMap::new());
    let (mut line, mut number, mut ended) = (String::new(), 0usize, false);
    loop {
        line.clear();
        if reader.read_line(&mut line).map_err(io)? == 0 {
            break;
        }
        number += 1;
        let text = line.strip_suffix('\n').unwrap_or(&line);
        let bad = |why: &str| KeptError::Malformed {
            path: path.to_path_buf(),
            line: number,
            why: why.into(),
        };
        if ended {
            return Err(bad("a line follows its end"));
        }
        if let Some(wanted) = expected.get(number - 1) {
            if text != wanted.as_str() {
                return Err(KeptError::Refused {
                    path: path.to_path_buf(),
                    why: format!("it was kept as `{text}`, not `{wanted}`"),
                });
            }
            continue;
        }
        ended = record(text, &mut listing, &mut kinds).map_err(bad)?;
    }
    if !ended {
        return Err(KeptError::Malformed {
            path: path.to_path_buf(),
            line: number,
            why: "it ends before its last line".into(),
        });
    }
    Ok(listing)
}

/// Take one line of a kept index into `listing`; whether it was the last.
fn record(
    text: &str,
    listing: &mut Listing,
    kinds: &mut HashMap<u32, u16>,
) -> Result<bool, &'static str> {
    let optional = |field: &str, radix: u32| match field {
        "-" => Ok(None),
        field => u64::from_str_radix(field, radix)
            .map(Some)
            .map_err(|_| "a number does not read"),
    };
    let (tag, rest) = text.split_once('\t').unwrap_or((text, ""));
    match tag {
        "end" => return Ok(true),
        "a" => {
            let [len, table, archive] = fields(rest)?;
            let len = optional(len, 10)?.ok_or("an archive has no size")?;
            let table = optional(table, 16)?;
            let stamp = Stamp {
                len,
                modified: None,
                table,
            };
            listing.stamps.insert(archive.into(), stamp);
        }
        "g" => {
            listing.rpf9.insert(rest.into());
        }
        "k" => {
            let [local, name] = fields(rest)?;
            let local: u32 = local.parse().map_err(|_| "a kind's number does not read")?;
            if let Some(id) = kind_id(name) {
                kinds.insert(local, id);
            }
        }
        "r" => {
            let [size, kind, name64, file] = fields(rest)?;
            let kind = match kind {
                "-" => None,
                kind => {
                    let local: u32 = kind.parse().map_err(|_| "a row's kind does not read")?;
                    Some(
                        *kinds
                            .get(&local)
                            .ok_or("a row names a kind not listed before it")?,
                    )
                }
            };
            let facts = Facts::new(optional(size, 10)?, kind, optional(name64, 16)?);
            listing.files.push(file.into());
            listing.facts.push(facts);
        }
        "w" => listing.warnings.push(rest.to_string()),
        _ => return Err("a line of no kind this reads"),
    }
    Ok(false)
}

/// The `N` tab-separated fields of `rest`, the last holding any tab after them.
fn fields<const N: usize>(rest: &str) -> Result<[&str; N], &'static str> {
    let mut parts = rest.splitn(N, '\t');
    let mut out = [""; N];
    for field in &mut out {
        *field = parts.next().ok_or("a line has too few fields")?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpf7_head(rows: u32, names: u32) -> [u8; 16] {
        let mut head = [0u8; 16];
        let magic = RpfVersion::Rpf7.magic().expect("RPF7 has a magic");
        head[..4].copy_from_slice(&magic.to_le_bytes());
        head[4..8].copy_from_slice(&rows.to_le_bytes());
        head[8..12].copy_from_slice(&(names | 0x3000_0000).to_le_bytes());
        head
    }

    #[test]
    fn a_tables_span_is_read_from_its_header() {
        assert_eq!(table_span(&rpf7_head(3, 40), 1 << 20), 16 + 3 * 16 + 40);
        let mut rpf9 = [0u8; 16];
        let magic = RpfVersion::Rpf9.magic().expect("RPF9 has a magic");
        rpf9[..4].copy_from_slice(&magic.to_le_bytes());
        rpf9[4..8].copy_from_slice(&0x1230u32.to_le_bytes());
        assert_eq!(table_span(&rpf9, 1 << 20), 0x1230);
        assert_eq!(table_span(&rpf9, 0x100), 0x100, "no further than the file");
        assert_eq!(table_span(&[0; 16], 1 << 30), OTHER_HEAD);
    }

    #[test]
    fn a_change_to_a_table_changes_its_hash_and_one_to_a_body_does_not() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let path = dir.path().join("a.rpf");
        let mut bytes = rpf7_head(1, 16).to_vec();
        bytes.resize(4096, 7);
        std::fs::write(&path, &bytes).expect("written");
        let before = table_hash(&path).expect("hashed");
        bytes[3000] = 9;
        std::fs::write(&path, &bytes).expect("written");
        assert_eq!(
            table_hash(&path).expect("hashed"),
            before,
            "a body byte is no table"
        );
        bytes[20] = 9;
        std::fs::write(&path, &bytes).expect("written");
        assert_ne!(table_hash(&path).expect("hashed"), before);
    }

    fn listing() -> Listing {
        let mut listing = Listing {
            files: ["a.rpf", "a.rpf/x/one.ydr", "a.rpf/hash_0123456789abcdef"]
                .map(Box::from)
                .to_vec(),
            facts: vec![
                Facts::new(Some(4096), kind_id("Archive"), None),
                Facts::new(Some(12), kind_id("drawable"), Some(0x0123_4567_89AB_CDEF)),
                Facts::UNKNOWN,
            ],
            warnings: vec!["b.rpf: could not\nbe read".into()],
            ..Listing::default()
        };
        let stamp = Stamp {
            len: 4096,
            modified: None,
            table: Some(0xFEED),
        };
        listing.stamps.insert("a.rpf".into(), stamp);
        listing.rpf9.insert("a.rpf".into());
        listing
    }

    #[test]
    fn a_kept_index_reads_back_as_it_was_written() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let root = Path::new("C:/install");
        let path = path_for(dir.path(), root);
        let written = listing();
        save(&path, root, true, &written).expect("kept");
        let read = load(&path, root, true).expect("read back");
        assert_eq!(read.files, written.files);
        assert_eq!(read.facts, written.facts);
        assert_eq!(read.stamps, written.stamps);
        assert_eq!(read.rpf9, written.rpf9);
        assert_eq!(read.warnings, ["b.rpf: could not be read"]);
    }

    #[test]
    fn a_kept_index_of_another_folder_other_keys_or_cut_short_is_refused_whole() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let root = Path::new("C:/install");
        let path = path_for(dir.path(), root);
        save(&path, root, false, &listing()).expect("kept");
        assert!(matches!(
            load(&path, root, true),
            Err(KeptError::Refused { .. })
        ));
        let other = Path::new("C:/elsewhere");
        assert!(matches!(
            load(&path, other, false),
            Err(KeptError::Refused { .. })
        ));
        let text = std::fs::read_to_string(&path).expect("read");
        let cut = text.strip_suffix("end\n").expect("its last line");
        std::fs::write(&path, cut).expect("cut");
        assert!(matches!(
            load(&path, root, false),
            Err(KeptError::Malformed { .. })
        ));
        std::fs::write(&path, format!("{cut}r\t-\t9\t-\tx.ydr\nend\n")).expect("written");
        assert!(
            matches!(load(&path, root, false), Err(KeptError::Malformed { .. })),
            "a row of a kind never listed"
        );
        assert!(take(&dir.path().join("none.txt"), root, false).is_none());
    }

    #[test]
    fn two_savers_leave_one_whole_file_and_it_is_the_newer() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let root = Path::new("C:/install");
        let path = path_for(dir.path(), root);
        let older = listing();
        let mut newer = listing();
        newer.files.push("a.rpf/x/two.ydr".into());
        newer.facts.push(Facts::UNKNOWN);
        let tickets = [ask_save(&path), ask_save(&path)];
        // Whichever runs first, the older save must not land, before the newer or over it.
        let jobs = [(tickets[1], newer.clone()), (tickets[0], older)];
        let savers = jobs.map(|(ticket, listing)| {
            let path = path.clone();
            std::thread::spawn(move || save_if_newest(ticket, &path, root, true, &listing))
        });
        let written = savers.map(|saver| {
            let saved = saver.join().expect("a saver ran");
            saved.expect("a saver failed")
        });
        assert_eq!(written, [true, false], "the older save was written");
        let read = load(&path, root, true).expect("one whole file");
        assert_eq!(read.files, newer.files);
        let folder = path.parent().expect("a folder");
        let left: Vec<_> = std::fs::read_dir(folder)
            .expect("listed")
            .flatten()
            .collect();
        assert_eq!(left.len(), 1, "a partial file was left: {left:?}");
    }
}
