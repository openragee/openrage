//! The world family's classes, declared here so a map or a type file built from nothing saves where
//! no schema snapshot is installed, which is every user's machine.
//!
//! Each class states the members its typed record names (`CMapData::MEMBERS` and its siblings), in
//! the engine's order and with the engine's types, and
//! `every_declared_world_class_states_the_members_its_record_types` holds the two together. A class
//! the engine derives from another (`CMloInstanceDef`, `CTimeArchetypeDef`, `CMloArchetypeDef`) is
//! not declared: the members that make one are not typed yet. Nor are the six members of a map that
//! hold its parked vehicles, occluders, time cycle modifiers and far lights, or the classes of those
//! records (`map_records`): a map built from nothing states none of them and refuses a record.
//!
//! ⚠ **A document these types lay out is a PSO, never an RBM.** An RBM class carries a `signature`
//! word that nothing in this tree derives, and a PSO type table states none, so a root built here
//! is written as PSO. A record built in an RBM file whose own table does not state its class is
//! refused with that reason where no snapshot declares the class either; where one does, and the
//! table does not so much as name the class, the class is laid out from it with a zero signature.
//!
//! ⚠ **A record copied from another file is laid out as this file's class, never as its own.** It
//! carries the tree it was read from, and a file whose table states no class for it (a map that holds
//! no entity states none) takes it as a record built here is taken: with the members the class has
//! in this document, each one the copy lacks at its empty value. A member the class lacks would be
//! dropped, so the copy is refused, whether the class is the one declared here or one the file's own
//! table states without that member; and so is a copy into an RBM file with no signature for its
//! class, and one that holds a record (an extension of an entity, say) of a class nothing here states
//! or declares.
//!
//! ⚠ **A class a table only names is no class to lay a record out by.** A table states the classes
//! its document holds, so an interior with no room names the room class in `rooms` and states it
//! nowhere, and the library a save is made against then holds that name with no member. A record of
//! it, built or copied, is refused as one of a class the file lacks: laid out by the name alone it
//! would be written with no member, and in an RBM file with a signature nothing derived. An
//! installed snapshot's class does not stand in for the name: the class of an array that holds
//! nothing is written into a synthesised table, so a process that installed a snapshot would write
//! other bytes than one with none.
//!
//! ⚠ **The declaration is the last source and the first.** A class the document's own table states
//! is laid out as that table states it, never as declared here and never as an installed snapshot
//! declares it: a snapshot is of one build of the game, and a class laid out by it demands members
//! the document's records do not hold and drops the ones only they hold. Where the table states none,
//! the declaration wins over an installed snapshot: a project's source compiles through its base's
//! type table with no snapshot, so a save has to write the same members on every machine.
//!
//! ⚠ **A copy of a class the file states takes the members the class has here.** A member the class
//! has and the copy lacks is stated at the value the typed record holds, which is the engine's `init`
//! where the file it came from stated none, or at its empty value where no record types it. A member
//! the copy holds and the class lacks is refused, as above.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::meta::binary::hash_index::default_hash_index;
use crate::meta::binary::pso::schema::ARRAY_INFO_NAME_HASH;
use crate::meta::binary::synth::name_hash;
use crate::meta::binary::type_tables;
use crate::meta::binary::{ContainerLayout, MetaLayout};
use crate::meta::instance::{MetaInstance, SourceFormat, Value};
use crate::meta::schema::{
    parse_psc, Field, FieldType, ResolvedStruct, SchemaItem, SchemaLibrary, StructDef,
};

use super::{ped_types, Arrival};

pub const WORLD_TYPES: &str = r#"<ParserSchema>
  <structdef type="CEntityDef">
    <string name="archetypeName" type="atHashString"/>
    <u32 name="flags"/>
    <u32 name="guid"/>
    <Vector3 name="position"/>
    <Vector4 name="rotation"/>
    <float name="scaleXY"/>
    <float name="scaleZ"/>
    <s32 name="parentIndex"/>
    <float name="lodDist"/>
    <float name="childLodDist"/>
    <u32 name="numChildren"/>
    <s32 name="ambientOcclusionMultiplier" init="255"/>
    <s32 name="artificialAmbientOcclusion" init="255"/>
    <u32 name="tintValue" init="0"/>
  </structdef>
  <structdef type="CMapData">
    <string name="name" type="atHashString"/>
    <string name="parent" type="atHashString"/>
    <u32 name="flags"/>
    <u32 name="contentFlags"/>
    <Vector3 name="streamingExtentsMin"/>
    <Vector3 name="streamingExtentsMax"/>
    <Vector3 name="entitiesExtentsMin"/>
    <Vector3 name="entitiesExtentsMax"/>
    <array name="entities" type="atArray"><pointer type="rage::fwEntityDef" policy="owner"/></array>
    <array name="physicsDictionaries" type="atArray"><string type="atHashString"/></array>
  </structdef>
  <structdef type="CBaseArchetypeDef">
    <float name="lodDist"/>
    <u32 name="flags"/>
    <u32 name="specialAttribute"/>
    <Vector3 name="bbMin"/>
    <Vector3 name="bbMax"/>
    <Vector3 name="bsCentre"/>
    <float name="bsRadius"/>
    <float name="hdTextureDist" init="5.0"/>
    <string name="name" type="atHashString"/>
    <string name="textureDictionary" type="atHashString"/>
    <string name="clipDictionary" type="atHashString"/>
    <string name="drawableDictionary" type="atHashString"/>
    <string name="physicsDictionary" type="atHashString"/>
    <string name="assetName" type="atHashString"/>
  </structdef>
  <structdef type="CMapTypes">
    <array name="archetypes" type="atArray"><pointer type="rage::fwArchetypeDef" policy="owner"/></array>
    <string name="name" type="atHashString"/>
    <array name="dependencies" type="atArray"><string type="atHashString"/></array>
  </structdef>
</ParserSchema>"#;

/// [`WORLD_TYPES`] as a library.
pub fn declared() -> &'static SchemaLibrary {
    static LIBRARY: OnceLock<SchemaLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let mut library = SchemaLibrary::new();
        let items = parse_psc(WORLD_TYPES.as_bytes(), "world")
            .expect("the world types are well-formed PSC");
        for item in items {
            match item {
                SchemaItem::Struct(def) => library.insert_struct(def),
                SchemaItem::Enum(def) => library.insert_enum(def),
                SchemaItem::Skipped => {}
            }
        }
        library
    })
}

/// Why a `type_name` built in, or copied into, an RBM file whose table states no such class is not saved.
fn no_signature(type_name: &str, how: &str) -> String {
    format!(
        "a `{type_name}` {how} cannot be saved into this file: it is an RBM file whose own type table states no `{type_name}`, and an RBM class carries a signature word that nothing derives, so there is none to write; build the file from nothing, which is written as PSO"
    )
}

/// Why a record laid out by a class that lacks `member` is not saved; `declared_here` says the class is the one declared
/// in this module, and not the installed snapshot's.
fn would_drop(class: &str, member: &str, declared_here: bool) -> String {
    let laid_out_as = match declared_here {
        true => "the class as it is built from nothing",
        false => "the class as the installed schema snapshot declares it",
    };
    format!(
        "a `{class}` here holds `{member}`, a member of the file it came from: this file's own type table does not state the class it is laid out as, and {laid_out_as} has no such member, so the save would drop it; build the record here instead of copying it"
    )
}

/// Why a `type_name` built in a file whose table names the class and states none of its members is not saved.
fn only_named(type_name: &str) -> String {
    format!(
        "a `{type_name}` built here cannot be saved into this file: its own type table names `{type_name}` and states none of its members, and none is declared for a file that states none, so there is no layout to write it with; build it in a file that holds one"
    )
}

/// Why a record that holds `member` is not saved into a file whose own table states its class without it.
pub(super) fn would_drop_stated(class: &str, member: &str) -> String {
    format!(
        "a `{class}` here holds `{member}`, a member of the file it came from: this file's own type table states `{class}` without it, so the save would drop it; build the record here instead of copying it"
    )
}

/// Why a record that lacks `member` is not saved into a file whose own table states it with a type no value is built for.
fn no_value_for(class: &str, member: &str, ty: &FieldType) -> String {
    format!(
        "a `{class}` here lacks `{member}`, which this file's own type table states for `{class}` as {ty:?}: no empty value is built for a member of that type, so there is nothing to write; copy the record from a file whose `{class}` states `{member}`"
    )
}

/// Why a `type_name` copied into a file is not saved where nothing states or declares its class.
fn no_class(type_name: &str, rbm: bool) -> String {
    match rbm {
        true => no_signature(type_name, "copied here"),
        false => format!(
            "a `{type_name}` copied here cannot be saved into this file: its own type table states no `{type_name}` and none is declared for a file that states none, so there is no layout to write it with; copy it into a file that holds one"
        ),
    }
}

/// What `judge` first finds in `root` or in a record under it, at any depth.
fn first_in<'a, T>(
    root: &'a MetaInstance,
    judge: &impl Fn(&'a MetaInstance) -> Option<T>,
) -> Option<T> {
    fn in_value<'a, T>(
        value: &'a Value,
        judge: &impl Fn(&'a MetaInstance) -> Option<T>,
    ) -> Option<T> {
        match value {
            Value::Struct(inner) | Value::Pointer(Some(inner)) => first_in(inner, judge),
            Value::Array(items) => items.iter().find_map(|v| in_value(v, judge)),
            Value::Map(pairs) => pairs
                .iter()
                .find_map(|(k, v)| in_value(k, judge).or_else(|| in_value(v, judge))),
            _ => None,
        }
    }
    judge(root).or_else(|| root.fields.iter().find_map(|(_, v)| in_value(v, judge)))
}

/// Whether the classes of `layout` are judged here: a GTA V type table, never an RBF's tags or a GTA VI document's tables.
pub(super) fn judges(layout: &MetaLayout) -> bool {
    match &layout.container {
        ContainerLayout::Pso(pso) => !pso.is_gta_vi(),
        ContainerLayout::Rbm(_) => true,
        ContainerLayout::Rbf(_) => false,
    }
}

/// The first class `root` holds that the type table `layout` was read with does not state.
pub fn first_class_unstated<'a>(layout: &MetaLayout, root: &'a MetaInstance) -> Option<&'a str> {
    // ⚠ A tree as it was read names none: a reader builds each record from an entry of that table. A GTA VI document is
    // laid out by tables of its own form, and none of its classes is judged here.
    let stated = |class: &str| {
        let key = name_hash(class);
        match &layout.container {
            ContainerLayout::Pso(pso) => pso.is_gta_vi() || pso.schema.struct_for(key).is_some(),
            ContainerLayout::Rbm(rbm) => rbm.model.class_for(key).is_some(),
            ContainerLayout::Rbf(_) => true,
        }
    };
    first_in(root, &|inst| {
        (!stated(&inst.type_name)).then_some(inst.type_name.as_str())
    })
}

/// The class and the name of the first member a record under `root` holds that its class lacks in the type table of `layout`.
pub fn first_member_unstated<'a>(
    layout: &MetaLayout,
    root: &'a MetaInstance,
) -> Option<(&'a str, &'a str)> {
    // ⚠ A tree as it was read holds none: a reader gives a record one member for each entry of its class. A writer drops
    // such a member and says nothing, which is why a save looks for one. A class the table lacks is not judged here.
    fn lacked(inst: &MetaInstance, states: impl Fn(u32) -> bool) -> Option<(&str, &str)> {
        let member = (inst.fields.iter()).find(|(name, _)| !states(name_hash(name)));
        member.map(|(name, _)| (inst.type_name.as_str(), name.as_str()))
    }
    let lacking = |inst: &'a MetaInstance| {
        let key = name_hash(&inst.type_name);
        match &layout.container {
            ContainerLayout::Pso(pso) if !pso.is_gta_vi() => {
                let class = pso.schema.struct_for(key)?;
                lacked(inst, |member| {
                    class.entries.iter().any(|e| e.name_hash == member)
                })
            }
            ContainerLayout::Rbm(rbm) => {
                let class = rbm.model.class_for(key)?;
                lacked(inst, |member| {
                    class.entries.iter().any(|e| e.name_hash == member)
                })
            }
            _ => None,
        }
    };
    first_in(root, &lacking)
}

/// The class and the name hash of the first member a record under `root` lacks that its class has in the type table of `layout`.
pub fn first_member_missing<'a>(
    layout: &MetaLayout,
    root: &'a MetaInstance,
) -> Option<(&'a str, u32)> {
    // ⚠ A tree as it was read lacks none: only a record copied from a file whose class states fewer members does, and
    // a writer has no value to write for the member. A class the table lacks is not judged here.
    fn missed(inst: &MetaInstance, stated: impl Iterator<Item = u32>) -> Option<(&str, u32)> {
        let held: Vec<u32> = inst.fields.iter().map(|(n, _)| name_hash(n)).collect();
        let member = stated
            .filter(|member| *member != ARRAY_INFO_NAME_HASH)
            .find(|member| !held.contains(member))?;
        Some((inst.type_name.as_str(), member))
    }
    let missing = |inst: &'a MetaInstance| {
        let key = name_hash(&inst.type_name);
        match &layout.container {
            ContainerLayout::Pso(pso) if !pso.is_gta_vi() => {
                let class = pso.schema.struct_for(key)?;
                missed(inst, class.entries.iter().map(|e| e.name_hash))
            }
            ContainerLayout::Rbm(rbm) => {
                let class = rbm.model.class_for(key)?;
                missed(inst, class.entries.iter().map(|e| e.name_hash))
            }
            _ => None,
        }
    };
    first_in(root, &missing)
}

/// How many members a record of the class `resolved` holds: every one but the bytes no member names.
fn members_of(resolved: &ResolvedStruct<'_>) -> usize {
    let named = |field: &&&Field| !matches!(field.ty, FieldType::Pad(_));
    resolved.fields.iter().filter(named).count()
}

/// The types a world document is saved against, and which of them this declaration gave.
pub(super) struct Saving {
    pub(super) library: SchemaLibrary,
    /// The name hash of each class `library` takes from [`declared`].
    declared: Vec<u32>,
    /// Whether the document arrived as RBM, whose classes each carry a signature.
    rbm: bool,
    /// The name hash of each class the document's own table states: none for a root built here, and no list for a text
    /// document, which has no table to lack a class.
    stated: Option<Vec<u32>>,
    /// The name hash of each class `library` holds as the document's own table states it, which is every stated class
    /// but one a family declares in code: a snapshot's class never stands where the table states one.
    as_stated: Vec<u32>,
    /// The name hash of each class `library` holds as a name alone, with no member: the table names the class of an
    /// array that holds nothing and states it nowhere, so nothing lays a record of it out.
    named_only: Vec<u32>,
    /// How many members each class the document's own table states has in `library`, by the class's name hash.
    members: HashMap<u32, usize>,
}

impl Saving {
    /// The types of a root that arrived as `arrival`, or was built here when there is none.
    pub(super) fn of(arrival: Option<&Arrival>) -> Self {
        let family = ped_types::family();
        let own = arrival
            .and_then(|a| a.layout.as_ref())
            .map(type_tables::of_layout);
        let as_stated = (own.iter())
            .flat_map(|tables| tables.structs.values())
            .filter(|def| family.struct_(&def.name).is_none())
            .map(|def| name_hash(&def.name))
            .collect();
        let (mut library, mut named_only) = match &own {
            Some(tables) => {
                let library = super::types_of(tables);
                // ⚠ Of what the table itself holds: a snapshot's class is no name alone, and none stands where the table names one.
                let held = type_tables::extend(family, tables);
                let given = |name: &str| {
                    family.struct_(name).is_some() || tables.structs.contains_key(name)
                };
                let named_only: Vec<u32> = (held.structs.keys())
                    .filter(|name| !given(name))
                    .map(|name| name_hash(name))
                    .collect();
                (library, named_only)
            }
            None => (
                ped_types::library(crate::meta::default_library()).into_owned(),
                Vec::new(),
            ),
        };
        let stated = |name: &str| {
            let key = name_hash(name);
            own.as_ref()
                .is_some_and(|tables| tables.structs.keys().any(|k| name_hash(k) == key))
        };
        let mut given = Vec::new();
        if arrival.is_none_or(|a| a.format == SourceFormat::Pso) {
            for (name, def) in &declared().structs {
                if !stated(name) {
                    library.insert_struct(def.clone());
                    given.push(name_hash(name));
                    named_only.retain(|class| *class != name_hash(name));
                }
            }
        }
        let stated = match (arrival, &own) {
            (Some(_), None) => None,
            (_, own) => Some(
                own.iter()
                    .flat_map(|tables| tables.structs.keys())
                    .map(|name| name_hash(name))
                    .collect(),
            ),
        };
        let members = (own.iter())
            .flat_map(|tables| tables.structs.keys())
            .filter_map(|name| Some((name_hash(name), members_of(&library.resolve_any(name)?))))
            .collect();
        Self {
            library,
            declared: given,
            rbm: arrival.is_some_and(|a| a.format == SourceFormat::Rbm),
            stated,
            as_stated,
            named_only,
            members,
        }
    }

    /// The members `type_name` has in this document, where anything gives them.
    fn class(&self, type_name: &str) -> Option<ResolvedStruct<'_>> {
        let named_only = self.named_only.contains(&name_hash(type_name));
        (self.library.resolve_any(type_name)).filter(|_| !named_only)
    }

    /// Gives `inst` the members its class has in this document.
    pub(super) fn conform(&self, inst: &mut MetaInstance) -> Result<(), String> {
        if self.class(&inst.type_name).is_none() {
            let named_only = self.named_only.contains(&name_hash(&inst.type_name));
            return Err(match (self.rbm, named_only) {
                (true, _) => no_signature(&inst.type_name, "built here"),
                // ⚠ No snapshot gives a class the table names: the sentence is the same with one installed and with none.
                (false, true) => only_named(&inst.type_name),
                (false, false) => super::no_class_to_build(&inst.type_name),
            });
        }
        super::conform(&self.library, inst)
    }

    /// Whether the class `resolved` is, or derives from, one this module declares, and not one an installed snapshot gave.
    fn declared_here(&self, resolved: &ResolvedStruct<'_>) -> bool {
        let declared = |def: &&StructDef| self.declared.contains(&name_hash(&def.name));
        resolved.chain.iter().any(declared)
    }

    /// Gives `inst`, a record of a class the document's own table states, and each such record under it, the members the
    /// class has here and the record lacks, each at its empty value.
    ///
    /// ⚠ Before the typed members are written, so a member a record types takes the value the record holds, which is
    /// the engine's `init` where the file the record came from stated none.
    fn fill_stated(&self, inst: &mut MetaInstance) -> Result<(), String> {
        // ⚠ By the count alone, since this runs for every record of a save: a record with as many members as its class
        // lacks none, or holds one the class lacks, for which the save is refused.
        let stated = self.members.get(&name_hash(&inst.type_name));
        let resolved = stated
            .filter(|members| inst.fields.len() < **members)
            .and_then(|_| self.class(&inst.type_name));
        if let Some(resolved) = resolved {
            let held: Vec<u32> = inst.fields.iter().map(|(n, _)| name_hash(n)).collect();
            for field in &resolved.fields {
                let key = name_hash(&field.name);
                if held.contains(&key) || matches!(field.ty, FieldType::Pad(_)) {
                    continue;
                }
                // ⚠ The one member whose value is needed and cannot be derived: a type the table states and nothing
                // here builds (a run of bytes nothing counts, a type byte no reader names).
                if matches!(field.ty, FieldType::Unknown(_)) {
                    return Err(no_value_for(&inst.type_name, &field.name, &field.ty));
                }
                let value = super::empty(&self.library, &field.ty, field.init.as_ref())?;
                // Spelt as the writer looks it up.
                let spelt = default_hash_index().name_or_literal(key);
                inst.fields.push((spelt, value));
            }
        }
        for (_, value) in &mut inst.fields {
            self.fill_stated_in(value)?;
        }
        Ok(())
    }

    fn fill_stated_in(&self, value: &mut Value) -> Result<(), String> {
        match value {
            Value::Struct(inner) | Value::Pointer(Some(inner)) => self.fill_stated(inner),
            Value::Array(items) => items.iter_mut().try_for_each(|v| self.fill_stated_in(v)),
            Value::Map(pairs) => pairs.iter_mut().try_for_each(|(k, v)| {
                self.fill_stated_in(k)?;
                self.fill_stated_in(v)
            }),
            _ => Ok(()),
        }
    }

    /// Gives `inst`, a record that carries the tree it was read from, the members its class has in this document: where
    /// the document's own table states the class, the ones the record lacks; where it states none, the class as it is
    /// declared or refused.
    pub(super) fn conform_carried(&self, inst: &mut MetaInstance) -> Result<(), String> {
        let class = name_hash(&inst.type_name);
        // A text document has no table: it states what it holds.
        let Some(stated) = &self.stated else {
            return Ok(());
        };
        if stated.contains(&class) {
            return self.fill_stated(inst);
        }
        let Some(resolved) = self.class(&inst.type_name) else {
            return Err(no_class(&inst.type_name, self.rbm));
        };
        let held = |member: &str| {
            let key = name_hash(member);
            resolved.fields.iter().any(|f| name_hash(&f.name) == key)
        };
        if let Some((member, _)) = inst.fields.iter().find(|(member, _)| !held(member)) {
            let declared_here = self.declared_here(&resolved);
            return Err(would_drop(&inst.type_name, member, declared_here));
        }
        super::conform(&self.library, inst)
    }

    /// Refuses a record no class of this document lays out, and one that holds a member the class it is laid out by lacks.
    ///
    /// ⚠ What a typed record wrote is conformed or refused before this, so a class met here with no layout came inside a
    /// copy: an extension of an entity, say. A class a snapshot gave is not judged for its members.
    pub(super) fn refuse_what_has_no_place(&self, root: &MetaInstance) -> Result<(), String> {
        // A text document has no table: it states what it holds, and nothing lays it out.
        let Some(stated) = &self.stated else {
            return Ok(());
        };
        let refusal = |inst: &MetaInstance| {
            let class = name_hash(&inst.type_name);
            let Some(resolved) = self.class(&inst.type_name) else {
                return Some(no_class(&inst.type_name, self.rbm));
            };
            let declared_here = self.declared_here(&resolved);
            let as_stated = self.as_stated.contains(&class);
            if !as_stated && !declared_here {
                return None;
            }
            let held = |member: &str| {
                let key = name_hash(member);
                resolved.fields.iter().any(|f| name_hash(&f.name) == key)
            };
            let (member, _) = inst.fields.iter().find(|(member, _)| !held(member))?;
            Some(match stated.contains(&class) {
                true => would_drop_stated(&inst.type_name, member),
                false => would_drop(&inst.type_name, member, declared_here),
            })
        };
        first_in(root, &refusal).map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decl::{File, Vec3, Vec4};
    use crate::meta::instance::HashedString;
    use crate::meta::typed::{
        CBaseArchetypeDef, CBaseArchetypeDefAny, CEntityDef, CEntityDefAny, CMapData, CMapTypes,
    };
    use crate::meta::{
        build_library, canonical, detect_binary_format, write_meta_binary, BinaryFormat,
        MetaDocument,
    };

    fn bench(guid: u32) -> CEntityDefAny {
        CEntityDefAny::Base(CEntityDef {
            archetype_name: HashedString::new("prop_bench_01a"),
            flags: 32,
            guid,
            position: Vec3 {
                x: 120.5,
                y: -40.25,
                z: 30.0,
            },
            rotation: Vec4 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            },
            scale_xy: 1.0,
            scale_z: 1.0,
            parent_index: -1,
            lod_dist: 60.0,
            ..Default::default()
        })
    }

    fn hills() -> CMapData {
        CMapData {
            name: HashedString::new("hills"),
            entities: vec![bench(1)],
            ..Default::default()
        }
    }

    /// The members `inst` states, by name hash, in the order it states them.
    fn stated(inst: &MetaInstance) -> Vec<u32> {
        inst.fields.iter().map(|(n, _)| name_hash(n)).collect()
    }

    fn hashes(names: &[&str]) -> Vec<u32> {
        names.iter().map(|n| name_hash(n)).collect()
    }

    fn tree(bytes: &[u8]) -> MetaInstance {
        MetaDocument::parse(&SchemaLibrary::default(), bytes.to_vec())
            .expect("the save reads")
            .instance
    }

    fn elements<'a>(root: &'a MetaInstance, array: &str) -> Vec<&'a MetaInstance> {
        let key = name_hash(array);
        let found = root.fields.iter().find(|(n, _)| name_hash(n) == key);
        match found {
            Some((_, Value::Array(items))) => items
                .iter()
                .filter_map(|v| match v {
                    Value::Struct(inst) | Value::Pointer(Some(inst)) => Some(&**inst),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The world classes with a member of `CEntityDef` that no record types.
    fn with_a_member_no_record_types() -> SchemaLibrary {
        let tint = r#"<u32 name="tintValue" init="0"/>"#;
        assert!(WORLD_TYPES.contains(tint));
        let psc = WORLD_TYPES.replace(
            tint,
            &format!(r#"{tint}<u32 name="aMemberNoRecordTypes"/>"#),
        );
        build_library([("wider.psc", psc.as_bytes())]).expect("the wider classes parse")
    }

    /// A map of `library`'s classes holding one bench, as `format`.
    fn wider_map(format: BinaryFormat, entities: usize) -> Vec<u8> {
        let library = with_a_member_no_record_types();
        let mut root = MetaInstance::new("CMapData");
        crate::meta::typed::conform(&library, &mut root).expect("conforms");
        let mut entity = MetaInstance::new("CEntityDef");
        crate::meta::typed::conform(&library, &mut entity).expect("conforms");
        // ⚠ By hash: `conform` spells a member as the index of names does, which has no name for this one.
        let mut put = |member: &str, value: Value| {
            let key = name_hash(member);
            let slot = entity.fields.iter_mut().find(|(n, _)| name_hash(n) == key);
            *slot.map(|(_, v)| v).expect("the class has the member") = value;
        };
        put("parentIndex", Value::Int(-1));
        put("aMemberNoRecordTypes", Value::UInt(9));
        root.set(
            "entities",
            Value::Array(
                (0..entities)
                    .map(|_| Value::Pointer(Some(Box::new(entity.clone()))))
                    .collect(),
            ),
        );
        let layout = canonical::layout_for(&library, &root, format, None).expect("lays out");
        write_meta_binary(format, Some(&layout), &root).expect("encodes")
    }

    #[test]
    fn only_a_gta_v_type_table_is_judged() {
        use crate::meta::binary::layout::OpaqueSection;
        use crate::meta::binary::pso::sections::PsoSection;
        use crate::meta::binary::rbf::layout::RbfLayout;

        let layout = |format| {
            let bytes = wider_map(format, 1);
            let doc = MetaDocument::parse(&SchemaLibrary::default(), bytes).expect("reads");
            doc.layout.expect("a binary file has a layout")
        };
        assert!(judges(&layout(BinaryFormat::Rbm)));
        let mut pso = layout(BinaryFormat::Pso);
        assert!(judges(&pso));

        // GTA VI's tag in the checksum section, which is all that tells its documents from GTA V's.
        let ContainerLayout::Pso(tables) = &mut pso.container else {
            panic!("a PSO");
        };
        let mut chks = vec![0u8; 20];
        chks[16..].copy_from_slice(b"zppp");
        tables.opaque_sections = vec![OpaqueSection {
            ident: PsoSection::Chks,
            bytes: chks,
        }];
        assert!(tables.is_gta_vi());
        assert!(
            !judges(&pso),
            "a GTA VI document's tables are of its own form"
        );

        let rbf = MetaLayout {
            format: BinaryFormat::Rbf,
            container: ContainerLayout::Rbf(RbfLayout::default()),
        };
        assert!(!judges(&rbf), "an RBF states tags and no class");
    }

    #[test]
    fn an_entity_built_into_a_file_states_the_members_that_file_states() {
        for format in [BinaryFormat::Pso, BinaryFormat::Rbm] {
            let mut map = CMapData::from_bytes(&wider_map(format, 1)).expect("opens");
            map.entities.push(bench(2));
            let saved = map.to_bytes().expect("an entity built here saves");
            assert_eq!(detect_binary_format(&saved), Some(format));

            let root = tree(&saved);
            let entities = elements(&root, "entities");
            assert_eq!(entities.len(), 2);
            assert_eq!(
                stated(entities[1]),
                stated(entities[0]),
                "the entity built here states what the file's own class states"
            );
            let extra = name_hash("aMemberNoRecordTypes");
            let held = |inst: &MetaInstance| {
                inst.fields
                    .iter()
                    .find(|(n, _)| name_hash(n) == extra)
                    .map(|(_, v)| v.clone())
            };
            assert_eq!(held(entities[0]), Some(Value::UInt(9)));
            assert_eq!(
                held(entities[1]),
                Some(Value::UInt(0)),
                "at its empty value"
            );
            let back = CMapData::from_bytes(&saved).expect("reopens");
            assert_eq!(back.entities[1].guid, 2);
        }
    }

    /// The file `xml` compiles to over `base`, typed as a project's source is: by the base's own table and no snapshot.
    fn compiled(base: &[u8], xml: &str) -> crate::meta::error::Result<Vec<u8>> {
        let empty = SchemaLibrary::default();
        let layout = MetaDocument::parse(&empty, base.to_vec())
            .expect("the base reads")
            .layout
            .expect("a binary document has a layout");
        let format = detect_binary_format(base).expect("the base is binary");
        let typed = canonical::typed_by(&empty, Some(&layout));
        canonical::import(&typed, xml.as_bytes(), format, None)
    }

    #[test]
    fn an_xml_that_adds_the_first_entity_compiles_over_a_pso_base_and_never_over_an_rbm_one() {
        let saved = hills().to_bytes().expect("saves");
        let document = MetaDocument::parse(&SchemaLibrary::default(), saved).expect("reads");
        let xml = canonical::export(
            &document.instance,
            document.layout.as_ref().expect("a layout"),
        )
        .expect("exports");

        let over_pso = compiled(&wider_map(BinaryFormat::Pso, 0), &xml)
            .expect("a PSO base takes the class as it is declared here");
        assert_eq!(
            CMapData::from_bytes(&over_pso)
                .expect("reopens")
                .entities
                .len(),
            1
        );
        // ⚠ An RBM class laid out from the declaration would be written with a zero signature, which no shipped file carries.
        compiled(&wider_map(BinaryFormat::Rbm, 0), &xml)
            .expect_err("an RBM base that states no entity class has no signature for one");
    }

    /// The world classes with an entity that holds `extensions`, and one class of extension that no record types.
    fn with_an_extension() -> SchemaLibrary {
        let tint = r#"<u32 name="tintValue" init="0"/>"#;
        assert!(WORLD_TYPES.contains(tint));
        let extensions = r#"<array name="extensions" type="atArray"><pointer type="rage::fwExtensionDef" policy="owner"/></array>"#;
        let extension = r#"<structdef type="AnExtensionNoRecordTypes"><u32 name="aMemberNoRecordTypes"/></structdef>"#;
        let psc = WORLD_TYPES
            .replace(tint, &format!("{tint}{extensions}"))
            .replace("</ParserSchema>", &format!("{extension}</ParserSchema>"));
        build_library([("extended.psc", psc.as_bytes())]).expect("the extended classes parse")
    }

    /// A map of `library`'s classes as `format`, holding one entity that `edit` changed.
    fn map_of(
        library: &SchemaLibrary,
        format: BinaryFormat,
        edit: impl FnOnce(&mut dyn FnMut(&str, Value)),
    ) -> Vec<u8> {
        let mut root = MetaInstance::new("CMapData");
        crate::meta::typed::conform(library, &mut root).expect("conforms");
        let mut entity = MetaInstance::new("CEntityDef");
        crate::meta::typed::conform(library, &mut entity).expect("conforms");
        // ⚠ By hash: `conform` spells a member as the index of names does, which lacks some.
        let mut put = |member: &str, value: Value| {
            let key = name_hash(member);
            let slot = entity.fields.iter_mut().find(|(n, _)| name_hash(n) == key);
            *slot.map(|(_, v)| v).expect("the class has the member") = value;
        };
        put("parentIndex", Value::Int(-1));
        edit(&mut put);
        root.set(
            "entities",
            Value::Array(vec![Value::Pointer(Some(Box::new(entity)))]),
        );
        let layout = canonical::layout_for(library, &root, format, None).expect("lays out");
        write_meta_binary(format, Some(&layout), &root).expect("encodes")
    }

    /// A map whose one entity holds `extensions` extensions, as `format`.
    fn extended_map(format: BinaryFormat, extensions: usize) -> Vec<u8> {
        let library = with_an_extension();
        let mut extension = MetaInstance::new("AnExtensionNoRecordTypes");
        crate::meta::typed::conform(&library, &mut extension).expect("conforms");
        let held = (0..extensions)
            .map(|_| Value::Pointer(Some(Box::new(extension.clone()))))
            .collect();
        map_of(&library, format, |put| {
            put("extensions", Value::Array(held))
        })
    }

    /// The name a tree read with no schema gives `name`, which the index of names may lack.
    fn spelt(name: &str) -> String {
        crate::meta::binary::hash_index::default_hash_index().name_or_literal(name_hash(name))
    }

    #[test]
    fn a_copy_that_holds_a_record_of_a_class_this_file_lacks_is_refused_by_name_and_never_by_the_schema(
    ) {
        let extension = spelt("AnExtensionNoRecordTypes");
        for format in [BinaryFormat::Pso, BinaryFormat::Rbm] {
            let donor = CMapData::from_bytes(&extended_map(format, 1)).expect("opens");

            // ⚠ The entity is of a class this file states, and the extension it holds is of one it does not.
            let mut map = CMapData::from_bytes(&extended_map(format, 0)).expect("opens");
            map.entities.push(donor.entities[0].clone());
            let refused = map
                .to_bytes()
                .expect_err("nothing states or declares the class of the extension");
            assert!(matches!(refused, crate::Error::Save { .. }), "{refused}");
            let why = refused.to_string();
            assert!(why.contains(&format!("`{extension}` copied here")), "{why}");
            assert!(!why.contains("synth"), "{format:?}: {why}");
            assert_eq!(
                why.contains("signature"),
                format == BinaryFormat::Rbm,
                "{why}"
            );
            // Beside a record built here, which is conformed and not refused, the copy is still refused by name.
            map.entities.push(bench(7));
            let why = map.to_bytes().expect_err("the same copy").to_string();
            assert!(why.contains(&format!("`{extension}` copied here")), "{why}");

            // A file that holds an extension states its class, and takes the copy with what it holds.
            let mut map = CMapData::from_bytes(&extended_map(format, 1)).expect("opens");
            map.entities.push(donor.entities[0].clone());
            let saved = map
                .to_bytes()
                .expect("the class of the extension is stated");
            let root = tree(&saved);
            let entities = elements(&root, "entities");
            assert_eq!(entities.len(), 2);
            assert_eq!(elements(entities[1], "extensions").len(), 1);
        }
    }

    #[test]
    fn a_copy_whose_member_this_files_own_class_lacks_is_refused_rather_than_dropped() {
        let member = spelt("aMemberNoRecordTypes");
        for format in [BinaryFormat::Pso, BinaryFormat::Rbm] {
            let donor = CMapData::from_bytes(&wider_map(format, 1)).expect("opens");
            // ⚠ This file states an entity class too, without the member the donor's entity holds.
            let narrower = map_of(declared(), format, |_| {});
            let mut map = CMapData::from_bytes(&narrower).expect("opens");
            map.entities.push(donor.entities[0].clone());
            let said = format!("a `CEntityDef` here holds `{member}`");
            for beside_a_record_built_here in [false, true] {
                if beside_a_record_built_here {
                    map.entities.push(bench(7));
                }
                let refused = map.to_bytes().expect_err("the copy holds a member to drop");
                assert!(matches!(refused, crate::Error::Save { .. }), "{refused}");
                let why = refused.to_string();
                assert!(why.contains(&said) && why.contains("would drop"), "{why}");
                assert!(why.contains("states `CEntityDef` without it"), "{why}");
            }
            // The copy taken out, the file saves, with the entity built here as its own class states one.
            map.entities.remove(1);
            let saved = map.to_bytes().expect("nothing is left to drop");
            let root = tree(&saved);
            let entities = elements(&root, "entities");
            assert_eq!(entities.len(), 2);
            assert_eq!(stated(entities[1]), stated(entities[0]));

            // A copy between two files that state the same members is no such copy.
            let mut twin = CMapData::from_bytes(&wider_map(format, 1)).expect("opens");
            twin.entities.push(donor.entities[0].clone());
            let saved = twin.to_bytes().expect("the member has its place");
            let extra = name_hash("aMemberNoRecordTypes");
            for entity in elements(&tree(&saved), "entities") {
                let held = entity.fields.iter().find(|(n, _)| name_hash(n) == extra);
                assert_eq!(held.map(|(_, v)| v), Some(&Value::UInt(9)));
            }
        }
    }

    /// What a save is made against where a file's own table states the classes of `psc`, and nothing else gives any.
    fn stating(psc: &str, edit: impl FnOnce(&mut SchemaLibrary)) -> Saving {
        let psc = format!("<ParserSchema>{psc}</ParserSchema>");
        let mut library = build_library([("stated.psc", psc.as_bytes())]).expect("parses");
        edit(&mut library);
        let stated: Vec<u32> = library.structs.keys().map(|n| name_hash(n)).collect();
        let members = (library.structs.keys())
            .map(|name| {
                let class = library.resolve_any(name).expect("the class");
                (name_hash(name), members_of(&class))
            })
            .collect();
        Saving {
            library,
            declared: Vec::new(),
            rbm: true,
            stated: Some(stated.clone()),
            as_stated: stated,
            named_only: Vec::new(),
            members,
        }
    }

    const HELD: &str = r#"<structdef type="Held">
        <u32 name="shared"/>
        <s32 name="lacked"/>
        <struct name="inner" type="Inner"/>
      </structdef>
      <structdef type="Inner"><u32 name="shared"/><float name="lacked"/></structdef>"#;

    /// A `Held` as a file whose classes state `shared` alone states one.
    fn narrower_copy() -> MetaInstance {
        let mut inner = MetaInstance::new("Inner");
        inner.set(spelt("shared"), Value::UInt(2));
        let mut copy = MetaInstance::new("Held");
        copy.set(spelt("shared"), Value::UInt(1));
        copy.set(spelt("inner"), Value::Struct(Box::new(inner)));
        copy
    }

    #[test]
    fn a_copy_of_a_class_the_file_states_takes_the_members_it_lacks_and_so_does_a_record_it_holds()
    {
        let saving = stating(HELD, |_| {});
        let mut copy = narrower_copy();
        saving
            .conform_carried(&mut copy)
            .expect("each member has a value");
        assert_eq!(
            stated(&copy),
            hashes(&["shared", "inner", "lacked"]),
            "the member the copy lacked comes after the ones it held"
        );
        let lacked = |inst: &MetaInstance| inst.get(&spelt("lacked")).cloned();
        assert_eq!(lacked(&copy), Some(Value::Int(0)), "at its empty value");
        let Some(Value::Struct(inner)) = copy.get(&spelt("inner")) else {
            panic!("the copy holds its inner record");
        };
        assert_eq!(stated(inner), hashes(&["shared", "lacked"]));
        assert_eq!(lacked(inner), Some(Value::Float(0.0)));
        assert_eq!(inner.get(&spelt("shared")), Some(&Value::UInt(2)));
    }

    #[test]
    fn a_copy_that_lacks_a_member_of_a_type_no_value_is_built_for_is_refused_by_name() {
        // ⚠ A type table states such a member, a run of bytes nothing counts, and no declaration parses to one.
        let saving = stating(HELD, |library| {
            let held = library.structs.get_mut("Held").expect("the class");
            let lacked = held.fields.iter_mut().find(|f| f.name == "lacked");
            lacked.expect("the member").ty = FieldType::Unknown("raw array pointer".into());
        });
        let why = saving
            .conform_carried(&mut narrower_copy())
            .expect_err("nothing derives a value for the member");
        assert!(why.contains("a `Held` here lacks `lacked`"), "{why}");
        assert!(why.contains("raw array pointer"), "{why}");

        // A copy that holds the member is not asked for a value of it.
        let mut whole = narrower_copy();
        whole.set(spelt("lacked"), Value::Null);
        saving
            .conform_carried(&mut whole)
            .expect("the copy holds the member");
    }

    /// The one entity of the file `map` saved as, as a record that carries that file's tree.
    fn carried_entity(map: &CMapData) -> CEntityDefAny {
        let opened = CMapData::from_bytes(&map.to_bytes().expect("saves")).expect("reopens");
        opened.entities[0].clone()
    }

    #[test]
    fn the_last_entity_of_a_map_is_taken_out_and_put_back_as_it_was() {
        let whole = hills().to_bytes().expect("saves");
        let mut map = CMapData::from_bytes(&whole).expect("opens");
        let taken = map.entities.remove(0);
        let without = map.to_bytes().expect("a map with no entity saves");

        // ⚠ The file states no entity class once it holds none, and the record taken out still carries the tree it was read from.
        let mut again = CMapData::from_bytes(&without).expect("reopens");
        assert!(again.entities.is_empty());
        again.entities.push(taken);
        let saved = again.to_bytes().expect("the entity taken out is put back");
        assert_eq!(saved, whole, "and the file is the one it was");
        assert_eq!(
            CMapData::from_bytes(&saved)
                .expect("reopens")
                .to_bytes()
                .expect("saves again"),
            saved
        );
    }

    #[test]
    fn a_map_and_a_type_file_made_from_nothing_take_their_first_record_as_a_copy() {
        let empty = CMapData {
            name: HashedString::new("hills"),
            ..Default::default()
        };
        let mut map = CMapData::from_bytes(&empty.to_bytes().expect("saves")).expect("reopens");
        map.entities.push(carried_entity(&hills()));
        assert_eq!(
            map.to_bytes().expect("the first entity is a copy"),
            hills().to_bytes().expect("saves"),
            "what building the map whole saves"
        );

        let bench = CBaseArchetypeDefAny::Base(CBaseArchetypeDef {
            lod_dist: 80.0,
            name: HashedString::new("prop_bench_01a"),
            ..Default::default()
        });
        let whole = CMapTypes {
            archetypes: vec![bench],
            ..Default::default()
        };
        let whole = whole.to_bytes().expect("saves");
        let copied = CMapTypes::from_bytes(&whole).expect("reopens").archetypes[0].clone();
        let empty = CMapTypes::default().to_bytes().expect("saves");
        let mut types = CMapTypes::from_bytes(&empty).expect("reopens");
        types.archetypes.push(copied);
        assert_eq!(
            types.to_bytes().expect("the first archetype is a copy"),
            whole
        );
    }

    #[test]
    fn a_copy_put_into_an_rbm_file_that_states_no_class_for_it_is_refused_for_its_signature() {
        let donor = CMapData::from_bytes(&wider_map(BinaryFormat::Rbm, 1)).expect("opens");
        let mut map = CMapData::from_bytes(&wider_map(BinaryFormat::Rbm, 0)).expect("opens");
        map.entities.push(donor.entities[0].clone());
        let why = map
            .to_bytes()
            .expect_err("nothing states the signature of the class")
            .to_string();
        assert!(
            why.contains("signature") && why.contains("CEntityDef") && !why.contains("synth"),
            "{why}"
        );
        assert!(
            !why.contains("as a copy"),
            "a copy is what was refused, so the sentence does not advise one: {why}"
        );
    }
}
