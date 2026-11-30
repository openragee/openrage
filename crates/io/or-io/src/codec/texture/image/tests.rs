#[cfg(feature = "gta5")]
use super::super::TextureSource;
use super::*;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn fill(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            let n = chunk.len();
            chunk.copy_from_slice(&bytes[..n]);
        }
    }
}

#[derive(Default, Debug)]
struct Delta {
    max: [u8; 4],
}

impl Delta {
    fn accumulate(&mut self, a: &RgbaImage, b: &RgbaImage) {
        for (pa, pb) in a
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.data.as_chunks::<4>().0.iter())
        {
            for c in 0..4 {
                let d = pa[c].abs_diff(pb[c]);
                if d > self.max[c] {
                    self.max[c] = d;
                }
            }
        }
    }

    fn max_rgb(&self) -> u8 {
        self.max[0].max(self.max[1]).max(self.max[2])
    }
}

fn random_blocks(rng: &mut Rng, width: u32, height: u32, block_bytes: usize) -> Vec<u8> {
    let blocks = (width.div_ceil(4) * height.div_ceil(4)) as usize;
    let mut data = vec![0u8; blocks * block_bytes];
    rng.fill(&mut data);
    data
}

const RGB_BUDGET: u8 = 2;

const VALUE_BUDGET: u8 = 1;

fn oracle(
    decoder: impl Fn(&[u8], usize, usize, &mut [u32]) -> core::result::Result<(), &'static str>,
    data: &[u8],
    width: u32,
    height: u32,
) -> RgbaImage {
    let mut image = RgbaImage::new(width, height);
    decode_packed_bgra(data, width, height, &mut image, "oracle", decoder).unwrap();
    image
}

#[test]
fn gate2_bc1_matches_the_independent_oracle() {
    let mut rng = Rng::new(0xA1A1_A1A1);
    let data = random_blocks(&mut rng, 64, 64, 8);

    let theirs = oracle(texture2ddecoder::decode_bc1a, &data, 64, 64);
    let ours = decode_texture_data(GrcTextureFormat::DXT1, 64, 64, &data).unwrap();

    let mut delta = Delta::default();
    delta.accumulate(&ours, &theirs);
    println!("BC1 vs texture2ddecoder: max RGB {}", delta.max_rgb());

    assert!(delta.max_rgb() <= RGB_BUDGET);
    assert_eq!(delta.max[3], 0, "alpha must agree exactly");
}

#[test]
fn gate2_every_bc7_mode_matches_the_oracle() {
    for mode in 0..8u32 {
        let mut rng = Rng::new(0x0BC7_0000 | mode as u64);
        let mut data = vec![0u8; 16 * 16];
        for block in data.chunks_mut(16) {
            rng.fill(block);
            let clear_low = !(((1u32 << (mode + 1)) - 1) as u8);
            block[0] = (block[0] & clear_low) | (1u8 << mode);
        }

        let theirs = oracle(texture2ddecoder::decode_bc7, &data, 16, 16);
        let ours = decode_texture_data(GrcTextureFormat::BC7, 16, 16, &data).unwrap();
        assert_eq!(ours.data, theirs.data, "BC7 mode {mode} decoders disagree");
    }
}

#[test]
fn gate2_bc4_and_bc5_match_the_independent_oracle() {
    let mut rng = Rng::new(0xC4C5_C4C5);

    let bc4 = random_blocks(&mut rng, 32, 32, 8);
    let theirs = oracle(texture2ddecoder::decode_bc4, &bc4, 32, 32);
    let ours = decode_texture_data(GrcTextureFormat::DXT5A, 32, 32, &bc4).unwrap();
    for (o, t) in ours
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(theirs.data.as_chunks::<4>().0.iter())
    {
        assert!(
            o[0].abs_diff(t[0]) <= VALUE_BUDGET,
            "BC4 red channel disagrees: {} vs {}",
            o[0],
            t[0]
        );
    }

    let bc5 = random_blocks(&mut rng, 32, 32, 16);
    let theirs = oracle(texture2ddecoder::decode_bc5, &bc5, 32, 32);
    let ours = decode_texture_data(GrcTextureFormat::DXN, 32, 32, &bc5).unwrap();
    for (o, t) in ours
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(theirs.data.as_chunks::<4>().0.iter())
    {
        assert!(
            o[0].abs_diff(t[0]) <= VALUE_BUDGET && o[1].abs_diff(t[1]) <= VALUE_BUDGET,
            "BC5 red/green disagree: {:?} vs {:?}",
            [o[0], o[1]],
            [t[0], t[1]]
        );
    }
}

#[test]
fn gate2_bc2_bc3_oracle_exclusion_is_earned() {
    // c0 = 0x0000 (black), c1 = 0xF800 (red), so c0 < c1 and the
    // BC1 rule would read index 3 as transparent black; inside BC3 the colour
    // block is always four-colour, so index 3 is two thirds of red.
    let mut block = [0u8; 16];
    block[..8].fill(0xFF);
    block[8..10].copy_from_slice(&0x0000u16.to_le_bytes());
    block[10..12].copy_from_slice(&0xF800u16.to_le_bytes());
    block[12..16].fill(0xFF);

    let ours = decode_texture_data(GrcTextureFormat::DXT5, 4, 4, &block).unwrap();
    let theirs = oracle(texture2ddecoder::decode_bc3, &block, 4, 4);

    let ours_px = ours.get_pixel(0, 0);
    assert!(
        ours_px[0] > 140 && ours_px[0] < 190,
        "expected 2/3 of full red, got {ours_px:?}"
    );

    let theirs_px = theirs.get_pixel(0, 0);
    assert_eq!(
        [theirs_px[0], theirs_px[1], theirs_px[2]],
        [0, 0, 0],
        "texture2ddecoder no longer diverges on BC3 — re-evaluate whether it \
         can rejoin the oracle set"
    );
}

#[cfg(feature = "gta5")]
fn corpus_root() -> std::path::PathBuf {
    std::env::var("OPENRAGE_TEXTURE_CORPUS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| or_test_support::fixtures_root(env!("CARGO_MANIFEST_DIR")))
}

#[test]
#[cfg(feature = "gta5")]
fn gate4_real_textures_stay_within_budget() {
    let root = corpus_root();

    if !root.exists() {
        or_test_support::skip_corpus(
            "texture corpus decode",
            format_args!("no texture corpus at {}", root.display()),
        );
        return;
    }

    let mut textures_seen = 0usize;
    let mut checked = 0usize;
    let mut worst_rgb = 0u8;
    let mut worst_value = 0u8;
    let mut offenders = Vec::new();

    for path in collect_files(&root) {
        let Some(textures) = load_textures(&path) else {
            continue;
        };

        for texture in textures {
            if !matches!(
                texture.format,
                GrcTextureFormat::DXT1
                    | GrcTextureFormat::DXT3
                    | GrcTextureFormat::DXT5
                    | GrcTextureFormat::DXT5A
                    | GrcTextureFormat::DXN
            ) {
                continue;
            }
            textures_seen += 1;

            for level in 0..texture.stored_mip_count() {
                let Some((w, h)) = texture.mip_dimensions(level) else {
                    continue;
                };
                let Some(data) = texture.mip_level_bytes(level) else {
                    continue;
                };
                let (Ok(new), Some(old)) = (
                    decode_texture_data(texture.format, w, h, data),
                    super::legacy::decode(texture.format, w, h, data),
                ) else {
                    continue;
                };

                let mut delta = Delta::default();
                delta.accumulate(&old, &new);
                checked += 1;

                let (rgb, value) = match texture.format {
                    GrcTextureFormat::DXT5A => (0, delta.max[0]),
                    GrcTextureFormat::DXN => (0, delta.max[0].max(delta.max[1])),
                    _ => (delta.max_rgb(), delta.max[3]),
                };
                worst_rgb = worst_rgb.max(rgb);
                worst_value = worst_value.max(value);

                if rgb > RGB_BUDGET || value > VALUE_BUDGET {
                    offenders.push(format!(
                        "{}:{} ({:?} mip {level} {w}x{h}) rgb {rgb} value {value}",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        texture.name,
                        texture.format
                    ));
                }
            }
        }
    }

    println!(
        "gate 4: {textures_seen} real textures ({checked} mip levels) compared from {}; \
         worst RGB delta {worst_rgb}, worst single-channel delta {worst_value}",
        root.display()
    );

    if checked == 0 {
        or_test_support::skip_corpus(
            "block-compressed texture decode",
            "corpus contained no block-compressed textures",
        );
        return;
    }
    assert!(
        offenders.is_empty(),
        "{} texture(s) exceeded the delta budget:\n  {}",
        offenders.len(),
        offenders.join("\n  ")
    );
}

#[test]
#[cfg(feature = "gta5")]
fn gate4_real_bc7_matches_the_independent_oracle() {
    let root = corpus_root();
    if !root.exists() {
        or_test_support::skip_corpus(
            "texture corpus decode",
            format_args!("no texture corpus at {}", root.display()),
        );
        return;
    }

    let mut textures_seen = 0usize;
    let mut checked = 0usize;
    let mut disagreements = Vec::new();

    for path in collect_files(&root) {
        let Some(textures) = load_textures(&path) else {
            continue;
        };

        for texture in textures {
            if texture.format != GrcTextureFormat::BC7 {
                continue;
            }
            textures_seen += 1;

            for level in 0..texture.stored_mip_count() {
                let Some((w, h)) = texture.mip_dimensions(level) else {
                    continue;
                };
                let Some(data) = texture.mip_level_bytes(level) else {
                    continue;
                };
                let Ok(ours) = decode_texture_data(GrcTextureFormat::BC7, w, h, data) else {
                    continue;
                };

                checked += 1;
                let theirs = oracle(texture2ddecoder::decode_bc7, data, w, h);
                if ours.data != theirs.data {
                    let differing = ours
                        .data
                        .iter()
                        .zip(&theirs.data)
                        .filter(|(a, b)| a != b)
                        .count();
                    disagreements.push(format!(
                        "{}:{} (mip {level} {w}x{h}) {differing} byte(s) differ",
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        texture.name
                    ));
                }
            }
        }
    }

    println!(
        "gate 4 (BC7): {textures_seen} shipped BC7 textures ({checked} mip levels) \
         cross-checked against texture2ddecoder from {}",
        root.display()
    );

    if checked == 0 {
        or_test_support::skip_corpus("BC7 texture decode", "corpus contained no BC7 textures");
        return;
    }
    assert!(
        disagreements.is_empty(),
        "{} shipped BC7 texture(s) disagree with the oracle:\n  {}",
        disagreements.len(),
        disagreements.join("\n  ")
    );
}

#[cfg(feature = "gta5")]
fn collect_files(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    or_test_support::Corpus::with_root(root, "ytd")
        .all_targets()
        .find()
}

/// A shipped texture's stored mips, as [`TextureSource`] states them.
#[cfg(feature = "gta5")]
struct Shipped {
    name: String,
    format: GrcTextureFormat,
    size: (u32, u32),
    levels: u32,
    payload: Vec<u8>,
}

#[cfg(feature = "gta5")]
impl Shipped {
    fn of(name: &str, texture: &dyn TextureSource) -> Self {
        Self {
            name: name.to_string(),
            format: texture.pixel_format(),
            size: texture.stored_size(),
            levels: texture.stored_levels(),
            payload: texture.payload().to_vec(),
        }
    }

    fn stored_mip_count(&self) -> u32 {
        self.levels
    }

    fn mip_dimensions(&self, level: u32) -> Option<(u32, u32)> {
        (level < self.levels).then(|| self.format.mip_dimensions(self.size.0, self.size.1, level))
    }

    fn mip_level_bytes(&self, level: u32) -> Option<&[u8]> {
        let (w, h) = self.size;
        (level < self.levels)
            .then(|| self.payload.get(self.format.mip_level_range(w, h, level)))
            .flatten()
    }
}

/// Every texture of a `.ytd` of either target, opened owned.
#[cfg(feature = "gta5")]
fn load_textures(path: &std::path::Path) -> Option<Vec<Shipped>> {
    Some(match crate::open(path).ok()? {
        crate::Asset::TextureDict(dict) => dict
            .entries
            .iter()
            .flatten()
            .map(|t| Shipped::of(&t.name, &**t))
            .collect(),
        #[cfg(feature = "gen9")]
        crate::Asset::TextureDictGen9(dict) => dict
            .entries
            .iter()
            .flatten()
            .map(|t| Shipped::of(&t.name, &**t))
            .collect(),
        _ => return None,
    })
}

#[test]
fn truncated_block_data_is_an_error_not_black_pixels() {
    for (format, block_bytes) in [
        (GrcTextureFormat::DXT1, 8),
        (GrcTextureFormat::DXT3, 16),
        (GrcTextureFormat::DXT5, 16),
        (GrcTextureFormat::DXT5A, 8),
        (GrcTextureFormat::DXN, 16),
        (GrcTextureFormat::BC7, 16),
    ] {
        let data = vec![0u8; block_bytes * 3];
        let err = decode_texture_data(format, 8, 8, &data).unwrap_err();
        assert!(
            matches!(err, IoError::InsufficientData { .. }),
            "{format:?} accepted truncated data: {err:?}"
        );
    }
}

#[test]
fn absurd_dimensions_are_refused_before_allocating() {
    for (w, h) in [
        (MAX_DECODE_DIMENSION + 1, 4),
        (4, MAX_DECODE_DIMENSION + 1),
        (u32::MAX, u32::MAX),
    ] {
        let err = decode_texture_data(GrcTextureFormat::DXT1, w, h, &[]).unwrap_err();
        assert!(
            matches!(err, IoError::InvalidData { .. }),
            "{w}x{h} was not refused: {err:?}"
        );
        let err = decode_texture_hdr(GrcTextureFormat::BC6, w, h, &[]).unwrap_err();
        assert!(
            matches!(err, IoError::InvalidData { .. }),
            "{w}x{h} was not refused on the HDR path: {err:?}"
        );
    }
}

#[test]
fn truncated_uncompressed_data_is_an_error() {
    let err = decode_texture_data(GrcTextureFormat::A8R8G8B8, 4, 4, &[0u8; 16]).unwrap_err();
    assert!(matches!(err, IoError::InsufficientData { .. }));
}

#[test]
fn bc6h_decodes_to_real_floats() {
    let data = vec![0u8; 16];
    let hdr = decode_texture_hdr(GrcTextureFormat::BC6, 4, 4, &data).unwrap();
    assert_eq!(hdr.data.len(), 4 * 4 * 4);
    assert!(hdr.data.iter().all(|v| v.is_finite()));
    for px in hdr.data.as_chunks::<4>().0.iter() {
        assert_eq!(px[3], 1.0);
    }
}
