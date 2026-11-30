//! What a scene makes once for the surfaces that bind it alike, and a map bound after the scene was prepared.

use super::super::tests::surface;
use super::super::*;
use super::*;

/// `model` with `image` as its texture, or none, which is the blank texel.
// ⚠ A pass is found by its stages' places in memory: surfaces of one pass are worn from one model.
fn wearing(model: &MeshletSurface, image: Option<Arc<Image>>) -> MeshletSurface {
    let mut worn = model.clone();
    worn.feeds.insert((1, 1), Feed::Textures(vec![image]));
    worn
}

fn red() -> Arc<Image> {
    Arc::new(Image {
        width: 1,
        height: 1,
        rgba: vec![255, 0, 0, 255],
        srgb: false,
    })
}

#[test]
fn a_group_s_digest_moves_with_its_own_feeds_and_with_the_image_it_binds_alone() {
    let (one, other) = (red(), red());
    let model = surface();
    let bound = |image: &Arc<Image>| wearing(&model, Some(Arc::clone(image))).feeds;
    let (first, again, second) = (bound(&one), bound(&one), bound(&other));
    assert_eq!(digest(&first, 1), digest(&again, 1), "the same image");
    assert_ne!(
        digest(&first, 1),
        digest(&second, 1),
        "another image of the same texels"
    );
    assert_eq!(
        digest(&first, 0),
        digest(&second, 0),
        "the mesh stage's group binds neither"
    );
    let mut tinted = first.clone();
    tinted.insert(
        (1, 0),
        Feed::Bytes(bytemuck::cast_slice(&[0.5f32; 4]).to_vec()),
    );
    assert_ne!(digest(&first, 1), digest(&tinted, 1), "another constant");
    assert_eq!(
        digest(&first, 2),
        digest(&BTreeMap::new(), 2),
        "a group fed nothing"
    );
}
