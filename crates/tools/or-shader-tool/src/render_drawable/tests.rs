use or_io::gta5::File as _;

use super::*;

#[test]
fn bytes_that_are_no_dictionary_are_refused() {
    assert!(dictionary_textures(&[1, 2, 3, 4]).is_err());
}

#[test]
fn a_linear_channel_is_encoded_as_srgb_with_its_ends_fixed() {
    assert_eq!((srgb_of(0), srgb_of(255)), (0, 255));
    // A linear one half is 188 of 255 in sRGB, and the first step above nothing is 13
    assert_eq!(srgb_of(128), 188);
    assert_eq!(srgb_of(1), 13);
    assert!((0..255).all(|c| srgb_of(c) <= srgb_of(c + 1)));
}
