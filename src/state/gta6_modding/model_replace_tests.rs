use std::time::{Duration, Instant};

use or_interchange::gltf::{self, Container};
use or_io::container::rpf::{write_rpf9_resource, Rpf9Form};

use super::*;
use crate::state::opening_an_rpf9_archive::settle;

const V: u64 = 0x5000_0000;
const P: u64 = 0x6000_0000;
const TRIANGLE: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
const AT: GeometryAt = GeometryAt {
    level: 0,
    model: 0,
    geometry: 0,
};

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn le(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A rigid drawable of one geometry: [`TRIANGLE`] as three floats a vertex, its normals and
/// texcoord 0, and one meshlet.
fn body() -> Rpf9Sections {
    let mut v = vec![0u8; 0x4C0];
    let at = |v: &mut Vec<u8>, from: usize, to: usize| put(v, from, &(V + to as u64).to_le_bytes());
    let (group, shaders, shader, infos) = (0xF0, 0x130, 0x140, 0x180);
    let (level, models, model, geometries) = (0x190, 0x1A0, 0x1B0, 0x1F0);
    let (boxes, indices, geometry, vb) = (0x200, 0x220, 0x230, 0x280);
    let (declaration, record, ib, map) = (0x2D0, 0x410, 0x450, 0x4A0);
    at(&mut v, 0x08, map);
    (v[map + 8], v[map + 9]) = (1, 1);
    at(&mut v, 0x10, group);
    put(&mut v, 0x40, &le(&[1.0, 1.0, 0.0]));
    at(&mut v, 0x50, level);
    put(&mut v, 0x7C, &9998.0f32.to_le_bytes());
    put(&mut v, 0xE0, b"tri#dr\0");
    at(&mut v, 0xA8, 0xE0);
    at(&mut v, group + 0x10, shaders);
    put(&mut v, group + 0x18, &1u16.to_le_bytes());
    at(&mut v, shaders, shader);
    at(&mut v, shader + 0x20, infos);
    at(&mut v, level, models);
    put(&mut v, level + 8, &1u16.to_le_bytes());
    at(&mut v, models, model);
    at(&mut v, model + 0x08, geometries);
    put(&mut v, model + 0x10, &1u16.to_le_bytes());
    at(&mut v, model + 0x18, boxes);
    at(&mut v, model + 0x20, indices);
    put(&mut v, model + 0x36, &1u16.to_le_bytes());
    at(&mut v, geometries, geometry);
    put(&mut v, boxes + 0x10, &le(&[1.0, 1.0, 0.0, 1.0]));
    at(&mut v, geometry + 0x08, vb);
    at(&mut v, geometry + 0x40, record);

    // Positions at 0x60, normals at 0x84 and texcoord 0 at 0xA8, behind the slot table.
    let mut p = vec![0u8; 0xC0];
    let streams = [
        (0usize, 0usize, 0x60usize, 12u8, 6u8, 0x63u32),
        (4, 2, 0x84, 12, 6, 0x63),
        (28, 3, 0xA8, 8, 0x10, 0x42),
    ];
    for (channel, slot, offset, size, kind, code) in streams {
        let word = (offset as u32 / 2) << 8 | code;
        put(&mut p, 4 * slot, &word.to_le_bytes());
        put(
            &mut v,
            declaration + 4 * channel,
            &(offset as u32).to_le_bytes(),
        );
        v[declaration + 0xD0 + channel] = size;
        v[declaration + 0x104 + channel] = kind;
    }
    for k in (0..52).filter(|k| ![0, 4, 28].contains(k)) {
        put(&mut v, declaration + 4 * k, &0x60u32.to_le_bytes());
    }
    let counts = 1u64 | 32 << 2 | 3 << 10;
    put(&mut v, declaration + 0x138, &counts.to_le_bytes());
    put(&mut p, 0x5C, &0x200u32.to_le_bytes());
    put(&mut p, 0x60, &le(&TRIANGLE.concat()));
    put(&mut p, 0x84, &le(&[[0.0f32, 0.0, 1.0]; 3].concat()));
    put(&mut p, 0xA8, &le(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]));
    put(&mut v, vb + 0x08, &0x30u32.to_le_bytes());
    put(&mut v, vb + 0x0C, &4u16.to_le_bytes());
    put(&mut v, vb + 0x0E, &9u16.to_le_bytes());
    put(&mut v, vb + 0x10, &0x1601u32.to_le_bytes());
    put(&mut v, vb + 0x18, &P.to_le_bytes());
    at(&mut v, vb + 0x40, declaration);

    // One meshlet of one triangle over a list of three vertices: roundup4(3 + 4 + 1 + 2) words.
    let words: [u32; 12] = [
        0x8000_0001,
        1,
        3,
        0,
        0,
        0,
        0,
        1 << 7 | 2 << 14,
        1 << 16,
        2,
        0,
        0,
    ];
    p.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    at(&mut v, record, ib);
    put(&mut v, record + 0x08, &1u16.to_le_bytes());
    put(&mut v, record + 0x0A, &1u16.to_le_bytes());
    put(&mut v, record + 0x0C, &(3u32 << 8).to_le_bytes());
    put(&mut v, ib + 0x08, &12u32.to_le_bytes());
    put(&mut v, ib + 0x0C, &4u16.to_le_bytes());
    put(&mut v, ib + 0x0E, &8u16.to_le_bytes());
    put(&mut v, ib + 0x10, &0x1380u32.to_le_bytes());
    put(&mut v, ib + 0x18, &(P + 0xC0).to_le_bytes());
    Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: v,
        physical: p,
    }
}

/// The scene a GTA VI export makes of `s`.
fn exported(s: &Rpf9Sections) -> Scene {
    let d = drawable_read(s, Rpf9Role::Drawable, None).expect("the drawable reads");
    let names = or_cli::Gta6Names {
        effect: &|hash| format!("hash_{hash:08X}"),
        texture: &|key| format!("hash_{key:016X}"),
    };
    or_cli::gta6_scene(&d, None, "tri", false, &names)
}

/// [`body`] as a loose resource file in `dir`.
fn loose(dir: &Path) -> PathBuf {
    let file = dir.join("tri.rsc");
    let bytes = write_rpf9_resource(&body()).expect("written");
    std::fs::write(&file, bytes).expect("written");
    file
}

fn held_of(scene: Scene) -> Held {
    Held {
        code: None,
        at: AT,
        scene: Arc::new(scene),
    }
}

#[test]
fn a_worker_replaces_one_geometry_of_the_body_read_again_and_reads_it_back() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let file = loose(dir.path());
    let mut scene = exported(&body());
    let p = &mut scene.objects[0].meshes[0].primitives[0];
    p.positions.push([2.0, 3.0, 0.5]);
    p.normals.push([0.0, 0.0, 1.0]);
    p.uvs[0].push([1.0, 1.0]);
    p.indices.extend([1, 3, 2]);
    let positions = p.positions.clone();
    let new = held_of(scene);
    let (geometry, box_min, box_max, lines) = made(&file, 0, &[], &new).expect("replaced");
    let g = geometry.expect("the geometry reads");
    assert_eq!(g.vertex_count, 4);
    assert_eq!(g.positions.expect("positions"), positions);
    assert_eq!((box_min, box_max), ([0.0; 3], [2.0, 3.0, 0.5]));
    assert!(lines[0].contains("3 vertices in, 4 out"), "{lines:?}");

    // An earlier replace is made first: the same one again over it leaves the counts as they are.
    let (again, ..) = made(&file, 0, std::slice::from_ref(&new), &new).expect("replaced");
    assert_eq!(again.expect("the geometry reads").vertex_count, 4);
}

#[test]
fn a_mesh_needing_a_channel_the_geometry_lacks_is_refused_on_the_worker() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let file = loose(dir.path());
    let mut scene = exported(&body());
    let p = &mut scene.objects[0].meshes[0].primitives[0];
    p.uvs.push(vec![[0.5, 0.5]; 3]);
    let refused = made(&file, 0, &[], &held_of(scene)).expect_err("refused");
    assert!(refused.contains("texcoord sets"), "{refused}");
}

/// The vertex count of the geometry the document shows at [`AT`].
fn shown(state: &AppState, doc: DocumentId) -> u32 {
    let Some(DocPayload::Gta6Drawable(resource)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a GTA VI drawable");
    };
    let Resource::Drawable(d) = &**resource else {
        panic!("a drawable");
    };
    let models = d.levels[0].as_ref().expect("level 0");
    (models[0].geometries[0].as_ref()).map_or(0, |g| g.vertex_count)
}

#[test]
fn a_geometry_replaced_in_the_app_is_a_step_that_undoes_and_a_save_makes_again() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = loose(dir.path());
    let mut state = AppState::new();
    state.load_file(path.clone());
    settle(&mut state);
    let doc =
        (state.active_document).unwrap_or_else(|| panic!("opened: {}", state.error_dialog_message));
    assert_eq!(shown(&state, doc), 3);

    let mut scene = exported(&body());
    let p = &mut scene.objects[0].meshes[0].primitives[0];
    p.positions.push([2.0, 3.0, 0.5]);
    p.normals.push([0.0, 0.0, 1.0]);
    p.uvs[0].push([1.0, 1.0]);
    p.indices.extend([1, 3, 2]);
    let mesh = dir.path().join("tri.glb");
    std::fs::write(&mesh, gltf::write(&scene, "tri", Container::Glb).primary).expect("written");

    state.replace_gta6_geometry(doc, AT, mesh);
    let deadline = Instant::now() + Duration::from_secs(30);
    while shown(&state, doc) != 4 {
        assert!(Instant::now() < deadline, "the replace never landed");
        std::thread::sleep(Duration::from_millis(5));
        state.poll_gta6_geometry_replaces();
    }
    assert_eq!(held().get(&path).map(Vec::len), Some(1));
    state.active_document = Some(doc);
    assert!(state.undo().is_some());
    assert_eq!(shown(&state, doc), 3, "undone, it is as it opened");
    assert_eq!(held().get(&path).map(Vec::len), Some(0));
    assert!(state.redo().is_some());
    assert_eq!(shown(&state, doc), 4);

    // The save's edit makes the replace again over the body read again.
    let document = state.document(doc).expect("open");
    let Some(Ok(EditedSave::Body { edit, .. })) = edited_save(document) else {
        panic!("a save of the body read again");
    };
    let mut sections = body();
    edit(Some(Rpf9Role::Drawable), &mut sections).expect("made again");
    let mut d = drawable_read(&sections, Rpf9Role::Drawable, None).expect("it reads");
    let mut models = d.levels[0].take().expect("level 0");
    let g = (models.remove(0).geometries.remove(0)).expect("the geometry reads");
    assert_eq!(g.vertex_count, 4);

    // The body opened anew holds none of its replaces.
    crate::state::rpf9_scan::read_body(&path, &path, 0).expect("it opens again");
    assert!(!held().contains_key(&path));
}

#[test]
fn an_undo_step_swaps_the_list_of_a_body_s_replaces_back_and_forth() {
    let path = PathBuf::from("model_replace_tests/swap.rsc");
    forget(&path);
    let one = held_of(Scene::default());
    held().insert(path.clone(), vec![one.clone(), one]);
    let mut step = Replaces {
        path: path.clone(),
        other: Vec::new(),
    };
    let d = drawable_read(&body(), Rpf9Role::Drawable, None).expect("the drawable reads");
    let mut payload = DocPayload::Gta6Drawable(Arc::new(Resource::Drawable(d)));
    assert!(step.swap(&mut payload));
    assert_eq!(held().get(&path).map(Vec::len), Some(0));
    assert!(step.swap(&mut payload));
    assert_eq!(held().get(&path).map(Vec::len), Some(2));
    forget(&path);
    assert!(held().get(&path).is_none());
}
