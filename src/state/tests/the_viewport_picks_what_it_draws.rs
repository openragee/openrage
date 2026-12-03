//! A click in the viewport reaches a bone, a bound and a model as well as a geometry; in the
//! Animation workspace it reaches every mesh the preview draws, in the document it comes from; and
//! the box there names what the preview draws.

use glam::Vec3;
use or_io::codec::mesh::{GrcDataSize, GrcFvfChannel, VertexLayout};
use or_io::decl::{Gen8, Gen9, Hash32};
use or_io::gta5::gen8;
use or_io::gta5::{
    DrawableTarget, FragDrawable, GrmGeometry, GrmModel, GrmShaderGroup, GtaDrawable, GtaFragType,
    PgDictionary, PhBoundAny, RmcLod,
};
use or_renderer::OrbitCamera;

use super::the_animation_preview_draws_what_its_sources_hold::{a_clip_over_the_rig, rigged, CLIP};
use super::viewport_basics_for_inspecting_assets::the_outline_shows;
use crate::render::bound_meshes::shapes::{box_bound, composite, sphere};
use crate::render::viewport::pick::{select_under, Ray};
use crate::state::prefs::Prefs;
use crate::state::textures::FRAGMENT_ENTRY_HASH;
use crate::state::Workspace;
use crate::state::{
    AppState, DictPart, DocPayload, DocumentId, MeshSource, SelectionKey, SkeletonSource,
};

/// The hash a dictionary here holds its one entry under.
pub(in crate::state) const HASH: u32 = 0x1234_5678;

/// Every bone moved straight up and far, so no ray towards a face where the bind pose put it meets
/// the moved mesh.
pub(in crate::state) const MOVED: Vec3 = Vec3::new(0.0, 0.0, 1000.0);

/// What a target's drawable, dictionary and fragment become as an asset.
pub(in crate::state) trait Held: DrawableTarget + Sized {
    fn drawable(drawable: GtaDrawable<Self>) -> or_io::Asset;
    fn dictionary(drawable: GtaDrawable<Self>) -> or_io::Asset;
    fn fragment(drawable: GtaDrawable<Self>) -> or_io::Asset;
}

pub(in crate::state) fn one_entry<T: DrawableTarget>(
    drawable: GtaDrawable<T>,
) -> PgDictionary<GtaDrawable<T>> {
    PgDictionary {
        codes: vec![HASH],
        entries: vec![Some(Box::new(drawable))],
        ..Default::default()
    }
}

// The struct update the lint asks for does not compile: the fragment holds private fields.
#[allow(clippy::field_reassign_with_default)]
pub(in crate::state) fn a_fragment<T: DrawableTarget>(drawable: GtaDrawable<T>) -> GtaFragType<T> {
    let mut common = FragDrawable::<T>::default();
    common.base = drawable.base;
    let mut fragment = GtaFragType::<T>::default();
    fragment.common_drawable = Some(Box::new(common));
    fragment
}

impl Held for Gen8 {
    fn drawable(drawable: GtaDrawable<Self>) -> or_io::Asset {
        or_io::Asset::Drawable(drawable)
    }
    fn dictionary(drawable: GtaDrawable<Self>) -> or_io::Asset {
        or_io::Asset::DrawableDict(one_entry(drawable))
    }
    fn fragment(drawable: GtaDrawable<Self>) -> or_io::Asset {
        or_io::Asset::Fragment(a_fragment(drawable))
    }
}

impl Held for Gen9 {
    fn drawable(drawable: GtaDrawable<Self>) -> or_io::Asset {
        or_io::Asset::DrawableGen9(drawable)
    }
    fn dictionary(drawable: GtaDrawable<Self>) -> or_io::Asset {
        or_io::Asset::DrawableDictGen9(one_entry(drawable))
    }
    fn fragment(drawable: GtaDrawable<Self>) -> or_io::Asset {
        or_io::Asset::FragmentGen9(a_fragment(drawable))
    }
}

/// How a drawable is held: by itself, as the one entry of a dictionary, or as a fragment's own.
#[derive(Clone, Copy, Debug)]
pub(in crate::state) enum Holder {
    Drawable,
    Entry,
    Fragment,
}

impl Holder {
    pub(in crate::state) const ALL: [Self; 3] = [Self::Drawable, Self::Entry, Self::Fragment];

    pub(in crate::state) fn asset<T: Held>(self, drawable: GtaDrawable<T>) -> or_io::Asset {
        match self {
            Self::Drawable => T::drawable(drawable),
            Self::Entry => T::dictionary(drawable),
            Self::Fragment => T::fragment(drawable),
        }
    }

    pub(in crate::state) fn file(self) -> &'static str {
        match self {
            Self::Drawable => "C:/mods/held.ydr",
            Self::Entry => "C:/mods/held.ydd",
            Self::Fragment => "C:/mods/held.yft",
        }
    }

    /// The hash the Outline names the drawable's parts under; a drawable's own tree names them by section.
    fn hash(self) -> Option<u32> {
        match self {
            Self::Drawable => None,
            Self::Entry => Some(HASH),
            Self::Fragment => Some(FRAGMENT_ENTRY_HASH),
        }
    }

    /// The row the Outline gives bone `bone`.
    pub(in crate::state) fn bone(self, bone: u32) -> SelectionKey {
        match self.hash() {
            None => SelectionKey::Skeleton(bone),
            Some(hash) => SelectionKey::dict_part(hash, DictPart::Bone(bone)),
        }
    }

    /// The row the Outline gives the geometry `geometry` of the first model of the first level.
    pub(in crate::state) fn geometry(self, geometry: u32) -> SelectionKey {
        match self.hash() {
            None => SelectionKey::Lod {
                lod: 0,
                model: 0,
                geom: Some(geometry),
            },
            Some(hash) => SelectionKey::dict_part(
                hash,
                DictPart::Lod {
                    lod: 0,
                    model: 0,
                    geom: Some(geometry as u16),
                },
            ),
        }
    }

    /// The row the Outline gives the first model of the first level.
    pub(in crate::state) fn model(self) -> SelectionKey {
        match self.hash() {
            None => SelectionKey::Lod {
                lod: 0,
                model: 0,
                geom: None,
            },
            Some(hash) => SelectionKey::dict_part(
                hash,
                DictPart::Lod {
                    lod: 0,
                    model: 0,
                    geom: None,
                },
            ),
        }
    }

    /// The row the Outline gives the bound's node `node`: an entry has the one.
    pub(in crate::state) fn bound(self, node: u32) -> SelectionKey {
        match self.hash() {
            None => SelectionKey::Bound(node),
            Some(hash) => SelectionKey::dict_part(hash, DictPart::Bound(0)),
        }
    }

    /// The skeleton source this holder makes of the document that holds the drawable.
    pub(in crate::state) fn skeleton(self, doc: DocumentId) -> SkeletonSource {
        match self {
            Self::Drawable => SkeletonSource::Drawable(doc),
            Self::Entry => SkeletonSource::DictionaryEntry(doc, 0),
            Self::Fragment => SkeletonSource::Fragment(doc),
        }
    }

    /// The mesh source this holder makes of the document that holds the drawable.
    pub(in crate::state) fn mesh(self, doc: DocumentId) -> MeshSource {
        MeshSource {
            document: doc,
            entry: matches!(self, Self::Entry).then_some(0),
        }
    }
}

/// A camera `distance` from `at` towards `from`, a unit vector, looking at it.
pub(in crate::state) fn camera(at: Vec3, from: Vec3, distance: f32) -> OrbitCamera {
    OrbitCamera {
        target: at,
        yaw: from.y.atan2(from.x),
        pitch: from.z.asin(),
        distance,
        ..OrbitCamera::default()
    }
}

/// A ray through the middle of a viewport, as if it were `distance` from `at` towards `from` (a
/// unit vector), moved `shift` points over the screen.
pub(in crate::state) fn ray(at: Vec3, from: Vec3, distance: f32, shift: egui::Vec2) -> Ray {
    let camera = camera(at, from, distance);
    let rect = egui::Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(800.0, 500.0));
    Ray::at(&camera, rect, (1200, 750), rect.center() + shift).expect("a ray")
}

/// A triangle of `corners`, skinned wholly to bone `bone` where there is one.
fn triangle(corners: [[f32; 3]; 3], bone: Option<u16>) -> GrmGeometry<Gen8> {
    let mut channels = vec![
        (GrcFvfChannel::Position, GrcDataSize::Float3),
        (GrcFvfChannel::Normal, GrcDataSize::Float3),
    ];
    if bone.is_some() {
        channels.push((GrcFvfChannel::Weight, GrcDataSize::Color));
        channels.push((GrcFvfChannel::Binding, GrcDataSize::UByte4));
    }
    channels.push((GrcFvfChannel::Tex0, GrcDataSize::Float2));
    let mut fvf = gen8::GrcFvf::default();
    for &(channel, size) in &channels {
        fvf.fvf |= 1 << channel as u32;
        fvf.channel_sizes |= (size as u64) << (channel as u64 * 4);
    }
    fvf.channel_count = channels.len() as u8;
    fvf.fvf_size = VertexLayout::of(fvf.fvf, fvf.channel_sizes).packed_stride() as u8;

    let mut data = Vec::new();
    for corner in corners {
        data.extend(corner.iter().flat_map(|axis| axis.to_le_bytes()));
        data.extend(
            [0.0f32, 1.0, 0.0]
                .iter()
                .flat_map(|axis| axis.to_le_bytes()),
        );
        if bone.is_some() {
            data.extend([255u8, 0, 0, 0]);
            data.extend([1u8, 0, 0, 0]);
        }
        data.extend([0.0f32, 0.0].iter().flat_map(|axis| axis.to_le_bytes()));
    }
    GrmGeometry {
        primitive_type: 3,
        vertex_buffer: Box::new(gen8::GrcVertexBuffer {
            data,
            fvf: Some(Box::new(fvf)),
            ..Default::default()
        }),
        index_buffer: Box::new(gen8::GrcIndexBuffer {
            indices: vec![0, 1, 2],
            ..Default::default()
        }),
        // Slot 1 is bone 1, which the weights name.
        matrix_palette: bone.map_or_else(Vec::new, |bone| vec![0, bone]),
        ..Default::default()
    }
}

/// A Legacy drawable of one triangle, with `bound` embedded where there is one.
// The struct update the lint asks for does not compile: the drawable holds private fields.
#[allow(clippy::field_reassign_with_default)]
pub(in crate::state) fn a_triangle(
    corners: [[f32; 3]; 3],
    bone: Option<u16>,
    bound: Option<PhBoundAny>,
) -> GtaDrawable<Gen8> {
    let model = GrmModel {
        aabbs: vec![Default::default()],
        shader_indices: vec![0],
        geometries: vec![Box::new(triangle(corners, bone))],
        ..Default::default()
    };
    let mut drawable = GtaDrawable::<Gen8>::default();
    drawable.base.shader_group = Some(Box::new(GrmShaderGroup {
        shaders: vec![Box::new(gen8::GrcInstanceData {
            basis_hash: Hash32::of("default"),
            ..Default::default()
        })],
        ..Default::default()
    }));
    drawable.base.lod_group.lods[0] = RmcLod {
        models: vec![Box::new(model)],
        ..Default::default()
    }
    .into();
    drawable.bound = bound.map(Box::new);
    drawable
}

/// A drawable of target `T` embedding a composite of a composite and a box, the inner one holding a
/// box and then a sphere five metres along x, so the nodes number root 0, inner 1, box 2, sphere 3, box 4.
#[allow(clippy::field_reassign_with_default)]
pub(in crate::state) fn embedding_nested_bounds<T: DrawableTarget>() -> GtaDrawable<T> {
    let mut drawable = GtaDrawable::<T>::default();
    let inner = composite(vec![
        box_bound([0.0; 3], [1.0; 3]),
        sphere([5.0, 0.0, 0.0], 1.0),
    ]);
    let outer = composite(vec![inner, box_bound([10.0, 0.0, 0.0], [1.0; 3])]);
    drawable.bound = Some(Box::new(outer));
    drawable
}

/// The Animation workspace previewing `rig` against a clip dictionary, with the bones shown and
/// the clip evaluated; the clip dictionary is the active document.
pub(in crate::state) struct Preview {
    pub(in crate::state) state: AppState,
    /// The document that holds the rig.
    pub(in crate::state) rig: DocumentId,
    pub(in crate::state) clips: DocumentId,
}

pub(in crate::state) fn previewing<T: Held>(holder: Holder) -> Preview {
    let mut state = AppState::from_prefs(Prefs::default());
    let rig = state.insert_document(
        holder.file().into(),
        DocPayload::Resource(holder.asset(rigged::<T>())),
        None,
        None,
    );
    let clips = DocPayload::Resource(or_io::Asset::Clips(a_clip_over_the_rig()));
    let clips = state.insert_document("C:/mods/clips.ycd".into(), clips, None, None);
    assert_eq!(state.active_workspace, Workspace::Animation);
    state.preview_scene.set_clip(clips, CLIP);
    state.preview_scene.pin_skeleton(Some(holder.skeleton(rig)));
    state.preview_scene.show_bones = true;
    state.tick_animation();
    assert!(
        state.animation.session.skeleton().is_some(),
        "the clip binds to the rig"
    );
    Preview { state, rig, clips }
}

/// The middle of the rig's second bone, whose segment runs from the root at y = 1 to y = 2.
pub(in crate::state) const MIDDLE_OF_THE_BONE: Vec3 = Vec3::new(0.0, 1.5, 0.0);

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

/// What the Animation preview says was picked, and in which document.
pub(in crate::state) fn picked(state: &AppState) -> Option<(DocumentId, &str)> {
    let picked = state.preview_scene.picked.as_ref()?;
    Some((picked.document, picked.label.as_str()))
}

/// A click on the sphere, at a point on two of its circles.
pub(in crate::state) fn click_on_the_sphere() -> Ray {
    let from = Vec3::new(0.3, -1.0, 0.6).normalize();
    ray(Vec3::new(6.0, 0.0, 0.0), from, 10.0, egui::Vec2::ZERO)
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

/// The side the middle of a box's edge at y = -1, z = 1 faces, as a unit vector from it.
pub(in crate::state) fn the_side_that_edge_faces() -> Vec3 {
    Vec3::new(0.35, -1.0, 1.0).normalize()
}

/// The Animation workspace over a clip dictionary, with the triangle drawable held as `holder`
/// added as a mesh source, and no skeleton.
pub(in crate::state) fn previewing_a_triangle(
    holder: Holder,
    bone: Option<u16>,
) -> (AppState, DocumentId, DocumentId) {
    let corners = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let mut state = AppState::from_prefs(Prefs::default());
    let mesh = state.insert_document(
        holder.file().into(),
        DocPayload::Resource(holder.asset(a_triangle(corners, bone, None))),
        None,
        None,
    );
    let clips = DocPayload::Resource(or_io::Asset::Clips(a_clip_over_the_rig()));
    let clips = state.insert_document("C:/mods/clips.ycd".into(), clips, None, None);
    assert_eq!(state.active_workspace, Workspace::Animation);
    state.preview_scene.add_mesh(holder.mesh(mesh));
    (state, mesh, clips)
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

/// A click on the middle of the rig's second bone, seen from the side.
pub(in crate::state) fn click_on_the_bone() -> Ray {
    ray(MIDDLE_OF_THE_BONE, Vec3::X, 2.0, egui::Vec2::ZERO)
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
