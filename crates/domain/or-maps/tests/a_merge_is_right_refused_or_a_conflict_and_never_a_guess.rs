//! The cases where a merge could lose a mapper's work without a sign: each ends in a merged map whose links, counts and guids are
//! right, in a refusal that names its reason, or in a conflict, and a model of the three files says what random edits merge to.
//!
//! ⚠ The files are the crate's samples and the edits are `or_maps::edit`'s, so the clean checkout runs this.

use std::time::{Duration, Instant};

use glam::Vec3;
use or_io::decl::File;
use or_io::meta::instance::HashedString;
use or_io::meta::typed::{
    CBaseArchetypeDefAny, CEntityDefAny, CMapData, CMapTypes, CMloArchetypeDef, CTimeArchetypeDef,
};
use or_io::meta::{
    build_library, canonical, write_meta_binary, BinaryFormat, MetaDocument, MetaInstance, Value,
};
use or_maps::edit::{add_entity, place_entity, pose_of, remove_entity};
use or_maps::facts::Name;
use or_maps::merge::{
    merge_maps, merge_types, Conflict, ConflictPolicy, Disagreement, Error, Merge, Ref,
};
use or_maps::sample::{map_file, map_file_with_container_lods, Entity};
use or_world::transform::Pose;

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

fn moved(map: &mut CMapData, index: usize, to: [f32; 3]) {
    let pose = pose_of(&map.entities[index]);
    let position = Vec3::from_array(to);
    place_entity(map, index, Pose { position, ..pose }).unwrap();
}

/// A copy of the entity `donor` of `map` that places `archetype` at `at`, under the parent `parent` when one is given.
fn added(map: &mut CMapData, archetype: &str, at: [f32; 3], parent: Option<usize>) -> usize {
    let donor = map.entities[2].clone();
    let pose = Pose {
        position: Vec3::from_array(at),
        ..pose_of(&donor)
    };
    let index = add_entity(map, &donor, Name::from_text(archetype), pose).unwrap();
    if let Some(parent) = parent {
        map.entities[index].parent_index = parent as i32;
        map.entities[parent].num_children += 1;
    }
    index
}

fn merged(
    base: &CMapData,
    ours: &CMapData,
    theirs: &CMapData,
    take: ConflictPolicy,
) -> Merge<CMapData> {
    merge_maps(base, ours, theirs, &mut |_| take).unwrap()
}

fn indexes(refs: &[Ref]) -> Vec<usize> {
    refs.iter().map(Ref::index).collect()
}

fn place(entity: &CEntityDefAny) -> [f32; 3] {
    [entity.position.x, entity.position.y, entity.position.z]
}

/// The entity of `map` that stands at `at`, which one entity does.
fn standing(map: &CMapData, at: [f32; 3]) -> usize {
    let found: Vec<usize> = (map.entities.iter().enumerate())
        .filter(|(_, e)| place(e) == at)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(found.len(), 1, "one entity stands at {at:?}");
    found[0]
}

/// What `or_world_gta5::validate` finds in `map` as it saves.
fn problems(map: &CMapData) -> Vec<String> {
    let bytes = map.to_bytes().expect("the merged map saves");
    let document = MetaDocument::parse(or_io::meta::default_library(), bytes).expect("reads back");
    let view = or_world_gta5::map_data::MapData::new(&document.instance).expect("a CMapData");
    (or_world_gta5::validate::check(&view).iter())
        .map(ToString::to_string)
        .collect()
}

/// The entities of `map` whose count of children is not the number of entities of `map` that name them: none in a map no child map adds to.
///
/// ⚠ `or_world_gta5::validate` does not judge a count, which a child map adds to, so the counts are judged here.
fn miscounted(map: &CMapData) -> Vec<(usize, u32, usize)> {
    (map.entities.iter().enumerate())
        .filter_map(|(at, entity)| {
            let named = (map.entities.iter())
                .filter(|e| e.flags & (1 << 3) == 0 && usize::try_from(e.parent_index) == Ok(at))
                .count();
            (entity.num_children as usize != named).then_some((at, entity.num_children, named))
        })
        .collect()
}

fn sound(map: &CMapData) {
    assert_eq!(problems(map), Vec::<String>::new());
    assert_eq!(
        miscounted(map),
        Vec::new(),
        "index, count stated, children held"
    );
}

#[test]
fn a_guid_each_side_gave_another_entity_is_stated_twice_in_the_merged_map_and_is_a_finding_and_no_conflict(
) {
    let base = map(&a_yard());
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    ours.entities[2].guid = 300;
    theirs.entities[5].guid = 300;
    let merge = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert_eq!(merge.report.conflicts, Vec::<Conflict>::new());
    let map = merge.merged.unwrap();
    assert_eq!((map.entities[2].guid, map.entities[5].guid), (300, 300));
    let found: Vec<&str> = merge.report.findings.iter().map(|f| f.code).collect();
    assert_eq!(found, ["guid-twice"], "{:?}", merge.report.findings);
}

#[test]
fn entities_both_sides_added_under_one_guid_both_take_a_new_guid_and_merging_a_side_again_meets_a_double(
) {
    let base = map(&a_yard());
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    let a = added(&mut ours, "prop_bench", [40.0, 40.0, 0.0], None);
    let b = added(&mut theirs, "prop_tree", [60.0, 60.0, 0.0], None);
    let shared = ours.entities[a].guid;
    assert_eq!(shared, theirs.entities[b].guid);
    let map = merged(&base, &ours, &theirs, ConflictPolicy::Stop)
        .merged
        .unwrap();
    let (bench, tree) = (
        map.entities[standing(&map, [40.0, 40.0, 0.0])].guid,
        map.entities[standing(&map, [60.0, 60.0, 0.0])].guid,
    );
    assert!(
        bench != shared && tree != shared && bench != tree,
        "neither keeps the guid its side gave it"
    );

    // The side still holds its entity under the guid it gave it: merged with the result, the two are a double that differs in its guid.
    let again = merged(&base, &map, &ours, ConflictPolicy::Stop);
    assert!(again.merged.is_none());
    let said: Vec<(&Disagreement, Vec<usize>, Vec<usize>)> = (again.report.conflicts.iter())
        .map(|c| (&c.what, indexes(&c.ours), indexes(&c.theirs)))
        .collect();
    assert_eq!(
        said,
        [(
            &Disagreement::Double {
                differ: vec!["guid".to_string()]
            },
            vec![standing(&map, [40.0, 40.0, 0.0])],
            vec![a]
        )]
    );
    let kept = merged(&base, &map, &ours, ConflictPolicy::Ours)
        .merged
        .unwrap();
    assert_eq!(
        kept.to_bytes().unwrap(),
        map.to_bytes().unwrap(),
        "taking the merged map's, it is the merged map"
    );
}

fn twins(second: [f32; 3]) -> CMapData {
    map(&[
        Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 9),
        Entity::at("prop_tree", [10.0, 20.0, 0.0], 7),
        Entity::at("prop_tree", second, 7),
    ])
}

#[test]
fn a_twin_a_side_moved_is_a_conflict_though_the_other_side_is_the_base_itself_and_taking_that_side_gives_it_byte_for_byte(
) {
    let base = twins([14.0, 20.0, 0.0]);
    let ours = twins([14.0, 23.0, 0.0]);
    for (first, second, mover) in [
        (&ours, &base, ConflictPolicy::Ours),
        (&base, &ours, ConflictPolicy::Theirs),
    ] {
        // With no answer nothing is merged, and the report names the twin as each file indexes it and where each has it.
        let stopped = merged(&base, first, second, ConflictPolicy::Stop);
        assert!(stopped.merged.is_none());
        assert_eq!(stopped.report.conflicts.len(), 1);
        let conflict = &stopped.report.conflicts[0];
        assert_eq!(conflict.what, Disagreement::Ambiguous);
        assert_eq!(indexes(&conflict.base), [2]);
        let (of_mover, of_base) = match mover {
            ConflictPolicy::Ours => (&conflict.ours, &conflict.theirs),
            _ => (&conflict.theirs, &conflict.ours),
        };
        let at = |refs: &[Ref]| -> Vec<[f32; 3]> {
            (refs.iter())
                .map(|r| match r {
                    Ref::Entity(entity) => entity.position,
                    Ref::Archetype(_) => panic!("an entity"),
                })
                .collect()
        };
        assert_eq!(at(of_mover), [[14.0, 23.0, 0.0]]);
        assert_eq!(at(of_base), [[14.0, 20.0, 0.0]]);
        // Answered with the side that moved it, the result is that side; with the other, the base.
        let taken = merged(&base, first, second, mover).merged.unwrap();
        assert_eq!(taken.to_bytes().unwrap(), ours.to_bytes().unwrap());
        let other = if mover == ConflictPolicy::Ours {
            ConflictPolicy::Theirs
        } else {
            ConflictPolicy::Ours
        };
        let left = merged(&base, first, second, other).merged.unwrap();
        assert_eq!(left.entities, base.entities);
    }
}

#[test]
fn an_entity_given_the_guid_of_one_its_side_deleted_is_read_as_that_one_moved_and_takes_what_the_other_side_changed_of_it(
) {
    // ⚠ What this holds is a wrong merge with no sign, left as it is built: a guid is believed, and the roadmap leaves the reuse
    // of one to the owner. Two crates; ours deletes the second and gives its guid to the first, and theirs draws the second further.
    let base = map(&[
        Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 1),
        Entity::at("prop_crate_a", [5.0, 1.0, 0.0], 2),
        Entity::at("prop_bench", [9.0, 9.0, 0.0], 3),
    ]);
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    remove_entity(&mut ours, 1).unwrap();
    ours.entities[0].guid = 2;
    theirs.entities[1].lod_dist = 250.0;
    let merge = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert_eq!(merge.report.conflicts, Vec::<Conflict>::new());
    let map = merge.merged.unwrap();
    assert_eq!(map.entities.len(), 2);
    assert_eq!(
        (
            map.entities[0].guid,
            place(&map.entities[0]),
            map.entities[0].lod_dist
        ),
        (2, [1.0, 1.0, 0.0], 250.0),
        "the first crate, under the guid of the second, drawn as far as theirs draws the second"
    );
}

/// ⚠ A deletion in the parent map renumbers the links of every map under it, so two sides that each took another entity out of it
/// can both give one link one number, and the merged parent map, which lost both entities, has the entity meant at another.
#[test]
fn a_link_into_the_parent_map_that_both_sides_changed_is_a_conflict_of_its_own_though_they_state_one_number(
) {
    let mut base = map(&[
        Entity::at("yard_lod", [0.0, 0.0, 0.0], 1),
        Entity::at("yard_hd", [0.0, 1.0, 0.0], 2),
        Entity::at("yard_hd", [0.0, 2.0, 0.0], 3),
    ]);
    for (index, parent) in [(1, 4), (2, 9)] {
        base.entities[index].flags |= 1 << 3;
        base.entities[index].parent_index = parent;
    }
    let base = CMapData::from_bytes(&base.to_bytes().unwrap()).unwrap();
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    // Ours took entity 0 of the parent map out and theirs entity 6: both renumber the link to 9, to 8, and ours the link to 4 too.
    ours.entities[1].parent_index = 3;
    ours.entities[2].parent_index = 8;
    theirs.entities[2].parent_index = 8;

    let stopped = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert!(
        stopped.merged.is_none(),
        "one number from both sides was taken as agreed"
    );
    let said: Vec<&Disagreement> = stopped.report.conflicts.iter().map(|c| &c.what).collect();
    assert_eq!(
        said,
        [&Disagreement::ParentMapLink {
            ours: "entity 8 of the parent map".to_string(),
            theirs: "entity 8 of the parent map".to_string(),
        }]
    );
    assert!(
        (stopped.report.not_compared.iter())
            .any(|said| said.contains("are not merged file by file")),
        "{:?}",
        stopped.report.not_compared
    );

    // Answered for a side, the links are that side's numbers, and the report says that no parent map was read for them.
    let taken = merged(&base, &ours, &theirs, ConflictPolicy::Ours);
    let map = taken.merged.unwrap();
    let links: Vec<i32> = map.entities.iter().map(|e| e.parent_index).collect();
    assert_eq!(links, [-1, 3, 8]);
    assert!(
        (taken.report.notes.iter())
            .any(|note| note.starts_with("2 link(s) into the parent map are as ours changed them")),
        "{:?}",
        taken.report.notes
    );
}

/// A type file that declares an interior of three entities and an archetype that is there at some hours of the day.
fn an_interior_and_a_clock() -> CMapTypes {
    const PSC: &str = r#"<?xml version="1.0"?>
<ParserSchema>
  <structdef type="CEntityDef">
    <string name="archetypeName" type="atHashString"/>
    <u32 name="flags"/>
    <u32 name="guid"/>
    <Vector3 name="position"/>
    <Vector4 name="rotation"/>
    <float name="scaleXY"/>
    <float name="scaleZ"/>
    <s32 name="parentIndex"/>
    <float name="lodDist"/>
    <u32 name="numChildren"/>
  </structdef>
  <structdef type="CBaseArchetypeDef">
    <float name="lodDist"/>
    <u32 name="flags"/>
    <string name="name" type="atHashString"/>
    <string name="assetName" type="atHashString"/>
  </structdef>
  <structdef type="CTimeArchetypeDef" base="CBaseArchetypeDef">
    <u32 name="timeFlags"/>
  </structdef>
  <structdef type="CMloArchetypeDef" base="CBaseArchetypeDef">
    <u32 name="mloFlags"/>
    <array name="entities" type="atArray"><pointer type="CEntityDef" policy="owner"/></array>
  </structdef>
  <structdef type="CMapTypes">
    <string name="name" type="atHashString"/>
    <array name="archetypes" type="atArray"><pointer type="CBaseArchetypeDef" policy="owner"/></array>
  </structdef>
</ParserSchema>"#;
    let entity = |name: &str, guid: u64, at: [f32; 3]| {
        let mut entity = MetaInstance::new("CEntityDef");
        entity.set("archetypeName", Value::Hash(HashedString::new(name)));
        entity.set("flags", Value::UInt(32));
        entity.set("guid", Value::UInt(guid));
        entity.set("position", Value::Vec3(at));
        entity.set("rotation", Value::Vec4([0.0, 0.0, 0.0, 1.0]));
        entity.set("scaleXY", Value::Float(1.0));
        entity.set("scaleZ", Value::Float(1.0));
        entity.set("parentIndex", Value::Int(-1));
        entity.set("lodDist", Value::Float(100.0));
        entity.set("numChildren", Value::UInt(0));
        Value::Pointer(Some(Box::new(entity)))
    };
    let archetype = |class: &str, name: &str| {
        let mut archetype = MetaInstance::new(class);
        archetype.set("lodDist", Value::Float(100.0));
        archetype.set("flags", Value::UInt(0));
        archetype.set("name", Value::Hash(HashedString::new(name)));
        archetype.set("assetName", Value::Hash(HashedString::new(name)));
        archetype
    };
    let mut office = archetype("CMloArchetypeDef", "harbour_office");
    office.set("mloFlags", Value::UInt(1));
    office.set(
        "entities",
        Value::Array(vec![
            entity("prop_chair", 1, [0.0, 0.0, 0.0]),
            entity("prop_table", 2, [1.0, 0.0, 0.0]),
            entity("prop_lamp", 3, [2.0, 0.0, 0.0]),
        ]),
    );
    let mut clock = archetype("CTimeArchetypeDef", "prop_clock");
    clock.set("timeFlags", Value::UInt(5));
    let mut root = MetaInstance::new("CMapTypes");
    root.set("name", Value::Hash(HashedString::new("harbour_types")));
    root.set(
        "archetypes",
        Value::Array(vec![
            Value::Pointer(Some(Box::new(office))),
            Value::Pointer(Some(Box::new(clock))),
        ]),
    );
    let library = build_library([("inline.psc", PSC.as_bytes())]).unwrap();
    let layout = canonical::layout_for(&library, &root, BinaryFormat::Rbm, None).unwrap();
    let bytes = write_meta_binary(BinaryFormat::Rbm, Some(&layout), &root).unwrap();
    CMapTypes::from_bytes(&bytes).unwrap()
}

#[test]
fn an_interior_and_a_time_archetype_merge_their_own_members_one_by_one_and_an_interior_takes_its_entities_whole(
) {
    let base = an_interior_and_a_clock();
    let office = |types: &mut CMapTypes, change: &dyn Fn(&mut CMloArchetypeDef)| {
        let CBaseArchetypeDefAny::CMloArchetypeDef(office) = &mut types.archetypes[0] else {
            panic!("the first archetype is an interior");
        };
        change(office);
    };
    let clock = |types: &mut CMapTypes, change: &dyn Fn(&mut CTimeArchetypeDef)| {
        let CBaseArchetypeDefAny::CTimeArchetypeDef(clock) = &mut types.archetypes[1] else {
            panic!("the second archetype is a time archetype");
        };
        change(clock);
    };
    let held = |types: &CMapTypes| -> (u32, Vec<f32>, u32, f32) {
        let saved = CMapTypes::from_bytes(&types.to_bytes().unwrap()).unwrap();
        let (
            CBaseArchetypeDefAny::CMloArchetypeDef(office),
            CBaseArchetypeDefAny::CTimeArchetypeDef(clock),
        ) = (&saved.archetypes[0], &saved.archetypes[1])
        else {
            panic!("an interior and a time archetype still");
        };
        (
            office.mlo_flags,
            office.entities.iter().map(|e| e.position.z).collect(),
            clock.time_flags,
            clock.base.lod_dist,
        )
    };
    // Ours moves an entity of the interior and draws the clock nearer; theirs changes a member of each archetype's own type.
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    office(&mut ours, &|o| o.entities[2].position.z = 1.5);
    clock(&mut ours, &|c| c.base.lod_dist = 44.0);
    office(&mut theirs, &|o| o.mlo_flags = 9);
    clock(&mut theirs, &|c| c.time_flags = 77);
    for (first, second) in [(&ours, &theirs), (&theirs, &ours)] {
        let merge = merge_types(&base, first, second, &mut |_| ConflictPolicy::Stop).unwrap();
        assert_eq!(merge.report.conflicts, Vec::<Conflict>::new());
        assert_eq!(
            held(&merge.merged.unwrap()),
            (9, vec![0.0, 0.0, 1.5], 77, 44.0)
        );
    }

    // Both changing the entities of the interior, to other things, is one conflict: they are taken whole from a side, and what
    // only one side changed of the interior's members is kept whichever side that is.
    office(&mut theirs, &|o| {
        o.entities.remove(0);
    });
    let stopped = merge_types(&base, &ours, &theirs, &mut |_| ConflictPolicy::Stop).unwrap();
    let said: Vec<&Disagreement> = stopped.report.conflicts.iter().map(|c| &c.what).collect();
    assert_eq!(
        said,
        [&Disagreement::Member {
            member: "its entities and what no typed member names".to_string(),
            ours: "changed".to_string(),
            theirs: "changed".to_string(),
        }]
    );
    for (take, mirrored, entities) in [
        (
            ConflictPolicy::Ours,
            ConflictPolicy::Theirs,
            vec![0.0, 0.0, 1.5],
        ),
        (ConflictPolicy::Theirs, ConflictPolicy::Ours, vec![0.0, 0.0]),
    ] {
        let merged = merge_types(&base, &ours, &theirs, &mut |_| take)
            .unwrap()
            .merged
            .unwrap();
        assert_eq!(held(&merged), (9, entities, 77, 44.0), "taking {take:?}");
        let mirror = merge_types(&base, &theirs, &ours, &mut |_| mirrored)
            .unwrap()
            .merged
            .unwrap();
        assert_eq!(mirror.to_bytes().unwrap(), merged.to_bytes().unwrap());
    }
}

/// A small generator of numbers that gives the same ones on every machine.
struct Rng(u64);

impl Rng {
    fn of(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// How many random cases each test of random edits runs: `MERGE_ROUNDS` in the environment gives another number.
fn rounds() -> u64 {
    (std::env::var("MERGE_ROUNDS").ok())
        .and_then(|n| n.parse().ok())
        .unwrap_or(250)
}

/// A container LOD names an entity by its index, which nothing renumbers: a merge that takes out an entity before the one it
/// names would leave it naming another, and is refused as an edit that takes that entity out is; one that takes out an entity
/// after it is made.
#[test]
fn a_merge_that_takes_out_an_entity_before_one_a_container_lod_names_is_refused_and_one_after_it_is_made(
) {
    let extents = ([0.0; 3], [100.0; 3]);
    let base = map_file_with_container_lods("harbour", &a_yard(), &[3], extents);
    let base = CMapData::from_bytes(&base).unwrap();
    let mut theirs = base.clone();
    moved(&mut theirs, 5, [30.0, 15.0, 0.0]);

    let mut ours = base.clone();
    remove_entity(&mut ours, 2).unwrap();
    let refused = merge_maps(&base, &ours, &theirs, &mut |_| ConflictPolicy::Stop).unwrap_err();
    assert!(matches!(refused, Error::Invalid(_)), "{refused}");
    let refused = refused.to_string();
    assert!(
        refused.contains("container LODs") && refused.contains("entity 3"),
        "{refused}"
    );

    let mut ours = base.clone();
    remove_entity(&mut ours, 6).unwrap();
    let merge = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    let map = merge.merged.expect("no conflict");
    assert_eq!(map.entities.len(), 6);
    assert_eq!(place(&map.entities[5]), [30.0, 15.0, 0.0]);
    assert_eq!(map.entities[0].num_children, 1);
    sound(&map);
}

/// Twin parents with children, twin props, and entities that state the guid nought, as shipped maps do.
fn a_base_of_twins() -> CMapData {
    map(&[
        Entity {
            children: 3,
            ..Entity::at("lod_a", [0.0, 0.0, 0.0], 7)
        },
        Entity {
            children: 2,
            ..Entity::at("lod_a", [10.0, 0.0, 0.0], 7)
        },
        Entity {
            parent: 0,
            ..Entity::at("hd", [0.0, 1.0, 0.0], 0)
        },
        Entity {
            parent: 0,
            ..Entity::at("hd", [0.0, 2.0, 0.0], 0)
        },
        Entity {
            parent: 1,
            ..Entity::at("hd", [10.0, 1.0, 0.0], 0)
        },
        Entity {
            parent: 1,
            ..Entity::at("hd", [10.0, 2.0, 0.0], 0)
        },
        Entity {
            parent: 0,
            ..Entity::at("hd2", [0.0, 3.0, 0.0], 3)
        },
        Entity::at("prop", [50.0, 5.0, 0.0], 4),
        Entity::at("prop", [51.0, 5.0, 0.0], 4),
        Entity::at("prop", [52.0, 5.0, 0.0], 5),
    ])
}

/// `steps` random edits of a map of twins: the edits of [`edit`], and guids given anew, entities that change places in the file, and
/// counts of children that are not the children.
fn edit_twins(map: &mut CMapData, rng: &mut Rng, side: usize, steps: usize) {
    let mut added = 0;
    let is_lod =
        |entity: &CEntityDefAny| entity.archetype_name.hash == Name::from_text("lod_a").hash;
    for _ in 0..steps {
        if map.entities.is_empty() {
            break;
        }
        let index = rng.below(map.entities.len());
        match rng.below(8) {
            0 => {
                let to = [rng.below(20) as f32, rng.below(20) as f32, 0.0];
                moved(map, index, to);
            }
            1 => map.entities[index].lod_dist = [50.0, 150.0, 250.0][rng.below(3)],
            2 => remove_entity(map, index).unwrap(),
            3 => {
                let donor = map.entities[index].clone();
                let x = 1000.0
                    + match rng.below(3) == 0 {
                        true => rng.below(3) as f32,
                        false => 10.0 + (side * 100 + added) as f32,
                    };
                let pose = Pose {
                    position: Vec3::new(x, 0.0, 0.0),
                    ..pose_of(&donor)
                };
                let name = ["prop_new", "prop", "hd", "lod_a"][rng.below(4)];
                let at = add_entity(map, &donor, Name::from_text(name), pose).unwrap();
                if rng.below(2) == 0 {
                    map.entities[at].guid = [0, 4, 7, 100][rng.below(4)];
                }
                added += 1;
                if rng.below(2) == 0 {
                    let parents: Vec<usize> = (0..map.entities.len())
                        .filter(|&i| {
                            i != at && is_lod(&map.entities[i]) && map.entities[i].parent_index < 0
                        })
                        .collect();
                    if !parents.is_empty() {
                        let parent = parents[rng.below(parents.len())];
                        map.entities[at].parent_index = parent as i32;
                        map.entities[parent].num_children += 1;
                    }
                }
            }
            4 if !is_lod(&map.entities[index]) => {
                if let Ok(old) = usize::try_from(map.entities[index].parent_index) {
                    map.entities[old].num_children -= 1;
                }
                let parents: Vec<usize> = (0..map.entities.len())
                    .filter(|&i| i != index && is_lod(&map.entities[i]))
                    .collect();
                if rng.below(4) == 0 || parents.is_empty() {
                    map.entities[index].parent_index = -1;
                } else {
                    let parent = parents[rng.below(parents.len())];
                    map.entities[index].parent_index = parent as i32;
                    map.entities[parent].num_children += 1;
                }
            }
            5 => map.entities[index].guid = [0, 3, 4, 5, 7, 9, 100][rng.below(7)],
            6 => {
                let other = rng.below(map.entities.len());
                map.entities.swap(index, other);
                for entity in &mut map.entities {
                    if entity.parent_index == index as i32 {
                        entity.parent_index = other as i32;
                    } else if entity.parent_index == other as i32 {
                        entity.parent_index = index as i32;
                    }
                }
            }
            _ => map.entities[index].num_children += u32::from(rng.below(5) == 0),
        }
    }
}

#[test]
fn files_with_broken_links_counts_and_places_merge_to_a_valid_map_or_are_refused_and_never_panic() {
    let twins = a_base_of_twins();
    let (mut merged_or_stopped, mut refused) = (0, 0);
    for seed in 1..=rounds() {
        let mut rng = Rng::of(seed);
        let mut files = [twins.clone(), twins.clone(), twins.clone()];
        for (which, file) in files.iter_mut().enumerate() {
            let steps = if which == 0 {
                rng.below(2)
            } else {
                1 + rng.below(4)
            };
            edit_twins(file, &mut rng, which, steps);
            for _ in 0..rng.below(3) {
                if file.entities.is_empty() {
                    break;
                }
                let index = rng.below(file.entities.len());
                match rng.below(4) {
                    0 => {
                        file.entities[index].parent_index =
                            [-5, -1, 0, 3, 40, i32::MAX, index as i32][rng.below(7)];
                    }
                    1 => file.entities[index].flags ^= 1 << 3,
                    2 => file.entities[index].num_children = [0, 1, 7, u32::MAX][rng.below(4)],
                    _ => {
                        file.entities[index].position.x =
                            [f32::NAN, f32::INFINITY, -0.0, 1e30][rng.below(4)];
                    }
                }
            }
        }
        let [base, ours, theirs] = files;
        for take in [
            ConflictPolicy::Ours,
            ConflictPolicy::Theirs,
            ConflictPolicy::Stop,
        ] {
            match merge_maps(&base, &ours, &theirs, &mut |_| take) {
                Ok(merge) => {
                    merged_or_stopped += 1;
                    if let Some(merged) = merge.merged {
                        assert_eq!(
                            problems(&merged),
                            Vec::<String>::new(),
                            "seed {seed} {take:?}"
                        );
                    }
                }
                Err(why) => {
                    refused += 1;
                    assert!(!why.to_string().is_empty());
                }
            }
        }
    }
    assert!(
        merged_or_stopped > 100 && refused > 20,
        "{merged_or_stopped} merged or stopped, {refused} refused"
    );
}

/// A map of `count` entities of fifty archetypes, and two sides: ours deleted `out_of_ten` of each ten and changed a third of the
/// rest, and theirs changed a half and added `added` for each entity the map held.
fn a_large_map_and_two_sides(
    count: usize,
    out_of_ten: usize,
    added: usize,
) -> (CMapData, CMapData, CMapData) {
    let names: Vec<String> = (0..50).map(|i| format!("prop_{i}")).collect();
    let list: Vec<Entity<'_>> = (0..count)
        .map(|i| {
            Entity::at(
                &names[i % 50],
                [i as f32, (i % 97) as f32, 0.0],
                i as u32 + 1,
            )
        })
        .collect();
    let base = map(&list);
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    for i in (0..count).step_by(3) {
        ours.entities[i].position.z = 3.0;
    }
    for i in (0..count).step_by(20) {
        theirs.entities[i].lod_dist = 60.0;
    }
    let gone: Vec<usize> = (0..count)
        .filter(|i| i % 10 < out_of_ten && i % 20 != 0)
        .collect();
    // No entity here names a parent, so the ones left are the map a removal of each would leave.
    let mut index = 0;
    ours.entities.retain(|_| {
        index += 1;
        gone.binary_search(&(index - 1)).is_err()
    });
    let donor = theirs.entities[0].clone();
    for k in 0..count * added {
        let mut new = donor.clone();
        new.archetype_name = HashedString::new("prop_new");
        new.position.x = -10.0 - k as f32;
        new.guid = (count + k) as u32 + 1;
        theirs.entities.push(new);
    }
    (base, ours, theirs)
}

/// The time of a merge does not grow with the square of the entities: four times the entities take well under sixteen times as
/// long, both where a side added many and where a side deleted most.
///
/// Measured 2026-11-25 on an Apple M5 Ultra while other lanes built on it, the least of three merges under the test profile:
/// 0.23 s for a base of 2,000 entities and 0.91 s for one of 8,000 where theirs added four for each and ours deleted half, and
/// 0.06 s for 6,000 and 0.25 s for 24,000 where ours deleted nine of ten. With one pass over the map for each entity deleted, the
/// first pair took 0.27 s and 1.76 s, and with one for each entity added 0.30 s and 2.07 s: either fails this test.
#[test]
fn a_merge_of_four_times_the_entities_takes_nowhere_near_sixteen_times_as_long() {
    let timed = |count: usize, out_of_ten: usize, added: usize| -> Duration {
        let (base, ours, theirs) = a_large_map_and_two_sides(count, out_of_ten, added);
        let mut least = Duration::MAX;
        for _ in 0..3 {
            let started = Instant::now();
            let merge = merge_maps(&base, &ours, &theirs, &mut |_| ConflictPolicy::Stop).unwrap();
            least = least.min(started.elapsed());
            assert_eq!(merge.report.conflicts, Vec::<Conflict>::new());
            let merged = merge.merged.unwrap();
            assert_eq!(merged.entities.len(), ours.entities.len() + count * added);
        }
        least
    };
    for (what, small, out_of_ten, added) in [("added", 2_000, 5, 4), ("deleted", 6_000, 9, 0)] {
        let (few, many) = (
            timed(small, out_of_ten, added),
            timed(small * 4, out_of_ten, added),
        );
        println!(
            "{what}: {small} entities in {few:?}, {} in {many:?}",
            small * 4
        );
        assert!(
            many < few * 6,
            "{what}: {small} entities merge in {few:?} and {} in {many:?}: more than six times as long",
            small * 4
        );
    }
}
