//! `openrage-cli rpf map-entity add|new|remove` over a GTA VI map body of an archive: entities
//! copied in, a new one of an archetype placed, or one removed, with its parent map's child count
//! and every map of the archive that names it renumbered and its extents following; each body that
//! changed written as a loose resource that `rpf scan-open` reads at offset 0.

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use or_io::container::rpf::{
    read_rpf9_body, write_rpf9_resource, Rpf9BodyKind, Rpf9Scan, Rpf9Sections, Rpf9ZlibRun,
};
use or_io::gta6::hash::{name_hash32, name_hash64};
use or_io::gta6::map::grow::lod_parent;
use or_io::gta6::map::links::{self, Links};
use or_io::gta6::map::{self, MapBody, MapData};

pub use or_world_gta6::edit::entities as place;

use place::{gta6_entity_edit, Gta6Archetypes, Gta6EntityEdit, Gta6Extents, Gta6Placement};

const USAGE: &str = "usage: rpf map-entity add <archive.rpf> <offset> <entity>[,<entity>...] <out_dir> [--orphan] [--offset <x,y,z>] [--limit <bytes>]\n       rpf map-entity new <archive.rpf> <offset> <archetype> <x,y,z> <out_dir> [--from <entity>] [--limit <bytes>]\n       rpf map-entity remove <archive.rpf> <offset> <entity> <out_dir> [--limit <bytes>]";

/// What a run asks of the map.
enum Request {
    Copies(Vec<usize>, bool, [f32; 3]),
    /// The archetype as typed, where it stands, and the entity whose record it starts from.
    New(String, [f32; 3], Option<usize>),
    Remove(usize),
}

pub(crate) fn cmd_map_entity(args: &[String]) -> Result<(), String> {
    let (limit, args) = super::rpf::split_limit(args)?;
    let (orphan, args) = take_flag(args, "--orphan");
    let (shift, args) = take_value(args, "--offset")?;
    let (from, args) = take_value(args, "--from")?;
    let [verb, path, offset, what, rest @ ..] = args.as_slice() else {
        return Err(USAGE.to_string());
    };
    let request = match (verb.as_str(), rest) {
        ("add", [_]) => {
            if from.is_some() {
                return Err("--from names the record a new entity starts from; add copies the entities it is given".to_string());
            }
            let shift = (shift.as_deref().map(point)).transpose()?;
            let entities = (what.split(',').map(entity_number)).collect::<Result<Vec<_>, _>>()?;
            Request::Copies(entities, orphan, shift.unwrap_or([0.0; 3]))
        }
        ("new", [at, _]) => {
            if orphan {
                return Err("a new entity is always an orphan".to_string());
            }
            if shift.is_some() {
                return Err(
                    "--offset moves copies; new takes the position it stands at".to_string()
                );
            }
            let from = (from.as_deref().map(entity_number)).transpose()?;
            Request::New(what.clone(), point(at)?, from)
        }
        ("remove", [_]) => {
            if orphan {
                return Err("--orphan is the form of an added entity".to_string());
            }
            if shift.is_some() || from.is_some() {
                return Err("remove takes no --offset or --from".to_string());
            }
            Request::Remove(entity_number(what)?)
        }
        _ => return Err(USAGE.to_string()),
    };
    let out = rest.last().ok_or(USAGE)?;
    let offset = super::rpf::parse_offset(offset)?;
    let file = File::open(path.as_str()).map_err(|e| format!("open({path}): {e}"))?;
    let target = body_at(&file, offset, limit)?;
    let Ok(MapBody::Data(m)) = map::open(&target.virtual_section, &target.physical) else {
        return Err(format!("the body at {offset:#X} is no CMapData that reads"));
    };
    let parent = |k: usize| -> Result<Option<u32>, String> {
        let p = lod_parent(&target, k).map_err(|e| e.to_string())?;
        Ok(p.map(|(name, _)| name))
    };
    let parents: Vec<u32> = match &request {
        Request::Copies(from, ..) => (from.iter().map(|k| parent(*k)))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect(),
        Request::Remove(k) => parent(*k)?.into_iter().collect(),
        Request::New(..) => Vec::new(),
    };
    let (offsets, others, archetypes) = related(&file, offset, m.name, &parents, limit)?;
    let (edit, said) = match request {
        Request::Copies(from, orphan, shift) => {
            let said = format!("{} {} copied", plural(from.len()), list(&from));
            let edit = Gta6EntityEdit::Copies {
                from,
                orphan,
                offset: shift,
            };
            (edit, said)
        }
        Request::New(typed, at, from) => {
            let (name, word, stated) = archetype_named(&typed, &m, &archetypes)?;
            let template = match from {
                Some(k) => k,
                None => template(&m, word)?,
            };
            let placement = Gta6Placement {
                position: at,
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale_xy: 1.0,
                scale_z: 1.0,
            };
            let edit = Gta6EntityEdit::New {
                template,
                name,
                word,
                at: placement,
            };
            let known = match stated {
                true => "",
                false => " (no map types body of this archive states it)",
            };
            let said = format!(
                "a new entity of the archetype {name:#010X}{known} at ({}, {}, {}) made from entity {template}'s record",
                at[0], at[1], at[2]
            );
            (edit, said)
        }
        Request::Remove(k) => (Gta6EntityEdit::Remove(k), format!("entity {k} removed")),
    };
    let done = gta6_entity_edit(&target, &others, &edit, &archetypes)?;
    let added = match done.added.as_slice() {
        [] => String::new(),
        [k] => format!(" as entity {k}"),
        ks => format!(" as entities {}", list(ks)),
    };
    // Every body is written only once each reads back as a map.
    let mut files = vec![(offset, loose(&done.map)?)];
    for (k, body) in &done.others {
        if let Some(at) = offsets.get(*k) {
            files.push((*at, loose(body)?));
        }
    }
    std::fs::create_dir_all(out.as_str()).map_err(|e| format!("create {out}: {e}"))?;
    let extents = extents_said(done.extents);
    println!(
        "{said}{added}; {extents}; {} other maps changed",
        files.len() - 1
    );
    println!("{}", length_said(done.bytes));
    for (at, bytes) in &files {
        let to = Path::new(out.as_str()).join(format!("{at:#X}.rsc"));
        std::fs::write(&to, bytes).map_err(|e| format!("write {}: {e}", to.display()))?;
        println!("wrote {} ({} bytes)", to.display(), bytes.len());
    }
    println!("{}", archive_said(done.bytes));
    println!("This checks the maps' bytes. It does not test that GTA VI loads them.");
    Ok(())
}

/// `args` without `flag`, and whether it was there.
fn take_flag(args: Vec<String>, flag: &str) -> (bool, Vec<String>) {
    let had = args.iter().any(|a| a == flag);
    (had, args.into_iter().filter(|a| a != flag).collect())
}

/// `args` without `flag` and the word after it, and that word.
fn take_value(mut args: Vec<String>, flag: &str) -> Result<(Option<String>, Vec<String>), String> {
    let Some(i) = args.iter().position(|a| a == flag) else {
        return Ok((None, args));
    };
    if i + 1 >= args.len() {
        return Err(format!("{flag} needs a value"));
    }
    let value = args.remove(i + 1);
    args.remove(i);
    Ok((Some(value), args))
}

fn entity_number(word: &str) -> Result<usize, String> {
    (word.trim().parse()).map_err(|_| format!("'{word}' is not an entity number"))
}

/// A position typed as `x,y,z`.
fn point(word: &str) -> Result<[f32; 3], String> {
    let not = || format!("'{word}' is not a position x,y,z");
    let parts = (word.split(',').map(|p| p.trim().parse::<f32>()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| not())?;
    match parts.as_slice() {
        &[x, y, z] if [x, y, z].iter().all(|v| v.is_finite()) => Ok([x, y, z]),
        _ => Err(not()),
    }
}

fn plural(n: usize) -> &'static str {
    match n {
        1 => "entity",
        _ => "entities",
    }
}

fn list(ks: &[usize]) -> String {
    ks.iter()
        .map(|k| k.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The archetype `typed` names: its 32-bit name, the word an entity names it by, and whether `archetypes` states it.
// Text is hashed, and a `0x` name is looked up.
pub fn archetype_named(
    typed: &str,
    m: &MapData,
    archetypes: &Gta6Archetypes,
) -> Result<(u32, u64, bool), String> {
    let stated = |word: u64| archetypes.contains_key(&word);
    if let Some(hex) = typed
        .strip_prefix("0x")
        .or_else(|| typed.strip_prefix("0X"))
    {
        let name = u32::from_str_radix(hex, 16)
            .map_err(|_| format!("'{typed}' is not a 32-bit archetype name"))?;
        let word = (archetypes.values().find(|a| a.name == name).map(|a| a.name_word))
            .or_else(|| (m.entities.iter().find(|e| e.archetype_name == name)).map(|e| e.archetype_word))
            .ok_or_else(|| format!("the archetype {name:#010X} is in no map types body of the archive and no entity of the map names it, so the 64-bit word an entity names it by is not known: give its name as text"))?;
        return Ok((name, word, stated(word)));
    }
    let text = typed.trim().to_ascii_lowercase();
    if text.is_empty() {
        return Err("the archetype's name is empty".to_string());
    }
    let word = name_hash64(text.as_bytes());
    Ok((name_hash32(text.as_bytes()), word, stated(word)))
}

/// The entity whose record a new one of the archetype `word` starts from.
// The first that is no interior and places that archetype, else the first HD or ORPHANHD one, else
// the first that is no interior.
pub fn template(m: &MapData, word: u64) -> Result<usize, String> {
    let entities = &m.entities;
    (entities.iter().position(|e| !e.interior && e.archetype_word == word))
        .or_else(|| (entities.iter()).position(|e| !e.interior && matches!(e.lod_level, 0 | 5)))
        .or_else(|| entities.iter().position(|e| !e.interior))
        .ok_or_else(|| "the map places no CEntityDef to start a new entity from: an entity is added as a copy of a record the map holds".to_string())
}

fn extents_said(extents: Gta6Extents) -> &'static str {
    match extents {
        Gta6Extents::Kept => "the map's extents already hold it",
        Gta6Extents::Grown => "the map's extents grown over each entity added",
        Gta6Extents::PositionOnly => "the map's extents grown to hold each entity added, over its position alone where no map types body of the archive states its archetype's box or stream distance",
        Gta6Extents::Recomputed => "its entitiesExtents recomputed over the boxes left",
        Gta6Extents::BoxNotKnown => "its entitiesExtents kept, as no map types body of the archive holds the box of every entity left",
    }
}

/// Whether the body grew or shrank, by its two sections' bytes before and after.
fn length_said((before, after): (usize, usize)) -> String {
    match after.cmp(&before) {
        std::cmp::Ordering::Greater => format!("the body grew from {before} to {after} bytes"),
        std::cmp::Ordering::Less => format!("the body shrank from {before} to {after} bytes"),
        std::cmp::Ordering::Equal => format!("the body keeps its length of {before} bytes"),
    }
}

/// The kind of archive the body goes back in, by whether its length changed.
fn archive_said((before, after): (usize, usize)) -> &'static str {
    match before == after {
        true => "The body keeps its length: put back in its archive, it goes in a patched copy where it deflates into its row's chunks, whose table is unchanged and which no run of the game has loaded, else in a rebuilt archive, which the game refuses at mount because only its maker can sign the table.",
        false => "A patched copy keeps every length its row's chunks state, so a body that grew or shrank goes back in its archive only as a rebuilt archive, which the game refuses at mount because only its maker can sign the table.",
    }
}

fn body_at(file: &File, offset: u64, limit: u64) -> Result<Rpf9Sections, String> {
    let (find, bytes) = read_rpf9_body(file, offset, limit).map_err(|e| e.to_string())?;
    Rpf9Sections::of(&find, &bytes)
        .ok_or_else(|| format!("the body at {offset:#X} is not a resource"))
}

/// Every CMapData body of the archive but the one at `skip` that names the map `name` as a parent
/// or is one of the maps `parents`, with its offset, and each archetype its map types bodies state;
/// refused where a body does not read, as it may be one.
fn related(
    file: &File,
    skip: u64,
    name: u32,
    parents: &[u32],
    limit: u64,
) -> Result<(Vec<u64>, Vec<Rpf9Sections>, Gta6Archetypes), String> {
    let cancelled = super::jobs::on_interrupt();
    let (mut offsets, mut bodies) = (Vec::new(), Vec::new());
    let mut archetypes = Gta6Archetypes::new();
    for find in Rpf9Scan::new(file, 0..u64::MAX).map_err(|e| e.to_string())? {
        if cancelled.is_set() {
            return Err("cancelled".to_string());
        }
        let find = find.map_err(|e| e.to_string())?;
        let starts = matches!(
            find.kind,
            Rpf9BodyKind::Zlib(Rpf9ZlibRun {
                resource: Some(_),
                signature: None,
                ..
            })
        );
        if !starts || find.stored_len.is_none() || find.offset == skip {
            continue;
        }
        let at = find.offset;
        let unknown = |why: String| {
            format!("the body at {at:#X} does not read, so whether it names the map is not known: {why}")
        };
        let s = body_at(file, at, limit).map_err(unknown)?;
        let root = map::root_type(&s.virtual_section);
        if root == Some(map::C_MAP_TYPES) {
            if let Ok(MapBody::Types(t)) = map::open(&s.virtual_section, &s.physical) {
                archetypes.extend((t.archetypes.iter()).map(|a| (a.name_word, a.clone())));
            }
            continue;
        }
        if root != Some(map::C_MAP_DATA) {
            continue;
        }
        let named = match links::open(&s.virtual_section, &s.physical) {
            Ok((MapBody::Data(m), Ok(Links::Data(l)))) => {
                parents.contains(&m.name) || l.lod_parents.iter().any(|p| p.name == name)
            }
            Ok((_, Err(e))) | Err(e) => return Err(unknown(e.to_string())),
            Ok(_) => false,
        };
        if named {
            offsets.push(at);
            bodies.push(s);
        }
    }
    Ok((offsets, bodies, archetypes))
}

/// `s` as a loose resource, once it reads back as a map.
fn loose(s: &Rpf9Sections) -> Result<Vec<u8>, String> {
    let saved = write_rpf9_resource(s).map_err(|e| e.to_string())?;
    let (find, bytes) = read_rpf9_body(Cursor::new(&saved), 0, u64::MAX)
        .map_err(|e| format!("the written resource does not read back: {e}"))?;
    let back = Rpf9Sections::of(&find, &bytes).ok_or("the written resource does not read back")?;
    match map::open(&back.virtual_section, &back.physical) {
        Ok(MapBody::Data(_)) => Ok(saved),
        Ok(MapBody::Types(_)) => Err("the written map reads back as map types".to_string()),
        Err(e) => Err(format!("the written map does not read back: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_verb_entity_or_form_it_does_not_know_is_refused_before_any_file_is_read() {
        let missing = "no-such-archive.rpf";
        let refused = |args: &[&str]| cmd_map_entity(&words(args)).expect_err("refused");
        assert_eq!(refused(&["move", missing, "0", "1", "out"]), USAGE);
        assert_eq!(refused(&["add", missing, "0", "1"]), USAGE);
        assert_eq!(refused(&["new", missing, "0", "prop_bench", "out"]), USAGE);
        let err = refused(&["remove", missing, "0", "1", "out", "--orphan"]);
        assert!(err.contains("an added entity"), "{err}");
        let err = refused(&["add", missing, "0", "x", "out"]);
        assert!(err.contains("not an entity number"), "{err}");
        let err = refused(&["add", missing, "0", "1,y", "out"]);
        assert!(err.contains("'y' is not an entity number"), "{err}");
        let err = refused(&["add", missing, "0", "1", "out", "--offset", "1,2"]);
        assert!(err.contains("not a position"), "{err}");
        let err = refused(&["add", missing, "0", "1", "out", "--from", "0"]);
        assert!(err.contains("--from"), "{err}");
        let err = refused(&["new", missing, "0", "a", "1,2,nan", "out"]);
        assert!(err.contains("not a position"), "{err}");
        let err = refused(&["new", missing, "0", "a", "1,2,3", "out", "--orphan"]);
        assert!(err.contains("always an orphan"), "{err}");
        let err = refused(&["remove", missing, "0", "1", "out", "--offset", "1,2,3"]);
        assert!(err.contains("no --offset"), "{err}");
        let err = refused(&["add", missing, "0", "1", "out", "--offset"]);
        assert!(err.contains("needs a value"), "{err}");
        let err = refused(&["add", missing, "0x10", "1,0", "out", "--orphan"]);
        assert!(err.contains("open(no-such-archive.rpf)"), "{err}");
        let err = refused(&["new", missing, "0x10", "a", "1,2,3", "out", "--from", "2"]);
        assert!(err.contains("open(no-such-archive.rpf)"), "{err}");
    }

    #[test]
    fn a_position_is_three_finite_numbers_and_a_flag_s_value_is_taken_with_it() {
        assert_eq!(point(" 1.5, -2,3 "), Ok([1.5, -2.0, 3.0]));
        assert!(point("1,2,3,4").is_err());
        assert!(point("1,2,inf").is_err());
        let (value, rest) = take_value(words(&["a", "--from", "3", "b"]), "--from").expect("taken");
        assert_eq!((value.as_deref(), rest), (Some("3"), words(&["a", "b"])));
        let (had, rest) = take_flag(words(&["--orphan", "a"]), "--orphan");
        assert_eq!((had, rest), (true, words(&["a"])));
    }

    #[test]
    fn the_body_s_length_says_which_kind_of_archive_it_goes_back_in() {
        assert_eq!(length_said((10, 26)), "the body grew from 10 to 26 bytes");
        assert_eq!(length_said((26, 10)), "the body shrank from 26 to 10 bytes");
        assert_eq!(
            length_said((10, 10)),
            "the body keeps its length of 10 bytes"
        );
        assert!(archive_said((10, 26)).contains("only as a rebuilt archive"));
        assert!(archive_said((26, 10)).contains("the game refuses"));
        let same = archive_said((10, 10));
        assert!(same.contains("patched copy where it deflates"), "{same}");
        assert!(same.contains("no run of the game"), "{same}");
    }

    #[test]
    fn an_archetype_is_hashed_from_text_or_looked_up_by_its_name_and_a_template_found() {
        use or_io::gta6::map::{Aabb, Entity};
        let entity = |interior: bool, word: u64, name: u32, lod_level: u8| Entity {
            interior,
            id: 1,
            rotation: [0.0, 0.0, 0.0, 1.0],
            archetype_word: word,
            position: [0.0; 3],
            archetype_name: name,
            flags: 0,
            scale_xy: 1.0,
            scale_z: 1.0,
            parent_index: -1,
            hash_e74c3c23: -1,
            lod_dist: -1.0,
            child_lod_dist: 0.0,
            num_children: u32::from(!matches!(lod_level, 0 | 5)),
            tint_value: 0,
            priority_level: 0,
            lod_level,
        };
        let cube = Aabb {
            min: [-1.0; 3],
            max: [1.0; 3],
        };
        let m = MapData {
            name: 1,
            name_word: 2,
            parent: 0,
            hash_6c0f9c8c: 0,
            hash_9e8d32a0: 0,
            hash_ec16451d: 0,
            hash_36c898aa: 0,
            flags: 0,
            content_flags: 0,
            streaming_extents: cube,
            entities_extents: cube,
            entities: vec![
                entity(true, 7, 0x70, 5),
                entity(false, 8, 0x80, 1),
                entity(false, 9, 0x90, 5),
            ],
            prop_lists: Vec::new(),
            grass_lists: Vec::new(),
        };
        let none = Gta6Archetypes::new();
        let (name, word, stated) = archetype_named(" Prop_Bench ", &m, &none).expect("text");
        assert_eq!(
            (name, word),
            (name_hash32(b"prop_bench"), name_hash64(b"prop_bench"))
        );
        assert!(!stated);
        assert_eq!(archetype_named("0x80", &m, &none), Ok((0x80, 8, false)));
        let err = archetype_named("0x81", &m, &none).expect_err("not known");
        assert!(err.contains("give its name as text"), "{err}");
        // The entity of that archetype, else the first HD or ORPHANHD one; never an interior.
        assert_eq!(template(&m, 8), Ok(1));
        assert_eq!(template(&m, 7), Ok(2));
        assert_eq!(template(&m, 3), Ok(2));
        let interiors = MapData {
            entities: vec![entity(true, 7, 0x70, 5)],
            ..m
        };
        assert!(template(&interiors, 7).is_err());
    }

    #[test]
    fn a_new_entity_of_an_archetype_named_takes_the_defaults_its_map_types_state() {
        // The Map screen's New: the archetype by its name, the record the verb starts from, the edit.
        use or_io::gta6::map::ArchetypeClass;
        use place::made_up::{archetype, entity, lod_entity, map_of, MAP, WORD};
        /// `LODTYPES_DEPTH_ORPHANHD`.
        const ORPHAN_HD: u8 = 5;
        let s = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1), lod_entity(2, 1)]);
        let Ok(MapBody::Data(m)) = map::open(&s.virtual_section, &s.physical) else {
            panic!("a map");
        };
        let archetypes = Gta6Archetypes::from([(
            WORD,
            archetype(ArchetypeClass::Base, WORD, 0xAAAA_0001, 300.0),
        )]);
        let named = archetype_named("0xAAAA0001", &m, &archetypes).expect("known");
        assert_eq!(named, (0xAAAA_0001, WORD, true));
        let template = template(&m, WORD).expect("a record");
        assert_eq!(template, 0, "the first HD or ORPHANHD one");
        let at = Gta6Placement {
            position: [4.0, 5.0, 6.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        let edit = Gta6EntityEdit::New {
            template,
            name: named.0,
            word: named.1,
            at,
        };
        let done = gta6_entity_edit(&s, &[], &edit, &archetypes).expect("added");
        let read = |s: &Rpf9Sections| match map::open(&s.virtual_section, &s.physical) {
            Ok(MapBody::Data(m)) => m,
            _ => panic!("a map"),
        };
        let e = &read(&done.map).entities[2];
        assert_eq!((e.archetype_word, e.archetype_name), (WORD, 0xAAAA_0001));
        assert_eq!(e.position, [4.0, 5.0, 6.0]);
        // −1 is where the archetype's stream distance applies, and the extents reach it.
        assert_eq!(
            (e.lod_dist, e.lod_level, e.num_children),
            (-1.0, ORPHAN_HD, 0)
        );
        assert_eq!(done.extents, Gta6Extents::Grown);
        let grown = read(&done.map).streaming_extents;
        assert_eq!(grown.max, [304.0, 305.0, 306.0]);
    }
}
