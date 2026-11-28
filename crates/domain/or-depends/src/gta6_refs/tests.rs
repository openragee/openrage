//! The reference index over a synthesised install: files whose facts are written here, as the
//! readers state them, and none read from a game.

use or_io::gta6::hash::{name_hash32, name_hash64};
use or_io::gta6::map::{Archetype, ArchetypeClass};

use super::kept::{self, Archive, Kept};
use super::read::{archetype_states, named_provides};
use super::*;

const SHIRT: u64 = 0x1111_2222_3333_4444;
const SHIRT_NORMAL: u64 = 0x5555_6666_7777_8888;
const NOWHERE: u64 = 0x9999_AAAA_BBBB_CCCC;

fn place(file: &str, inner: &[&str]) -> Place {
    Place {
        file: file.to_string(),
        inner: inner.iter().map(|s| s.to_string()).collect(),
    }
}

fn texture(key: u64) -> Stated {
    Stated {
        expect: Expect::Texture,
        key: Key::H64(key),
    }
}

/// A drawable binding two textures and one the install holds nowhere, the texture dictionary
/// holding the first, and a loose pack holding the second.
fn install() -> Vec<Facts> {
    vec![
        Facts {
            place: place("levels.rpf", &["props.rpf", "shirt.#dr"]),
            kind: "drawable".into(),
            provides: named_provides("drawable", Some("shirt.#dr")),
            states: vec![texture(SHIRT), texture(SHIRT_NORMAL), texture(NOWHERE)],
        },
        Facts {
            place: place("levels.rpf", &["props.rpf", "shirt.#td"]),
            kind: "texture dictionary".into(),
            provides: vec![(Expect::Texture, Key::H64(SHIRT))],
            states: Vec::new(),
        },
        Facts {
            place: place("pack/ttdb/shirt.ttpf", &[]),
            kind: "texture pack".into(),
            provides: vec![(Expect::Texture, Key::H64(SHIRT_NORMAL))],
            states: Vec::new(),
        },
    ]
}

#[test]
fn a_drawable_finds_the_dictionary_and_pack_holding_its_textures_and_one_held_nowhere() {
    let index = Index::new(install());
    let drawable = index
        .find("levels.rpf/props.rpf/shirt.#dr")
        .expect("the drawable");
    let uses = index.uses(drawable);
    let found: Vec<(u64, Vec<usize>)> = (uses.iter())
        .map(|used| match used.stated.key {
            Key::H64(key) => (key, used.found.clone()),
            Key::H32(_) => panic!("a texture is named by 64 bits"),
        })
        .collect();
    assert_eq!(
        found,
        vec![(SHIRT, vec![1]), (SHIRT_NORMAL, vec![2]), (NOWHERE, vec![])],
    );
}

#[test]
fn the_dictionary_lists_the_drawable_under_used_by_and_the_drawable_lists_nothing() {
    let index = Index::new(install());
    let dictionary = index
        .find("LEVELS.RPF\\props.rpf\\SHIRT.#TD")
        .expect("the dictionary");
    assert_eq!(index.used_by(dictionary), &[0]);
    assert_eq!(index.used_by(2), &[0]);
    assert!(index.used_by(0).is_empty());
}

#[test]
fn a_file_is_found_by_its_last_part_only_where_one_file_has_it() {
    let mut files = install();
    files.push(Facts {
        place: place("other.rpf", &["shirt.#td"]),
        ..files[1].clone()
    });
    let index = Index::new(files);
    assert_eq!(index.find("shirt.ttpf"), Some(2));
    assert_eq!(index.find("shirt.#td"), None, "two files end in it");
    assert_eq!(index.find("no such file"), None);
}

#[test]
fn a_walk_round_a_cycle_ends_and_says_where_it_came_back() {
    // Each of two maps states the other as its parent.
    let map = |name: &str, other: &str| Facts {
        place: place("levels.rpf", &[name]),
        kind: "map data".into(),
        provides: vec![(Expect::Map, Key::H32(name_hash32(name.as_bytes())))],
        states: vec![Stated {
            expect: Expect::Map,
            key: Key::H32(name_hash32(other.as_bytes())),
        }],
    };
    let index = Index::new(vec![map("a", "b"), map("b", "a")]);
    let steps = index.walk(0, 50, Direction::Uses);
    let reached: Vec<(usize, usize, Option<usize>, bool)> = (steps.iter())
        .map(|s| (s.depth, s.from, s.to, s.again))
        .collect();
    assert_eq!(reached, vec![(1, 0, Some(1), false), (2, 1, Some(0), true)]);
    let back = index.walk(0, 50, Direction::UsedBy);
    assert_eq!(back.len(), 2, "{back:?}");
    assert!(back[1].again);
}

#[test]
fn a_walk_lists_a_name_held_nowhere_once_and_stops_at_its_depth() {
    let index = Index::new(install());
    let one = index.walk(0, 1, Direction::Uses);
    assert_eq!(one.len(), 3);
    assert_eq!((one[2].to, one[2].stated), (None, Some(texture(NOWHERE))));
    assert!(index.walk(1, 3, Direction::Uses).is_empty());
}

#[test]
fn a_dictionary_member_it_states_of_itself_is_found_inside_it_and_is_no_use_of_another() {
    let member = (Expect::Member, Key::H32(7));
    let index = Index::new(vec![Facts {
        place: place("a.rpf", &["dict"]),
        kind: "drawable dictionary".into(),
        provides: vec![member],
        states: vec![Stated {
            expect: member.0,
            key: member.1,
        }],
    }]);
    assert_eq!(index.uses(0)[0].found, vec![0]);
    assert!(index.used_by(0).is_empty());
    let steps = index.walk(0, 4, Direction::Uses);
    assert_eq!(steps.len(), 1);
    assert!(steps[0].again);
}

#[test]
fn a_file_named_by_its_row_holds_the_hash_of_its_name_less_every_ending() {
    let stem64 = Key::H64(name_hash64(b"prop_bench"));
    let stem32 = Key::H32(name_hash32(b"prop_bench"));
    assert_eq!(
        named_provides("drawable", Some("x/y/Prop_Bench.#dr")),
        vec![(Expect::Drawable, stem64)]
    );
    assert_eq!(
        named_provides("clip dictionary", Some("prop_bench.#cd")),
        vec![(Expect::ClipDictionary, stem32)]
    );
    assert!(named_provides("drawable", None).is_empty());
    assert!(named_provides("cloth", Some("prop_bench.x")).is_empty());
}

#[test]
fn an_archetype_states_each_name_it_sets_and_none_it_leaves_zero() {
    let archetype = Archetype {
        class: ArchetypeClass::Base,
        name: 1,
        name_word: 2,
        texture_dictionary: 3,
        drawable_dictionary: 0,
        drawable: 4,
        fragment: 0,
        lod_dist: 0.0,
        special_attribute: 0,
        bb_min: [0.0; 3],
        bb_max: [0.0; 3],
        bs_centre: [0.0; 3],
        bs_radius: 0.0,
        flags: 0,
        hd_texture_dist: 0.0,
        clip_dictionary: 5,
        physics_dictionary: 0,
        asset_type: 0,
        asset_name: 0,
    };
    let states: Vec<(Expect, Key)> = (archetype_states(&archetype).into_iter())
        .map(|s| (s.expect, s.key))
        .collect();
    assert_eq!(
        states,
        vec![
            (Expect::Drawable, Key::H64(4)),
            (Expect::TextureDictionary, Key::H64(3)),
            (Expect::ClipDictionary, Key::H32(5)),
        ]
    );
}

#[test]
fn a_kept_index_reads_back_whole_and_one_cut_or_of_another_version_is_refused() {
    let kept = Kept {
        archives: vec![Archive {
            file: "levels.rpf".into(),
            size: 10,
            table: 20,
            names: 30,
            facts: install(),
        }],
    };
    let folder = tempfile::tempdir().expect("a scratch folder");
    let path = folder.path().join("refs").join("index.refs");
    kept::save(&path, &kept).expect("it is kept");
    assert_eq!(kept::load(&path).expect("it reads"), kept);
    let bytes = kept::encode(&kept);
    assert!(kept::decode(&bytes[..bytes.len() - 1]).is_err());
    let mut other = bytes.clone();
    other[8] ^= 1;
    assert!(kept::decode(&other).is_err());
    assert_eq!(
        kept::load(&folder.path().join("none")).expect("none is kept"),
        Kept::default()
    );
}

#[test]
fn a_kept_archive_is_taken_only_at_the_size_table_and_names_it_was_read_at() {
    let kept = Kept {
        archives: vec![Archive {
            file: "levels.rpf".into(),
            size: 10,
            table: 20,
            names: 30,
            facts: Vec::new(),
        }],
    };
    assert!(kept.archive("levels.rpf", 10, 20, 30).is_some());
    assert!(kept.archive("levels.rpf", 11, 20, 30).is_none());
    assert!(kept.archive("levels.rpf", 10, 21, 30).is_none());
    assert!(kept.archive("levels.rpf", 10, 20, 31).is_none());
    assert!(kept.archive("audio.rpf", 10, 20, 30).is_none());
}
