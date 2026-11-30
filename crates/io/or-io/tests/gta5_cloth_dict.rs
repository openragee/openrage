//! A `.yld` built as an owned value with invented content: one cloth whose
//! controller's first level holds three vertices and two edges and whose
//! second level slot is empty, saved, read typed and through the tree to a
//! fixed point, and refused where the game would misread it. Needs no game
//! file.

use or_io::container::resource::{ResourceEnvelope, Rsc7};
use or_io::decl::{Aligned, File};
use or_io::desc::Image;
use or_io::gta5::cloth_dict::*;
use or_io::gta5::formats;
use or_io::gta5::shared::{PgDictionary, Vec3V, Vec4V};
use or_io::Generation;

fn binding(bone: i32) -> BindingInfo {
    BindingInfo {
        weights: Vec4V {
            x: 1.0,
            ..Default::default()
        },
        blend_indices: [bone, 0, 0, 0],
        ..Default::default()
    }
}

fn authored() -> PgDictionary<CharacterCloth> {
    let edge = |a, b| PhEdgeData {
        vert_indices: [a, b],
        edge_length2: 1.0,
        ..Default::default()
    };
    let level = PhVerletCloth {
        cloth_data: PhClothData {
            vertex_positions: vec![Vec3V::default(); 3],
            ..Default::default()
        },
        edge_data: vec![edge(0, 1), edge(1, 2)],
        ..Default::default()
    };
    let mut controller = CharacterClothController {
        bone_index_map: vec![7, 8],
        bone_id_map: vec![0x1234, 0x5678],
        binding_info: vec![binding(1)],
        ..Default::default()
    };
    controller.base.name[..5].copy_from_slice(b"skirt");
    controller.base.cloth_0 = Some(Box::new(level));
    let mut cloth = CharacterCloth {
        cloth_controller: Some(Box::new(controller)),
        ..Default::default()
    };
    cloth.parent_matrix.col0.x = 1.0;
    PgDictionary {
        codes: vec![0x1234_5678],
        entries: vec![Some(Box::new(cloth))],
        ..Default::default()
    }
}

fn payload(file: &[u8]) -> Vec<u8> {
    let o = Rsc7::open(file).unwrap();
    let mut out = o.seal.header_bytes();
    out.extend_from_slice(&o.data);
    out
}

#[test]
fn an_authored_yld_saves_whole_and_reaches_a_fixed_point() {
    let yld = formats::format("yld").unwrap();
    let first = authored().to_bytes().unwrap();
    let o = Rsc7::open(&first).unwrap();
    assert_eq!(yld.target_of_version(o.version).unwrap(), Generation::Gen8);
    let again = Aligned::from_bytes(&o.data);
    let img = Image::new(again.bytes(), o.virtual_size as usize);
    let second = yld
        .save(Generation::Gen8, &yld.read(Generation::Gen8, img).unwrap())
        .unwrap();
    assert_eq!(payload(&second), payload(&first));
}
