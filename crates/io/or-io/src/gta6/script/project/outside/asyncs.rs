//! What the project holds of the `async` methods programs call across each other: the types
//! nothing outside their home names by a name it resolves, and the step functions every program
//! agrees are written as the methods they were compiled from.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{closed_over, Graph, Naming, Outside};
use crate::gta6::script::ir::{FunctionKey, TypeKey};
use crate::gta6::script::Project;

/// The facts of `async` methods across programs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asyncs {
    /// The types, by rising key, that nothing outside their one home names by a name it resolves, each with that home: of a home code may name by an id no table resolves too.
    #[serde(default)]
    pub unseen: Vec<(TypeKey, u32)>,
    /// The step functions every program agrees are written as the `async` methods they were compiled from, by the function a call of the method calls: the step function itself, or a start function that only calls it.
    #[serde(default)]
    pub methods: BTreeMap<FunctionKey, AsyncMethod>,
    /// The step functions whose instructions a kick-off of their program runs in line as they stand: the kick-off is the method.
    #[serde(default)]
    pub twins: BTreeSet<FunctionKey>,
    /// The enumerators, by rising key, each with its home, whose type no other program's text names nor any of whose methods its code names.
    #[serde(default)]
    pub iterators: Vec<(TypeKey, u32)>,
}

/// A step function written as the `async` method it was compiled from, as every program that calls it agrees.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsyncMethod {
    pub step: FunctionKey,
    /// The fields of its machine each call copies a value into, by rising offset: its parameters, in their order.
    pub params: Vec<u32>,
    /// Whether a call reads the task the method hands back.
    pub reads: bool,
    /// Whether no program writes its machine's type: the machine is then not written either.
    pub unseen: bool,
    /// The kick-off a call is written as calling, where the step function is read into it: `params` are then the fields it copies its parameters into, in their order.
    #[serde(default)]
    pub kick: Option<FunctionKey>,
    /// The fields the kick-off stores a constant into, which every call stores too.
    #[serde(default)]
    pub constants: Vec<(u32, u64)>,
    /// How many bytes every call copies into each field it copies into.
    #[serde(default)]
    pub widths: BTreeMap<u32, u32>,
}

impl Outside {
    /// Whether something outside the type's one home may name it by a name it resolves, in code, in a table or in a kind the project states; true where nothing proves otherwise.
    // ⚠ Code that names a type by an id no table resolves names it by no name: what is written of
    // that code never names the type, though it may hold a value of it.
    pub fn type_seen(&self, ty: TypeKey) -> bool {
        self.asyncs
            .unseen
            .binary_search_by_key(&ty, |(key, _)| *key)
            .is_err()
    }
}

impl Asyncs {
    /// Puts the types in the order a lookup takes: a type stated twice, of two homes, has no one home.
    pub(super) fn tidy(&mut self) {
        self.iterators.sort_unstable();
        let list = &mut self.unseen;
        list.sort_unstable();
        let mut twice = BTreeSet::new();
        for pair in list.windows(2) {
            if let [(a, _), (b, _)] = pair {
                if a == b {
                    twice.insert(*a);
                }
            }
        }
        list.retain(|(key, _)| !twice.contains(key));
    }

    /// What of this is of the programs `keep` takes; a call of a method of another program is written by what that program agreed.
    pub(super) fn cut(&self, keep: impl Fn(u32) -> bool) -> Asyncs {
        Asyncs {
            unseen: (self.unseen.iter().copied())
                .filter(|(_, home)| keep(*home))
                .collect(),
            methods: self.methods.clone(),
            twins: self.twins.clone(),
            iterators: (self.iterators.iter().copied())
                .filter(|(_, home)| keep(*home))
                .collect(),
        }
    }

    /// Whether no other program than its home names the enumerator `ty` or a method of it, as every program showed.
    pub fn iterator_unseen(&self, ty: TypeKey) -> bool {
        self.iterators
            .binary_search_by_key(&ty, |(key, _)| *key)
            .is_ok()
    }
}

/// The types of a closed program, each with that home, that nothing outside it names by a name it resolves, as `settle` reads the rows and the namings: [`Outside::unnamed`]'s list with the homes whose code names a type by an id no table resolves.
pub(super) fn unseen(
    graph: &Graph,
    closed: &BTreeSet<u32>,
    naming: &Naming,
) -> Vec<(TypeKey, u32)> {
    let mut unseen: BTreeMap<TypeKey, u32> = BTreeMap::new();
    for (key, rows) in &graph.rows {
        // ⚠ Two programs may define one name: neither is then its one home.
        let Some(home) = rows.first().map(|row| row.home) else {
            continue;
        };
        let alone = rows.iter().all(|row| row.home == home);
        if alone && closed.contains(&home) && key.builtin().is_none() {
            unseen.insert(*key, home);
        }
    }
    for (namer, key) in &naming.types {
        if unseen.get(key).is_some_and(|home| *namer != Some(*home)) {
            unseen.remove(key);
        }
    }
    unseen.into_iter().collect()
}

/// Takes off the types still unseen each one what the project states may show outside its home, as [`super::close`] does those unnamed.
pub(super) fn close(project: &mut Project) {
    let unseen = std::mem::take(&mut project.outside.asyncs.unseen);
    project.outside.asyncs.unseen = closed_over(project, unseen);
}
