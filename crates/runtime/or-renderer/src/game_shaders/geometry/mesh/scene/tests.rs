use super::*;
use crate::game_shaders::test_pack::gpu;

fn image(rgba: Vec<u8>) -> Image {
    Image {
        width: 4,
        height: 8,
        rgba,
        srgb: false,
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_texture_two_surfaces_name_is_uploaded_once_and_one_that_differs_only_where_no_sample_looks_is_not_taken_for_it(
) {
    let Some((device, queue)) = gpu("a_texture_two_surfaces_name_is_uploaded_once") else {
        return;
    };
    let plain = image(vec![0; 128]);
    let alike = image(vec![0; 128]);
    // A byte no sample of the texels reads
    let mut bytes = vec![0; 128];
    bytes[1] = 1;
    let differs = image(bytes);
    let mut cache = TextureCache::default();
    let first = cache.view(&device, &queue, &plain);
    assert!(cache.view(&device, &queue, &alike) == first);
    assert!(cache.view(&device, &queue, &differs) != first);
}
