//! A `.ydr` built as an owned value with invented content, for each target:
//! a shader group whose dictionary holds one texture, a shader binding it,
//! a reference and a row of floats, a two-bone skeleton, a light and one level
//! of detail of two models. Saved, reopened equal, edited as the D16 target
//! edits a drawable, and saved to a fixed point; the typed open names the
//! target a file holds. Needs no game file.

use std::path::{Path, PathBuf};

use or_io::decl::{File, Gen9, Hash32, Keyed, Vec4};
use or_io::gta5::drawable::{gen8, gen9};
use or_io::gta5::drawable_codecs::gen8::{EntryData, GrcInstanceDataEntry};
use or_io::gta5::drawable_codecs::gen9::Params;
use or_io::gta5::texture_dict::gen8::GrcTexture;
use or_io::gta5::texture_dict::gen9::GrcTextureG9;
use or_io::gta5::*;
use or_io::hash::string_hash_str;
use or_io::{Asset, Error};

fn dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("gta5_drawable");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn skeleton() -> CrSkeletonData {
    let bone = |name: &str, id, parent| CrBoneData {
        name: name.into(),
        bone_id: id,
        parent_index: parent,
        next_index: -1,
        ..Default::default()
    };
    CrSkeletonData {
        bones: vec![bone("root", 0, -1), bone("door", 0x4321, 0)],
        inverse_transforms: vec![Mat34V::default(); 2],
        default_transforms: vec![Mat34V::default(); 2],
        parent_indices: vec![-1, 0],
        bone_tag_slot_count: 3,
        ..Default::default()
    }
}

fn lods<T: DrawableTarget>() -> RmcLodGroup<T> {
    let model = |mask| {
        Box::new(GrmModel::<T> {
            mask,
            ..Default::default()
        })
    };
    RmcLodGroup {
        lods: [
            RmcLod {
                models: vec![model(1), model(2)],
                ..Default::default()
            }
            .into(),
            Default::default(),
            Default::default(),
            Default::default(),
        ],
        lod_distances: [30.0, 60.0, 120.0, 240.0],
        ..Default::default()
    }
}

fn legacy() -> GtaDrawable {
    let code = string_hash_str("diffuse");
    let texture = GrcTexture {
        name: "diffuse".into(),
        width: 4,
        height: 4,
        mip_count: 1,
        ..Default::default()
    };
    let entry = |name: &str, data| GrcInstanceDataEntry {
        name_hash: Hash32::of(name),
        data,
        ..Default::default()
    };
    let shader = gen8::GrcInstanceData {
        entries: vec![
            entry(
                "DiffuseSampler",
                EntryData::Texture(TextureSlot::Embedded(Keyed::to(code))),
            ),
            entry(
                "BumpSampler",
                EntryData::Texture(TextureSlot::Reference(Box::new(
                    gen8::GrcTextureReference {
                        name: "shared_bump".into(),
                        resource_type_and_conversion_flags: 2,
                        ..Default::default()
                    },
                ))),
            ),
            entry("specularIntensity", EntryData::Float(vec![Vec4::default()])),
        ],
        basis_hash: Hash32::of("default"),
        ..Default::default()
    };
    GtaDrawable {
        base: RmcDrawable {
            shader_group: Some(Box::new(GrmShaderGroup {
                texture_dictionary: Some(Box::new(PgDictionary {
                    codes: vec![code],
                    entries: vec![Some(Box::new(texture))],
                    ..Default::default()
                })),
                shaders: vec![Box::new(shader)],
                ..Default::default()
            })),
            skeleton: Some(Box::new(skeleton())),
            lod_group: lods(),
            name: "police".into(),
            ..Default::default()
        },
        lights: vec![CLightAttr {
            light_type: 1,
            intensity: 2.0,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn enhanced() -> GtaDrawable<Gen9> {
    let shader = gen9::GrcInstanceDataG9 {
        name: Hash32::of("default"),
        params: Params {
            buffers: vec![vec![0; 16]],
            textures: vec![TextureSlot::Reference(Box::new(
                gen9::GrcTextureReferenceG9 {
                    name: "shared_diffuse".into(),
                    ..Default::default()
                },
            ))],
            samplers: vec![1],
            ..Default::default()
        },
        param_infos: Box::new(gen9::ShaderParamInfos {
            buffer_copies: 1,
            ..Default::default()
        }),
        ..Default::default()
    };
    GtaDrawable {
        base: RmcDrawable {
            shader_group: Some(Box::new(GrmShaderGroup {
                texture_dictionary: Some(Box::new(PgDictionary::<GrcTextureG9>::default())),
                shaders: vec![Box::new(shader)],
                ..Default::default()
            })),
            skeleton: Some(Box::new(skeleton())),
            lod_group: lods(),
            name: "police".into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// `value` saved to `path`, reopened as the same type and equal to it, and saved again to the same bytes.
fn round_trip<D>(value: &D, path: &Path) -> D
where
    D: File + PartialEq + std::fmt::Debug,
{
    value.save_as(path).unwrap();
    let reopened = D::open(path).unwrap();
    assert_eq!(&reopened, value);
    let first = std::fs::read(path).unwrap();
    reopened.save().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), first, "a fixed point");
    reopened
}

#[test]
fn a_legacy_drawable_built_owned_saves_reopens_and_edits_as_the_target_does() {
    let path = dir().join("police.ydr");
    round_trip(&legacy(), &path);

    let mut car = GtaDrawable::open(&path).unwrap();
    assert_eq!(car.name, "police");
    let entries = &car.shader_group.as_deref().unwrap().shaders[0].entries;
    assert!(matches!(
        &entries[0].data,
        EntryData::Texture(TextureSlot::Embedded(k)) if k.key == Some(string_hash_str("diffuse"))
    ));
    assert!(matches!(
        &entries[1].data,
        EntryData::Texture(TextureSlot::Reference(r)) if r.name == "shared_bump"
    ));
    car.lod_group.lod_distances[0] = 45.0;
    car.name = "police2".into();
    car.lod_group.lods[0].models.remove(1);
    car.save().unwrap();

    let again = GtaDrawable::open(&path).unwrap();
    assert_eq!(again.name, "police2");
    assert_eq!(again.lod_group.lod_distances, [45.0, 60.0, 120.0, 240.0]);
    let models = &again.lod_group.lods[0].models;
    assert_eq!(models.iter().map(|m| m.mask).collect::<Vec<_>>(), [1]);
    assert_eq!(again.skeleton.as_deref().unwrap().bones[1].name, "door");
    round_trip(&again, &path);
}

#[test]
fn an_enhanced_drawable_built_owned_saves_reopens_and_opens_as_its_target() {
    let path = dir().join("police_enhanced.ydr");
    let saved = round_trip(&enhanced(), &path);
    let textures = &saved.shader_group.as_deref().unwrap().shaders[0]
        .params
        .textures;
    assert!(matches!(&textures[0], TextureSlot::Reference(r) if r.name == "shared_diffuse"));

    let why = GtaDrawable::open(&path).unwrap_err();
    assert!(
        matches!(
            why,
            Error::WrongTarget {
                found: "Enhanced",
                ..
            }
        ),
        "{why:?}"
    );
    assert!(why.to_string().contains("`or_io::open`"), "{why}");
    match or_io::open(&path).unwrap() {
        Asset::DrawableGen9(d) => assert_eq!(d.name, "police"),
        other => panic!("{:?} opened as another asset", other.origin().path()),
    }
}
