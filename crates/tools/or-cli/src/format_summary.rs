//! Shared format-summary helpers used by both `convert` and `inspect`.

use or_io::container::resource::{ResourceEnvelope, Rsc7};
use or_io::gta5::drawable::DrawableTarget;
use or_io::gta5::{
    CharacterCloth, CrClipDictionary, File, FragType, GtaDrawable, PgDictionary, PhBound,
    PhBoundAny, PhVerletCloth, PtxFxList, RmcDrawable,
};
use or_io::{Diagnostic, Diagnostics};

pub(crate) fn truncate_name(name: &str, max_len: usize) -> String {
    if name.chars().count() <= max_len {
        return name.to_string();
    }
    let keep: String = name.chars().take(max_len.saturating_sub(3)).collect();
    format!("{keep}...")
}

/// The header every bound starts with.
pub(crate) fn bound_header(bound: &PhBoundAny) -> &PhBound {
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

/// Whether any level of detail holds a model.
pub(crate) fn has_models<T: DrawableTarget>(drawable: &RmcDrawable<T>) -> bool {
    active_lods(drawable) > 0
}

/// How many levels of detail hold a model.
pub(crate) fn active_lods<T: DrawableTarget>(drawable: &RmcDrawable<T>) -> usize {
    (drawable.lod_group.lods.iter())
        .filter(|l| !l.models.is_empty())
        .count()
}

/// The bones a fragment's common drawable carries.
pub(crate) fn fragment_bones<T: DrawableTarget>(frag: &FragType<T>) -> usize {
    (frag.common_drawable.as_deref())
        .and_then(|d| d.skeleton.as_deref())
        .map_or(0, |s| s.bones.len())
}

/// A drawable dictionary's entries, each with its hash.
pub(crate) fn entries_of<T: DrawableTarget>(
    dict: &PgDictionary<GtaDrawable<T>>,
) -> impl Iterator<Item = (u32, &GtaDrawable<T>)> + '_ {
    (dict.codes.iter().zip(&dict.entries)).filter_map(|(h, d)| Some((*h, d.as_deref()?)))
}

/// The names of a particle list's effect rules, in dictionary order.
pub(crate) fn effect_names<T: DrawableTarget>(list: &PtxFxList<T>) -> Vec<&str> {
    (list.effect_rule_dict.as_deref())
        .map(|d| {
            d.entries
                .iter()
                .flatten()
                .map(|e| e.name.as_str())
                .collect()
        })
        .unwrap_or_default()
}

/// The animations a clip dictionary holds.
pub(crate) fn animation_count(dict: &CrClipDictionary) -> usize {
    (dict.anim_dictionary.as_deref()).map_or(0, |d| d.animations.entries().count())
}

/// The keys a `.yld` report's findings carry.
mod yld_keys {
    pub const HASHES_UNSORTED: &str = "YLD_HASHES_UNSORTED";
    pub const NO_CLOTH_CONTROLLER: &str = "YLD_NO_CLOTH_CONTROLLER";
    pub const NO_BOUND_COMPOSITE: &str = "YLD_NO_BOUND_COMPOSITE";
    pub const MORPH_CONTROLLER_UNVERIFIED: &str = "YLD_MORPH_CONTROLLER_UNVERIFIED";
    pub const NO_BRIDGE: &str = "YLD_NO_BRIDGE";
    pub const LOD_ABOVE_ZERO_POPULATED: &str = "YLD_LOD_ABOVE_ZERO_POPULATED";
}

/// One cloth of a `.yld`, as a flat row.
pub(crate) struct ClothEntrySummary {
    pub name_hash: u32,
    pub name: String,
    pub populated_lods: Vec<usize>,
    pub vertex_count: u32,
    pub edge_count: u32,
    pub custom_edge_count: usize,
    pub pinned_vertex_count: u32,
    pub bone_id_count: usize,
    pub binding_count: usize,
    pub pose_count: usize,
    pub tri_index_count: usize,
    pub has_bound_composite: bool,
    pub has_bridge: bool,
    pub has_morph_controller: bool,
    pub has_cloth_bound: bool,
}

/// What a `.yld` holds, and what in it the game would not expect.
pub(crate) struct YldValidation {
    pub virtual_size: usize,
    pub entry_count: usize,
    pub hashes_sorted: bool,
    pub entries: Vec<ClothEntrySummary>,
    pub diagnostics: Diagnostics,
}

impl YldValidation {
    pub fn total_vertices(&self) -> u32 {
        self.entries.iter().map(|e| e.vertex_count).sum()
    }

    pub fn total_edges(&self) -> u32 {
        self.entries.iter().map(|e| e.edge_count).sum()
    }
}

/// What `info`, `verify` and `verify-stats` report of a `.yld`, from the owned dictionary.
pub(crate) fn cloth_report(data: &[u8]) -> Result<YldValidation, String> {
    let virtual_size = Rsc7::peek(data).map_err(|e| e.to_string())?.virtual_size() as usize;
    let dict = PgDictionary::<CharacterCloth>::from_bytes(data).map_err(|e| e.to_string())?;

    let mut diagnostics = Diagnostics::new();
    let hashes_sorted = dict.codes.windows(2).all(|w| w[0] <= w[1]);
    if !hashes_sorted {
        diagnostics.warn(
            yld_keys::HASHES_UNSORTED,
            "hash table is not ascending; the engine binary-searches it and would miss entries",
        );
    }

    let mut entries = Vec::with_capacity(dict.entries.len());
    for (index, (&hash, cloth)) in dict.codes.iter().zip(&dict.entries).enumerate() {
        let Some(cloth) = cloth else { continue };
        let controller = cloth.cloth_controller.as_ref();
        let at = |lod: Option<usize>| match lod {
            Some(lod) => format!("entry {index} ({hash:#010X}) LOD {lod}"),
            None => format!("entry {index} ({hash:#010X})"),
        };
        let levels = || {
            controller
                .into_iter()
                .flat_map(|c| c.base.cloth())
                .flatten()
                .map(|v| &**v)
        };

        if controller.is_none() {
            diagnostics.push(
                Diagnostic::warning(yld_keys::NO_CLOTH_CONTROLLER, "no cloth controller")
                    .at(at(None)),
            );
        }
        if cloth.bound_composite.is_none() {
            diagnostics.push(
                Diagnostic::warning(
                    yld_keys::NO_BOUND_COMPOSITE,
                    "no collision composite; every retail file has one",
                )
                .at(at(None)),
            );
        }
        if let Some(ctrl) = controller {
            if ctrl.base.morph_controller.is_some() {
                diagnostics.push(
                    Diagnostic::warning(
                        yld_keys::MORPH_CONTROLLER_UNVERIFIED,
                        "has a morph controller; phMapData/phMorphData layouts are \
                         engine-derived and unverified",
                    )
                    .at(at(None)),
                );
            }
            if ctrl.base.bridge.is_none() {
                diagnostics.push(
                    Diagnostic::warning(yld_keys::NO_BRIDGE, "no sim-to-render bridge")
                        .at(at(None)),
                );
            }
            for (lod, slot) in ctrl.base.cloth().into_iter().enumerate().skip(1) {
                if slot.is_some() {
                    diagnostics.push(
                        Diagnostic::info(
                            yld_keys::LOD_ABOVE_ZERO_POPULATED,
                            "populated; only LOD 0 occurs in the reference corpus",
                        )
                        .at(at(Some(lod))),
                    );
                }
            }
        }

        // ⚠ An owned level's vertex and edge counts are the lengths of their
        // runs, written from them at save, so there is no stated count to disagree.
        let sum = |f: fn(&PhVerletCloth) -> usize| levels().map(f).sum::<usize>();
        entries.push(ClothEntrySummary {
            name_hash: hash,
            name: controller
                .and_then(|c| std::str::from_utf8(c.base.name()).ok())
                .unwrap_or("")
                .to_string(),
            populated_lods: controller
                .map(|c| {
                    c.base
                        .cloth()
                        .iter()
                        .enumerate()
                        .filter(|(_, slot)| slot.is_some())
                        .map(|(lod, _)| lod)
                        .collect()
                })
                .unwrap_or_default(),
            vertex_count: sum(|v| v.cloth_data.vertex_positions.len()) as u32,
            edge_count: sum(|v| v.edge_data.len()) as u32,
            custom_edge_count: sum(|v| v.custom_edge_data.len()),
            pinned_vertex_count: levels().map(|v| v.num_pinned_verts as u32).sum(),
            bone_id_count: cloth.bone_id.len(),
            binding_count: controller.map_or(0, |c| c.binding_info.len()),
            pose_count: cloth.poses.len(),
            tri_index_count: controller.map_or(0, |c| c.tri_indices.len()),
            has_bound_composite: cloth.bound_composite.is_some(),
            has_bridge: controller.is_some_and(|c| c.base.bridge.is_some()),
            has_morph_controller: controller.is_some_and(|c| c.base.morph_controller.is_some()),
            has_cloth_bound: levels()
                .any(|v| v.custom_bound.is_some() || v.virtual_bound.is_some()),
        });
    }

    Ok(YldValidation {
        virtual_size,
        entry_count: dict.entries.len(),
        hashes_sorted,
        entries,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ⚠ A GXT2 value is UTF-8 text in any language, so a cut must land on a
    /// character boundary.
    #[test]
    fn a_long_non_ascii_name_is_cut_on_a_character() {
        let name = "é".repeat(30);
        assert_eq!(truncate_name(&name, 40), name);
        assert_eq!(truncate_name(&name, 10), format!("{}...", "é".repeat(7)));
    }
}
