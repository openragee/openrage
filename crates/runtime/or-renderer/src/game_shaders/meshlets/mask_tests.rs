//! Frames lit through a mask a test states: how the lighting reads the mask and a tile's word.

use super::scene_tests::{frames_stated, leaning};
use super::tests::{surface, SIZE};
use super::*;

/// A floor across the whole frame at a depth of a tenth, and a sheet at `over` across the frame's
/// upper part: from the place 0.2 of the clip space up.
fn sheet_over_a_floor(over: f32) -> MeshletSurface {
    let floor: [[f32; 3]; 3] = [[-1.0, -1.0, 0.1], [3.0, -1.0, 0.1], [-1.0, 3.0, 0.1]];
    let sheet: [[f32; 3]; 3] = [[-3.0, 0.2, over], [3.0, 0.2, over], [0.0, 6.0, over]];
    let positions: Vec<u32> = (floor.iter().chain(&sheet))
        .flatten()
        .map(|v| v.to_bits())
        .collect();
    let mut surface = surface();
    (surface.feeds).insert(
        (0, 0),
        Feed::Bytes(bytemuck::cast_slice(&positions).to_vec()),
    );
    surface
}

/// State the scene's mask: `roots` a pixel in rows from the top, and the word of its one tile.
fn state(scene: &mut MeshletScene, queue: &wgpu::Queue, roots: &[f32], word: u32) {
    scene.mask.stated = true;
    // The mask is written behind the scene's back.
    scene.forget();
    let write = |view: &wgpu::TextureView, bytes: &[u8], side: u32| {
        queue.write_texture(
            view.texture().as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 4),
                rows_per_image: Some(side),
            },
            wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
        );
    };
    write(&scene.mask.roots, bytemuck::cast_slice(roots), SIZE);
    write(&scene.mask.tiles, bytemuck::bytes_of(&word), 1);
}

/// A root for every pixel of the frame: what `of` gives for the pixel (`x`, `y`) from the top.
fn roots(of: impl Fn(u32, u32) -> f32) -> Vec<f32> {
    (0..SIZE * SIZE)
        .map(|at| of(at % SIZE, at / SIZE))
        .collect()
}

/// The red of the pixel (`x`, `y`) of `frame`, from the top.
fn red(frame: &[u8], (x, y): (u32, u32)) -> u8 {
    frame[((y * SIZE + x) * 4) as usize]
}

/// A light of `strength` that leans, dim enough that the frame's curve does not flatten it.
fn lit(strength: f32) -> Sky {
    Sky {
        sun: Vec3::splat(strength),
        ..leaning()
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn the_frame_is_lit_by_the_square_of_the_mask_s_first_channel() {
    // A root of a half under a light is a root of one under a quarter of that light, and not
    // under half of it: the share is the root's square.
    let frames = [
        (lit(2.0), 0.5),
        (lit(0.5), 1.0),
        (lit(1.0), 1.0),
        (lit(2.0), 1.0),
    ];
    let skies: Vec<(Mat4, Sky)> = (frames.iter())
        .map(|(sky, _)| (Mat4::IDENTITY, *sky))
        .collect();
    let Some(seen) = frames_stated(
        "the_frame_is_lit_by_the_square_of_the_mask",
        sheet_over_a_floor(0.6),
        &skies,
        |scene, queue, at| state(scene, queue, &roots(|_, _| frames[at].1), 0),
    ) else {
        return;
    };
    let at = (8, 11);
    let [masked, quarter, half, whole] = [0, 1, 2, 3].map(|frame| red(&seen[frame], at));
    assert!(
        quarter > 30 && whole > half && half > quarter + 10,
        "{quarter} {half} {whole}"
    );
    assert!(masked.abs_diff(quarter) <= 1, "{masked} {quarter}");
}
