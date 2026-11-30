use or_io::gta6::map::links::MapLinks;

use super::made_up::*;
use super::*;

fn links_of(s: &Rpf9Sections) -> MapLinks {
    match links::open(&s.virtual_section, &s.physical) {
        Ok((_, Ok(Links::Data(l)))) => l,
        _ => panic!("a map's links"),
    }
}

fn none() -> Gta6Archetypes {
    Gta6Archetypes::new()
}

#[test]
fn the_synthesised_map_reads_as_built() {
    let s = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1), lod_entity(2, 1)]);
    let m = read(&s).expect("a map");
    assert_eq!(m.entities.len(), 2);
    assert_eq!(m.entities[0].position, [1.0, 2.0, -3.0]);
    assert_eq!(links_of(&s).entities.len(), 2);
    // The streamer reads the same body, so a world can be made up of it.
    let streamed = or_io::gta6::map::stream::open(&s.virtual_section, &s.physical);
    let streamed = streamed.expect("the streamer reads it");
    assert_eq!((streamed.name, streamed.entities.len()), (MAP, 2));
    assert_eq!(streamed.entities[0].position, [1.0, 2.0, -3.0]);
}

#[test]
fn the_synthesised_map_reads_to_a_tree_that_writes_back_every_byte_with_parents_and_after_a_removal(
) {
    use or_io::meta::binary::rbm::{gta6, gta6_grow_tree::write_grown};
    use or_io::meta::binary::ContainerLayout;
    let parent = 0x3333_0001;
    let with_parents = map_of(MAP, &[parent], &[entity(1, HD, 0), lod_entity(4, 1)]);
    let alone = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1), lod_entity(2, 1)]);
    let removed = gta6_entity_edit(&alone, &[], &Gta6EntityEdit::Remove(0), &none());
    for s in [with_parents, alone, removed.expect("removed").map] {
        let (tree, layout) = gta6::open(&s.virtual_section, &s.physical).expect("a tree");
        let ContainerLayout::Rbm(rbm) = &layout.container else {
            panic!("a headerless resource's layout");
        };
        let (virtual_section, physical) = write_grown(rbm, &tree).expect("it writes back");
        assert_eq!(virtual_section, s.virtual_section);
        assert_eq!(physical, s.physical);
    }
}

#[test]
fn a_copy_then_its_removal_leave_the_map_and_its_links_as_they_were() {
    let s = map_of(
        MAP,
        &[],
        &[entity(1, ORPHAN_HD, -1), entity(2, ORPHAN_HD, -1)],
    );
    let (first, first_links) = (read(&s).expect("a map"), links_of(&s));
    let copy = Gta6EntityEdit::Copies {
        from: vec![0],
        orphan: false,
        offset: [0.0; 3],
    };
    let added = gta6_entity_edit(&s, &[], &copy, &none()).expect("copied");
    assert_eq!(added.added, [2]);
    assert_eq!(
        added.extents,
        Gta6Extents::Kept,
        "they hold the source's position"
    );
    assert!(added.bytes.1 > added.bytes.0, "{:?}", added.bytes);
    let grown = read(&added.map).expect("a map");
    let mut want = first.entities[0].clone();
    want.id = grown.entities[2].id;
    assert_eq!(grown.entities[2], want, "a copy with an id of its own");
    assert!(first.entities.iter().all(|e| e.id != want.id));

    let removed =
        gta6_entity_edit(&added.map, &[], &Gta6EntityEdit::Remove(2), &none()).expect("removed");
    assert_eq!(read(&removed.map).expect("a map"), first);
    assert_eq!(links_of(&removed.map), first_links);
    assert!(removed.bytes.1 < removed.bytes.0, "{:?}", removed.bytes);
    assert_eq!(removed.extents, Gta6Extents::BoxNotKnown);
}

#[test]
fn a_new_entity_of_an_archetype_stands_where_asked_and_the_extents_grow_over_its_box_and_reach() {
    let s = map_of(
        MAP,
        &[],
        &[entity(1, ORPHAN_HD, -1), entity(2, ORPHAN_HD, -1)],
    );
    let first = read(&s).expect("a map");
    let archetypes = Gta6Archetypes::from([(
        WORD,
        archetype(ArchetypeClass::Base, WORD, 0xAAAA_0001, 300.0),
    )]);
    let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let at = Gta6Placement {
        position: [500.0, 0.0, 0.0],
        rotation: quarter.to_array(),
        scale_xy: 1.0,
        scale_z: 1.0,
    };
    let edit = Gta6EntityEdit::New {
        template: 1,
        name: 0xAAAA_0001,
        word: WORD,
        at,
    };
    let done = gta6_entity_edit(&s, &[], &edit, &archetypes).expect("added");
    assert_eq!(done.added, [2]);
    let m = read(&done.map).expect("a map");
    let e = &m.entities[2];
    assert_eq!((e.archetype_word, e.archetype_name), (WORD, 0xAAAA_0001));
    assert_eq!(e.position, [500.0, 0.0, 0.0]);
    let turned = Quat::from_array(e.model_rotation()) * Vec3::X;
    assert!((turned - Vec3::Y).length() < 1e-5, "{turned}");
    assert_eq!(
        (e.lod_dist, e.tint_value, e.lod_level),
        (-1.0, 0, ORPHAN_HD)
    );
    assert_eq!(e.parent_index, -1);
    assert_eq!(e.flags, first.entities[1].flags, "the template's");
    assert!(first.entities.iter().all(|o| o.id != e.id));

    // Turned a quarter, the box reaches x 498 to 502; only the max x passes the stored 10.
    assert_eq!(done.extents, Gta6Extents::Grown);
    let near = |a: [f32; 3], w: [f32; 3]| (0..3).all(|k| (a[k] - w[k]).abs() < 1e-3);
    assert!(
        near(m.entities_extents.max, [502.0, 20.0, 3.0]),
        "{:?}",
        m.entities_extents
    );
    assert_eq!(m.entities_extents.min, first.entities_extents.min);
    // The archetype's 300 m from (500, 0, 0).
    assert_eq!(m.streaming_extents.max, [800.0, 300.0, 300.0]);
    assert_eq!(m.streaming_extents.min, [-100.0, -300.0, -300.0]);
}

#[test]
fn a_new_entity_whose_archetype_is_not_known_grows_the_extents_over_its_position_and_says_so() {
    let s = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1)]);
    let at = Gta6Placement {
        position: [0.0, 40.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
    };
    let edit = Gta6EntityEdit::New {
        template: 0,
        name: 0xAAAA_0001,
        word: WORD,
        at,
    };
    let done = gta6_entity_edit(&s, &[], &edit, &none()).expect("added");
    assert_eq!(done.extents, Gta6Extents::PositionOnly);
    let m = read(&done.map).expect("a map");
    assert_eq!(m.entities_extents.max, [10.0, 40.0, 3.0]);
    assert_eq!(
        m.streaming_extents.max,
        [100.0, 200.0, 30.0],
        "it holds the position"
    );
}

#[test]
fn an_interior_archetype_a_placement_not_finite_and_an_empty_choice_are_refused() {
    let s = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1)]);
    let interiors = Gta6Archetypes::from([(
        WORD,
        archetype(ArchetypeClass::Interior, WORD, 0xAAAA_0001, 300.0),
    )]);
    let at = Gta6Placement {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
    };
    let new = |at| Gta6EntityEdit::New {
        template: 0,
        name: 0xAAAA_0001,
        word: WORD,
        at,
    };
    let err = gta6_entity_edit(&s, &[], &new(at), &interiors).expect_err("refused");
    assert!(err.contains("an interior's"), "{err}");
    let nan = Gta6Placement {
        position: [f32::NAN, 0.0, 0.0],
        ..at
    };
    let err = gta6_entity_edit(&s, &[], &new(nan), &none()).expect_err("refused");
    assert_eq!(err, NOT_FINITE);
    let still = Gta6Placement {
        rotation: [0.0; 4],
        ..at
    };
    assert!(gta6_entity_edit(&s, &[], &new(still), &none()).is_err());
    let nothing = Gta6EntityEdit::Copies {
        from: Vec::new(),
        orphan: false,
        offset: [0.0; 3],
    };
    let err = gta6_entity_edit(&s, &[], &nothing, &none()).expect_err("refused");
    assert!(err.contains("no entity"), "{err}");
    let past = Gta6EntityEdit::Copies {
        from: vec![3],
        orphan: false,
        offset: [0.0; 3],
    };
    let err = gta6_entity_edit(&s, &[], &past, &none()).expect_err("refused");
    assert!(err.contains("entity 3 is past the map's 1"), "{err}");
}

#[test]
fn a_selection_duplicated_is_copied_once_each_and_an_in_map_child_s_parent_counts_its_copy() {
    // A LOD entity and its HD child, which names it with selector −1.
    let s = map_of(MAP, &[], &[in_map(1, 1, -1, 1), in_map(2, HD, 0, 0)]);
    let edit = Gta6EntityEdit::Copies {
        from: vec![1, 1, 0],
        orphan: false,
        offset: [1.0, 0.0, 0.0],
    };
    let done = gta6_entity_edit(&s, &[], &edit, &none()).expect("copied");
    assert_eq!(done.added, [2, 3]);
    let m = read(&done.map).expect("a map");
    assert_eq!(
        m.entities[0].num_children, 2,
        "the copy of its child is its child too"
    );
    let sibling = &m.entities[2];
    assert_eq!(sibling.parent_index, 0);
    assert_eq!(sibling.position, [3.0, 4.0, -3.0]);
    assert_eq!(links_of(&done.map).entities[2], links_of(&s).entities[1]);
    // A copy of the LOD entity has no children, so it is an orphan.
    let lod = &m.entities[3];
    assert_eq!(
        (lod.lod_level, lod.num_children, lod.parent_index),
        (ORPHAN_HD, 0, -1)
    );
    assert_eq!(lod.position, [2.0, 2.0, -3.0]);
    assert_eq!(done.extents, Gta6Extents::Kept);
}

#[test]
fn a_level_of_detail_parent_removed_leaves_its_child_an_orphan_or_is_refused_by_its_form() {
    let parent = in_map(1, 1, -1, 1);
    let s = map_of(MAP, &[], &[parent.clone(), in_map(2, HD, 0, 0)]);
    let before = read(&s).expect("a map");
    let done = gta6_entity_edit(&s, &[], &Gta6EntityEdit::Remove(0), &none()).expect("removed");
    let m = read(&done.map).expect("a map");
    assert_eq!(m.entities.len(), 1);
    let left = &m.entities[0];
    assert_eq!(left.id, before.entities[1].id);
    assert_eq!((left.parent_index, left.lod_level), (-1, ORPHAN_HD));

    // A child with a childLodDist of 0, beside its other fields, is an HD no shipped ORPHANHD is.
    let mut odd = in_map(2, HD, 0, 0);
    put_floats(&mut odd, 0x64, &[0.0]);
    let s = map_of(MAP, &[], &[parent, odd]);
    let err = gta6_entity_edit(&s, &[], &Gta6EntityEdit::Remove(0), &none()).expect_err("refused");
    assert!(err.contains("ORPHANHD"), "{err}");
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

/// On the build: the map data bodies a scan of its smallest archives meets, each with an entity
/// that is no interior, take a new entity and a copy, and each one's removal gives the entities and
/// links back, or the edit is refused by name. Install-gated and read only: the edits are in memory.
#[test]
fn the_build_s_maps_take_a_new_entity_and_a_copy_and_their_removals_give_them_back() {
    use std::fs::File;

    use or_io::container::rpf::{Rpf9BodyKind, Rpf9Scan, Rpf9ZlibRun};

    /// The most a body inflates to, as a body opened from a scan's list.
    const LIMIT: u64 = 1 << 30;
    /// The bodies a scan lists before the test stops looking.
    const FINDS: usize = 5_000;
    /// The maps edited.
    const MAPS: usize = 4;
    let build = (std::env::var_os("OPENRAGE_GTA6_BUILD").map(std::path::PathBuf::from))
        .filter(|p| p.is_dir());
    let Some(build) = build else {
        or_test_support::skip_install("gta6 map entity edits", "set OPENRAGE_GTA6_BUILD");
        return;
    };
    let listed = std::fs::read_dir(&build).expect("the build lists");
    let mut archives: Vec<(u64, std::path::PathBuf)> = (listed.flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "rpf"))
        .filter_map(|e| Some((e.metadata().ok()?.len(), e.path())))
        .collect();
    archives.sort();
    let (mut finds, mut held, mut refused) = (0usize, 0usize, Vec::new());
    'archives: for (_, disk) in archives {
        let Ok(file) = File::open(&disk) else {
            continue;
        };
        let Ok(scan) = Rpf9Scan::new(&file, 0..u64::MAX) else {
            continue;
        };
        for find in scan {
            finds += 1;
            if finds > FINDS || held + refused.len() >= MAPS {
                break 'archives;
            }
            let Ok(find) = find else {
                break;
            };
            let starts = matches!(
                find.kind,
                Rpf9BodyKind::Zlib(Rpf9ZlibRun {
                    resource: Some(_),
                    signature: None,
                    ..
                })
            );
            if !starts || find.stored_len.is_none() {
                continue;
            }
            let body = or_io::container::rpf::read_rpf9_body(&file, find.offset, LIMIT);
            let Some(s) = (body.ok()).and_then(|(find, bytes)| Rpf9Sections::of(&find, &bytes))
            else {
                continue;
            };
            if map::root_type(&s.virtual_section) != Some(map::C_MAP_DATA) {
                continue;
            }
            let (Ok(stored), Ok((_, Ok(Links::Data(first_links))))) =
                (read(&s), links::open(&s.virtual_section, &s.physical))
            else {
                continue;
            };
            let Some(k) = stored.entities.iter().position(|e| !e.interior) else {
                continue;
            };
            let e = &stored.entities[k];
            let at = Gta6Placement {
                position: e.position,
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale_xy: 1.0,
                scale_z: 1.0,
            };
            let edits = [
                Gta6EntityEdit::New {
                    template: k,
                    name: e.archetype_name,
                    word: e.archetype_word,
                    at,
                },
                Gta6EntityEdit::Copies {
                    from: vec![k],
                    orphan: true,
                    offset: [0.0; 3],
                },
            ];
            let place = format!("{} at {:#X}", disk.display(), find.offset);
            for edit in edits {
                let added = match gta6_entity_edit(&s, &[], &edit, &none()) {
                    Ok(added) => added,
                    Err(why) => {
                        assert!(!why.is_empty(), "{place}: a refusal says why");
                        refused.push(format!("{place}: {why}"));
                        break;
                    }
                };
                assert!(added.bytes.1 > added.bytes.0, "{place}: {:?}", added.bytes);
                let index = added.added[0];
                assert_eq!(index, stored.entities.len(), "{place}: a copy goes last");
                let removed =
                    gta6_entity_edit(&added.map, &[], &Gta6EntityEdit::Remove(index), &none())
                        .unwrap_or_else(|why| panic!("{place}: entity {index} comes out: {why}"));
                let back = read(&removed.map).expect("the map reads");
                assert_eq!(back.entities, stored.entities, "{place}: {edit:?}");
                assert_eq!(links_of(&removed.map), first_links, "{place}: {edit:?}");
            }
            held += usize::from(refused.last().is_none_or(|r| !r.starts_with(&place)));
        }
    }
    if held == 0 {
        or_test_support::skip_install(
            "gta6 map entity edits",
            format_args!(
                "no map with a plain entity took the edits within {FINDS} bodies: {refused:?}"
            ),
        );
    }
}

#[test]
fn an_entity_s_box_is_its_archetype_s_scaled_turned_and_placed_or_none_when_not_held() {
    let s = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1)]);
    let mut e = read(&s).expect("a map").entities[0].clone();
    // A quarter turn about z, stored as its conjugate.
    let h = std::f32::consts::FRAC_1_SQRT_2;
    (e.rotation, e.position, e.archetype_word) = ([0.0, 0.0, -h, h], [10.0, 0.0, 0.0], WORD);
    (e.scale_xy, e.scale_z) = (2.0, 1.0);
    let archetypes = Gta6Archetypes::from([(
        WORD,
        archetype(ArchetypeClass::Base, WORD, 0xAAAA_0001, 300.0),
    )]);
    let b = placed(&archetypes, &e).expect("held");
    // Scaled to 4 m by 8 m, then turned: 8 m along x and 4 m along y.
    let near = |a: [f32; 3], w: [f32; 3]| (0..3).all(|i| (a[i] - w[i]).abs() < 1e-4);
    assert!(near(b.min, [6.0, -2.0, 0.0]), "{b:?}");
    assert!(near(b.max, [14.0, 2.0, 3.0]), "{b:?}");
    e.archetype_word = WORD + 1;
    assert_eq!(placed(&archetypes, &e), None);
}
