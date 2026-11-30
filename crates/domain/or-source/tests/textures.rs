//! A `.ytd` becomes a `.textures.src` folder and compiles back, with no corpus staged.

mod common;

use std::fs;
use std::path::Path;

use common::*;
use or_io::codec::texture::GrcTextureFormat;

const DXT5: GrcTextureFormat = GrcTextureFormat::DXT5;

/// `bark.dds` of a 32x32 DXT5 source with its height, width and mip count words replaced.
fn dds_with(folder: &Path, width: u32, height: u32, mips: u32) {
    let path = folder.join("textures/bark.dds");
    let mut bytes = fs::read(&path).unwrap();
    bytes[12..16].copy_from_slice(&height.to_le_bytes());
    bytes[16..20].copy_from_slice(&width.to_le_bytes());
    bytes[28..32].copy_from_slice(&mips.to_le_bytes());
    fs::write(path, bytes).unwrap();
}

#[test]
fn a_dds_header_that_states_an_absurd_size_is_refused_as_data_and_never_panics() {
    let scratch = tempfile::tempdir().unwrap();
    let spec = [Spec::new("bark", DXT5, ramp(32, 32, 1))];
    let folder = extract(scratch.path(), "pack", &legacy_dictionary(&spec));
    let source = or_source::asset::Source::open(&folder).unwrap();
    let whole = fs::read(folder.join("textures/bark.dds")).unwrap();

    // The 65535 case fits 16-bit sides and still needs 2^32 bytes of DXT5.
    let cases = [
        (0x1_0000, 0x1_0000, 6),
        (0x7FFF_FFFF, 0x7FFF_FFFF, 1),
        (u32::MAX, 1, 1),
        (65535, 65535, 1),
        (32, 32, u32::MAX),
        (32, 32, 256),
        (32, 32, 7),
    ];
    for (width, height, mips) in cases {
        fs::write(folder.join("textures/bark.dds"), &whole).unwrap();
        dds_with(&folder, width, height, mips);
        let what = format!("{width}x{height} with {mips} mips");
        let compiled = std::panic::catch_unwind(|| or_source::textures::compile(&source))
            .unwrap_or_else(|_| panic!("{what} panicked"));
        let problems = compiled.expect_err(&what);
        assert_eq!(
            problems[0].file.as_deref(),
            Some("textures/bark.dds"),
            "{what}"
        );
        assert_eq!(problems[0].texture.as_deref(), Some("bark"), "{what}");
    }
}
