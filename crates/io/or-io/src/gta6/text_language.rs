//! The language of a GTA VI text table. A table states none: an archive holds one nested archive
//! of text tables per language, and a change set registers those archives by name, one language
//! each. The n-th such archive of a file is the n-th the change set registers, which holds only
//! while the file holds as many as are registered; the names of the archives are encrypted.

use std::io::{Cursor, Read, Seek};

use crate::container::rpf::{
    open_at, read_rpf9_body, Gta6Class, Gta6Mount, GtaViKeys, NameResolver, Rpf9BodyKind,
    Rpf9Content, Rpf9ScanFind, Rpf9Sections, Rpf9ZlibRun, RPF9_SLOT,
};
use crate::gta6::text::TextTable;

/// The file type a change set registers a language's text archive under.
const TEXT_FILE_TYPE: &str = "TEXTFILE_METAFILE";
/// The type code the 20-byte row of a text table states.
pub const TEXT_TABLE_TYPE: u32 = 0x6F;
/// The most nested archives a walk goes down through.
const MOST_DEPTH: usize = 8;

/// The languages the change set `xml` registers text archives for, in the order it states them:
/// the file name of each such item, without its folder and what follows its first `_` or `.`.
pub fn registered(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    // An item states its file's name before its type.
    let mut items = xml.split("<Item>");
    items.next();
    for item in items {
        let item = item.split("</Item>").next().unwrap_or(item);
        let field = |tag: &str| {
            let after = item.split_once(&format!("<{tag}>"))?.1;
            Some(after.split_once(&format!("</{tag}>"))?.0.trim())
        };
        if field("fileType") != Some(TEXT_FILE_TYPE) {
            continue;
        }
        let Some(file) = field("filename") else {
            continue;
        };
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        let language = name.split(['_', '.']).next().unwrap_or(name);
        if !language.is_empty() {
            out.push(language.to_ascii_lowercase());
        }
    }
    out
}

/// What a scanned body is to a language archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scanned {
    /// A nested archive's header.
    Archive,
    TextTable,
    /// A body a language archive holds beside its tables: metadata, or its own names.
    Beside,
    Other,
}

impl Scanned {
    pub fn of(find: &Rpf9ScanFind) -> Self {
        match find.kind {
            Rpf9BodyKind::Archive(_) => Self::Archive,
            Rpf9BodyKind::Names { .. } => Self::Beside,
            Rpf9BodyKind::Zlib(Rpf9ZlibRun { content, .. })
            | Rpf9BodyKind::RawDeflate { content } => match content {
                Rpf9Content::TextTable => Self::TextTable,
                Rpf9Content::Pso => Self::Beside,
                _ => Self::Other,
            },
            _ => Self::Other,
        }
    }
}

/// The language archives of one file: the nested archives that hold text tables and no body of
/// another kind, in offset order, each from its header to the next archive's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LanguageArchives {
    spans: Vec<(u64, u64)>,
}

impl LanguageArchives {
    /// The language archives among `finds`, the bodies of one file in offset order.
    pub fn of(finds: impl IntoIterator<Item = (u64, Scanned)>) -> Self {
        let mut spans = Vec::new();
        // The archive being read: its header's offset, and whether it holds tables and only them.
        let mut open: Option<(u64, bool, bool)> = None;
        let mut close = |read: Option<(u64, bool, bool)>, end: u64| {
            if let Some((start, true, true)) = read {
                spans.push((start, end));
            }
        };
        for (offset, scanned) in finds {
            match scanned {
                Scanned::Archive => {
                    close(open.take(), offset);
                    open = Some((offset, false, true));
                }
                Scanned::TextTable => {
                    if let Some(read) = &mut open {
                        read.1 = true;
                    }
                }
                Scanned::Other => {
                    if let Some(read) = &mut open {
                        read.2 = false;
                    }
                }
                Scanned::Beside => {}
            }
        }
        close(open, u64::MAX);
        Self { spans }
    }

    pub fn len(&self) -> usize {
        self.spans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Which language archive, from 0, holds the body at `offset`.
    pub fn ordinal(&self, offset: u64) -> Option<usize> {
        let at = self.spans.partition_point(|span| span.0 <= offset);
        let before = at.checked_sub(1)?;
        (offset < self.spans[before].1).then_some(before)
    }

    /// The language of the table at `offset` among `registered`: `None` unless the file holds
    /// exactly as many language archives as are registered, since a file scanned in part would
    /// give its archives the wrong places.
    pub fn language<'a>(&self, offset: u64, registered: &'a [String]) -> Option<&'a str> {
        if self.spans.len() != registered.len() {
            return None;
        }
        registered.get(self.ordinal(offset)?).map(String::as_str)
    }
}

/// The language of the language archive `ordinal` of the `of` its archive holds: its own name,
/// without its folder and what follows its first `_` or `.`, where the name is known; else the
/// one registered in its place where as many are registered; else its place, as `#` and a number.
pub fn language_label(
    name: Option<&str>,
    registered: &[String],
    ordinal: usize,
    of: usize,
) -> String {
    if let Some(name) = name {
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let language = file.split(['_', '.']).next().unwrap_or(file);
        if !language.is_empty() {
            return language.to_ascii_lowercase();
        }
    }
    match registered.get(ordinal) {
        Some(language) if of == registered.len() => language.clone(),
        _ => format!("#{}", ordinal + 1),
    }
}

/// Why the text tables of an archive were not listed or one was not read.
#[derive(Debug, thiserror::Error)]
pub enum LanguageTableError {
    #[error("the archive's table does not open: {0}")]
    Archive(String),
    #[error("the text table {path} is not read: {why}")]
    Table { path: String, why: String },
}

/// One text table row of an archive file: where its row is, its path and its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageTable {
    /// The entry indices from the top-level table to the row.
    pub chain: Vec<u32>,
    /// The absolute offset of the header of the archive whose table holds the row.
    pub base: u64,
    pub entry: u32,
    /// The absolute offset of the row's start.
    pub start: u64,
    /// The absolute offset of its body: past the zero slot a clear row begins with.
    pub offset: u64,
    pub ciphered: bool,
    /// The names of the nested archives down to it and its own, joined by `/`.
    pub path: String,
    pub language: String,
}

/// The text tables of an archive file, and how many nested archives did not open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LanguageTables {
    pub tables: Vec<LanguageTable>,
    pub refused: usize,
}

/// Every text table row of the archive at the start of `src`, nested archives walked, each with
/// its language: a nested archive that holds tables is a language archive of the archive above it,
/// named by [`language_label`] among those in offset order, and a table of no language archive
/// takes the language of the archive holding it, `root` for the file. `stop` is asked per archive.
pub fn tables_of<R: Read + Seek>(
    src: &mut R,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    registered: &[String],
    root: &str,
    stop: &dyn Fn() -> bool,
) -> Result<LanguageTables, LanguageTableError> {
    let mut mount = Gta6Mount::open_root(&mut *src, keys)
        .map_err(|e| LanguageTableError::Archive(e.to_string()))?;
    mount.archive.resolve_names(resolver);
    let mut walk = Walk {
        src,
        keys,
        resolver,
        registered,
        stop,
        out: LanguageTables::default(),
    };
    walk.mount(&mount, &[], "", root, 0);
    Ok(walk.out)
}

struct Walk<'a, R> {
    src: &'a mut R,
    keys: &'a GtaViKeys,
    resolver: &'a NameResolver,
    registered: &'a [String],
    stop: &'a dyn Fn() -> bool,
    out: LanguageTables,
}

/// Whether `mount` holds a text table's row of its own.
fn holds_tables(mount: &Gta6Mount) -> bool {
    (mount.archive.entry_extras().iter()).any(|x| {
        x.nested
            .is_some_and(|row| row.resource_type == TEXT_TABLE_TYPE)
    })
}

fn joined(path: &str, name: &str) -> String {
    match path.is_empty() {
        true => name.to_owned(),
        false => format!("{path}/{name}"),
    }
}

impl<R: Read + Seek> Walk<'_, R> {
    fn mount(
        &mut self,
        mount: &Gta6Mount,
        chain: &[u32],
        path: &str,
        language: &str,
        depth: usize,
    ) {
        if (self.stop)() {
            return;
        }
        let extras = mount.archive.entry_extras();
        let mut children = Vec::new();
        for (at, entry) in mount.archive.entries.iter().enumerate() {
            let Some(start) = mount.absolute_start(entry) else {
                continue;
            };
            let row = extras.get(at).and_then(|x| x.nested);
            if row.is_some_and(|row| row.resource_type == TEXT_TABLE_TYPE) {
                // A 20-byte row's clear body follows a zero slot.
                let slot = if entry.stored.is_none() { RPF9_SLOT } else { 0 };
                self.out.tables.push(LanguageTable {
                    chain: [chain, &[entry.index]].concat(),
                    base: mount.base,
                    entry: entry.index,
                    start,
                    offset: start + slot,
                    ciphered: entry.cipher.is_some(),
                    path: joined(path, &entry.display_name()),
                    language: language.to_owned(),
                });
                continue;
            }
            if entry.kind() != Some(Gta6Class::NestedArchive) {
                continue;
            }
            match mount.entry_begins_archive(&mut *self.src, entry) {
                Ok(true) if depth < MOST_DEPTH => {}
                Ok(false) => continue,
                _ => {
                    self.out.refused += 1;
                    continue;
                }
            }
            match mount.open_nested(&mut *self.src, entry, self.keys) {
                Ok(mut child) => {
                    child.archive.resolve_names(self.resolver);
                    children.push((start, entry.clone(), child));
                }
                Err(_) => self.out.refused += 1,
            }
        }
        children.sort_by_key(|(start, _, _)| *start);
        let languages: Vec<usize> = (children.iter().enumerate())
            .filter(|(_, (_, _, child))| holds_tables(child))
            .map(|(i, _)| i)
            .collect();
        for (i, (_, entry, child)) in children.iter().enumerate() {
            let label = match languages.iter().position(|&l| l == i) {
                Some(ordinal) => language_label(
                    entry.name.as_deref(),
                    self.registered,
                    ordinal,
                    languages.len(),
                ),
                None => language.to_owned(),
            };
            let chain = [chain, &[entry.index]].concat();
            let path = joined(path, &entry.display_name());
            self.mount(child, &chain, &path, &label, depth + 1);
        }
    }
}

/// The virtual section of the text table `table` of the archive `src`, read past `limit` inflated
/// bytes refused; a ciphered row is deciphered with `keys`.
pub fn read_section<R: Read + Seek>(
    src: &mut R,
    keys: &GtaViKeys,
    table: &LanguageTable,
    limit: u64,
) -> Result<Vec<u8>, LanguageTableError> {
    let refused = |why: String| LanguageTableError::Table {
        path: table.path.clone(),
        why,
    };
    let read = if table.ciphered {
        let archive = open_at(&mut *src, table.base, keys).map_err(|e| refused(e.to_string()))?;
        let mount = Gta6Mount {
            base: table.base,
            archive,
        };
        let entry = (mount.archive.entries.iter())
            .find(|e| e.index == table.entry)
            .ok_or_else(|| refused(format!("its archive holds no entry {}", table.entry)))?;
        let stored = (mount.read_entry_deciphered_stored(&mut *src, entry, keys))
            .map_err(|e| refused(e.to_string()))?;
        read_rpf9_body(Cursor::new(stored), 0, limit)
    } else {
        read_rpf9_body(&mut *src, table.offset, limit)
    };
    let (find, bytes) = read.map_err(|e| refused(e.to_string()))?;
    let sections = Rpf9Sections::of(&find, &bytes)
        .ok_or_else(|| refused("its body is no resource".to_owned()))?;
    Ok(sections.virtual_section)
}

/// The text table `table` of the archive `src` and the virtual section it was read from.
pub fn read_table<R: Read + Seek>(
    src: &mut R,
    keys: &GtaViKeys,
    table: &LanguageTable,
    limit: u64,
) -> Result<(TextTable, Vec<u8>), LanguageTableError> {
    let section = read_section(src, keys, table, limit)?;
    let (text, _) = crate::gta6::text::read(&section).map_err(|e| LanguageTableError::Table {
        path: table.path.clone(),
        why: e.to_string(),
    })?;
    Ok((text, section))
}

#[cfg(test)]
#[path = "text_language_tests.rs"]
mod tests;
