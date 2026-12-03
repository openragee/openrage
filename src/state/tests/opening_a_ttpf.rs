//! A GTA VI `.ttpf` opens as a document that lists its textures from the directory, reads one
//! from the file only when it is shown, replaces one from an image and saves; a
//! scanned texture dictionary lists its textures by name, and names a pack's texture its name's
//! hash keys.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use or_io::codec::texture::decode_level;

use crate::state::textures::{self, TextureSource};
use crate::state::{AppState, DocPayload, DocumentId, DocumentKind, LoadingState};

/// A 128x64 BC1 texture is 32x16 blocks: one 4 KiB tile, so a solid colour reads whatever the tiling.
pub(in crate::state) const SIDE: (u32, u32) = (128, 64);
/// Each texture's decoded size.
pub(in crate::state) const BODY: usize = 0x1000;
/// A format code whose DXGI number, 34, has no measured element.
const NOT_BC: u16 = 0x110;

/// A pack laid out as the container is measured to be, one body per texture: its format code, its
/// codec kind and its stored bytes, which a stored body decodes to and any other kind to [`BODY`]
/// bytes.
pub(in crate::state) fn pack_of(textures: &[(u16, u8, Vec<u8>)]) -> Vec<u8> {
    let count = textures.len() as u64;
    let directory = (16 + 8 * (count + 2)).next_multiple_of(0x100);
    let directory_len = (16 + 32 * count).next_multiple_of(0x1000);
    let mut file = vec![0u8; (directory + directory_len) as usize];
    let put = |file: &mut Vec<u8>, at: u64, word: u32| {
        let at = at as usize;
        file[at..at + 4].copy_from_slice(&word.to_le_bytes());
    };
    put(&mut file, directory, u32::from_le_bytes(*b"ETPF"));
    put(&mut file, directory + 4, 0x27A);
    put(&mut file, directory + 8, count as u32);

    // (offset, kind, virtual address) of each row, the sentinel last.
    let mut rows = vec![(directory, 0, 0)];
    let mut va = directory_len;
    for (k, (code, kind, stored)) in textures.iter().enumerate() {
        let entry = directory + 16 + 16 * k as u64;
        put(
            &mut file,
            entry,
            (SIDE.0 - 1) | (SIDE.1 - 1) << 14 | 1 << 28,
        );
        put(&mut file, entry + 4, u32::from(*code) | 1 << 21 | 1 << 24);
        put(&mut file, entry + 8, (va >> 12) as u32);
        rows.push((file.len() as u64, *kind, va));
        file.extend(stored);
        va += if *kind == 0 { stored.len() } else { BODY } as u64;
    }
    let (_, last_kind, _) = rows[rows.len() - 1];
    let virtual_size = va;
    rows.push((file.len() as u64, last_kind, virtual_size));

    put(&mut file, 0, u32::from_le_bytes(*b"RDS5"));
    put(&mut file, 4, rows.len() as u32);
    put(&mut file, 8, virtual_size as u32);
    for (i, &(offset, kind, va)) in rows.iter().enumerate() {
        let page = va >> 12;
        let at = 16 + 8 * i as u64;
        let lo = (offset >> 8) as u32 | u32::from(kind) << 26 | ((page & 3) as u32) << 30;
        put(&mut file, at, lo);
        put(&mut file, at + 4, (page >> 2) as u32);
    }
    file
}

/// Two stored textures: a BC1 one of solid `rgb565`, then one whose format is not BC.
pub(in crate::state) fn pack(rgb565: u16) -> Vec<u8> {
    let [lo, hi] = rgb565.to_le_bytes();
    let solid = [lo, hi, lo, hi, 0, 0, 0, 0].repeat(BODY / 8);
    pack_of(&[(0x238, 0, solid.clone()), (NOT_BC, 0, solid)])
}

pub(in crate::state) fn open(state: &mut AppState, path: PathBuf) -> DocumentId {
    state.load_file(path.clone());
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() && Instant::now() < deadline {
        state.poll_load_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(state.loading, LoadingState::Idle),
        "{}: {}",
        path.display(),
        state.error_dialog.message
    );
    state
        .active_document
        .expect("the file opened as a document")
}

pub(in crate::state) fn written(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("textures.ttpf");
    std::fs::write(&path, bytes).expect("written");
    path
}

/// Save As to `to`, waited for; whether the save was started.
pub(in crate::state) fn save_as(state: &mut AppState, doc: DocumentId, to: &Path) -> bool {
    state.set_active_document(doc);
    let started = state.save_active_document_as(to.to_path_buf());
    let until = Instant::now() + Duration::from_secs(60);
    while state.io_queue.save_receiver.is_some() {
        assert!(Instant::now() < until, "the save did not finish");
        state.poll_save_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    started
}

fn ttpf_pack(state: &AppState, doc: DocumentId) -> or_io::gta6::TexturePack {
    let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a .ttpf payload");
    };
    ttpf.pack.clone()
}

#[test]
fn a_ttpf_texture_replaced_from_an_image_saves_as_a_new_pack_that_reads_it_back() {
    const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];
    let dir = tempfile::tempdir().expect("a scratch directory");
    let source = written(dir.path(), &pack(0xF800));
    let mut state = AppState::new();
    let doc = open(&mut state, source.clone());
    assert!(state.texture_dictionary_is_editable(doc, TextureSource::Document));
    let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a .ttpf payload");
    };
    let name = ttpf.name(0);
    let image = or_io::codec::texture::RgbaImage {
        width: SIDE.0,
        height: SIDE.1,
        data: BLUE.repeat((SIDE.0 * SIDE.1) as usize),
        is_srgb: false,
    };
    let options = or_io::authoring::TextureBuildOptions::default();
    let choice = or_io::authoring::FormatChoice::Automatic;
    let source_of = TextureSource::Document;
    let edit = (state.import_texture_over(doc, source_of, &name, &image, choice, &options))
        .expect("the pack's texture is replaced");
    assert!(edit.describe().contains(&name), "{}", edit.describe());
    // A one-mip texture under 128 KiB takes a chain of mips, its flags from its tiled pieces.
    (state.reencode_texture_in_place(doc, source_of, &name, choice, &options))
        .expect("the pack's texture is re-encoded with its mips");

    let payload = &state.document(doc).expect("open").payload;
    let shown = textures::texture_at(payload, source_of, &name).expect("shown");
    let decoded = decode_level(&shown, 0).expect("decodes");
    assert!(
        decoded.data.chunks(4).all(|pixel| pixel == BLUE),
        "the view shows the replacement"
    );

    let saved = dir.path().join("saved.ttpf");
    assert!(
        save_as(&mut state, doc, &saved),
        "{}",
        state.error_dialog.message
    );
    let reopened = or_io::gta6::TexturePack::open(&saved).expect("the saved pack opens");
    let texture = reopened
        .texture(0)
        .expect("the replacement reads from the new file");
    let decoded = decode_level(&texture, 0).expect("decodes");
    assert!(decoded.data.chunks(4).all(|pixel| pixel == BLUE));
    assert_eq!(
        reopened.entries,
        ttpf_pack(&state, doc).entries,
        "keys and entries are kept"
    );
    assert!(
        std::fs::read(&source).expect("read") == pack(0xF800),
        "the source is untouched"
    );
    assert!(crate::state::document_io::why_not_authorable(DocumentKind::Ttpf).is_some());
}

#[test]
fn an_open_gta_vi_pack_supplies_no_texture_to_a_gta_v_document_and_one_to_a_gta_vi_drawable() {
    let key = 0x0BAD_F00D_1234_5678u64;
    let mut bytes = pack(0xF800);
    let keys = 0x100 + 16 + 16 * 2;
    bytes[keys..keys + 8].copy_from_slice(&key.to_le_bytes());
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = written(dir.path(), &bytes);
    let ttpf = crate::state::ttpf_document::TtpfDocument::open(&path).expect("the pack opens");
    let mut state = AppState::new();
    state.insert_document(path, DocPayload::Ttpf(Arc::new(ttpf)), None, None);
    let name = format!("hash_{key:016x}");
    let gta_v = or_io::Asset::TextureDict(or_io::gta5::shared::PgDictionary::default());
    state.insert_document(
        dir.path().join("model.ytd"),
        DocPayload::Resource(gta_v),
        None,
        None,
    );
    assert!(
        crate::state::texture_resolution::resolve(&state, None, None, &name).is_none(),
        "a GTA V document is drawn with no GTA VI texture"
    );
    drawn(&mut state, dir.path(), drawable_keyed(key));
    assert!(
        crate::state::texture_resolution::resolve(&state, None, None, &name).is_some(),
        "a GTA VI drawable is drawn with the pack's texture"
    );
}

#[test]
fn a_ttpf_whose_bodies_are_not_on_disk_yet_opens_and_names_why() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let whole = pack(0xF800);
    // Inside texture 0's body, which the last body follows.
    let cut = whole.len() - BODY - BODY / 2;
    let mut state = AppState::new();
    let doc = open(&mut state, written(dir.path(), &whole[..cut]));
    let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a .ttpf payload");
    };
    assert_eq!(ttpf.pack.entries.len(), 2);
    let why = ttpf.refusal(0).expect("texture 0's body is cut");
    assert!(why.contains(&format!("{cut} bytes on disk")), "{why}");
}

/// A GTA VI drawable of one triangle whose one shader binds `key` in its second slot, as its base colour.
pub(in crate::state) fn drawable_keyed(key: u64) -> or_io::gta6::headerless::Drawable {
    use or_io::gta6::headerless::{
        Drawable, Geometry, Model, Parameter, ParameterValue, Shader, Vertices,
    };
    let geometry = Geometry {
        vertex_data: Vec::new(),
        index_data: Vec::new(),
        shader: 0,
        vertex_count: 3,
        channels: Vec::new(),
        triangles: vec![[0, 1, 2]],
        positions: Ok(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
        vertices: Vertices::default(),
    };
    Drawable {
        name: "lamp.#dr".to_string(),
        box_min: [0.0; 3],
        box_max: [1.0, 1.0, 0.0],
        shaders: vec![Shader {
            name_hash: 1,
            texture_keys: vec![None, Some(key)],
            parameters: vec![Parameter {
                hash: or_io::gta6::hash::name_hash32(b"DiffuseTex"),
                value: ParameterValue::Texture { slot: 1 },
            }],
        }],
        levels: [
            Some(vec![Model {
                geometries: vec![Ok(geometry)],
                palette: Ok(or_io::gta6::headerless::Palette::Own),
                matrix_index: 0,
                render_mask: 1,
            }]),
            None,
            None,
            None,
        ],
        lod_distances: [9998.0; 4],
        bound: None,
        embedded: None,
        extra_skeletons: Vec::new(),
    }
}

/// Wait for the naming runs an open started to end, and say how they went as a frame does.
pub(in crate::state) fn named_by_the_rules(state: &mut AppState) {
    let until = Instant::now() + Duration::from_secs(30);
    while state.texture_naming_jobs().next().is_some() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    state.poll_jobs();
    assert!(
        state.gta6_finders.texture_naming.is_empty(),
        "a naming run is still running"
    );
}

/// Insert `drawable` as a scanned body, the active document, and the meshes the model view draws of it.
pub(in crate::state) fn drawn(
    state: &mut AppState,
    dir: &Path,
    drawable: or_io::gta6::headerless::Drawable,
) -> (DocumentId, Vec<crate::render::meshes::MeshUpload>) {
    use or_io::gta6::headerless::Resource;
    let payload = DocPayload::Gta6Drawable(Arc::new(Resource::Drawable(drawable)));
    let doc = state.insert_document(dir.join("0x10.drawable"), payload, None, None);
    named_by_the_rules(state);
    let state = &*state;
    let request = crate::state::capabilities::GeometryRequest {
        state,
        doc: state.document(doc).expect("open"),
        selection: None,
        entry: None,
        beside: None,
    };
    (doc, crate::render::gta6_drawable::meshes(&request))
}
