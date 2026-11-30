//! Creating and deleting world data, as the set operations they are.
//!
//! ⚠ A map name names a set of files and a manifest names the map, so each
//! half of a create or delete can be individually valid and collectively
//! wrong — which [`crate::write::refuse_if_broken`], handed one document,
//! cannot see. [`Plan::check`] answers what the resulting [`MapGroup`] and
//! manifests would be wrong about, before anything is written.
//!
//! ⚠ It plans; it does not write. Authoring a `.ymap` from nothing needs a
//! layout `or_io::meta::binary::synth` derives from the gitignored schema
//! snapshot; without one, clone a donor and edit it, as
//! `openrage-cli meta from-xml --like` does.

use std::collections::{BTreeMap, BTreeSet};

use crate::group::MapGroup;
use crate::manifest::StatedDependencies;

/// One intended change to a set of world files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Add a map, with the parent it will name and the types it will need.
    CreateMap {
        name: u32,
        parent: u32,
        types: BTreeSet<u32>,
    },
    /// Remove a map and every file that declares its name.
    DeleteMap { name: u32 },
    /// Remove one entity from a map.
    DeleteEntity { map: u32, entity: u32 },
}

/// Something the set would be wrong about after the plan ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanProblem {
    /// A created map no manifest would mention.
    CreatedMapUnstated { map: u32 },
    /// A created map needing type files no manifest states for it.
    CreatedMapNeedsUnstatedTypes { map: u32, types: Vec<u32> },
    /// A created map naming a parent the group does not hold.
    CreatedMapParentAbsent { map: u32, parent: u32 },
    /// A created map whose name a map already in the group holds.
    CreatedMapNameTaken { map: u32 },
    /// A deleted map a manifest would still state.
    DeletedMapStillStated { map: u32 },
    /// A deleted map other maps would still name as their LOD parent.
    DeletedMapStillAParent { map: u32, orphans: Vec<u32> },
    /// A deleted entity that other entities name as their LOD parent.
    DeletedEntityIsALodParent {
        map: u32,
        entity: u32,
        children: u32,
    },
    /// Deleting an entity would move every index above it.
    ///
    /// ⚠ An entity's position in `entities` is its identity: removing element
    /// `i` makes every index above it — LOD links in this map and in child
    /// maps, a room's `attachedObjects`, an entity set's `locations` — name
    /// its neighbour, while the edited file still validates on its own.
    DeletedEntityMovesIndices {
        map: u32,
        entity: u32,
        local: u64,
        cross_file: u64,
    },
}

impl std::fmt::Display for PlanProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanProblem::CreatedMapUnstated { map } => write!(
                f,
                "new map {map:#010X} is in no manifest, so the game would not load it"
            ),
            PlanProblem::CreatedMapNeedsUnstatedTypes { map, types } => write!(
                f,
                "new map {map:#010X} needs {} type file(s) no manifest states for it: {}",
                types.len(),
                types
                    .iter()
                    .map(|t| format!("{t:#010X}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            PlanProblem::CreatedMapParentAbsent { map, parent } => write!(
                f,
                "new map {map:#010X} names parent {parent:#010X}, which is not in the set"
            ),
            PlanProblem::CreatedMapNameTaken { map } => write!(
                f,
                "new map {map:#010X} takes a name the set already uses; a name is a map, not a file"
            ),
            PlanProblem::DeletedMapStillStated { map } => write!(
                f,
                "deleted map {map:#010X} is still stated by a manifest"
            ),
            PlanProblem::DeletedMapStillAParent { map, orphans } => write!(
                f,
                "deleted map {map:#010X} is the LOD parent of {} map(s) that would be orphaned",
                orphans.len()
            ),
            PlanProblem::DeletedEntityIsALodParent {
                map,
                entity,
                children,
            } => write!(
                f,
                "deleting entity {entity} of map {map:#010X} would orphan {children} child entity(ies)"
            ),
            PlanProblem::DeletedEntityMovesIndices {
                map,
                entity,
                local,
                cross_file,
            } => write!(
                f,
                "deleting entity {entity} of map {map:#010X} moves {local} local and \
                 {cross_file} cross-file index(es); every one would name its neighbour"
            ),
        }
    }
}

/// A set of intended edits, checked together.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    edits: Vec<Edit>,
}

impl Plan {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, edit: Edit) -> Self {
        self.edits.push(edit);
        self
    }

    pub fn push(&mut self, edit: Edit) {
        self.edits.push(edit);
    }

    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// What would be wrong about the set once this plan had run.
    ///
    /// ⚠ Judged against the plan's outcome, not the current state: `stated`
    /// is the manifests as they will be once the plan has run, so a map
    /// created and stated in the same change is accepted.
    pub fn check(&self, group: &MapGroup, stated: &StatedDependencies) -> Vec<PlanProblem> {
        let mut problems = Vec::new();

        let deleted: BTreeSet<u32> = self
            .edits
            .iter()
            .filter_map(|e| match e {
                Edit::DeleteMap { name } => Some(*name),
                _ => None,
            })
            .collect();
        let created: BTreeMap<u32, (&u32, &BTreeSet<u32>)> = self
            .edits
            .iter()
            .filter_map(|e| match e {
                Edit::CreateMap {
                    name,
                    parent,
                    types,
                } => Some((*name, (parent, types))),
                _ => None,
            })
            .collect();

        for (&name, (parent, types)) in &created {
            if group.contains(name) && !deleted.contains(&name) {
                problems.push(PlanProblem::CreatedMapNameTaken { map: name });
            }
            if **parent != 0
                && !created.contains_key(*parent)
                && (!group.contains(**parent) || deleted.contains(*parent))
            {
                problems.push(PlanProblem::CreatedMapParentAbsent {
                    map: name,
                    parent: **parent,
                });
            }
            match stated.of(name) {
                None => problems.push(PlanProblem::CreatedMapUnstated { map: name }),
                Some(have) => {
                    let missing: Vec<u32> = types.difference(have).copied().collect();
                    if !missing.is_empty() {
                        problems.push(PlanProblem::CreatedMapNeedsUnstatedTypes {
                            map: name,
                            types: missing,
                        });
                    }
                }
            }
        }

        for &name in &deleted {
            if stated.is_stated(name) {
                problems.push(PlanProblem::DeletedMapStillStated { map: name });
            }
            let orphans: Vec<u32> = group
                .children_of(name)
                .filter(|child| !deleted.contains(child))
                .collect();
            if !orphans.is_empty() {
                problems.push(PlanProblem::DeletedMapStillAParent { map: name, orphans });
            }
        }

        for edit in &self.edits {
            let Edit::DeleteEntity { map, entity } = edit else {
                continue;
            };
            if deleted.contains(map) {
                continue;
            }
            let children = group.children_naming(*map, *entity);
            if children > 0 {
                problems.push(PlanProblem::DeletedEntityIsALodParent {
                    map: *map,
                    entity: *entity,
                    children,
                });
            }
            let (local, cross_file) = group.indices_above(*map, *entity);
            if local + cross_file > 0 {
                problems.push(PlanProblem::DeletedEntityMovesIndices {
                    map: *map,
                    entity: *entity,
                    local,
                    cross_file,
                });
            }
        }

        problems
    }
}
