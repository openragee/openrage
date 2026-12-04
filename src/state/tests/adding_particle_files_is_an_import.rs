//! Adding particle files to a pack is an import: it decompiles on the import worker and shows as that job, and it is one step of
//! History that Undo takes back with the sources it made and their place in the pack.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder, like `the_project_history`.

use std::path::{Path, PathBuf};

use or_particles::Particles;

use crate::state::front_door::{NewProject, Template};
use crate::state::tests::support::project_history::{open, until, write};
use crate::state::AppState;

const SOURCE: &str = "fx_test.particles.src";

/// The Particles project `sparks` in `dir`, opened in a state, and the folder of its pack.
fn a_particles_project(dir: &Path) -> (AppState, PathBuf) {
    let mut draft = NewProject::new(Template::Particles, dir.to_path_buf());
    draft.set_name("sparks".into());
    let file = draft.create().expect("a project").file;
    let mut state = open(&file);
    until(&mut state, "the pack to be read", |s| {
        s.particles_pack().is_some()
    });
    let folder = state.particles_pack().expect("the pack").folder.clone();
    (state, folder)
}

/// A `.ypt` called `name` in a folder of `dir` that a drop would name.
fn dropped(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join("drop").join(name);
    write(&path, bytes);
    path
}

fn sources_of(folder: &Path) -> Vec<String> {
    Particles::read(folder)
        .expect("the pack's model")
        .assets
        .into_iter()
        .map(|asset| asset.source)
        .collect()
}

#[test]
fn one_undo_takes_the_added_files_out_of_the_pack_and_one_redo_puts_them_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, folder) = a_particles_project(dir.path());
    let ypt = or_particle_model::sample::list_of("fx_test", &["fx_spark"]);
    state.add_particles(vec![dropped(dir.path(), "fx_test.ypt", &ypt)]);
    until(&mut state, "the import", |s| {
        !s.workbench.imports.is_running()
    });
    assert!(folder.join(SOURCE).is_dir());

    let said = state
        .undo_project()
        .expect("the add is a step to take back");
    assert!(said.starts_with("Added 1 particle file"), "{said}");
    assert!(
        !folder.join(SOURCE).exists(),
        "Undo left the source the add made"
    );
    assert!(
        sources_of(&folder).is_empty(),
        "Undo left an asset that names a source that is gone: {:?}",
        sources_of(&folder)
    );

    state.redo_project().expect("and make it again");
    assert!(folder.join(SOURCE).is_dir());
    assert_eq!(sources_of(&folder), [SOURCE]);
}
