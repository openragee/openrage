//! Building an index: one walk of the install, each archive opened once, texts streamed to the
//! file as they are found; an update carries what an unchanged file on disk held from the last
//! index without opening it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::write::DeflateEncoder;
use flate2::Compression;
use or_io::container::rpf::crypto::RpfCryptoProvider;
use or_io::container::rpf::{read_rpf9_body, Rpf9Sections, RpfVersion};
use or_io::gta5::File as _;
use or_io::hash::string_hash;

use super::{inflate, tokens, Doc, IndexError, Kind, SearchIndex, Source, MAGIC};
use crate::install::crawl::{self, ControlFlow, Found, LOOSE};

/// Files whose bytes are read as text.
const TEXT_EXTENSIONS: &[&str] = &[
    "xml", "meta", "txt", "ini", "dat", "ide", "ipl", "cfg", "csv", "json", "lua", "log",
];
/// Files read as binary metadata when the build asks for metadata.
const META_EXTENSIONS: &[&str] = &["ymt", "ymf", "pso", "rbf"];
/// A file larger than this is named but its contents are not indexed.
const MOST_BYTES: usize = 32 << 20;
/// How many warnings a summary keeps.
const MOST_WARNINGS: usize = 200;

/// What a build reads beyond names and plain text.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    /// Write each binary metadata file as XML and index that; slow, and grows the index.
    pub metadata: bool,
}

/// How far a build has come, read from another thread.
#[derive(Debug, Default)]
pub struct BuildProgress {
    /// Files on disk below the root, counted before the walk.
    pub total: AtomicUsize,
    pub done: AtomicUsize,
    pub records: AtomicUsize,
    /// Files on disk carried from the last index unopened.
    pub carried: AtomicUsize,
}

/// What a finished build did.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub records: usize,
    pub sources: usize,
    pub carried: usize,
    pub bytes: u64,
    /// Text tables stored ciphered, which are named but not read.
    pub ciphered_text: usize,
    pub warnings: Vec<String>,
}

/// Build the index of `root` into `out`, carrying unchanged files from `previous`.
///
/// ⚠ The index is written beside `out` and moved over it only once finished, so a stopped or
/// failed build leaves the last index as it was.
pub fn build(
    root: &Path,
    out: &Path,
    provider: Arc<dyn RpfCryptoProvider>,
    options: BuildOptions,
    previous: Option<&SearchIndex>,
    progress: &BuildProgress,
    stop: &AtomicBool,
) -> Result<Summary, IndexError> {
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = out.with_extension("partial");
    let result = write(root, &partial, provider, options, previous, progress, stop);
    match result {
        Ok(summary) => {
            std::fs::rename(&partial, out)?;
            Ok(summary)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&partial);
            Err(e)
        }
    }
}

fn write(
    root: &Path,
    partial: &Path,
    provider: Arc<dyn RpfCryptoProvider>,
    options: BuildOptions,
    previous: Option<&SearchIndex>,
    progress: &BuildProgress,
    stop: &AtomicBool,
) -> Result<Summary, IndexError> {
    progress
        .total
        .store(files_below(root, stop), Ordering::Relaxed);
    let mut writer = Writer::create(partial)?;
    let mut old_file = previous.map(|p| File::open(&p.path)).transpose()?;
    let old_sources: HashMap<&str, &Source> = (previous.iter())
        .flat_map(|p| p.sources.iter().map(|s| (s.path.as_str(), s)))
        .collect();
    let mut carried: Vec<(u32, u32, u32)> = Vec::new();
    let mut summary = Summary::default();
    let mut warnings = Vec::new();
    let mut failed: Option<IndexError> = None;
    // The archive on disk carried last, which the walk must then not open.
    let skip: RefCell<Option<String>> = RefCell::new(None);

    let outcome = crawl::crawl_where(
        root,
        provider,
        &mut warnings,
        &mut |path| skip.borrow().as_deref() != Some(crawl::display_rel(root, path).as_str()),
        &mut |found| {
            if stop.load(Ordering::Relaxed) {
                return ControlFlow::Break(());
            }
            let step = (|| -> Result<(), IndexError> {
                if found.container == LOOSE {
                    progress.done.fetch_add(1, Ordering::Relaxed);
                    let (len, modified) = stamp(&root.join(found.path));
                    let source = writer.source(found.path, len, modified);
                    let old = old_sources.get(found.path).copied();
                    let unchanged =
                        old.filter(|o| o.len == len && o.modified == modified && modified != 0);
                    if let (Some(old), Some(index), Some(file)) =
                        (unchanged, previous, old_file.as_mut())
                    {
                        carry(&mut writer, index, file, old, source, &mut carried)?;
                        progress.carried.fetch_add(1, Ordering::Relaxed);
                        summary.carried += 1;
                        *skip.borrow_mut() = Some(found.path.to_owned());
                        return Ok(());
                    }
                    *skip.borrow_mut() = None;
                }
                let source = (writer.sources.len() as u32).saturating_sub(1);
                index_found(&mut writer, found, source, options, &mut summary)?;
                progress.records.store(writer.docs.len(), Ordering::Relaxed);
                Ok(())
            })();
            match step {
                Ok(()) => ControlFlow::Continue(()),
                Err(e) => {
                    failed = Some(e);
                    ControlFlow::Break(())
                }
            }
        },
    );
    if let Some(e) = failed {
        return Err(e);
    }
    if outcome.is_break() {
        return Err(IndexError::Stopped);
    }
    if let Some(previous) = previous {
        writer.carry_hashes(previous, &mut carried);
    }
    drop(old_file);
    summary.records = writer.docs.len();
    summary.sources = writer.sources.len();
    summary.bytes = writer.finish(root, options.metadata)?;
    warnings.truncate(MOST_WARNINGS);
    summary.warnings.extend(warnings);
    Ok(summary)
}

/// The size and modification time of the file at `path`; a time of 0 when it is not known.
fn stamp(path: &Path) -> (u64, u64) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let modified = (meta.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64);
    (meta.len(), modified)
}

/// How many files there are on disk below `root`.
fn files_below(root: &Path, stop: &AtomicBool) -> usize {
    let (mut folders, mut files) = (vec![root.to_path_buf()], 0);
    while let Some(folder) = folders.pop() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(t) if t.is_dir() => folders.push(entry.path()),
                Ok(_) => files += 1,
                Err(_) => {}
            }
        }
    }
    files
}

/// The records of the unchanged file `old` of `index`, written again under `source` without opening it.
fn carry(
    writer: &mut Writer,
    index: &SearchIndex,
    file: &mut File,
    old: &Source,
    source: u32,
    carried: &mut Vec<(u32, u32, u32)>,
) -> Result<(), IndexError> {
    let first = writer.docs.len() as u32;
    for at in old.first..old.first + old.count {
        let Some(d) = index.docs.get(at as usize) else {
            return Err(IndexError::Damaged(
                "a file's records run past the table".into(),
            ));
        };
        let container = index.container_of(d);
        let lang = index.lang_of(d);
        if d.blob_len == 0 {
            writer.add(source, container, &d.path, d.kind, lang, Body::Name)?;
        } else {
            let raw = index.raw(file, d)?;
            let text = inflate(&raw)?;
            writer.add(
                source,
                container,
                &d.path,
                d.kind,
                lang,
                Body::Kept {
                    raw: &raw,
                    text: &text,
                },
            )?;
        }
    }
    carried.push((old.first, old.count, first));
    Ok(())
}

/// What a record's text is: its path, a text to deflate, or one kept deflated already.
enum Body<'a> {
    Name,
    Text(&'a str),
    Kept { raw: &'a [u8], text: &'a str },
}

/// The name record of `found` and the record of the text it holds, if any.
fn index_found(
    writer: &mut Writer,
    found: &Found<'_>,
    source: u32,
    options: BuildOptions,
    summary: &mut Summary,
) -> Result<(), IndexError> {
    let name = writer.add(
        source,
        found.container,
        found.path,
        Kind::Name,
        None,
        Body::Name,
    )?;
    for hash in name_hashes(found) {
        writer.hashes.push((hash, name, 0));
    }

    let ext = (found
        .leaf
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase()))
    .unwrap_or_default();
    let rpf9_text = found.entry().and_then(|(archive, entry)| {
        let kind = archive.rpf9_kind(entry)?;
        (kind.label == "text table").then(|| archive.rpf9_place(entry))
    });
    let (kind, text, keys) = match rpf9_text {
        Some(None) => return Ok(()),
        Some(Some(place)) if place.ciphered => {
            summary.ciphered_text += 1;
            return Ok(());
        }
        Some(Some(place)) => {
            let Some(texts) = gta6_texts(&place.file, place.offset) else {
                return Ok(());
            };
            let (text, keys) = keyed_lines(texts.into_iter());
            (Kind::GameText, text, keys)
        }
        None => {
            let wanted = ext == "gxt2"
                || ext == "nametable"
                || TEXT_EXTENSIONS.contains(&ext.as_str())
                || (options.metadata && META_EXTENSIONS.contains(&ext.as_str()));
            if !wanted {
                return Ok(());
            }
            let Ok(bytes) = found.read() else {
                return Ok(());
            };
            if bytes.len() > MOST_BYTES {
                return Ok(());
            }
            match contents(&ext, &bytes, options) {
                Some(contents) => contents,
                None => return Ok(()),
            }
        }
    };
    let lang = (kind == Kind::GameText)
        .then(|| language_of(found.container))
        .flatten();
    let doc = writer.add(
        source,
        found.container,
        found.path,
        kind,
        lang.as_deref(),
        Body::Text(&text),
    )?;
    for (hash, offset) in keys {
        writer.hashes.push((hash, doc, offset));
    }
    Ok(())
}

/// A file read as text: its kind, its text, and each key with the offset of its line.
type Contents = (Kind, String, Vec<(u64, u32)>);

/// The kind, text and keyed offsets of a file read as `ext`; `None` when it is not text.
fn contents(ext: &str, bytes: &[u8], options: BuildOptions) -> Option<Contents> {
    if ext == "gxt2" {
        let table = or_io::gta5::text::Gxt2::from_bytes(bytes).ok()?;
        let (text, keys) = keyed_lines(table.entries.into_iter().map(|e| (e.hash, e.value)));
        return Some((Kind::GameText, text, keys));
    }
    if ext == "nametable" {
        let mut text = String::new();
        let mut keys = Vec::new();
        for name in bytes.split(|&b| b == 0).filter(|n| !n.is_empty()) {
            let name = String::from_utf8_lossy(name);
            keys.push((u64::from(string_hash(name.as_bytes())), text.len() as u32));
            text.push_str(&name);
            text.push('\n');
        }
        return Some((Kind::Text, text, keys));
    }
    let head = &bytes[..bytes.len().min(8192)];
    if !head.contains(&0) && TEXT_EXTENSIONS.contains(&ext) {
        return Some((
            Kind::Text,
            String::from_utf8_lossy(bytes).into_owned(),
            Vec::new(),
        ));
    }
    if options.metadata {
        return metadata_xml(bytes).map(|xml| (Kind::Metadata, xml, Vec::new()));
    }
    None
}

/// Binary metadata (PSO or RBF) written as the XML its own writer gives.
fn metadata_xml(bytes: &[u8]) -> Option<String> {
    or_io::meta::detect_binary_format(bytes)?;
    let mut gaps = or_io::meta::DecodeGaps::lenient();
    let library = or_io::meta::default_library();
    let (instance, layout) =
        or_io::meta::binary::parse_meta_binary_full(library, bytes, &mut gaps).ok()?;
    or_io::meta::canonical::export(&instance, &layout).ok()
}

/// The texts of the clear GTA VI text table whose body starts at `offset` of `file`.
fn gta6_texts(file: &Path, offset: u64) -> Option<Vec<(u32, String)>> {
    let source = File::open(file).ok()?;
    let (find, body) = read_rpf9_body(source, offset, MOST_BYTES as u64).ok()?;
    let sections = Rpf9Sections::of(&find, &body)?;
    let (table, _) = or_io::gta6::text::read(&sections.virtual_section).ok()?;
    Some(
        table
            .texts()
            .map(|(key, text)| (key, text.to_owned()))
            .collect(),
    )
}

/// A line per key, `0x` and its eight hex digits, a tab and its text, and each key's line offset.
fn keyed_lines(entries: impl Iterator<Item = (u32, String)>) -> (String, Vec<(u64, u32)>) {
    let mut text = String::new();
    let mut keys = Vec::new();
    for (key, value) in entries {
        keys.push((u64::from(key), text.len() as u32));
        text.push_str(&format!("0x{key:08X}\t{}\n", value.replace('\n', " ")));
    }
    (text, keys)
}

/// The hashes an entry's name may be asked by: its leaf's and its stem's 32-bit name hash, the
/// 64-bit hash a GTA VI `hash_` name states, and a GTA VI entry's own path hashed.
fn name_hashes(found: &Found<'_>) -> Vec<u64> {
    let leaf = found.leaf;
    let mut out = vec![u64::from(string_hash(leaf.as_bytes()))];
    if let Some((stem, _)) = leaf.split_once('.') {
        out.push(u64::from(string_hash(stem.as_bytes())));
    }
    let stated = (leaf.strip_prefix("hash_"))
        .and_then(|hex| hex.get(..16))
        .and_then(|hex| u64::from_str_radix(hex, 16).ok());
    out.extend(stated);
    if found
        .entry()
        .is_some_and(|(archive, _)| archive.version == RpfVersion::Rpf9)
    {
        let hash64 = or_io::gta6::hash::name_hash64;
        out.push(hash64(found.path.as_bytes()));
        if let Some(bare) = found.path.strip_suffix(".rpf") {
            out.push(hash64(bare.as_bytes()));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The language of a text found under `container`: the innermost archive's name up to its first
/// `_` or `.`, without a trailing `dlc` (`xx_text.rpf`, `xxdlc.rpf` → `xx`).
fn language_of(container: &str) -> Option<String> {
    let archive = container
        .rsplit('/')
        .find(|s| s.to_ascii_lowercase().ends_with(".rpf"))?;
    let language = archive.split(['_', '.']).next()?.to_ascii_lowercase();
    let language = language.strip_suffix("dlc").unwrap_or(&language);
    (!language.is_empty() && language != "hash").then(|| language.to_owned())
}

/// A token's records, delta-coded as varints, and the last record written.
struct Posting {
    last: u32,
    bytes: Vec<u8>,
}

struct Writer {
    file: BufWriter<File>,
    at: u64,
    containers: Vec<String>,
    container_ids: HashMap<String, u32>,
    langs: Vec<String>,
    lang_ids: HashMap<String, u16>,
    sources: Vec<Source>,
    docs: Vec<Doc>,
    // ponytail: every posting is held in memory, delta-coded; spill sorted runs to disk if an index with metadata outgrows memory.
    postings: HashMap<Box<str>, Posting>,
    hashes: Vec<(u64, u32, u32)>,
}

impl Writer {
    fn create(path: &Path) -> Result<Self, IndexError> {
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(MAGIC)?;
        file.write_all(&0u64.to_le_bytes())?;
        Ok(Self {
            file,
            at: 16,
            containers: Vec::new(),
            container_ids: HashMap::new(),
            langs: Vec::new(),
            lang_ids: HashMap::new(),
            sources: Vec::new(),
            docs: Vec::new(),
            postings: HashMap::new(),
            hashes: Vec::new(),
        })
    }

    fn source(&mut self, path: &str, len: u64, modified: u64) -> u32 {
        self.sources.push(Source {
            path: path.to_owned(),
            len,
            modified,
            first: self.docs.len() as u32,
            count: 0,
        });
        self.sources.len() as u32 - 1
    }

    fn add(
        &mut self,
        source: u32,
        container: &str,
        path: &str,
        kind: Kind,
        lang: Option<&str>,
        body: Body<'_>,
    ) -> Result<u32, IndexError> {
        let doc = self.docs.len() as u32;
        let container = match self.container_ids.get(container) {
            Some(&id) => id,
            None => {
                let id = self.containers.len() as u32;
                self.containers.push(container.to_owned());
                self.container_ids.insert(container.to_owned(), id);
                id
            }
        };
        let lang = match lang {
            None => 0,
            Some(lang) => match self.lang_ids.get(lang) {
                Some(&id) => id,
                None => {
                    self.langs.push(lang.to_owned());
                    let id = self.langs.len() as u16;
                    self.lang_ids.insert(lang.to_owned(), id);
                    id
                }
            },
        };
        let (blob, blob_len, text) = match body {
            Body::Name => (0, 0, path),
            Body::Text(text) => {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
                encoder.write_all(text.as_bytes())?;
                let raw = encoder.finish()?;
                (self.blob(&raw)?, raw.len() as u32, text)
            }
            Body::Kept { raw, text } => (self.blob(raw)?, raw.len() as u32, text),
        };
        tokens(text, |token| self.post(token, doc));
        if let Some(s) = self.sources.get_mut(source as usize) {
            s.count += 1;
        }
        self.docs.push(Doc {
            source,
            container,
            path: path.into(),
            kind,
            lang,
            blob,
            blob_len,
        });
        Ok(doc)
    }

    fn blob(&mut self, raw: &[u8]) -> Result<u64, IndexError> {
        let at = self.at;
        self.file.write_all(raw)?;
        self.at += raw.len() as u64;
        Ok(at)
    }

    fn post(&mut self, token: &str, doc: u32) {
        if !self.postings.contains_key(token) {
            let empty = Posting {
                last: 0,
                bytes: Vec::new(),
            };
            self.postings.insert(token.into(), empty);
        }
        let Some(posting) = self.postings.get_mut(token) else {
            return;
        };
        let delta = if posting.bytes.is_empty() {
            doc
        } else if posting.last == doc {
            return;
        } else {
            doc - posting.last
        };
        posting.last = doc;
        let mut value = delta;
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                posting.bytes.push(byte);
                break;
            }
            posting.bytes.push(byte | 0x80);
        }
    }

    /// The hashes of every carried record, at its new place.
    fn carry_hashes(&mut self, previous: &SearchIndex, carried: &mut [(u32, u32, u32)]) {
        carried.sort_unstable();
        for &(hash, doc, offset) in &previous.hashes {
            let at = carried.partition_point(|c| c.0 <= doc);
            let Some(&(first, count, moved)) = at.checked_sub(1).and_then(|i| carried.get(i))
            else {
                continue;
            };
            if doc < first + count {
                self.hashes.push((hash, moved + (doc - first), offset));
            }
        }
    }

    /// Write the tables after the texts and the tables' offset into the header; the file's size.
    fn finish(mut self, root: &Path, metadata: bool) -> Result<u64, IndexError> {
        let tail_at = self.at;
        let built = (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_secs());
        let mut t: Vec<u8> = Vec::new();
        put_str(&mut t, &root.to_string_lossy());
        t.extend(built.to_le_bytes());
        t.push(u8::from(metadata));
        put_strings(&mut t, &self.containers);
        put_strings(&mut t, &self.langs);
        put_u32(&mut t, self.sources.len());
        for s in &self.sources {
            put_str(&mut t, &s.path);
            t.extend(s.len.to_le_bytes());
            t.extend(s.modified.to_le_bytes());
            t.extend(s.first.to_le_bytes());
            t.extend(s.count.to_le_bytes());
        }
        put_u32(&mut t, self.docs.len());
        for d in &self.docs {
            t.extend(d.source.to_le_bytes());
            t.extend(d.container.to_le_bytes());
            put_str(&mut t, &d.path);
            t.push(d.kind.code());
            t.extend(d.lang.to_le_bytes());
            t.extend(d.blob.to_le_bytes());
            t.extend(d.blob_len.to_le_bytes());
        }
        self.file.write_all(&t)?;
        drop(t);

        let mut postings: Vec<(Box<str>, Posting)> = self.postings.drain().collect();
        postings.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let dict_len: usize = postings.iter().map(|(token, _)| token.len() + 1).sum();
        let mut t: Vec<u8> = Vec::with_capacity(dict_len + 4);
        put_u32(&mut t, dict_len);
        for (token, _) in &postings {
            t.extend(token.as_bytes());
            t.push(b'\n');
        }
        put_u32(&mut t, postings.len());
        let mut end = 0u32;
        for (_, posting) in &postings {
            end += posting.bytes.len() as u32;
            t.extend(end.to_le_bytes());
        }
        t.extend(u64::from(end).to_le_bytes());
        self.file.write_all(&t)?;
        for (_, posting) in &postings {
            self.file.write_all(&posting.bytes)?;
        }
        drop(postings);

        self.hashes.sort_unstable();
        self.hashes.dedup();
        let mut t: Vec<u8> = Vec::with_capacity(4 + self.hashes.len() * 16);
        put_u32(&mut t, self.hashes.len());
        for &(hash, doc, offset) in &self.hashes {
            t.extend(hash.to_le_bytes());
            t.extend(doc.to_le_bytes());
            t.extend(offset.to_le_bytes());
        }
        self.file.write_all(&t)?;
        let bytes = self.file.stream_position()?;
        self.file.seek(SeekFrom::Start(8))?;
        self.file.write_all(&tail_at.to_le_bytes())?;
        self.file.flush()?;
        Ok(bytes)
    }
}

fn put_u32(t: &mut Vec<u8>, n: usize) {
    t.extend((n as u32).to_le_bytes());
}

fn put_str(t: &mut Vec<u8>, s: &str) {
    put_u32(t, s.len());
    t.extend(s.as_bytes());
}

fn put_strings(t: &mut Vec<u8>, strings: &[String]) {
    put_u32(t, strings.len());
    for s in strings {
        put_str(t, s);
    }
}
