//! An edit stays where it was made: what the grid writes is held by the document's contents, so
//! every later save writes it too, and the grid writes into the document it describes.

use std::path::{Path, PathBuf};

use or_io::decl::Gen8;
use or_io::desc::ScalarValue;
use or_io::gta5::gen8::EntryData;
use or_io::gta5::{File as _, GtaDrawable, RmcDrawable};
use or_test_support::skip_corpus;

use crate::state::tests::support::archives::save;
use crate::state::tests::support::inspector::{
    drawable_with_a_material, edit_a_material, grid_row, open,
};
use crate::state::{AppState, DocumentId};

/// What `path` holds now, read as a Legacy drawable.
fn on_disk(path: &Path) -> GtaDrawable {
    let bytes = std::fs::read(path).expect("saved");
    <GtaDrawable>::from_bytes(&bytes).expect("what was saved reads back")
}

fn material_value(drawable: &RmcDrawable<Gen8>, (shader, entry): (usize, usize)) -> f32 {
    let shaders = &drawable.shader_group.as_deref().expect("materials").shaders;
    match &shaders[shader].entries[entry].data {
        EntryData::Float(rows) => rows[0].x,
        EntryData::Texture(_) => panic!("the entry holds a texture"),
    }
}

/// A staged drawable opened from a scratch copy, its first switch distance set in the grid.
struct Edited {
    _dir: tempfile::TempDir,
    path: PathBuf,
    state: AppState,
    doc: DocumentId,
    material: (usize, usize),
    opened: f32,
    distance: f32,
}

fn edited(what: &str) -> Option<Edited> {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let Some((path, material)) = drawable_with_a_material(dir.path()) else {
        skip_corpus(what, "no staged Legacy .ydr carries a material value");
        return None;
    };
    let mut state = AppState::new();
    state.documents.clear();
    let doc = open(&mut state, &path);
    let opened = on_disk(&path).base.lod_group.lod_distances[0];
    let distance = opened + 137.5;
    let (label, edit) = grid_row(&state, doc, "Distances [0]");
    assert!(state.patch_scalar(doc, &label, edit, ScalarValue::F32(distance)));
    Some(Edited {
        _dir: dir,
        path,
        state,
        doc,
        material,
        opened,
        distance,
    })
}

#[test]
fn a_grid_edit_survives_a_save_a_material_edit_and_a_second_save() {
    let Some(mut e) = edited("a_grid_edit_survives_a_save_a_material_edit_and_a_second_save")
    else {
        return;
    };
    save(&mut e.state, e.doc);
    let value = edit_a_material(&mut e.state, e.doc, e.material);
    save(&mut e.state, e.doc);

    let saved = on_disk(&e.path);
    assert_eq!(
        saved.base.lod_group.lod_distances[0], e.distance,
        "the second save dropped the grid's edit"
    );
    assert_eq!(material_value(&saved.base, e.material), value);
}

#[test]
fn an_undone_grid_edit_is_not_written_by_a_later_save() {
    let Some(mut e) = edited("an_undone_grid_edit_is_not_written_by_a_later_save") else {
        return;
    };
    // The gesture ends before the undo, so nothing but the undo reads the image back.
    e.state.seal_edits();
    assert!(e.state.undo().is_some());
    let value = edit_a_material(&mut e.state, e.doc, e.material);
    save(&mut e.state, e.doc);

    let saved = on_disk(&e.path);
    assert_eq!(
        saved.base.lod_group.lod_distances[0], e.opened,
        "the save wrote the grid's undone edit"
    );
    assert_eq!(material_value(&saved.base, e.material), value);
}
