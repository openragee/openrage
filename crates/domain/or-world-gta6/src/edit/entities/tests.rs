use super::made_up::*;
use super::*;

fn none() -> Gta6Archetypes {
    Gta6Archetypes::new()
}

#[test]
fn an_index_past_the_removed_entity_still_names_the_same_entity_in_its_map_and_a_child_map() {
    // An orphan; a LOD entity with its HD child after it in the same map; a LOD entity whose
    // child is in another map.
    let m = map_of(
        MAP,
        &[],
        &[
            entity(1, ORPHAN_HD, -1),
            in_map(2, 1, -1, 1),
            in_map(3, HD, 1, 0),
            lod_entity(4, 1),
        ],
    );
    let child = map_of(CHILD, &[MAP], &[entity(5, HD, 3)]);
    let unrelated = map_of(0x7777_0001, &[], &[entity(6, ORPHAN_HD, -1)]);
    let before = read(&m).expect("a map");
    let others = [unrelated, child];
    let done = gta6_entity_edit(&m, &others, &Gta6EntityEdit::Remove(0), &none()).expect("removed");
    let after = read(&done.map).expect("a map");
    let own = &after.entities[1];
    assert_eq!(own.id, before.entities[2].id);
    let parent = usize::try_from(own.parent_index).expect("a parent");
    assert_eq!(after.entities[parent].id, before.entities[1].id);

    assert_eq!(
        done.others.len(),
        1,
        "the map that names nothing of it is left"
    );
    let (k, renumbered) = &done.others[0];
    assert_eq!(*k, 1);
    let named = read(renumbered).expect("a map").entities[0].parent_index;
    assert_eq!(named, 2);
    assert_eq!(after.entities[2].id, before.entities[3].id);
}

#[test]
fn a_new_entity_of_an_archetype_named_takes_the_defaults_its_map_types_state() {
    // The Map screen's New: the archetype by its name, the record the verb starts from, the edit.
    use or_io::gta6::map::ArchetypeClass;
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
