//! The merge of the archetypes of a type file, an archetype being the one of its name.

use super::*;

/// The members of an archetype that the comparison names, and whether `to` took what `from` states of `member`.
fn copy_of_archetype(
    member: &str,
    to: &mut CBaseArchetypeDefAny,
    from: &CBaseArchetypeDefAny,
) -> bool {
    match member {
        "lodDist" => to.lod_dist = from.lod_dist,
        "flags" => to.flags = from.flags,
        "specialAttribute" => to.special_attribute = from.special_attribute,
        "bbMin" => to.bb_min = from.bb_min,
        "bbMax" => to.bb_max = from.bb_max,
        "bsCentre" => to.bs_centre = from.bs_centre,
        "bsRadius" => to.bs_radius = from.bs_radius,
        "hdTextureDist" => to.hd_texture_dist = from.hd_texture_dist,
        "name" => to.name = from.name.clone(),
        "textureDictionary" => to.texture_dictionary = from.texture_dictionary.clone(),
        "clipDictionary" => to.clip_dictionary = from.clip_dictionary.clone(),
        "drawableDictionary" => to.drawable_dictionary = from.drawable_dictionary.clone(),
        "physicsDictionary" => to.physics_dictionary = from.physics_dictionary.clone(),
        "assetName" => to.asset_name = from.asset_name.clone(),
        "timeFlags" => match (to, from) {
            (
                CBaseArchetypeDefAny::CTimeArchetypeDef(to),
                CBaseArchetypeDefAny::CTimeArchetypeDef(from),
            ) => to.time_flags = from.time_flags,
            _ => return false,
        },
        "mloFlags" => match (to, from) {
            (
                CBaseArchetypeDefAny::CMloArchetypeDef(to),
                CBaseArchetypeDefAny::CMloArchetypeDef(from),
            ) => to.mlo_flags = from.mlo_flags,
            _ => return false,
        },
        _ => return false,
    }
    true
}

/// The words for what an interior holds besides its typed members.
const INSIDE: &str = "its entities and what no typed member names";

fn archetype_of(index: usize, archetype: &CBaseArchetypeDefAny) -> Ref {
    Ref::Archetype(ArchetypeRef {
        index,
        name: crate::changes::name_of(&archetype.name),
    })
}

fn members_of(kept: &ArchetypeKept, by: MergeSource) -> Vec<MemberBy> {
    (kept.changes.iter())
        .map(|change| change.member.to_string())
        .chain((kept.entities.is_some() || kept.other).then(|| INSIDE.to_string()))
        .map(|member| MemberBy { member, by })
        .collect()
}

/// One side of a merge of type files: its root, and what the comparison with the base says of it.
struct View<'a> {
    root: &'a CMapTypes,
    changes: &'a crate::changes::TypesChanges,
    changed: HashMap<usize, &'a ArchetypeKept>,
    deleted: BTreeSet<usize>,
}

impl<'a> View<'a> {
    fn new(root: &'a CMapTypes, changes: &'a crate::changes::TypesChanges) -> Self {
        Self {
            root,
            changes,
            changed: (changes.changed.iter())
                .map(|kept| (kept.base.index, kept))
                .collect(),
            deleted: changes.deleted.iter().map(|a| a.index).collect(),
        }
    }

    fn named(&self, index: usize) -> Ref {
        archetype_of(index, &self.root.archetypes[index])
    }
}

/// What the merged type file holds at the place of an archetype of the base.
enum Held {
    Base,
    Whole(Side, usize),
    Merged(Box<CBaseArchetypeDefAny>),
    Gone,
}

/// The merge state of one archetype of the base.
struct BaseSlot {
    /// What the merged type file holds at this place.
    held: Held,
    /// Whether an ambiguous-name group already decided this place.
    decided: bool,
}

impl BaseSlot {
    fn new() -> Self {
        Self {
            held: Held::Base,
            decided: false,
        }
    }
}

/// An archetype a side added, which follows the archetypes of the base in the merged file.
struct Appended {
    side: Side,
    index: usize,
    /// The archetype of the other side that it is too, where both added it and state the same.
    also: Option<usize>,
    /// Whether a conflict put it here, which then says so in its place.
    decided: bool,
}

/// A change of an archetype that the report lists, while the place it has in the merged file is not known yet.
struct Draft {
    applied: Applied,
    /// Its place before the deletions.
    slot: Option<usize>,
}

/// The state of a three-way type-file merge across its sequential phases.
struct TypesMerge<'a, 'p> {
    base: &'a CMapTypes,
    views: [View<'a>; 2],
    asked: Asked<'p>,
    file_members: Vec<(&'static str, Side, Option<MergeSource>)>,
    other: Option<(Side, Option<MergeSource>)>,
    slots: Vec<BaseSlot>,
    drafts: Vec<Draft>,
    appended: Vec<Appended>,
}

impl<'a, 'p> TypesMerge<'a, 'p> {
    fn new(
        base: &'a CMapTypes,
        views: [View<'a>; 2],
        policy: &'p mut dyn FnMut(&Conflict) -> ConflictPolicy,
    ) -> Self {
        let count = base.archetypes.len();
        Self {
            base,
            views,
            asked: Asked {
                policy,
                conflicts: Vec::new(),
                stopped: false,
            },
            file_members: Vec::new(),
            other: None,
            slots: (0..count).map(|_| BaseSlot::new()).collect(),
            drafts: Vec::new(),
            appended: Vec::new(),
        }
    }

    fn view(&self, side: Side) -> &View<'a> {
        &self.views[side as usize]
    }

    fn in_base(&self, index: usize) -> Ref {
        archetype_of(index, &self.base.archetypes[index])
    }

    fn run(mut self) -> Result<Merge<CMapTypes>, Error> {
        self.merge_file_level();
        self.resolve_ambiguous_names();
        self.merge_matched_archetypes()?;
        self.merge_added_archetypes();
        self.assemble_output()
    }

    fn merge_file_level(&mut self) {
        self.file_members = merge_file_members(
            &["name", "dependencies"],
            &self.views[0].changes.root,
            &self.views[1].changes.root,
            &mut self.asked,
        );
        let (ours, theirs) = (self.views[0].root, self.views[1].root);
        self.other = other_from(
            OTHER,
            self.views[0].changes.other,
            self.views[1].changes.other,
            || !types_changes(ours, theirs).other,
            &mut self.asked,
        );
    }

    fn resolve_ambiguous_names(&mut self) {
        // A name one file declares more than once is told apart by nothing: every archetype of that name is one conflict.
        let twice: BTreeSet<u32> = (self.views.iter())
            .flat_map(|v| v.changes.ambiguous.iter().map(|group| group.name.hash))
            .collect();
        for name in twice {
            let of = |list: &[CBaseArchetypeDefAny]| -> Vec<usize> {
                (list.iter().enumerate())
                    .filter(|(_, archetype)| archetype.name.hash == name)
                    .map(|(index, _)| index)
                    .collect()
            };
            let of_base = of(&self.base.archetypes);
            let of_side = [
                of(&self.views[0].root.archetypes),
                of(&self.views[1].root.archetypes),
            ];
            let base_refs = of_base.iter().map(|&i| self.in_base(i)).collect();
            let ours_refs = of_side[0].iter().map(|&i| self.views[0].named(i)).collect();
            let theirs_refs = of_side[1].iter().map(|&i| self.views[1].named(i)).collect();
            let taken = self
                .asked
                .ask(Disagreement::Ambiguous, base_refs, ours_refs, theirs_refs);
            for &index in &of_base {
                let slot = &mut self.slots[index];
                slot.decided = true;
                slot.held = Held::Gone;
            }
            for (at, &now) in of_side[taken as usize].iter().enumerate() {
                match of_base.get(at) {
                    Some(&index) => self.slots[index].held = Held::Whole(taken, now),
                    None => self.appended.push(Appended {
                        side: taken,
                        index: now,
                        also: None,
                        decided: true,
                    }),
                }
            }
        }
    }

    fn applied_for(
        &self,
        index: usize,
        did: MergeAction,
        by: MergeSource,
        members: Vec<MemberBy>,
    ) -> Applied {
        Applied {
            did,
            by,
            base: Some(self.in_base(index)),
            ours: (self.views[0].changed.get(&index)).map(|k| self.views[0].named(k.now.index)),
            theirs: (self.views[1].changed.get(&index)).map(|k| self.views[1].named(k.now.index)),
            merged: None,
            members,
            guid: None,
        }
    }

    fn resolve_changed_and_deleted(&mut self, index: usize, changer: Side, kept: &ArchetypeKept) {
        let of_changer = vec![self.view(changer).named(kept.now.index)];
        let (of_ours, of_theirs) = match changer {
            Side::Ours => (of_changer, Vec::new()),
            Side::Theirs => (Vec::new(), of_changer),
        };
        let changed = (members_of(kept, changer.into()).into_iter())
            .map(|said| said.member)
            .collect();
        let base_refs = vec![self.in_base(index)];
        let taken = self.asked.ask(
            Disagreement::ChangedAndDeleted {
                deleted_by: changer.other(),
                changed,
            },
            base_refs,
            of_ours,
            of_theirs,
        );
        self.slots[index].held = match taken == changer {
            true => Held::Whole(changer, kept.now.index),
            false => Held::Gone,
        };
    }

    fn merge_both_changed(
        &mut self,
        index: usize,
        of_ours: &ArchetypeKept,
        of_theirs: &ArchetypeKept,
    ) -> Result<(), Error> {
        let (base, ours, theirs) = (self.base, self.views[0].root, self.views[1].root);
        let was = &base.archetypes[index];
        let (a, b) = (
            &ours.archetypes[of_ours.now.index],
            &theirs.archetypes[of_theirs.now.index],
        );
        let of_type = |kept: &ArchetypeKept| kept.changes.iter().any(|c| c.member == "type");
        if of_type(of_ours) || of_type(of_theirs) {
            if a == b {
                self.slots[index].held = Held::Whole(Side::Ours, of_ours.now.index);
                let members = members_of(of_ours, MergeSource::Both);
                let applied =
                    self.applied_for(index, MergeAction::Changed, MergeSource::Both, members);
                self.drafts.push(Draft {
                    applied,
                    slot: Some(index),
                });
            } else {
                let names = |kept: &ArchetypeKept| -> Vec<String> {
                    (members_of(kept, MergeSource::Both).into_iter())
                        .map(|said| said.member)
                        .collect()
                };
                let what = Disagreement::Record {
                    ours: names(of_ours),
                    theirs: names(of_theirs),
                };
                let base_refs = vec![self.in_base(index)];
                let ours_refs = vec![self.views[0].named(of_ours.now.index)];
                let theirs_refs = vec![self.views[1].named(of_theirs.now.index)];
                let taken = self.asked.ask(what, base_refs, ours_refs, theirs_refs);
                self.slots[index].held = Held::Whole(
                    taken,
                    match taken {
                        Side::Ours => of_ours.now.index,
                        Side::Theirs => of_theirs.now.index,
                    },
                );
            }
            return Ok(());
        }
        let inside = |kept: &ArchetypeKept| kept.entities.is_some() || kept.other;
        let mut members = Vec::new();
        let rest = three_way(
            inside(of_ours),
            inside(of_theirs),
            || a == b,
            || {
                let what = Disagreement::Member {
                    member: INSIDE.to_string(),
                    ours: "changed".to_string(),
                    theirs: "changed".to_string(),
                };
                let base_refs = vec![self.in_base(index)];
                let ours_refs = vec![self.views[0].named(of_ours.now.index)];
                let theirs_refs = vec![self.views[1].named(of_theirs.now.index)];
                self.asked.ask(what, base_refs, ours_refs, theirs_refs)
            },
        );
        let record_of = |side: Option<Side>| match side {
            None => was,
            Some(Side::Ours) => a,
            Some(Side::Theirs) => b,
        };
        let mut record = record_of(rest.map(|(side, _)| side)).clone();
        if let Some((_, Some(by))) = rest {
            members.push(MemberBy {
                member: INSIDE.to_string(),
                by,
            });
        }
        let stated_by = |kept: &ArchetypeKept, member: &str| -> Option<MemberChange> {
            kept.changes.iter().find(|c| c.member == member).cloned()
        };
        let mut every: Vec<&'static str> = Vec::new();
        for kept in [of_ours, of_theirs] {
            for change in &kept.changes {
                if !every.contains(&change.member) {
                    every.push(change.member);
                }
            }
        }
        for member in every {
            let (x, y) = (stated_by(of_ours, member), stated_by(of_theirs, member));
            let from = three_way(
                x.is_some(),
                y.is_some(),
                || x.as_ref().map(|c| &c.to) == y.as_ref().map(|c| &c.to),
                || {
                    let said = |change: &Option<MemberChange>| {
                        change.as_ref().map_or(String::new(), |c| stated(&c.to))
                    };
                    let what = Disagreement::Member {
                        member: member.to_string(),
                        ours: said(&x),
                        theirs: said(&y),
                    };
                    let base_refs = vec![self.in_base(index)];
                    let ours_refs = vec![self.views[0].named(of_ours.now.index)];
                    let theirs_refs = vec![self.views[1].named(of_theirs.now.index)];
                    self.asked.ask(what, base_refs, ours_refs, theirs_refs)
                },
            );
            let Some((side, by)) = from else {
                continue;
            };
            if !copy_of_archetype(member, &mut record, record_of(Some(side))) {
                return Err(Error::Invalid(format!(
                    "the member `{member}` of the archetype {index} of the base is one this merge cannot state"
                )));
            }
            if let Some(by) = by {
                members.push(MemberBy {
                    member: member.to_string(),
                    by,
                });
            }
        }
        // What a side that changed the inside states of the members neither changed is what the base states: nothing is left to put back.
        self.slots[index].held = Held::Merged(Box::new(record));
        if !members.is_empty() {
            let applied = self.applied_for(index, MergeAction::Changed, MergeSource::Both, members);
            self.drafts.push(Draft {
                applied,
                slot: Some(index),
            });
        }
        Ok(())
    }

    fn merge_matched_archetypes(&mut self) -> Result<(), Error> {
        for index in 0..self.base.archetypes.len() {
            if self.slots[index].decided {
                continue;
            }
            let of_ours = self.views[0].changed.get(&index).copied();
            let of_theirs = self.views[1].changed.get(&index).copied();
            match (of_ours, of_theirs) {
                (None, None) => {
                    let gone_ours = self.views[0].deleted.contains(&index);
                    let gone_theirs = self.views[1].deleted.contains(&index);
                    if gone_ours || gone_theirs {
                        self.slots[index].held = Held::Gone;
                        let by = match (gone_ours, gone_theirs) {
                            (true, true) => MergeSource::Both,
                            (true, false) => MergeSource::Ours,
                            _ => MergeSource::Theirs,
                        };
                        let applied = self.applied_for(index, MergeAction::Deleted, by, Vec::new());
                        self.drafts.push(Draft {
                            applied,
                            slot: None,
                        });
                    }
                }
                (Some(kept), None) => {
                    if self.views[1].deleted.contains(&index) {
                        self.resolve_changed_and_deleted(index, Side::Ours, kept);
                    } else {
                        self.slots[index].held = Held::Whole(Side::Ours, kept.now.index);
                        let applied = self.applied_for(
                            index,
                            MergeAction::Changed,
                            MergeSource::Ours,
                            members_of(kept, MergeSource::Ours),
                        );
                        self.drafts.push(Draft {
                            applied,
                            slot: Some(index),
                        });
                    }
                }
                (None, Some(kept)) => {
                    if self.views[0].deleted.contains(&index) {
                        self.resolve_changed_and_deleted(index, Side::Theirs, kept);
                    } else {
                        self.slots[index].held = Held::Whole(Side::Theirs, kept.now.index);
                        let applied = self.applied_for(
                            index,
                            MergeAction::Changed,
                            MergeSource::Theirs,
                            members_of(kept, MergeSource::Theirs),
                        );
                        self.drafts.push(Draft {
                            applied,
                            slot: Some(index),
                        });
                    }
                }
                (Some(of_ours), Some(of_theirs)) => {
                    self.merge_both_changed(index, of_ours, of_theirs)?;
                }
            }
        }
        Ok(())
    }

    fn double_differences(&self, of_ours: &[usize], of_theirs: &[usize]) -> Vec<String> {
        let mut differ: Vec<String> = Vec::new();
        if of_ours.len() != of_theirs.len() {
            differ.push("how many each side added of that name".to_string());
        }
        for (&i, &j) in of_ours.iter().zip(of_theirs) {
            let between = archetype_changes(
                i,
                &self.views[0].root.archetypes[i],
                j,
                &self.views[1].root.archetypes[j],
            );
            let inside = (between.entities.is_some() || between.other).then_some(INSIDE);
            for member in (between.changes.iter().map(|c| c.member)).chain(inside) {
                if !differ.iter().any(|said| said == member) {
                    differ.push(member.to_string());
                }
            }
        }
        differ
    }

    fn merge_added_archetypes(&mut self) {
        // The archetypes a side added: one name added by both is a likely double.
        let mut added: BTreeMap<u32, [Vec<usize>; 2]> = BTreeMap::new();
        for side in [Side::Ours, Side::Theirs] {
            let view = self.view(side);
            for archetype in &view.changes.added {
                let name = view.root.archetypes[archetype.index].name.hash;
                added.entry(name).or_default()[side as usize].push(archetype.index);
            }
        }
        for [of_ours, of_theirs] in added.into_values() {
            if of_ours.is_empty() || of_theirs.is_empty() {
                self.appended.extend(of_ours.iter().map(|&index| Appended {
                    side: Side::Ours,
                    index,
                    also: None,
                    decided: false,
                }));
                self.appended
                    .extend(of_theirs.iter().map(|&index| Appended {
                        side: Side::Theirs,
                        index,
                        also: None,
                        decided: false,
                    }));
                continue;
            }
            let agree = of_ours.len() == of_theirs.len()
                && (of_ours.iter().zip(&of_theirs)).all(|(&i, &j)| {
                    self.views[0].root.archetypes[i] == self.views[1].root.archetypes[j]
                });
            if agree {
                self.appended
                    .extend(
                        (of_ours.iter().zip(&of_theirs)).map(|(&index, &also)| Appended {
                            side: Side::Ours,
                            index,
                            also: Some(also),
                            decided: false,
                        }),
                    );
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
            let kept = match taken {
                Side::Ours => &of_ours,
                Side::Theirs => &of_theirs,
            };
            self.appended.extend(kept.iter().map(|&index| Appended {
                side: taken,
                index,
                also: None,
                decided: true,
            }));
        }
        // By name, so the order does not depend on which side is called ours: a name both added is held once.
        let views = &self.views;
        self.appended.sort_by_key(|added| {
            (
                views[added.side as usize].root.archetypes[added.index]
                    .name
                    .hash,
                added.side as usize,
                added.index,
            )
        });
    }

    /// The index an archetype has in the merged file: its place less the deletions before it, or its index in the side that is
    /// the result, where every archetype that is said to have changed is that side's.
    fn merged_index(
        &self,
        exact: Option<Side>,
        gone_before: &[usize],
        place: usize,
    ) -> Option<usize> {
        let count = self.base.archetypes.len();
        match exact {
            None => Some(place - gone_before[place.min(count)]),
            Some(_) if place < count => match &self.slots[place].held {
                Held::Whole(_, now) => Some(*now),
                _ => None,
            },
            Some(_) => Some(self.appended[place - count].index),
        }
    }

    fn build_merged(&self) -> Result<CMapTypes, Error> {
        let count = self.base.archetypes.len();
        let root_of = |side: Option<Side>| match side {
            None => self.base,
            Some(side) => self.view(side).root,
        };
        let from = root_from(
            self.other,
            OTHER,
            self.base,
            [self.views[0].root, self.views[1].root],
        )?;
        let mut types = root_of(from.map(|(side, _)| side)).clone();
        types.archetypes = self.base.archetypes.clone();
        for member in ["name", "dependencies"] {
            let side = (self.file_members.iter())
                .find(|(taken, ..)| *taken == member)
                .map(|(_, side, _)| *side);
            match member {
                "name" => types.name = root_of(side).name.clone(),
                _ => types.dependencies = root_of(side).dependencies.clone(),
            }
        }
        let source = String::new();
        let done = |types: &mut CMapTypes, operation: Operation| {
            apply_to_types(types, &operation).map_err(|why| {
                Error::Invalid(format!("{} could not be done: {why}", operation.name()))
            })
        };
        let record_of = |archetype: &CBaseArchetypeDefAny| {
            Record::archetype(archetype)
                .map_err(|why| Error::Invalid(format!("an archetype: {why}")))
        };
        for (index, slot) in self.slots.iter().enumerate() {
            let archetype = match &slot.held {
                Held::Base | Held::Gone => continue,
                Held::Whole(side, now) => &self.view(*side).root.archetypes[*now],
                Held::Merged(record) => record,
            };
            let operation = Operation::ReplaceArchetype {
                source: source.clone(),
                expects: None,
                archetype: index,
                record: record_of(archetype)?,
            };
            done(&mut types, operation)?;
        }
        // The removals first: a name that left one place may be the name another archetype takes.
        for index in (0..count).rev() {
            if matches!(self.slots[index].held, Held::Gone) {
                let operation = Operation::RemoveArchetype {
                    source: source.clone(),
                    expects: None,
                    archetype: index,
                };
                done(&mut types, operation)?;
            }
        }
        for added in &self.appended {
            let operation = Operation::InsertArchetype {
                source: source.clone(),
                expects: None,
                archetype: types.archetypes.len(),
                record: record_of(&self.view(added.side).root.archetypes[added.index])?,
            };
            done(&mut types, operation)?;
        }
        Ok(types)
    }

    fn assemble_output(mut self) -> Result<Merge<CMapTypes>, Error> {
        let count = self.base.archetypes.len();
        let exact = [Side::Ours, Side::Theirs].into_iter().find(|&side| {
            let untouched = self.view(side.other()).root == self.base;
            untouched && !self.asked.stopped && self.asked.all_took(side)
        });
        let mut gone_before = vec![0usize; count + 1];
        for (index, slot) in self.slots.iter().enumerate() {
            gone_before[index + 1] =
                gone_before[index] + usize::from(matches!(slot.held, Held::Gone));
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
                    guid: None,
                },
                slot: Some(count + at),
            });
        }
        let stopped = self.asked.stopped;
        let applied: Vec<Applied> = (std::mem::take(&mut self.drafts).into_iter())
            .map(|draft| Applied {
                merged: (draft.slot.filter(|_| !stopped))
                    .and_then(|place| self.merged_index(exact, &gone_before, place)),
                ..draft.applied
            })
            .collect();
        let mut report = Report {
            ours: SourceChanges::Types(self.views[0].changes.clone()),
            theirs: SourceChanges::Types(self.views[1].changes.clone()),
            applied,
            file: file_said(&self.file_members, self.other, OTHER),
            conflicts: std::mem::take(&mut self.asked.conflicts),
            merged: !stopped,
            not_compared: not_compared(false),
            notes: Vec::new(),
            findings: Vec::new(),
        };
        if stopped {
            return Ok(Merge {
                merged: None,
                report,
            });
        }

        let merged = match exact {
            Some(side) => {
                report.notes.push(format!(
                    "{} states what the base states, so the merged type file is {} as it is",
                    side.other().word(),
                    side.word()
                ));
                self.view(side).root.clone()
            }
            None => self.build_merged()?,
        };
        let bytes = merged
            .to_bytes()
            .map_err(|why| Error::Invalid(why.to_string()))?;
        report.findings = judged(&bytes, CMapTypes::EXTENSION).map_err(|refusal| {
            refused_of_itself([
                ("the base", self.base),
                ("ours", self.views[0].root),
                ("theirs", self.views[1].root),
            ])
            .unwrap_or(refusal)
        })?;
        Ok(Merge {
            merged: Some(merged),
            report,
        })
    }
}

/// The base, ours and theirs merged as one type file, an archetype being the one of its name, a conflict answered by `policy`; an error when the merged file would not be valid.
pub fn merge_types(
    base: &CMapTypes,
    ours: &CMapTypes,
    theirs: &CMapTypes,
    policy: &mut dyn FnMut(&Conflict) -> ConflictPolicy,
) -> Result<Merge<CMapTypes>, Error> {
    let changes_ours = types_changes(base, ours);
    let changes_theirs = types_changes(base, theirs);
    let views = [
        View::new(ours, &changes_ours),
        View::new(theirs, &changes_theirs),
    ];
    TypesMerge::new(base, views, policy).run()
}
