use or_io::container::rpf::Rpf9Form;
use or_io::gta6::map::links::MapLinks;
use or_io::hash::literal_string_hash as lit;

use super::*;

const VIRTUAL: u64 = 0x5000_0000;
const ARRAY: u8 = 0x52;
const POINTER64: u8 = 0x07;
/// The name of the member that describes an array's element.
const ARRAY_INFO: u32 = 0x100;
/// The type of a block of pointers.
const POINTERS: u32 = 7;
const C_ENTITY_DEF: u32 = lit(b"CEntityDef");
const ENTITY_SIZE: usize = 0x90;
const MAP_DATA_SIZE: usize = 0x460;
const EXTENSIONS: u32 = 0x28;
const PARENT_INDEX: usize = 0x5C;
const NUM_CHILDREN: usize = 0x68;
const LOD_LEVEL: usize = 0x7E;
const SELECTOR: u32 = 0x7F;
const MAP: u32 = 0x1111_0001;
const CHILD: u32 = 0x5555_0001;
const WORD: u64 = 0x0123_4567_89AB_CDEF;

/// The members of `CMapData` the map reader and its links reader check a body's class table for.
const MAP_MEMBERS: &[(u32, u32, u8)] = &[
    (lit(b"name"), 0x08, 0x4A),
    (0x8BFB_6095, 0x10, 0x4F),
    (0x6C0F_9C8C, 0x50, 0x4A),
    (lit(b"parent"), 0x68, 0x4A),
    (0x9E8D_32A0, 0x6C, 0x4A),
    (0xEC16_451D, 0x70, 0x4A),
    (0x36C8_98AA, 0x74, 0x4A),
    (lit(b"flags"), 0x80, 0x15),
    (lit(b"contentFlags"), 0x84, 0x15),
    (lit(b"streamingExtentsMin"), 0x90, 0x33),
    (lit(b"streamingExtentsMax"), 0xA0, 0x33),
    (lit(b"entitiesExtentsMin"), 0xB0, 0x33),
    (lit(b"entitiesExtentsMax"), 0xC0, 0x33),
    (lit(b"entities"), 0xD0, ARRAY),
    (lit(b"instancedData"), 0x140, 0x05),
    (0x86AA_B4BF, 0x18, 0x5C),
    (0x75D1_6ADF, 0x58, ARRAY),
];

/// The members of `CEntityDef` the readers and the entity grower check.
const ENTITY_MEMBERS: &[(u32, u32, u8)] = &[
    (lit(b"id"), 0x08, 0x08),
    (lit(b"rotation"), 0x10, 0x34),
    (0xC8A7_B90A, 0x20, 0x4F),
    (lit(b"position"), 0x38, 0x32),
    (lit(b"archetypeName"), 0x44, 0x4A),
    (lit(b"flags"), 0x48, 0x15),
    (lit(b"scaleXY"), 0x54, 0x21),
    (lit(b"scaleZ"), 0x58, 0x21),
    (lit(b"parentIndex"), 0x5C, 0x12),
    (0xE74C_3C23, 0x5E, 0x12),
    (lit(b"lodDist"), 0x60, 0x21),
    (lit(b"childLodDist"), 0x64, 0x21),
    (lit(b"numChildren"), 0x68, 0x15),
    (lit(b"tintValue"), 0x70, 0x15),
    (lit(b"priorityLevel"), 0x7C, 0x60),
    (lit(b"lodLevel"), 0x7E, 0x60),
    (lit(b"extensions"), EXTENSIONS, ARRAY),
    (0x8479_9847, SELECTOR, 0x10),
];

/// A 16-byte member record.
fn member(name: u32, offset: u32, code: u8, ah: u16) -> [u8; 16] {
    let mut m = [0u8; 16];
    m[0..4].copy_from_slice(&name.to_le_bytes());
    m[4..8].copy_from_slice(&offset.to_le_bytes());
    m[8] = code;
    m[10..12].copy_from_slice(&ah.to_le_bytes());
    m
}

/// A packed pointer inside data: the block id in bits 0 to 11, the offset from bit 20.
fn pointer(block: u64, offset: u64) -> u64 {
    block | offset << 20
}

/// A class of `members`, each array's element a pointer.
fn class(name: u32, size: u32, members: &[(u32, u32, u8)]) -> (u32, u32, Vec<[u8; 16]>) {
    let element = members.len() as u16;
    let mut records: Vec<[u8; 16]> = (members.iter())
        .map(|&(hash, offset, code)| {
            let ah = if code == ARRAY { element } else { 0 };
            member(hash, offset, code, ah)
        })
        .collect();
    records.push(member(ARRAY_INFO, 0, POINTER64, 0));
    (name, size, records)
}

/// A headerless virtual section of `(name, size, members)` classes and `(type, bytes)` blocks,
/// each at a 16-byte boundary after the tables, and its one-slot block map last.
fn body(
    classes: &[(u32, u32, Vec<[u8; 16]>)],
    blocks: &[(u32, Vec<u8>)],
    root: u32,
) -> Rpf9Sections {
    let members_at = 0x60 + 32 * classes.len();
    let members: usize = classes.iter().map(|c| c.2.len()).sum();
    let table = (members_at + 16 * members).next_multiple_of(16);
    let mut end = table + 16 * blocks.len();
    let mut addrs = Vec::new();
    for (_, data) in blocks {
        end = end.next_multiple_of(16);
        addrs.push(end);
        end += data.len();
    }
    let map = end.next_multiple_of(16);
    let mut v = vec![0u8; (map + 24).next_multiple_of(16)];
    let mut put = |at: usize, bytes: &[u8]| v[at..at + bytes.len()].copy_from_slice(bytes);
    put(0x08, &(VIRTUAL + map as u64).to_le_bytes());
    put(0x10, b"0DRP");
    put(0x14, &0x7Au16.to_le_bytes());
    put(0x20, &root.to_le_bytes());
    put(0x28, &(VIRTUAL + 0x60).to_le_bytes());
    put(0x38, &(VIRTUAL + table as u64).to_le_bytes());
    put(0x48, &(classes.len() as u16).to_le_bytes());
    put(0x4C, &(blocks.len() as u16).to_le_bytes());
    let mut next = members_at;
    for (i, (name, size, members)) in classes.iter().enumerate() {
        let c = 0x60 + 32 * i;
        put(c, &name.to_le_bytes());
        put(c + 4, &0x5151_5151u32.to_le_bytes());
        put(c + 9, &[4]);
        put(c + 16, &(VIRTUAL + next as u64).to_le_bytes());
        put(c + 24, &size.to_le_bytes());
        put(c + 30, &(members.len() as u16).to_le_bytes());
        for m in members {
            put(next, m);
            next += 16;
        }
    }
    for (i, ((data_type, data), addr)) in blocks.iter().zip(&addrs).enumerate() {
        let record = table + 16 * i;
        put(record, &data_type.to_le_bytes());
        put(record + 4, &(data.len() as u32).to_le_bytes());
        put(record + 8, &(VIRTUAL + *addr as u64).to_le_bytes());
        put(*addr, data);
    }
    put(map + 8, &[1, 0]);
    Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: v,
        physical: Vec::new(),
    }
}

fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
    buf[at..at + bytes.len()].copy_from_slice(bytes);
}

fn put_floats(buf: &mut [u8], at: usize, values: &[f32]) {
    for (i, v) in values.iter().enumerate() {
        put(buf, at + 4 * i, &v.to_le_bytes());
    }
}

/// An entity record at (`seed`, 2 `seed`, −3) of LOD level `level` naming `parent` of the first
/// parent map where it is not −1; flags with bits 19 and 20, `lodDist` −1, `childLodDist` 30.
fn entity(seed: u32, level: u8, parent: i16) -> Vec<u8> {
    let mut r = vec![0u8; ENTITY_SIZE];
    put(&mut r, 0x08, &(u64::from(seed) << 32 | 0xA1).to_le_bytes());
    put_floats(&mut r, 0x10, &[0.0, 0.0, 0.6, 0.8]);
    put(&mut r, 0x20, &(u64::from(seed) << 32 | 0xB1).to_le_bytes());
    put_floats(&mut r, 0x38, &[seed as f32, 2.0 * seed as f32, -3.0]);
    put(&mut r, 0x44, &(seed | 0xC1).to_le_bytes());
    put(&mut r, 0x48, &0x18_0000u32.to_le_bytes());
    put_floats(&mut r, 0x54, &[1.5, 2.5]);
    put(&mut r, PARENT_INDEX, &parent.to_le_bytes());
    put_floats(&mut r, 0x60, &[-1.0, 30.0]);
    r[LOD_LEVEL] = level;
    r[SELECTOR as usize] = if parent < 0 { 0xFF } else { 0 };
    r
}

/// A LOD entity with no parent and `children` children.
fn lod_entity(seed: u32, children: u32) -> Vec<u8> {
    let mut r = entity(seed, 1, -1);
    put(&mut r, NUM_CHILDREN, &children.to_le_bytes());
    r
}

/// An entity of level `level` with selector −1, naming `parent` of its own map, with `children`.
fn in_map(seed: u32, level: u8, parent: i16, children: u32) -> Vec<u8> {
    let mut r = lod_entity(seed, children);
    r[LOD_LEVEL] = level;
    put(&mut r, PARENT_INDEX, &parent.to_le_bytes());
    r
}

/// The map `name` whose parent maps are `parents`, of `entities` in one record block, the first
/// one's extensions holding one pointer; its entities' extents ±(10, 20, 3), its streaming ±(100,
/// 200, 30).
fn map_of(name: u32, parents: &[u32], entities: &[Vec<u8>]) -> Rpf9Sections {
    let mut root = vec![0u8; MAP_DATA_SIZE];
    put(&mut root, 0x08, &name.to_le_bytes());
    put(&mut root, 0x10, &0x2222_0000_0000_0002u64.to_le_bytes());
    put(&mut root, 0x80, &0x81u32.to_le_bytes());
    put_floats(
        &mut root,
        0x90,
        &[-100.0, -200.0, -30.0, 0.0, 100.0, 200.0, 30.0],
    );
    put_floats(&mut root, 0xB0, &[-10.0, -20.0, -3.0, 0.0, 10.0, 20.0, 3.0]);
    let n = entities.len() as u16;
    put(&mut root, ENTITIES, &pointer(2, 0).to_le_bytes());
    put(
        &mut root,
        ENTITIES + 8,
        &[n.to_le_bytes(), n.to_le_bytes()].concat(),
    );
    let pointers: Vec<u8> = (0..entities.len() as u64)
        .flat_map(|k| pointer(3, k * ENTITY_SIZE as u64).to_le_bytes())
        .collect();
    let mut records = entities.concat();
    put(
        &mut records,
        EXTENSIONS as usize,
        &pointer(4, 0).to_le_bytes(),
    );
    put(&mut records, EXTENSIONS as usize + 8, &[1, 0, 1, 0]);
    let mut blocks = vec![
        (map::C_MAP_DATA, root),
        (POINTERS, pointers),
        (C_ENTITY_DEF, records),
        (POINTERS, pointer(3, 0).to_le_bytes().to_vec()),
    ];
    if !parents.is_empty() {
        let p = parents.len() as u32;
        let root = &mut blocks[0].1;
        put(root, 0x18, &[p.to_le_bytes(), p.to_le_bytes()].concat());
        put(root, 0x20, &pointer(5, 0).to_le_bytes());
        put(root, 0x58, &pointer(6, 0).to_le_bytes());
        put(
            root,
            0x60,
            &[p as u16, p as u16].map(u16::to_le_bytes).concat(),
        );
        let words: Vec<u8> = (parents.iter())
            .flat_map(|n| (u64::from(*n) << 32 | 0x4F).to_le_bytes())
            .collect();
        blocks.push((0x4F, words));
        blocks.push((0x4A, parents.iter().flat_map(|n| n.to_le_bytes()).collect()));
    }
    body(
        &[
            class(map::C_MAP_DATA, MAP_DATA_SIZE as u32, MAP_MEMBERS),
            class(C_ENTITY_DEF, ENTITY_SIZE as u32, ENTITY_MEMBERS),
        ],
        &blocks,
        1,
    )
}

fn links_of(s: &Rpf9Sections) -> MapLinks {
    match links::open(&s.virtual_section, &s.physical) {
        Ok((_, Ok(Links::Data(l)))) => l,
        _ => panic!("a map's links"),
    }
}

fn archetype(class: ArchetypeClass, word: u64, name: u32, lod_dist: f32) -> Archetype {
    Archetype {
        class,
        name,
        name_word: word,
        texture_dictionary: 0,
        drawable_dictionary: 0,
        drawable: word,
        fragment: 0,
        lod_dist,
        special_attribute: 0,
        bb_min: [-1.0, -2.0, 0.0],
        bb_max: [1.0, 2.0, 3.0],
        bs_centre: [0.0, 0.0, 1.5],
        bs_radius: 2.0,
        flags: 0,
        hd_texture_dist: 0.0,
        clip_dictionary: 0,
        physics_dictionary: 0,
        asset_type: 2,
        asset_name: name,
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
fn a_new_entity_of_an_archetype_named_takes_the_defaults_its_map_types_state() {
    // The Map screen's New: the archetype by its name, the record the verb starts from, the edit.
    let s = map_of(MAP, &[], &[entity(1, ORPHAN_HD, -1), lod_entity(2, 1)]);
    let m = read(&s).expect("a map");
    let archetypes = Gta6Archetypes::from([(
        WORD,
        archetype(ArchetypeClass::Base, WORD, 0xAAAA_0001, 300.0),
    )]);
    let named = super::super::archetype_named("0xAAAA0001", &m, &archetypes).expect("known");
    assert_eq!(named, (0xAAAA_0001, WORD, true));
    let template = super::super::template(&m, WORD).expect("a record");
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
    let e = &read(&done.map).expect("a map").entities[2];
    assert_eq!((e.archetype_word, e.archetype_name), (WORD, 0xAAAA_0001));
    assert_eq!(e.position, [4.0, 5.0, 6.0]);
    // −1 is where the archetype's stream distance applies, and the extents reach it.
    assert_eq!(
        (e.lod_dist, e.lod_level, e.num_children),
        (-1.0, ORPHAN_HD, 0)
    );
    assert_eq!(done.extents, Gta6Extents::Grown);
    let grown = read(&done.map).expect("a map").streaming_extents;
    assert_eq!(grown.max, [304.0, 305.0, 306.0]);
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
            let Ok(s) = super::super::body_at(&file, find.offset, LIMIT) else {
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
