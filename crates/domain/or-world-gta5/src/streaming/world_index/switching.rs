//! Which archives of a mount the game loads no file of, and which maps a pack's copy stands in
//! for. An archive a pack registers as a data file is off until a change set turns it on, and a
//! change set that invalidates an archive invalidates every copy of it that is on, whichever
//! pack carries the copy: the pack that then turns its own copy on is the one whose maps load.
//!
//! ⚠ A copy of an archive is told by its path after the device and the platform folder, which
//! is how a pack lays its copy of an archive of the base game, and a change set names the base
//! game's.
//!
//! ⚠ An invalidated archive keeps every file but the maps a pack carries a copy of. A pack names
//! its copy of a map by the map's name behind a prefix of its own, and carries the maps that
//! stream by default: a map a script or a group lets in has no copy and stays the base game's,
//! as do the type files that declare what the copies place, the models and the bounds.

use std::collections::{HashMap, HashSet};

use or_title::vfs::TITLE_UPDATE_DEVICE;
use or_title::MountedGame;

/// What a data file's type begins with where the file is an archive.
const ARCHIVE_TYPE: &str = "RPF_FILE";

/// How an archive stands in the game, the worst last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    On,
    /// It was on and a change set invalidated it.
    Invalidated,
    /// Nothing turned it on.
    Off,
}

/// How the archives of a mount stand, by what its packs register and what their change sets switch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Switching {
    /// Each archive a pack registers as a data file, by its path as [`spelled`].
    registered: HashMap<String, Standing>,
    /// The archives invalidated that no pack registers, by their path [`beside`] the device.
    invalidated: HashSet<String>,
    /// The devices of the packs, in lower case: an archive nested in one is in the game by a data file alone.
    packs: HashSet<String>,
    /// The maps a change set invalidates by name, in lower case.
    maps: HashSet<String>,
}

/// What a change set writes after the name of a map it invalidates by name.
const MAP_BY_NAME: &str = ".interior";

/// `path` in lower case with the platform folder spelled out and the checksummed alias of its device taken off.
fn spelled(path: &str) -> String {
    let lower = path
        .trim()
        .to_ascii_lowercase()
        .replace("%platform%", "x64");
    match lower.split_once(":/") {
        Some((device, rest)) => format!("{}:/{rest}", device.trim_end_matches("crc")),
        None => lower,
    }
}

/// What a [`spelled`] path states after its device and the platform folder.
fn beside(path: &str) -> &str {
    let rest = path.split_once(":/").map_or(path, |(_, rest)| rest);
    rest.strip_prefix("x64/").unwrap_or(rest)
}

impl Switching {
    /// What the packs of `game` register and switch: the change sets that run when a pack starts first, pack after pack, then those that run with the map of a mode.
    pub fn of(game: &MountedGame) -> Self {
        let mut switching = Self::default();
        for pack in &game.packs {
            // The title update's own archives lie over the base game's, with no data file to register them.
            if pack.device_name != TITLE_UPDATE_DEVICE {
                switching.add_pack(&pack.device_name);
            }
            let archives = pack.data_files.iter();
            for file in archives.filter(|file| file.file_type.starts_with(ARCHIVE_TYPE)) {
                switching.register(&file.filename, !file.disabled);
            }
        }
        for with_map in [false, true] {
            let stated = game.packs.iter().flat_map(|pack| &pack.switches);
            for switch in stated.filter(|switch| switch.with_map == with_map) {
                switching.switch(&switch.file, switch.on);
            }
        }
        switching
    }

    /// Take `device` as a pack's.
    pub fn add_pack(&mut self, device: &str) {
        let device = spelled(&format!("{device}:/"));
        self.packs.insert(device.trim_end_matches(":/").to_owned());
    }

    /// Take `file` as an archive a pack registers, on or off; the first statement of a file stands.
    pub fn register(&mut self, file: &str, on: bool) {
        let standing = match on {
            true => Standing::On,
            false => Standing::Off,
        };
        self.registered.entry(spelled(file)).or_insert(standing);
    }

    /// Turn the archive `file` on, or invalidate every copy of it that is on.
    // ⚠ A name that is neither an archive's nor a map's switches nothing.
    pub fn switch(&mut self, file: &str, on: bool) {
        let file = spelled(file);
        if let Some(map) = file.strip_suffix(MAP_BY_NAME) {
            match on {
                true => self.maps.remove(map),
                false => self.maps.insert(map.to_owned()),
            };
            return;
        }
        if !file.ends_with(".rpf") {
            return;
        }
        if on {
            match self.registered.get_mut(&file) {
                Some(standing) => *standing = Standing::On,
                None => {
                    self.invalidated.remove(beside(&file));
                }
            }
            return;
        }
        let copy = beside(&file);
        for (archive, standing) in &mut self.registered {
            if *standing == Standing::On && beside(archive) == copy {
                *standing = Standing::Invalidated;
            }
        }
        self.invalidated.insert(copy.to_owned());
    }

    /// Whether a change set invalidates the map named `name` by name.
    pub fn invalidates_map(&self, name: &str) -> bool {
        !self.maps.is_empty() && self.maps.contains(&name.to_ascii_lowercase())
    }

    /// Whether the game holds the file at `logical`, its path as its own pack names it: its archive is not off.
    pub fn holds(&self, logical: &str) -> bool {
        self.standing(logical) != Standing::Off
    }

    /// Whether the archive of the file at `logical` is on: neither off nor invalidated.
    pub fn is_on(&self, logical: &str) -> bool {
        self.standing(logical) == Standing::On
    }

    /// How the archives the file at `logical` lies in stand, the worst of them.
    fn standing(&self, logical: &str) -> Standing {
        if self.registered.is_empty() && self.invalidated.is_empty() && self.packs.is_empty() {
            return Standing::On;
        }
        let path = spelled(logical);
        let (mut worst, mut registered) = (Standing::On, false);
        // Each archive the file lies in, the outermost first.
        for (end, _) in path.match_indices(".rpf/") {
            let archive = &path[..end + ".rpf".len()];
            let standing = match self.registered.get(archive) {
                Some(standing) => {
                    registered = true;
                    *standing
                }
                None if self.invalidated.contains(beside(archive)) => Standing::Invalidated,
                None => Standing::On,
            };
            worst = worst.max(standing);
        }
        // ⚠ An archive nested in a pack's that no data file registers is never opened by the game,
        // whatever it holds: a pack ships such copies of maps another pack took over.
        let device = path.split_once(":/").map_or("", |(device, _)| device);
        if !registered && path.contains(".rpf/") && self.packs.contains(device) {
            worst = Standing::Off;
        }
        worst
    }
}

/// Which maps of invalidated archives a pack's copy stands in for, by the names of the maps the game could load.
#[derive(Debug, Default)]
pub struct Copies {
    /// Every map of an archive that is not off, by its name.
    all: HashSet<String>,
    /// The maps of the archives that are on, by their names.
    on: HashSet<String>,
    /// What the name of a map of an archive that is on states after each of its underscores.
    tails: HashSet<String>,
}

impl Copies {
    /// Of `maps`, each the name of a map of an archive that is not off and whether that archive is on.
    pub fn of<'a>(maps: impl Iterator<Item = (&'a str, bool)>) -> Self {
        let mut copies = Self::default();
        for (name, on) in maps {
            copies.all.insert(name.to_owned());
            if on {
                copies.on.insert(name.to_owned());
                let tails = name.match_indices('_').map(|(at, _)| &name[at + 1..]);
                copies.tails.extend(tails.map(str::to_owned));
            }
        }
        copies
    }

    /// Whether a copy stands in for the map named `name` of an invalidated archive: a map of an archive that is on carries its name behind a prefix, or carries behind a prefix the name of the map it is itself a copy of.
    // ⚠ A tail is taken for a map's name only where a map is so named: `props_day` and `stall_day` share `day` and copy no map.
    pub fn stand_in_for(&self, name: &str) -> bool {
        let copied = |base: &str| self.tails.contains(base);
        let mut tails = name.match_indices('_').map(|(at, _)| &name[at + 1..]);
        copied(name)
            || tails.any(|base| self.all.contains(base) && (copied(base) || self.on.contains(base)))
    }
}
