use or_io::gta6::Format;

use super::*;

/// A texture of one face in DXGI format `dxgi`, its levels' elements `pixels`.
fn texture(dxgi: u8, width: u32, height: u32, levels: u32, pixels: Vec<u8>) -> Texture {
    Texture {
        width,
        height,
        format: Format::of_dxgi(dxgi).expect("a measured format"),
        levels,
        faces: 1,
        pixels,
    }
}

/// `len` bytes, each its place.
fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| i as u8).collect()
}

#[test]
fn a_top_level_that_is_not_whole_blocks_and_a_format_no_device_samples_are_decoded_to_rgba() {
    // 6 by 6 pixels are four BC1 blocks, which a device refuses as a first level.
    let read = cpu_texture(&texture(72, 6, 6, 1, bytes(32))).expect("decodes");
    assert_eq!(
        (read.width, read.height, read.format),
        (6, 6, TextureFormat::Rgba8UnormSrgb)
    );
    assert_eq!(read.levels.len(), 1);
    assert_eq!(read.levels[0].len(), 6 * 6 * 4);
    let linear = cpu_texture(&texture(71, 2, 2, 1, bytes(8))).expect("decodes");
    assert_eq!(linear.format, TextureFormat::Rgba8Unorm);
    assert_eq!(linear.levels[0].len(), 2 * 2 * 4);

    // 8-bit RGBA, sRGB: 4 by 4, then 2 by 2 and 1 by 1.
    let read = cpu_texture(&texture(29, 4, 4, 3, bytes(64 + 16 + 4))).expect("decodes");
    assert_eq!(read.format, TextureFormat::Rgba8UnormSrgb);
    let lengths: Vec<usize> = read.levels.iter().map(Vec::len).collect();
    assert_eq!(lengths, [64, 16, 4]);
    assert_eq!(read.bytes(), 84);
}
