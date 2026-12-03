use or_io::gta6::map::links::{LodLink, LodParentMap};
use or_io::gta6::map::{Aabb, Entity};

use super::*;

fn entity(position: [f32; 3]) -> Entity {
    Entity {
        interior: false,
        id: 0x51,
        rotation: [0.0, 0.0, 0.0, 1.0],
        archetype_word: 0x52,
        position,
        archetype_name: 0x53,
        flags: 0,
        scale_xy: 1.0,
        scale_z: 1.0,
        parent_index: -1,
        hash_e74c3c23: -1,
        lod_dist: 100.0,
        child_lod_dist: 0.0,
        num_children: 0,
        tint_value: 0,
        priority_level: 0,
        lod_level: 0,
    }
}

fn list(min: [f32; 3], max: [f32; 3]) -> InstanceList {
    InstanceList {
        archetype_name: 0x61,
        instances: 2,
        batch_aabb: Aabb { min, max },
    }
}

fn map(name: u32, entities: Vec<Entity>, prop_lists: Vec<InstanceList>) -> MapData {
    let none = Aabb {
        min: [0.0; 3],
        max: [0.0; 3],
    };
    MapData {
        name,
        name_word: u64::from(name) << 8,
        parent: 0,
        hash_6c0f9c8c: 0,
        hash_9e8d32a0: 0,
        hash_ec16451d: 0,
        hash_36c898aa: 0,
        flags: 0,
        content_flags: 0,
        streaming_extents: none,
        entities_extents: none,
        entities,
        prop_lists,
        grass_lists: Vec::new(),
    }
}

fn map_links(
    lod_parents: Vec<LodParentMap>,
    entities: Vec<LodLink>,
    prop_lists: Vec<LodLink>,
    prop_points: Vec<Vec<[f32; 3]>>,
) -> Links {
    Links::Data(MapLinks {
        lod_parents,
        entities,
        prop_lists,
        prop_points,
        grass_lists: Vec::new(),
    })
}

#[test]
fn a_child_finds_its_parent_in_a_map_body_open_and_a_line_joins_them() {
    const PARENT: u32 = 0xB0D1_E5ED;
    let (child_at, parent_at) = (
        PathBuf::from("lod-child-test.rpf/0x10.ymap"),
        PathBuf::from("lod-parent-test.rpf/0x20.ymap"),
    );
    let child = map(
        0xC41D,
        vec![entity([1.0, 2.0, 3.0])],
        vec![list([0.0; 3], [2.0, 4.0, 6.0])],
    );
    let parent = map(
        PARENT,
        vec![entity([10.0, 0.0, 0.0]), entity([20.0, 0.0, 0.0])],
        vec![list([0.0; 3], [1.0; 3])],
    );
    let link = |map, parent_index, instance| LodLink {
        map,
        parent_index,
        instance,
    };
    let lod_parents = vec![LodParentMap {
        name: PARENT,
        word: 7,
    }];
    let child_links = map_links(
        lod_parents,
        vec![link(Some(0), 1, -1)],
        vec![link(Some(0), 2, 1)],
        vec![vec![[0.5, 0.5, 0.5]; 3]],
    );
    let parent_links = map_links(
        Vec::new(),
        vec![link(None, -1, -1); 2],
        vec![link(None, -1, -1)],
        vec![vec![[5.0; 3], [6.0, 7.0, 8.0]]],
    );
    let world = crate::state::gta6::world::WorldSession::default();
    opened(&world).insert(parent_at.clone(), Ok(Arc::new(MapBody::Data(parent))));
    links(&world).insert(child_at.clone(), Ok(Arc::new(child_links)));
    links(&world).insert(parent_at.clone(), Ok(Arc::new(parent_links)));

    let shown = shown(&world, &child_at, &child);
    let found: Vec<_> = (shown.parents.iter())
        .map(|p| p.as_ref().and_then(|p| p.found.clone()))
        .collect();
    assert_eq!(
        found,
        [
            Some((parent_at.clone(), Some(LodTarget::Entity(1)))),
            Some((
                parent_at.clone(),
                Some(LodTarget::PropList {
                    list: 0,
                    instance: Some(1)
                })
            )),
        ]
    );
    let ends: Vec<[f32; 3]> = shown.lines.iter().map(|v| v.position).collect();
    assert_eq!(
        ends,
        [[1.0, 2.0, 3.0], [20.0, 0.0, 0.0], [1.0, 2.0, 3.0], [6.0, 7.0, 8.0]],
        "the entity to the parent's entity 1, the prop list's centre to the parent list's instance 1"
    );
    assert_eq!((shown.prop_instances, shown.grass_instances), (3, 0));
    assert_eq!(shown.points.len(), 3);

    let none = super::shown(
        &world,
        Path::new("no-links-test.rpf/0x30.ymap"),
        &map(1, Vec::new(), Vec::new()),
    );
    assert!(none.parents.is_empty() && none.refused.is_none() && none.lines.is_empty());
}
