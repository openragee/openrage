//! Map bodies built by hand, which the tests of the entity edit and of the crates above stand on: a
//! `CMapData` of entity records with its class tables, as the map reader and the links reader check
//! them, and no byte of a game.

use or_io::container::rpf::{Rpf9Form, Rpf9Sections};
use or_io::gta6::map::{self, Archetype, ArchetypeClass};
use or_io::hash::literal_string_hash as lit;

use super::ENTITIES;

pub const VIRTUAL: u64 = 0x5000_0000;
pub const ARRAY: u8 = 0x52;
pub const POINTER64: u8 = 0x07;
/// The name of the member that describes an array's element.
pub const ARRAY_INFO: u32 = 0x100;
/// The type of a block of pointers.
pub const POINTERS: u32 = 7;
pub const C_ENTITY_DEF: u32 = lit(b"CEntityDef");
pub const ENTITY_SIZE: usize = 0x90;
pub const MAP_DATA_SIZE: usize = 0x460;
pub const EXTENSIONS: u32 = 0x28;
pub const PARENT_INDEX: usize = 0x5C;
pub const NUM_CHILDREN: usize = 0x68;
pub const LOD_LEVEL: usize = 0x7E;
pub const SELECTOR: u32 = 0x7F;
pub const MAP: u32 = 0x1111_0001;
pub const CHILD: u32 = 0x5555_0001;
pub const WORD: u64 = 0x0123_4567_89AB_CDEF;

/// The members of `CMapData` the map reader and its links reader check a body's class table for.
pub const MAP_MEMBERS: &[(u32, u32, u8)] = &[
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
pub const ENTITY_MEMBERS: &[(u32, u32, u8)] = &[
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

/// An array counted before its pointer, and a structure held in place.
pub const COUNTED_ARRAY: u8 = 0x5C;
pub const STRUCT: u8 = 0x05;
/// The class of a map's instanced data, which these maps hold none of, and of an entity's one extension.
// ⚠ A name of its own: under the engine's name the map reader holds the class to the lists every measured body states.
pub const INSTANCED: u32 = lit(b"CInstancedDataMadeUp");
pub const EXTENSION: u32 = lit(b"CExtensionDefMadeUp");
/// What each array of the classes built here holds, by the member's name; any other holds pointers.
const ELEMENTS: &[(u32, u8)] = &[(0x86AA_B4BF, 0x4F), (0x75D1_6ADF, 0x4A)];

/// A 16-byte member record: its name, its offset, its type, the member that describes its elements and the class it holds.
pub fn member(name: u32, offset: u32, code: u8, ah: u16, referent: u32) -> [u8; 16] {
    let mut m = [0u8; 16];
    m[0..4].copy_from_slice(&name.to_le_bytes());
    m[4..8].copy_from_slice(&offset.to_le_bytes());
    m[8] = code;
    m[10..12].copy_from_slice(&ah.to_le_bytes());
    m[12..16].copy_from_slice(&referent.to_le_bytes());
    m
}

/// A packed pointer inside data: the block id in bits 0 to 11, the offset from bit 20.
pub fn pointer(block: u64, offset: u64) -> u64 {
    block | offset << 20
}

/// A class of `members`: each array names the member after them that describes its elements, a pointer unless [`ELEMENTS`] says otherwise, and a structure in place holds no member.
// ⚠ As the tree reader reads a class, and not only the map readers: a document is opened of these bodies.
pub fn class(name: u32, size: u32, members: &[(u32, u32, u8)]) -> (u32, u32, Vec<[u8; 16]>) {
    let array = |code: u8| matches!(code, ARRAY | COUNTED_ARRAY);
    let element_of = |hash: u32| {
        let stated = ELEMENTS.iter().find(|(member, _)| *member == hash);
        stated.map_or(POINTER64, |(_, element)| *element)
    };
    // The first is a pointer, as every class built here had one.
    let mut kinds = vec![POINTER64];
    for &(hash, _, code) in members {
        if array(code) && !kinds.contains(&element_of(hash)) {
            kinds.push(element_of(hash));
        }
    }
    let mut records: Vec<[u8; 16]> = (members.iter())
        .map(|&(hash, offset, code)| {
            let kind = kinds.iter().position(|kind| *kind == element_of(hash));
            let ah = match (array(code), kind) {
                (true, Some(kind)) => (members.len() + kind) as u16,
                _ => 0,
            };
            let referent = if code == STRUCT { INSTANCED } else { 0 };
            member(hash, offset, code, ah, referent)
        })
        .collect();
    records.extend(kinds.iter().map(|kind| member(ARRAY_INFO, 0, *kind, 0, 0)));
    (name, size, records)
}

/// A headerless virtual section of `(name, size, members)` classes and `(type, bytes)` blocks, each at a 16-byte boundary after the tables, and its one-slot block map last.
pub fn body(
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

pub fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
    buf[at..at + bytes.len()].copy_from_slice(bytes);
}

pub fn put_floats(buf: &mut [u8], at: usize, values: &[f32]) {
    for (i, v) in values.iter().enumerate() {
        put(buf, at + 4 * i, &v.to_le_bytes());
    }
}

/// An entity record at (`seed`, 2 `seed`, −3) of LOD level `level` naming `parent` of the first parent map where it is not −1; flags with bits 19 and 20, `lodDist` −1, `childLodDist` 30.
pub fn entity(seed: u32, level: u8, parent: i16) -> Vec<u8> {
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
pub fn lod_entity(seed: u32, children: u32) -> Vec<u8> {
    let mut r = entity(seed, 1, -1);
    put(&mut r, NUM_CHILDREN, &children.to_le_bytes());
    r
}

/// An entity of level `level` with selector −1, naming `parent` of its own map, with `children`.
pub fn in_map(seed: u32, level: u8, parent: i16, children: u32) -> Vec<u8> {
    let mut r = lod_entity(seed, children);
    r[LOD_LEVEL] = level;
    put(&mut r, PARENT_INDEX, &parent.to_le_bytes());
    r
}

/// The map `name` whose parent maps are `parents`, of `entities` in one record block, the first one's extensions holding one pointer; its entities' extents ±(10, 20, 3), its streaming ±(100, 200, 30).
pub fn map_of(name: u32, parents: &[u32], entities: &[Vec<u8>]) -> Rpf9Sections {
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
    // The one extension, a record of a class of its own, in the block after the parents' two.
    let extension = if parents.is_empty() { 5 } else { 7 };
    let mut blocks = vec![
        (map::C_MAP_DATA, root),
        (POINTERS, pointers),
        (C_ENTITY_DEF, records),
        (POINTERS, pointer(extension, 0).to_le_bytes().to_vec()),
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
    blocks.push((EXTENSION, vec![0u8; 16]));
    body(
        &[
            class(map::C_MAP_DATA, MAP_DATA_SIZE as u32, MAP_MEMBERS),
            class(C_ENTITY_DEF, ENTITY_SIZE as u32, ENTITY_MEMBERS),
            class(INSTANCED, 0x40, &[]),
            class(EXTENSION, 16, &[(lit(b"name"), 0x08, 0x4A)]),
        ],
        &blocks,
        1,
    )
}

pub fn archetype(class: ArchetypeClass, word: u64, name: u32, lod_dist: f32) -> Archetype {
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
