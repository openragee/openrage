//! The dressed ped of the Wardrobe: what the preview reads and draws of a pack, the tools that change it, a texture made from an
//! image dropped on its tile or saved beside it, and the two ways a recook reaches what is open.
//!
//! ⚠ Built with `AppState::from_prefs` and a clothing project in a scratch folder, whose garments are real
//! models and textures from the corpus (the preview reads files, and a dummy one would draw nothing).
//! The ped's own drawables come from an install, so those cases are install-gated.

use std::path::{Path, PathBuf};

use or_io::codec::texture::{save_png, RgbaImage};
use or_source::cook::Recook;
use or_test_support::{game_roots, skip_corpus, skip_install};

use crate::state::os_drop::DropTarget;
use crate::state::tests::support::dressed_ped::{
    first_mesh, fitted_from, staged, staged_with_levels, until, Fitted, WHAT,
};
use crate::state::{AppState, Prefs};

fn png(path: &Path, shade: u8) {
    let data: Vec<u8> = (0..64 * 64)
        .flat_map(|i| [shade, (i % 64) as u8 * 4, (i / 64) as u8 * 4, 255])
        .collect();
    save_png(
        path,
        &RgbaImage {
            width: 64,
            height: 64,
            data,
            is_srgb: true,
        },
    )
    .unwrap();
}

fn fitted() -> Option<Fitted> {
    fitted_from(staged("ydd", 2)?)
}

#[test]
fn switching_the_level_of_detail_changes_what_is_drawn_and_what_is_counted() {
    let Some(models) = staged_with_levels() else {
        return;
    };
    // The levels the file holds models at, which the scene says the garment holds.
    let expected: [usize; 4] = std::array::from_fn(|lod| {
        let asset = or_io::open(&models[0]).expect("a staged model opens");
        usize::from(!crate::render::meshes::meshes_of_asset_at(&asset, lod).is_empty())
    });
    let Some(mut f) = fitted_from(models) else {
        return;
    };
    let jacket = f.jacket.clone();
    f.select(&jacket);
    f.shows(1);
    let scene = f.state.workbench.wardrobe.dressed.scene().unwrap();
    let (high, levels) = (scene.drawn(), scene.levels);
    assert_eq!(high, levels[0], "the high level is drawn to begin with");
    assert_eq!(scene.garments(), 1);
    assert_eq!(
        scene.held, expected,
        "the levels the garment holds models at"
    );
    for (cost, _) in levels.iter().zip(expected).filter(|(_, held)| *held == 0) {
        assert_eq!(
            *cost, levels[0],
            "a level it lacks costs its first, as it is drawn"
        );
    }
    assert!(
        levels[1].triangles > 0 && levels[1].triangles < levels[0].triangles,
        "the staged model has a medium level with fewer triangles: {levels:?}"
    );

    f.state.workbench.wardrobe.dressed.lod = 1;
    until(&mut f.state, "the medium level", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading() && d.scene().is_some_and(|scene| scene.drawn() != high)
    });
    let scene = f.state.workbench.wardrobe.dressed.scene().unwrap();
    assert_eq!(scene.drawn().triangles, levels[1].triangles);
    assert_eq!(
        scene.levels, levels,
        "the table is the same whichever level is drawn"
    );

    f.state.workbench.wardrobe.dressed.lod = 0;
    until(&mut f.state, "the high level again", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading() && d.scene().is_some_and(|scene| scene.drawn() == high)
    });
}

#[test]
fn a_replaced_model_is_drawn_without_reopening_and_its_undo_draws_the_old_one_again() {
    let Some(mut f) = fitted() else { return };
    let Some(spare) = staged("ydd", 6) else {
        return;
    };
    let jacket = f.jacket.clone();
    f.select(&jacket);
    f.shows(1);
    let before = first_mesh(&f);
    // The smallest staged models the fixture did not use: one that is not the jacket's own mesh.
    let replacement = spare
        .into_iter()
        .skip(2)
        .find(|path| {
            let Ok(asset) = or_io::open(path) else {
                return false;
            };
            crate::render::meshes::meshes_of_asset(&asset)
                .first()
                .is_some_and(|m| (m.vertices.len(), m.indices.len()) != before)
        })
        .expect("a staged model with another mesh");

    f.state.replace_model(jacket.clone(), replacement);
    until(&mut f.state, "the replaced model", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading()
            && d.scene().is_some_and(|scene| {
                let Some(mesh) = scene.parts.first().and_then(|p| p.geometry.first()) else {
                    return false;
                };
                (mesh.vertices.len(), mesh.indices.len()) != before
            })
    });

    f.state.undo_last_change();
    until(&mut f.state, "the old model again", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading()
            && d.scene().is_some_and(|scene| {
                let Some(mesh) = scene.parts.first().and_then(|p| p.geometry.first()) else {
                    return false;
                };
                (mesh.vertices.len(), mesh.indices.len()) == before
            })
    });
}

#[test]
fn a_selected_garment_is_worn_alone_when_no_game_is_mounted_and_the_preview_says_so() {
    let Some(mut f) = fitted() else { return };
    let jacket = f.jacket.clone();
    f.select(&jacket);
    f.shows(1);

    let part = &f.scene_parts()[0];
    assert!(
        part.geometry.iter().any(|g| !g.indices.is_empty()),
        "its model was read"
    );
    assert!(part.diffuse.is_some(), "its first texture was read");
    assert_eq!(part.lift, 0.0);
    let notes = f.state.workbench.wardrobe.dressed.notes.join(" | ");
    assert!(notes.contains("No game install is chosen"), "{notes}");
    assert!(f.state.workbench.wardrobe.dressed.scene().unwrap().radius > 0.0);
}

#[test]
fn a_and_b_show_the_ped_without_the_pack_and_with_it() {
    let Some(mut f) = fitted() else { return };
    let jacket = f.jacket.clone();
    f.select(&jacket);
    f.shows(1);
    f.state.workbench.wardrobe.dressed.original = true;
    until(&mut f.state, "A", |s| {
        s.workbench
            .wardrobe
            .dressed
            .scene()
            .is_some_and(|scene| scene.parts.is_empty())
    });
    f.state.workbench.wardrobe.dressed.original = false;
    f.shows(1);
}

#[test]
fn an_image_dropped_on_a_tile_makes_that_variations_texture_and_the_preview_shows_it() {
    let Some(mut f) = fitted() else { return };
    let jacket = f.jacket.clone();
    f.select(&jacket);
    f.state
        .workbench
        .wardrobe
        .dressed
        .variation
        .insert(jacket.clone(), 1);
    f.shows(1);
    let before = f.scene_parts()[0].diffuse.as_ref().unwrap().rgba.clone();
    let (a, b) = (texture_file(&f, 0), texture_file(&f, 1));

    let image = f._dir.path().join("my_edit.png");
    png(&image, 220);
    f.state.workbench.wardrobe.dressed.drop_tile = Some((jacket, 1));
    f.state.handle_os_drop(vec![image], DropTarget::Variant);

    until(&mut f.state, "the preview to show the image", |s| {
        s.workbench.wardrobe.dressed.scene().is_some_and(|scene| {
            scene
                .parts
                .first()
                .and_then(|p| p.diffuse.as_ref())
                .is_some_and(|d| d.rgba != before)
        })
    });
    // The image is the source of that variation, and no other variation changed.
    assert_eq!(texture_file(&f, 0), a);
    assert_ne!(texture_file(&f, 1), b);
    assert!(
        texture_file(&f, 1).ends_with(".textures.src"),
        "{}",
        texture_file(&f, 1)
    );
}

/// The file name of variation `i` of the jacket.
fn texture_file(f: &Fitted, i: usize) -> String {
    let pack = f.state.wardrobe_pack().unwrap();
    let read = pack.read.as_ref().unwrap();
    let g = read.wardrobe.garment(&f.jacket).unwrap();
    g.variations[i]
        .texture
        .as_deref()
        .and_then(|t| t.rsplit('/').next())
        .unwrap()
        .to_string()
}

#[test]
fn the_ped_wears_its_own_drawables_from_the_install_in_every_slot_nothing_selects() {
    let Some(root) = game_roots().into_iter().next() else {
        skip_install(WHAT, "OPENRAGE_GAME_ROOT names no install");
        return;
    };
    let Some(mut f) = fitted() else { return };
    let mut with_keys = crate::state::tests::support::resources::with_keys(&root);
    std::mem::swap(&mut f.state.keys, &mut with_keys.keys);
    let game = crate::state::prefs::Game::detect_from_root(&root).expect("a game's install");
    f.state.prefs.game_paths.set(game, Some(root));
    f.state.prefs.active_game = Some(game);
    let jacket = f.jacket.clone();
    f.select(&jacket);
    until(&mut f.state, "the install's drawables", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading() && d.scene().is_some_and(|scene| scene.parts.len() > 3)
    });
    let scene = f.state.workbench.wardrobe.dressed.scene().unwrap();
    assert!(scene.parts.iter().filter(|p| p.diffuse.is_some()).count() > 3);
    let notes = f.state.workbench.wardrobe.dressed.notes.join(" | ");
    assert!(!notes.contains("No game install is chosen"), "{notes}");
}

#[test]
fn a_cook_that_lands_lets_a_model_ask_the_project_for_its_textures_again() {
    let mut state = AppState::from_prefs(Prefs::default());
    state
        .textures
        .attempted_project
        .insert(crate::state::DocumentId(7));
    state.took_recook(Recook::Cooked {
        source: PathBuf::from("logo.textures.src"),
        output: PathBuf::from("vfs/id/logo.ytd"),
    });
    assert!(
        state.textures.attempted_project.is_empty(),
        "a model opened before its textures were first cooked asks again"
    );
}

#[test]
fn a_file_a_recook_wrote_is_asked_about_as_refreshed_and_not_as_changed_by_somebody_else() {
    use crate::state::document::{DocPayload, Document};
    let dir = tempfile::tempdir().unwrap();
    let cooked = dir.path().join("logo.ytd");
    std::fs::write(&cooked, b"x").unwrap();
    let mut state = AppState::from_prefs(Prefs::default());
    let mut tab = Document::new(
        crate::state::DocumentId(1),
        Some(cooked.clone()),
        DocPayload::Resource(or_io::Asset::TextureDict(Default::default())),
    );
    tab.mark_edited();
    state.documents.push(tab);

    state.took_recook(Recook::Cooked {
        source: dir.path().join("logo.textures.src"),
        output: cooked.clone(),
    });
    assert_eq!(
        state.prompts.reload_conflicts,
        std::slice::from_ref(&cooked),
        "a tab with edits asks first"
    );
    assert!(state.workbench.refreshed.contains(&cooked));

    // Somebody else changing a file is not a refresh.
    let other = dir.path().join("other.ytd");
    state.prompts.reload_conflicts.push(other.clone());
    assert!(!state.workbench.refreshed.contains(&other));

    state.answer_reload_conflicts(false);
    assert!(state.prompts.reload_conflicts.is_empty());
    assert!(
        state.workbench.refreshed.is_empty(),
        "the answer forgets what was asked"
    );
}

#[test]
fn a_turntable_batch_draws_one_picture_of_each_garment_and_no_two_pictures_are_the_same() {
    let Some(mut f) = fitted() else { return };
    if let Err(why) = crate::self_check::headless_bridge() {
        skip_corpus(WHAT, &why);
        return;
    }
    for turns in [1u32, 4] {
        let folder = f._dir.path().join(format!("pictures-{turns}"));
        f.state
            .start_catalogue(folder.clone(), turns)
            .expect("the pack has two garments with models");
        until(&mut f.state, "the catalogue", |s| {
            (s.workbench.wardrobe.dressed.catalogue.as_ref()).is_some_and(|c| c.is_finished())
        });
        let job = f.state.workbench.wardrobe.dressed.catalogue.take().unwrap();
        assert!(job.failed.is_empty(), "{:?}", job.failed);
        assert_eq!(job.written, 2 * turns as usize);

        let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        assert_eq!(
            files.len(),
            2 * turns as usize,
            "one picture of each garment for each turn: {files:?}"
        );
        let bytes: Vec<Vec<u8>> = files.iter().map(|p| std::fs::read(p).unwrap()).collect();
        let distinct: std::collections::HashSet<&Vec<u8>> = bytes.iter().collect();
        assert_eq!(distinct.len(), bytes.len(), "no two pictures are the same");
        for file in &files {
            let picture = image::open(file).expect("a picture").to_rgba8();
            let drawn = picture.pixels().filter(|p| p.0[3] > 0).count();
            assert!(drawn > 0, "{} drew nothing", file.display());
        }
    }
}

#[test]
fn each_preset_of_the_animation_is_a_clip_of_the_installs_default_movement_and_drives_the_whole_ped(
) {
    let Some(root) = game_roots().into_iter().next() else {
        skip_install(WHAT, "OPENRAGE_GAME_ROOT names no install");
        return;
    };
    let Some(mut f) = fitted() else { return };
    let mut with_keys = crate::state::tests::support::resources::with_keys(&root);
    std::mem::swap(&mut f.state.keys, &mut with_keys.keys);
    let game = crate::state::prefs::Game::detect_from_root(&root).expect("a game's install");
    f.state.prefs.game_paths.set(game, Some(root));
    f.state.prefs.active_game = Some(game);
    let jacket = f.jacket.clone();
    f.select(&jacket);
    until(&mut f.state, "the ped's own drawables", |s| {
        let d = &s.workbench.wardrobe.dressed;
        !d.is_reading() && d.skeleton(s.dressed_ped()).is_some()
    });

    for (at, preset) in crate::state::workbench::PRESETS.iter().enumerate() {
        f.state.workbench.wardrobe.dressed.stop_clip();
        f.state.play_preset(at);
        until(&mut f.state, preset.label, |s| {
            let d = &s.workbench.wardrobe.dressed;
            !d.is_animating() || d.motion.is_some() || d.clip_note.is_some()
        });
        let dressed = &f.state.workbench.wardrobe.dressed;
        let motion = dressed
            .motion
            .as_ref()
            .unwrap_or_else(|| panic!("{} did not play: {:?}", preset.label, dressed.clip_note));
        assert!(motion.transport.playing && motion.transport.is_looping());
        assert!(
            motion.report.resolved > 0,
            "{} drives no bone of the ped",
            preset.label
        );
    }
}

#[test]
fn a_head_of_the_peds_own_that_the_menu_offers_is_drawn_and_no_file_of_it_is_missing() {
    use or_wardrobe::dress::BaseEdit;
    use or_wardrobe::Component;
    let Some(root) = game_roots().into_iter().next() else {
        skip_install(WHAT, "OPENRAGE_GAME_ROOT names no install");
        return;
    };
    let Some(mut f) = fitted() else { return };
    let mut with_keys = crate::state::tests::support::resources::with_keys(&root);
    std::mem::swap(&mut f.state.keys, &mut with_keys.keys);
    let game = crate::state::prefs::Game::detect_from_root(&root).expect("a game's install");
    f.state.prefs.game_paths.set(game, Some(root));
    f.state.prefs.active_game = Some(game);
    let jacket = f.jacket.clone();
    f.select(&jacket);
    until(&mut f.state, "the ped with the jacket", |s| {
        s.dressed_is_settled()
            && s.workbench
                .wardrobe
                .dressed
                .scene()
                .is_some_and(|x| x.parts.len() > 3)
    });
    let dressed = f.scene_parts().len();
    let ped = f.state.dressed_ped();
    let heads = (f.state.workbench.wardrobe.dressed).base_drawables(ped, Component::Head);
    assert!(
        heads > 12,
        "the ped has heads beyond the base head of each tone"
    );
    // Heads that are not the first of a tone, which a white tone does not give the name of.
    for n in [2, 3, 5, 7, 11, heads as u32 - 1] {
        f.state
            .workbench
            .wardrobe
            .dressed
            .base_edits
            .insert(Component::Head, BaseEdit::Drawable(n));
        until(&mut f.state, "the head", |s| s.dressed_is_settled());
        let notes = f.state.workbench.wardrobe.dressed.notes.join(" | ");
        assert!(
            !notes.contains("is not in the install"),
            "head {n}: {notes}"
        );
        assert_eq!(f.scene_parts().len(), dressed, "head {n} is drawn: {notes}");
    }
}
