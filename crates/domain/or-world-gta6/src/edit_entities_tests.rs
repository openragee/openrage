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
