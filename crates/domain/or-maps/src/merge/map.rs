//! The merge of the entities of a map: what each side did to each entity of the base, the entities added, and the merged map laid
//! out with its links, its counts and its guids.

use super::entity::*;
use super::*;

/// One side of a merge of maps: its root, and what the comparison with the base says of it.
struct View<'a> {
    side: Side,
    base: &'a CMapData,
    root: &'a CMapData,
    changes: &'a MapChanges,
    /// For each entity of the base, the entity of this side it is.
    now_of: &'a [Option<usize>],
    /// For each entity of this side, the entity of the base it is.
    base_of: HashMap<usize, usize>,
    changed: HashMap<usize, &'a Kept>,
    deleted: BTreeSet<usize>,
    /// How many entities of this side name each of its entities as their parent.
    own: Vec<i64>,
}

/// What a side did to an entity of the base that no group holds.
enum Class<'a> {
    Same,
    Changed(&'a Kept),
    Deleted,
}

impl<'a> View<'a> {
    fn new(
        side: Side,
        base: &'a CMapData,
        root: &'a CMapData,
        changes: &'a MapChanges,
        now_of: &'a [Option<usize>],
    ) -> Self {
        let base_of = (now_of.iter().enumerate())
            .filter_map(|(was, now)| Some(((*now)?, was)))
            .collect();
        Self {
            side,
            base,
            root,
            changes,
            now_of,
            base_of,
            changed: (changes.changed.iter())
                .map(|k| (k.base.index, k))
                .collect(),
            deleted: changes.deleted.iter().map(|e| e.index).collect(),
            own: own_children(&root.entities),
        }
    }

    fn class(&self, base: usize) -> Class<'a> {
        match self.changed.get(&base) {
            Some(kept) if self.only_orphaned(kept) => Class::Same,
            Some(kept) => Class::Changed(kept),
            None if self.deleted.contains(&base) => Class::Deleted,
            None => Class::Same,
        }
    }

    /// Whether the entity names no parent on this side because this side deleted the parent it names in the base.
    ///
    /// ⚠ The removal took the link, and the side changed nothing of the entity by it: read as a change, it would leave the entity
    /// without a parent where a conflict keeps the parent, and make a conflict of a child the other side deleted.
    fn orphaned(&self, kept: &Kept) -> bool {
        matches!(link_of(self.entity(kept.now.index)), Link::None)
            && matches!(
                link_of(&self.base.entities[kept.base.index]),
                Link::Own(parent) if self.deleted.contains(&parent)
            )
    }

    /// Whether this side changed the parent `kept` names, by more than deleting it.
    fn changed_parent(&self, kept: &Kept) -> bool {
        changed_parent(kept) && !self.orphaned(kept)
    }

    /// Whether losing a parent this side deleted is all `kept` says this side changed.
    fn only_orphaned(&self, kept: &Kept) -> bool {
        self.orphaned(kept)
            && (kept.changes.iter()).all(|change| matches!(change, EntityChange::Parent { .. }))
    }

    /// The names of what this side changed of `kept`.
    fn labels(&self, kept: &Kept) -> Vec<String> {
        let mut said = labels(kept);
        if self.orphaned(kept) {
            said.retain(|member| member != PARENT);
        }
        said
    }

    fn entity(&self, index: usize) -> &'a CEntityDefAny {
        &self.root.entities[index]
    }

    fn named(&self, index: usize) -> Ref {
        entity_of(index, self.entity(index))
    }

    /// The children an entity of this side counts that its own file does not hold: what a child map adds.
    fn excess(&self, index: usize) -> i64 {
        i64::from(self.entity(index).num_children) - self.own[index]
    }
}

/// What the merged map holds at the place of an entity of the base.
enum Slot {
    /// The record of the base.
    Base,
    /// The record of an entity of a side, whole.
    Whole(Side, usize),
    /// A record merged member by member.
    Merged(Box<CEntityDefAny>),
    Gone,
}

/// Whose link and count of children an entity both hold takes.
#[derive(Clone, Copy)]
enum Links {
    /// What the comparison of each side says of them.
    Sides,
    /// Those of one entity of one side, whatever the other states.
    Only(Side, usize),
}

/// The merge state of one entity of the base.
struct BaseSlot {
    /// What the merged map holds at this place.
    held: Slot,
    /// Whose link and count of children this entity takes.
    links: Links,
    /// Whether an ambiguous-twin group already decided this place.
    decided: bool,
    /// The side taken for the twins of a group at this place, if any.
    twins_from: Option<Side>,
    /// Whether the entity of that side at this place is one of its twins, which stands there by the order of its file alone.
    by_order: bool,
}

impl BaseSlot {
    fn new() -> Self {
        Self {
            held: Slot::Base,
            links: Links::Sides,
            decided: false,
            twins_from: None,
            by_order: false,
        }
    }
}

/// What a side holds in the place of an ambiguous-twin group.
struct TwinGroup {
    in_group: Vec<usize>,
    found: Vec<(usize, usize)>,
    twins: Vec<usize>,
}

/// An entity a side added, which follows the entities of the base in the merged map.
struct Appended {
    side: Side,
    index: usize,
    /// The entity of the other side that it is too, where both added it and state the same.
    also: Option<usize>,
    guid: u32,
    /// Whether a conflict put it here, which then says so in its place.
    decided: bool,
    /// Whether it is a twin of the side taken for its group, more than the base holds of them.
    twin: bool,
}

/// The parent an entity of the merged map names, before the deletions renumber it.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// No parent, with the number below zero that says so.
    None(i32),
    /// An entity of the parent map, which this file does not renumber.
    ParentMap(i32),
    /// An entity of the merged map, by its place before the deletions.
    Own(usize),
    /// An entity the merged map does not hold, as the side that named it indexes it: the other side deleted it.
    Lost(Side, usize),
}

impl Target {
    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::None(_) | Self::Lost(..), Self::None(_) | Self::Lost(..)) => true,
            (Self::ParentMap(a), Self::ParentMap(b)) => a == b,
            (Self::Own(a), Self::Own(b)) => a == b,
            _ => false,
        }
    }
}

/// The resolved LOD parent and external child count of one place before the deletions.
struct PlaceLink {
    target: Option<Target>,
    /// The side this link is from, none for a link of the base.
    from: Option<Side>,
    /// The children this entity counts that the merged map does not hold.
    excess: i64,
}

/// A change of an entity that the report lists, while the place it has in the merged map is not known yet.
struct Draft {
    applied: Applied,
    /// Its place before the deletions.
    slot: Option<usize>,
}

/// The lowest and the highest corner of two boxes together; a box whose corners are all zero states none.
fn union_of(a: ([f32; 3], [f32; 3]), b: ([f32; 3], [f32; 3])) -> ([f32; 3], [f32; 3]) {
    let none = |(min, max): &([f32; 3], [f32; 3])| min.iter().chain(max).all(|n| *n == 0.0);
    match (none(&a), none(&b)) {
        (true, _) => b,
        (_, true) => a,
        _ => (
            std::array::from_fn(|i| a.0[i].min(b.0[i])),
            std::array::from_fn(|i| a.1[i].max(b.1[i])),
        ),
    }
}

/// A guid none of `stated` is, by the rule a new entity of a map takes one, which `stated` then holds.
fn free_guid(stated: &mut BTreeSet<u32>) -> Option<u32> {
    let free = or_world_gta5::create::free_guid_among(stated)?;
    stated.insert(free);
    Some(free)
}

/// What the merged map holds once every conflict is answered, each entity at its place before the deletions.
struct Laid<'a> {
    base: &'a CMapData,
    sides: [&'a CMapData; 2],
    slots: &'a [BaseSlot],
    appended: &'a [Appended],
    links: &'a [PlaceLink],
}

impl Laid<'_> {
    /// The record at a place, none where the entity of the base is gone.
    fn held(&self, place: usize) -> Option<&CEntityDefAny> {
        match self.slots.get(place).map(|slot| &slot.held) {
            Some(Slot::Base) => Some(&self.base.entities[place]),
            Some(Slot::Whole(side, now)) => Some(&self.sides[*side as usize].entities[*now]),
            Some(Slot::Merged(record)) => Some(record),
            Some(Slot::Gone) => None,
            None => {
                let added = self.appended.get(place - self.slots.len())?;
                Some(&self.sides[added.side as usize].entities[added.index])
            }
        }
    }

    /// The record at a place with the link and the count of children it has there.
    fn linked(&self, children: &[i64], place: usize) -> Result<Option<CEntityDefAny>, Error> {
        let count = self.slots.len();
        let Some(held) = self.held(place) else {
            return Ok(None);
        };
        let mut entity = held.clone();
        if let Some(added) = self.appended.get(place.wrapping_sub(count)) {
            entity.guid = added.guid;
        }
        let in_parent_map = entity.flags & IN_PARENT_MAP != 0;
        entity.parent_index = match self.links[place].target {
            Some(Target::ParentMap(index)) if in_parent_map => index,
            Some(Target::None(index)) if !in_parent_map => index,
            Some(Target::Lost(..)) if !in_parent_map => -1,
            Some(Target::Own(parent)) if !in_parent_map => i32::try_from(parent).map_err(|_| {
                Error::Invalid(format!("entity {parent} is past what a LOD link can name"))
            })?,
            _ => {
                let named = match self.base.entities.get(place) {
                    Some(was) => format!(
                        "entity {place} of the base ({})",
                        entity_of(place, was).described()
                    ),
                    None => "an entity a side added".to_string(),
                };
                return Err(Error::Invalid(format!(
                    "{named} takes its flags from one side and its LOD parent from the other, and they do not agree on which map the parent is in"
                )));
            }
        };
        let counted = (self.links[place].excess + children[place]).clamp(0, i64::from(u32::MAX));
        entity.num_children = counted as u32;
        Ok(Some(entity))
    }

    /// The merged map, made of the base: what `other` changed of the records beside the entities and of what no typed member names, the members `file_members` name from their sides, then each entity added after the last, each record put in its place by the operation an edit puts one with, and the entities that are gone taken out in one pass, which renumbers the links after them.
    fn build(
        &self,
        other: Option<Side>,
        file_members: &[(&'static str, Side, Option<MergeSource>)],
    ) -> Result<CMapData, Error> {
        let count = self.slots.len();
        let root_of = |side: Option<Side>| match side {
            None => self.base,
            Some(side) => self.sides[side as usize],
        };
        let mut map = root_of(other).clone();
        map.entities = self.base.entities.clone();
        for member in [
            "name",
            "parent",
            "flags",
            "contentFlags",
            "physicsDictionaries",
        ] {
            let side = (file_members.iter())
                .find(|(taken, ..)| *taken == member)
                .map(|(_, side, _)| *side);
            let from = root_of(side);
            match member {
                "name" => map.name = from.name.clone(),
                "parent" => map.parent = from.parent.clone(),
                "flags" => map.flags = from.flags,
                "contentFlags" => map.content_flags = from.content_flags,
                _ => map.physics_dictionaries = from.physics_dictionaries.clone(),
            }
        }
        let source = String::new();
        let done = |map: &mut CMapData, operation: Operation| {
            apply_to_map(map, &operation).map_err(|why| {
                Error::Invalid(format!("{} could not be done: {why}", operation.name()))
            })
        };
        let record_of = |entity: &CEntityDefAny| {
            Record::entity(entity).map_err(|why| Error::Invalid(format!("an entity: {why}")))
        };

        // How many entities name each place as their parent, before the deletions: an entity that goes still names its parent of
        // the base, and the removal takes it off that parent's count.
        let mut children = vec![0i64; count + self.appended.len()];
        for (place, link) in self.links.iter().enumerate() {
            let parent = match link.target {
                Some(Target::Own(parent)) => Some(parent),
                Some(_) => None,
                None => match link_of(&self.base.entities[place]) {
                    Link::Own(parent) => Some(parent),
                    _ => None,
                },
            };
            if let Some(parent) = parent {
                children[parent] += 1;
            }
        }
        // Each entity added goes after the last, where no link is renumbered, as the record its own file carries it as; the
        // links are stated below, once every place holds its entity.
        for place in count..count + self.appended.len() {
            let Some(record) = self.linked(&children, place)? else {
                continue;
            };
            let carried = record_of(&record)?.to_entity();
            map.entities
                .push(carried.map_err(|why| Error::Invalid(format!("an entity: {why}")))?);
        }
        for place in 0..count {
            let Some(record) = self.linked(&children, place)? else {
                continue;
            };
            // ⚠ By what a link is made of and not by `==` of the records, under which a zero that changed its sign is unchanged.
            let untouched = matches!(self.slots[place].held, Slot::Base) && {
                let was = &self.base.entities[place];
                record.parent_index == was.parent_index && record.num_children == was.num_children
            };
            if !untouched {
                let operation = Operation::ReplaceEntity {
                    source: source.clone(),
                    expects: None,
                    entity: place,
                    record: record_of(&record)?,
                    extents: None,
                };
                done(&mut map, operation)?;
            }
        }
        // ⚠ In one operation, and not one removal each: a removal walks the whole map. It refuses where a container LOD names
        // an entity that would move or go, as an edit does.
        let gone: Vec<usize> = (0..count)
            .filter(|&index| matches!(self.slots[index].held, Slot::Gone))
            .collect();
        if !gone.is_empty() {
            let operation = Operation::RemoveEntities {
                source: source.clone(),
                expects: None,
                entities: gone,
                extents: None,
            };
            done(&mut map, operation)?;
        }
        let boxes = |map: &CMapData| {
            let e = Extents::of(map);
            (
                (e.entities_extents_min, e.entities_extents_max),
                (e.streaming_extents_min, e.streaming_extents_max),
            )
        };
        let (a, b) = (boxes(self.sides[0]), boxes(self.sides[1]));
        let (entities, streaming) = (union_of(a.0, b.0), union_of(a.1, b.1));
        let extents = Extents {
            entities_extents_min: entities.0,
            entities_extents_max: entities.1,
            streaming_extents_min: streaming.0,
            streaming_extents_max: streaming.1,
        };
        done(
            &mut map,
            Operation::SetExtents {
                source: source.clone(),
                expects: None,
                extents,
            },
        )?;
        done(
            &mut map,
            Operation::GrowExtents {
                source,
                expects: None,
            },
        )?;
        Ok(map)
    }
}

/// The state of a three-way map merge across its sequential phases.
struct MapMerge<'a, 'p> {
    base: &'a CMapData,
    views: [View<'a>; 2],
    asked: Asked<'p>,
    notes: Vec<String>,
    file_members: Vec<(&'static str, Side, Option<MergeSource>)>,
    rest: String,
    other: Option<(Side, Option<MergeSource>)>,
    slots: Vec<BaseSlot>,
    drafts: Vec<Draft>,
    /// The entities merged member by member, each with the members no conflict decided: its links join them before it is listed.
    merged_by_member: Vec<(usize, Vec<MemberBy>)>,
    /// The entity of a side that stands where an entity of the base stood, where a group of twins pairs them by their order alone.
    stands_at: [HashMap<usize, usize>; 2],
    appended: Vec<Appended>,
    /// An entity a side added that the merged map holds as the other side's: a double the policy decided.
    held_as: Vec<(Side, usize, usize)>,
    exact: Option<Side>,
    place_links: Vec<PlaceLink>,
    /// How many links into the parent map were taken as each side changed them.
    renumbered: [usize; 2],
}

impl<'a, 'p> MapMerge<'a, 'p> {
    fn new(
        base: &'a CMapData,
        views: [View<'a>; 2],
        policy: &'p mut dyn FnMut(&Conflict) -> ConflictPolicy,
    ) -> Self {
        let count = base.entities.len();
        Self {
            base,
            views,
            asked: Asked {
                policy,
                conflicts: Vec::new(),
                stopped: false,
            },
            notes: Vec::new(),
            file_members: Vec::new(),
            rest: String::new(),
            other: None,
            slots: (0..count).map(|_| BaseSlot::new()).collect(),
            drafts: Vec::new(),
            merged_by_member: Vec::new(),
            stands_at: [HashMap::new(), HashMap::new()],
            appended: Vec::new(),
            held_as: Vec::new(),
            exact: None,
            place_links: Vec::new(),
            renumbered: [0; 2],
        }
    }

    fn view(&self, side: Side) -> &View<'a> {
        &self.views[side as usize]
    }

    fn in_base(&self, index: usize) -> Ref {
        entity_of(index, &self.base.entities[index])
    }

    fn run(mut self) -> Result<Merge<CMapData>, Error> {
        self.validate_base()?;
        self.merge_file_level();
        self.resolve_ambiguous_twins();
        self.merge_matched_entities();
        self.merge_added_entities();
        self.assign_appended_guids()?;
        self.reconcile_lod_links()?;
        self.assemble_output()
    }

    fn validate_base(&self) -> Result<(), Error> {
        let count = self.base.entities.len();
        // ⚠ A link of the base past its entities would name an entity a side added, once the merged map holds more.
        for (index, entity) in self.base.entities.iter().enumerate() {
            if let Link::Own(parent) = link_of(entity) {
                if parent >= count {
                    return Err(Error::Input {
                        which: "the base",
                        why: format!(
                            "entity {index} names LOD parent {parent}, past the {count} entities it holds"
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    fn merge_file_level(&mut self) {
        // What the file states of itself.
        self.file_members = merge_file_members(
            &[
                "name",
                "parent",
                "flags",
                "contentFlags",
                "physicsDictionaries",
            ],
            &self.views[0].changes.root,
            &self.views[1].changes.root,
            &mut self.asked,
        );
        // ⚠ The records a map types beside its entities are not merged inside: they go with what no typed member names, whole and
        // together from one side, and are named by the members that hold them.
        let mut rest: Vec<&str> = (crate::changes::RECORDS.into_iter())
            .filter(|member| {
                self.views
                    .iter()
                    .any(|v| v.changes.records.contains(member))
            })
            .collect();
        if self.views[0].changes.other || self.views[1].changes.other || rest.is_empty() {
            rest.push(OTHER);
        }
        self.rest = rest.join(", ");
        let (ours, theirs) = (self.views[0].root, self.views[1].root);
        self.other = other_from(
            &self.rest,
            self.views[0].changes.rest_differs(),
            self.views[1].changes.rest_differs(),
            || !map_changes(ours, theirs).rest_differs(),
            &mut self.asked,
        );
    }

    /// What a side holds in the place of an ambiguous group: the entities of its group, and the ones it was found to hold of the rest.
    fn twin_group_held(
        &self,
        side: Side,
        of_side: &[Option<&crate::changes::Ambiguous>; 2],
        of_base: &BTreeSet<usize>,
    ) -> TwinGroup {
        let group = of_side[side as usize];
        let in_group: Vec<usize> =
            group.map_or(Vec::new(), |g| g.base.iter().map(|e| e.index).collect());
        let twins: Vec<usize> =
            group.map_or(Vec::new(), |g| g.now.iter().map(|e| e.index).collect());
        let found: Vec<(usize, usize)> = (of_base.iter())
            .filter(|index| !in_group.contains(index))
            .filter_map(|&index| Some((index, self.view(side).now_of[index]?)))
            .collect();
        TwinGroup {
            in_group,
            found,
            twins,
        }
    }

    fn twin_names(
        &self,
        side: Side,
        of_side: &[Option<&crate::changes::Ambiguous>; 2],
        of_base: &BTreeSet<usize>,
    ) -> Vec<Ref> {
        let group = self.twin_group_held(side, of_side, of_base);
        let mut all: Vec<usize> = group
            .found
            .iter()
            .map(|(_, now)| *now)
            .chain(group.twins)
            .collect();
        all.sort_unstable();
        all.into_iter().map(|i| self.view(side).named(i)).collect()
    }

    fn resolve_ambiguous_twins(&mut self) {
        // The twins: every group of one archetype that either comparison could not tell apart is one conflict.
        let mut groups: BTreeMap<u32, [Option<&'a crate::changes::Ambiguous>; 2]> = BTreeMap::new();
        for view in &self.views {
            let changes: &'a MapChanges = view.changes;
            for group in &changes.ambiguous {
                groups.entry(group.archetype.hash).or_default()[view.side as usize] = Some(group);
            }
        }
        for of_side in groups.into_values() {
            let of_base: BTreeSet<usize> = (of_side.iter().flatten())
                .flat_map(|group| group.base.iter().map(|e| e.index))
                .collect();
            let base_refs = of_base.iter().map(|&i| self.in_base(i)).collect();
            let ours_refs = self.twin_names(Side::Ours, &of_side, &of_base);
            let theirs_refs = self.twin_names(Side::Theirs, &of_side, &of_base);
            let taken = self
                .asked
                .ask(Disagreement::Ambiguous, base_refs, ours_refs, theirs_refs);
            for &index in &of_base {
                let slot = &mut self.slots[index];
                slot.decided = true;
                slot.held = Slot::Gone;
                slot.twins_from = Some(taken);
            }
            let kept = self.twin_group_held(taken, &of_side, &of_base);
            for (index, now) in kept.found {
                let slot = &mut self.slots[index];
                slot.held = Slot::Whole(taken, now);
                slot.links = Links::Only(taken, now);
            }
            // ⚠ Which twin is which is not known: the twins of the side taken stand in the places of the base's in the order of
            // their files, so that no entity after them changes its index, and no member of one is merged with another's.
            for (at, &now) in kept.twins.iter().enumerate() {
                match kept.in_group.get(at) {
                    Some(&index) => {
                        let slot = &mut self.slots[index];
                        slot.held = Slot::Whole(taken, now);
                        slot.links = Links::Only(taken, now);
                        slot.by_order = true;
                    }
                    None => {
                        let guid = self.view(taken).entity(now).guid;
                        self.appended.push(Appended {
                            side: taken,
                            index: now,
                            also: None,
                            guid,
                            decided: true,
                            twin: true,
                        });
                    }
                }
            }
            let other = self.twin_group_held(taken.other(), &of_side, &of_base);
            for (&index, &now) in other.in_group.iter().zip(&other.twins) {
                self.stands_at[taken.other() as usize].insert(now, index);
            }
        }
    }

    fn draft_whole(&self, index: usize, kept: &Kept, by: MergeSource) -> Draft {
        Draft {
            applied: Applied {
                did: MergeAction::Changed,
                by,
                base: Some(self.in_base(index)),
                ours: (self.views[0].now_of[index]).map(|i| self.views[0].named(i)),
                theirs: (self.views[1].now_of[index]).map(|i| self.views[1].named(i)),
                merged: None,
                members: (self.views[usize::from(by == MergeSource::Theirs)]
                    .labels(kept)
                    .into_iter())
                .map(|member| MemberBy { member, by })
                .collect(),
                guid: None,
            },
            slot: Some(index),
        }
    }

    fn draft_deleted(&self, index: usize, by: MergeSource) -> Draft {
        Draft {
            applied: Applied {
                did: MergeAction::Deleted,
                by,
                base: Some(self.in_base(index)),
                ours: (self.views[0].now_of[index]).map(|i| self.views[0].named(i)),
                theirs: (self.views[1].now_of[index]).map(|i| self.views[1].named(i)),
                merged: None,
                members: Vec::new(),
                guid: None,
            },
            slot: None,
        }
    }

    fn resolve_changed_and_deleted(&mut self, index: usize, changer: Side, kept: &Kept) {
        let named = vec![self.view(changer).named(kept.now.index)];
        let (of_ours, of_theirs) = match changer {
            Side::Ours => (named, Vec::new()),
            Side::Theirs => (Vec::new(), named),
        };
        let what = Disagreement::ChangedAndDeleted {
            deleted_by: changer.other(),
            changed: self.view(changer).labels(kept),
        };
        let base_refs = vec![self.in_base(index)];
        let taken = self.asked.ask(what, base_refs, of_ours, of_theirs);
        let slot = &mut self.slots[index];
        if taken == changer {
            slot.held = Slot::Whole(changer, kept.now.index);
            slot.links = Links::Only(changer, kept.now.index);
        } else {
            slot.held = Slot::Gone;
        }
    }

    fn merge_both_changed(&mut self, index: usize, of_ours: &Kept, of_theirs: &Kept) {
        let base = self.base;
        let (a, b) = (
            self.views[0].entity(of_ours.now.index),
            self.views[1].entity(of_theirs.now.index),
        );
        let was = &base.entities[index];
        let by_member = member_wise(of_ours)
            && member_wise(of_theirs)
            && is_interior(a) == is_interior(was)
            && is_interior(b) == is_interior(was);
        if by_member {
            let (views, asked) = (&self.views, &mut self.asked);
            let mut ask = |what: Disagreement| {
                asked.ask(
                    what,
                    vec![entity_of(index, &base.entities[index])],
                    vec![views[0].named(of_ours.now.index)],
                    vec![views[1].named(of_theirs.now.index)],
                )
            };
            let (record, members) = merge_record(was, (a, of_ours), (b, of_theirs), &mut ask);
            self.slots[index].held = Slot::Merged(Box::new(record));
            self.merged_by_member.push((index, members));
        } else if same_record(a, b) {
            self.slots[index].held = Slot::Whole(Side::Ours, of_ours.now.index);
            let draft = self.draft_whole(index, of_ours, MergeSource::Both);
            self.drafts.push(draft);
        } else {
            let what = Disagreement::Record {
                ours: self.views[0].labels(of_ours),
                theirs: self.views[1].labels(of_theirs),
            };
            let base_refs = vec![self.in_base(index)];
            let ours_refs = vec![self.views[0].named(of_ours.now.index)];
            let theirs_refs = vec![self.views[1].named(of_theirs.now.index)];
            let taken = self.asked.ask(what, base_refs, ours_refs, theirs_refs);
            let now = match taken {
                Side::Ours => of_ours.now.index,
                Side::Theirs => of_theirs.now.index,
            };
            let slot = &mut self.slots[index];
            slot.held = Slot::Whole(taken, now);
            slot.links = Links::Only(taken, now);
        }
    }

    fn merge_matched_entities(&mut self) {
        // The entities both comparisons found.
        for index in 0..self.base.entities.len() {
            if self.slots[index].decided {
                continue;
            }
            match (self.views[0].class(index), self.views[1].class(index)) {
                (Class::Same, Class::Same) => {}
                (Class::Changed(kept), Class::Same) => {
                    self.slots[index].held = Slot::Whole(Side::Ours, kept.now.index);
                    let draft = self.draft_whole(index, kept, MergeSource::Ours);
                    self.drafts.push(draft);
                }
                (Class::Same, Class::Changed(kept)) => {
                    self.slots[index].held = Slot::Whole(Side::Theirs, kept.now.index);
                    let draft = self.draft_whole(index, kept, MergeSource::Theirs);
                    self.drafts.push(draft);
                }
                (Class::Deleted, Class::Same) => {
                    self.slots[index].held = Slot::Gone;
                    let draft = self.draft_deleted(index, MergeSource::Ours);
                    self.drafts.push(draft);
                }
                (Class::Same, Class::Deleted) => {
                    self.slots[index].held = Slot::Gone;
                    let draft = self.draft_deleted(index, MergeSource::Theirs);
                    self.drafts.push(draft);
                }
                (Class::Deleted, Class::Deleted) => {
                    self.slots[index].held = Slot::Gone;
                    let draft = self.draft_deleted(index, MergeSource::Both);
                    self.drafts.push(draft);
                }
                (Class::Changed(kept), Class::Deleted) => {
                    self.resolve_changed_and_deleted(index, Side::Ours, kept);
                }
                (Class::Deleted, Class::Changed(kept)) => {
                    self.resolve_changed_and_deleted(index, Side::Theirs, kept);
                }
                (Class::Changed(of_ours), Class::Changed(of_theirs)) => {
                    self.merge_both_changed(index, of_ours, of_theirs);
                }
            }
        }
    }

    fn stands_alone(&self, side: Side, index: usize) -> bool {
        let view = self.view(side);
        !matches!(link_of(view.entity(index)), Link::Own(_)) && view.own[index] == 0
    }

    fn new_appended(
        &self,
        side: Side,
        index: usize,
        also: Option<usize>,
        decided: bool,
    ) -> Appended {
        Appended {
            side,
            index,
            also,
            guid: self.view(side).entity(index).guid,
            decided,
            twin: false,
        }
    }

    fn double_differences(&self, of_ours: &[usize], of_theirs: &[usize]) -> Vec<String> {
        let mut differ: Vec<String> = Vec::new();
        let mut say = |member: &str| {
            if !differ.iter().any(|said| said == member) {
                differ.push(member.to_string());
            }
        };
        if of_ours.len() != of_theirs.len() {
            say("how many each side added there");
        }
        for (&i, &j) in of_ours.iter().zip(of_theirs) {
            let (a, b) = (self.views[0].entity(i), self.views[1].entity(j));
            parts_that_differ(a, b)
                .iter()
                .for_each(|member| say(member));
            // ⚠ A link is an index of its own file: two that name a parent or count a child never agree, whatever number each states.
            if a.parent_index != b.parent_index
                || [link_of(a), link_of(b)]
                    .iter()
                    .any(|l| matches!(l, Link::Own(_)))
            {
                say(PARENT);
            }
            if a.num_children != b.num_children
                || self.views[0].own[i] != 0
                || self.views[1].own[j] != 0
            {
                say(COUNT);
            }
        }
        differ
    }

    fn merge_added_entities(&mut self) {
        // The entities a side added: two of one archetype at one position are a likely double.
        let mut placed: BTreeMap<(u32, [u32; 3]), [Vec<usize>; 2]> = BTreeMap::new();
        for view in &self.views {
            for added in &view.changes.added {
                let entity = view.entity(added.index);
                let pose = pose_key(entity);
                let key = (entity.archetype_name.hash, [pose[0], pose[1], pose[2]]);
                placed.entry(key).or_default()[view.side as usize].push(added.index);
            }
        }
        for [of_ours, of_theirs] in placed.into_values() {
            if of_ours.is_empty() || of_theirs.is_empty() {
                for &i in &of_ours {
                    let added = self.new_appended(Side::Ours, i, None, false);
                    self.appended.push(added);
                }
                for &i in &of_theirs {
                    let added = self.new_appended(Side::Theirs, i, None, false);
                    self.appended.push(added);
                }
                continue;
            }
            // ⚠ Kept once only when the two state the same of every member, their links and their counts included, and stand alone
            // in their own files: a link is an index of one file, and nothing says the two name one parent.
            let agree = of_ours.len() == of_theirs.len()
                && of_ours.iter().zip(&of_theirs).all(|(&i, &j)| {
                    let (a, b) = (self.views[0].entity(i), self.views[1].entity(j));
                    same_record(a, b)
                        && a.parent_index == b.parent_index
                        && a.num_children == b.num_children
                        && self.stands_alone(Side::Ours, i)
                        && self.stands_alone(Side::Theirs, j)
                });
            if agree {
                for (&i, &j) in of_ours.iter().zip(&of_theirs) {
                    let added = self.new_appended(Side::Ours, i, Some(j), false);
                    self.appended.push(added);
                }
                continue;
            }
            let differ = self.double_differences(&of_ours, &of_theirs);
            let ours_refs = of_ours.iter().map(|&i| self.views[0].named(i)).collect();
            let theirs_refs = of_theirs.iter().map(|&i| self.views[1].named(i)).collect();
            let taken = self.asked.ask(
                Disagreement::Double { differ },
                Vec::new(),
                ours_refs,
                theirs_refs,
            );
            let (kept, left) = match taken {
                Side::Ours => (&of_ours, &of_theirs),
                Side::Theirs => (&of_theirs, &of_ours),
            };
            for &i in kept {
                let added = self.new_appended(taken, i, None, true);
                self.appended.push(added);
            }
            self.held_as.extend(
                (left.iter().zip(kept)).map(|(&gone, &stands)| (taken.other(), gone, stands)),
            );
        }
        // ⚠ The order must not depend on which side is called ours: two entities a side each added never share an archetype and a
        // position here, so what an entity states orders them, and only two of one side are left to the order of their file.
        let views = &self.views;
        self.appended.sort_by_cached_key(|added| {
            let entity = views[added.side as usize].entity(added.index);
            (
                entity.archetype_name.hash,
                pose_key(entity),
                entity.guid,
                entity.flags,
                entity.lod_dist.to_bits(),
                added.side as usize,
                added.index,
            )
        });
    }

    fn assign_appended_guids(&mut self) -> Result<(), Error> {
        // When one side states what the base states, the result is the other side as it is.
        self.exact = [Side::Ours, Side::Theirs].into_iter().find(|&side| {
            let untouched = self.view(side.other()).root == self.base;
            untouched && !self.asked.stopped && self.asked.all_took(side)
        });

        // A guid of its own for each entity added: free in the merged map, and in the base, whose deleted entities a comparison would
        // else find again in it.
        if self.exact.is_some() {
            return Ok(());
        }
        let mut held: BTreeSet<u32> = self.base.entities.iter().map(|e| e.guid).collect();
        held.extend(self.slots.iter().enumerate().filter_map(|(index, slot)| {
            Some(match &slot.held {
                Slot::Base => self.base.entities[index].guid,
                Slot::Whole(side, now) => self.view(*side).entity(*now).guid,
                Slot::Merged(record) => record.guid,
                Slot::Gone => return None,
            })
        }));
        let mut times: HashMap<u32, usize> = HashMap::new();
        for added in &self.appended {
            *times.entry(added.guid).or_default() += 1;
        }
        let mut stated = held.clone();
        stated.extend(self.views[0].root.entities.iter().map(|e| e.guid));
        stated.extend(self.views[1].root.entities.iter().map(|e| e.guid));
        for added in &mut self.appended {
            if held.contains(&added.guid) || times.get(&added.guid).is_some_and(|n| *n > 1) {
                added.guid = free_guid(&mut stated).ok_or_else(|| {
                    Error::Invalid("no guid is free for an entity that was added".to_string())
                })?;
            }
        }
        Ok(())
    }

    /// Where each entity of a side is in the merged map, before the deletions.
    fn build_place_map(&self) -> [HashMap<usize, usize>; 2] {
        let count = self.base.entities.len();
        let mut place_of: [HashMap<usize, usize>; 2] = [HashMap::new(), HashMap::new()];
        for view in &self.views {
            let places = &mut place_of[view.side as usize];
            for (index, now) in view.now_of.iter().enumerate() {
                if let (Some(now), false) = (now, matches!(self.slots[index].held, Slot::Gone)) {
                    places.insert(*now, index);
                }
            }
            for (now, index) in &self.stands_at[view.side as usize] {
                if !matches!(self.slots[*index].held, Slot::Gone) {
                    places.entry(*now).or_insert(*index);
                }
            }
        }
        for (index, slot) in self.slots.iter().enumerate() {
            if let Slot::Whole(side, now) = slot.held {
                place_of[side as usize].insert(now, index);
            }
        }
        for (at, added) in self.appended.iter().enumerate() {
            place_of[added.side as usize].insert(added.index, count + at);
            if let Some(also) = added.also {
                place_of[added.side.other() as usize].insert(also, count + at);
            }
        }
        for &(side, gone, stands) in &self.held_as {
            if let Some(&place) = place_of[side.other() as usize].get(&stands) {
                place_of[side as usize].insert(gone, place);
            }
        }
        place_of
    }

    fn target_of(
        &self,
        place_of: &[HashMap<usize, usize>; 2],
        side: Side,
        now: usize,
    ) -> Result<Target, Error> {
        let view = self.view(side);
        let entity = view.entity(now);
        Ok(match link_of(entity) {
            Link::None => Target::None(entity.parent_index),
            Link::ParentMap(index) => Target::ParentMap(index),
            Link::Own(parent) if parent >= view.root.entities.len() => {
                return Err(Error::Input {
                    which: side.word(),
                    why: format!(
                        "entity {now} names LOD parent {parent}, past the {} entities it holds",
                        view.root.entities.len()
                    ),
                });
            }
            Link::Own(parent) => match place_of[side as usize].get(&parent) {
                Some(&place) => Target::Own(place),
                None => Target::Lost(side, parent),
            },
        })
    }

    fn target_in_base(&self, index: usize) -> Target {
        let entity = &self.base.entities[index];
        match link_of(entity) {
            Link::None => Target::None(entity.parent_index),
            Link::ParentMap(parent) => Target::ParentMap(parent),
            // ⚠ Also when the parent is deleted: the removal takes the link with it, as it does in an edit.
            Link::Own(parent) => Target::Own(parent),
        }
    }

    /// An entity a side names that the merged map does not hold, as a sentence names it.
    fn lost_description(&self, side: Side, parent: usize) -> String {
        match self.view(side).base_of.get(&parent) {
            Some(&was) => format!(
                "entity {was} of the base ({}), which {}",
                self.in_base(was).described(),
                match self.view(side.other()).deleted.contains(&was) {
                    true => format!("{} deleted", side.other().word()),
                    false => "is not in the merged map".to_string(),
                }
            ),
            None => format!(
                "entity {parent} of its own file ({}), which is not in the merged map",
                self.view(side).named(parent).described()
            ),
        }
    }

    fn target_description(&self, target: Target) -> String {
        let count = self.base.entities.len();
        match target {
            Target::None(_) => "none".to_string(),
            Target::Lost(side, parent) => self.lost_description(side, parent),
            Target::ParentMap(index) => format!("entity {index} of the parent map"),
            Target::Own(place) if place < count => {
                format!(
                    "entity {place} of the base ({})",
                    self.in_base(place).described()
                )
            }
            Target::Own(place) => {
                let added = &self.appended[place - count];
                format!(
                    "entity {} that {} added ({})",
                    added.index,
                    added.side.word(),
                    self.view(added.side).named(added.index).described()
                )
            }
        }
    }

    /// The link of an entity of the base that neither side gave another parent.
    ///
    /// ⚠ A comparison calls a link that stays among twins the same link, so under twins a side was taken for, the link is the one
    /// that side states: its twins stand in the order of its own file, which may be another than the base's.
    fn unchanged_target(
        &self,
        place_of: &[HashMap<usize, usize>; 2],
        index: usize,
    ) -> Result<(Target, Option<Side>), Error> {
        if let Link::Own(parent) = link_of(&self.base.entities[index]) {
            let taken = self.slots.get(parent).and_then(|slot| slot.twins_from);
            if let Some((side, now)) = taken.and_then(|s| Some((s, self.view(s).now_of[index]?))) {
                return Ok((self.target_of(place_of, side, now)?, Some(side)));
            }
        }
        Ok((self.target_in_base(index), None))
    }

    fn kept_refs(&self, index: usize, kept: [Option<&Kept>; 2]) -> (Vec<Ref>, Vec<Ref>, Vec<Ref>) {
        (
            vec![self.in_base(index)],
            (kept[0].map(|k| self.views[0].named(k.now.index)))
                .into_iter()
                .collect(),
            (kept[1].map(|k| self.views[1].named(k.now.index)))
                .into_iter()
                .collect(),
        )
    }

    fn reconcile_side_links(
        &mut self,
        index: usize,
        place_of: &[HashMap<usize, usize>; 2],
        own_in_base: &[i64],
        link_members: &mut Vec<(usize, MemberBy)>,
    ) -> Result<PlaceLink, Error> {
        let kept = [
            self.views[0].changed.get(&index).copied(),
            self.views[1].changed.get(&index).copied(),
        ];
        let parent_of = |side: Side| -> Result<Option<Target>, Error> {
            match kept[side as usize].filter(|k| self.view(side).changed_parent(k)) {
                Some(k) => self.target_of(place_of, side, k.now.index).map(Some),
                None => Ok(None),
            }
        };
        let (a, b) = (parent_of(Side::Ours)?, parent_of(Side::Theirs)?);
        // ⚠ A link into the parent map is a place in another file, which a deletion there renumbers in every map under it:
        // two sides that both changed one agree in nothing by stating one number, since the merged parent map may be
        // numbered as neither side's is.
        let into_parent_map = matches!(
            (a, b),
            (Some(Target::ParentMap(_)), Some(Target::ParentMap(_)))
        );
        let from = three_way(
            a.is_some(),
            b.is_some(),
            || !into_parent_map && matches!((a, b), (Some(a), Some(b)) if a.same(b)),
            || {
                let (base_refs, ours_refs, theirs_refs) = self.kept_refs(index, kept);
                let said = (
                    a.map(|t| self.target_description(t)).unwrap_or_default(),
                    b.map(|t| self.target_description(t)).unwrap_or_default(),
                );
                let what = match into_parent_map {
                    true => Disagreement::ParentMapLink {
                        ours: said.0,
                        theirs: said.1,
                    },
                    false => Disagreement::Member {
                        member: PARENT.to_string(),
                        ours: said.0,
                        theirs: said.1,
                    },
                };
                self.asked.ask(what, base_refs, ours_refs, theirs_refs)
            },
        );
        let taken = from.map(|(side, _)| (side, [a, b][side as usize]));
        if let Some((side, Some(Target::ParentMap(_)))) = taken {
            self.renumbered[side as usize] += 1;
        }
        let (target, from_side) = match (from, a, b) {
            (Some((Side::Ours, _)), Some(a), _) => (a, Some(Side::Ours)),
            (Some((Side::Theirs, _)), _, Some(b)) => (b, Some(Side::Theirs)),
            _ => self.unchanged_target(place_of, index)?,
        };
        if let (Some((_, Some(by))), Slot::Merged(_)) = (from, &self.slots[index].held) {
            let member = PARENT.to_string();
            link_members.push((index, MemberBy { member, by }));
        }

        let count_excess = |side: Side| {
            kept[side as usize]
                .filter(|k| changed_count(k))
                .map(|k| self.view(side).excess(k.now.index))
        };
        let (a, b) = (count_excess(Side::Ours), count_excess(Side::Theirs));
        let from = three_way(
            a.is_some(),
            b.is_some(),
            || a == b,
            || {
                let (base_refs, ours_refs, theirs_refs) = self.kept_refs(index, kept);
                let count_of = |side: Side| {
                    kept[side as usize].map_or(String::new(), |k| {
                        self.view(side).entity(k.now.index).num_children.to_string()
                    })
                };
                let what = Disagreement::Member {
                    member: COUNT.to_string(),
                    ours: count_of(Side::Ours),
                    theirs: count_of(Side::Theirs),
                };
                self.asked.ask(what, base_refs, ours_refs, theirs_refs)
            },
        );
        let excess = match from {
            None => i64::from(self.base.entities[index].num_children) - own_in_base[index],
            Some((Side::Ours, _)) => a.unwrap_or(0),
            Some((Side::Theirs, _)) => b.unwrap_or(0),
        };
        if let (Some((_, Some(by))), Slot::Merged(_)) = (from, &self.slots[index].held) {
            let member = COUNT.to_string();
            link_members.push((index, MemberBy { member, by }));
        }
        Ok(PlaceLink {
            target: Some(target),
            from: from_side,
            excess,
        })
    }

    fn flush_merged_by_member(&mut self, link_members: Vec<(usize, MemberBy)>) {
        let mut merged_by_member = std::mem::take(&mut self.merged_by_member);
        let listed: HashMap<usize, usize> = (merged_by_member.iter().enumerate())
            .map(|(at, (index, _))| (*index, at))
            .collect();
        for (index, member) in link_members {
            if let Some(&at) = listed.get(&index) {
                merged_by_member[at].1.push(member);
            }
        }
        for (index, members) in merged_by_member {
            if members.is_empty() {
                continue;
            }
            let named = |side: Side| {
                (self.view(side).changed.get(&index))
                    .map(|kept| self.view(side).named(kept.now.index))
            };
            let draft = Draft {
                applied: Applied {
                    did: MergeAction::Changed,
                    by: MergeSource::Both,
                    base: Some(self.in_base(index)),
                    ours: named(Side::Ours),
                    theirs: named(Side::Theirs),
                    merged: None,
                    members,
                    guid: None,
                },
                slot: Some(index),
            };
            self.drafts.push(draft);
        }
        self.drafts.sort_by_key(|draft| match &draft.applied.base {
            Some(base) => (0, base.index()),
            None => (1, 0),
        });
    }

    fn reconcile_lod_links(&mut self) -> Result<(), Error> {
        let count = self.base.entities.len();
        let place_of = self.build_place_map();
        let own_in_base = own_children(&self.base.entities);
        self.place_links = Vec::with_capacity(count + self.appended.len());
        let mut link_members: Vec<(usize, MemberBy)> = Vec::new();
        for index in 0..count {
            if matches!(self.slots[index].held, Slot::Gone) {
                self.place_links.push(PlaceLink {
                    target: None,
                    from: None,
                    excess: 0,
                });
                continue;
            }
            let link = match self.slots[index].links {
                Links::Only(side, now) => {
                    let orphaned = self
                        .view(side)
                        .changed
                        .get(&index)
                        .is_some_and(|k| self.view(side).orphaned(k));
                    let (target, from) = match orphaned {
                        true => (self.target_in_base(index), None),
                        false => (self.target_of(&place_of, side, now)?, Some(side)),
                    };
                    PlaceLink {
                        target: Some(target),
                        from,
                        excess: self.view(side).excess(now),
                    }
                }
                Links::Sides => {
                    self.reconcile_side_links(index, &place_of, &own_in_base, &mut link_members)?
                }
            };
            self.place_links.push(link);
        }
        for added in &self.appended {
            let target = self.target_of(&place_of, added.side, added.index)?;
            let excess = self.view(added.side).excess(added.index);
            self.place_links.push(PlaceLink {
                target: Some(target),
                from: Some(added.side),
                excess,
            });
        }
        self.flush_merged_by_member(link_members);
        Ok(())
    }

    /// The index an entity has in the merged map: its place less the deletions before it, or its index in the side that is the result.
    fn merged_index(&self, gone_before: &[usize], place: usize) -> Option<usize> {
        let count = self.base.entities.len();
        match self.exact {
            None => Some(place - gone_before[place.min(count)]),
            Some(side) if place < count => {
                self.view(side).now_of[place].or_else(|| match self.slots[place].held {
                    Slot::Whole(_, now) => Some(now),
                    _ => None,
                })
            }
            Some(_) => Some(self.appended[place - count].index),
        }
    }

    /// An entity of the merged map as a note names it.
    fn merged_ref(
        &self,
        map: &CMapData,
        gone_before: &[usize],
        place: usize,
    ) -> Option<(usize, String)> {
        let index = self.merged_index(gone_before, place)?;
        let entity = map.entities.get(index)?;
        let said = entity_of(index, entity).described();
        Some((index, format!("entity {index} of the merged map ({said})")))
    }

    /// The entity of a side that stands at a place.
    fn now_on(&self, side: Side, place: usize) -> Option<usize> {
        let count = self.base.entities.len();
        match self.appended.get(place.wrapping_sub(count)) {
            Some(added) if added.side == side => Some(added.index),
            Some(added) => added.also,
            None => match self.slots[place].links {
                Links::Only(only, now) if only == side => Some(now),
                _ => self.view(side).now_of[place],
            },
        }
    }

    fn collect_notes(&mut self, map: &CMapData, gone_before: &[usize]) {
        let count = self.base.entities.len();
        for place in 0..self.place_links.len() {
            let Some((_, named)) = self.merged_ref(map, gone_before, place) else {
                continue;
            };
            let target = self.place_links[place].target;
            let from = self.place_links[place].from;
            match target {
                Some(Target::Lost(side, parent)) => {
                    let lost = self.lost_description(side, parent);
                    self.notes.push(format!(
                        "{named} names no LOD parent: {} named {lost}",
                        side.word()
                    ));
                }
                // An entity whose parent a side deleted is no news where that side left it without one itself.
                Some(Target::Own(parent))
                    if matches!(
                        self.slots.get(parent).map(|slot| &slot.held),
                        Some(Slot::Gone)
                    ) && !(self.views.iter())
                        .any(|v| v.changed.get(&place).is_some_and(|k| v.orphaned(k))) =>
                {
                    let desc = self.in_base(parent).described();
                    self.notes.push(format!(
                        "{named} names no LOD parent: entity {parent} of the base ({desc}), which it named, is not in the merged map"
                    ));
                }
                // ⚠ A link from one side to a twin the other side was taken for: which twin is which is the question the
                // conflict asked, and the link follows the order of the files alone.
                Some(Target::Own(parent)) => {
                    let Some(from) = from else {
                        continue;
                    };
                    let twin_of = match self.appended.get(parent.wrapping_sub(count)) {
                        Some(added) => added.twin.then_some(added.side),
                        None => self.slots[parent]
                            .twins_from
                            .filter(|_| self.slots[parent].by_order),
                    };
                    let its_own = self
                        .now_on(from, place)
                        .and_then(|now| match link_of(self.view(from).entity(now)) {
                            Link::Own(parent) => Some(parent),
                            _ => None,
                        })
                        .is_some_and(|parent| self.stands_at[from as usize].contains_key(&parent));
                    let taken = match (twin_of, its_own) {
                        (Some(taken), _) if taken != from => taken,
                        (None, true) => from.other(),
                        _ => continue,
                    };
                    if let Some((_, parent_named)) = self.merged_ref(map, gone_before, parent) {
                        self.notes.push(format!(
                            "{named} names {parent_named} as its LOD parent by the order of the files alone: {} named a twin, the conflict of the twins took {}, and nothing says which twin of {} that one is",
                            from.word(),
                            taken.word(),
                            taken.word()
                        ));
                    }
                }
                _ => {}
            }
        }
        for side in [Side::Ours, Side::Theirs] {
            let links = self.renumbered[side as usize];
            if links > 0 {
                self.notes.push(format!(
                    "{links} link(s) into the parent map are as {} changed them: each names the right entity only where the merged parent map holds its entities in the order {}'s does, and this merge read no parent map",
                    side.word(),
                    side.word()
                ));
            }
        }
        // An entity a conflict kept is in no list of what was applied, so the guid it was given is said here.
        for (at, added) in self.appended.iter().enumerate() {
            let was = self.view(added.side).entity(added.index).guid;
            if let (true, true, Some((_, named))) = (
                added.decided,
                added.guid != was,
                self.merged_ref(map, gone_before, count + at),
            ) {
                self.notes.push(format!(
                    "{named} was given the guid {}: {} states {was} for it, which another entity of the merged map or of the base states",
                    added.guid,
                    added.side.word()
                ));
            }
        }
    }

    fn assemble_output(mut self) -> Result<Merge<CMapData>, Error> {
        let count = self.base.entities.len();
        let mut gone_before = vec![0usize; count + 1];
        for (index, slot) in self.slots.iter().enumerate() {
            gone_before[index + 1] =
                gone_before[index] + usize::from(matches!(slot.held, Slot::Gone));
        }
        for (at, added) in self.appended.iter().enumerate() {
            if added.decided {
                continue;
            }
            let (near, far) = (
                Some(self.view(added.side).named(added.index)),
                added.also.map(|i| self.view(added.side.other()).named(i)),
            );
            let (of_ours, of_theirs) = match added.side {
                Side::Ours => (near, far),
                Side::Theirs => (far, near),
            };
            self.drafts.push(Draft {
                applied: Applied {
                    did: MergeAction::Added,
                    by: match added.also {
                        Some(_) => MergeSource::Both,
                        None => added.side.into(),
                    },
                    base: None,
                    ours: of_ours,
                    theirs: of_theirs,
                    merged: None,
                    members: Vec::new(),
                    guid: Some(added.guid),
                },
                slot: Some(count + at),
            });
        }
        // A merge that stopped made no file for a change to have an index in.
        let stopped = self.asked.stopped;
        let applied: Vec<Applied> = (std::mem::take(&mut self.drafts).into_iter())
            .map(|draft| Applied {
                merged: (draft.slot.filter(|_| !stopped))
                    .and_then(|place| self.merged_index(&gone_before, place)),
                guid: draft.applied.guid.filter(|_| !stopped),
                ..draft.applied
            })
            .collect();

        let mut report = Report {
            ours: SourceChanges::Map(self.views[0].changes.clone()),
            theirs: SourceChanges::Map(self.views[1].changes.clone()),
            applied,
            file: file_said(&self.file_members, self.other, &self.rest),
            conflicts: std::mem::take(&mut self.asked.conflicts),
            merged: !stopped,
            not_compared: not_compared(true),
            notes: Vec::new(),
            findings: Vec::new(),
        };
        if stopped {
            return Ok(Merge {
                merged: None,
                report,
            });
        }

        let merged = match self.exact {
            Some(side) => {
                self.notes.push(format!(
                    "{} states what the base states, so the merged map is {} as it is",
                    side.other().word(),
                    side.word()
                ));
                self.view(side).root.clone()
            }
            None => {
                let laid = Laid {
                    base: self.base,
                    sides: [self.views[0].root, self.views[1].root],
                    slots: &self.slots,
                    appended: &self.appended,
                    links: &self.place_links,
                };
                let root = root_from(
                    self.other,
                    &self.rest,
                    self.base,
                    [self.views[0].root, self.views[1].root],
                )?;
                let map = laid.build(root.map(|(side, _)| side), &self.file_members)?;
                self.collect_notes(&map, &gone_before);
                map
            }
        };
        let bytes = merged
            .to_bytes()
            .map_err(|why| Error::Invalid(why.to_string()))?;
        report.findings = judged(&bytes, CMapData::EXTENSION).map_err(|refusal| {
            refused_of_itself([
                ("the base", self.base),
                ("ours", self.views[0].root),
                ("theirs", self.views[1].root),
            ])
            .unwrap_or(refusal)
        })?;
        report.notes = self.notes;
        Ok(Merge {
            merged: Some(merged),
            report,
        })
    }
}

/// The base, ours and theirs merged as one map, a conflict answered by `policy`; an error when the merged map would not be valid.
pub fn merge_maps(
    base: &CMapData,
    ours: &CMapData,
    theirs: &CMapData,
    policy: &mut dyn FnMut(&Conflict) -> ConflictPolicy,
) -> Result<Merge<CMapData>, Error> {
    let (changes_ours, now_ours) = map_changes_paired(base, ours);
    let (changes_theirs, now_theirs) = map_changes_paired(base, theirs);
    let views = [
        View::new(Side::Ours, base, ours, &changes_ours, &now_ours),
        View::new(Side::Theirs, base, theirs, &changes_theirs, &now_theirs),
    ];
    MapMerge::new(base, views, policy).run()
}
