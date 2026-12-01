//! The reference index over a synthesised install: files whose facts are written here, as the
//! readers state them, and none read from a game.

use or_io::container::rpf::gta6_kinds::Gta6Kind;
use or_io::gta6::hash::{name_hash32, name_hash64};

use super::kept::{self, Archive, Kept};
use super::read::{named_provides, read_headerless};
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

fn facts(inner: &[&str], kind: &str) -> Facts {
    Facts {
        place: place("a.rpf", inner),
        kind: kind.into(),
        provides: Vec::new(),
        states: Vec::new(),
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
            provides: named_provides(Some(Gta6Kind::Drawable), Some("shirt.#dr")),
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
fn a_file_named_by_its_row_holds_the_hash_of_its_name_less_every_ending() {
    let stem64 = Key::H64(name_hash64(b"prop_bench"));
    let stem32 = Key::H32(name_hash32(b"prop_bench"));
    assert_eq!(
        named_provides(Some(Gta6Kind::Drawable), Some("x/y/Prop_Bench.#dr")),
        vec![
            (Expect::Drawable, stem64),
            (Expect::Model, stem64),
            (Expect::Model, stem32)
        ]
    );
    assert_eq!(
        named_provides(Some(Gta6Kind::Particles), Some("core.#pt")),
        vec![
            (Expect::ParticleAsset, Key::H64(name_hash64(b"core"))),
            (Expect::ParticleAsset, Key::H32(name_hash32(b"core")))
        ]
    );
    assert_eq!(
        named_provides(Some(Gta6Kind::ClipDictionary), Some("prop_bench.#cd")),
        vec![(Expect::ClipDictionary, stem32)]
    );
    assert!(named_provides(Some(Gta6Kind::Drawable), None).is_empty());
    assert!(named_provides(Some(Gta6Kind::Cloth), Some("prop_bench.x")).is_empty());
    assert!(named_provides(None, Some("prop_bench.x")).is_empty());
}

#[test]
fn a_headerless_body_its_reader_refuses_is_not_counted_as_read() {
    use or_io::container::rpf::{Rpf9Form, Rpf9Sections};
    let empty = Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: Vec::new(),
        physical: Vec::new(),
    };
    for kind in [
        Gta6Kind::Drawable,
        Gta6Kind::Fragment,
        Gta6Kind::DrawableDictionary,
        Gta6Kind::TextureDictionary,
        Gta6Kind::MapData,
        Gta6Kind::MapTypes,
    ] {
        let mut read = facts(&[], kind.label());
        assert!(
            !read_headerless(kind, None, &empty, &mut read, &mut Vec::new()),
            "an empty {kind:?} body is counted as read"
        );
    }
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
