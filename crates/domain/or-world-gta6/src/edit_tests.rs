use glam::{Quat, Vec3};

use super::*;

fn entity(interior: bool, lod_dist: f32) -> Entity {
    Entity {
        interior,
        id: 0x77,
        rotation: [0.0, 0.0, 0.0, 1.0],
        archetype_word: 2,
        position: [10.0, -20.0, 5.0],
        archetype_name: 3,
        flags: 0,
        scale_xy: 2.0,
        scale_z: 3.0,
        parent_index: -1,
        hash_e74c3c23: 0,
        lod_dist,
        child_lod_dist: 0.0,
        num_children: 0,
        tint_value: 0,
        priority_level: 0,
        lod_level: 5,
    }
}

/// The tree a map of `entities` reads to: the members a placement sets, and extents of 50 m about the origin for the entities and 500 m for the streaming.
fn tree(entities: &[Entity]) -> MetaInstance {
    let items = entities.iter().map(|e| {
        let mut inst = MetaInstance::new("CEntityDef");
        inst.set(name(POSITION), Value::Vec3(e.position));
        inst.set(name(ROTATION), Value::Vec4(e.rotation));
        inst.set(name(SCALE_XY), Value::Float(f64::from(e.scale_xy)));
        inst.set(name(SCALE_Z), Value::Float(f64::from(e.scale_z)));
        Value::Pointer(Some(Box::new(inst)))
    });
    let mut root = MetaInstance::new("CMapData");
    root.set(name(ENTITIES), Value::Array(items.collect()));
    for (member, reach) in [("entitiesExtents", 50.0_f32), ("streamingExtents", 500.0)] {
        let named = |end: &str| name(lit(format!("{member}{end}").as_bytes()));
        root.set(named("Min"), Value::Vec3([-reach; 3]));
        root.set(named("Max"), Value::Vec3([reach; 3]));
    }
    root
}

fn pose(position: Vec3, rotation: Quat) -> Pose {
    Pose {
        position,
        rotation,
        scale_xy: 1.5,
        scale_z: 0.5,
    }
}

fn member_of(tree: &MetaInstance, index: usize, member: u32) -> Value {
    let Some(Value::Array(items)) = tree.get(&name(ENTITIES)) else {
        panic!("entities")
    };
    let Value::Pointer(Some(inst)) = &items[index] else {
        panic!("an entity")
    };
    inst.get(&name(member)).expect("the member").clone()
}

#[test]
fn a_placement_stands_the_entity_grows_the_extents_and_its_undo_gives_the_tree_back() {
    let entities = [entity(false, 40.0), entity(false, 40.0)];
    let read = tree(&entities);
    let mut edited = read.clone();
    let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let to = pose(Vec3::new(480.0, 0.0, 0.0), quarter);
    let placed = place(&mut edited, 1, &entities[1], None, to).expect("placed");

    assert_eq!(
        member_of(&edited, 1, POSITION),
        Value::Vec3([480.0, 0.0, 0.0])
    );
    // A `CEntityDef` stores the conjugate of the turn of its model.
    let stored = quarter.normalize();
    assert_eq!(
        member_of(&edited, 1, ROTATION),
        Value::Vec4([-stored.x, -stored.y, -stored.z, stored.w])
    );
    assert_eq!(member_of(&edited, 1, SCALE_XY), Value::Float(1.5));
    assert_eq!(member_of(&edited, 1, SCALE_Z), Value::Float(0.5));
    // The other entity is as it was read.
    assert_eq!(
        member_of(&edited, 0, POSITION),
        Value::Vec3(entities[0].position)
    );
    // 40 m past x = 480 reaches 520; with no archetype the entities' extents hold the position alone.
    let (held, streaming) = extents::extents_of(&edited).expect("extents");
    assert_eq!(streaming.max, [480.0 + 40.0, 500.0, 500.0]);
    assert_eq!(streaming.min, [-500.0; 3]);
    assert_eq!(held.max, [480.0, 50.0, 50.0]);
    assert!(placed.position_only);
    // Position, rotation, both scales and the two corners that grew.
    assert_eq!(placed.undo.len(), 6);

    let again = set(&mut edited, &placed.undo).expect("undone");
    assert_eq!(edited, read, "what undoes it gives the tree back whole");
    assert_eq!(again.len(), placed.undo.len(), "and redoes it in turn");
}

#[test]
fn a_placement_refused_changes_nothing_of_the_tree() {
    let e = entity(false, 40.0);
    let read = tree(std::slice::from_ref(&e));
    let mut edited = read.clone();
    let not_finite = pose(Vec3::new(f32::NAN, 0.0, 0.0), Quat::IDENTITY);
    assert_eq!(
        place(&mut edited, 0, &e, None, not_finite),
        Err(Refused::NotFinite)
    );
    assert_eq!(edited, read);

    // An entity the tree does not hold: its position is not found.
    let far = pose(Vec3::new(480.0, 0.0, 0.0), Quat::IDENTITY);
    let refused = place(&mut edited, 3, &e, None, far);
    assert_eq!(
        refused,
        Err(Refused::NoValue {
            index: 3,
            member: name(POSITION)
        })
    );
    assert_eq!(edited, read);

    // A tree that lacks the last member set: the ones before it are found and still not set.
    let Some(Value::Array(items)) = edited.get_mut(&name(ENTITIES)) else {
        panic!("entities")
    };
    let Value::Pointer(Some(inst)) = &mut items[0] else {
        panic!("an entity")
    };
    inst.fields.retain(|(member, _)| *member != name(SCALE_Z));
    let lacking = edited.clone();
    let refused = place(&mut edited, 0, &e, None, far);
    assert_eq!(
        refused,
        Err(Refused::NoValue {
            index: 0,
            member: name(SCALE_Z)
        })
    );
    assert_eq!(edited, lacking, "the position found before it is not set");
}
