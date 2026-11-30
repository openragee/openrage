use super::*;

#[test]
fn a_skinned_surface_is_bound_to_the_bone_of_the_posed_skeleton_that_has_its_tag_and_keeps_a_bone_that_has_none(
) {
    let surface = |joints: Vec<[u16; 4]>| {
        (
            Surface {
                skinned: true,
                weights: vec![[1.0, 0.0, 0.0, 0.0]; joints.len()],
                joints,
                ..Surface::default()
            },
            Material::default(),
        )
    };
    // The posed skeleton has the tag 10 at its bone 1 and the tag 20 at its bone 0, and none of 30
    let bound = |tag: u16| match tag {
        10 => Some(1),
        20 => Some(0),
        _ => None,
    };
    let mut surfaces = [surface(vec![[0, 1, 2, 3]])];
    rebind_joints(&mut surfaces, &[10, 20, 30, 40], bound);
    // The third and the fourth bones have no tag there, so they keep their indices
    assert_eq!(surfaces[0].0.joints, [[1, 0, 2, 3]]);
    // A drawable with no skeleton of its own is weighted by the posed one's indices already
    let mut kept = [surface(vec![[0, 1, 2, 3]])];
    rebind_joints(&mut kept, &[], bound);
    assert_eq!(kept[0].0.joints, [[0, 1, 2, 3]]);
}

#[test]
fn the_bones_the_skinned_surfaces_of_a_corpus_drawable_are_weighted_to_are_bones_of_its_skeleton() {
    use or_io::decl::Gen8;
    use or_io::gta5::{File as _, GtaDrawable, GtaFragType};
    use or_test_support::{shared_corpus_root, Corpus, TARGET_GEN8};
    let test = "the_bones_the_skinned_surfaces_of_a_corpus_drawable_are_weighted_to";
    let root = shared_corpus_root(env!("CARGO_MANIFEST_DIR"));
    let (mut checked, mut had_files) = (0, false);
    for ext in ["ydr", "yft"] {
        let files = Corpus::with_root(&root, ext).target(TARGET_GEN8).find();
        if files.is_empty() {
            or_test_support::skip(test, &root, ext);
            continue;
        }
        had_files = true;
        for path in &files {
            let bytes = std::fs::read(path).expect("a corpus file reads");
            let drawable = if ext == "ydr" {
                GtaDrawable::<Gen8>::from_bytes(&bytes)
                    .ok()
                    .map(|d| d.base.clone())
            } else {
                GtaFragType::<Gen8>::from_bytes(&bytes)
                    .ok()
                    .and_then(|f| f.common_drawable.as_deref().map(|d| d.base.clone()))
            };
            let Some(drawable) = drawable else { continue };
            let tags = skeleton_tags(&scene_of(&drawable));
            let surfaces = surfaces_of(&scene_of(&drawable), &Textures::new());
            let palette = or_renderer::game_shaders::mesh::bone_palette(&surfaces);
            if palette.is_empty() {
                continue;
            }
            let name = path.display().to_string();
            assert!(!tags.is_empty(), "{name}: skinned with no skeleton");
            assert!(
                palette.iter().all(|bone| usize::from(*bone) < tags.len()),
                "{name}: a bone past the skeleton's {}",
                tags.len()
            );
            assert!(
                palette.len() <= or_renderer::game_shaders::mesh::BONES,
                "{name}"
            );
            checked += 1;
        }
    }
    // Where the corpus holds drawables at all, some of them are skinned
    assert!(checked > 0 || !had_files, "no skinned corpus drawable");
}
