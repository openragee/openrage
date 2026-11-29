use glam::{Quat, Vec3};
use or_io::gta6::map::ArchetypeClass;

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

fn archetype() -> Archetype {
    Archetype {
        class: ArchetypeClass::Base,
        name: 3,
        name_word: 2,
        texture_dictionary: 0,
        drawable_dictionary: 0,
        drawable: 2,
        fragment: 0,
        lod_dist: 30.0,
        special_attribute: 0,
        bb_min: [-1.0, -2.0, 0.0],
        bb_max: [1.0, 2.0, 3.0],
        bs_centre: [0.0; 3],
        bs_radius: 3.0,
        flags: 0,
        hd_texture_dist: 0.0,
        clip_dictionary: 0,
        physics_dictionary: 0,
        asset_type: 2,
        asset_name: 0,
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
fn an_archetype_known_grows_the_entities_extents_over_its_box_as_placed() {
    let e = entity(false, -1.0);
    let mut edited = tree(std::slice::from_ref(&e));
    let to = Pose {
        position: Vec3::new(60.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale_xy: 2.0,
        scale_z: 1.0,
    };
    let a = archetype();
    let placed = place(&mut edited, 0, &e, Some(&a), to).expect("placed");
    assert!(!placed.position_only);
    let (held, streaming) = extents::extents_of(&edited).expect("extents");
    // The box's far side in x is 1 m, twice across.
    assert_eq!(held.max, [60.0 + a.bb_max[0] * 2.0, 50.0, 50.0]);
    // −1 is where the archetype's distance applies: inside the 500 m held.
    assert_eq!(streaming.max, [500.0; 3]);
}

#[test]
fn an_interior_stores_the_turn_itself() {
    let e = entity(true, 40.0);
    let mut edited = tree(std::slice::from_ref(&e));
    let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    place(&mut edited, 0, &e, None, pose(Vec3::ZERO, quarter)).expect("placed");
    let stored = quarter.normalize();
    assert_eq!(
        member_of(&edited, 0, ROTATION),
        Value::Vec4([stored.x, stored.y, stored.z, stored.w])
    );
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

/// The map the streamer reads of a body whose records are `entities`.
fn streamed(entities: &[Entity]) -> StreamMap {
    use or_io::gta6::map::stream::StreamEntity;
    use or_io::gta6::map::Aabb;
    let boxed = |half: f32| Aabb {
        min: [-half; 3],
        max: [half; 3],
    };
    StreamMap {
        name: 55,
        block: 0,
        parent: 0,
        flags: 0,
        content_flags: 1,
        streaming_extents: boxed(500.0),
        entities_extents: boxed(50.0),
        lod_parents: Vec::new(),
        entities: (entities.iter())
            .map(|e| StreamEntity {
                archetype_word: e.archetype_word,
                archetype_name: e.archetype_name,
                position: e.position,
                rotation: e.model_rotation(),
                scale_xy: e.scale_xy,
                scale_z: e.scale_z,
                lod_dist: e.lod_dist,
                child_lod_dist: 0.0,
                num_children: 0,
                lod_level: e.lod_level,
                flags: 0,
                interior: e.interior,
                parent: None,
            })
            .collect(),
        prop_lists: Vec::new(),
        grass_lists: 0,
        grass: Vec::new(),
    }
}

#[test]
fn a_map_is_streamed_as_its_tree_places_it_and_not_at_all_where_the_tree_holds_other_entities() {
    let entities = [entity(false, 40.0), entity(true, 40.0)];
    let read = streamed(&entities);
    let mut edited = tree(&entities);
    assert_eq!(over(&read, &edited), Some(read.clone()), "a tree as read");

    // Each turned a quarter and stood elsewhere: an entity's turn is stored as its conjugate, an interior's as it is.
    let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for (index, e) in entities.iter().enumerate() {
        let to = pose(Vec3::new(7.0, 8.0, 9.0 + index as f32), quarter);
        place(&mut edited, index, e, None, to).expect("placed");
    }
    let laid = over(&read, &edited).expect("the same entities");
    let turn = quarter.normalize().to_array();
    for (index, e) in laid.entities.iter().enumerate() {
        assert_eq!(e.position, [7.0, 8.0, 9.0 + index as f32]);
        assert_eq!(
            e.rotation, turn,
            "the turn of the model, whatever stores it"
        );
        assert_eq!((e.scale_xy, e.scale_z), (1.5, 0.5));
        assert_eq!(e.archetype_word, read.entities[index].archetype_word);
    }

    // One entity fewer in the tree: an edit took one out, and the map as read places another list.
    let Some(Value::Array(items)) = edited.get_mut(&name(ENTITIES)) else {
        panic!("entities")
    };
    items.pop();
    assert_eq!(over(&read, &edited), None);
}
