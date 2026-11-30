use std::io::Cursor;

use super::*;
use crate::container::rpf::{read_rpf9_body, write_rpf9_resource, Rpf9Form, Rpf9Sections};

const V: u64 = 0x5000_0000;
const ADDED_TEXTURE: u32 = 0x1111_0003;
const ADDED_CONSTANT: u32 = 0x3333_0005;

fn mapped(img: &Image, phys: &[u8]) -> Rpf9Sections {
    Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: img.bytes.clone(),
        physical: phys.to_vec(),
    }
}

/// A block map of one virtual and one physical block at the end of `img`, its slots zero, as the
/// one the virtual section names at 0x08.
fn map_at_end(img: &mut Image) -> usize {
    let map = img.alloc(0x20);
    img.bytes[map + 8] = 1;
    img.bytes[map + 9] = 1;
    img.ptr(0x08, map);
    map
}

fn drawable_with_map() -> (Image, Vec<u8>, DrawableParts) {
    let (mut img, phys, parts) = drawable([1.0, 1.0, 0.0]);
    map_at_end(&mut img);
    (img, phys, parts)
}

fn added(buffer: u8, offset: u16, words: usize) -> Parameter {
    Parameter {
        hash: ADDED_CONSTANT,
        value: ParameterValue::Constant {
            buffer,
            offset,
            words: (1..=words as u32).collect(),
        },
    }
}

/// The shader with another effect, its empty slot and constant 0x3333_0004 gone, a texture slot
/// that binds nothing added and a constant of four words added in buffer 1.
fn relaid(read: &Shader) -> Shader {
    let mut s = read.clone();
    s.name_hash ^= 0x10;
    s.parameters
        .retain(|p| p.hash != TEXTURES[1] && p.hash != CONSTANTS[3].0);
    s.texture_keys.truncate(1);
    let texture = Parameter {
        hash: ADDED_TEXTURE,
        value: ParameterValue::Texture { slot: 1 },
    };
    s.parameters.insert(1, texture);
    s.texture_keys.push(None);
    s.parameters.push(added(1, 16, 4));
    s
}

/// The sections a loose file of `s` reads back to.
fn loose(s: &Rpf9Sections) -> Rpf9Sections {
    let file = write_rpf9_resource(s).expect("written");
    let (find, bytes) = read_rpf9_body(Cursor::new(&file), 0, u64::MAX).expect("it reads");
    Rpf9Sections::of(&find, &bytes).expect("a resource")
}

fn target(v: &[u8], at: usize) -> usize {
    u64_at(v, at) as usize & 0x0FFF_FFFF
}

#[test]
fn a_shader_laid_out_anew_goes_at_the_virtual_section_s_end_and_reads_back_as_edited() {
    let (img, phys, parts) = drawable_with_map();
    let read = read_drawable(&img.bytes, Some(&phys)).expect("the drawable reads");
    let edited = vec![relaid(&read.shaders[0])];
    let mut s = mapped(&img, &phys);
    write_materials(Rpf9Role::Drawable, &mut s, None, &edited).expect("laid out");

    // The infos, then the block: two buffer pointers, the buffers, the texture table.
    let (old, at) = (img.bytes.len(), parts.shader);
    let count = edited[0].parameters.len();
    let infos_len = (8 + 8 * count).next_multiple_of(16);
    let mut ends = [0usize; 2];
    for p in &edited[0].parameters {
        if let ParameterValue::Constant {
            buffer,
            offset,
            words,
        } = &p.value
        {
            let b = usize::from(*buffer);
            ends[b] = ends[b].max(usize::from(*offset) + 4 * words.len());
        }
    }
    let sizes = ends.map(|e| e.next_multiple_of(16));
    let block = old + infos_len;
    let table = block + 16 + sizes[0] + sizes[1];
    let block_len = table + 8 * 2 - block;
    let v = &s.virtual_section;
    assert_eq!(v.len(), block + block_len.next_multiple_of(16));
    assert_eq!(u32_at(v, at), SHADER_HASH ^ 0x10);
    assert_eq!(u64_at(v, at + 0x20), V + old as u64);
    assert_eq!(u64_at(v, at + 0x08), V + block as u64);
    assert_eq!(u64_at(v, at + 0x10), V + table as u64);
    let length = u16::from_le_bytes([v[at + 0x3A], v[at + 0x3B]]);
    assert_eq!(usize::from(length), block_len + 32);
    assert_eq!(&v[old..old + 8], &[2, 2, 0, 0, count as u8, 0, 0, 8][..]);
    assert_eq!(u64_at(v, block), V + (block + 16) as u64);
    assert_eq!(u64_at(v, block + 8), V + (block + 16 + sizes[0]) as u64);
    // The kept slot keeps its binding; the added one binds nothing.
    let binding = u64_at(&img.bytes, target(&img.bytes, at + 0x10));
    assert_eq!((u64_at(v, table), u64_at(v, table + 8)), (binding, 0));
    assert_eq!(
        (u32_at(v, old + 16), u32_at(v, old + 20)),
        (ADDED_TEXTURE, 4)
    );
    let last = old + 8 + 8 * (count - 1);
    let packed = 3 | 1 << 2 | 16 << 8 | 4 << 22;
    assert_eq!(
        (u32_at(v, last), u32_at(v, last + 4)),
        (ADDED_CONSTANT, packed)
    );
    assert!(
        v[..at] == img.bytes[..at] && v[at + 0x40..old] == img.bytes[at + 0x40..],
        "below the old end only the shader's own words changed"
    );
    assert!(s.physical == phys);

    let back = read_drawable(v, Some(&phys)).expect("it reads");
    assert_eq!(back.shaders, edited);
    let mut again = s.clone();
    write_materials(Rpf9Role::Drawable, &mut again, None, &back.shaders).expect("written");
    assert!(again == s, "writing what it read back changes nothing");
    assert!(loose(&s) == s, "the loose file reads back to the sections");
}

#[test]
fn a_layout_the_packed_words_cannot_state_is_refused_by_name_and_changes_nothing() {
    let (img, phys, _) = drawable_with_map();
    let read = read_drawable(&img.bytes, Some(&phys)).expect("reads");
    type Change = fn(&mut Shader);
    let tries: [(&str, Change); 6] = [
        ("two constants of one buffer overlap", |s| {
            s.parameters.push(added(0, 4, 1))
        }),
        ("crosses a 16-byte row", |s| {
            s.parameters.push(added(1, 28, 2))
        }),
        ("not a 4-byte word below 16 KiB", |s| {
            s.parameters.push(added(1, 0x4000, 1))
        }),
        ("past the 64 a packed word names", |s| {
            s.parameters.push(added(64, 0, 1))
        }),
        ("comes before a texture slot's record", |s| {
            let texture = Parameter {
                hash: ADDED_TEXTURE,
                value: ParameterValue::Texture { slot: 2 },
            };
            s.parameters.push(texture);
            s.texture_keys.push(None);
        }),
        ("no name or bound entry states", |s| {
            let texture = Parameter {
                hash: ADDED_TEXTURE,
                value: ParameterValue::Texture { slot: 2 },
            };
            s.parameters.insert(2, texture);
            s.texture_keys.push(Some(TEXTURE_KEY ^ 1));
        }),
    ];
    for (want, change) in tries {
        let mut shaders = read.shaders.clone();
        change(&mut shaders[0]);
        let mut s = mapped(&img, &phys);
        let err = write_materials(Rpf9Role::Drawable, &mut s, None, &shaders)
            .expect_err(want)
            .to_string();
        assert!(err.contains(want), "{want}: {err}");
        assert!(
            s == mapped(&img, &phys),
            "{want}: a refused write changed bytes"
        );
    }
}
