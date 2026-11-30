use super::super::lights::tests::{array, block, lit_map, model_of, ptr, put};
use super::*;

/// A link list of `count` links to a node at (0, 0), as the lane reader reads one.
fn links_model(count: u32) -> RbmModel {
    let mut root = vec![0u8; 0x10];
    put(&mut root, 0, &count.to_le_bytes());
    put(&mut root, 4, &count.to_le_bytes());
    put(&mut root, 8, &ptr(2, 0).to_le_bytes());
    let links = vec![0u8; 0x14 * count as usize];
    model_of(
        std::iter::empty(),
        1,
        vec![block(lanes::LINK_LIST, root), block(0x0F2D_A4C2, links)],
    )
}

fn group_model(entities: u16) -> RbmModel {
    let mut root = vec![0u8; GROUP_SIZE];
    root[0x08] = 5;
    put(&mut root, 0x0C, &0xABCDu32.to_le_bytes());
    let pointer = if entities == 0 { 0 } else { ptr(2, 0) };
    array(&mut root, 0x10, pointer, entities);
    let records = vec![0u8; ENTITY_SIZE as usize * usize::from(entities)];
    model_of(
        LAYOUTS.iter(),
        1,
        vec![block(ENTITY_GROUP, root), block(C_ENTITY_DEF, records)],
    )
}

#[test]
fn a_census_counts_a_body_at_a_time_and_two_censuses_merge() {
    let mut census = Census::default();
    let read = census.add_model(WorldKind::MapData, &lit_map());
    assert!(
        matches!(read, Ok(Counted::Map(MapBody::Data(_)))),
        "{read:?}"
    );
    let read = census.add_model(WorldKind::EntityGroup, &group_model(3));
    let group = EntityGroup {
        name: 0xABCD,
        flags: 5,
        entities: 3,
    };
    assert_eq!(read, Ok(Counted::Group(group)));
    let read = census.add_model(WorldKind::LaneLinks, &links_model(4));
    assert!(
        matches!(read, Ok(Counted::Lanes(LaneBody::Links(_)))),
        "{read:?}"
    );
    let expected = Census {
        maps: 1,
        placement_maps: 1,
        entities: 1,
        light_effects: 1,
        entity_lights: 3,
        entity_groups: 1,
        group_entities: 3,
        lane_links: 4,
        ..Census::default()
    };
    assert_eq!(census, expected);
    assert_eq!(census.lights(), 3);

    let mut whole = Census {
        maps: 10,
        unread: 2,
        ..Census::default()
    };
    whole.merge(&census);
    whole.merge(&census);
    let merged = Census {
        maps: 12,
        placement_maps: 2,
        entities: 2,
        light_effects: 2,
        entity_lights: 6,
        entity_groups: 2,
        group_entities: 6,
        lane_links: 8,
        unread: 2,
        ..Census::default()
    };
    assert_eq!(whole, merged);
}

#[test]
fn every_changed_byte_is_read_or_refused_and_never_a_panic() {
    for whole in [links_model(3), group_model(3)] {
        crate::gta6::mutated_tests::every_block_change(&whole, |m| {
            let _ = (
                read_group(m),
                area_body(WorldKind::MapData, m),
                area_body(WorldKind::LaneLinks, m),
            );
        });
    }
}
