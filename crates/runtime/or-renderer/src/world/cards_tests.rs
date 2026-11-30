use std::sync::Arc;

use super::shader::{bake_shader, CARDS_SHADER, MIP_SHADER};
use super::*;
use crate::game_shaders::test_pack::gpu;

const SIZE: u32 = 64;

#[test]
fn every_program_of_the_cards_parses_and_validates() {
    let bake = bake_shader();
    for (name, source) in [
        ("cards", CARDS_SHADER),
        ("bake", bake.as_str()),
        ("mip", MIP_SHADER),
    ] {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("the {name} program parses: {}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("the {name} program validates: {e:?}"));
    }
}

/// A record at the least corner of its list's box, upright, of the most scale, unturned, of species `id`.
fn record(id: u16) -> [u8; 16] {
    let [lo, hi] = id.to_le_bytes();
    [
        0, 0, 0, 0, 0, 0, 128, 128, 255, 255, 255, 255, 255, 0, lo, hi,
    ]
}

fn list(records: &[[u8; 16]], fade: f32) -> CardBatch {
    CardBatch {
        min: [0.0; 3],
        size: [1.0; 3],
        scale_range: [1.0, 1.0],
        distance: 1000.0,
        fade,
        records: Arc::from(records),
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_list_set_again_keeps_its_records_where_they_lie_and_a_new_one_takes_the_room_of_one_that_went()
{
    let test = "a_list_set_again_keeps_its_records_where_they_lie";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let mut renderer =
        ViewportRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let of = |records: usize| list(&vec![record(0); records], 1.0);
    let (a, b, c, d) = (of(2), of(3), of(2), of(40_000));
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut set = |lists: &[&CardBatch]| {
        let lists: Vec<CardBatch> = lists.iter().map(|list| (*list).clone()).collect();
        renderer.set_card_lists(&device, &queue, &lists);
        renderer.world.cards.spans.clone()
    };
    assert_eq!(set(&[&a, &b]), [0..2, 2..5]);
    // The one that stays lies where it lay, whatever its place in the set, and the new one where the one that went lay
    assert_eq!(set(&[&b, &c]), [2..5, 0..2]);
    // One that fits no room left takes the end
    let e = of(4);
    assert_eq!(set(&[&c, &e, &b]), [0..2, 5..9, 2..5]);
    // Past what the buffers hold, every list is laid side by side again
    assert_eq!(set(&[&d, &b]), [0..40_000, 40_000..40_003]);
    assert_eq!(
        set(&[&b]),
        std::iter::once(40_000..40_003).collect::<Vec<_>>()
    );
    assert!(
        pollster::block_on(validation.pop()).is_none(),
        "the device accepted every write"
    );
}
