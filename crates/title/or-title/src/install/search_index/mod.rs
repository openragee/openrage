//! A search index kept on disk for one install: entry names, name hashes, the text of text files,
//! game text and, as a build option, binary metadata written as XML.
//!
//! An own inverted index in one file, because the lock holds no full-text engine and this needs
//! only a token dictionary searched by substring, delta-coded postings and deflated texts.

mod build;
#[cfg(test)]
mod tests;

pub use build::{build, BuildOptions, BuildProgress, Summary};

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::crawl::LOOSE;

const MAGIC: &[u8; 8] = b"ORSIDX\x00\x01";
/// A token longer than this is cut; the text a hit is verified against is never cut.
const MOST_TOKEN: usize = 64;
/// How many offsets a hit keeps.
pub const MOST_OFFSETS: usize = 64;

/// Why an index did not build, open or answer.
#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the index file is damaged: {0}")]
    Damaged(String),
    #[error("the build was stopped")]
    Stopped,
}

/// What a record or a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// An entry's name and path.
    Name,
    /// A name hash that names an entry, a text key or a name table's name.
    Hash,
    /// The text of a text file or a name table.
    Text,
    /// A game text table, a line per key.
    GameText,
    /// Binary metadata written as XML.
    Metadata,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Name,
        Kind::Hash,
        Kind::Text,
        Kind::GameText,
        Kind::Metadata,
    ];

    /// The word the command line and the JSON name it by.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Name => "names",
            Kind::Hash => "hashes",
            Kind::Text => "text",
            Kind::GameText => "game-text",
            Kind::Metadata => "metadata",
        }
    }

    pub fn from_word(word: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.word() == word)
    }

    fn code(self) -> u8 {
        match self {
            Kind::Name => 0,
            Kind::Hash => 1,
            Kind::Text => 2,
            Kind::GameText => 3,
            Kind::Metadata => 4,
        }
    }

    fn of_code(code: u8) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.code() == code)
    }
}

impl serde::Serialize for Kind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.word())
    }
}

/// A file on disk below the root, as it was when indexed.
#[derive(Debug, Clone)]
pub struct Source {
    pub path: String,
    pub len: u64,
    /// Nanoseconds since the Unix epoch; 0 when the platform did not say, which never matches.
    pub modified: u64,
    first: u32,
    count: u32,
}

/// One record: an entry's name, or a text the entry holds.
#[derive(Debug, Clone)]
struct Doc {
    source: u32,
    container: u32,
    path: Box<str>,
    kind: Kind,
    /// 0 for none, else one past its place in the language table.
    lang: u16,
    blob: u64,
    /// 0 for a name, whose text is its path.
    blob_len: u32,
}

/// What a kept index says of itself.
#[derive(Debug, Clone)]
pub struct Info {
    pub root: PathBuf,
    /// Seconds since the Unix epoch.
    pub built: u64,
    pub metadata: bool,
    /// The index file's size in bytes.
    pub bytes: u64,
}

/// A question to an index.
#[derive(Debug, Clone)]
pub struct Query<'a> {
    pub text: &'a str,
    /// The kinds wanted; empty means every kind.
    pub kinds: &'a [Kind],
    /// A language a game text's language must contain; records with no language pass.
    pub lang: Option<&'a str>,
    pub limit: usize,
}

/// One record a query found.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// The file on disk below the root that holds it.
    pub archive: String,
    /// The archive chain that holds it, or `<loose>`.
    pub container: String,
    pub path: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Byte offsets of the matches in the record's text: its path for a name, else the text the
    /// index keeps (a file's own text, a line per key for game text, XML for metadata).
    pub offsets: Vec<u32>,
    /// The hash that matched, as the tree spells it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    pub snippet: String,
}

impl Hit {
    /// Where the hit sits below the install root, as the tree names it.
    pub fn tree_path(&self) -> String {
        if self.container == LOOSE {
            self.path.clone()
        } else {
            format!("{}/{}", self.container, self.path)
        }
    }
}

/// An index opened from its file: everything but the texts, which are read when a query needs one.
#[derive(Debug)]
pub struct SearchIndex {
    path: PathBuf,
    pub info: Info,
    containers: Vec<String>,
    langs: Vec<String>,
    sources: Vec<Source>,
    docs: Vec<Doc>,
    /// Every token, sorted, each followed by `\n`.
    dict: String,
    /// Where each token starts in `dict`, and one past the last.
    starts: Vec<u32>,
    postings: Vec<u8>,
    /// Where each token's postings end.
    ends: Vec<u32>,
    /// `(hash, record, offset)`, sorted.
    hashes: Vec<(u64, u32, u32)>,
}

/// The index file of the install at `root`, in the folder `config`.
pub fn index_path(config: &Path, root: &Path) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.to_string_lossy().bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    config.join("search_index").join(format!("{hash:016x}.idx"))
}

impl SearchIndex {
    pub fn open(path: &Path) -> Result<Self, IndexError> {
        let mut file = File::open(path)?;
        let bytes = file.metadata()?.len();
        let mut head = [0u8; 16];
        file.read_exact(&mut head)?;
        if &head[..8] != MAGIC {
            return Err(IndexError::Damaged("not an index of this version".into()));
        }
        let tail_at = u64::from_le_bytes(head[8..].try_into().unwrap_or_default());
        if tail_at < 16 || tail_at > bytes {
            return Err(IndexError::Damaged("it was not finished".into()));
        }
        file.seek(SeekFrom::Start(tail_at))?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail)?;
        let mut r = Reader { b: &tail, at: 0 };

        let root = PathBuf::from(r.str()?);
        let built = r.u64()?;
        let metadata = r.u8()? != 0;
        let containers = r.strings()?;
        let langs = r.strings()?;
        let n = r.count()?;
        let mut sources = Vec::with_capacity(n);
        for _ in 0..n {
            sources.push(Source {
                path: r.str()?,
                len: r.u64()?,
                modified: r.u64()?,
                first: r.u32()?,
                count: r.u32()?,
            });
        }
        let n = r.count()?;
        let mut docs = Vec::with_capacity(n);
        for _ in 0..n {
            docs.push(Doc {
                source: r.u32()?,
                container: r.u32()?,
                path: r.str()?.into(),
                kind: Kind::of_code(r.u8()?)
                    .ok_or_else(|| IndexError::Damaged("a record of no kind".into()))?,
                lang: r.u16()?,
                blob: r.u64()?,
                blob_len: r.u32()?,
            });
        }
        let dict = r.str()?;
        let mut starts = vec![0u32];
        starts.extend(
            (dict.bytes().enumerate())
                .filter(|(_, b)| *b == b'\n')
                .map(|(i, _)| i as u32 + 1),
        );
        let n = r.count()?;
        let mut ends = Vec::with_capacity(n);
        for _ in 0..n {
            ends.push(r.u32()?);
        }
        if ends.len() + 1 != starts.len() {
            return Err(IndexError::Damaged("tokens and postings disagree".into()));
        }
        let postings = r.bytes()?.to_vec();
        let n = r.count()?;
        let mut hashes = Vec::with_capacity(n);
        for _ in 0..n {
            hashes.push((r.u64()?, r.u32()?, r.u32()?));
        }
        Ok(Self {
            path: path.to_path_buf(),
            info: Info {
                root,
                built,
                metadata,
                bytes,
            },
            containers,
            langs,
            sources,
            docs,
            dict,
            starts,
            postings,
            ends,
            hashes,
        })
    }

    /// How many records it holds.
    pub fn records(&self) -> usize {
        self.docs.len()
    }

    /// The files on disk it indexed.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// The languages its game text was found in.
    pub fn languages(&self) -> &[String] {
        &self.langs
    }

    /// Up to `query.limit` records that answer `query`: hash matches first, then text matches in
    /// the order the install was walked.
    pub fn search(&self, query: &Query<'_>) -> Result<Vec<Hit>, IndexError> {
        let wants = |k: Kind| query.kinds.is_empty() || query.kinds.contains(&k);
        let lang = (query.lang.map(str::to_lowercase)).filter(|l| !l.trim().is_empty());
        let lang = lang.as_deref().map(str::trim);
        let mut file = File::open(&self.path)?;
        let mut hits = Vec::new();

        if wants(Kind::Hash) {
            for hash in hashes_named(query.text) {
                let from = self.hashes.partition_point(|h| h.0 < hash);
                for &(h, doc, offset) in self.hashes[from..].iter().take_while(|h| h.0 == hash) {
                    if hits.len() >= query.limit {
                        return Ok(hits);
                    }
                    let Some(d) = self.docs.get(doc as usize) else {
                        continue;
                    };
                    if !self.speaks(d, lang) {
                        continue;
                    }
                    let text = self.text(&mut file, d)?;
                    let offsets = match d.kind {
                        Kind::Name => Vec::new(),
                        _ => vec![offset],
                    };
                    let snippet = snippet(&text, offset as usize);
                    hits.push(self.hit(d, Kind::Hash, offsets, snippet, Some(h)));
                }
            }
        }

        let terms = terms(query.text);
        if terms.is_empty() {
            return Ok(hits);
        }
        let mut found: Option<Vec<u32>> = None;
        for term in &terms {
            let docs = self.docs_with(term);
            found = Some(match found {
                None => docs,
                Some(before) => intersect(&before, &docs),
            });
        }
        let needle = query.text.trim();
        for doc in found.unwrap_or_default() {
            if hits.len() >= query.limit {
                break;
            }
            let Some(d) = self.docs.get(doc as usize) else {
                continue;
            };
            if !wants(d.kind) || !self.speaks(d, lang) {
                continue;
            }
            let text = self.text(&mut file, d)?;
            let mut offsets = find_all(&text, needle, MOST_OFFSETS);
            if offsets.is_empty() {
                for term in &terms {
                    offsets.extend(find_all(&text, term, MOST_OFFSETS));
                }
                offsets.sort_unstable();
                offsets.dedup();
                offsets.truncate(MOST_OFFSETS);
            }
            let Some(&first) = offsets.first() else {
                continue;
            };
            let snippet = snippet(&text, first as usize);
            hits.push(self.hit(d, d.kind, offsets, snippet, None));
        }
        Ok(hits)
    }

    fn hit(
        &self,
        d: &Doc,
        kind: Kind,
        offsets: Vec<u32>,
        snippet: String,
        hash: Option<u64>,
    ) -> Hit {
        let archive =
            (self.sources.get(d.source as usize)).map_or_else(String::new, |s| s.path.clone());
        Hit {
            archive,
            container: self.container_of(d).to_owned(),
            path: d.path.to_string(),
            kind,
            lang: self.lang_of(d).map(str::to_owned),
            offsets,
            hash: hash.map(spelled),
            snippet,
        }
    }

    fn container_of(&self, d: &Doc) -> &str {
        self.containers
            .get(d.container as usize)
            .map_or(LOOSE, String::as_str)
    }

    fn lang_of(&self, d: &Doc) -> Option<&str> {
        let at = (d.lang as usize).checked_sub(1)?;
        self.langs.get(at).map(String::as_str)
    }

    fn speaks(&self, d: &Doc, lang: Option<&str>) -> bool {
        match (lang, self.lang_of(d)) {
            (Some(wanted), Some(has)) => has.to_lowercase().contains(wanted),
            _ => true,
        }
    }

    /// A record's text: its path for a name, else its kept text inflated.
    fn text(&self, file: &mut File, d: &Doc) -> Result<String, IndexError> {
        if d.blob_len == 0 {
            return Ok(d.path.to_string());
        }
        inflate(&self.raw(file, d)?)
    }

    /// A record's kept text as it is stored, deflated.
    fn raw(&self, file: &mut File, d: &Doc) -> Result<Vec<u8>, IndexError> {
        let mut raw = vec![0u8; d.blob_len as usize];
        file.seek(SeekFrom::Start(d.blob))?;
        file.read_exact(&mut raw)?;
        Ok(raw)
    }

    fn token(&self, i: usize) -> &str {
        &self.dict[self.starts[i] as usize..self.starts[i + 1] as usize - 1]
    }

    /// Every record holding a token that contains `term`, or for a two-letter term starts with it; sorted.
    fn docs_with(&self, term: &str) -> Vec<u32> {
        let tokens = self.ends.len();
        let mut matched: Vec<usize> = Vec::new();
        if term.len() >= 3 {
            for (at, _) in self.dict.match_indices(term) {
                let i = self.starts.partition_point(|&s| s as usize <= at) - 1;
                if matched.last() != Some(&i) {
                    matched.push(i);
                }
            }
        } else {
            let (mut lo, mut hi) = (0, tokens);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if self.token(mid) < term {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            matched.extend((lo..tokens).take_while(|&i| self.token(i).starts_with(term)));
        }
        let mut docs = Vec::new();
        for i in matched {
            let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
            let mut bytes = &self.postings[start..self.ends[i] as usize];
            let mut doc = 0u32;
            let mut first = true;
            while let Some((delta, rest)) = varint(bytes) {
                doc = if first {
                    delta
                } else {
                    doc.wrapping_add(delta)
                };
                first = false;
                docs.push(doc);
                bytes = rest;
            }
        }
        docs.sort_unstable();
        docs.dedup();
        docs
    }
}

/// The hash spelled as the tree spells it: eight hex digits with `0x` for a 32-bit hash, sixteen for a 64-bit one.
fn spelled(hash: u64) -> String {
    match u32::try_from(hash) {
        Ok(h) => format!("0x{h:08X}"),
        Err(_) => format!("{hash:016x}"),
    }
}

/// The hashes `text` spells: `0x` and hex digits, eight or sixteen hex digits (`hash_` allowed),
/// or a decimal, signed or not; a signed 32-bit decimal reads as its unsigned hash.
pub fn hashes_named(text: &str) -> Vec<u64> {
    let text = text.trim();
    let text = text.strip_prefix("hash_").unwrap_or(text);
    let mut hashes = Vec::new();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        hashes.extend(u64::from_str_radix(hex, 16).ok());
        return hashes;
    }
    if matches!(text.len(), 8 | 16) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        hashes.extend(u64::from_str_radix(text, 16).ok());
    }
    if let Ok(value) = text.parse::<u64>() {
        hashes.push(value);
    } else if let Ok(signed) = text.parse::<i32>() {
        hashes.push(u64::from(signed as u32));
    } else if let Ok(signed) = text.parse::<i64>() {
        hashes.push(signed as u64);
    }
    hashes.dedup();
    hashes
}

/// Each run of letters, digits and `_` in `text`, lower-cased, of two characters or more, cut near `MOST_TOKEN` bytes.
fn tokens(text: &str, mut each: impl FnMut(&str)) {
    let mut token = String::new();
    let mut chars = 0usize;
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() || c == '_' {
            if token.len() < MOST_TOKEN {
                token.extend(c.to_lowercase());
            }
            chars += 1;
        } else if !token.is_empty() {
            if chars >= 2 {
                each(&token);
            }
            token.clear();
            chars = 0;
        }
    }
}

/// The tokens of a query, each once.
fn terms(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    tokens(text, |t| {
        if !out.iter().any(|o| o == t) {
            out.push(t.to_owned());
        }
    });
    out
}

fn intersect(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

/// Where `needle` sits in `hay`, ASCII case folded, up to `most` places.
// ponytail: a byte-by-byte scan per record read; a two-way search if long texts make it slow.
fn find_all(hay: &str, needle: &str, most: usize) -> Vec<u32> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    let mut out = Vec::new();
    if n.is_empty() || n.len() > h.len() {
        return out;
    }
    let mut i = 0;
    while i + n.len() <= h.len() && out.len() < most {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) {
            out.push(i as u32);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The line of `text` around byte `at`, cut to about 160 bytes.
fn snippet(text: &str, at: usize) -> String {
    let at = floor(text, at);
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let start = floor(text, line_start.max(at.saturating_sub(80)));
    let end = floor(text, line_end.min(at + 80)).max(start);
    text[start..end].trim().to_owned()
}

/// The char boundary at or before `at`.
fn floor(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn varint(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let mut value = 0u32;
    for (i, &b) in bytes.iter().enumerate().take(5) {
        value |= u32::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Some((value, &bytes[i + 1..]));
        }
    }
    None
}

fn inflate(raw: &[u8]) -> Result<String, IndexError> {
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(raw)
        .read_to_string(&mut text)
        .map_err(|e| IndexError::Damaged(format!("a kept text does not inflate: {e}")))?;
    Ok(text)
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], IndexError> {
        let end = (self.at.checked_add(n)).filter(|&e| e <= self.b.len());
        let end = end.ok_or_else(|| IndexError::Damaged("it ends early".into()))?;
        let out = &self.b[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn u8(&mut self) -> Result<u8, IndexError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, IndexError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, IndexError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, IndexError> {
        Ok(u64::from(self.u32()?) | (u64::from(self.u32()?) << 32))
    }
    fn count(&mut self) -> Result<usize, IndexError> {
        let n = self.u32()? as usize;
        // A count is never more than the bytes left; a damaged one must not reserve gigabytes.
        if n > self.b.len() - self.at {
            return Err(IndexError::Damaged("a count past the end".into()));
        }
        Ok(n)
    }
    fn bytes(&mut self) -> Result<&'a [u8], IndexError> {
        let n = self.u64()? as usize;
        self.take(n)
    }
    fn str(&mut self) -> Result<String, IndexError> {
        let n = self.u32()? as usize;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| IndexError::Damaged("a name is not UTF-8".into()))
    }
    fn strings(&mut self) -> Result<Vec<String>, IndexError> {
        let n = self.count()?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.str()?);
        }
        Ok(out)
    }
}
