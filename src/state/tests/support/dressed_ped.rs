//! A ped fitted with staged garments, and the wait for its jobs.

use crate::state::front_door::{NewProject, Template};
use crate::state::os_drop::DropTarget;
use crate::state::{AppState, Prefs, Workspace};
use or_test_support::{skip_corpus, Corpus, TARGET_GEN8};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) const WHAT: &str = "the_dressed_ped";

const C: &str = "mp_m_freemode_01_mp_m_t";

pub(crate) fn until(state: &mut AppState, what: &str, done: impl Fn(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        state.poll_workbench();
        if done(state) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what} never happened; the preview says {:?}; the history says:\n{}",
            state.workbench.wardrobe.dressed.notes,
            state
                .workbench
                .history()
                .iter()
                .map(|e| e.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The smallest staged files of `extension` that open and, for a model, hold geometry.
pub(crate) fn staged(extension: &str, count: usize) -> Option<Vec<PathBuf>> {
    let mut files = Corpus::new(env!("CARGO_MANIFEST_DIR"), extension)
        .target(TARGET_GEN8)
        .find_or_skip(WHAT)?;
    files.sort_by_key(|p| std::fs::metadata(p).map_or(u64::MAX, |m| m.len()));
    let usable: Vec<PathBuf> = files
        .into_iter()
        .take(150)
        .filter(|path| {
            let Ok(asset) = or_io::open(path) else {
                return false;
            };
            match extension {
                "ydd" => !crate::render::meshes::meshes_of_asset(&asset).is_empty(),
                _ => true,
            }
        })
        .take(count)
        .collect();
    if usable.len() < count {
        skip_corpus(
            WHAT,
            format!("fewer than {count} usable .{extension} files"),
        );
        return None;
    }
    Some(usable)
}

/// A clothing project holding a jacket (two textures) and a pair of shoes, open on the Wardrobe.
pub(crate) struct Fitted {
    pub(crate) state: AppState,
    pub(crate) jacket: String,
    pub(crate) shoes: String,
    /// Last, so the workers and the watchers are gone before their folder is.
    pub(crate) _dir: tempfile::TempDir,
}

/// What the first mesh of the first part is made of, which another model does not share.
pub(crate) fn first_mesh(f: &Fitted) -> (usize, usize) {
    let mesh = &f.scene_parts()[0].geometry[0];
    (mesh.vertices.len(), mesh.indices.len())
}

/// The smallest staged model whose medium level has fewer triangles than its high one, and the smallest other one.
pub(crate) fn staged_with_levels() -> Option<Vec<PathBuf>> {
    let mut files = Corpus::new(env!("CARGO_MANIFEST_DIR"), "ydd")
        .target(TARGET_GEN8)
        .find_or_skip(WHAT)?;
    files.sort_by_key(|p| std::fs::metadata(p).map_or(u64::MAX, |m| m.len()));
    let triangles = |asset: &or_io::Asset, lod| -> usize {
        (crate::render::meshes::meshes_of_asset_at(asset, lod).iter())
            .map(|m| m.indices.len() / 3)
            .sum()
    };
    let opened: Vec<(PathBuf, or_io::Asset)> = files
        .into_iter()
        .take(150)
        .filter_map(|path| Some((path.clone(), or_io::open(&path).ok()?)))
        .collect();
    let many = opened.iter().find(|(_, asset)| {
        (1..triangles(asset, 0)).contains(&triangles(asset, 1)) && triangles(asset, 1) > 0
    });
    let other = opened
        .iter()
        .find(|(path, asset)| Some(path) != many.map(|m| &m.0) && triangles(asset, 0) > 0);
    let (Some(many), Some(other)) = (many, other) else {
        skip_corpus(WHAT, "no staged model has a lighter medium level");
        return None;
    };
    Some(vec![many.0.clone(), other.0.clone()])
}

pub(crate) fn fitted_from(models: Vec<PathBuf>) -> Option<Fitted> {
    fitted_dropping(models, false)
}

/// The same pack with a hat in it as well, which is a third garment and the second model worn on the head.
pub(crate) fn fitted_dropping(models: Vec<PathBuf>, with_hat: bool) -> Option<Fitted> {
    let textures = staged("ytd", 3)?;
    let dir = tempfile::tempdir().unwrap();
    let mut draft = NewProject::new(Template::Clothing, dir.path().to_path_buf());
    draft.set_name("tshirts".into());
    let created = draft.create().expect("the template makes a project");
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state.load_project_from(created.file.clone());
    until(&mut state, "the project's scan", |s| {
        s.workbench.is_scanned()
    });

    let drop = dir.path().join("drop");
    std::fs::create_dir_all(&drop).unwrap();
    let copy = |from: &Path, name: String| {
        let to = drop.join(name);
        std::fs::copy(from, &to).unwrap();
        to
    };
    let mut dropped = vec![
        copy(&models[0], format!("{C}^jbib_000_u.ydd")),
        copy(&textures[0], format!("{C}^jbib_diff_000_a_uni.ytd")),
        copy(&textures[1], format!("{C}^jbib_diff_000_b_uni.ytd")),
        copy(&models[1], format!("{C}^feet_000_u.ydd")),
        copy(&textures[2], format!("{C}^feet_diff_000_a_uni.ytd")),
    ];
    if with_hat {
        dropped.push(copy(&models[1], format!("{C}^p_head_000.ydd")));
        dropped.push(copy(&textures[2], format!("{C}^p_head_diff_000_a.ytd")));
    }
    let garments = 2 + usize::from(with_hat);
    state.handle_os_drop(dropped, DropTarget::Wardrobe);
    until(&mut state, "the drop", |s| {
        s.wardrobe_pack()
            .and_then(|p| p.read.as_ref().ok())
            .is_some_and(|read| read.wardrobe.garments.len() == garments)
    });
    let pack = state.wardrobe_pack().unwrap();
    let wardrobe = &pack.read.as_ref().unwrap().wardrobe;
    let id_of = |slot: &str| {
        wardrobe
            .garments
            .iter()
            .find(|g| g.model.as_deref().is_some_and(|m| m.contains(slot)))
            .unwrap()
            .id
            .clone()
    };
    let (jacket, shoes) = (id_of("jbib"), id_of("feet"));
    state.active_workspace = Workspace::Wardrobe;
    Some(Fitted {
        state,
        jacket,
        shoes,
        _dir: dir,
    })
}

impl Fitted {
    pub(crate) fn select(&mut self, id: &str) {
        let module = self.state.wardrobe_module_id().unwrap();
        self.state.select_garment(&module, Some(id.to_string()));
    }

    /// Poll until the preview has drawn `parts` parts of a scene it is not waiting to replace.
    pub(crate) fn shows(&mut self, parts: usize) {
        until(&mut self.state, "the preview", |s| {
            let d = &s.workbench.wardrobe.dressed;
            !d.is_reading() && d.scene().is_some_and(|scene| scene.parts.len() == parts)
        });
    }

    pub(crate) fn scene_parts(&self) -> &[crate::state::workbench::dressed::scene::ScenePart] {
        &self
            .state
            .workbench
            .wardrobe
            .dressed
            .scene()
            .expect("a scene")
            .parts
    }
}
