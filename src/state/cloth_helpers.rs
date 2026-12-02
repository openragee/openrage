//! Non-UI helpers for reading GTA V cloth and bound structures across state, render, and UI.

use or_io::gta5::{
    CharacterCloth, CharacterClothController, PhBound, PhBoundAny, PhBoundGeometry, PhVerletCloth,
};

/// A cloth's controller's name, empty where it has none or it is not UTF-8.
pub(crate) fn cloth_name(cloth: &CharacterCloth) -> &str {
    cloth
        .cloth_controller
        .as_ref()
        .and_then(|c| std::str::from_utf8(c.base.name()).ok())
        .unwrap_or("")
}

/// The first simulated level a controller holds.
pub(crate) fn primary_cloth(controller: &CharacterClothController) -> Option<&PhVerletCloth> {
    controller
        .base
        .cloth()
        .into_iter()
        .flatten()
        .next()
        .map(|c| &**c)
}

/// Every simulated level a cloth holds.
pub(crate) fn cloth_levels(cloth: &CharacterCloth) -> Vec<(usize, &PhVerletCloth)> {
    cloth.cloth_controller.as_ref().map_or_else(Vec::new, |c| {
        c.base
            .cloth()
            .into_iter()
            .enumerate()
            .filter_map(|(lod, level)| level.as_deref().map(|l| (lod, l)))
            .collect()
    })
}

/// The header every bound starts with.
fn bound_header(bound: &PhBoundAny) -> &PhBound {
    match bound {
        PhBoundAny::PhBoundSphere(b) => &b.base,
        PhBoundAny::PhBoundCapsule(b) => &b.base,
        PhBoundAny::PhBoundBox(b) => &b.base,
        PhBoundAny::PhBoundGeometry(b) => &b.base,
        PhBoundAny::PhBoundBVH(b) => &b.base.base,
        PhBoundAny::PhBoundComposite(b) => &b.base,
        PhBoundAny::PhBoundDisc(b) => &b.base,
        PhBoundAny::PhBoundCylinder(b) => &b.base,
        PhBoundAny::PhBoundPlane(b) => &b.base,
        PhBoundAny::Base(b) => b,
    }
}

/// A bound's type as a row names it, lowercase.
pub(crate) fn bound_type_name(bound: &PhBoundAny) -> String {
    format!("{:?}", bound_header(bound).r#type).to_ascii_lowercase()
}

/// The geometry a polygonal bound holds, its own or its BVH's.
pub(crate) fn bound_geometry(bound: &PhBoundAny) -> Option<&PhBoundGeometry> {
    match bound {
        PhBoundAny::PhBoundGeometry(g) => Some(g),
        PhBoundAny::PhBoundBVH(b) => Some(&b.base),
        _ => None,
    }
}
