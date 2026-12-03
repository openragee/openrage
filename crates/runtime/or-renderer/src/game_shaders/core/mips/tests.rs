use super::*;

#[test]
fn colour_is_averaged_in_linear_light_when_the_texture_is_srgb_and_alpha_as_it_is() {
    // Black and white side by side: a linear half is 188 in sRGB, and a half of the alpha is 128
    let rgba = [[0, 0, 0, 0], [255, 255, 255, 255]].concat();
    let plain = chain(2, 1, &rgba, false);
    assert_eq!(plain[0].2, [128, 128, 128, 128]);
    let srgb = chain(2, 1, &rgba, true);
    assert_eq!(srgb[0].2, [188, 188, 188, 128]);
}

#[test]
fn a_side_of_one_texel_repeats_it_rather_than_reading_past_it() {
    // Two wide and one high: the row below does not exist, so the average is of the row there is
    let rgba = [[10, 20, 30, 40], [30, 40, 50, 60]].concat();
    assert_eq!(chain(2, 1, &rgba, false)[0].2, [20, 30, 40, 50]);
}
