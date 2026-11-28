//! What each file of a GTA VI install states and holds, through the reader each kind has: every
//! archive the game mounts, nested archives included, and every loose texture pack under it.
//!
//! ⚠ Read, never written: nothing here opens a file of the install for writing.
//!
//! ⚠ Only a clear 20-byte row's body is read. An enciphered body and a 24-byte row's resource are
//! counted as unread; their names still come from their rows.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_kinds::kind_label;
use or_io::container::rpf::{
    read_rpf9_body, Gta6Entry, Gta6Mount, GtaViKeys, NameResolver, Rpf9Role, Rpf9Sections,
    RPF9_SLOT,
};
use or_io::gta6::hash::{literal_hash64, name_hash32, name_hash64};
use or_io::gta6::headerless::{model_shaders, read_dictionary, stated_model_word, Entry};
use or_io::gta6::map::{self, Archetype, MapBody, MapData, MapTypes};
use or_io::gta6::TexturePack;

use super::kept::{Archive, Kept};
use super::{Expect, Facts, Key, Place, Stated};

/// The deepest nesting of archives walked.
const MOST_NESTED: usize = 8;
/// The most a body inflates to before it is passed over, counted as unread.
const MOST_BODY: u64 = 64 << 20;
/// The deepest folder under the install searched for loose texture packs.
const MOST_FOLDERS: usize = 6;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{} holds no archive the game mounts and no texture pack", .0.display())]
    Empty(PathBuf),
    #[error("stopped")]
    Stopped,
}

/// How a read went: what it read, what it took from what was kept, and what it could not open.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub archives: usize,
    /// The archives taken from what was kept, unchanged since.
    pub kept: usize,
    /// Each archive or nested table that did not open, and why.
    pub refused: Vec<String>,
    /// Bodies of a read kind that were enciphered, too large or did not read.
    pub unread: usize,
    /// The bodies read through a reader, by kind.
    pub bodies: BTreeMap<String, usize>,
}

/// Every file of the install at `root` read, each archive unchanged since `kept` taken from it; `progress` hears each archive and `stop` is asked between entries.
pub fn read_install(
    root: &Path,
    keys: &GtaViKeys,
    names: &NameResolver,
    kept: &Kept,
    stop: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&str),
) -> Result<(Kept, Report), ReadError> {
    let mut files = or_title::install::gta6_files::mounted(root);
    let mut packs = Vec::new();
    loose_packs(root, 0, &mut packs);
    packs.sort();
    files.extend(packs);
    if files.is_empty() {
        return Err(ReadError::Empty(root.to_path_buf()));
    }
    read_files(root, &files, keys, names, kept, stop, progress)
}

/// The archives and loose texture packs `files` of the install at `root` read, as [`read_install`] reads them.
pub fn read_files(
    root: &Path,
    files: &[PathBuf],
    keys: &GtaViKeys,
    names: &NameResolver,
    kept: &Kept,
    stop: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(&str),
) -> Result<(Kept, Report), ReadError> {
    let mut out = Kept::default();
    let mut report = Report::default();
    let total = files.len();
    for (n, path) in files.iter().enumerate() {
        if stop() {
            return Err(ReadError::Stopped);
        }
        let file = relative(root, path);
        progress(&format!("{}/{total} {file}", n + 1));
        report.archives += 1;
        let read = match path.extension().and_then(|e| e.to_str()) {
            Some(e) if e.eq_ignore_ascii_case("ttpf") => read_pack(path, &file, kept, &mut report),
            _ => read_archive(path, &file, keys, names, kept, stop, &mut report),
        };
        match read {
            Ok(archive) => out.archives.push(archive),
            Err(Refused::Stopped) => return Err(ReadError::Stopped),
            Err(Refused::Why(why)) => report.refused.push(format!("{file}: {why}")),
        }
    }
    Ok((out, report))
}

enum Refused {
    Stopped,
    Why(String),
}

fn why(e: impl std::fmt::Display) -> Refused {
    Refused::Why(e.to_string())
}

/// `path` under `root`, `/`-separated.
fn relative(root: &Path, path: &Path) -> String {
    let below = path.strip_prefix(root).unwrap_or(path);
    below.to_string_lossy().replace('\\', "/")
}

/// Every `.ttpf` under `folder`, `depth` folders below the install.
fn loose_packs(folder: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MOST_FOLDERS {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            loose_packs(&path, depth + 1, out);
        } else if (path.extension().and_then(|e| e.to_str()))
            .is_some_and(|e| e.eq_ignore_ascii_case("ttpf"))
        {
            out.push(path);
        }
    }
}

/// A loose texture pack: the key of each texture its directory lists.
fn read_pack(
    path: &Path,
    file: &str,
    kept: &Kept,
    report: &mut Report,
) -> Result<Archive, Refused> {
    let meta = std::fs::metadata(path).map_err(why)?;
    let modified = (meta.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    if let Some(archive) = kept.archive(file, meta.len(), modified, 0) {
        report.kept += 1;
        return Ok(archive.clone());
    }
    let pack = TexturePack::open(path).map_err(why)?;
    let provides = (pack.entries.iter())
        .filter(|entry| entry.on_disk && entry.key != 0)
        .map(|entry| (Expect::Texture, Key::H64(entry.key)))
        .collect();
    Ok(Archive {
        file: file.to_string(),
        size: meta.len(),
        table: modified,
        names: 0,
        facts: vec![Facts {
            place: Place {
                file: file.to_string(),
                inner: Vec::new(),
            },
            kind: "texture pack".to_string(),
            provides,
            states: Vec::new(),
        }],
    })
}

/// One archive the game mounts and every archive nested in it.
fn read_archive(
    path: &Path,
    file: &str,
    keys: &GtaViKeys,
    names: &NameResolver,
    kept: &Kept,
    stop: &dyn Fn() -> bool,
    report: &mut Report,
) -> Result<Archive, Refused> {
    let mut source = File::open(path).map_err(why)?;
    let size = source.metadata().map_err(why)?.len();
    let mut mount = Gta6Mount::open_root(&mut source, keys).map_err(why)?;
    let table = literal_hash64(&mount.archive.toc.bytes);
    let known = names.len() as u64;
    if let Some(archive) = kept.archive(file, size, table, known) {
        report.kept += 1;
        return Ok(archive.clone());
    }
    mount.archive.resolve_names(names);
    let mut walk = Walk {
        source: &mut source,
        keys,
        names,
        file,
        stop,
        report,
        facts: Vec::new(),
    };
    walk.mount(&mount, &mut Vec::new())?;
    let facts = walk.facts;
    Ok(Archive {
        file: file.to_string(),
        size,
        table,
        names: known,
        facts,
    })
}

struct Walk<'a> {
    source: &'a mut File,
    keys: &'a GtaViKeys,
    names: &'a NameResolver,
    file: &'a str,
    stop: &'a dyn Fn() -> bool,
    report: &'a mut Report,
    facts: Vec<Facts>,
}

/// `name` with the row's place in its table, before the `.rpf` that makes an archive a folder.
fn numbered(name: &str, at: usize) -> String {
    match name.strip_suffix(".rpf") {
        Some(stem) => format!("{stem}#{at}.rpf"),
        None => format!("{name}#{at}"),
    }
}

impl Walk<'_> {
    fn mount(&mut self, mount: &Gta6Mount, inner: &mut Vec<String>) -> Result<(), Refused> {
        let extras = mount.archive.entry_extras();
        let mut taken = HashSet::new();
        for (at, entry) in mount.archive.entries.iter().enumerate() {
            if (self.stop)() {
                return Err(Refused::Stopped);
            }
            let nested = extras.get(at).and_then(|extra| extra.nested);
            // A row of a name another row already has is numbered by its place, as Files shows it.
            let name = entry.display_name();
            let name = match taken.insert(name.clone()) {
                true => name,
                false => numbered(&name, at),
            };
            // A 20-byte row holds a headerless resource; only a 24-byte row can hold an archive.
            if nested.is_none() && entry.class.is_some() {
                match mount.entry_begins_archive(&mut *self.source, entry) {
                    Ok(true) => {
                        self.nested(mount, entry, name, inner)?;
                        continue;
                    }
                    Ok(false) => {}
                    Err(e) => self.refused(inner, &name, e),
                }
            }
            let label = kind_label(entry.class, nested.map(|row| row.resource_type));
            let kind: &str = &label;
            let mut facts = Facts {
                place: Place {
                    file: self.file.to_string(),
                    inner: inner.iter().cloned().chain([name]).collect(),
                },
                kind: kind.to_string(),
                provides: named_provides(kind, entry.name.as_deref()),
                states: Vec::new(),
            };
            if READ_KINDS.contains(&kind) {
                match self.sections(mount, entry, nested.is_some()) {
                    Some(sections) => {
                        read_body(kind, &sections, &mut facts);
                        *self.report.bodies.entry(kind.to_string()).or_default() += 1;
                    }
                    None => self.report.unread += 1,
                }
            }
            if !facts.provides.is_empty() || !facts.states.is_empty() {
                self.facts.push(facts);
            }
        }
        Ok(())
    }

    /// The nested archive `entry` walked; one that does not open is counted, and only a stop is an error.
    fn nested(
        &mut self,
        mount: &Gta6Mount,
        entry: &Gta6Entry,
        name: String,
        inner: &mut Vec<String>,
    ) -> Result<(), Refused> {
        if inner.len() >= MOST_NESTED {
            self.refused(inner, &name, "it is nested deeper than is walked");
            return Ok(());
        }
        match mount.open_nested(&mut *self.source, entry, self.keys) {
            Ok(mut child) => {
                child.archive.resolve_names(self.names);
                inner.push(name);
                let walked = self.mount(&child, inner);
                inner.pop();
                walked
            }
            Err(e) => {
                self.refused(inner, &name, e);
                Ok(())
            }
        }
    }

    fn refused(&mut self, inner: &[String], name: &str, why: impl std::fmt::Display) {
        let mut at = self.file.to_string();
        for part in inner.iter().map(String::as_str).chain([name]) {
            at.push('/');
            at.push_str(part);
        }
        self.report.refused.push(format!("{at}: {why}"));
    }

    /// The two sections of a clear 20-byte row's body, read past the slot it follows; `None` for
    /// any other row, and for a body that does not read within [`MOST_BODY`].
    fn sections(
        &mut self,
        mount: &Gta6Mount,
        entry: &Gta6Entry,
        headerless: bool,
    ) -> Option<Rpf9Sections> {
        if !headerless || entry.cipher.is_some() || entry.stored.is_some() {
            return None;
        }
        let at = mount.absolute_start(entry)? + RPF9_SLOT;
        let (find, bytes) = read_rpf9_body(&mut *self.source, at, MOST_BODY).ok()?;
        Rpf9Sections::of(&find, &bytes)
    }
}

/// The kinds whose bodies are read; every other kind gives only what its row names.
const READ_KINDS: [&str; 6] = [
    "drawable",
    "fragment",
    "drawable dictionary",
    "texture dictionary",
    "map data",
    "map types",
];

/// What a file holds by its name, where its row's name is known: the hash of its last part less
/// every ending, as the kinds that name it state it.
pub(super) fn named_provides(kind: &str, name: Option<&str>) -> Vec<(Expect, Key)> {
    let Some(name) = name else {
        return Vec::new();
    };
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = leaf.split('.').next().unwrap_or(leaf).to_ascii_lowercase();
    if stem.is_empty() {
        return Vec::new();
    }
    let (h32, h64) = (
        Key::H32(name_hash32(stem.as_bytes())),
        Key::H64(name_hash64(stem.as_bytes())),
    );
    match kind {
        "drawable" => vec![(Expect::Drawable, h64)],
        "fragment" => vec![(Expect::Fragment, h64)],
        "drawable dictionary" => vec![(Expect::DrawableDictionary, h64)],
        "texture dictionary" => vec![(Expect::TextureDictionary, h64)],
        "clip dictionary" => vec![(Expect::ClipDictionary, h32)],
        "bound" => vec![(Expect::PhysicsDictionary, h32)],
        "map data" => vec![(Expect::Map, h32)],
        _ => Vec::new(),
    }
}

/// What the body of a file of `kind` states and holds, added to `facts`; a body its reader refuses adds nothing.
fn read_body(kind: &str, sections: &Rpf9Sections, facts: &mut Facts) {
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    match kind {
        "drawable" | "fragment" => {
            let (role, expect) = match kind {
                "drawable" => (Rpf9Role::Drawable, Expect::Drawable),
                _ => (Rpf9Role::DrawableWithBound, Expect::Fragment),
            };
            if let Ok(word) = stated_model_word(v) {
                facts.provides.push((expect, Key::H64(word)));
            }
            for (_, shaders) in model_shaders(role, v).unwrap_or_default() {
                textures(shaders.iter().flat_map(|s| &s.texture_keys), facts);
            }
        }
        "drawable dictionary" => {
            for (name, shaders) in model_shaders(Rpf9Role::Dictionary, v).unwrap_or_default() {
                let stem = name.split('.').next().unwrap_or(&name);
                let member = (Expect::Member, Key::H32(name_hash32(stem.as_bytes())));
                facts.provides.push(member);
                facts.states.push(Stated {
                    expect: member.0,
                    key: member.1,
                });
                textures(shaders.iter().flat_map(|s| &s.texture_keys), facts);
            }
        }
        "texture dictionary" => {
            let Ok(dictionary) = read_dictionary(v, Some(p)) else {
                return;
            };
            for (code, entry) in &dictionary.entries {
                if let Ok(Entry::Texture(texture)) = entry {
                    let key = Key::H64(name_hash64(texture.name.as_bytes()));
                    facts.provides.push((Expect::Texture, key));
                    facts.provides.push((Expect::Member, Key::H32(*code)));
                }
            }
        }
        "map data" | "map types" => match map::open(v, p) {
            Ok(MapBody::Data(data)) => map_data(&data, facts),
            Ok(MapBody::Types(types)) => map_types(&types, facts),
            Err(_) => {}
        },
        _ => {}
    }
}

/// Each texture key a shader binds, once.
fn textures<'a>(keys: impl Iterator<Item = &'a Option<u64>>, facts: &mut Facts) {
    for key in keys.flatten() {
        let stated = Stated {
            expect: Expect::Texture,
            key: Key::H64(*key),
        };
        if !facts.states.contains(&stated) {
            facts.states.push(stated);
        }
    }
}

/// A map data body holds its name and states its entities' and lists' archetypes and its parent.
fn map_data(data: &MapData, facts: &mut Facts) {
    facts.provides.push((Expect::Map, Key::H32(data.name)));
    let mut states = Vec::new();
    if data.parent != 0 {
        states.push((Expect::Map, Key::H32(data.parent)));
    }
    for entity in &data.entities {
        states.push((Expect::Archetype, Key::H64(entity.archetype_word)));
    }
    for list in data.prop_lists.iter().chain(&data.grass_lists) {
        states.push((Expect::Archetype, Key::H32(list.archetype_name)));
    }
    add_states(states, facts);
}

/// A map types body holds its archetypes and states what each of them names.
fn map_types(types: &MapTypes, facts: &mut Facts) {
    for archetype in &types.archetypes {
        facts
            .provides
            .push((Expect::Archetype, Key::H64(archetype.name_word)));
        facts
            .provides
            .push((Expect::Archetype, Key::H32(archetype.name)));
        let states = archetype_states(archetype)
            .into_iter()
            .map(|s| (s.expect, s.key));
        add_states(states.collect(), facts);
    }
}

/// What one archetype names: its model, its texture dictionary and its clip and physics dictionaries, each where it is set.
pub(super) fn archetype_states(archetype: &Archetype) -> Vec<Stated> {
    let words = [
        (Expect::Drawable, archetype.drawable),
        (Expect::Fragment, archetype.fragment),
        (Expect::DrawableDictionary, archetype.drawable_dictionary),
        (Expect::TextureDictionary, archetype.texture_dictionary),
    ];
    let hashes = [
        (Expect::ClipDictionary, archetype.clip_dictionary),
        (Expect::PhysicsDictionary, archetype.physics_dictionary),
    ];
    let words = (words.into_iter())
        .filter(|(_, word)| *word != 0)
        .map(|(expect, word)| Stated {
            expect,
            key: Key::H64(word),
        });
    let hashes = (hashes.into_iter())
        .filter(|(_, hash)| *hash != 0)
        .map(|(expect, hash)| Stated {
            expect,
            key: Key::H32(hash),
        });
    words.chain(hashes).collect()
}

/// `states` added to `facts`, each once.
fn add_states(states: Vec<(Expect, Key)>, facts: &mut Facts) {
    let mut seen: std::collections::HashSet<Stated> = facts.states.iter().copied().collect();
    for (expect, key) in states {
        let stated = Stated { expect, key };
        if seen.insert(stated) {
            facts.states.push(stated);
        }
    }
}
