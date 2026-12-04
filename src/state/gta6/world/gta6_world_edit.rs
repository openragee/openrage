//! The edits of the World screen on a GTA VI build: the entity selected there is stood, turned or scaled in the document of its
//! map, through the placement the Map screen makes (`or_world_gta6::edit`), and the world draws the map as that document's tree
//! places it.
//!
//! ⚠ **The document owns the edit.** Each change is one step of the map document's own history, which Undo takes back; the
//! document is opened behind the screen where it is not open yet. Nothing is written until that document is saved, and never
//! into the build.
//!
//! ⚠ **The world follows the documents by their revision**, once a frame: of a map this screen changed, an edit, an Undo, a
//! Redo or a move made on the Map screen is drawn by the next selection, and a document closed gives its map back as the build
//! has it. A map the Map screen alone changed is not followed.
//!
//! An entity is taken out by `gta6_map`'s `world_delete`, and whether a changed map still fits its archive is `gta6_world_fits`'s.

use std::fs::File;
use std::path::Path;

use or_io::container::rpf::{read_rpf9_body, Rpf9Sections};
use or_io::gta6::map::{Archetype, MapBody};
use or_world::sentence::Sentence;
use or_world::transform::Pose;
use or_world_gta6::edit::{self, POSITION, ROTATION, SCALE_XY, SCALE_Z};

use crate::state::gta6_map::opened_map;
use crate::state::gta6_map_edit::refused_said;
use crate::state::rpf9_scan::scanned_body;
use crate::state::workbench::{pose_of_picked, WorldChange};
use crate::state::world_session::LaidTree;
use crate::state::{AppState, DocPayload, DocumentId};

/// The bytes a map body is read to.
const BODY_LIMIT: u64 = 256 << 20;

/// Why the World screen changes nothing of an instance of a list.
pub const NO_RECORD: Sentence = or_world::sentence!(
    "An instance of a list of props or of grass has no record of its own, so the World screen changes nothing of it"
);
/// Why the World screen changes nothing of what an interior draws.
pub const OF_AN_INTERIOR: Sentence = or_world::sentence!(
    "What an interior draws is placed by the entity that places the interior, which the World screen neither moves nor takes out: Open in the Map screen moves it there"
);

/// Why no change asked of `picked` is made of `held`, the entity its map's document holds at its place: the document was changed where the world does not draw it, and holds another entity there.
pub(in crate::state) fn held_at_its_place(
    picked: &or_world::pick::Picked,
    held: Option<&or_io::gta6::map::Entity>,
) -> Result<(), String> {
    let it = held.is_some_and(|e| {
        let at = glam::Vec3::from(e.position);
        // A metre's thousandth, or as much of where it stands as a float keeps far from the origin.
        let near = 1e-3 * at.abs().max_element().max(1.0);
        e.archetype_word == picked.name.archetype && at.distance(picked.position) <= near
    });
    match it {
        true => Ok(()),
        false => Err(tr!("The map's document holds another entity at that place than the one selected, as a change the World screen does not draw left it: nothing is changed").to_string()),
    }
}

impl AppState {
    /// Whether the World screen shows a GTA VI build, whose edits its maps' documents hold.
    pub fn world_is_of_documents(&self) -> bool {
        (self.world.key()).is_some_and(|key| key.game.is_gta_vi())
    }

    /// The map document the World screen last changed, which its Undo and Redo step; `None` on any other screen and once it is closed.
    pub fn world_edited_document(&self) -> Option<DocumentId> {
        let on_screen = self.active_workspace == crate::state::Workspace::World;
        let path = self.workbench.maps.gta6.world_document.as_deref()?;
        (on_screen && self.world_is_of_documents())
            .then(|| self.meta_document_at(path))
            .flatten()
    }

    /// The map body at `path`, a body of an archive, opened as a document behind the screen on show.
    pub(in crate::state) fn open_world_map(&mut self, path: &Path) -> Result<DocumentId, String> {
        let no_body =
            || tr!("The world names what is selected by no body of an archive").to_string();
        let (archive, offset) = scanned_body(path).ok_or_else(no_body)?;
        let unread = |why: String| format!("{}: {why}", archive.display());
        let file = File::open(archive).map_err(|e| unread(e.to_string()))?;
        let (find, bytes) =
            read_rpf9_body(&file, offset, BODY_LIMIT).map_err(|e| unread(e.to_string()))?;
        let sections = Rpf9Sections::of(&find, &bytes).ok_or_else(no_body)?;
        self.open_linked_map(path, &sections)
    }

    /// Change what the World screen has selected of a GTA VI map as `change` says, as one step of its map's document.
    pub(in crate::state) fn edit_gta6_world_selection(&mut self, change: WorldChange) {
        if let Err(why) = self.try_edit_gta6_world_selection(change) {
            self.show_error_toast(why);
        }
    }

    fn try_edit_gta6_world_selection(&mut self, change: WorldChange) -> Result<(), String> {
        if change == WorldChange::Delete {
            return self.delete_gta6_world_selection();
        }
        let Some(session) = self.world.session() else {
            return Ok(());
        };
        let picking = session.picking();
        let Some(docs) = session.document_edits() else {
            return Ok(());
        };
        let (Some(picked), Some((path, place))) = (picking.picked(), docs.picked_document()) else {
            return Ok(());
        };
        // ⚠ Before its map's document is opened: a thing refused leaves no tab behind.
        (docs.picked_takes_edits()).map_err(|why| crate::i18n::tr(why.key()).to_string())?;
        let doc = match self.meta_document_at(&path) {
            Some(doc) => doc,
            None => self.open_world_map(&path)?,
        };
        let no_record = || crate::i18n::tr(NO_RECORD.key()).to_string();
        let e = match opened_map(&self.gta6.world, &path) {
            Some(Ok(body)) => match &*body {
                MapBody::Data(m) => m.entities.get(place).cloned().ok_or_else(no_record)?,
                MapBody::Types(_) => return Err(no_record()),
            },
            Some(Err(why)) => return Err(why),
            None => return Err(tr!("The scanned map's metadata did not read.").to_string()),
        };
        if e.interior {
            return Err(crate::i18n::tr(OF_AN_INTERIOR.key()).to_string());
        }
        let mut archetype: Option<Archetype> = None;
        self.each_known_archetype(|a| {
            if archetype.is_none() && a.name_word == e.archetype_word {
                archetype = Some(a.clone());
            }
        });
        let stood = pose_of_picked(picked);
        // ⚠ Each sets what it changes alone: the rest stays as the tree states it, not as a drawn matrix gives it back.
        let (pose, members): (Pose, Vec<u32>) = match change {
            WorldChange::Move(position) => (Pose { position, ..stood }, vec![POSITION]),
            WorldChange::Turn(position, rotation) => (
                Pose {
                    position,
                    rotation,
                    ..stood
                },
                vec![POSITION, ROTATION],
            ),
            WorldChange::Scale(scale_xy, scale_z) => (
                Pose {
                    scale_xy,
                    scale_z,
                    ..stood
                },
                vec![SCALE_XY, SCALE_Z],
            ),
            // Every part typed before one Enter is set at once, so the document takes them as one step.
            WorldChange::Typed(typed) => {
                let (mut pose, mut members) = (stood, Vec::new());
                if let Some(position) = typed.position {
                    pose.position = position;
                    members.push(POSITION);
                }
                if let Some(rotation) = typed.rotation {
                    pose.rotation = rotation;
                    members.extend([POSITION, ROTATION]);
                }
                if let Some((scale_xy, scale_z)) = typed.scale {
                    (pose.scale_xy, pose.scale_z) = (scale_xy, scale_z);
                    members.extend([SCALE_XY, SCALE_Z]);
                }
                (pose, members)
            }
            WorldChange::Delete => return Ok(()),
        };
        let name = &picked.name;
        let called =
            (name.archetype_name.clone()).unwrap_or_else(|| format!("0x{:016X}", name.archetype));
        let label = match change {
            WorldChange::Scale(..) => tr!("Scaled {name}", name = called),
            WorldChange::Typed(typed) if typed.scale.is_some() => {
                match typed.position.is_some() || typed.rotation.is_some() {
                    true => tr!("Moved and scaled {name}", name = called),
                    false => tr!("Scaled {name}", name = called),
                }
            }
            _ => tr!("Moved {name}", name = called),
        };
        let meta = match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Meta(meta)) => Some(meta),
            _ => None,
        };
        // ⚠ A tree its document writes back as no body could never be saved: its change is refused when it is asked for, not lost at Save.
        match meta.and_then(|meta| meta.headerless_sections()) {
            Some(Err(why)) => {
                return Err(tr!(
                    "This map's document is written back as no body, so no save could hold a change of it and none is made: {why}",
                    why = why
                ));
            }
            // ⚠ By the body the document writes now, not the one it was opened with: an earlier change of this screen is in it.
            Some(Ok(sections)) => {
                let written = or_io::gta6::map::open(&sections.virtual_section, &sections.physical);
                if let Ok(MapBody::Data(m)) = written {
                    held_at_its_place(picked, m.entities.get(place))?;
                }
            }
            None => {}
        }
        let tree = meta.and_then(|meta| meta.parsed.as_ref().map(|p| &p.instance));
        let tree =
            tree.ok_or_else(|| tr!("The scanned map's metadata did not read.").to_string())?;
        let (mut sets, position_only) =
            edit::placing(tree, place, &e, archetype.as_ref(), pose).map_err(refused_said)?;
        sets.retain(|set| set.entity.is_none() || members.contains(&set.member));
        self.set_map_entity(doc, &sets, label.clone())?;
        // Never folded into the next edit: each change of the World screen is a step of its own.
        if let Some(document) = self.document_mut(doc) {
            document.history.seal();
        }
        self.world_fit_is_asked(&path);
        self.workbench.maps.gta6.world_document = Some(path);
        if position_only {
            self.show_warning_toast(tr!(
                "The box or stream distance of entity {index}'s archetype is not known, so the map's extents were grown to hold its position only.",
                index = place
            ));
        }
        self.show_toast(label);
        self.world_follows_the_documents();
        Ok(())
    }

    /// Draw each map the World screen's session draws from a document as that document's tree places it now, once a frame: the map of the document last changed there, and each drawn before whose tree changed or whose document closed.
    pub fn world_follows_the_documents(&mut self) {
        if !self.world_is_of_documents() {
            return;
        }
        let Some(session) = self.world.session() else {
            return;
        };
        let Some(docs) = session.document_edits() else {
            return;
        };
        let laid = docs.laid_documents();
        let mut watched = laid.clone();
        let edited = self.workbench.maps.gta6.world_document.clone();
        if let Some(path) = edited.filter(|path| !laid.iter().any(|(drawn, _)| drawn == path)) {
            watched.push((path, 0));
        }
        let mut refused = Vec::new();
        for (path, drawn) in watched {
            let was_laid = laid.iter().any(|(drawn, _)| *drawn == path);
            // ⚠ The tree is borrowed from the documents and the session from the world: each through its own field.
            let meta = self.documents.iter().find_map(|d| match &d.payload {
                DocPayload::Meta(meta) if d.path.as_deref() == Some(path.as_path()) => {
                    Some((d.id, meta))
                }
                _ => None,
            });
            // A document never edited holds the body as the build has it.
            // ⚠ A revision counts from nought in each document: one closed and opened again reaches the revision drawn with another tree, so the document is named beside it.
            let tree = meta
                .filter(|(_, meta)| meta.revision() != 0)
                .and_then(|(id, meta)| {
                    let named = meta.revision().wrapping_add(id.raw() << 32);
                    Some((named, &meta.parsed.as_ref()?.instance))
                });
            // Drawn as its tree stands, or never drawn from a tree and holding none now: nothing to say.
            let stands = tree.is_some_and(|(revision, _)| was_laid && revision == drawn);
            if stands || (tree.is_none() && !was_laid) {
                continue;
            }
            let Some(docs) = self
                .world
                .session
                .as_deref_mut()
                .and_then(|session| session.document_edits_mut())
            else {
                return;
            };
            let written = || {
                let (_, meta) = meta?;
                let sections = meta.headerless_sections()?.ok()?;
                Some((sections.virtual_section, sections.physical))
            };
            let tree = tree.map(|(revision, tree)| LaidTree {
                revision,
                tree,
                sections: &written,
            });
            if let Err(why) = docs.lay_document(&path, tree) {
                refused.push(why);
            }
        }
        for why in refused {
            self.show_warning_toast(why);
        }
    }
}
