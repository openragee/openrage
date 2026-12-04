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
use crate::state::tests::support::viewer::{opened, the_outline_shows};
use crate::state::{AppState, SelectionKey};
use crate::ui::commands::Action;
use crate::ui::shortcuts::{action_for, ShortcutMods};

/// How far from the face it looks at the camera stands, beyond the near plane's 0.05.
const AWAY: f32 = 0.1;

/// A geometry the viewport draws, by its model's and its own index, and its mesh.
type Part = ((usize, usize), MeshUpload);

/// The first staged file of `extension` and `target` that `drawn` finds something in.
fn staged<T>(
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
fn two_or_more(asset: &or_io::Asset) -> Option<Vec<Part>> {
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
fn the_last_in_sight(parts: &[Part]) -> Option<((usize, usize), Vec3, Vec3)> {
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
