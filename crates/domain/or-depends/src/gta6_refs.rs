//! What a GTA VI file states of other files, and which files state it.
//!
//! A GTA VI file names another by the hash of a name, never by a path: a drawable's shaders the
//! 64-bit keys of their textures, a map's entities the words of their archetypes, an archetype the
//! words of its model, its texture dictionary and its clip and physics dictionaries. Each reader
//! that exists says what a file states and what it holds; the [`Index`] of an install answers both
//! directions from that, read once and kept on disk ([`kept`]).

use std::collections::{HashMap, HashSet};
use std::fmt;

pub mod kept;
pub mod read;

#[cfg(test)]
mod tests;

/// A name as a file states it: its 32-bit or its 64-bit hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    H32(u32),
    H64(u64),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::H32(hash) => write!(f, "{hash:#010X}"),
            Self::H64(hash) => write!(f, "{hash:#018X}"),
        }
    }
}

/// What a stated name is expected to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Expect {
    Texture,
    TextureDictionary,
    Drawable,
    Fragment,
    DrawableDictionary,
    Archetype,
    /// A map data body, as a map's parent names it.
    Map,
    ClipDictionary,
    PhysicsDictionary,
    /// An entry of a dictionary, which the dictionary itself holds.
    Member,
}

impl Expect {
    /// Every kind, in the order of their codes.
    pub const ALL: [Self; 10] = [
        Self::Texture,
        Self::TextureDictionary,
        Self::Drawable,
        Self::Fragment,
        Self::DrawableDictionary,
        Self::Archetype,
        Self::Map,
        Self::ClipDictionary,
        Self::PhysicsDictionary,
        Self::Member,
    ];

    /// The byte a kept index writes it as.
    pub fn code(self) -> u8 {
        Self::ALL.iter().position(|e| *e == self).unwrap_or(0) as u8
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).copied()
    }

    /// What it is, in plain words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Texture => "texture",
            Self::TextureDictionary => "texture dictionary",
            Self::Drawable => "drawable",
            Self::Fragment => "fragment",
            Self::DrawableDictionary => "drawable dictionary",
            Self::Archetype => "archetype",
            Self::Map => "map data",
            Self::ClipDictionary => "clip dictionary",
            Self::PhysicsDictionary => "physics dictionary",
            Self::Member => "member",
        }
    }
}

/// One name a file states, and what it expects the name to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Stated {
    pub expect: Expect,
    pub key: Key,
}

/// Where a file of an install is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    /// The archive or loose file, relative to the install and `/`-separated.
    pub file: String,
    /// The nested archives walked to reach the entry, then the entry; empty for a loose file.
    pub inner: Vec<String>,
}

impl Place {
    /// The path the Files tree shows it at under the install.
    pub fn path(&self) -> String {
        let mut path = self.file.clone();
        for part in &self.inner {
            path.push('/');
            path.push_str(part);
        }
        path
    }

    /// The last part of its path.
    pub fn leaf(&self) -> &str {
        let last = self.inner.last().unwrap_or(&self.file);
        last.rsplit('/').next().unwrap_or(last)
    }
}

/// What one file of an install states and holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub place: Place,
    /// Its kind label, as its archive row names it.
    pub kind: String,
    /// The names it holds: its own and those of what is inside it.
    pub provides: Vec<(Expect, Key)>,
    pub states: Vec<Stated>,
}

/// One name a file uses, and the files of the index that hold it; none where the install does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub stated: Stated,
    pub found: Vec<usize>,
}

/// Which way a walk goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Uses,
    UsedBy,
}

/// One line of a walk: a file `from`, at `depth` from the first, and what it reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub depth: usize,
    pub from: usize,
    /// The name `from` states, where the walk goes by uses.
    pub stated: Option<Stated>,
    /// The file reached; `None` for a name the install holds no file of.
    pub to: Option<usize>,
    /// The file was reached before, so the walk does not go on from it here.
    pub again: bool,
}

/// What every file of an install read states and holds, by name and by path.
#[derive(Debug, Default)]
pub struct Index {
    files: Vec<Facts>,
    by_key: HashMap<(Expect, Key), Vec<usize>>,
    /// Each file by its path, lower-cased.
    by_path: HashMap<String, usize>,
    used_by: Vec<Vec<usize>>,
}

impl Index {
    pub fn new(files: Vec<Facts>) -> Self {
        let mut by_key: HashMap<(Expect, Key), Vec<usize>> = HashMap::new();
        let mut by_path = HashMap::new();
        for (id, file) in files.iter().enumerate() {
            by_path.insert(file.place.path().to_ascii_lowercase(), id);
            let provides: HashSet<&(Expect, Key)> = file.provides.iter().collect();
            for provided in provides {
                by_key.entry(*provided).or_default().push(id);
            }
        }
        let mut used_by = vec![Vec::new(); files.len()];
        for (id, file) in files.iter().enumerate() {
            for stated in &file.states {
                for &holder in by_key
                    .get(&(stated.expect, stated.key))
                    .into_iter()
                    .flatten()
                {
                    if holder != id && used_by[holder].last() != Some(&id) {
                        used_by[holder].push(id);
                    }
                }
            }
        }
        Self {
            files,
            by_key,
            by_path,
            used_by,
        }
    }

    pub fn files(&self) -> &[Facts] {
        &self.files
    }

    pub fn file(&self, id: usize) -> Option<&Facts> {
        self.files.get(id)
    }

    /// The file at `path` under the install, its case ignored.
    pub fn at(&self, path: &str) -> Option<usize> {
        let wanted = path
            .replace('\\', "/")
            .trim_matches('/')
            .to_ascii_lowercase();
        self.by_path.get(&wanted).copied()
    }

    /// The file at `path` under the install, its case ignored; else the one file whose last part is `path`.
    pub fn find(&self, path: &str) -> Option<usize> {
        if let Some(id) = self.at(path) {
            return Some(id);
        }
        let wanted = path
            .replace('\\', "/")
            .trim_matches('/')
            .to_ascii_lowercase();
        let mut leaves = (self.files.iter().enumerate())
            .filter(|(_, file)| file.place.leaf().eq_ignore_ascii_case(&wanted))
            .map(|(id, _)| id);
        let first = leaves.next()?;
        leaves.next().is_none().then_some(first)
    }

    /// The files that hold `expect` `key`.
    pub fn holders(&self, expect: Expect, key: Key) -> &[usize] {
        self.by_key.get(&(expect, key)).map_or(&[], Vec::as_slice)
    }

    /// Each name file `id` states once, in the order it states them, with the files that hold it.
    pub fn uses(&self, id: usize) -> Vec<Use> {
        let Some(file) = self.files.get(id) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        (file.states.iter())
            .filter(|stated| seen.insert(**stated))
            .map(|stated| Use {
                stated: *stated,
                found: self.holders(stated.expect, stated.key).to_vec(),
            })
            .collect()
    }

    /// The files that state a name file `id` holds, itself aside.
    pub fn used_by(&self, id: usize) -> &[usize] {
        self.used_by.get(id).map_or(&[], Vec::as_slice)
    }

    /// Every file reached from `start` within `depth` steps, a level at a time; one reached again is listed and not gone on from, so a cycle ends.
    pub fn walk(&self, start: usize, depth: usize, direction: Direction) -> Vec<Step> {
        let mut steps = Vec::new();
        let mut seen = HashSet::from([start]);
        let mut level = vec![start];
        for at in 1..=depth.max(1) {
            let mut next = Vec::new();
            let mut reach = |from: usize, stated: Option<Stated>, to: usize| {
                let again = !seen.insert(to);
                if !again {
                    next.push(to);
                }
                Step {
                    depth: at,
                    from,
                    stated,
                    to: Some(to),
                    again,
                }
            };
            for &from in &level {
                match direction {
                    Direction::Uses => {
                        for used in self.uses(from) {
                            if used.found.is_empty() {
                                steps.push(Step {
                                    depth: at,
                                    from,
                                    stated: Some(used.stated),
                                    to: None,
                                    again: false,
                                });
                            }
                            for &to in &used.found {
                                steps.push(reach(from, Some(used.stated), to));
                            }
                        }
                    }
                    Direction::UsedBy => {
                        for &to in self.used_by(from) {
                            steps.push(reach(from, None, to));
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            level = next;
        }
        steps
    }
}
