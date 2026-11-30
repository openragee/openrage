//! One directory behind both envelopes: packs built here with a row table and with none.

use super::*;

/// The directory's file offset, from row 0 of the table.
fn directory_of(bytes: &[u8]) -> usize {
    (u32::from_le_bytes(bytes[16..20].try_into().expect("a row")) & 0xFF_FFFF) as usize * 0x100
}

/// The plain twin of [`build`]'s pack of `specs`: its directory, stating `letter`, then each body
/// as it decodes, so that a file offset is a virtual address.
fn build_plain(specs: &[Spec], letter: u8) -> Vec<u8> {
    let rows = build(specs);
    let at = directory_of(&rows);
    let len = (16 + 32 * specs.len() + 0x40).next_multiple_of(0x1000);
    let mut image = rows[at..at + len].to_vec();
    image[4] = letter;
    for body in specs.iter().flat_map(|spec| &spec.bodies) {
        match body {
            Body::Stored(bytes) | Body::Zlib(bytes) => image.extend(bytes),
            _ => panic!("a body through the coder has no plain form here"),
        }
    }
    image
}

fn plain_of(specs: &[Spec]) -> (tempfile::TempDir, TexturePack) {
    let (dir, pack) = open(&build_plain(specs, b'p'));
    (dir, pack.expect("a file that starts with ETPF opens"))
}

#[test]
fn the_image_reads_the_same_bytes_through_both_envelopes() {
    let (specs, _) = textures();
    let image = build_plain(&specs, b'p');
    let (_dir, rows) = pack_of(&specs);
    let (_dir, plain) = plain_of(&specs);
    let size = image.len() as u64;
    assert_eq!(
        (rows.header.virtual_size, plain.header.virtual_size),
        (size, size)
    );
    // Texture 0 is a zlib row then a stored one: a span from inside the first to inside the
    // second, off every page. Bytes 8 to 16 are the directory's count and pool.
    let first = rows.range_of(0).expect("a range");
    let across = (first.start + 0x123, first.end - first.start - 0x456);
    let whole = (0..specs.len()).map(|index| {
        let range = rows.range_of(index).expect("a range");
        (range.start, range.end - range.start)
    });
    for (at, len) in whole.chain([across, (8, 8), (size, 0)]) {
        let expected = &image[at as usize..(at + len) as usize];
        assert!(
            rows.image(at, len).expect("the rows decode") == expected,
            "rows at {at:#x}"
        );
        assert!(
            plain.image(at, len).expect("the file reads") == expected,
            "plain at {at:#x}"
        );
    }
    for pack in [&rows, &plain] {
        assert!(matches!(
            pack.image(size - 1, 2),
            Err(TtpfError::ImageRange { .. })
        ));
    }
}

#[test]
fn a_file_of_neither_magic_is_refused_naming_both() {
    let mut bytes = build_plain(&textures().0, b'p');
    bytes[..4].copy_from_slice(b"NOPE");
    let (_dir, other) = open(&bytes);
    let refused = other.expect_err("neither magic");
    assert!(matches!(
        refused,
        TtpfError::NotATexturePack([b'N', b'O', b'P', b'E'])
    ));
    let said = refused.to_string();
    assert!(said.contains("RDS5") && said.contains("ETPF"), "{said}");
}
/// A texture's pixels cut into its levels, top first.
fn levels_of(texture: &Texture) -> Vec<Vec<u8>> {
    let (side, bytes) = (
        texture.format.element_side(),
        texture.format.element_bytes(),
    );
    let mut rest = texture.pixels.as_slice();
    (0..texture.levels)
        .map(|level| {
            let across = |pixels: u32| (pixels >> level).max(1).div_ceil(side) as usize;
            let (level, after) =
                rest.split_at(across(texture.width) * across(texture.height) * bytes);
            rest = after;
            level.to_vec()
        })
        .collect()
}

/// Install-gated: over a PlayStation 5 build's packs, a 2D texture replaced by itself is written as
/// the bytes its file holds, which holds the writer's placing to the reader's on the real layouts.
#[test]
fn a_2d_texture_of_a_playstation_5_build_replaced_by_itself_changes_no_byte() {
    /// The largest range read, and the most textures tried in one pack.
    const LARGEST: u64 = 16 << 20;
    const IN_A_PACK: usize = 48;
    let root = std::env::var_os("OPENRAGE_GTA6_BUILD")
        .map(PathBuf::from)
        .filter(|root| root.join("eboot.bin").is_file());
    let Some(root) = root else {
        or_test_support::skip_install(
            "a PlayStation 5 texture replaced by itself",
            format_args!("set OPENRAGE_GTA6_BUILD to a PlayStation 5 build"),
        );
        return;
    };
    let (mut packs, mut folders) = (Vec::new(), vec![root]);
    while let Some(folder) = folders.pop() {
        for path in (std::fs::read_dir(&folder).into_iter().flatten().flatten()).map(|e| e.path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "ttpf") {
                packs.push(path);
            }
        }
    }
    packs.sort();
    let (mut same, mut differs) = (0usize, Vec::new());
    let mut refused: std::collections::BTreeMap<String, usize> = Default::default();
    for path in &packs {
        let mut pack = TexturePack::open(path).expect("a pack of the build opens");
        assert_eq!(pack.envelope(), Envelope::Plain, "{}", path.display());
        let step = (pack.entries.len() / IN_A_PACK).max(1);
        for index in (0..pack.entries.len()).step_by(step) {
            let entry = pack.entries[index];
            let Some(range) = pack.range_of(index) else {
                continue;
            };
            let len = range.end - range.start;
            if !matches!((entry.dimension, entry.slices), (1 | 5, 1)) || len > LARGEST {
                continue;
            }
            let Ok(texture) = pack.texture(index) else {
                *refused.entry("does not read".into()).or_default() += 1;
                continue;
            };
            // A signed BC6H texture reads as floats, which are not the elements a replacement takes.
            if texture.format.dxgi() == crate::codec::texture::DxgiFormat::Bc6hSf16 {
                continue;
            }
            let was = pack.image(range.start, len).expect("its range reads");
            match pack.replace_levels(index, &levels_of(&texture)) {
                Ok(()) if pack.image(range.start, len).expect("its range reads") == was => {
                    same += 1
                }
                Ok(()) => differs.push(format!("{} texture {index}", path.display())),
                Err(e) => {
                    *refused
                        .entry(e.to_string().chars().take(60).collect())
                        .or_default() += 1
                }
            }
            *pack.replaced_mut() = Replaced::default();
        }
    }
    println!(
        "{} packs: {same} textures written as the file holds them, {} differ, refused {refused:?}",
        packs.len(),
        differs.len()
    );
    assert!(differs.is_empty(), "{:?}", &differs[..differs.len().min(8)]);
    assert!(same > 0, "no 2D texture of the build was replaced");
}
