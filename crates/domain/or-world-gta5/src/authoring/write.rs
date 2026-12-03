//! Editing a world file's derived fields and putting it back.
//!
//! Two derived things can be recomputed and written without moving anything:
//! the four extents and the two flag words. Both are scalars in place, so the
//! file's own type table and allocation are reused and the rest of the
//! document is untouched.
//!
//! ⚠ The refusal runs before the encode: a structural problem — an index past
//! the end of the array it subscripts, two parallel arrays of different
//! lengths — is a file the game misreads and OpenRage reads back identically,
//! so no round trip catches it.

use or_io::meta::binary::synth::{pso_layout_for_instance, rbm_layout_for_instance};
use or_io::meta::binary::{type_tables, write_meta_binary, ContainerLayout, MetaLayout};
use or_io::meta::typed::{world_types, CMapData};
use or_io::meta::{MetaInstance, SchemaLibrary, Value};

use crate::archetypes::ArchetypeIndex;
use crate::content_flags::ContentFlags;
use crate::extents;
use crate::field;
use crate::keys;
use crate::map_data::MapData;
use crate::validate::{self, Problem};

/// Why a world file would not be written.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("{0} structural problem(s) the game would misread: {problems}", problems = .1.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))]
    Structural(usize, Vec<Problem>),
    #[error("not a CMapData")]
    NotAMap,
    #[error("{0} entity archetype(s) unresolved, so the extents would be a lower bound")]
    IncompleteExtents(usize),
    #[error("the box the map streams by comes out holding nothing or not finite, as it does where an entity states a scale that is not above nought, so no extents are written")]
    NoStreamingExtents,
    #[error("`{0}` is not a CMapData or a CMapTypes")]
    NotAWorldFile(String),
    #[error("{0}")]
    NoSchema(String),
    #[error(transparent)]
    Meta(#[from] or_io::meta::MetaError),
}

/// Refuse a document the game would misread.
///
/// A tree that is not a `CMapData` passes: this says nothing about documents
/// it does not understand.
pub fn refuse_if_broken(root: &MetaInstance) -> Result<(), WriteError> {
    let Some(map) = MapData::new(root) else {
        return Ok(());
    };
    let problems = validate::check(&map);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(WriteError::Structural(problems.len(), problems))
    }
}

/// Refuse a typed map the game would misread.
pub fn refuse_if_broken_typed(map: &CMapData) -> Result<(), WriteError> {
    let problems = validate::check_typed(map);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(WriteError::Structural(problems.len(), problems))
    }
}

/// Encode a world document, refusing one the game would misread.
///
/// The layout is the one the document was read with, so an untouched
/// document re-encodes to the bytes it arrived as.
///
/// ⚠ A synthesised layout is the fallback only when the writer refuses with
/// [`or_io::meta::MetaError::OutgrewItsLayout`], never the default: it
/// reproduces none of the staged corpus's 3,527 PSO and 2,338 RBM documents
/// byte for byte, where the arrival layout reproduces all of them, so an
/// unconditional synthesis path would change every file.
pub fn encode(root: &MetaInstance, layout: &MetaLayout) -> Result<Vec<u8>, WriteError> {
    encode_with(or_io::meta::default_library(), root, layout)
}

/// [`encode`], synthesising any fallback layout from a named schema library.
pub fn encode_with(
    library: &SchemaLibrary,
    root: &MetaInstance,
    layout: &MetaLayout,
) -> Result<Vec<u8>, WriteError> {
    refuse_if_broken(root)?;
    match write_meta_binary(layout.format, Some(layout), root) {
        Err(e) if e.outgrew_its_layout() => {
            tracing::info!(
                reason = %e,
                "the document outgrew its own allocation; encoding against a synthesised layout"
            );
            Ok(write_meta_binary(
                layout.format,
                Some(&synthesise(library, root, layout)?),
                root,
            )?)
        }
        other => Ok(other?),
    }
}

/// A layout for a tree that no longer fits the one it arrived with.
///
/// The document's own type table comes first (preserving every member of the
/// build it came from), then the world classes declared in `or-io` for any
/// class a PSO table did not state, then `library` for anything neither holds
/// nor names — so synthesis works with no schema snapshot staged.
///
/// ⚠ The donor supplies a class's `signature` word and nothing else: no tool
/// here or in CodeWalker derives one, so it is taken from the document rather
/// than left at zero. Every offset, ordering and padding byte comes from the
/// value tree, which keeps a second save byte-identical to the first.
fn synthesise(
    library: &SchemaLibrary,
    root: &MetaInstance,
    layout: &MetaLayout,
) -> Result<MetaLayout, WriteError> {
    let mut tables = type_tables::of_layout(layout);
    if matches!(&layout.container, ContainerLayout::Pso(pso) if !pso.is_gta_vi()) {
        type_tables::fill(&mut tables, world_types::declared());
    }
    let snapshot = (!library.structs.is_empty() || !library.enums.is_empty()).then_some(library);
    let empty = SchemaLibrary::default();
    let typed = type_tables::layered(&empty, &tables, snapshot);
    let container = match &layout.container {
        ContainerLayout::Rbm(donor) => ContainerLayout::Rbm(Box::new(rbm_layout_for_instance(
            &typed,
            root,
            Some(&donor.model),
        )?)),
        ContainerLayout::Pso(_) => ContainerLayout::Pso(pso_layout_for_instance(&typed, root)?),
        // RBF needs no layout at all, so it has no allocation to outgrow.
        ContainerLayout::Rbf(rbf) => ContainerLayout::Rbf(rbf.clone()),
    };
    Ok(MetaLayout {
        format: layout.format,
        container,
    })
}

/// Add the flag bits a map's contents imply, leaving the rest alone.
///
/// Returns whether anything changed.
///
/// ⚠ **Additive, and clearing would be a defect.** `contentFlags` bit 9
/// marks a `_critical_` map, an authoring decision no derivation produces,
/// and a map group's members can carry a neighbour's claim. Over a mounted
/// retail Legacy install 1,476 of 11,076 maps set a `contentFlags` bit their
/// own contents do not imply — 1,338 of them bit 9 — so writing the derived
/// word would stop 1,338 maps loading with their area. A bit the contents
/// imply and the file does not set is content the streamer is never told
/// about.
pub fn apply_flags(root: &mut MetaInstance) -> Result<bool, WriteError> {
    let implied = {
        let map = MapData::new(root).ok_or(WriteError::NotAMap)?;
        ContentFlags::of(&map)
    };
    let stored_flags = field::u32_at(root, keys::FLAGS).unwrap_or(0);
    let stored_content = field::u32_at(root, keys::CONTENT_FLAGS).unwrap_or(0);
    let mut changed = set_u32(root, keys::FLAGS, stored_flags | implied.flags);
    changed |= set_u32(root, keys::CONTENT_FLAGS, stored_content | implied.content);
    Ok(changed)
}

/// Add the flag bits a typed map's contents imply, leaving the rest alone.
///
/// Shares [`ContentFlags::of_typed`] with [`apply_flags`]: additive bit-OR
/// preserves authoring bits such as `contentFlags` bit 9 (`_critical_`).
pub fn apply_flags_typed(map: &mut CMapData) -> Result<bool, WriteError> {
    let implied = ContentFlags::of_typed(map);
    let new_flags = map.flags | implied.flags;
    let new_content = map.content_flags | implied.content;
    let changed = new_flags != map.flags || new_content != map.content_flags;
    map.flags = new_flags;
    map.content_flags = new_content;
    Ok(changed)
}

/// Recompute a map's four extents and write them into the tree.
///
/// ⚠ Refuses when any entity's archetype is unresolved: extents computed
/// from a subset are smaller than the truth, and a map whose extents are too
/// small is one the streamer skips. A lower bound written into the file is
/// worse than the stale value it replaces.
pub fn apply_extents(root: &mut MetaInstance, index: &ArchetypeIndex) -> Result<bool, WriteError> {
    let computed = {
        let map = MapData::new(root).ok_or(WriteError::NotAMap)?;
        extents::compute(&map, index)
    };
    let Some((entities, streaming)) = validated_extents(&computed)? else {
        return Ok(false);
    };

    let mut changed = set_vec3(root, keys::ENTITIES_EXTENTS_MIN, entities.min);
    changed |= set_vec3(root, keys::ENTITIES_EXTENTS_MAX, entities.max);
    changed |= set_vec3(root, keys::STREAMING_EXTENTS_MIN, streaming.min);
    changed |= set_vec3(root, keys::STREAMING_EXTENTS_MAX, streaming.max);
    Ok(changed)
}

/// Recompute a typed map's four extents and write them into `map`.
///
/// Refuses on unresolved archetypes or empty/non-finite streaming extents,
/// matching [`apply_extents`].
pub fn apply_extents_typed(map: &mut CMapData, index: &ArchetypeIndex) -> Result<bool, WriteError> {
    let computed = extents::compute_typed(map, index);
    let Some((entities, streaming)) = validated_extents(&computed)? else {
        return Ok(false);
    };

    let mut changed = set_decl_vec3(&mut map.entities_extents_min, entities.min);
    changed |= set_decl_vec3(&mut map.entities_extents_max, entities.max);
    changed |= set_decl_vec3(&mut map.streaming_extents_min, streaming.min);
    changed |= set_decl_vec3(&mut map.streaming_extents_max, streaming.max);
    Ok(changed)
}

fn validated_extents(
    computed: &extents::Extents,
) -> Result<Option<(or_world::Aabb, or_world::Aabb)>, WriteError> {
    if !computed.is_complete() {
        return Err(WriteError::IncompleteExtents(computed.unresolved));
    }
    if computed.entities.is_empty() {
        return Ok(None);
    }
    // ⚠ A scale of nought or below leaves an entity out of the streaming box with no word, and a box that holds nothing streams nothing.
    let streaming = computed.streaming;
    if streaming.is_empty() || !(streaming.min.is_finite() && streaming.max.is_finite()) {
        return Err(WriteError::NoStreamingExtents);
    }
    Ok(Some((computed.entities, streaming)))
}

fn set_decl_vec3(slot: &mut or_io::decl::Vec3, value: glam::Vec3) -> bool {
    let new = or_io::decl::Vec3 {
        x: value.x,
        y: value.y,
        z: value.z,
    };
    let changed = *slot != new;
    *slot = new;
    changed
}

/// ⚠ Writes through the field's existing slot and never adds one: a name the
/// type table does not declare makes a document the binary writer refuses,
/// so a missing field returns `false`.
fn set_u32(root: &mut MetaInstance, key: u32, value: u32) -> bool {
    match field::get_mut(root, key) {
        Some(slot @ Value::UInt(_)) => {
            let new = Value::UInt(value as u64);
            let changed = *slot != new;
            *slot = new;
            changed
        }
        Some(slot @ Value::Int(_)) => {
            let new = Value::Int(value as i64);
            let changed = *slot != new;
            *slot = new;
            changed
        }
        _ => false,
    }
}

fn set_vec3(root: &mut MetaInstance, key: u32, value: glam::Vec3) -> bool {
    match field::get_mut(root, key) {
        Some(slot @ Value::Vec3(_)) => {
            let new = Value::Vec3(value.into());
            let changed = *slot != new;
            *slot = new;
            changed
        }
        Some(Value::Vec4(a)) => {
            let new = [value.x, value.y, value.z, a[3]];
            let changed = *a != new;
            *a = new;
            changed
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use or_io::decl::File;
    use or_io::meta::binary::parse_meta_binary_full;
    use or_io::meta::instance::value::HashedString;
    use or_io::meta::{canonical, BinaryFormat, DecodeGaps};

    fn map() -> MetaInstance {
        let mut ent = MetaInstance::new("CEntityDef");
        ent.set("archetypeName", Value::Hash(HashedString::new("prop_x")));
        ent.set("position", Value::Vec3([0.0, 0.0, 0.0]));
        ent.set("rotation", Value::Vec4([0.0, 0.0, 0.0, 1.0]));
        ent.set("scaleXY", Value::Float(1.0));
        ent.set("scaleZ", Value::Float(1.0));
        ent.set("parentIndex", Value::Int(-1));
        ent.set(
            "lodLevel",
            Value::Enum {
                type_name: "rage__eLodType".into(),
                variant: "LODTYPES_DEPTH_HD".into(),
            },
        );

        let mut root = MetaInstance::new("CMapData");
        root.set("flags", Value::UInt(0));
        root.set("contentFlags", Value::UInt(0));
        root.set("entitiesExtentsMin", Value::Vec3([0.0; 3]));
        root.set("entitiesExtentsMax", Value::Vec3([0.0; 3]));
        root.set("streamingExtentsMin", Value::Vec3([0.0; 3]));
        root.set("streamingExtentsMax", Value::Vec3([0.0; 3]));
        root.set(
            "entities",
            Value::Array(vec![Value::Pointer(Some(Box::new(ent)))]),
        );
        root
    }

    #[test]
    fn a_broken_hierarchy_is_refused_before_anything_is_encoded() {
        let mut root = map();
        let entities = field::get_mut(&mut root, keys::ENTITIES).unwrap();
        if let Value::Array(items) = entities {
            if let Some(Value::Pointer(Some(ent))) = items.first_mut() {
                ent.set("parentIndex", Value::Int(9));
            }
        }
        let err = refuse_if_broken(&root).unwrap_err();
        assert!(matches!(err, WriteError::Structural(1, _)), "{err}");
        assert!(err.to_string().contains("entity 0"), "{err}");
    }

    #[test]
    fn growing_and_shrinking_a_map_synthesises_without_a_schema_snapshot() {
        let empty = SchemaLibrary::default();
        let mut typed = crate::create::map("hills");
        crate::create::place(
            &mut typed,
            &crate::create::Placed::at(HashedString::new("prop_x"), Vec3::ZERO, 60.0),
        )
        .expect("places entity");
        let pso_bytes = typed.to_bytes().expect("saves as PSO without snapshot");
        let (pso_doc, _) =
            parse_meta_binary_full(&empty, &pso_bytes, &mut DecodeGaps::lenient()).expect("reads");
        let rbm_layout =
            canonical::layout_for(world_types::declared(), &pso_doc, BinaryFormat::Rbm, None)
                .expect("rbm layout");
        let rbm_bytes =
            write_meta_binary(BinaryFormat::Rbm, Some(&rbm_layout), &pso_doc).expect("rbm bytes");

        for (label, bytes) in [
            ("hills_pso.ymap", &pso_bytes),
            ("hills_rbm.ymap", &rbm_bytes),
        ] {
            let (mut doc, layout) =
                parse_meta_binary_full(&empty, bytes, &mut DecodeGaps::lenient())
                    .expect("parses without snapshot");
            let first_entity = MapData::new(&doc)
                .expect("a CMapData")
                .entities()
                .next()
                .expect("one entity")
                .instance()
                .clone();

            // Grow the entities array so the arrival layout is outgrown and synthesis must run.
            if let Some(Value::Array(items)) = field::get_mut(&mut doc, keys::ENTITIES) {
                items.push(Value::Pointer(Some(Box::new(first_entity.clone()))));
            }
            let outgrew = write_meta_binary(layout.format, Some(&layout), &doc)
                .expect_err("arrival layout must refuse a grown array");
            assert!(outgrew.outgrew_its_layout(), "{label}: {outgrew}");

            let grown_bytes = encode_with(&empty, &doc, &layout)
                .unwrap_or_else(|e| panic!("{label}: synthesis with empty schema failed: {e}"));
            let (mut grown_doc, grown_layout) =
                parse_meta_binary_full(&empty, &grown_bytes, &mut DecodeGaps::lenient())
                    .expect("grown map reads back");
            assert_eq!(
                MapData::new(&grown_doc).expect("a CMapData").entity_count(),
                2,
                "{label}"
            );

            // Shrink the entities array back to one and encode again with an empty schema library.
            if let Some(Value::Array(items)) = field::get_mut(&mut grown_doc, keys::ENTITIES) {
                items.pop();
            }
            let shrunk_bytes = encode_with(&empty, &grown_doc, &grown_layout)
                .unwrap_or_else(|e| panic!("{label}: shrunk encode failed: {e}"));
            let (shrunk_doc, _) =
                parse_meta_binary_full(&empty, &shrunk_bytes, &mut DecodeGaps::lenient())
                    .expect("shrunk map reads back");
            assert_eq!(
                MapData::new(&shrunk_doc)
                    .expect("a CMapData")
                    .entity_count(),
                1,
                "{label}"
            );

            // Verify WorkingSet::finish succeeds end-to-end on both grow and shrink.
            let (ws_doc, ws_layout) =
                parse_meta_binary_full(&empty, bytes, &mut DecodeGaps::lenient()).expect("reads");
            let map_hash = or_io::string_hash(b"hills");
            let mut ws = crate::execute::WorkingSet::new();
            ws.add(label, ws_doc, ws_layout);
            ws.add_entities(map_hash, vec![first_entity])
                .expect("adds entity");
            let finished = ws
                .finish()
                .unwrap_or_else(|e| panic!("{label}: WorkingSet::finish (grow) failed: {e}"));
            assert_eq!(finished.len(), 1);
            let (back_doc, back_layout) =
                parse_meta_binary_full(&empty, &finished[0].1, &mut DecodeGaps::lenient())
                    .expect("WorkingSet grown output reads back");
            assert_eq!(
                MapData::new(&back_doc).expect("a CMapData").entity_count(),
                2,
                "{label}"
            );

            let mut ws_shrink = crate::execute::WorkingSet::new();
            ws_shrink.add(label, back_doc, back_layout);
            ws_shrink
                .delete_entity(map_hash, 1)
                .expect("deletes entity");
            let finished_shrink = ws_shrink
                .finish()
                .unwrap_or_else(|e| panic!("{label}: WorkingSet::finish (shrink) failed: {e}"));
            assert_eq!(finished_shrink.len(), 1);
            let (back_shrunk, _) =
                parse_meta_binary_full(&empty, &finished_shrink[0].1, &mut DecodeGaps::lenient())
                    .expect("WorkingSet shrunk output reads back");
            assert_eq!(
                MapData::new(&back_shrunk)
                    .expect("a CMapData")
                    .entity_count(),
                1,
                "{label}"
            );
        }

        // Growing an empty PSO map (whose own type table does not yet state CEntityDef) falls back
        // to the world classes declared in `or-io` without needing a schema snapshot.
        let empty_pso = crate::create::map("empty_hills")
            .to_bytes()
            .expect("empty PSO map saves");
        let (mut empty_doc, empty_layout) =
            parse_meta_binary_full(&empty, &empty_pso, &mut DecodeGaps::lenient()).expect("reads");
        let sample_entity = MapData::new(&pso_doc)
            .expect("a CMapData")
            .entities()
            .next()
            .expect("one entity")
            .instance()
            .clone();
        if let Some(Value::Array(items)) = field::get_mut(&mut empty_doc, keys::ENTITIES) {
            items.push(Value::Pointer(Some(Box::new(sample_entity))));
        }
        let first_entity_bytes = encode_with(&empty, &empty_doc, &empty_layout)
            .expect("empty PSO map takes its first entity via declared world types");
        let (back, _) =
            parse_meta_binary_full(&empty, &first_entity_bytes, &mut DecodeGaps::lenient())
                .expect("reads back");
        assert_eq!(MapData::new(&back).expect("a CMapData").entity_count(), 1);
    }

    #[test]
    fn typed_flags_are_additive_and_broken_typed_maps_are_refused() {
        let mut typed = crate::create::map("hills");
        crate::create::place(
            &mut typed,
            &crate::create::Placed::at(HashedString::new("prop_x"), Vec3::ZERO, 60.0),
        )
        .expect("placed");
        typed.content_flags = crate::content_flags::content::CRITICAL;
        assert!(apply_flags_typed(&mut typed).expect("applies flags"));
        assert_eq!(
            typed.content_flags,
            crate::content_flags::content::CRITICAL | crate::content_flags::content::HD
        );
        assert!(!apply_flags_typed(&mut typed).expect("idempotent"));

        typed.entities[0].parent_index = 0;
        let err = refuse_if_broken_typed(&typed).unwrap_err();
        assert!(matches!(err, WriteError::Structural(1, _)), "{err}");
    }
}
