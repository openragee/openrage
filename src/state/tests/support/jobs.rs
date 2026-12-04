//! Background jobs held running or ended, and the packs and exports they read.

use crate::state::convert::{Converted, ConvertedFile};
use crate::state::document_io::empty_file_bytes_for_kind;
use crate::state::gltf::{Asked, Export, ExportChoice};
use crate::state::jobs::JobKind;
use crate::state::tests::support::archives::{archive, errors};
use crate::state::{AppState, DocumentKind};
use or_interchange::Scene;
use or_io::Generation;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const BUILD: &str = "DLC pack mypack";

/// A DLC pack `mypack` being built in `state` from a folder of `scratch`: the folder inside it that the build reads.
fn pack_built_from(state: &mut AppState, scratch: &Path) -> PathBuf {
    let source = scratch.join("mypack_src");
    let props = source.join("x64").join("levels").join("gta5").join("props");
    std::fs::create_dir_all(&props).expect("the folders");
    std::fs::write(props.join("props.ityp"), b"archetypes").expect("a file of the pack");
    state.ask_dlc_pack(source);
    if let Some(asked) = state.bg.dlc_pack.asked.as_mut() {
        asked.spec.name = "mypack".into();
        asked.recheck();
    }
    state.create_dlc_pack(scratch.join("built"));
    assert!(
        running(state, JobKind::DlcPack),
        "the build did not start: {:?}",
        errors(state)
    );
    props
}

/// A DLC pack `mypack` being built from a folder: the state, and the folder inside it that the build reads.
pub(crate) fn building(scratch: &Path) -> (AppState, PathBuf) {
    let mut state = AppState::new();
    let props = pack_built_from(&mut state, scratch);
    (state, props)
}

/// What a conversion made of files called `names`, as its worker hands it over.
pub(crate) fn made(names: &[&str]) -> Converted {
    let file = |name: &&str| ConvertedFile {
        name: name.to_string(),
        outcome: Ok(or_io::gta5::retarget::Retargeted {
            from: Generation::Gen8,
            to: Generation::Gen9,
            bytes: b"converted".to_vec(),
            report: Default::default(),
        }),
    };
    Converted {
        files: names.iter().map(file).collect(),
        without_database: true,
        of_document: false,
    }
}

/// A glTF export of `scene`, worked out and waiting on where it goes.
pub(crate) fn exported(scene: Scene) -> Asked {
    Asked::Export(Export {
        name: "prop.ydr".into(),
        bytes: Arc::new(Vec::new()),
        choice: ExportChoice {
            entry: None,
            every_lod: false,
            textures: true,
            glb: true,
        },
        drawables: Vec::new(),
        made: Some(Ok(scene)),
        gta6: None,
    })
}

/// Whether `files` are all there, as `files` lists them.
pub(crate) fn all_there(files: &[PathBuf]) -> bool {
    files.iter().all(|file| file.is_file())
}

pub(crate) const DEADLINE: Duration = Duration::from_secs(60);

pub(crate) fn running(state: &AppState, kind: JobKind) -> bool {
    (state.running_jobs().iter()).any(|job| job.kind == kind)
}

/// Tick the jobs until the one of `kind` has ended.
pub(crate) fn ended(state: &mut AppState, kind: JobKind) {
    let until = Instant::now() + DEADLINE;
    while running(state, kind) {
        assert!(Instant::now() < until, "the {kind:?} job never ended");
        state.poll_jobs();
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn named(state: &AppState, job: &str) -> bool {
    errors(state).iter().any(|e| e.contains(job))
}

/// `a.rpf`: a drawable to convert, two texts to compare and a note to edit.
pub(crate) fn shipped() -> Vec<u8> {
    let ydr = empty_file_bytes_for_kind(DocumentKind::Ydr).expect("a blank drawable");
    archive(&[
        ("prop.ydr", &ydr),
        ("a.txt", b"left"),
        ("b.txt", b"right"),
        ("notes.txt", b"shipped"),
    ])
}

/// Draws the status bar, returning each labelled widget and its centre.
pub(crate) fn frame(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 900.0),
        )),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| crate::ui::panels::status_bar::draw(ui, state));
    output
        .platform_output
        .accesskit_update
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let b = node.bounds()?;
                    let centre =
                        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
                    let text = node.label().or_else(|| node.value())?;
                    Some((text.to_string(), centre))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn click(ctx: &egui::Context, state: &mut AppState, naming: &str) {
    let shown = frame(ctx, state, Vec::new());
    let at = shown
        .iter()
        .find(|(label, _)| label == naming)
        .unwrap_or_else(|| panic!("nothing on screen is labelled `{naming}`: {shown:?}"))
        .1;
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(ctx, state, vec![egui::Event::PointerMoved(at), press(true)]);
    frame(ctx, state, vec![press(false)]);
}
