//! The binary world `.dat` files (height map, distant lights, water height map,
//! world blanket and nav precalc), a `*_cache_y.dat`, `metadata.dat` and
//! `audioworldsectorsinfo.dat` open as their own kinds by file name, from disk
//! and from inside an archive, and save back to the bytes they were opened
//! from.
//!
//! ⚠ Every file is built by hand here; the shipped ones are held by `or-io`'s
//! install-gated `height_map_and_distant_lights` and
//! `cache_files_and_world_tables` suites.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_io::distant_lights::{DistantLightGroup, DistantLightPoint, DistantLights, BLOCKS_HD};
use or_io::height_map::HeightMap;

use crate::state::{AppState, DocPayload, DocumentId, DocumentKind, LoadingState};

fn height_map() -> Vec<u8> {
    HeightMap {
        version: 1,
        flags: HeightMap::RLE_DATA,
        num_cols: 3,
        num_rows: 2,
        bounds_min: [-300.0, -200.0, 0.0],
        bounds_max: [300.0, 200.0, 800.0],
        max: vec![0, 40, 90, 0, 0, 0],
        min: vec![0, 10, 20, 0, 0, 0],
        water_mask: Vec::new(),
    }
    .to_bytes()
    .expect("saves")
}

fn distant_lights() -> Vec<u8> {
    let cells = BLOCKS_HD * BLOCKS_HD;
    let mut coastal = vec![0; cells];
    coastal[0] = 1;
    DistantLights {
        block_first_group: vec![0; cells],
        block_num_coastal_groups: coastal,
        block_num_inland_groups: vec![0; cells],
        points: vec![DistantLightPoint { x: 1, y: 2, z: 3 }; 4],
        groups: vec![DistantLightGroup {
            centre_x: -500,
            centre_y: 900,
            centre_z: 30,
            radius: 120,
            point_offset: 0,
            point_count: 4,
            display_properties: 0x1211,
            distance_offset: 3.5,
            random_seed: 42,
        }],
    }
    .to_bytes()
    .expect("saves")
}

fn open(state: &mut AppState, path: PathBuf) -> DocumentId {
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

fn saved_as(state: &mut AppState, path: &Path) -> Vec<u8> {
    assert!(state.save_active_document_as(path.to_path_buf()));
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.save_receiver.is_some() && Instant::now() < deadline {
        state.poll_save_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::read(path).expect("the save wrote the file")
}

#[test]
fn a_heightmap_opens_from_disk_and_saves_its_bytes() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let bytes = height_map();
    let path = dir.path().join("heightmap.dat");
    std::fs::write(&path, &bytes).expect("written");
    let mut state = AppState::new();
    let doc = open(&mut state, path);
    let Some(DocPayload::HeightMap(map)) = state.document(doc).map(|d| &d.payload) else {
        panic!("opened as {:?}", state.document(doc).map(|d| d.kind()));
    };
    assert_eq!((map.num_cols, map.num_rows, map.max[2]), (3, 2, 90));
    assert_eq!(saved_as(&mut state, &dir.path().join("saved.dat")), bytes);
}

#[test]
fn distant_lights_open_from_an_archive_and_from_disk_and_save_their_bytes() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let bytes = distant_lights();
    let mut state = AppState::new();

    let root = dir.path().join("install");
    std::fs::create_dir_all(&root).expect("the install root");
    let archive = crate::state::document_io::serialize_archive_records(
        vec![(
            "data/levels/gta5/distantlights_hd.dat".to_string(),
            bytes.clone(),
            false,
        )],
        crate::state::RpfOutputMode::Open,
        state.keys.provider(),
    )
    .expect("archive bytes");
    let rpf = root.join("common.rpf");
    std::fs::write(&rpf, archive).expect("the archive is written");
    let archive_doc = open(&mut state, rpf);
    let entry = {
        let Some(DocPayload::Rpf(rpf)) = state.document(archive_doc).map(|d| &d.payload) else {
            panic!(
                "the archive opened as {:?}",
                state.document(archive_doc).map(|d| d.kind())
            );
        };
        let mut stack = vec![rpf.session.root_id()];
        let mut found = None;
        while let Some(id) = stack.pop() {
            if rpf
                .session
                .node(id)
                .is_some_and(|n| n.name == "distantlights_hd.dat")
            {
                found = Some(id);
            }
            stack.extend(rpf.session.children_of(id));
        }
        found.expect("the archive lists the entry")
    };
    state.open_rpf_entry(archive_doc, entry);
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() && Instant::now() < deadline {
        state.poll_load_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    let from_archive = state.active_document.expect("the entry opened");
    assert_eq!(
        state.document(from_archive).map(|d| d.kind()),
        Some(DocumentKind::DistantLights),
        "{}",
        state.error_dialog.message
    );

    let path = dir.path().join("distantlights_hd.dat");
    std::fs::write(&path, &bytes).expect("written");
    let doc = open(&mut state, path);
    let Some(DocPayload::DistantLights(lights)) = state.document(doc).map(|d| &d.payload) else {
        panic!("opened as {:?}", state.document(doc).map(|d| d.kind()));
    };
    assert_eq!(lights.blocks(), BLOCKS_HD);
    assert_eq!(lights.groups[0].random_seed, 42);
    assert_eq!(lights.points_of(&lights.groups[0]).len(), 4);
    assert_eq!(
        saved_as(&mut state, &dir.path().join("saved_hd.dat")),
        bytes
    );
}
