//! The reference index over a synthesised install: files whose facts are written here, as the
//! readers state them, and none read from a game.

use std::collections::HashSet;

use or_io::gta6::anim::{
    AnimResource, AnimSet, Animation, ExpressionTracks, Expressions, RootKind,
};
use or_io::gta6::hash::{name_hash32, name_hash64};
use or_io::gta6::headerless::{Bone, Dictionary, Entry, FilterTrack, Fragment, FragmentGroup};
use or_io::gta6::map::{Archetype, ArchetypeClass};
use or_io::gta6::ped_assets::{PedAssetList, TextureEntry};
use or_io::gta6::ped_catalogue::{AssetKit, AssetState, PedCatalogue};
use or_io::meta::instance::HashedString;
use or_io::meta::{MetaInstance, Value};

use super::bodies;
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
        vec![
            (Expect::Drawable, stem64),
            (Expect::Model, stem64),
            (Expect::Model, stem32)
        ]
    );
    assert_eq!(
        named_provides("particles", Some("core.#pt")),
        vec![
            (Expect::ParticleAsset, Key::H64(name_hash64(b"core"))),
            (Expect::ParticleAsset, Key::H32(name_hash32(b"core")))
        ]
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

fn facts(inner: &[&str], kind: &str) -> Facts {
    Facts {
        place: place("a.rpf", inner),
        kind: kind.into(),
        provides: Vec::new(),
        states: Vec::new(),
    }
}

fn found(index: &Index, id: usize, expect: Expect, key: Key) -> Vec<usize> {
    let uses = index.uses(id);
    let used = uses.iter().find(|u| u.stated == Stated { expect, key });
    used.map(|u| u.found.clone())
        .unwrap_or_else(|| panic!("{expect:?} {key} is not stated by {id}: {uses:?}"))
}

fn resource(
    root: RootKind,
    key: u32,
    sets: Vec<AnimSet>,
    external_sets: Vec<u32>,
    dictionaries: Vec<u32>,
) -> AnimResource {
    AnimResource {
        root,
        root_word: 0,
        name: String::new(),
        key,
        block_map: None,
        word_at_60: 0,
        word_at_98: None,
        sets,
        external_sets,
        animation_keys: Vec::new(),
        clips: Vec::new(),
        motions: Vec::new(),
        matchers: Vec::new(),
        dictionaries,
        end_region: None,
        sections: None,
        edited: false,
    }
}

fn set(key: u32, animations: &[u32]) -> AnimSet {
    AnimSet {
        name: String::new(),
        key,
        animations: (animations.iter())
            .map(|&key| Animation {
                key,
                ..Animation::default()
            })
            .collect(),
    }
}

#[test]
fn a_clip_dictionary_holds_its_key_and_lists_its_animations_and_a_motion_finds_it_by_its_key() {
    let read = [
        resource(
            RootKind::ClipDictionary,
            0xC1,
            vec![set(0x51, &[0xA1, 0xA2])],
            vec![0x52],
            Vec::new(),
        ),
        resource(
            RootKind::AnimationSet,
            0,
            vec![set(0x52, &[])],
            Vec::new(),
            Vec::new(),
        ),
        resource(
            RootKind::MotionDictionary,
            0,
            Vec::new(),
            Vec::new(),
            vec![0xC1, 0xC9],
        ),
    ];
    let files = (read.iter().enumerate())
        .map(|(n, r)| {
            let name = n.to_string();
            let mut f = facts(&[name.as_str()], "clip dictionary");
            bodies::animations(r, &mut f);
            f
        })
        .collect();
    let index = Index::new(files);
    assert_eq!(index.holders(Expect::ClipDictionary, Key::H32(0xC1)), &[0]);
    assert!(index
        .holders(Expect::ClipDictionary, Key::H32(0))
        .is_empty());
    assert_eq!(found(&index, 0, Expect::Member, Key::H32(0xA2)), vec![0]);
    assert_eq!(
        found(&index, 0, Expect::AnimationSet, Key::H32(0x52)),
        vec![1]
    );
    assert_eq!(
        found(&index, 2, Expect::ClipDictionary, Key::H32(0xC1)),
        vec![0]
    );
    assert!(found(&index, 2, Expect::ClipDictionary, Key::H32(0xC9)).is_empty());
    assert_eq!(index.used_by(0), &[2]);
    // A set the dictionary stores itself is held, not stated.
    assert!(index.uses(0).iter().all(|u| u.stated.key != Key::H32(0x51)));
}

fn bone(hash: u32) -> Bone {
    Bone {
        name: String::new(),
        hash,
        parent: None,
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [0.0; 3],
        scale: [1.0; 3],
        inverse_bind: [[0.0; 3]; 4],
    }
}

fn skeleton(name: &str, hashes: &[u32]) -> Facts {
    let mut f = facts(&[name], "drawable");
    bodies::bones(&hashes.iter().map(|&h| bone(h)).collect::<Vec<_>>(), &mut f);
    f
}

fn track(track: u32) -> FilterTrack {
    FilterTrack {
        track,
        weight: 1.0,
        group: 0,
        word_2c: 0,
    }
}

#[test]
fn a_frame_filter_fits_the_skeletons_holding_every_bone_it_names_that_some_skeleton_holds() {
    let dictionary = Dictionary {
        entries: vec![
            (
                7,
                Ok(Entry::FrameFilter {
                    name: "pack:/upper.iff".into(),
                    // 99 is in no skeleton, so it is a track, and 0xFFFFFFFF names none.
                    tracks: [1, 2, 3, u32::MAX, 99].map(track).to_vec(),
                }),
            ),
            (
                8,
                Ok(Entry::FrameFilter {
                    name: "pack:/arm.iff".into(),
                    tracks: vec![track(2)],
                }),
            ),
            (
                9,
                Ok(Entry::FrameFilter {
                    name: "pack:/tail.iff".into(),
                    tracks: vec![track(99)],
                }),
            ),
            (10, Ok(Entry::Word64(5))),
        ],
    };
    let mut filters = facts(&["filters.#fd"], "dictionary");
    let mut entries = Vec::new();
    assert!(bodies::filters(&dictionary, &mut filters, &mut entries));
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].kind, FRAME_FILTER);
    assert_eq!(entries[0].place.path(), "a.rpf/filters.#fd/upper.iff");
    assert_eq!(entries[0].opens_at(), "a.rpf/filters.#fd");
    let mut files = vec![
        skeleton("a.#dr", &[1, 2, 3]),
        skeleton("b.#dr", &[1, 2]),
        filters,
    ];
    files.extend(entries);
    let index = Index::new(files);
    let (upper, arm, tail) = (3, 4, 5);
    assert_eq!(index.fits(upper), &[0]);
    assert_eq!(index.fits(arm), &[0, 1]);
    assert!(index.fits(tail).is_empty() && index.uses(tail).is_empty());
    let uses = index.uses(upper);
    assert_eq!(uses.len(), 1, "a bone is no use of its own: {uses:?}");
    assert_eq!(uses[0].found, vec![0]);
    assert_eq!(
        uses[0].stated.to_string(),
        "skeleton holding the 3 bones it names"
    );
    assert_eq!(index.used_by(0), &[upper, arm]);
    assert_eq!(index.used_by(1), &[arm]);
    assert_eq!(
        found(&index, 2, Expect::Member, Key::H32(7)),
        vec![2, upper]
    );
    let steps = index.walk(2, 2, Direction::Uses);
    assert!(
        steps
            .iter()
            .any(|s| s.depth == 2 && s.from == upper && s.to == Some(0)),
        "{steps:?}"
    );
    assert!(!bodies::filters(
        &Dictionary {
            entries: vec![(1, Ok(Entry::Word64(2)))]
        },
        &mut facts(&["words"], "dictionary"),
        &mut Vec::new(),
    ));
}

#[test]
fn an_expression_set_holds_its_key_and_names_the_bones_it_reads_and_drives_and_not_its_controls() {
    let tracks = |ids: &[u32]| ExpressionTracks {
        tracks: ids.iter().map(|&id| (id, 0)).collect(),
        slots: Vec::new(),
        components: Vec::new(),
    };
    let set = Expressions {
        key: 0xE5,
        inputs: tracks(&[50]),
        bones: tracks(&[10]),
        bone_masks: Vec::new(),
        controls: tracks(&[51]),
        control_slots: Vec::new(),
        control_words: Vec::new(),
        facial_outputs: tracks(&[52]),
        outputs: Some(tracks(&[11])),
        output_masks: Vec::new(),
    };
    let mut f = facts(&["face"], "resource 0x45");
    bodies::expressions(&set, &mut f);
    assert_eq!(f.provides, vec![(Expect::ExpressionSet, Key::H32(0xE5))]);
    let stated: Vec<Key> = f.states.iter().map(|s| s.key).collect();
    assert_eq!(stated, vec![Key::H32(10), Key::H32(11)]);
    assert!(f.states.iter().all(|s| s.expect == Expect::Bone));
}

#[test]
fn a_fragment_holds_each_group_with_a_child_by_its_bone() {
    let group = |bone_hash, children: std::ops::Range<u16>, second_set| FragmentGroup {
        bone: 0,
        bone_hash,
        parent: None,
        child_groups: 0..0,
        children,
        second_set,
    };
    let fragment = Fragment {
        groups: vec![
            group(0xB1, 0..1, 0..0),
            group(0xB2, 1..1, 0..0),
            group(0xB3, 1..1, 0..2),
        ],
        ..Fragment::default()
    };
    let mut f = facts(&["car.#ft"], "fragment");
    bodies::children(&fragment, &mut f);
    let members = [Key::H32(0xB1), Key::H32(0xB3)];
    assert_eq!(f.provides, members.map(|k| (Expect::Member, k)).to_vec());
    assert_eq!(
        f.states.iter().map(|s| s.key).collect::<Vec<_>>(),
        members.to_vec()
    );
}

#[test]
fn a_particle_effect_names_its_textures_by_key_and_its_models_by_the_stem_after_the_dictionary() {
    let states = bodies::particle_states([0, 5], ["fx_dict/Prop_Can.#dr", "", "solo"]);
    assert_eq!(
        states,
        vec![
            (Expect::Texture, Key::H64(5)),
            (Expect::Model, Key::H64(name_hash64(b"prop_can"))),
            (Expect::Model, Key::H64(name_hash64(b"solo"))),
        ]
    );
}

#[test]
fn a_ped_catalogue_finds_its_drawable_and_through_the_asset_list_the_texture_of_each_map() {
    let drawable = name_hash64(b"zq_torso_000");
    let state = AssetState {
        name: 1,
        drawable,
        albedo: 0xA1,
        normal: 0xA2,
        material: 0,
        more: Vec::new(),
    };
    let catalogue = PedCatalogue {
        asset_lists: vec![vec![AssetKit {
            id: 1,
            template_name: 0,
            category: 0,
            states: vec![state],
        }]],
        set_lists: Vec::new(),
    };
    let mut list = PedAssetList::default();
    let entry = |texture| TextureEntry {
        word: 0,
        names: vec![(1, texture), (2, 0)],
    };
    list.albedos.insert(0xA1, entry(0x7E1));
    list.normals.insert(0xA2, entry(0x7E2));
    let mut by_catalogue = facts(&["peds.cat"], "headerless metadata");
    bodies::catalogue(&catalogue, &mut by_catalogue);
    let mut by_list = facts(&["assets.pso"], "PSO");
    bodies::asset_list(&list, &mut by_list);
    let mut model = facts(&["zq_torso_000.#dr"], "drawable");
    model.provides = named_provides("drawable", Some("zq_torso_000.#dr"));
    let mut pack = facts(&["zq.ttpf"], "texture pack");
    pack.provides = vec![(Expect::Texture, Key::H64(0x7E1))];
    let index = Index::new(vec![by_catalogue, by_list, model, pack]);
    assert_eq!(found(&index, 0, Expect::Model, Key::H64(drawable)), vec![2]);
    assert_eq!(found(&index, 0, Expect::PedAsset, Key::H64(0xA2)), vec![1]);
    assert_eq!(found(&index, 1, Expect::Texture, Key::H64(0x7E1)), vec![3]);
    assert!(found(&index, 1, Expect::Texture, Key::H64(0x7E2)).is_empty());
    assert!(index.uses(1).iter().all(|u| u.stated.key != Key::H64(0)));
    let steps = index.walk(0, 2, Direction::Uses);
    assert!(
        steps.iter().any(|s| s.depth == 2 && s.to == Some(3)),
        "{steps:?}"
    );
}

#[test]
fn a_ped_and_a_vehicle_definition_name_their_model_textures_clips_sounds_and_handling_by_width() {
    let mut ped = MetaInstance::new("CPedModelInfo::InitData");
    ped.set("Name", Value::String("A_M_Y_Zq".into()));
    ped.set("PedVoiceGroup", Value::Hash(HashedString::new("zq_voice")));
    let unnamed = HashedString {
        raw: String::new(),
        hash: 0x1234,
    };
    ped.set("ClipDictionaryName", Value::Hash(unnamed.clone()));
    // A model named by its hash alone is stated at 32 bits; a texture dictionary is then not stated.
    ped.set("PropsName", Value::Hash(unnamed));
    ped.set("ExpressionSetName", Value::Hash(HashedString::default()));
    let hashed = |name: &str| format!("hash_{:08X}", or_io::literal_string_hash(name.as_bytes()));
    let mut vehicle = MetaInstance::new(hashed("CVehicleModelInfo__InitData"));
    vehicle.set(hashed("txdName"), Value::String("zq_car_tx".into()));
    vehicle.set("handlingId", Value::String("ZQCAR".into()));
    let mut handling = MetaInstance::new("CHandlingData");
    handling.set("handlingName", Value::Hash(HashedString::new("zqcar")));
    let mut root = MetaInstance::new("CPedModelInfo__InitDataList");
    root.set(
        "InitDatas",
        Value::Array(vec![
            Value::Struct(Box::new(ped)),
            Value::Pointer(Some(Box::new(vehicle))),
        ]),
    );
    root.set(
        "Handling",
        Value::Map(vec![(Value::UInt(1), Value::Struct(Box::new(handling)))]),
    );
    let mut f = facts(&["peds.pso"], "PSO");
    bodies::tree(&root, &mut f);
    let stated: HashSet<(Expect, Key)> = f.states.iter().map(|s| (s.expect, s.key)).collect();
    let wide = Key::H64(name_hash64(b"a_m_y_zq"));
    let expected: HashSet<(Expect, Key)> = [
        (Expect::Model, wide),
        (Expect::TextureDictionary, wide),
        (Expect::Sound, Key::H32(name_hash32(b"zq_voice"))),
        (Expect::ClipDictionary, Key::H32(0x1234)),
        (Expect::Model, Key::H32(0x1234)),
        (
            Expect::TextureDictionary,
            Key::H64(name_hash64(b"zq_car_tx")),
        ),
        (Expect::Handling, Key::H32(name_hash32(b"zqcar"))),
    ]
    .into();
    assert_eq!(stated, expected);
    assert_eq!(
        f.provides,
        vec![(Expect::Handling, Key::H32(name_hash32(b"zqcar")))]
    );
    let mut none = facts(&["other.pso"], "PSO");
    bodies::tree(&MetaInstance::new("CPedModelInfo__Other"), &mut none);
    assert!(none.states.is_empty() && none.provides.is_empty());
}

#[test]
fn a_skeleton_use_says_how_many_bones_and_another_name_its_kind_and_key() {
    let skeleton = Stated {
        expect: Expect::Skeleton,
        key: Key::H32(4),
    };
    assert_eq!(
        skeleton.to_string(),
        "skeleton holding the 4 bones it names"
    );
    assert_eq!(texture(1).to_string(), "texture 0x0000000000000001");
    assert!(Expect::ALL
        .iter()
        .all(|e| Expect::from_code(e.code()) == Some(*e)));
}
