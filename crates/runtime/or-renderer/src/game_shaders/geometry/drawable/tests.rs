use or_interchange::{Image as SceneImage, LodSelection, Object, TextureBinding};

use super::*;

/// A texture of two pixels square in `colour`, by `name`.
fn pixels_by_name(name: &str, colour: [u8; 4]) -> Textures {
    [(
        name.to_string(),
        Image {
            width: 2,
            height: 2,
            rgba: colour.repeat(4),
            srgb: false,
        },
    )]
    .into_iter()
    .collect()
}

fn png_of(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(width, height, image::Rgba(pixel))
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("the picture encodes");
    out.into_inner()
}

fn primitive() -> Primitive {
    Primitive {
        material: Some(0),
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        // The drawable skips `Tex0`, so its first texture coordinate is `Tex1` and the next `Tex3`.
        uvs: vec![vec![[0.25, 0.5]; 3], vec![[0.75, 0.125]; 3]],
        uv_channels: vec![7, 9],
        colours: vec![vec![[1.0, 0.0, 0.0, 1.0]; 3], vec![[0.0, 1.0, 0.0, 1.0]; 3]],
        colour_channels: vec![4, 5],
        indices: vec![0, 1, 2],
        ..Primitive::default()
    }
}

fn scene() -> Scene {
    let mut mesh = or_interchange::Mesh::default();
    mesh.primitives.push(primitive());
    let object = Object {
        meshes: vec![mesh],
        ..Object::default()
    };
    Scene {
        objects: vec![object],
        materials: vec![SceneMaterial {
            shader: "normal_spec.sps".into(),
            vectors: vec![("specularFalloffMult".into(), vec![[3.0, 0.0, 0.0, 0.0]])],
            textures: vec![
                TextureBinding {
                    parameter: "DiffuseSampler".into(),
                    texture: "wall".into(),
                    image: Some(0),
                },
                TextureBinding {
                    parameter: "BumpSampler".into(),
                    texture: "not in a dictionary".into(),
                    image: None,
                },
            ],
            ..SceneMaterial::default()
        }],
        images: vec![SceneImage {
            name: "wall".into(),
            png: png_of(2, 3, [10, 20, 30, 255]),
        }],
        ..Scene::default()
    }
}

#[test]
fn a_primitive_with_joints_is_skinned_and_one_without_is_not() {
    let mut skinned = primitive();
    skinned.joints = vec![[0; 4]; 3];
    assert!(surface_of(&skinned).skinned);
    assert!(!surface_of(&primitive()).skinned);
}

#[test]
fn a_texture_in_the_drawable_wins_over_the_one_beside_it() {
    let beside = pixels_by_name("wall", [3, 2, 1, 255]);
    let material = &surfaces_of(&scene(), &beside)[0].1;
    assert_eq!(
        &material.textures["DiffuseSampler"].rgba[..4],
        &[10, 20, 30, 255]
    );
}

#[test]
fn every_wheel_bone_of_a_corpus_vehicle_gets_a_wheel_and_the_far_side_gets_it_turned() {
    use or_io::decl::{File, Gen8};
    use or_io::gta5::GtaFragType;
    use or_test_support::{shared_corpus_root, Corpus, TARGET_GEN8};
    let test = "every_wheel_bone_of_a_corpus_vehicle_gets_a_wheel";
    let root = shared_corpus_root(env!("CARGO_MANIFEST_DIR"));
    let files = Corpus::with_root(&root, "yft").target(TARGET_GEN8).find();
    if files.is_empty() {
        or_test_support::skip(test, &root, "yft");
        return;
    }
    let options = ExtractOptions {
        lods: LodSelection::Highest,
        textures: false,
    };
    let (mut checked, mut turned) = (0, 0);
    for path in &files {
        let bytes = std::fs::read(path).expect("a corpus file reads");
        let fragment = GtaFragType::<Gen8>::from_bytes(&bytes).expect("a corpus fragment opens");
        let placed = fragment_wheels(&fragment, &options);
        if placed.is_empty() {
            continue;
        }
        let skeleton = fragment
            .common_drawable
            .as_deref()
            .and_then(|d| d.base.skeleton.as_deref())
            .expect("a fragment with wheels has a skeleton");
        let bones = bones_of(skeleton);
        let wheels: Vec<usize> = (0..bones.len())
            .filter(|i| wheel_place(&bones[*i].name).is_some())
            .collect();
        let name = path.display().to_string();
        assert_eq!(
            placed.len(),
            wheels.len(),
            "{name}: a wheel for each wheel bone"
        );
        for ((_, at), bone) in placed.iter().zip(&wheels) {
            let stands = bone_matrix(&bones, *bone).transform_point3(Vec3::ZERO);
            let wheel = at.transform_point3(Vec3::ZERO);
            assert!(
                (wheel - stands).length() < 1e-4,
                "{name}: {}",
                bones[*bone].name
            );
            // Turned half about the vertical or not, a wheel is never mirrored
            assert!(at.determinant() > 0.0, "{name}: {}", bones[*bone].name);
            // A wheel is turned only on the right of a vehicle, whose wheel models are the left's
            let own = bone_matrix(&bones, *bone).transform_vector3(Vec3::X).x;
            if at.transform_vector3(Vec3::X).x * own < 0.0 {
                assert_eq!(
                    wheel_place(&bones[*bone].name).map(|p| p.0),
                    Some(Side::Right),
                    "{name}"
                );
                turned += 1;
            }
        }
        checked += 1;
    }
    if checked == 0 {
        or_test_support::skip(test, &root, "yft with wheels");
    }
    assert!(
        turned > 0 || checked == 0,
        "no wheel of {checked} vehicles stood turned on the right"
    );
}
