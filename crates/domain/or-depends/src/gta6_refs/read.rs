//! What each file of a GTA VI install states and holds, through the reader each kind has: every
//! archive the game mounts, nested archives included, and every loose texture pack under it.
//!
//! ⚠ Read, never written: nothing here opens a file of the install for writing.
//!
//! An enciphered body is deciphered with the keys at hand first; one they do not decipher, and a
//! body past [`MOST_BODY`], are counted as unread, and their names still come from their rows.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_kinds::{kind_label, Gta6Kind};
use or_io::container::rpf::{
    read_rpf9_body, Gta6Entry, Gta6Mount, GtaViKeys, NameResolver, Rpf9BodyKind, Rpf9Form,
    Rpf9Role, Rpf9ScanError, Rpf9ScanFind, Rpf9Sections, Rpf9Signature, RPF9_SLOT,
};
use or_io::gta6::anim::{read_expressions, AnimResource, EXPRESSIONS_SIGNATURE};
use or_io::gta6::audio_data::{stamped, AudioData};
use or_io::gta6::hash::{literal_hash64, name_hash32, name_hash64};
use or_io::gta6::headerless::{
    model_shaders, read_dictionary, read_dictionary_skeletons, read_drawable_with_bound,
    read_particle_effects, read_skeleton, stated_model_word, Entry,
};
use or_io::gta6::map::{self, Archetype, MapBody, MapData, MapTypes};
use or_io::gta6::{ped_assets, ped_catalogue, TexturePack};
use or_io::meta::binary::parse_meta_binary;
use or_io::meta::SchemaLibrary;

use super::bodies;
use super::kept::{Archive, Kept};
use super::{Expect, Facts, Key, Place, Stated};

/// The deepest nesting of archives walked.
const MOST_NESTED: usize = 8;
/// The most a body inflates to before it is passed over, counted as unread.
const MOST_BODY: u64 = 64 << 20;
/// The largest 24-byte plain file read for the metadata or audio data its head may name.
const MOST_FILE: u64 = 4 << 20;
/// The deepest folder under the install searched for loose texture packs.
const MOST_FOLDERS: usize = 6;
/// The endings of plain files that hold media, whose heads name no metadata.
const MEDIA: [&str; 3] = ["awc", "bik", "gfx"];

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
    /// Bodies of a read kind that the keys did not decipher, that were too large or did not read.
    pub unread: usize,
    /// The bodies read through a reader, by kind.
    pub bodies: BTreeMap<String, usize>,
    /// Enciphered bodies of a read kind the keys deciphered and that then read.
    pub deciphered: usize,
    /// Enciphered bodies whose key the keys at hand lack.
    pub no_key: usize,
    /// Enciphered bodies the keys hold a key for that did not decipher or then did not read.
    pub not_deciphered: usize,
    /// Resources of 24-byte rows whose sections read.
    pub resources: usize,
    /// Resources of 24-byte rows whose sections did not read.
    pub resources_unread: usize,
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
    let every = |_: Option<Gta6Kind>| true;
    read_files_of(root, files, keys, names, kept, &every, stop, progress)
}

/// [`read_files`] reading only the bodies whose row's kind `bodies` takes, the rest named by their rows alone.
// ⚠ What it returns is not the whole of what the files state, so it is never kept.
#[allow(clippy::too_many_arguments)]
pub fn read_files_of(
    root: &Path,
    files: &[PathBuf],
    keys: &GtaViKeys,
    names: &NameResolver,
    kept: &Kept,
    bodies: &dyn Fn(Option<Gta6Kind>) -> bool,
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
            _ => read_archive(path, &file, keys, names, kept, bodies, stop, &mut report),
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

fn refused(e: impl std::fmt::Display) -> Refused {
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
    let meta = std::fs::metadata(path).map_err(refused)?;
    let modified = (meta.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    if let Some(archive) = kept.archive(file, meta.len(), modified, 0) {
        report.kept += 1;
        return Ok(archive.clone());
    }
    let pack = TexturePack::open(path).map_err(refused)?;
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
#[allow(clippy::too_many_arguments)]
fn read_archive(
    path: &Path,
    file: &str,
    keys: &GtaViKeys,
    names: &NameResolver,
    kept: &Kept,
    bodies: &dyn Fn(Option<Gta6Kind>) -> bool,
    stop: &dyn Fn() -> bool,
    report: &mut Report,
) -> Result<Archive, Refused> {
    let mut source = File::open(path).map_err(refused)?;
    let size = source.metadata().map_err(refused)?.len();
    let mut mount = Gta6Mount::open_root(&mut source, keys).map_err(refused)?;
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
        bodies,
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
    bodies: &'a dyn Fn(Option<Gta6Kind>) -> bool,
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
            let code = nested.map(|row| row.resource_type);
            let kind = Gta6Kind::of(entry.class, code);
            let mut facts = Facts {
                place: Place {
                    file: self.file.to_string(),
                    inner: inner.iter().cloned().chain([name]).collect(),
                },
                kind: kind_label(entry.class, code).into_owned(),
                provides: named_provides(kind, entry.name.as_deref()),
                states: Vec::new(),
            };
            let mut entries = Vec::new();
            if (self.bodies)(kind) {
                self.body(mount, entry, kind, &mut facts, &mut entries);
            }
            if !facts.provides.is_empty() || !facts.states.is_empty() {
                self.facts.push(facts);
            }
            self.facts.extend(entries);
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

    /// What the body of `entry`, of the kind `kind`, states and holds, through its kind's
    /// reader; a body of no kind read is left alone, and one of a read kind that does not read is
    /// counted as unread.
    fn body(
        &mut self,
        mount: &Gta6Mount,
        entry: &Gta6Entry,
        kind: Option<Gta6Kind>,
        facts: &mut Facts,
        entries: &mut Vec<Facts>,
    ) {
        let read = match kind {
            Some(kind) if HEADERLESS_KINDS.contains(&kind) => (self.resource(mount, entry))
                .map(|(signature, s)| read_headerless(kind, signature, &s, facts, entries)),
            Some(Gta6Kind::Resource) => {
                let sections = self.resource(mount, entry);
                match &sections {
                    Some(_) => self.report.resources += 1,
                    None => self.report.resources_unread += 1,
                }
                sections.map(|(_, s)| read_resource(&s, facts))
            }
            Some(kind @ (Gta6Kind::Pso | Gta6Kind::File)) => {
                let most = if kind == Gta6Kind::File {
                    MOST_FILE
                } else {
                    MOST_BODY
                };
                let media = (entry.name.as_deref())
                    .and_then(|n| n.rsplit('.').next())
                    .is_some_and(|e| MEDIA.iter().any(|m| m.eq_ignore_ascii_case(e)));
                if media || entry.real.is_none_or(|real| real > most) {
                    return;
                }
                self.inflated(mount, entry).map(|b| read_by_head(&b, facts))
            }
            _ => return,
        };
        match read {
            Some(true) => *self.report.bodies.entry(facts.kind.clone()).or_default() += 1,
            Some(false) => {}
            None => self.report.unread += 1,
        }
    }

    /// The sections of the headerless resource `entry` holds and the signature its scan names: a
    /// clear body read past a 20-byte row's slot, an enciphered one deciphered with the keys at hand
    /// first; `None` where it does not read within [`MOST_BODY`] or the keys do not decipher it.
    fn resource(
        &mut self,
        mount: &Gta6Mount,
        entry: &Gta6Entry,
    ) -> Option<(Option<Rpf9Signature>, Rpf9Sections)> {
        let read = match entry.cipher {
            Some(_) => {
                let stored =
                    mount.read_entry_deciphered_stored(&mut *self.source, entry, self.keys);
                let read = stored.map(|stored| scanned(&stored));
                self.deciphered(read.as_ref().map(Option::is_some));
                read.ok().flatten()
            }
            None => {
                let slot = if entry.stored.is_none() { RPF9_SLOT } else { 0 };
                let at = mount.absolute_start(entry)? + slot;
                read_rpf9_body(&mut *self.source, at, MOST_BODY).ok()
            }
        };
        let (find, bytes) = read?;
        let signature = match &find.kind {
            Rpf9BodyKind::Zlib(run) => run.signature,
            _ => None,
        };
        Some((signature, Rpf9Sections::of(&find, &bytes)?))
    }

    /// The whole body of a 24-byte row, inflated, deciphered first where it is enciphered.
    fn inflated(&mut self, mount: &Gta6Mount, entry: &Gta6Entry) -> Option<Vec<u8>> {
        let read = mount.read_entry_decrypted(&mut *self.source, entry, self.keys);
        if entry.cipher.is_some() {
            self.deciphered(read.as_ref().map(|_| true));
        }
        read.ok()
    }

    /// One enciphered body counted: deciphered and read, or not, or refused for a key the keys lack.
    fn deciphered(&mut self, read: Result<bool, &or_io::Error>) {
        match read {
            Ok(true) => self.report.deciphered += 1,
            Err(or_io::Error::RpfEncryptionUnsupported { .. }) => self.report.no_key += 1,
            Ok(false) | Err(_) => self.report.not_deciphered += 1,
        }
    }
}

/// The scan of deciphered stored bytes from their start, past the pad after the body they hold.
fn scanned(stored: &[u8]) -> Option<(Rpf9ScanFind, Vec<u8>)> {
    match read_rpf9_body(Cursor::new(stored), 0, MOST_BODY) {
        Ok(read) => Some(read),
        Err(Rpf9ScanError::Lengthened { end, .. }) => {
            let end = usize::try_from(end).ok()?.min(stored.len());
            read_rpf9_body(Cursor::new(&stored[..end]), 0, MOST_BODY).ok()
        }
        Err(_) => None,
    }
}

/// The kinds of 20-byte row whose bodies are read; every other kind gives only what its row names.
/// The last five hold the bodies named by their heads, an expression set or a dictionary of frame
/// filters and animation records, which no type code was measured to name alone.
const HEADERLESS_KINDS: [Gta6Kind; 15] = [
    Gta6Kind::Drawable,
    Gta6Kind::Fragment,
    Gta6Kind::DrawableDictionary,
    Gta6Kind::TextureDictionary,
    Gta6Kind::MapData,
    Gta6Kind::MapTypes,
    Gta6Kind::ClipDictionary,
    Gta6Kind::Animation,
    Gta6Kind::Particles,
    Gta6Kind::HeaderlessMetadata,
    Gta6Kind::FrameFilterDictionary,
    Gta6Kind::Dictionary,
    Gta6Kind::Resource0x12,
    Gta6Kind::Resource0x45,
    Gta6Kind::Resource0x4d,
];

/// What a file holds by its name, where its row's name is known: the hash of its last part less
/// every ending, as the kinds that name it state it.
pub(super) fn named_provides(kind: Option<Gta6Kind>, name: Option<&str>) -> Vec<(Expect, Key)> {
    let (Some(kind), Some(name)) = (kind, name) else {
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
    let model = |expect| vec![(expect, h64), (Expect::Model, h64), (Expect::Model, h32)];
    match kind {
        Gta6Kind::Drawable => model(Expect::Drawable),
        Gta6Kind::Fragment => model(Expect::Fragment),
        Gta6Kind::DrawableDictionary => model(Expect::DrawableDictionary),
        Gta6Kind::TextureDictionary => vec![(Expect::TextureDictionary, h64)],
        Gta6Kind::ClipDictionary => vec![(Expect::ClipDictionary, h32)],
        Gta6Kind::Bound => vec![(Expect::PhysicsDictionary, h32)],
        Gta6Kind::MapData => vec![(Expect::Map, h32)],
        Gta6Kind::Particles => vec![(Expect::ParticleAsset, h64), (Expect::ParticleAsset, h32)],
        _ => Vec::new(),
    }
}

/// What the headerless body of `kind` states and holds, added to `facts`, a dictionary's entries
/// to `entries`; `false` where its reader refuses it.
pub(super) fn read_headerless(
    kind: Gta6Kind,
    signature: Option<Rpf9Signature>,
    sections: &Rpf9Sections,
    facts: &mut Facts,
    entries: &mut Vec<Facts>,
) -> bool {
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    match kind {
        Gta6Kind::Drawable
        | Gta6Kind::Fragment
        | Gta6Kind::DrawableDictionary
        | Gta6Kind::TextureDictionary
        | Gta6Kind::MapData
        | Gta6Kind::MapTypes => read_body(kind, sections, facts),
        Gta6Kind::ClipDictionary | Gta6Kind::Animation => {
            let read = animation(sections);
            read.as_ref()
                .inspect(|r| bodies::animations(r, facts))
                .is_some()
        }
        Gta6Kind::Particles => {
            let read = read_particle_effects(v, Some(p));
            read.as_ref()
                .inspect(|e| bodies::particles(e, facts))
                .is_ok()
        }
        Gta6Kind::HeaderlessMetadata => metadata(sections, facts),
        _ => by_head(signature, sections, facts, entries),
    }
}

/// An animation resource, read as it is stored.
fn animation(sections: &Rpf9Sections) -> Option<AnimResource> {
    let v = &sections.virtual_section;
    match sections.form {
        Rpf9Form::StoredRsc8 { .. } => or_io::gta6::anim::read_stored(v).ok(),
        Rpf9Form::BlockMapped => or_io::gta6::anim::read(v).ok(),
    }
}

/// A body named by its head: an expression set by its signature, a dictionary by its role, whose
/// frame filters and animation records each become an entry of `entries`.
fn by_head(
    signature: Option<Rpf9Signature>,
    sections: &Rpf9Sections,
    facts: &mut Facts,
    entries: &mut Vec<Facts>,
) -> bool {
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    let Some(signature) = signature else {
        return false;
    };
    if signature.to_string() == EXPRESSIONS_SIGNATURE {
        let Ok(set) = read_expressions(v) else {
            return false;
        };
        facts.kind = "expression set".to_string();
        bodies::expressions(&set, facts);
        return true;
    }
    if signature.role() != Some(Rpf9Role::Dictionary) {
        return false;
    }
    let Ok(dictionary) = read_dictionary(v, Some(p)) else {
        return false;
    };
    let held = bodies::filters(&dictionary, facts, entries);
    if held {
        facts.kind = Gta6Kind::FrameFilterDictionary.label().to_string();
    }
    held
}

/// A headerless metadata body: a ped catalogue through its reader, any other through the value
/// tree its table decodes to.
fn metadata(sections: &Rpf9Sections, facts: &mut Facts) -> bool {
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    if ped_catalogue::is_ped_catalogue(v) {
        let read = ped_catalogue::open(v, p);
        return read
            .as_ref()
            .inspect(|c| bodies::catalogue(c, facts))
            .is_ok();
    }
    match or_io::meta::binary::rbm::gta6::open(v, p) {
        Ok((tree, _)) => {
            bodies::tree(&tree, facts);
            true
        }
        Err(_) => false,
    }
}

/// The resource of a 24-byte row: an animation stored as it is, map data or types, or other
/// headerless metadata.
fn read_resource(sections: &Rpf9Sections, facts: &mut Facts) -> bool {
    if matches!(sections.form, Rpf9Form::StoredRsc8 { .. }) {
        if let Some(read) = animation(sections) {
            bodies::animations(&read, facts);
            return true;
        }
    }
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    match map::open(v, p) {
        Ok(MapBody::Data(data)) => map_data(&data, facts),
        Ok(MapBody::Types(types)) => map_types(&types, facts),
        Err(_) => return metadata(sections, facts),
    }
    true
}

/// A 24-byte row's whole body by its head: a PSO's value tree, a ped asset list through its
/// reader, audio game data; `false` for any other.
fn read_by_head(body: &[u8], facts: &mut Facts) -> bool {
    if body.starts_with(b"PSIN") {
        let Ok(tree) = parse_meta_binary(&SchemaLibrary::default(), body) else {
            return false;
        };
        if ped_assets::is_asset_list(body) {
            if let Ok(list) = ped_assets::read_tree(&tree) {
                bodies::asset_list(&list, facts);
            }
        }
        bodies::tree(&tree, facts);
        return true;
    }
    if stamped(body) {
        if let Ok(data) = AudioData::read(body) {
            bodies::sounds(&data, facts);
            return true;
        }
    }
    false
}

/// What the body of a file of `kind` states and holds, added to `facts`; `false` where the kind's
/// reader of its models, dictionary or map refuses it.
fn read_body(kind: Gta6Kind, sections: &Rpf9Sections, facts: &mut Facts) -> bool {
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    match kind {
        Gta6Kind::Drawable | Gta6Kind::Fragment => {
            let (role, expect, fragment) = match kind {
                Gta6Kind::Drawable => (Rpf9Role::Drawable, Expect::Drawable, false),
                _ => (Rpf9Role::DrawableWithBound, Expect::Fragment, true),
            };
            if let Ok(word) = stated_model_word(v) {
                facts.provides.push((expect, Key::H64(word)));
                facts.provides.push((Expect::Model, Key::H64(word)));
            }
            let Ok(models) = model_shaders(role, v) else {
                return false;
            };
            for (_, shaders) in models {
                textures(shaders.iter().flat_map(|s| &s.texture_keys), facts);
            }
            if let Ok(Some(skeleton)) = read_skeleton(v, fragment) {
                bodies::bones(&skeleton.bones, facts);
            }
            if fragment {
                if let Ok(read) = read_drawable_with_bound(v, Some(p)) {
                    bodies::children(&read.fragment, facts);
                }
            }
            true
        }
        Gta6Kind::DrawableDictionary => {
            let Ok(models) = model_shaders(Rpf9Role::Dictionary, v) else {
                return false;
            };
            for (name, shaders) in models {
                let stem = name.split('.').next().unwrap_or(&name);
                let member = (Expect::Member, Key::H32(name_hash32(stem.as_bytes())));
                facts.provides.push(member);
                facts.states.push(Stated {
                    expect: member.0,
                    key: member.1,
                });
                textures(shaders.iter().flat_map(|s| &s.texture_keys), facts);
            }
            for (_, skeleton) in read_dictionary_skeletons(v).unwrap_or_default() {
                bodies::bones(&skeleton.bones, facts);
            }
            true
        }
        Gta6Kind::TextureDictionary => {
            let Ok(dictionary) = read_dictionary(v, Some(p)) else {
                return false;
            };
            for (code, entry) in &dictionary.entries {
                if let Ok(Entry::Texture(texture)) = entry {
                    let key = Key::H64(name_hash64(texture.name.as_bytes()));
                    facts.provides.push((Expect::Texture, key));
                    facts.provides.push((Expect::Member, Key::H32(*code)));
                }
            }
            true
        }
        Gta6Kind::MapData | Gta6Kind::MapTypes => match map::open(v, p) {
            Ok(MapBody::Data(data)) => {
                map_data(&data, facts);
                true
            }
            Ok(MapBody::Types(types)) => {
                map_types(&types, facts);
                true
            }
            Err(_) => false,
        },
        _ => false,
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
pub(super) fn add_states(states: Vec<(Expect, Key)>, facts: &mut Facts) {
    let mut seen: HashSet<Stated> = facts.states.iter().copied().collect();
    for (expect, key) in states {
        let stated = Stated { expect, key };
        if seen.insert(stated) {
            facts.states.push(stated);
        }
    }
}
