//! A click in the viewport selects the geometry under it in the Outline, `F` frames it and `Home`
//! frames everything, and a restart keeps the shading mode; the viewport draws each level of detail
//! and a drawable's bound on request, and its overlays, tiles and framing show what they say.

use std::path::PathBuf;

use glam::Vec3;
use or_renderer::{OrbitCamera, ShadingMode};
use or_test_support::{skip_corpus, Corpus, TARGET_GEN8, TARGET_GEN9};

use crate::render::meshes::{drawable_parts, Material, MeshUpload};
use crate::render::viewport::pick::{select_under, Ray};
use crate::render::viewport::CameraInputs;
use crate::state::prefs::{load_prefs_from, save_prefs_to, Prefs};
use crate::state::{AppState, DocPayload, DocumentId, SelectionKey};
use crate::ui::commands::Action;
use crate::ui::shortcuts::{action_for, ShortcutMods};
use crate::ui::theme;

/// How far from the face it looks at the camera stands, beyond the near plane's 0.05.
const AWAY: f32 = 0.1;

/// A geometry the viewport draws, by its model's and its own index, and its mesh.
type Part = ((usize, usize), MeshUpload);

/// The first staged file of `extension` and `target` that `drawn` finds something in.
pub(in crate::state) fn staged<T>(
    extension: &str,
    target: &str,
    drawn: impl Fn(&or_io::Asset) -> Option<T>,
) -> Option<(PathBuf, or_io::Asset, T)> {
    let files = Corpus::new(env!("CARGO_MANIFEST_DIR"), extension)
        .target(target)
        .find();
    files.into_iter().find_map(|path| {
        let asset = or_io::open(&path).ok()?;
        let found = drawn(&asset)?;
        Some((path, asset, found))
    })
}

/// What a drawable's first level of detail draws, where that is two geometries or more.
pub(in crate::state) fn two_or_more(asset: &or_io::Asset) -> Option<Vec<Part>> {
    let parts = match asset {
        or_io::Asset::Drawable(d) => drawable_parts(&d.base, 0, None),
        or_io::Asset::DrawableGen9(d) => drawable_parts(&d.base, 0, None),
        _ => return None,
    };
    (parts.len() >= 2).then_some(parts)
}

fn triangles(upload: &MeshUpload) -> Vec<[Vec3; 3]> {
    let corner = |i: u32| Vec3::from(upload.vertices[i as usize].position);
    (upload.indices.as_chunks::<3>().0.iter())
        .map(|t| [corner(t[0]), corner(t[1]), corner(t[2])])
        .collect()
}

/// Whether the segment `p q` passes through the triangle, by the signs of the volumes they span.
fn crosses(p: Vec3, q: Vec3, [a, b, c]: [Vec3; 3]) -> bool {
    let volume = |w: Vec3, x: Vec3, y: Vec3, z: Vec3| (x - w).cross(y - w).dot(z - w);
    if volume(a, b, c, p).signum() == volume(a, b, c, q).signum() {
        return false;
    }
    let sides = [volume(p, q, a, b), volume(p, q, b, c), volume(p, q, c, a)];
    sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
}

/// The centre of one of `target`'s faces, and the side of it a camera `AWAY` sees it from with no
/// other geometry between.
fn a_face_in_sight(parts: &[Part], target: (usize, usize)) -> Option<(Vec3, Vec3)> {
    let (_, upload) = parts.iter().find(|(part, _)| *part == target)?;
    let others: Vec<[Vec3; 3]> = (parts.iter())
        .filter(|(part, _)| *part != target)
        .flat_map(|(_, upload)| triangles(upload))
        .collect();
    let area = |[a, b, c]: &[Vec3; 3]| (*b - *a).cross(*c - *a).length();
    // ⚠ A camera looking straight down the world's up has no view matrix, so it leans.
    let lean = |side: Vec3| match side.z.abs() > 0.99 {
        true => (side + Vec3::X * 0.3).normalize(),
        false => side,
    };
    let mut faces = triangles(upload);
    faces.sort_by(|x, y| area(y).total_cmp(&area(x)));
    faces.into_iter().find_map(|face| {
        let normal = (face[1] - face[0])
            .cross(face[2] - face[0])
            .try_normalize()?;
        let centre = (face[0] + face[1] + face[2]) / 3.0;
        [lean(normal), lean(-normal)]
            .into_iter()
            .find(|side| {
                let (eye, short) = (centre + *side * AWAY, centre + *side * 1e-3);
                !others.iter().any(|other| crosses(eye, short, *other))
            })
            .map(|side| (centre, side))
    })
}

/// The last geometry drawn, and one of its faces in sight.
pub(in crate::state) fn the_last_in_sight(parts: &[Part]) -> Option<((usize, usize), Vec3, Vec3)> {
    let target = parts.last()?.0;
    let (centre, normal) = a_face_in_sight(parts, target)?;
    Some((target, centre, normal))
}

/// A click at the middle of the viewport, drawn through a camera `AWAY` from `at` towards `eye`.
fn click(state: &mut AppState, at: Vec3, eye: Vec3) {
    let camera = OrbitCamera {
        target: at,
        yaw: eye.y.atan2(eye.x),
        pitch: eye.z.asin(),
        distance: AWAY,
        ..OrbitCamera::default()
    };
    let rect = egui::Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(800.0, 500.0));
    let ray = Ray::at(&camera, rect, (1200, 750), rect.center()).expect("a ray");
    select_under(state, &ray);
}

/// The centre of the box the drawable ships for one geometry.
fn box_centre<T: Material>(
    drawable: &or_io::gta5::RmcDrawable<T>,
    (model, geometry): (usize, usize),
) -> Vec3 {
    let model = &drawable.lod_group.lods[0].models[model];
    let slot = or_io::codec::mesh::aabb_slot_of(model.geometries.len(), geometry).expect("a box");
    let b = &model.aabbs[slot];
    (Vec3::new(b.min.x, b.min.y, b.min.z) + Vec3::new(b.max.x, b.max.y, b.max.z)) * 0.5
}

/// Whether the Outline, drawn too short to show every row unscrolled, shows a row labelled `label`
/// once it has settled.
pub(in crate::state) fn the_outline_shows(state: &mut AppState, label: &str) -> bool {
    the_outline_settles_with(state, |screen, output| {
        let update = output.platform_output.accesskit_update?;
        Some(update.nodes.iter().any(|(_, node)| {
            let centre = node
                .bounds()
                .map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
            node.label().is_some_and(|text| text.contains(label))
                && centre.is_some_and(|at| screen.contains(at))
        }))
    })
}

/// Whether the Outline, settled as above, shows a row labelled `label` in the colour of a selected
/// row; egui does not tell a screen reader which row of a list is selected.
pub(in crate::state) fn the_outline_selects(state: &mut AppState, label: &str) -> bool {
    // The palette it compares with is the process's: a theme test must not flip it between the draw and the read
    let _serial = crate::ui::theme::serial();
    /// The colour of the last section of the text `shape` paints that holds `label`, which is the
    /// row's label after its icon, where the text is on the screen.
    fn colour_of(shape: &egui::Shape, label: &str, screen: egui::Rect) -> Option<egui::Color32> {
        match shape {
            egui::Shape::Vec(shapes) => shapes
                .iter()
                .find_map(|shape| colour_of(shape, label, screen)),
            egui::Shape::Text(text)
                if text.galley.text().contains(label) && screen.contains(text.pos) =>
            {
                text.galley.job.sections.last().map(|s| s.format.color)
            }
            _ => None,
        }
    }
    the_outline_settles_with(state, |screen, output| {
        let colour = (output.shapes.iter()).find_map(|c| colour_of(&c.shape, label, screen));
        Some(colour == Some(theme::ACCENT_TEXT.get()))
    })
}

/// Draws the Outline for forty frames on a screen too short to show every row unscrolled, and
/// answers what `judge` said of the last frame it judged.
fn the_outline_settles_with(
    state: &mut AppState,
    mut judge: impl FnMut(egui::Rect, egui::FullOutput) -> Option<bool>,
) -> bool {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 70.0));
    let mut shown = false;
    for frame in 0..40 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) / 30.0),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            crate::ui::panels::hierarchy::draw_outline(ui, state)
        });
        if let Some(judged) = judge(screen, output) {
            shown = judged;
        }
    }
    shown
}

pub(in crate::state) fn opened(
    path: &std::path::Path,
    asset: or_io::Asset,
) -> (AppState, DocumentId) {
    let mut state = AppState::from_prefs(Prefs::default());
    let doc = state.insert_document(path.to_path_buf(), DocPayload::Resource(asset), None, None);
    (state, doc)
}

#[test]
fn a_click_selects_the_geometry_under_the_cursor_in_the_outline_f_frames_it_and_a_restart_keeps_the_mode(
) {
    const WHAT: &str = "a_click_selects_the_geometry_under_the_cursor_in_the_outline_f_frames_it_and_a_restart_keeps_the_mode";
    for target in [TARGET_GEN8, TARGET_GEN9] {
        let Some((path, asset, parts)) = staged("ydr", target, two_or_more) else {
            skip_corpus(WHAT, format_args!("no {target} .ydr draws two geometries"));
            continue;
        };
        let ((model, geometry), centre, normal) = the_last_in_sight(&parts)
            .unwrap_or_else(|| panic!("{}: no face of its last geometry in sight", path.display()));
        let its_box = match &asset {
            or_io::Asset::Drawable(d) => box_centre(&d.base, (model, geometry)),
            or_io::Asset::DrawableGen9(d) => box_centre(&d.base, (model, geometry)),
            _ => unreachable!("staged as a drawable"),
        };
        let (mut state, doc) = opened(&path, asset);
        let all = state.step_viewport_camera(CameraInputs::default()).target;

        click(&mut state, centre, normal);
        let geometry_row = SelectionKey::Lod {
            lod: 0,
            model: model as u16,
            geom: Some(geometry as u32),
        };
        assert_eq!(
            state.selection.selected(doc),
            Some(geometry_row),
            "{}: a click on geometry {geometry} of model {model} selected another row",
            path.display()
        );
        assert!(
            the_outline_shows(&mut state, &format!("Geometry {geometry} \u{2022}")),
            "{}: the Outline does not show the row of geometry {geometry}",
            path.display()
        );

        let key = |key| action_for(ShortcutMods::none(), key, &state.prefs);
        assert_eq!(key(egui::Key::F), Some(Action::FrameSelection));
        assert_eq!(key(egui::Key::Home), Some(Action::FrameAll));
        let framed = state
            .step_viewport_camera(CameraInputs {
                frame_selection: true,
                ..CameraInputs::default()
            })
            .target;
        assert_eq!(
            framed,
            its_box,
            "{}: F framed something other than the geometry clicked",
            path.display()
        );
        assert_ne!(framed, all, "{}: F framed everything", path.display());
    }

    let mut state = AppState::from_prefs(Prefs::default());
    state.remember_shading_mode(ShadingMode::Shaded);
    let dir = tempfile::tempdir().expect("a scratch folder");
    let file = dir.path().join("prefs.json");
    save_prefs_to(&file, &state.prefs);
    let restarted = AppState::from_prefs(load_prefs_from(&file));
    assert_eq!(restarted.prefs.viewport.shading, ShadingMode::Shaded);
}

/// Whether the viewport's row of controls, drawn at the default window size, shows `text`.
pub(in crate::state) fn the_row_shows(state: &mut AppState, text: &str) -> bool {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    (the_row(&ctx, state, Vec::new()).iter()).any(|(shown, _)| shown.contains(text))
}

/// One frame of the viewport's row of controls at the default window size, given `events`: what
/// it shows, and where.
fn the_row(
    ctx: &egui::Context,
    state: &mut AppState,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    let rect = egui::Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(800.0, 500.0));
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        crate::ui::panels::viewport::drawable_row::draw(ui, rect, rect.top() + 36.0, state)
    });
    let nodes = output.platform_output.accesskit_update.map(|u| u.nodes);
    (nodes.unwrap_or_default().iter())
        .filter_map(|(_, node)| {
            let shown = node.value().or(node.label())?;
            let b = node.bounds()?;
            let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            Some((shown.to_string(), at))
        })
        .collect()
}

/// Click the control the viewport's row labels `label`, as a pointer does; whether there is one.
pub(in crate::state) fn click_in_the_row(state: &mut AppState, label: &str) -> bool {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let shown = the_row(&ctx, state, Vec::new());
    let Some(at) = (shown.into_iter()).find_map(|(text, at)| text.contains(label).then_some(at))
    else {
        return false;
    };
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    the_row(
        &ctx,
        state,
        vec![egui::Event::PointerMoved(at), press(true)],
    );
    the_row(&ctx, state, vec![press(false)]);
    true
}

/// Every rectangle a frame painted or laid a labelled widget out in.
fn drawn_rects(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let painted = (output.shapes.iter()).filter_map(|clipped| match &clipped.shape {
        egui::Shape::Rect(shape) => Some(("a box".to_string(), shape.rect)),
        egui::Shape::Text(text) => Some((
            text.galley.text().to_string(),
            text.galley.rect.translate(text.pos.to_vec2()),
        )),
        _ => None,
    });
    let nodes = output.platform_output.accesskit_update.as_ref();
    let widgets =
        (nodes.map(|u| u.nodes.as_slice()).unwrap_or_default().iter()).filter_map(|(_, node)| {
            let b = node.bounds()?;
            let rect = egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            );
            Some((node.label().unwrap_or("a widget").to_string(), rect))
        });
    painted.chain(widgets).collect()
}

#[test]
fn the_overlays_leave_the_axis_gizmo_clear_and_fit_a_narrow_viewport() {
    use crate::render::debug_channel::DebugChannel;
    use crate::ui::panels::viewport::layout::column;
    use crate::ui::panels::viewport::{
        draw_channel_selector, draw_shaded_hud_bar, draw_viewport_overlay, mode_bar_height,
    };
    let mut state = AppState::from_prefs(Prefs::default());
    let offered = [DebugChannel::Normal];
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
    let sizes = [
        (800.0, 500.0),
        (220.0, 500.0),
        (360.0, 230.0),
        (220.0, 300.0),
    ];
    for size in sizes {
        let rect = egui::Rect::from_min_size(egui::pos2(300.0, 40.0), size.into());
        for mode in [ShadingMode::Shaded, ShadingMode::Channel] {
            let col = column(rect, 28.0, mode_bar_height(mode, rect, true));
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                match mode {
                    ShadingMode::Shaded => draw_shaded_hud_bar(ui, rect, col.bar, &mut state),
                    _ => draw_channel_selector(ui, rect, col.bar, &offered, &mut state),
                }
                draw_viewport_overlay(ui, rect, &mut state, None, None, col.gizmo);
            });
            assert!(
                rect.contains_rect(col.gizmo),
                "{mode:?} in {size:?}: the gizmo leaves the viewport"
            );
            for (what, drawn) in drawn_rects(&output) {
                let shared = drawn.intersect(col.gizmo);
                assert!(
                    shared.width() <= 0.01 || shared.height() <= 0.01,
                    "{mode:?} in {size:?}: `{what}` at {drawn:?} covers the gizmo at {:?}",
                    col.gizmo
                );
                assert!(
                    rect.expand(0.01).contains_rect(drawn),
                    "{mode:?} in {size:?}: `{what}` at {drawn:?} leaves the viewport"
                );
            }
        }
    }
}

/// How many rows of the Outline, drawn on a screen tall enough to show every one, are labelled `label`.
pub(in crate::state) fn the_outline_rows_labelled(state: &mut AppState, label: &str) -> usize {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 4000.0));
    let mut rows = 0;
    for frame in 0..6 {
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) / 30.0),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            crate::ui::panels::hierarchy::draw_outline(ui, state)
        });
        let nodes = output.platform_output.accesskit_update.map(|u| u.nodes);
        rows = (nodes.into_iter().flatten())
            .filter(|(_, node)| node.label().is_some_and(|text| text.contains(label)))
            .count();
    }
    rows
}
