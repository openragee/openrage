use or_io::gta6::map::lanes::Phase;
use or_io::gta6::map::lights::{LightAttr, Pose};
use or_io::gta6::map::world::AreaBody;
use or_io::gta6::map::{Aabb, Archetype, ArchetypeClass, Entity};

use super::*;

fn node(k: u16, position: [f32; 3], first_link: u32) -> PathNode {
    PathNode {
        position,
        flags: 0,
        address: NodeAddress(0, k),
        hash_2522b86a: NodeAddress(0, 0),
        street_name: 0,
        junction_address: NodeAddress(5, k),
        first_link,
    }
}

fn link(to: u16) -> Link {
    Link {
        target: NodeAddress(0, to),
        distance: 10,
        lanes_from_other_node: 1,
        lanes_to_other_node: 1,
        flags: 0,
    }
}

fn junction(k: u16, phases: usize) -> Junction {
    let phase = Phase {
        duration: 10.0,
        light_boxes: Vec::new(),
    };
    Junction {
        node: NodeAddress(5, k),
        entrances: Vec::new(),
        phases: vec![phase; phases],
    }
}

fn entity(word: u64, position: [f32; 3]) -> Entity {
    Entity {
        interior: false,
        id: 1,
        rotation: [0.0, 0.0, 0.0, 1.0],
        archetype_word: word,
        position,
        archetype_name: word as u32,
        flags: 0,
        scale_xy: 1.0,
        scale_z: 1.0,
        parent_index: -1,
        hash_e74c3c23: 0,
        lod_dist: -1.0,
        child_lod_dist: 0.0,
        num_children: 0,
        tint_value: 0,
        priority_level: 0,
        lod_level: 5,
    }
}

fn map_of(name: u32, lo: f32, hi: f32, entities: Vec<Entity>) -> MapData {
    let extents = Aabb {
        min: [lo, lo, -10.0],
        max: [hi, hi, 10.0],
    };
    MapData {
        name,
        name_word: u64::from(name),
        parent: 0,
        hash_6c0f9c8c: 0,
        hash_9e8d32a0: 0,
        hash_ec16451d: 0,
        hash_36c898aa: 0,
        flags: 0,
        content_flags: 0,
        streaming_extents: extents,
        entities_extents: extents,
        entities,
        prop_lists: Vec::new(),
        grass_lists: Vec::new(),
    }
}

fn light(posn: [f32; 3], colour: [u8; 3], falloff: f32) -> LightAttr {
    LightAttr {
        hash_30eca388: posn,
        posn,
        colour,
        vol_outer_colour: [0; 3],
        intensity: 1.0,
        flags: 0,
        time_flags: 0xFF_FFFF,
        falloff,
        falloff_exponent: 8.0,
        vol_intensity: 0.0,
        vol_size_scale: 0.0,
        vol_outer_intensity: 0.0,
        vol_outer_exponent: 0.0,
        corona_size: 0.0,
        corona_intensity: 0.0,
        corona_z_bias: 0.0,
        shadow_near_clip: 0.0,
        direction: [0.0, 0.0, -1.0],
        tangent: [1.0, 0.0, 0.0],
        cone_inner_angle: 0.0,
        cone_outer_angle: 0.0,
        extents: [0.0; 3],
        flashiness: 0,
        light_fade_distance: 0,
        shadow_fade_distance: 0,
        specular_fade_distance: 0,
        volumetric_fade_distance: 0,
        light_type: 1,
        group_id: 0,
        shadow_blur: 0,
        light_hash: 0,
    }
}

fn effect(posn: [f32; 3], colour: [u8; 3]) -> LightEffect {
    LightEffect {
        name: 1,
        offset_position: [0.0; 3],
        instances: vec![light(posn, colour, 12.0)],
        hash_c4e96a00: Vec::new(),
    }
}

fn pose_at(position: [f32; 3]) -> Pose {
    Pose {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale_xy: 1.0,
        scale_z: 1.0,
    }
}

fn archetype(name_word: u64) -> Archetype {
    Archetype {
        class: ArchetypeClass::Base,
        name: name_word as u32,
        name_word,
        texture_dictionary: 0,
        drawable_dictionary: 0,
        drawable: name_word,
        fragment: 0,
        lod_dist: 100.0,
        special_attribute: 0,
        bb_min: [0.0; 3],
        bb_max: [1.0; 3],
        bs_centre: [0.5; 3],
        bs_radius: 1.0,
        flags: 0,
        hd_texture_dist: 0.0,
        clip_dictionary: 0,
        physics_dictionary: 0,
        asset_type: 2,
        asset_name: name_word as u32,
    }
}

/// A fill of two maps, a map types body that states a lit archetype and a lit interior, and the
/// three lane lists; `region` keeps the maps that meet it.
fn gathered(region: Option<&fill::Region>) -> Filled {
    let mut read = fill::Gathered::default();
    // The map at 0x100: an entity of archetype 7, one of archetype 8 with a light of its own, and
    // an instance of interior 9 that turns it a quarter about +z, x onto y.
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let mut instance = entity(9, [100.0, 100.0, 0.0]);
    (instance.interior, instance.rotation) = (true, [0.0, 0.0, s, s]);
    let near = vec![
        entity(7, [10.0, 10.0, 0.0]),
        entity(8, [20.0, 20.0, 0.0]),
        instance,
    ];
    let own = MapLights {
        effects: vec![(LightOwner::Entity(1), effect([1.0, 0.0, 0.0], [255, 0, 0]))],
        other_extensions: 0,
    };
    let near = MapBody::Data(map_of(1, 0.0, 200.0, near));
    read.add(0x100, AreaBody::Map(near, Some(own)), region);
    // The map at 0x200, far off: another entity of archetype 7, and lights that did not read.
    let far = vec![entity(7, [5050.0, 5050.0, 0.0])];
    let far = MapBody::Data(map_of(2, 5000.0, 5100.0, far));
    read.add(0x200, AreaBody::Map(far, None), region);

    let mut interior = archetype(9);
    interior.class = ArchetypeClass::Interior;
    let types = MapTypes {
        name: 3,
        archetypes: vec![archetype(7), interior],
    };
    let inside = LightOwner::InteriorEntity {
        archetype: 1,
        entity: 0,
        pose: pose_at([5.0, 0.0, 0.0]),
    };
    let of_a_set = LightOwner::EntitySetEntity {
        archetype: 1,
        set: 0,
        entity: 0,
        pose: pose_at([0.0, 3.0, 0.0]),
    };
    let of_types = MapLights {
        effects: vec![
            (
                LightOwner::Archetype(0),
                effect([0.0, 2.0, 0.0], [0, 255, 0]),
            ),
            (inside, effect([1.0, 0.0, 0.0], [0, 0, 255])),
            (of_a_set, effect([0.0; 3], [9, 9, 9])),
        ],
        other_extensions: 0,
    };
    // A body read twice states its archetypes and its interiors once.
    for _ in 0..2 {
        let body = MapBody::Types(types.clone());
        read.add(0x300, AreaBody::Map(body, Some(of_types.clone())), region);
    }
    let nodes = vec![node(0, [0.0, 0.0, 1.0], 0), node(1, [10.0, 0.0, 1.0], 1)];
    read.add(0x400, AreaBody::Lanes(LaneBody::Nodes(nodes)), region);
    let links = vec![link(1), link(0)];
    read.add(0x500, AreaBody::Lanes(LaneBody::Links(links)), region);
    let junctions = vec![junction(1, 1)];
    read.add(
        0x600,
        AreaBody::Lanes(LaneBody::Junctions(junctions)),
        region,
    );
    read.finish()
}

#[test]
fn a_kept_fill_cut_short_or_whose_rows_are_no_rows_of_its_index_is_refused() {
    let filled = gathered(None);
    let mut bytes = Vec::new();
    filled.write(&mut bytes).expect("written");
    assert_eq!(
        Filled::read(&mut bytes.as_slice()).expect("it reads"),
        filled
    );
    assert!(Filled::read(&mut &bytes[..bytes.len() - 1]).is_err());
    assert!(Filled::read(&mut &bytes[..4]).is_err());
    // The first map is 56 bytes after the count of maps, and its last eight say where its rows end.
    let mut wrong = bytes.clone();
    wrong[8 + 48..8 + 56].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(Filled::read(&mut wrong.as_slice()).is_err());
    // A count of maps the bytes do not bear out.
    let mut wrong = bytes.clone();
    wrong[..8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(Filled::read(&mut wrong.as_slice()).is_err());
}
