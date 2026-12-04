//! A click in the viewport reaches a bone, a bound and a model as well as a geometry; in the
//! Animation workspace it reaches every mesh the preview draws, in the document it comes from; and
//! the box there names what the preview draws.

use glam::Vec3;
use or_io::decl::{Gen8, Gen9};

use crate::render::viewport::pick::select_under;
use crate::state::prefs::Prefs;
use crate::state::tests::support::animation::CLIP;
use crate::state::tests::support::picking::{
    click_on_the_bone, click_on_the_sphere, embedding_nested_bounds, picked, previewing,
    previewing_a_triangle, ray, Held, Holder, MIDDLE_OF_THE_BONE,
};
use crate::state::tests::support::viewer::the_outline_shows;
use crate::state::{AppState, DocPayload, SelectionKey};

fn bones_of<T: Held>() {
    for holder in Holder::ALL {
        let mut p = previewing::<T>(holder);
        // ⚠ The Outline lists the active document, which in the Animation workspace is the clip
        // dictionary the app activates: look at the rig's.
        p.state.active_document = Some(p.rig);

        select_under(
            &mut p.state,
            &ray(MIDDLE_OF_THE_BONE, Vec3::X, 2.0, egui::Vec2::ZERO),
        );
        assert_eq!(
            p.state.selection.selected(p.rig),
            Some(holder.bone(1)),
            "{holder:?}: a click on the bone's segment missed it"
        );
        assert!(
            the_outline_shows(&mut p.state, "BONE_1 (1)"),
            "{holder:?}: the Outline does not show the bone clicked"
        );

        // Twenty points is thirty pixels on this screen, past the bone's reach.
        select_under(
            &mut p.state,
            &ray(MIDDLE_OF_THE_BONE, Vec3::X, 2.0, egui::vec2(0.0, 20.0)),
        );
        assert_eq!(
            p.state.selection.selected(p.rig),
            None,
            "{holder:?}: a click thirty pixels from any bone still picked one"
        );

        p.state.preview_scene.show_bones = false;
        select_under(
            &mut p.state,
            &ray(MIDDLE_OF_THE_BONE, Vec3::X, 2.0, egui::Vec2::ZERO),
        );
        assert_eq!(
            p.state.selection.selected(p.rig),
            None,
            "{holder:?}: a click picked a bone the viewport does not draw"
        );
    }
}

#[test]
fn a_click_on_a_bone_selects_its_row_in_the_outline() {
    bones_of::<Gen8>();
    bones_of::<Gen9>();
}

fn bound_of<T: Held>() {
    for holder in [Holder::Drawable, Holder::Entry] {
        let mut state = AppState::from_prefs(Prefs::default());
        let doc = state.insert_document(
            holder.file().into(),
            DocPayload::Resource(holder.asset(embedding_nested_bounds::<T>())),
            None,
            None,
        );

        select_under(&mut state, &click_on_the_sphere());
        assert_ne!(
            state.selection.selected(doc),
            Some(holder.bound(3)),
            "{holder:?}: the bound is picked with Collision off"
        );

        state.preview_scene.show_collision = true;
        select_under(&mut state, &click_on_the_sphere());
        assert_eq!(
            state.selection.selected(doc),
            Some(holder.bound(3)),
            "{holder:?}: a click on the sphere's circles missed its node"
        );
        // The sphere is the one bound of its type, in a composite the Outline shows closed.
        let label = match holder {
            Holder::Drawable => "sphere",
            _ => "Bound",
        };
        assert!(
            the_outline_shows(&mut state, label),
            "{holder:?}: the Outline does not show the bound clicked"
        );
    }
}

#[test]
fn a_click_on_a_bound_selects_its_row_in_the_outline() {
    bound_of::<Gen8>();
    bound_of::<Gen9>();
}

#[test]
fn a_click_reaches_a_mesh_source_drawn_beside_a_clip_dictionary() {
    for holder in Holder::ALL {
        let (mut state, mesh, clips) = previewing_a_triangle(holder, None);
        assert_eq!(state.active_document, Some(clips), "{holder:?}: the focus");
        let clip_row = SelectionKey::dict_entry(CLIP);
        state.selection.select(clips, clip_row);
        let on_it = || ray(Vec3::new(0.25, 0.0, 0.25), -Vec3::Y, 3.0, egui::Vec2::ZERO);

        // A click on nothing leaves the clip the dictionary has selected: it is not what is drawn.
        select_under(
            &mut state,
            &ray(Vec3::new(50.0, 0.0, 50.0), -Vec3::Y, 3.0, egui::Vec2::ZERO),
        );
        assert_eq!(
            state.selection.selected(clips),
            Some(clip_row),
            "{holder:?}"
        );

        select_under(&mut state, &on_it());
        assert_eq!(
            picked(&state),
            Some((mesh, "Geometry 0 of model 0")),
            "{holder:?}: a click on the mesh the preview draws did not pick it"
        );
        assert_eq!(
            state.selection.selected(clips),
            Some(clip_row),
            "{holder:?}: the pick took the clip off the dictionary"
        );

        // A click on nothing now clears the pick, and still leaves the clip.
        select_under(
            &mut state,
            &ray(Vec3::new(50.0, 0.0, 50.0), -Vec3::Y, 3.0, egui::Vec2::ZERO),
        );
        assert_eq!(picked(&state), None, "{holder:?}");
        assert_eq!(
            state.selection.selected(clips),
            Some(clip_row),
            "{holder:?}"
        );
    }
}

#[test]
fn a_pick_in_the_animation_workspace_leaves_the_clip_selected_and_the_box_names_it() {
    use crate::ui::panels::viewport::layout::overlay_text;
    let clip_row = SelectionKey::dict_entry(CLIP);
    for holder in Holder::ALL {
        let (mut state, mesh, clips) = previewing_a_triangle(holder, None);
        state.selection.select(clips, clip_row);
        let on_it = ray(Vec3::new(0.25, 0.0, 0.25), -Vec3::Y, 3.0, egui::Vec2::ZERO);
        select_under(&mut state, &on_it);
        assert_eq!(
            state.selection.selected(clips),
            Some(clip_row),
            "{holder:?}: a click on a mesh took the clip off the dictionary"
        );
        assert_eq!(picked(&state), Some((mesh, "Geometry 0 of model 0")));
        let text = overlay_text(&state, None);
        assert!(
            text.contains("Picked: Geometry 0 of model 0 \u{b7} held."),
            "{holder:?}: {text}"
        );
        // The preview stops drawing that mesh, and the box stops naming the pick in it.
        state.preview_scene.remove_mesh(holder.mesh(mesh));
        let text = overlay_text(&state, None);
        assert!(!text.contains("Picked:"), "{holder:?}: {text}");

        let mut p = previewing::<Gen8>(holder);
        p.state.selection.select(p.clips, clip_row);
        select_under(&mut p.state, &click_on_the_bone());
        assert_eq!(
            p.state.selection.selected(p.clips),
            Some(clip_row),
            "{holder:?}: a click on a bone took the clip off the dictionary"
        );
        assert_eq!(picked(&p.state), Some((p.rig, "BONE_1 (1)")));
        let text = overlay_text(&p.state, None);
        assert!(
            text.contains("Picked: BONE_1 (1) \u{b7} held."),
            "{holder:?}: {text}"
        );

        // Closing the document the pick is in forgets it.
        p.state.preview_scene.forget_document(p.rig);
        assert_eq!(picked(&p.state), None, "{holder:?}");
    }
}
