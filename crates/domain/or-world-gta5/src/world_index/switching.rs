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

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "platform:/levels/town.rpf";
    const FIRST: &str = "dlc_first:/%PLATFORM%/levels/town.rpf";
    const SECOND: &str = "dlc_secondCRC:/%PLATFORM%/Levels/Town.rpf";

    /// Two packs that each register a copy of one archive of the base game, off.
    fn two_packs() -> Switching {
        let mut switching = Switching::default();
        for (device, archive) in [("dlc_first", FIRST), ("dlc_second", SECOND)] {
            switching.add_pack(device);
            switching.register(archive, false);
        }
        switching
    }

    /// Of a file of the base game's archive, of the first pack's copy and of the second's: which the game holds, then which lie in an archive that is on.
    fn stands(switching: &Switching) -> ([bool; 3], [bool; 3]) {
        let paths = [
            "platform:/levels/town.rpf/town.ymap",
            "dlc_first:/x64/levels/town.rpf/hei_town.ymap",
            "dlc_second:/x64/levels/town.rpf/apa_town.ymap",
        ];
        (
            paths.map(|path| switching.holds(path)),
            paths.map(|path| switching.is_on(path)),
        )
    }

    #[test]
    fn a_path_is_spelled_one_way_whatever_its_case_its_alias_and_its_platform_folder() {
        assert_eq!(spelled(SECOND), "dlc_second:/x64/levels/town.rpf");
        assert_eq!(beside(&spelled(SECOND)), "levels/town.rpf");
        assert_eq!(beside(BASE), "levels/town.rpf");
        assert_eq!(beside("platform:/x64a.rpf"), "x64a.rpf");
    }

    #[test]
    fn the_last_pack_to_invalidate_an_archive_and_turn_its_own_copy_on_is_the_one_that_is_on() {
        let mut switching = two_packs();
        // Nothing switched: the base game's is on, and neither pack's is held.
        assert_eq!(
            stands(&switching),
            ([true, false, false], [true, false, false])
        );
        // The first pack takes the archive over: the base game's is held and on no more.
        switching.switch(BASE, false);
        assert_eq!(
            stands(&switching),
            ([true, false, false], [false, false, false]),
            "invalidated, and no copy on yet"
        );
        switching.switch(FIRST, true);
        assert_eq!(
            stands(&switching),
            ([true, true, false], [false, true, false])
        );
        // The second takes it over from the first, whose copy lies at the same path beside its device.
        switching.switch(BASE, false);
        switching.switch(SECOND, true);
        assert_eq!(
            stands(&switching),
            ([true, true, true], [false, false, true])
        );
        // And an archive of the base game turned on again is on again.
        switching.switch(BASE, true);
        assert_eq!(stands(&switching).1, [true, false, true]);
    }

    #[test]
    fn an_archive_of_a_pack_that_no_data_file_registers_is_not_held_and_one_of_the_base_game_is() {
        let mut switching = two_packs();
        assert!(!switching.holds("dlc_first:/x64/levels/left.rpf/left.ymap"));
        // The first statement of an archive stands: one registered off is not turned on by being registered again.
        switching.register(FIRST, true);
        assert_eq!(switching, two_packs());
        // A file of the pack's own archive, in no nested one, and a nested archive of a device that is no pack's.
        assert!(switching.is_on("dlc_first:/content.xml"));
        assert!(switching.is_on("platform:/levels/left.rpf/left.ymap"));
        assert!(switching.is_on("update:/x64/levels/left.rpf/left.ymap"));
        // An archive nested in a registered one stands as the one that holds it.
        let inner = "dlc_first:/x64/levels/town.rpf/inner.rpf/in.ymap";
        assert!(!switching.holds(inner));
        let mut on = two_packs();
        on.switch(FIRST, true);
        assert!(on.is_on(inner));
    }

    #[test]
    fn a_map_is_invalidated_by_its_name_and_a_name_that_is_neither_an_archives_nor_a_maps_switches_nothing(
    ) {
        let mut switching = two_packs();
        switching.switch("town.ymap", false);
        switching.switch("town.txt", true);
        assert_eq!(switching, two_packs());
        assert!(!switching.invalidates_map("town_interior_v_shop_milo_"));
        switching.switch("Town_Interior_V_Shop_Milo_.interior", false);
        assert!(switching.invalidates_map("town_interior_v_shop_milo_"));
        assert!(!switching.invalidates_map("town"));
        switching.switch("town_interior_v_shop_milo_.interior", true);
        assert_eq!(switching, two_packs());
        assert!(Switching::default().is_on("dlc_first:/x64/levels/left.rpf/left.ymap"));
    }

    #[test]
    fn a_copy_stands_in_for_the_map_whose_name_it_carries_behind_a_prefix_and_for_no_other() {
        // The base game's maps and an earlier pack's copies lie in invalidated archives, and the last pack's copies in one that is on.
        let names = [
            ("town", false),
            ("town_lod", false),
            ("stall_day", false),
            ("hei_town", false),
            ("hei_extra", false),
            ("apa_town", true),
            ("m25_2_town_lod", true),
            ("apa_props_day", true),
        ];
        let copies = Copies::of(names.into_iter());
        // A map of the base game a pack that is on carries a copy of, behind a prefix of one part or of two.
        assert!(copies.stand_in_for("town") && copies.stand_in_for("town_lod"));
        // An earlier pack's copy of a map the pack that is on carries too.
        assert!(copies.stand_in_for("hei_town"));
        // What no pack that is on carries a copy of stays: a map of the base game, and an earlier pack's own.
        assert!(!copies.stand_in_for("stall_day"), "`day` is no map's name");
        assert!(!copies.stand_in_for("hei_extra"));
        // With no archive on that carries a copy, nothing stands in.
        let none = Copies::of(names.into_iter().map(|(name, _)| (name, false)));
        assert!(!none.stand_in_for("town") && !none.stand_in_for("hei_town"));
        // A pack's copy whose base map an archive that is on gives again.
        let back = Copies::of([("town", true), ("hei_town", false)].into_iter());
        assert!(back.stand_in_for("hei_town"));
    }
}
