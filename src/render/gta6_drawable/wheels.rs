//! A GTA VI vehicle's wheels: each wheel model placed on its bone and sized by the vehicle's own
//! bounds.

use super::*;

/// One wheel model a vehicle fits: its model's name, the hash of the bone it sits on, its turn as
/// an axis and an angle, its scale, and the sRGB colour it is drawn in.
pub(crate) type Wheel = (String, u32, [f32; 4], f32, [u8; 3]);

/// Each of `wheels` as a part on its bone of `doc`'s skeleton at bind, its model read by `read`;
/// a wheel whose bone the skeleton lacks, or whose model does not read, is left out.
pub(crate) fn wheel_parts(
    rpf9: &crate::state::rpf::Rpf9Session,
    doc: &crate::state::Document,
    wheels: &[Wheel],
    read: &dyn Fn(&str) -> Option<Resource>,
) -> Vec<Part> {
    let skeleton = (doc.path.as_deref())
        .and_then(|path| crate::state::rpf9_scan::scanned_skeleton(rpf9, path).ok());
    let Some(skeleton) = skeleton else {
        return Vec::new();
    };
    let world = or_anim::gta6::skeleton(&skeleton).bind_world;
    let sizes = wheel_sizes(rpf9, doc);
    let read: Vec<Option<Resource>> = wheels.iter().map(|(model, ..)| read(model)).collect();
    // A wheel's models are made one across and are sized by their tyre: its radius to the
    // radius the vehicle states for the bone, its width along the axle, which is the models' x,
    // to the width stated. A bone with no bound takes another's, and one with no tyre, or a
    // vehicle that states no wheel, keeps the table's one scale.
    let stated = |bone: u32| sizes.get(&bone).or_else(|| sizes.values().next()).copied();
    let scale_of = |bone: u32, uniform: f32| {
        let tyre = (wheels.iter().zip(&read))
            .find(|((model, on, ..), _)| *on == bone && model.starts_with("tyre"))
            .and_then(|(_, resource)| extent_about_x(resource.as_ref()?));
        match (stated(bone), tyre) {
            (Some((radius, width)), Some((model_radius, model_width))) => Vec3::new(
                width / model_width,
                radius / model_radius,
                radius / model_radius,
            ),
            _ => Vec3::splat(uniform),
        }
    };
    let scales: Vec<Vec3> = (wheels.iter())
        .map(|(_, bone, _, scale, _)| scale_of(*bone, *scale))
        .collect();
    let placed = (wheels.iter().zip(read).zip(scales)).filter_map(
        |(((_, bone, [x, y, z, angle], ..), resource), scale)| {
            let at = skeleton.bones.iter().position(|b| b.hash == *bone)?;
            let turn = (Vec3::new(*x, *y, *z).try_normalize())
                .map_or(Mat4::IDENTITY, |axis| Mat4::from_axis_angle(axis, *angle));
            Some(Part {
                place: *world.get(at)? * turn * Mat4::from_scale(scale),
                resource: resource?,
            })
        },
    );
    placed.collect()
}

/// The radius and the width the bound of each wheel of `doc` states, by its bone's hash: a
/// disc's radius and twice its margin, a cylinder's radius and height, a frustum's wider radius
/// and height. A bone with several keeps the widest across.
fn wheel_sizes(
    rpf9: &crate::state::rpf::Rpf9Session,
    doc: &crate::state::Document,
) -> std::collections::HashMap<u32, (f32, f32)> {
    use or_io::gta6::headerless::ChildBound;
    let mut sizes = std::collections::HashMap::new();
    let DocPayload::Gta6Drawable(resource) = &doc.payload else {
        return sizes;
    };
    let Resource::DrawableWithBound(held) = &**resource else {
        return sizes;
    };
    let size = |bound: &ChildBound| match bound {
        ChildBound::Disc { radius, margin, .. } => Some((*radius, 2.0 * margin)),
        ChildBound::Cylinder {
            radius,
            half_height,
            ..
        } => Some((*radius, 2.0 * half_height)),
        ChildBound::Frustum { radii, height, .. } => Some((radii[0].max(radii[1]), *height)),
        _ => None,
    };
    let fragment = &held.fragment;
    let of_bones = (fragment.bone_bounds.iter())
        .filter_map(|bound| Some((bound.bone_hash, size(bound.bound.as_ref().ok()?)?)));
    let of_children = fragment.children.iter().filter_map(|child| {
        let bone = fragment.groups.get(usize::from(child.group))?.bone_hash;
        let listed = || {
            let composite = held
                .bound
                .as_ref()?
                .children
                .get(usize::from(child.composite?))?;
            composite.bound.as_ref()
        };
        let bound = child.bound.as_ref().or_else(listed)?.as_ref().ok()?;
        Some((bone, size(bound)?))
    });
    for (bone, (radius, width)) in of_bones.chain(of_children) {
        let wheel =
            (fragment_bone_name(rpf9, doc, bone)).is_some_and(|name| name.starts_with("wheel"));
        let kept: &mut (f32, f32) = sizes.entry(bone).or_insert((0.0, 0.0));
        if wheel && radius > kept.0 && width > 0.0 {
            *kept = (radius, width);
        }
    }
    sizes.retain(|_, (radius, _)| *radius > 0.0);
    sizes
}

/// The name of the bone of `doc`'s skeleton whose hash is `hash`.
fn fragment_bone_name(
    rpf9: &crate::state::rpf::Rpf9Session,
    doc: &crate::state::Document,
    hash: u32,
) -> Option<String> {
    let skeleton = crate::state::rpf9_scan::scanned_skeleton(rpf9, doc.path.as_deref()?).ok()?;
    let bone = skeleton.bones.iter().find(|bone| bone.hash == hash)?;
    Some(bone.name.to_ascii_lowercase())
}

/// How far `resource`'s drawable reaches from its x axis, and how long it is along it.
fn extent_about_x(resource: &Resource) -> Option<(f32, f32)> {
    let drawable = drawable_of(resource, None)?;
    let positions = (drawn_level(drawable, 0))
        .flat_map(|model| model.geometries.iter().flatten())
        .filter_map(|geometry| geometry.positions.as_ref().ok())
        .flatten();
    let (mut radius, mut low, mut high) = (0f32, f32::MAX, f32::MIN);
    for [x, y, z] in positions {
        radius = radius.max(y.hypot(*z));
        (low, high) = (low.min(*x), high.max(*x));
    }
    (radius > 0.0 && high > low).then_some((radius, high - low))
}

/// The meshes of each of `wheels` on its bone of `doc`'s skeleton at bind, its model read by
/// `read` once; a wheel whose bone the skeleton lacks, or whose model does not read, draws nothing.
pub(crate) fn wheels(
    state: &AppState,
    doc: &crate::state::Document,
    wheels: &[Wheel],
    read: &dyn Fn(&str) -> Option<Resource>,
) -> Vec<MeshUpload> {
    let skeleton = (doc.path.as_deref())
        .and_then(|path| crate::state::rpf9_scan::scanned_skeleton(&state.gta6.rpf9, path).ok());
    let Some(skeleton) = skeleton else {
        return Vec::new();
    };
    let world = or_anim::gta6::skeleton(&skeleton).bind_world;
    let lod = state.preview_scene.lod;
    let mut models: std::collections::HashMap<&str, Option<Resource>> = Default::default();
    let mut out = Vec::new();
    for (model, bone, [x, y, z, angle], scale, [r, g, b]) in wheels {
        let at = skeleton.bones.iter().position(|b| b.hash == *bone);
        let Some(bone_world) = at.and_then(|at| world.get(at)) else {
            continue;
        };
        let Some(resource) = models.entry(model).or_insert_with(|| read(model)) else {
            continue;
        };
        let turn = (Vec3::new(*x, *y, *z).try_normalize())
            .map_or(Mat4::IDENTITY, |axis| Mat4::from_axis_angle(axis, *angle));
        let place = *bone_world * turn * Mat4::from_scale(Vec3::splat(*scale));
        let mut meshes = placed_at(&state.gta6, resource, place, lod, None, &|_| None);
        for mesh in &mut meshes {
            for vertex in &mut mesh.vertices {
                vertex.colour = [linear(*r), linear(*g), linear(*b), 1.0];
            }
            mesh.texture_name = None;
            mesh.bump = false;
        }
        out.extend(meshes);
    }
    out
}
