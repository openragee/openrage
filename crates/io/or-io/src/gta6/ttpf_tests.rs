//! Packs written here from the documented layout, read back.

use std::io::Write;

use super::*;
use crate::codec::texture::decode_level;

fn format(code: u16) -> Format {
    Format::of_code(code).expect("a measured format")
}

/// The in-tile element-index bits, lowest first, as the layout states them.
const TILES_64K_8: &str = "x0 y0 x1 x2 y1 y2 x3 y3 x4 y4 x5 y5 x6";
const TILES_64K_16: &str = "x0 y0 x1 y1 y2 x2 y3 x3 y4 x4 y5 x5";
const TILES_4K_8: &str = "x0 y0 y1 x1 x2 y2 x3 y3 x4";
const TILES_4K_16: &str = "y0 y1 x0 x1 y2 x2 y3 x3";
/// Where the i-th level of a packed mip tail starts in its tail tile, as the layout states it.
const SLOTS_4K_8: [usize; 7] = [0x800, 0x600, 0x500, 0x400, 0x300, 0x200, 0x100];
const SLOTS_4K_16: [usize; 6] = [0x800, 0x600, 0x500, 0x400, 0x300, 0x200];
const SLOTS_64K_8: [usize; 7] = [0x8000, 0x4000, 0x2000, 0x1000, 0x800, 0x600, 0x500];
fn bits(pattern: &str) -> Vec<(bool, usize)> {
    pattern
        .split(' ')
        .map(|bit| {
            (
                bit.starts_with('x'),
                bit[1..].parse().expect("a bit number"),
            )
        })
        .collect()
}

/// A tile's width and height in elements.
fn shape(pattern: &str) -> (usize, usize) {
    let bits = bits(pattern);
    let xs = bits.iter().filter(|(is_x, _)| *is_x).count();
    (1 << xs, 1 << (bits.len() - xs))
}

/// Element (`x`, `y`)'s index inside its tile under `pattern`.
fn index(pattern: &str, x: usize, y: usize) -> usize {
    let (tile_w, tile_h) = shape(pattern);
    bits(pattern)
        .iter()
        .enumerate()
        .map(|(i, &(is_x, bit))| {
            let coordinate = if is_x { x % tile_w } else { y % tile_h };
            ((coordinate >> bit) & 1) << i
        })
        .sum()
}

/// `linear` blocks laid out in tiles, tile by tile row-major, each tile in `pattern`'s order.
fn tile(linear: &[u8], width: usize, height: usize, element: usize, pattern: &str) -> Vec<u8> {
    let (tile_w, tile_h) = shape(pattern);
    let tile_bytes = tile_w * tile_h * element;
    let (across, down) = (width.div_ceil(tile_w), height.div_ceil(tile_h));
    let mut out = vec![0xEE; across * down * tile_bytes];
    for y in 0..height {
        for x in 0..width {
            let at =
                ((y / tile_h) * across + x / tile_w) * tile_bytes + index(pattern, x, y) * element;
            out[at..at + element].copy_from_slice(&linear[(y * width + x) * element..][..element]);
        }
    }
    out
}

/// A zero tail tile holding each level of `levels` (linear elements, width, height) at its slot.
fn tail(
    levels: &[(Vec<u8>, usize, usize)],
    slots: &[usize],
    element: usize,
    pattern: &str,
) -> Vec<u8> {
    let (tile_w, tile_h) = shape(pattern);
    let mut out = vec![0; tile_w * tile_h * element];
    for ((linear, width, height), slot) in levels.iter().zip(slots) {
        for y in 0..*height {
            for x in 0..*width {
                let at = slot + index(pattern, x, y) * element;
                out[at..at + element]
                    .copy_from_slice(&linear[(y * width + x) * element..][..element]);
            }
        }
    }
    out
}

/// Blocks that differ at every position: the texture's seed and the block's coordinates.
fn blocks(width: usize, height: usize, element: usize, seed: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let mut block = vec![seed; element];
            block[1..3].copy_from_slice(&(x as u16).to_le_bytes());
            block[3..5].copy_from_slice(&(y as u16).to_le_bytes());
            out.extend(block);
        }
    }
    out
}

/// The colour of BC1 block (`x`, `y`) of `level`: red from x, green from y, blue from the level.
fn rgb565(x: usize, y: usize, level: usize) -> u16 {
    ((x & 31) << 11 | (y & 63) << 5 | (x >> 5 | level << 4)) as u16
}

/// BC1 blocks of one colour each: both endpoints the colour, every index 0.
fn solid_bc1(width: usize, height: usize, level: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let colour = rgb565(x, y, level).to_le_bytes();
            out.extend([colour[0], colour[1], colour[0], colour[1], 0, 0, 0, 0]);
        }
    }
    out
}

enum Body {
    Stored(Vec<u8>),
    Zlib(Vec<u8>),
    Coded {
        kind: u8,
        decoded: u64,
    },
    /// `stored` as the body of codec kind `kind`, decoding to `decoded` bytes.
    Packed {
        kind: u8,
        stored: Vec<u8>,
        decoded: u64,
    },
}

struct Spec {
    width: u32,
    height: u32,
    code: u16,
    tile_mode: u8,
    mips: u8,
    dimension: u8,
    slices: u16,
    /// The row-size code of each of the first four rows.
    codes: [u8; 4],
    bodies: Vec<Body>,
}

/// The directory key texture `k` of a built pack carries.
fn key_of(k: usize) -> u64 {
    0x0123_4567_89AB_0000 + k as u64
}

/// A pack of `specs`, laid out as the container and directory are measured to be.
fn build(specs: &[Spec]) -> Vec<u8> {
    build_padded(specs, 0)
}

/// [`build`] with `pad` zero bytes after the directory, which row 0's pad states.
fn build_padded(specs: &[Spec], pad: usize) -> Vec<u8> {
    let rows_n = 2 + specs.iter().map(|s| s.bodies.len()).sum::<usize>();
    let table_end = 16 + 8 * rows_n;
    let directory_at = table_end.next_multiple_of(0x100);
    let pool = 0x40;
    let directory_len = (16 + 32 * specs.len() + pool).next_multiple_of(0x1000);
    let mut file = vec![0u8; directory_at + directory_len + pad];
    file[directory_at..directory_at + 4].copy_from_slice(b"ETPF");
    file[directory_at + 4..directory_at + 8].copy_from_slice(&0x27Au32.to_le_bytes());
    file[directory_at + 8..directory_at + 12].copy_from_slice(&(specs.len() as u32).to_le_bytes());
    file[directory_at + 12..directory_at + 16].copy_from_slice(&(pool as u32).to_le_bytes());
    let keys = directory_at + 16 + 16 * specs.len();
    file[keys + 8 * specs.len()..keys + 16 * specs.len() + pool].fill(0xA5);
    for k in 0..specs.len() {
        file[keys + 8 * k..keys + 8 * k + 8].copy_from_slice(&key_of(k).to_le_bytes());
    }

    let mut rows: Vec<(u64, u8, u64, u64)> = vec![(directory_at as u64, 0, 0, pad as u64)];
    let mut va = directory_len as u64;
    for (k, spec) in specs.iter().enumerate() {
        let entry = directory_at + 16 + 16 * k;
        let packed = (0..4).fold(0u64, |p, j| p | u64::from(spec.codes[j]) << (5 * j));
        let words = [
            (spec.width - 1) | (spec.height - 1) << 14 | u32::from(spec.mips) << 28,
            u32::from(spec.code)
                | u32::from(spec.slices - 1) << 10
                | u32::from(spec.dimension) << 21
                | u32::from(spec.tile_mode) << 24,
            (va >> 12) as u32 | (packed as u32) << 21,
            (packed >> 11) as u32,
        ];
        for (i, word) in words.iter().enumerate() {
            file[entry + 4 * i..entry + 4 * i + 4].copy_from_slice(&word.to_le_bytes());
        }
        for body in &spec.bodies {
            let (kind, stored, decoded) = match body {
                Body::Stored(bytes) => (0, bytes.clone(), bytes.len() as u64),
                Body::Zlib(bytes) => {
                    let mut z =
                        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
                    z.write_all(bytes).expect("zlib");
                    (8, z.finish().expect("zlib"), bytes.len() as u64)
                }
                Body::Coded { kind, decoded } => (*kind, vec![0x31; 0x234], *decoded),
                Body::Packed {
                    kind,
                    stored,
                    decoded,
                } => (*kind, stored.clone(), *decoded),
            };
            let offset = file.len();
            file.extend(&stored);
            file.resize(file.len().next_multiple_of(0x100), 0);
            let pad = file.len() - offset - stored.len();
            rows.push((offset as u64, kind, va, pad as u64));
            va += decoded;
        }
    }
    let (_, kind, _, pad) = rows[rows.len() - 1];
    rows.push((file.len() as u64, kind, va, pad));

    file[..4].copy_from_slice(b"RDS5");
    file[4..8].copy_from_slice(&(rows_n as u32).to_le_bytes());
    file[8..12].copy_from_slice(&(va as u32).to_le_bytes());
    file[12] = (va >> 32) as u8;
    file[15] = 0x16;
    for (i, &(offset, kind, va, pad)) in rows.iter().enumerate() {
        let page = va >> 12;
        let lo = (offset >> 8) as u32 | u32::from(kind) << 26 | ((page & 3) as u32) << 30;
        let hi = (page >> 2) as u32 | (pad as u32) << 20;
        file[16 + 8 * i..20 + 8 * i].copy_from_slice(&lo.to_le_bytes());
        file[20 + 8 * i..24 + 8 * i].copy_from_slice(&hi.to_le_bytes());
    }
    file
}

fn spec(width: u32, height: u32, code: u16, tile_mode: u8, mips: u8, bodies: Vec<Body>) -> Spec {
    Spec {
        width,
        height,
        code,
        tile_mode,
        mips,
        dimension: 1,
        slices: 1,
        codes: [0; 4],
        bodies,
    }
}

/// `levels` levels of linear elements for a `width` by `height`-element top mip, each from `make`.
fn chain_of(
    levels: usize,
    width: usize,
    height: usize,
    make: impl Fn(usize, usize, usize) -> Vec<u8>,
) -> Vec<(Vec<u8>, usize, usize)> {
    (0..levels)
        .map(|level| {
            let (w, h) = ((width >> level).max(1), (height >> level).max(1));
            (make(w, h, level), w, h)
        })
        .collect()
}

fn concat(levels: &[(Vec<u8>, usize, usize)]) -> Vec<u8> {
    levels
        .iter()
        .flat_map(|(bytes, ..)| bytes)
        .copied()
        .collect()
}

/// Four textures, one per BC tile pattern, and the linear blocks each should read back as.
///
/// Texture 0 is BC1 in 4 KiB tiles: mip0 stored, then one zlib body of a tail tile and mip1. The
/// tail holds mips 2 to 6 at their slots, which its nibble counts, and leaves the slots of mips 7
/// and 8 zero.
fn textures() -> (Vec<Spec>, Vec<Vec<u8>>) {
    let bc1 = chain_of(7, 64, 32, solid_bc1);
    let mut lower = tail(&bc1[2..], &SLOTS_4K_8, 8, TILES_4K_8);
    lower.extend(tile(&bc1[1].0, 32, 16, 8, TILES_4K_8));
    let bc7 = blocks(128, 64, 16, 7);
    let bc5 = blocks(32, 16, 16, 5);
    let bc4 = blocks(150, 75, 8, 4);
    let specs = vec![
        spec(
            256,
            128,
            0x239,
            1,
            6,
            vec![
                Body::Zlib(lower),
                Body::Stored(tile(&bc1[0].0, 64, 32, 8, TILES_4K_8)),
            ],
        ),
        spec(
            512,
            256,
            0x310,
            0,
            1,
            vec![Body::Zlib(tile(&bc7, 128, 64, 16, TILES_64K_16))],
        ),
        spec(
            128,
            64,
            0x298,
            2,
            1,
            vec![Body::Stored(tile(&bc5, 32, 16, 16, TILES_4K_16))],
        ),
        spec(
            600,
            300,
            0x280,
            0,
            1,
            vec![Body::Zlib(tile(&bc4, 150, 75, 8, TILES_64K_8))],
        ),
    ];
    (specs, vec![concat(&bc1), bc7, bc5, bc4])
}

/// Eight 16384×16384 R16F textures of one 512 MiB body each, of a codec nothing reads, then
/// [`textures`]'s BC5 texture past 4 GiB of the virtual space.
fn past_4_gib() -> (Vec<Spec>, Vec<u8>) {
    let mut specs: Vec<Spec> = (0..8)
        .map(|_| {
            let body = Body::Coded {
                kind: 3,
                decoded: 1 << 29,
            };
            spec(16384, 16384, 0x1B1, 0, 1, vec![body])
        })
        .collect();
    let (mut small, mut expected) = textures();
    specs.push(small.remove(2));
    (specs, expected.remove(2))
}

fn written(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let path = dir.path().join("pack.ttpf");
    std::fs::write(&path, bytes).expect("written");
    (dir, path)
}

fn open(bytes: &[u8]) -> (tempfile::TempDir, Result<TexturePack, TtpfError>) {
    let (dir, path) = written(bytes);
    (dir, TexturePack::open(&path))
}

fn pack_of(specs: &[Spec]) -> (tempfile::TempDir, TexturePack) {
    let (dir, pack) = open(&build(specs));
    (dir, pack.expect("the pack opens"))
}

#[test]
fn every_texture_reads_back_to_the_blocks_it_was_tiled_from() {
    let (specs, expected) = textures();
    let (_dir, pack) = pack_of(&specs);
    assert!(pack.is_complete());
    assert_eq!(pack.header.row_count as usize, pack.rows.len());
    assert_eq!(pack.role(0), Some(RowRole::Directory));
    assert_eq!(pack.role(1), Some(RowRole::Body));
    assert_eq!(pack.role(pack.rows.len() - 1), Some(RowRole::Sentinel));
    assert_eq!(pack.role(pack.rows.len()), None);
    assert_eq!(pack.rows_of(0), Some(1..3));

    for (index, expected) in expected.iter().enumerate() {
        let texture = pack.texture(index).expect("the texture reads");
        assert_eq!(pack.entries[index].key, key_of(index));
        assert_eq!(
            (texture.format, texture.faces),
            (format(specs[index].code), 1)
        );
        assert_eq!(
            (texture.width, texture.height),
            (specs[index].width, specs[index].height)
        );
        assert!(texture.pixels == *expected, "texture {index}'s blocks");
    }
    let bc1 = pack.texture(0).expect("reads");
    assert_eq!(
        bc1.levels, 7,
        "mip 1 and the tail's mips 2 to 6 are the six levels row 0's nibble counts"
    );

    let expand = |value: u16, max: u16| {
        ((u32::from(value) * 255 + u32::from(max) / 2) / u32::from(max)) as u8
    };
    for level in 0..7 {
        let image = decode_level(&bc1, level).expect("decodes");
        for (y, x) in [(0, 0), (5, 9), (13, 63)] {
            if x >= image.width.div_ceil(4) as usize || y >= image.height.div_ceil(4) as usize {
                continue;
            }
            let c = rgb565(x, y, level as usize);
            let want = [
                expand(c >> 11, 31),
                expand((c >> 5) & 63, 63),
                expand(c & 31, 31),
                255,
            ];
            let (px, py) = (4 * x as u32, 4 * y as u32);
            assert_eq!(
                image.get_pixel(px, py),
                want,
                "mip {level} block ({x}, {y})"
            );
        }
    }
}

#[test]
fn a_texture_past_4_gib_of_the_virtual_space_reads() {
    let (specs, expected) = past_4_gib();
    let (_dir, pack) = pack_of(&specs);
    assert!(pack.header.virtual_size > u64::from(u32::MAX));
    assert!(
        pack.entries[8].page > 0xF_FFFF,
        "texture 8's page needs bit 20"
    );
    assert!(pack.texture(8).expect("reads").pixels == expected);
    assert!(matches!(
        pack.texture(0),
        Err(TtpfError::UnidentifiedCodec { kind: 3, .. })
    ));
}

#[test]
fn a_texture_wholly_in_its_tail_reads_from_its_slots_unless_it_is_a_lone_level() {
    // 8×8 BC1 is 2×2 blocks, then three mips of one block each.
    let bc1 = chain_of(4, 2, 2, solid_bc1);
    let slotted = || vec![Body::Stored(tail(&bc1, &SLOTS_4K_8, 8, TILES_4K_8))];
    let (_dir, pack) = pack_of(&[spec(8, 8, 0x238, 1, 4, slotted())]);
    let texture = pack.texture(0).expect("reads");
    assert_eq!((texture.levels, &texture.pixels), (4, &concat(&bc1)));

    let lone = || vec![Body::Stored(tile(&bc1[0].0, 2, 2, 8, TILES_4K_8))];
    for mips in [0, 1] {
        let (_dir, pack) = pack_of(&[spec(8, 8, 0x238, 1, mips, lone())]);
        let texture = pack.texture(0).expect("a lone level reads");
        assert_eq!((texture.levels, &texture.pixels), (1, &bc1[0].0));
    }

    let bc7 = chain_of(5, 4, 4, |w, h, level| blocks(w, h, 16, 1 + level as u8));
    let body = vec![Body::Zlib(tail(&bc7, &SLOTS_4K_16, 16, TILES_4K_16))];
    let (_dir, pack) = pack_of(&[spec(16, 16, 0x311, 2, 5, body)]);
    let texture = pack.texture(0).expect("reads");
    assert_eq!((texture.levels, &texture.pixels), (5, &concat(&bc7)));

    let two_tiles = slotted().into_iter().chain(lone()).collect();
    let (_dir, pack) = pack_of(&[spec(8, 8, 0x238, 1, 4, two_tiles)]);
    for refused in [pack.texture(0).map(|_| ()), pack.check(0)] {
        assert!(
            matches!(refused, Err(TtpfError::Malformed(_))),
            "two tiles are no chain of an 8×8 texture: {refused:?}"
        );
    }
}

#[test]
fn a_zlib_stream_with_a_missing_piece_is_refused() {
    let (specs, _) = textures();
    let mut bytes = build(&specs);
    let (_dir, pack) = pack_of(&specs);
    let row = pack.rows_of(1).expect("rows").start;
    let at = pack.rows[row].offset as usize + 0x400;
    bytes[at..at + 0x800].fill(0);
    let (_dir, holed) = open(&bytes);
    assert!(matches!(
        holed.expect("opens").texture(1),
        Err(TtpfError::Inflate { row: r, .. }) if r == row
    ));
}

#[test]
fn a_sparse_file_of_full_length_is_not_complete() {
    let zeros = 0x20000;
    let bytes = build(&[spec(
        512,
        256,
        0x238,
        0,
        1,
        vec![Body::Stored(vec![0; zeros])],
    )]);
    let (dir, path) = written(&bytes);
    assert!(TexturePack::open(&path).expect("opens").is_complete());

    // The same bytes with the last body unallocated, as a piece a download has not written is.
    let sparse = dir.path().join("sparse.ttpf");
    let file = std::fs::File::create(&sparse).expect("created");
    (&file)
        .write_all(&bytes[..bytes.len() - zeros])
        .expect("written");
    #[cfg(windows)]
    assert!(
        std::process::Command::new("fsutil")
            .args(["sparse", "setflag"])
            .arg(&sparse)
            .status()
            .is_ok_and(|status| status.success()),
        "fsutil marks the file sparse"
    );
    file.set_len(bytes.len() as u64).expect("lengthened");
    drop(file);
    assert_eq!(std::fs::read(&sparse).expect("read"), bytes);
    let pack = TexturePack::open(&sparse).expect("opens");
    assert_eq!(pack.size_on_disk(), bytes.len() as u64);
    assert!(!pack.is_complete());
}

#[path = "ttpf_envelope_tests.rs"]
mod envelope;

#[path = "ttpf_write_tests.rs"]
mod write;

#[path = "ttpf_volume_tests.rs"]
mod volumes;

#[path = "ttpf_relayout_tests.rs"]
mod relayout;

#[path = "ttpf_slice_tests.rs"]
mod slice_replace;

#[path = "ttpf_bcpack_tests.rs"]
mod coder;

#[cfg(feature = "authoring")]
#[path = "ttpf_author_tests.rs"]
mod author;
#[path = "ttpf_calibrate_tests.rs"]
mod calibrated;
