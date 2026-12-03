//! A scanned GTA VI map's entity moved, turned, scaled or retyped on the Map screen: each edit sets
//! the entity's members in the document's metadata tree as one step of Undo, the Map screen places
//! the tree's values, and Save As writes the edited tree as a loose resource.
//!
//! ⚠ An entity takes an archetype of its class family that its map names or that an open or found
//! map types body holds: a map's string table holds no entry of the archetype words' namespace, so
//! the writer adds no text for a new word. An interior takes another only where its rooms and
//! portals were read: its exit portals are the new layout's portals that touch room 0, and its
//! default entity sets keep only the names the new layout declares.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use glam::{Quat, Vec3};
use or_io::gta6::map::links::Interior;
use or_io::gta6::map::{ArchetypeClass, Entity, MapData};
use or_io::hash::literal_string_hash as lit;
use or_io::meta::instance::HashedString;
use or_io::meta::{MetaInstance, Value};
use or_world::transform::Pose;
#[cfg(test)]
use or_world_gta6::edit::placement;
use or_world_gta6::edit::{
    self, extents, name, Refused, Set, ENTITIES, POSITION, ROTATION, SCALE_XY, SCALE_Z,
};

use crate::state::presets::MetaStep;
use crate::state::{AppState, Change, DocPayload, DocumentId, MetaEdit};

const ARCHETYPE_NAME: u32 = lit(b"archetypeName");
/// The archetype's 64-bit name word an entity names it by.
const ARCHETYPE_WORD: u32 = 0xC8A7_B90A;
const NUM_EXIT_PORTALS: u32 = lit(b"numExitPortals");
const DEFAULT_ENTITY_SETS: u32 = lit(b"defaultEntitySets");

/// `n` as the kind of number `stored` holds.
fn number_like(stored: Option<&Value>, n: u64) -> Value {
    match stored {
        Some(Value::Int(_)) => Value::Int(n as i64),
        _ => Value::UInt(n),
    }
}

/// Member `member` of entity `index` in the map's tree.
fn member_of(tree: &MetaInstance, index: usize, member: u32) -> Option<&Value> {
    let Some(Value::Array(items)) = tree.get(&name(ENTITIES)) else {
        return None;
    };
    match items.get(index)? {
        Value::Struct(inst) | Value::Pointer(Some(inst)) => inst.get(&name(member)),
        _ => None,
    }
}

/// The name hash a `defaultEntitySets` element holds.
fn set_name(v: &Value) -> Option<u32> {
    match v {
        Value::Hash(h) => Some(h.hash),
        Value::UInt(n) => Some(*n as u32),
        Value::Int(n) => Some(*n as u32),
        _ => None,
    }
}

/// Why a map's tree did not take an edit, in the language in use.
pub(in crate::state) fn refused_said(why: Refused) -> String {
    match why {
        Refused::NotFinite => {
            tr!("A placement whose numbers are not all finite is not written.").to_string()
        }
        Refused::NoValue { index, member } => tr!(
            "Entity {index} of the map's tree holds no value {member}.",
            index = index,
            member = member
        ),
    }
}

/// `m` with each entity's placement and archetype as `tree` holds them.
pub(in crate::state) fn synced(m: &MapData, tree: &MetaInstance) -> MapData {
    let mut m = m.clone();
    if let Some((entities, streaming)) = extents::extents_of(tree) {
        (m.entities_extents, m.streaming_extents) = (entities, streaming);
    }
    let Some(Value::Array(items)) = tree.get(&name(ENTITIES)) else {
        return m;
    };
    let names = [
        POSITION,
        ROTATION,
        SCALE_XY,
        SCALE_Z,
        ARCHETYPE_NAME,
        ARCHETYPE_WORD,
    ]
    .map(name);
    for (e, item) in m.entities.iter_mut().zip(items) {
        if let Value::Struct(inst) | Value::Pointer(Some(inst)) = item {
            read_into(e, inst, &names);
        }
    }
    m
}

fn read_into(e: &mut Entity, inst: &MetaInstance, names: &[String; 6]) {
    let get = |k: usize| inst.get(&names[k]);
    if let Some(Value::Vec3(p)) = get(0) {
        e.position = *p;
    }
    if let Some(Value::Vec4(q)) = get(1) {
        e.rotation = *q;
    }
    if let Some(Value::Float(s)) = get(2) {
        e.scale_xy = *s as f32;
    }
    if let Some(Value::Float(s)) = get(3) {
        e.scale_z = *s as f32;
    }
    if let Some(Value::Hash(h)) = get(4) {
        e.archetype_name = h.hash;
    }
    match get(5) {
        Some(Value::UInt(word)) => e.archetype_word = *word,
        Some(Value::String(text)) => {
            e.archetype_word = or_io::gta6::hash::name_hash64(text.as_bytes())
        }
        _ => {}
    }
}

impl AppState {
    /// The revision of the metadata tree of the document at `path`, and the tree once it is edited.
    pub(in crate::state) fn edited_map_tree(&self, path: &Path) -> (u64, Option<&MetaInstance>) {
        let meta = self.documents.iter().find_map(|d| match &d.payload {
            DocPayload::Meta(meta) if d.path.as_deref() == Some(path) => Some(meta),
            _ => None,
        });
        match meta.and_then(|m| Some((m.revision(), &m.parsed.as_ref()?.instance))) {
            Some((0, _)) | None => (0, None),
            Some((revision, tree)) => (revision, Some(tree)),
        }
    }

    /// Whether a drag may place the entity selected: a scanned map's instance lists are not placed.
    pub(crate) fn places_selected(&self) -> bool {
        let Some(m) = self.scanned_map().map(|s| s.data()) else {
            return true;
        };
        let entities = m.map_or(0, |m| m.entities.len());
        self.selected_placed().is_some_and(|p| p.index < entities)
    }

    /// The document the scanned map shown opened as.
    fn scanned_map_document(&self) -> Result<DocumentId, String> {
        let path = (self.scanned_map().map(|s| &s.path))
            .ok_or_else(|| tr!("No scanned GTA VI map is shown.").to_string())?;
        (self.documents.iter())
            .find(|d| d.path.as_ref() == Some(path) && matches!(d.payload, DocPayload::Meta(_)))
            .map(|d| d.id)
            .ok_or_else(|| tr!("The scanned map's document is closed.").to_string())
    }

    /// Stand entity `index` of the scanned map shown at `pose`, the map's extents grown to hold it,
    /// as one step of Undo.
    pub(crate) fn place_scanned_entity(
        &mut self,
        index: usize,
        pose: Pose,
        label: String,
    ) -> Result<(), String> {
        let scanned = self.scanned_map();
        let e = (scanned.and_then(|s| s.data()))
            .and_then(|m| m.entities.get(index))
            .cloned()
            .ok_or_else(|| tr!("The map holds no entity {index}.", index = index))?;
        let archetype = (scanned.and_then(|s| s.archetypes.get(index)))
            .and_then(Option::as_ref)
            .map(|(_, a)| a.clone());
        let doc = self.scanned_map_document()?;
        let position_only =
            self.place_map_entity(doc, index, &e, archetype.as_ref(), pose, label)?;
        self.say_position_only(index, position_only);
        Ok(())
    }

    /// Say that the extents of the shown map hold entity `index`'s position only, where they do.
    fn say_position_only(&mut self, index: usize, position_only: bool) {
        if position_only {
            self.show_warning_toast(tr!(
                "The box or stream distance of entity {index}'s archetype is not known, so the map's extents were grown to hold its position only.",
                index = index
            ));
        }
    }

    /// What the Details of the shown map's entity says of where its edits are saved: into its row
    /// where a GTA VI tree's row opened it, else only as a file of its own.
    pub(crate) fn scanned_map_save_note(&self) -> &'static str {
        let path = self.scanned_map().map(|s| s.path.as_path());
        match path.and_then(|p| crate::state::rpf_archive_open::tree_open::row_of(self, p)) {
            Some(_) => tr!("This body was opened from its row of a GTA VI archive's tree: Save writes its edits into that row, and the archive's Save as… writes a new file, a patched copy where the body fits its entry's chunks, whose table is unchanged and which no run of the game has loaded, else a rebuilt archive, which the game refuses because only its maker can sign the table."),
            None => crate::i18n::tr(crate::state::rpf9_scan::READ_ONLY_BODY),
        }
    }

    /// The layout of the interior archetype of word `word` that an open body or the shown map's
    /// archive holds, where its rooms and portals were read.
    fn known_interior(&self, word: u64) -> Option<Arc<Interior>> {
        let mut held: Vec<&Path> = (self.documents.iter())
            .filter_map(|d| d.path.as_deref())
            .collect();
        let shown = self.scanned_map();
        if let Some((archive, _)) =
            shown.and_then(|s| crate::state::rpf9_scan::scanned_body(&s.path))
        {
            held.push(archive);
        }
        crate::state::gta6_map::links::interior_in(&self.gta6.world, &held, word)
    }

    /// The archetypes entity `index` of the scanned map shown may take, as (word, name).
    // An interior its own and every interior archetype whose layout was read; any other entity
    // those its map's entities name and every base or time archetype an open or found map types
    // body holds.
    pub(crate) fn retype_choices(&self, index: usize) -> Vec<(u64, u32)> {
        let Some(e) =
            (self.scanned_map().and_then(|s| s.data())).and_then(|m| m.entities.get(index))
        else {
            return Vec::new();
        };
        if e.interior {
            let mut kinds = vec![(e.archetype_word, e.archetype_name)];
            self.each_known_archetype(|a| {
                let laid_out = || self.known_interior(a.name_word).is_some();
                if a.class == ArchetypeClass::Interior && laid_out() {
                    kinds.push((a.name_word, a.name));
                }
            });
            kinds.sort_unstable();
            kinds.dedup();
            return kinds;
        }
        let named = (self.scanned_map().and_then(|s| s.data()).into_iter())
            .flat_map(|m| m.entities.iter())
            .filter(|o| !o.interior)
            .map(|o| (o.archetype_word, o.archetype_name));
        let mut kinds: Vec<(u64, u32)> = named.collect();
        self.each_known_archetype(|a| {
            if a.class != ArchetypeClass::Interior {
                kinds.push((a.name_word, a.name));
            }
        });
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// Give entity `index` of the shown map the archetype `name` of word `word`, one step of Undo.
    // One of `retype_choices`; the map's extents grow over its box and stream distance
    // where its archetype is known.
    pub(crate) fn retype_scanned_entity(
        &mut self,
        index: usize,
        word: u64,
        name: u32,
    ) -> Result<(), String> {
        let m = (self.scanned_map().and_then(|s| s.data()))
            .ok_or_else(|| tr!("No scanned GTA VI map is shown.").to_string())?;
        let e = (m.entities.get(index))
            .ok_or_else(|| tr!("The map holds no entity {index}.", index = index))?
            .clone();
        let interior_only = || {
            tr!("An interior takes only its own archetype or another interior archetype whose rooms and portals were read.").to_string()
        };
        if !self.retype_choices(index).contains(&(word, name)) {
            if e.interior {
                return Err(interior_only());
            }
            return Err(tr!("An entity takes only an archetype of its class that its map names or that an open or found map types body holds, and an interior keeps its own.").to_string());
        }
        let mut archetype = None;
        self.each_known_archetype(|a| {
            if archetype.is_none() && (a.name_word, a.name) == (word, name) {
                archetype = Some(a.clone());
            }
        });
        let pose = Pose {
            position: Vec3::from(e.position),
            rotation: Quat::from_array(e.model_rotation()),
            scale_xy: e.scale_xy,
            scale_z: e.scale_z,
        };
        let (root, position_only) = (self.scanned_tree().and_then(extents::extents_of))
            .map_or_else(Default::default, |held| {
                extents::grown(held, &e, archetype.as_ref(), pose)
            });
        let mut values = vec![
            (ARCHETYPE_NAME, Value::Hash(HashedString::from_hash(name))),
            (ARCHETYPE_WORD, Value::UInt(word)),
        ];
        if e.interior && word != e.archetype_word {
            let layout = self.known_interior(word).ok_or_else(interior_only)?;
            // The exit portals are those that touch room 0, the limbo room.
            let exits = (layout.portals.iter())
                .filter(|p| p.room_from == 0 || p.room_to == 0)
                .count() as u64;
            let declared: HashSet<u32> = layout.entity_sets.iter().map(|s| s.name).collect();
            let tree = self.scanned_tree();
            let stored = tree.and_then(|t| member_of(t, index, NUM_EXIT_PORTALS));
            values.push((NUM_EXIT_PORTALS, number_like(stored, exits)));
            if let Some(Value::Array(sets)) =
                tree.and_then(|t| member_of(t, index, DEFAULT_ENTITY_SETS))
            {
                let kept: Vec<Value> = (sets.iter())
                    .filter(|v| set_name(v).is_none_or(|n| declared.contains(&n)))
                    .cloned()
                    .collect();
                if kept.len() != sets.len() {
                    values.push((DEFAULT_ENTITY_SETS, Value::Array(kept)));
                }
            }
        }
        let label = tr!("Retyped entity {index}", index = index);
        let doc = self.scanned_map_document()?;
        let sets: Vec<Set> = (values.into_iter())
            .map(|(member, value)| (Some(index), member, value))
            .chain(
                root.into_iter()
                    .map(|(member, value)| (None, member, value)),
            )
            .map(|(entity, member, value)| Set {
                entity,
                member,
                value,
            })
            .collect();
        self.set_map_entity(doc, &sets, label)?;
        self.say_position_only(index, position_only);
        Ok(())
    }

    /// The scanned map's metadata tree, where its document is open and read.
    fn scanned_tree(&self) -> Option<&MetaInstance> {
        match &self.document(self.scanned_map_document().ok()?)?.payload {
            DocPayload::Meta(meta) => meta.parsed.as_ref().map(|p| &p.instance),
            _ => None,
        }
    }

    /// Stand entity `index` of the map document `doc` at `pose`, its extents grown to hold it, as one step of Undo: `e` is its record and `archetype` its archetype where one is known. Whether an extent grew to hold its position only.
    pub(in crate::state) fn place_map_entity(
        &mut self,
        doc: DocumentId,
        index: usize,
        e: &Entity,
        archetype: Option<&or_io::gta6::map::Archetype>,
        pose: Pose,
        label: String,
    ) -> Result<bool, String> {
        let tree = match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Meta(meta)) => meta.parsed.as_ref().map(|p| &p.instance),
            _ => None,
        };
        let tree =
            tree.ok_or_else(|| tr!("The scanned map's metadata did not read.").to_string())?;
        let (sets, position_only) =
            edit::placing(tree, index, e, archetype, pose).map_err(refused_said)?;
        self.set_map_entity(doc, &sets, label)?;
        Ok(position_only)
    }

    /// Set `sets` in the tree of the map document `doc`, one step of Undo; nothing where each
    /// already holds its value, and nothing at all where one is not found.
    pub(in crate::state) fn set_map_entity(
        &mut self,
        doc: DocumentId,
        sets: &[Set],
        label: String,
    ) -> Result<(), String> {
        let document = (self.document_mut(doc))
            .ok_or_else(|| tr!("The scanned map's document is closed.").to_string())?;
        // A scanned body saves its edits as a copy, so its map edits as its form does.
        if let Some(why) =
            (document.read_only).filter(|w| *w != crate::state::rpf9_scan::READ_ONLY_BODY)
        {
            return Err(crate::i18n::tr(why).to_string());
        }
        let DocPayload::Meta(meta) = &mut document.payload else {
            return Err(tr!("The scanned map's document is closed.").to_string());
        };
        let tree = (meta.parsed.as_mut().map(|p| &mut p.instance))
            .ok_or_else(|| tr!("The scanned map's metadata did not read.").to_string())?;
        let undo = edit::set(tree, sets).map_err(refused_said)?;
        if undo.is_empty() {
            return Ok(());
        }
        let edits = (undo.into_iter())
            .map(|was| {
                let member = MetaStep::Field(name(was.member));
                let path = match was.entity {
                    Some(index) => vec![
                        MetaStep::Field(name(ENTITIES)),
                        MetaStep::Index(index),
                        member,
                    ],
                    None => vec![member],
                };
                MetaEdit::Set {
                    path,
                    other: was.value,
                }
            })
            .collect();
        meta.after_visual_edit_in_place();
        self.record(doc, label, Change::Meta(edits));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use glam::{Quat, Vec3};
    use or_io::gta6::map::{Aabb, MapBody};

    use super::*;
    use crate::state::document::MetaDocument;
    use crate::state::workbench::{Pick, PickKind};

    const WORD: u64 = 0x0123_4567_89AB_CDEF;
    const OTHER: u64 = 0x0FED_CBA9_8765_4321;

    fn entity(interior: bool, word: u64, name: u32) -> Entity {
        Entity {
            interior,
            id: 0x77,
            rotation: [0.0, 0.0, 0.0, 1.0],
            archetype_word: word,
            position: [10.0, -20.0, 5.0],
            archetype_name: name,
            flags: 0,
            scale_xy: 2.0,
            scale_z: 3.0,
            parent_index: -1,
            hash_e74c3c23: 0,
            lod_dist: -1.0,
            child_lod_dist: 0.0,
            num_children: 0,
            tint_value: 0,
            priority_level: 0,
            lod_level: 5,
        }
    }

    fn map(entities: Vec<Entity>) -> MapData {
        let box_of = |x: f32| Aabb {
            min: [-x; 3],
            max: [x; 3],
        };
        MapData {
            name: 1,
            name_word: 2,
            parent: 0,
            hash_6c0f9c8c: 0,
            hash_9e8d32a0: 0,
            hash_ec16451d: 0,
            hash_36c898aa: 0,
            flags: 0,
            content_flags: 0,
            streaming_extents: box_of(500.0),
            entities_extents: box_of(50.0),
            entities,
            prop_lists: Vec::new(),
            grass_lists: Vec::new(),
        }
    }

    /// The tree a map of `entities` reads to, the members the edits set and nothing else.
    fn tree(entities: &[Entity]) -> MetaInstance {
        let items = entities.iter().map(|e| {
            let mut inst = MetaInstance::new("CEntityDef");
            inst.set(name(POSITION), Value::Vec3(e.position));
            inst.set(name(ROTATION), Value::Vec4(e.rotation));
            inst.set(name(SCALE_XY), Value::Float(f64::from(e.scale_xy)));
            inst.set(name(SCALE_Z), Value::Float(f64::from(e.scale_z)));
            let hashed = HashedString::from_hash(e.archetype_name);
            inst.set(name(ARCHETYPE_NAME), Value::Hash(hashed));
            inst.set(name(ARCHETYPE_WORD), Value::UInt(e.archetype_word));
            Value::Pointer(Some(Box::new(inst)))
        });
        let mut root = MetaInstance::new("CMapData");
        root.set(name(ENTITIES), Value::Array(items.collect()));
        root
    }

    fn shown(state: &AppState) -> &MapData {
        (state.scanned_map().and_then(|s| s.data())).expect("the map is shown")
    }

    #[test]
    fn an_entity_moved_and_retyped_on_the_map_screen_is_one_step_each_of_its_tree() {
        let _serial = crate::ui::theme::serial();
        let dir = tempfile::tempdir().expect("a scratch directory");
        let path: PathBuf = dir.path().join("0x10.rbm");
        let entities = vec![
            entity(false, WORD, 0xAAAA_0001),
            entity(false, OTHER, 0xBBBB_0002),
            entity(true, 0x55, 0xCCCC_0003),
        ];
        let mut state = AppState::new();
        crate::state::gta6_map::keep_read(
            &state.gta6.world,
            &path,
            MapBody::Data(map(entities.clone())),
        );
        let mut meta = MetaDocument::empty();
        meta.parsed.as_mut().expect("a tree").instance = tree(&entities);
        let doc = state.insert_document(path.clone(), DocPayload::Meta(meta), None, None);
        state.active_document = Some(doc);
        state.refresh_scanned_map();
        state.pick_shown(
            None,
            None,
            Some(Pick {
                source: path.display().to_string(),
                kind: PickKind::Entity(0),
            }),
        );

        let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let pose = Pose {
            position: Vec3::new(1.5, -2.5, 3.5),
            rotation: quarter,
            scale_xy: 0.5,
            scale_z: 4.0,
        };
        state.place_entity_in("ignored", 0, pose, "Moved entity 0".into());
        state.refresh_scanned_map();
        let moved = &shown(&state).entities[0];
        assert_eq!(moved.position, [1.5, -2.5, 3.5]);
        assert_eq!((moved.scale_xy, moved.scale_z), (0.5, 4.0));
        // The model turns by the quaternion placed, and the entity stores its conjugate.
        let turned = Quat::from_array(moved.model_rotation()) * Vec3::X;
        assert!((turned - Vec3::Y).length() < 1e-5, "{turned}");
        assert!(moved.rotation[2] < 0.0, "{:?}", moved.rotation);
        let placed = &state.scanned_map().expect("shown").scene.placed[0];
        assert_eq!(placed.obb.position, Vec3::new(1.5, -2.5, 3.5));

        // Retyped to the second entity's archetype; an archetype no entity of its class names is refused.
        state
            .retype_scanned_entity(0, OTHER, 0xBBBB_0002)
            .expect("an archetype the map names");
        for (word, name) in [
            (0x55, 0xCCCC_0003),
            (0x99, 0xBBBB_0002),
            (OTHER, 0xAAAA_0001),
        ] {
            assert!(state.retype_scanned_entity(0, word, name).is_err());
        }
        state.refresh_scanned_map();
        let retyped = &shown(&state).entities[0];
        assert_eq!(
            (retyped.archetype_word, retyped.archetype_name),
            (OTHER, 0xBBBB_0002)
        );
        assert_eq!(retyped.position, [1.5, -2.5, 3.5], "the move is kept");

        assert!(state.undo().is_some());
        state.refresh_scanned_map();
        assert_eq!(shown(&state).entities[0].archetype_word, WORD);
        assert!(state.undo().is_some());
        state.refresh_scanned_map();
        assert_eq!(shown(&state).entities[0], entities[0], "both steps undone");
        assert!(state.redo().is_some());
        state.refresh_scanned_map();
        assert_eq!(shown(&state).entities[0].position, [1.5, -2.5, 3.5]);
    }

    #[test]
    fn a_move_past_the_stored_streaming_extents_grows_them_in_the_same_step() {
        let _serial = crate::ui::theme::serial();
        let dir = tempfile::tempdir().expect("a scratch directory");
        let path: PathBuf = dir.path().join("0x30.rbm");
        let mut e = entity(false, WORD, 0xAAAA_0001);
        e.lod_dist = 40.0;
        let read = map(vec![e.clone()]);
        let mut state = AppState::new();
        crate::state::gta6_map::keep_read(&state.gta6.world, &path, MapBody::Data(read.clone()));
        let mut root = tree(std::slice::from_ref(&e));
        let extents = [
            ("entitiesExtentsMin", read.entities_extents.min),
            ("entitiesExtentsMax", read.entities_extents.max),
            ("streamingExtentsMin", read.streaming_extents.min),
            ("streamingExtentsMax", read.streaming_extents.max),
        ];
        for (member, v) in extents {
            root.set(name(lit(member.as_bytes())), Value::Vec3(v));
        }
        let mut meta = MetaDocument::empty();
        meta.parsed.as_mut().expect("a tree").instance = root;
        let doc = state.insert_document(path.clone(), DocPayload::Meta(meta), None, None);
        state.active_document = Some(doc);
        state.refresh_scanned_map();

        let pose = Pose {
            position: Vec3::new(480.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale_xy: 1.0,
            scale_z: 1.0,
        };
        state
            .place_scanned_entity(0, pose, "Moved entity 0".into())
            .expect("placed");
        state.refresh_scanned_map();
        // 40 m past x = 480 reaches 520; no archetype box is known, so entitiesExtents holds the
        // position only, and the move says so.
        let moved = shown(&state);
        assert_eq!(moved.streaming_extents.max, [520.0, 500.0, 500.0]);
        assert_eq!(moved.streaming_extents.min, [-500.0; 3]);
        assert_eq!(moved.entities_extents.max, [480.0, 50.0, 50.0]);
        assert_eq!(moved.entities_extents.min, read.entities_extents.min);
        assert_eq!(moved.entities[0].position, [480.0, 0.0, 0.0]);
        assert!(warned_position_only(&state));

        assert_eq!(state.undo().as_deref(), Some("Moved entity 0"));
        state.refresh_scanned_map();
        assert_eq!(shown(&state).streaming_extents, read.streaming_extents);
        assert_eq!(shown(&state).entities_extents, read.entities_extents);
        assert_eq!(shown(&state).entities[0].position, e.position);
    }

    fn warned_position_only(state: &AppState) -> bool {
        (state.toasts.iter()).any(|t| t.message.contains("grown to hold its position only"))
    }

    #[test]
    fn an_interior_stores_the_quaternion_itself_and_a_pose_not_finite_is_refused() {
        let pose = |rotation, scale_xy| Pose {
            position: Vec3::ZERO,
            rotation,
            scale_xy,
            scale_z: 1.0,
        };
        let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let [_, (_, interior), ..] = placement(true, pose(quarter, 1.0)).expect("finite");
        let [_, (_, entity), ..] = placement(false, pose(quarter, 1.0)).expect("finite");
        let Value::Vec4(i) = interior else {
            panic!("a quaternion")
        };
        let Value::Vec4(e) = entity else {
            panic!("a quaternion")
        };
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-6;
        assert!(near([i[2], i[3]], [quarter.z, quarter.w]), "{i:?}");
        assert!(near([e[2], e[3]], [-quarter.z, quarter.w]), "{e:?}");
        assert!(placement(false, pose(quarter, f32::NAN)).is_err());
    }
}
