use super::*;
use crate::gta6::hash::name_hash32;

/// Lays out a dictionary's root at offset 0 of `img`, over `entries` (code, record) in code order.
pub(super) fn root_over(img: &mut Image, root: usize, entries: &mut [(u32, usize)]) {
    entries.sort_unstable();
    let code_array = img.alloc(4 * entries.len());
    for (i, (code, _)) in entries.iter().enumerate() {
        img.u32(code_array + 4 * i, *code);
    }
    let records: Vec<usize> = entries.iter().map(|(_, at)| *at).collect();
    let pointers = img.pointers(&records);
    let n = entries.len() as u16;
    img.ptr(root + 0x20, code_array);
    img.u16(root + 0x28, n);
    img.u16(root + 0x2A, n);
    img.ptr(root + 0x30, pointers);
    img.u16(root + 0x38, n);
    img.u16(root + 0x3A, n);
}

fn name_into(img: &mut Image, name: &str) -> usize {
    let at = img.alloc(8 + name.len() + 1);
    img.put(at + 8, name.as_bytes());
    at
}

/// A dictionary of a drawable and an entry of no kind, keyed by `codes`.
fn dictionary(codes: [u32; 2]) -> (Image, Vec<u8>) {
    let (mut img, mut phys) = (Image::default(), Vec::new());
    let root = img.alloc(0x40);
    let drawable = drawable_into(&mut img, &mut phys, [1.0, 1.0, 0.0]).root;
    let other = img.alloc(DRAWABLE_ROOT);
    let code_array = img.alloc(8);
    img.u32(code_array, codes[0]);
    img.u32(code_array + 4, codes[1]);
    let entries = img.pointers(&[other, drawable]);
    img.ptr(root + 0x20, code_array);
    img.u16(root + 0x28, 2);
    img.u16(root + 0x2A, 2);
    img.ptr(root + 0x30, entries);
    img.u16(root + 0x38, 2);
    img.u16(root + 0x3A, 2);
    (img, phys)
}

#[test]
fn a_dictionary_reads_its_drawables_and_refuses_an_entry_of_no_kind() {
    let code = name_hash32(b"box#dr");
    let (img, phys) = dictionary([0, code]);
    let dict = read_dictionary(&img.bytes, Some(&phys)).expect("the dictionary reads");
    let [(0, Err(HeaderlessError::UnknownEntry { .. })), (c, Ok(Entry::Drawable(d)))] =
        dict.entries.as_slice()
    else {
        panic!("a refusal and a drawable, not {:?}", dict.entries);
    };
    assert_eq!((*c, d.name.as_str()), (code, "box#dr"));
}

/// A texture object named `name`: `size` (width, height, depth), its dimension, DXGI format,
/// levels and element stride, its pixels at `pixels` bytes into the physical section.
#[allow(clippy::too_many_arguments)]
pub(super) fn texture_into(
    img: &mut Image,
    name: &str,
    size: [u16; 3],
    dimension: u8,
    format: u8,
    mips: u8,
    stride: u16,
    pixels: (usize, usize),
) -> usize {
    let t = img.alloc(0x70);
    img.u32(t + 0x08, (pixels.1 / usize::from(stride)) as u32);
    img.u16(t + 0x0C, stride);
    img.u16(t + 0x0E, 8);
    img.u32(t + 0x10, 0x980);
    img.phys(t + 0x18, pixels.0);
    img.ptr(t + 0x28, t + 0x50);
    let name = name_into(img, name);
    img.ptr(t + 0x30, name);
    for (i, side) in size.iter().enumerate() {
        img.u16(t + 0x38 + 2 * i, *side);
    }
    img.bytes[t + 0x3E] = dimension;
    img.bytes[t + 0x3F] = format;
    img.bytes[t + 0x40] = 5;
    img.bytes[t + 0x42] = mips;
    img.u16(t + 0x46, 1);
    img.u32(t + 0x4C, 2);
    t
}

/// The index bits of a volume tile of 2- and of 8-byte elements, lowest first, as the layout states them.
const VOLUME_2: &str = "x0 z0 y0 z1 y1 x1 z2 y2 x2 z3 y3";
const VOLUME_8: &str = "x0 z0 y0 x1 z1 y1 x2 z2 y2";

/// Element (`x`, `y`, `z`)'s index in a volume tile whose index bits, lowest first, are `pattern`.
fn volume_index(pattern: &str, x: usize, y: usize, z: usize) -> usize {
    (pattern.split(' ').enumerate())
        .map(|(i, bit)| {
            let coordinate = [x, y, z][usize::from(bit.as_bytes()[0] - b'x')];
            ((coordinate >> (bit.as_bytes()[1] - b'0')) & 1) << i
        })
        .sum()
}

#[test]
fn a_texture_dictionary_reads_each_texture_by_name_from_the_physical_section() {
    let mut phys = vec![0u8; 0x6000];
    // 128×64 BC1 of two levels: the tail tile, mip1 at its slot 0x800, then mip0's one tile.
    phys[..0x1000].fill(0xBB);
    phys[0x1000..0x2000].fill(0xAA);
    for z in 0..16 {
        for y in 0..16 {
            for x in 0..16 {
                // A 16×16×16 R8G8 volume in two 8×16×16 tiles: a format measured in volumes only.
                let at = 0x2000 + x / 8 * 0x1000 + 2 * volume_index(VOLUME_2, x, y, z);
                phys[at..at + 2].copy_from_slice(&[x as u8, (y << 4 | z) as u8]);
                // An 8×8×8 RGBA16F volume in one tile.
                if x < 8 && y < 8 && z < 8 {
                    let at = 0x4000 + 8 * volume_index(VOLUME_8, x, y, z);
                    phys[at..at + 4].copy_from_slice(&[x as u8, y as u8, z as u8, 1]);
                }
            }
        }
    }
    let mut img = Image::default();
    let root = img.alloc(0x40);
    let bc1 = texture_into(&mut img, "Trophy", [128, 64, 1], 1, 71, 2, 8, (0, 0x2000));
    let r8g8 = texture_into(&mut img, "fog", [16, 16, 16], 3, 49, 1, 2, (0x2000, 0x2000));
    let lut = texture_into(&mut img, "lut", [8, 8, 8], 3, 10, 1, 8, (0x4000, 0x1000));
    let wrong = texture_into(&mut img, "wrong", [4, 4, 1], 1, 71, 1, 8, (0x5000, 0x1000));
    let mut entries = [
        (name_hash32(b"trophy"), bc1),
        (name_hash32(b"fog"), r8g8),
        (name_hash32(b"lut"), lut),
        (name_hash32(b"other"), wrong),
    ];
    root_over(&mut img, root, &mut entries);
    let dict = read_dictionary(&img.bytes, Some(&phys)).expect("the dictionary reads");
    let entry = |code: u32| {
        let (_, entry) = dict
            .entries
            .iter()
            .find(|(c, _)| *c == code)
            .expect("listed");
        entry
    };

    let Ok(Entry::Texture(trophy)) = entry(name_hash32(b"trophy")) else {
        panic!("a texture");
    };
    assert_eq!(trophy.name, "Trophy");
    assert_eq!(
        (trophy.width, trophy.height, trophy.mip_levels),
        (128, 64, 2)
    );
    let texture = trophy.texture.as_ref().expect("its pixels read");
    assert_eq!((texture.levels, texture.faces), (2, 1));
    let mut want = vec![0xAA; 32 * 16 * 8];
    want.extend([0xBB; 16 * 8 * 8]);
    assert!(
        texture.pixels == want,
        "mip0 last, mip1 in the tail tile first"
    );

    let Ok(Entry::Texture(fog)) = entry(name_hash32(b"fog")) else {
        panic!("a texture");
    };
    let fog = fog.texture.as_ref().expect("a 2-byte volume reads");
    assert_eq!(
        (fog.faces, fog.format.dxgi()),
        (16, crate::codec::texture::DxgiFormat::R8G8Unorm)
    );
    for (x, y, z) in [(0, 0, 0), (9, 2, 7), (15, 13, 1), (3, 15, 15)] {
        let at = 2 * ((z * 16 + y) * 16 + x);
        assert_eq!(fog.pixels[at..at + 2], [x as u8, (y << 4 | z) as u8]);
    }

    let Ok(Entry::Texture(lut)) = entry(name_hash32(b"lut")) else {
        panic!("a texture");
    };
    let volume = lut
        .texture
        .as_ref()
        .expect("a one-level 8-byte volume reads");
    assert_eq!(volume.faces, 8);
    for (x, y, z) in [(0, 0, 0), (5, 2, 7), (7, 7, 1)] {
        let at = 8 * ((z * 8 + y) * 8 + x);
        assert_eq!(volume.pixels[at..at + 4], [x as u8, y as u8, z as u8, 1]);
    }

    assert!(matches!(
        entry(name_hash32(b"other")),
        Err(HeaderlessError::Disagree { .. })
    ));
}
