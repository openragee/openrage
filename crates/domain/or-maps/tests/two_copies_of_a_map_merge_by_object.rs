//! Two copies of one map merge by object against the file both were made from: a change one side made is taken, a change both
//! made to one value is one change, and the rest is a conflict the policy decides, with the links, the counts and the guids of the
//! merged map right.
//!
//! ⚠ The files are the crate's samples and the edits are `or_maps::edit`'s, so the clean checkout runs this.

use glam::Vec3;
use or_io::decl::File;
use or_io::meta::instance::HashedString;
use or_io::meta::typed::{CEntityDef, CEntityDefAny, CMapData, CMloInstanceDef};
use or_io::meta::{
    build_library, canonical, detect_binary_format, write_meta_binary, BinaryFormat, MetaInstance,
    Value,
};
use or_maps::changes::map_changes;
use or_maps::edit::{place_entity, pose_of};
use or_maps::merge::{merge_maps, Conflict, ConflictPolicy, Disagreement, Merge, Ref};
use or_maps::sample::{map_file, Entity};
use or_world::transform::Pose;

fn map(entities: &[Entity<'_>]) -> CMapData {
    CMapData::from_bytes(&map_file("harbour", entities, ([0.0; 3], [100.0; 3]))).unwrap()
}

fn moved(map: &mut CMapData, index: usize, to: [f32; 3]) {
    let pose = pose_of(&map.entities[index]);
    let position = Vec3::from_array(to);
    place_entity(map, index, Pose { position, ..pose }).unwrap();
}

fn position_of(map: &CMapData, guid: u32) -> [f32; 3] {
    let found: Vec<_> = map.entities.iter().filter(|e| e.guid == guid).collect();
    assert_eq!(found.len(), 1, "one entity states the guid {guid}");
    [
        found[0].position.x,
        found[0].position.y,
        found[0].position.z,
    ]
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

#[test]
fn twins_one_side_moved_are_a_conflict_that_names_them_and_nothing_is_merged_for_them() {
    let twins = |second: [f32; 3]| {
        map(&[
            Entity::at("prop_crate_a", [1.0, 1.0, 0.0], 9),
            Entity::at("prop_tree", [10.0, 20.0, 0.0], 7),
            Entity::at("prop_tree", second, 7),
        ])
    };
    let base = twins([14.0, 20.0, 0.0]);
    let ours = twins([14.0, 23.0, 0.0]);
    let mut theirs = base.clone();
    moved(&mut theirs, 0, [2.0, 2.0, 0.0]);

    let stopped = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert!(stopped.merged.is_none());
    assert_eq!(stopped.report.conflicts.len(), 1);
    let conflict = &stopped.report.conflicts[0];
    assert_eq!(conflict.what, Disagreement::Ambiguous);
    assert_eq!(
        (
            indexes(&conflict.base),
            indexes(&conflict.ours),
            indexes(&conflict.theirs)
        ),
        (vec![2], vec![2], vec![2]),
        "the twin as each file indexes it"
    );
    let Ref::Entity(named) = &conflict.ours[0] else {
        panic!("an entity");
    };
    assert_eq!(named.position, [14.0, 23.0, 0.0]);
    assert!(
        stopped
            .report
            .applied
            .iter()
            .all(|a| a.base.as_ref().map(Ref::index) != Some(2)),
        "nothing is said to be merged for the twin"
    );

    // Theirs keeps the twin where the base has it, and ours has it where ours moved it; the crate theirs moved is moved in both.
    let kept = merged(&base, &ours, &theirs, ConflictPolicy::Theirs)
        .merged
        .unwrap();
    assert_eq!(
        [kept.entities[2].position.x, kept.entities[2].position.y],
        [14.0, 20.0]
    );
    let taken = merged(&base, &ours, &theirs, ConflictPolicy::Ours)
        .merged
        .unwrap();
    assert_eq!(
        [taken.entities[2].position.x, taken.entities[2].position.y],
        [14.0, 23.0]
    );
    for map in [&kept, &taken] {
        assert_eq!(map.entities.len(), 3);
        assert_eq!(position_of(map, 9), [2.0, 2.0, 0.0]);
    }

    // The twins are a conflict though the other side is the base itself: nothing says which twin moved.
    let alone = merged(&base, &ours, &base.clone(), ConflictPolicy::Stop);
    assert!(alone.merged.is_none());
    assert_eq!(alone.report.conflicts.len(), 1);
    let whole = merged(&base, &ours, &base.clone(), ConflictPolicy::Ours)
        .merged
        .unwrap();
    assert_eq!(whole.to_bytes().unwrap(), ours.to_bytes().unwrap());
}

/// A map of two entities that state `priority` in a member no typed record names, and that states `lods` of itself in another.
fn a_map_with_members_no_record_types(priority: [u64; 2], lods: u64) -> CMapData {
    a_map_with_members_no_record_types_in(BinaryFormat::Rbm, priority, lods)
}

/// [`a_map_with_members_no_record_types`], saved in the container `format` names.
fn a_map_with_members_no_record_types_in(
    format: BinaryFormat,
    priority: [u64; 2],
    lods: u64,
) -> CMapData {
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
    <u32 name="priorityLevel"/>
  </structdef>
  <structdef type="CCarGen">
    <Vector3 name="position"/>
    <string name="carModel" type="atHashString"/>
    <u32 name="flags"/>
  </structdef>
  <structdef type="CMapData">
    <string name="name" type="atHashString"/>
    <u32 name="flags"/>
    <u32 name="containerLods"/>
    <Vector3 name="streamingExtentsMin"/>
    <Vector3 name="streamingExtentsMax"/>
    <Vector3 name="entitiesExtentsMin"/>
    <Vector3 name="entitiesExtentsMax"/>
    <array name="entities" type="atArray"><pointer type="CEntityDef" policy="owner"/></array>
    <array name="carGenerators" type="atArray"><struct type="CCarGen"/></array>
  </structdef>
</ParserSchema>"#;
    assert!(
        !CEntityDef::MEMBERS.contains(&"priorityLevel")
            && !CMapData::MEMBERS.contains(&"containerLods"),
        "the members are ones the typed records carry and do not name"
    );
    let mut parked = MetaInstance::new("CCarGen");
    parked.set("position", Value::Vec3([8.0, 2.0, 3.0]));
    parked.set("carModel", Value::Hash(HashedString::new("a_saloon")));
    parked.set("flags", Value::UInt(0));
    let entities = (priority.iter().enumerate())
        .map(|(at, priority)| {
            let mut entity = MetaInstance::new("CEntityDef");
            let name = ["prop_crate_a", "prop_crate_b"][at];
            entity.set("archetypeName", Value::Hash(HashedString::new(name)));
            entity.set("flags", Value::UInt(32));
            entity.set("guid", Value::UInt(at as u64 + 1));
            entity.set("position", Value::Vec3([1.0 + at as f32 * 4.0, 2.0, 3.0]));
            entity.set("rotation", Value::Vec4([0.0, 0.0, 0.0, 1.0]));
            entity.set("scaleXY", Value::Float(1.0));
            entity.set("scaleZ", Value::Float(1.0));
            entity.set("parentIndex", Value::Int(-1));
            entity.set("lodDist", Value::Float(100.0));
            entity.set("numChildren", Value::UInt(0));
            entity.set("priorityLevel", Value::UInt(*priority));
            Value::Pointer(Some(Box::new(entity)))
        })
        .collect();
    let mut root = MetaInstance::new("CMapData");
    root.set("name", Value::Hash(HashedString::new("harbour")));
    root.set("flags", Value::UInt(0));
    root.set("containerLods", Value::UInt(lods));
    for (corner, at) in [
        ("streamingExtentsMin", [-200.0; 3]),
        ("streamingExtentsMax", [200.0; 3]),
        ("entitiesExtentsMin", [0.0; 3]),
        ("entitiesExtentsMax", [100.0; 3]),
    ] {
        root.set(corner, Value::Vec3(at));
    }
    root.set("entities", Value::Array(entities));
    root.set(
        "carGenerators",
        Value::Array(vec![Value::Struct(Box::new(parked))]),
    );
    let library = build_library([("inline.psc", PSC.as_bytes())]).unwrap();
    let layout = canonical::layout_for(&library, &root, format, None).unwrap();
    let bytes = write_meta_binary(format, Some(&layout), &root).unwrap();
    assert_eq!(detect_binary_format(&bytes), Some(format));
    CMapData::from_bytes(&bytes).unwrap()
}

#[test]
fn a_record_a_map_types_besides_its_entities_is_taken_whole_from_the_side_that_changed_it() {
    let base = a_map_with_members_no_record_types([1, 1], 1);
    assert_eq!(base.car_generators.len(), 1);
    // Ours gives the parked vehicle another model, a record the map types and no comparison names, and theirs moves an entity.
    let parked = |model: &str| {
        let mut map = base.clone();
        map.car_generators[0].car_model = HashedString::new(model);
        map
    };
    let ours = parked("a_taxi");
    let mut theirs = base.clone();
    moved(&mut theirs, 0, [3.0, 2.0, 3.0]);
    let changes = map_changes(&base, &ours);
    assert!(!changes.other, "a parked vehicle is a record the map types");
    assert_eq!(changes.records, ["carGenerators"]);

    let merge = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert_eq!(merge.report.conflicts, Vec::<Conflict>::new());
    let map = CMapData::from_bytes(&merge.merged.unwrap().to_bytes().unwrap()).unwrap();
    let model_of = |map: &CMapData| map.car_generators[0].car_model.hash;
    assert_eq!(model_of(&map), HashedString::new("a_taxi").hash);
    assert_eq!(position_of(&map, 1), [3.0, 2.0, 3.0]);

    // Both sides giving it another model is a conflict, and the merged map holds the vehicle of the side taken.
    let theirs = parked("a_bus");
    let stopped = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert_eq!(stopped.report.conflicts.len(), 1, "{:?}", stopped.report);
    assert!(
        matches!(&stopped.report.conflicts[0].what, Disagreement::File { member, .. } if member == "carGenerators"),
        "the conflict names the member that holds the vehicles: {:?}",
        stopped.report.conflicts[0].what
    );
    assert!(stopped.merged.is_none());
    let taken = merged(&base, &ours, &theirs, ConflictPolicy::Theirs)
        .merged
        .unwrap();
    assert_eq!(model_of(&taken), HashedString::new("a_bus").hash);
}

/// A map that places one interior, with the members of an interior instance, and one crate.
fn a_map_with_an_interior() -> CMapData {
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
  <structdef type="CMloInstanceDef" base="CEntityDef">
    <u32 name="groupId"/>
    <u32 name="floorId"/>
    <u32 name="numExitPortals"/>
    <u32 name="MLOInstflags"/>
  </structdef>
  <structdef type="CMapData">
    <string name="name" type="atHashString"/>
    <Vector3 name="streamingExtentsMin"/>
    <Vector3 name="streamingExtentsMax"/>
    <Vector3 name="entitiesExtentsMin"/>
    <Vector3 name="entitiesExtentsMax"/>
    <array name="entities" type="atArray"><pointer type="CEntityDef" policy="owner"/></array>
  </structdef>
</ParserSchema>"#;
    let entity = |class: &str, name: &str, guid: u64, at: [f32; 3]| {
        let mut entity = MetaInstance::new(class);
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
        entity
    };
    let mut interior = entity("CMloInstanceDef", "harbour_office", 1, [10.0, 10.0, 0.0]);
    for (member, stated) in [
        ("groupId", 1),
        ("floorId", 2),
        ("numExitPortals", 3),
        ("MLOInstflags", 4),
    ] {
        interior.set(member, Value::UInt(stated));
    }
    let entities = [
        interior,
        entity("CEntityDef", "prop_crate_a", 2, [20.0, 20.0, 0.5]),
    ];
    let mut root = MetaInstance::new("CMapData");
    root.set("name", Value::Hash(HashedString::new("harbour")));
    for (corner, at) in [
        ("streamingExtentsMin", [-200.0; 3]),
        ("streamingExtentsMax", [200.0; 3]),
        ("entitiesExtentsMin", [0.0; 3]),
        ("entitiesExtentsMax", [100.0; 3]),
    ] {
        root.set(corner, Value::Vec3(at));
    }
    root.set(
        "entities",
        Value::Array(
            (entities.into_iter())
                .map(|e| Value::Pointer(Some(Box::new(e))))
                .collect(),
        ),
    );
    let library = build_library([("inline.psc", PSC.as_bytes())]).unwrap();
    let layout = canonical::layout_for(&library, &root, BinaryFormat::Rbm, None).unwrap();
    let bytes = write_meta_binary(BinaryFormat::Rbm, Some(&layout), &root).unwrap();
    CMapData::from_bytes(&bytes).unwrap()
}

#[test]
fn the_members_of_an_interior_instance_merge_one_by_one() {
    let base = a_map_with_an_interior();
    let interior = |map: &mut CMapData, change: &dyn Fn(&mut CMloInstanceDef)| {
        let CEntityDefAny::CMloInstanceDef(interior) = &mut map.entities[0] else {
            panic!("the first entity is an interior");
        };
        change(interior);
    };
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    interior(&mut ours, &|i| i.group_id = 7);
    interior(&mut theirs, &|i| i.floor_id = 8);
    moved(&mut theirs, 0, [12.0, 10.0, 0.0]);
    let merge = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert_eq!(merge.report.conflicts, Vec::<Conflict>::new());
    let map = CMapData::from_bytes(&merge.merged.unwrap().to_bytes().unwrap()).unwrap();
    let held = map.entities[0]
        .as_mlo_instance()
        .expect("an interior still");
    assert_eq!(
        (
            held.group_id,
            held.floor_id,
            held.num_exit_portals,
            held.mlo_instflags
        ),
        (7, 8, 3, 4)
    );
    assert_eq!(position_of(&map, 1), [12.0, 10.0, 0.0]);

    // One member both changed to different values is a conflict that names it by the engine's name.
    interior(&mut theirs, &|i| i.group_id = 9);
    let stopped = merged(&base, &ours, &theirs, ConflictPolicy::Stop);
    assert_eq!(
        stopped.report.conflicts[0].what,
        Disagreement::Member {
            member: "groupId".to_string(),
            ours: "7".to_string(),
            theirs: "9".to_string(),
        }
    );
    let map = merged(&base, &ours, &theirs, ConflictPolicy::Theirs)
        .merged
        .unwrap();
    assert_eq!(
        map.entities[0].as_mlo_instance().map(|i| i.group_id),
        Some(9)
    );
}

#[test]
fn roots_built_here_and_never_saved_are_refused_with_the_reason_and_merge_once_saved() {
    let mut base = or_world_gta5::create::map("harbour");
    for (name, at) in [
        ("prop_crate_a", [1.0, 1.0, 0.0]),
        ("prop_crate_b", [7.0, 1.0, 0.0]),
    ] {
        let placed =
            or_world_gta5::create::Placed::at(HashedString::new(name), Vec3::from_array(at), 100.0);
        or_world_gta5::create::place(&mut base, &placed).unwrap();
    }
    let sides = |base: &CMapData| {
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        moved(&mut ours, 0, [2.0, 1.0, 0.0]);
        moved(&mut theirs, 1, [9.0, 1.0, 0.0]);
        (ours, theirs)
    };
    // ⚠ An operation carries a record as the value tree its file saves it as, and a record built here has none until it is saved.
    let (ours, theirs) = sides(&base);
    let refused = merge_maps(&base, &ours, &theirs, &mut |_| ConflictPolicy::Stop).unwrap_err();
    assert!(refused.to_string().contains("cannot be saved"), "{refused}");

    let base = CMapData::from_bytes(&base.to_bytes().unwrap()).unwrap();
    let (ours, theirs) = sides(&base);
    let map = merged(&base, &ours, &theirs, ConflictPolicy::Stop)
        .merged
        .unwrap();
    assert_eq!(position_of(&map, 1), [2.0, 1.0, 0.0]);
    assert_eq!(position_of(&map, 2), [9.0, 1.0, 0.0]);
}
