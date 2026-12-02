//! What a map changed of its base is said by object: an entity moved is one move, an entity taken out of the middle is one deletion
//! whatever index the others have now, a copy is one addition, and a twin that moved is ambiguous and never a move.
//!
//! ⚠ The files are the crate's samples and the edits are `or_maps::edit`'s, so the clean checkout runs this.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec3;
use or_io::decl::File;
use or_io::meta::instance::HashedString;
use or_io::meta::typed::{
    CBaseArchetypeDef, CBaseArchetypeDefAny, CEntityDef, CEntityDefAny, CMapData, CMapTypes,
    CMloArchetypeDef,
};
use or_io::meta::{build_library, canonical, write_meta_binary, BinaryFormat, MetaInstance, Value};
use or_maps::changes::{
    entity_changes, map_changes, source_changes, types_changes, EntityChange, MapChanges, Matched,
    PackSources, SourceChanges,
};
use or_maps::edit::{add_entity, place_entity, pose_of, remove_entity};
use or_maps::facts::Name;
use or_maps::import::{add_files, Incoming};
use or_maps::sample::{child_map_file, map_file, types_file, Archetype, Entity};
use or_world::transform::Pose;

fn hash(name: &str) -> u32 {
    Name::from_text(name).hash
}

fn map(entities: &[Entity<'_>]) -> CMapData {
    CMapData::from_bytes(&map_file("harbour", entities, ([0.0; 3], [100.0; 3]))).unwrap()
}

/// Two level-of-detail parents with their children around a crate that has no parent: every link is an index of the list.
fn a_yard() -> Vec<Entity<'static>> {
    vec![
        Entity {
            children: 2,
            ..Entity::at("yard_lod_a", [10.0, 10.0, 0.0], 1)
        },
        Entity {
            parent: 0,
            ..Entity::at("yard_hd_a", [10.0, 12.0, 0.0], 2)
        },
        Entity::at("prop_crate_a", [20.0, 20.0, 0.5], 3),
        Entity {
            children: 2,
            ..Entity::at("yard_lod_b", [30.0, 10.0, 0.0], 4)
        },
        Entity {
            parent: 3,
            ..Entity::at("yard_hd_b", [30.0, 12.0, 0.0], 5)
        },
        Entity {
            parent: 3,
            yaw: 0.6,
            ..Entity::at("yard_hd_b", [30.0, 14.0, 0.0], 6)
        },
        Entity {
            parent: 0,
            ..Entity::at("yard_hd_a", [10.0, 14.0, 0.0], 7)
        },
    ]
}

fn indexes(changes: &MapChanges) -> (Vec<usize>, Vec<usize>, Vec<(usize, usize)>) {
    (
        changes.added.iter().map(|e| e.index).collect(),
        changes.deleted.iter().map(|e| e.index).collect(),
        (changes.changed.iter())
            .map(|k| (k.base.index, k.now.index))
            .collect(),
    )
}

#[test]
fn two_twins_with_one_archetype_and_one_guid_are_ambiguous_when_one_moved_and_never_a_move() {
    let twins = |second: [f32; 3]| {
        map(&[
            Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 9),
            Entity::at("prop_tree", [10.0, 20.0, 0.0], 7),
            Entity::at("prop_tree", second, 7),
        ])
    };
    let base = twins([14.0, 20.0, 0.0]);
    let now = twins([14.0, 23.0, 0.0]);
    let changes = map_changes(&base, &now);
    assert_eq!(
        indexes(&changes),
        (vec![], vec![], vec![]),
        "nothing is said to be added, deleted or moved"
    );
    assert_eq!(changes.unchanged, 2, "the twin that stands where it stood");
    assert_eq!(changes.ambiguous.len(), 1);
    let group = &changes.ambiguous[0];
    assert_eq!(group.archetype.hash, hash("prop_tree"));
    assert_eq!(
        group.base.iter().map(|e| e.index).collect::<Vec<_>>(),
        [2],
        "the index it has in the base"
    );
    assert_eq!(group.now.iter().map(|e| e.index).collect::<Vec<_>>(), [2]);
    assert_eq!(group.base[0].position, [14.0, 20.0, 0.0]);
    assert_eq!(group.now[0].position, [14.0, 23.0, 0.0]);

    // Both moved: neither is told from the other.
    let both = map(&[
        Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 9),
        Entity::at("prop_tree", [10.0, 21.0, 0.0], 7),
        Entity::at("prop_tree", [14.0, 23.0, 0.0], 7),
    ]);
    let changes = map_changes(&base, &both);
    assert_eq!(indexes(&changes), (vec![], vec![], vec![]));
    let group = &changes.ambiguous[0];
    assert_eq!(
        group.base.iter().map(|e| e.index).collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        group.now.iter().map(|e| e.index).collect::<Vec<_>>(),
        [1, 2]
    );

    // One twin fewer, and the other where it stood: a deletion, since which of two copies went says nothing.
    let one = map(&[
        Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 9),
        Entity::at("prop_tree", [14.0, 20.0, 0.0], 7),
    ]);
    let changes = map_changes(&base, &one);
    assert_eq!(indexes(&changes), (vec![], vec![1], vec![]));
    assert!(changes.ambiguous.is_empty());

    // One twin fewer, and the other moved: the tree that is left is either, so none is said to be deleted and none to have moved.
    let left = map(&[
        Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 9),
        Entity::at("prop_tree", [14.0, 23.0, 0.0], 7),
    ]);
    let group = |changes: &MapChanges| {
        assert_eq!(indexes(changes), (vec![], vec![], vec![]), "{changes:?}");
        assert_eq!(changes.ambiguous.len(), 1);
        let of = |held: &[or_maps::changes::EntityRef]| -> Vec<usize> {
            held.iter().map(|e| e.index).collect()
        };
        (
            of(&changes.ambiguous[0].base),
            of(&changes.ambiguous[0].now),
        )
    };
    assert_eq!(group(&map_changes(&base, &left)), (vec![1, 2], vec![1]));
    // And the other way, where the twins are the changed map's: a tree that is two now, neither where it stood.
    assert_eq!(group(&map_changes(&left, &base)), (vec![1], vec![1, 2]));
}

/// ⚠ The trap `or_maps::changes` states: the nearest step believes a place over a guid.
#[test]
fn an_entity_taken_out_and_another_of_its_archetype_put_in_read_as_one_moved_with_another_guid() {
    let base = map(&[
        Entity::at("prop_lamp", [0.0, 0.0, 0.0], 1),
        Entity::at("prop_lamp", [10.0, 0.0, 0.0], 2),
        Entity::at("prop_lamp", [20.0, 0.0, 0.0], 3),
    ]);
    // The second lamp is taken out, and a lamp with a guid of its own is put in far from where it stood.
    let now = map(&[
        Entity::at("prop_lamp", [0.0, 0.0, 0.0], 1),
        Entity::at("prop_lamp", [20.0, 0.0, 0.0], 3),
        Entity::at("prop_lamp", [900.0, 0.0, 0.0], 4),
    ]);
    let changes = map_changes(&base, &now);
    assert_eq!(indexes(&changes), (vec![], vec![], vec![(1, 2)]));
    assert_eq!(changes.unchanged, 2);
    // What tells a caller that no guid said so: the step that found it, and the guid that is another one.
    let kept = &changes.changed[0];
    assert_eq!(kept.matched, Matched::Nearest);
    assert_eq!(
        kept.changes,
        [
            EntityChange::Moved {
                from: [10.0, 0.0, 0.0],
                to: [900.0, 0.0, 0.0],
            },
            EntityChange::Guid { from: 2, to: 4 },
        ]
    );
}

/// A base and a changed map that hold one of everything: a move, a deletion, an addition, a parent taken out, twins of which one moved, and two trees no guid finds that stand nearest to one.
fn one_of_everything() -> (CMapData, CMapData) {
    let mut entities = a_yard();
    entities.push(Entity::at("prop_tree", [40.0, 40.0, 0.0], 7));
    entities.push(Entity::at("prop_tree", [44.0, 40.0, 0.0], 7));
    entities.push(Entity::at("prop_bench", [60.0, 60.0, 0.0], 20));
    entities.push(Entity::at("prop_bench", [61.0, 60.0, 0.0], 21));
    let base = map(&entities);

    let mut now = base.clone();
    let pose = pose_of(&now.entities[1]);
    place_entity(
        &mut now,
        1,
        Pose {
            position: pose.position + Vec3::X,
            ..pose
        },
    )
    .unwrap();
    now.entities[8].position.y = 47.0;
    now.entities[9].guid = 120;
    now.entities[9].position.x = 60.25;
    remove_entity(&mut now, 10).unwrap();
    remove_entity(&mut now, 3).unwrap();
    let donor = now.entities[2].clone();
    let stands = Pose {
        position: Vec3::new(70.0, 70.0, 0.0),
        ..pose_of(&donor)
    };
    add_entity(&mut now, &donor, Name::from_text("prop_crate_b"), stands).unwrap();
    (base, now)
}

fn entity(archetype: &str, guid: u32, position: [f32; 3]) -> CEntityDef {
    let mut entity = CEntityDef::default();
    entity.archetype_name = HashedString::new(archetype);
    entity.guid = guid;
    entity.position.x = position[0];
    entity.position.y = position[1];
    entity.position.z = position[2];
    entity.rotation.w = 1.0;
    entity.scale_xy = 1.0;
    entity.scale_z = 1.0;
    entity.parent_index = -1;
    entity
}

fn types(archetypes: &[Archetype<'_>]) -> CMapTypes {
    CMapTypes::from_bytes(&types_file("harbour_types", archetypes)).unwrap()
}

#[test]
fn what_a_discard_would_lose_counts_each_thing_the_comparison_lists_once() {
    // One added, two deleted, four changed and a pair of twins nothing tells apart; then a member of the map and a parked car.
    let (base, mut now) = one_of_everything();
    let listed = |changes: &MapChanges| {
        (
            changes.added.len(),
            changes.deleted.len(),
            changes.changed.len(),
            changes.ambiguous.len(),
            changes.root.len(),
            changes.records.len(),
            changes.other,
        )
    };
    let changes = map_changes(&base, &now);
    assert_eq!(listed(&changes), (1, 2, 4, 1, 0, 0, false));
    assert_eq!(changes.count(), 1 + 2 + 4 + 1);
    // ⚠ The parked cars are a family of records the map types: it counts once, however many of its records differ.
    now.content_flags = 66;
    now.car_generators.push(or_io::meta::CCarGen::default());
    now.car_generators.push(or_io::meta::CCarGen::default());
    let changes = map_changes(&base, &now);
    assert_eq!(listed(&changes), (1, 2, 4, 1, 1, 1, false));
    assert_eq!(changes.count(), 1 + 2 + 4 + 1 + 1 + 1);
    assert_eq!(SourceChanges::Map(changes).count(), 10);
    assert_eq!(map_changes(&base, &base.clone()).count(), 0);

    // A type file: an archetype added, one deleted, one with a taller box, and another name of the file.
    let base = types(&[
        Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
        Archetype::new("prop_crate_b", [-2.0; 3], [2.0; 3]),
        Archetype::new("prop_crate_c", [-3.0; 3], [3.0; 3]),
    ]);
    let mut now = types(&[
        Archetype::new("prop_crate_b", [-2.0; 3], [2.0, 2.0, 4.5]),
        Archetype::new("prop_crate_c", [-3.0; 3], [3.0; 3]),
        Archetype::new("prop_crate_d", [-1.0; 3], [1.0; 3]),
    ]);
    now.name = HashedString::new("quay_types");
    let changes = types_changes(&base, &now);
    assert_eq!(
        (
            changes.added.len(),
            changes.deleted.len(),
            changes.changed.len(),
            changes.root.len()
        ),
        (1, 1, 1, 1)
    );
    // ⚠ An archetype counts once however many of its members changed: the taller box moved the centre of its sphere too.
    assert_eq!(changes.changed[0].changes.len(), 2);
    assert_eq!(changes.count(), 4);
    assert_eq!(SourceChanges::Types(changes).count(), 4);

    // An interior counts each change of its entities, and once more when a member of its own changed.
    let mut held = CMloArchetypeDef::default();
    held.base.name = HashedString::new("v_shop");
    held.entities = vec![
        CEntityDefAny::Base(entity("prop_chair", 1, [0.0, 0.0, 0.0])),
        CEntityDefAny::Base(entity("prop_table", 2, [1.0, 0.0, 0.0])),
        CEntityDefAny::Base(entity("prop_lamp", 3, [2.0, 0.0, 0.0])),
    ];
    let mut other = held.clone();
    other.entities[2].position.z = 1.5;
    other.entities.remove(0);
    let (mut base, mut now) = (CMapTypes::default(), CMapTypes::default());
    base.archetypes
        .push(CBaseArchetypeDefAny::CMloArchetypeDef(held));
    now.archetypes
        .push(CBaseArchetypeDefAny::CMloArchetypeDef(other.clone()));
    assert_eq!(types_changes(&base, &now).count(), 2);
    other.mlo_flags = 2;
    now.archetypes[0] = CBaseArchetypeDefAny::CMloArchetypeDef(other);
    assert_eq!(types_changes(&base, &now).count(), 3);

    // Two archetypes of one name of which one changed are one group nothing tells apart.
    let twice = types(&[
        Archetype::new("prop_crate_a", [-1.0; 3], [1.0; 3]),
        Archetype::new("prop_crate_a", [-2.0; 3], [2.0; 3]),
    ]);
    let mut taller = twice.clone();
    taller.archetypes[1].bb_max.z = 9.0;
    assert_eq!(types_changes(&twice, &taller).count(), 1);
    // What no typed member names counts once, of an archetype and of the file.
    let untyped = a_type_file_with_members_no_record_types;
    assert_eq!(types_changes(&untyped(1, 1), &untyped(2, 1)).count(), 1);
    assert_eq!(types_changes(&untyped(1, 1), &untyped(1, 2)).count(), 1);
    assert_eq!(types_changes(&untyped(1, 1), &untyped(1, 1)).count(), 0);
}

/// A type file of one archetype that states `asset_type` in a member no typed record names, and that states `composites` of itself in another.
fn a_type_file_with_members_no_record_types(asset_type: u64, composites: u64) -> CMapTypes {
    const PSC: &str = r#"<?xml version="1.0"?>
<ParserSchema>
  <structdef type="CBaseArchetypeDef">
    <string name="name" type="atHashString"/>
    <u32 name="assetType"/>
  </structdef>
  <structdef type="CMapTypes">
    <string name="name" type="atHashString"/>
    <u32 name="compositeEntityTypes"/>
    <array name="archetypes" type="atArray"><pointer type="CBaseArchetypeDef" policy="owner"/></array>
  </structdef>
</ParserSchema>"#;
    let mut archetype = MetaInstance::new("CBaseArchetypeDef");
    archetype.set("name", Value::Hash(HashedString::new("prop_crate_a")));
    archetype.set("assetType", Value::UInt(asset_type));
    assert!(
        !CBaseArchetypeDef::MEMBERS.contains(&"assetType")
            && !CMapTypes::MEMBERS.contains(&"compositeEntityTypes"),
        "the members are ones the typed records carry and do not name"
    );
    let mut root = MetaInstance::new("CMapTypes");
    root.set("name", Value::Hash(HashedString::new("harbour_types")));
    root.set("compositeEntityTypes", Value::UInt(composites));
    root.set(
        "archetypes",
        Value::Array(vec![Value::Pointer(Some(Box::new(archetype)))]),
    );
    let library = build_library([("inline.psc", PSC.as_bytes())]).unwrap();
    let layout = canonical::layout_for(&library, &root, BinaryFormat::Rbm, None).unwrap();
    let bytes = write_meta_binary(BinaryFormat::Rbm, Some(&layout), &root).unwrap();
    CMapTypes::from_bytes(&bytes).unwrap()
}

/// Trees scattered over a square of ground whose side grows with their number, each with a guid of its own.
fn scattered(count: usize, guid_of: impl Fn(usize) -> u32, nudge: f32) -> Vec<CEntityDefAny> {
    let side = (count as f32).sqrt() * 10.0;
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    (0..count)
        .map(|i| {
            let position = [next() * side + nudge, next() * side, 0.0];
            let archetype = ["prop_tree_a", "prop_tree_b", "prop_tree_c"][i % 3];
            CEntityDefAny::Base(entity(archetype, guid_of(i), position))
        })
        .collect()
}

/// A comparison a measure runs.
type Compare = Box<dyn Fn() -> MapChanges>;

/// The shortest run of each of `few` and `many` over nine rounds at most, timed turn about so that both meet the same load.
fn shortest(few: &dyn Fn() -> MapChanges, many: &dyn Fn() -> MapChanges) -> (Duration, Duration) {
    let time = |compare: &dyn Fn() -> MapChanges| {
        let start = Instant::now();
        let changes = compare();
        let took = start.elapsed();
        assert!(changes.added.is_empty() && changes.ambiguous.is_empty());
        took
    };
    // ⚠ No round is started after a second, so a comparison that is slow reaches the bound and is not left to the test's timeout.
    let started = Instant::now();
    let (mut a, mut b) = (time(few), time(many));
    for _ in 1..9 {
        if started.elapsed() > Duration::from_secs(1) {
            break;
        }
        (a, b) = (a.min(time(few)), b.min(time(many)));
    }
    (a, b)
}

/// Four times the entities must not cost sixteen times the time: the bound is ten times, where a comparison of each entity with each
/// other measures sixteen and this one between four and six. Built by the `dev` profile, which optimises the workspace's crates at
/// `opt-level = 1` (with LLVM on Apple silicon and Cranelift elsewhere).
///
/// ⚠ The machine is shared, so a time is the shortest of nine runs, the two sizes are timed turn about, and a measure past the bound
/// is taken again, twice at most: a comparison that grows with the square is past it every time.
#[test]
fn several_thousand_entities_compare_in_time_that_does_not_grow_with_the_square_of_their_number() {
    let (small, large) = (4_000, 16_000);
    // Found by its guid, with every third one moved: the common case.
    let by_guid = |count: usize| {
        let base = scattered(count, |i| i as u32 + 1, 0.0);
        let mut now = base.clone();
        for entity in now.iter_mut().step_by(3) {
            entity.position.z += 1.0;
        }
        move || {
            let changes = entity_changes(&base, &now);
            assert_eq!(changes.changed.len(), count.div_ceil(3));
            assert_eq!(changes.unchanged, count - count.div_ceil(3));
            changes
        }
    };
    // No guid finds any, and every one stands a little further on: each is found as the nearest of its archetype.
    let by_place = |count: usize| {
        let base = scattered(count, |i| i as u32 + 1, 0.0);
        let now = scattered(count, |i| (i + count) as u32 + 1, 0.01);
        move || {
            let changes = entity_changes(&base, &now);
            assert_eq!(changes.changed.len(), count, "each tree is found");
            assert!(changes.deleted.is_empty());
            assert!((changes.changed.iter())
                .all(|k| k.matched == Matched::Nearest && k.base.index == k.now.index));
            changes
        }
    };
    let cases: [(&str, Compare, Compare); 2] = [
        (
            "by guid",
            Box::new(by_guid(small)),
            Box::new(by_guid(large)),
        ),
        (
            "by place",
            Box::new(by_place(small)),
            Box::new(by_place(large)),
        ),
    ];
    for (what, few, many) in &cases {
        let mut measures = 1;
        let (mut few_took, mut many_took) = shortest(few, many);
        while many_took >= few_took * 10 && measures < 3 {
            (few_took, many_took) = shortest(few, many);
            measures += 1;
        }
        assert!(
            many_took < few_took * 10,
            "{what}: {small} entities took {few_took:?} and {large} took {many_took:?}, more than ten times as long, in each of {measures} measures"
        );
    }
}

/// A pack of `block_lod`, three far models, and `block`, the map under it: a house under the first far model, two under the
/// second and a shed under the third.
fn a_block_under_its_far_models(dir: &Path) -> PathBuf {
    let extents = ([0.0; 3], [100.0; 3]);
    let far = |name, x: f32, guid, children| Entity {
        children,
        ..Entity::at(name, [x, 0.0, 0.0], guid)
    };
    let under = |name, x: f32, guid, parent| Entity {
        parent,
        in_parent_map: true,
        ..Entity::at(name, [x, 5.0, 0.0], guid)
    };
    let lod = map_file(
        "block_lod",
        &[
            far("far_a", 10.0, 1, 1),
            far("far_b", 20.0, 2, 2),
            far("far_c", 30.0, 3, 1),
        ],
        extents,
    );
    let block = child_map_file(
        "block",
        "block_lod",
        &[
            under("house_a", 10.0, 11, 0),
            under("house_b", 20.0, 12, 1),
            under("house_c", 22.0, 13, 1),
            under("shed", 30.0, 14, 2),
        ],
        extents,
    );
    let folder = dir.join("maps");
    let incoming =
        [("block_lod.ymap", &lod), ("block.ymap", &block)].map(|(name, bytes)| Incoming {
            name,
            bytes,
            from_game: false,
            virtual_path: None,
        });
    let added = add_files(&folder, &incoming, None).unwrap();
    assert_eq!(added.refused, Vec::<(String, String)>::new());
    folder
}

#[test]
fn a_link_into_the_parent_map_of_a_pack_is_the_entity_it_names_there_and_not_its_number() {
    const FAR: &str = "block_lod.metadata.src";
    const NEAR: &str = "block.metadata.src";
    let map_changes_of = |folder: &Path, path: &str| match PackSources::read(folder, [FAR, NEAR])
        .changes(path)
        .unwrap()
    {
        SourceChanges::Map(changes) => changes,
        SourceChanges::Types(_) => panic!("{path} is a map file"),
    };

    // The first house deleted with its chain: its far model goes, and the links of the others are renumbered to the far models
    // they named, which is no change of theirs.
    let scratch = tempfile::tempdir().unwrap();
    let folder = a_block_under_its_far_models(scratch.path());
    let chosen = or_maps::operation::EntityAddress {
        source: NEAR.to_string(),
        index: 0,
    };
    let planned = or_maps::delete::plan(&folder, &[chosen]).unwrap();
    or_maps::delete::apply(&folder, &planned).unwrap();
    let near = map_changes_of(&folder, NEAR);
    assert_eq!(indexes(&near), (vec![], vec![0], vec![]), "{near:?}");
    assert_eq!(near.unchanged, 3);
    let far = map_changes_of(&folder, FAR);
    assert_eq!(indexes(&far), (vec![], vec![0], vec![]), "{far:?}");
    // Compared alone, a source has no parent map in hand and its links are their numbers.
    let SourceChanges::Map(alone) = source_changes(&folder.join(NEAR)).unwrap() else {
        panic!("a map file");
    };
    assert_eq!(
        indexes(&alone),
        (vec![], vec![0], vec![(1, 0), (2, 1), (3, 2)])
    );

    // The first far model taken out alone: no byte of the map under it changed, and each of its entities names another far model,
    // the house of the far model that went and the shed whose link is past the end among them.
    let scratch = tempfile::tempdir().unwrap();
    let folder = a_block_under_its_far_models(scratch.path());
    let before = std::fs::read(folder.join(NEAR).join("metadata.xml")).unwrap();
    let alone = or_maps::operation::Operation::RemoveEntity {
        source: FAR.into(),
        expects: None,
        entity: 0,
        extents: None,
    };
    or_maps::operation::apply(&folder, &alone).unwrap();
    assert_eq!(
        std::fs::read(folder.join(NEAR).join("metadata.xml")).unwrap(),
        before
    );
    let near = map_changes_of(&folder, NEAR);
    assert_eq!(
        indexes(&near),
        (vec![], vec![], vec![(0, 0), (1, 1), (2, 2), (3, 3)]),
        "{near:?}"
    );
    for (kept, link) in near.changed.iter().zip([0, 1, 1, 2]) {
        let same_number = EntityChange::Parent {
            from: link,
            to: link,
        };
        assert_eq!(kept.changes, [same_number]);
    }
}
