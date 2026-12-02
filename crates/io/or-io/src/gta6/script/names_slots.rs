//! Names of virtual slots the code proves with no list of slots: one method is one slot down the
//! line of types that hold it, in the interface slot a type fills with it, and in every instance of
//! one generic type laid out as the others, so a name any of those places has names them all.

// ⚠ A name stands only where every place of its slot that has one has that one, and where the
// line holds no two slots of one type, which no vtable makes one method. A runtime method a
// vtable holds names its slot by the last part of the path a builtins list gives it. Under
// `slot-likely`, a slot of a standard library interface a list names is named by the one member
// of it whose shape every function filling the slot has, and a slot by another slot of its type
// that holds the same function: likely readings, counted apart.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::Names;
use crate::gta6::script::ir::{FunctionKey, Kind, TypeKey};
use crate::gta6::script::program::{Program, SlotRow};
use crate::gta6::script::{Options, Pass, Project};

/// A virtual slot of one type.
type Place = (TypeKey, u32);

/// What [`derive`] named, by the way it was found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Derived {
    /// Places named that no list named, those of `runtime` and `standard` among them.
    pub named: usize,
    /// Places a runtime method a vtable holds named.
    pub runtime: usize,
    /// Places named by shape alone, a likely reading: the member of a standard library interface whose arguments and result fit every function filling the slot.
    pub standard: usize,
    /// Places named by a slot of their type that holds the same function: a likely reading.
    pub shared: usize,
    /// Places named as the one member of their shape no other slot of their standard interface is: a likely reading.
    pub left: usize,
    /// Places named by the order of their standard interface, which every slot of it named otherwise agrees with: a likely reading.
    pub ordered: usize,
    /// Lines of slots two names meet in, which name nothing more.
    pub refused: usize,
    /// Lines that hold two slots of one type, which name nothing more.
    pub crossed: usize,
    /// Layouts of instances of a generic type that are not the generic type's own: joined among themselves only.
    pub apart: usize,
}

impl Derived {
    /// The line of an exported file's header: what the code named of the slots of the program's own types.
    pub fn said(&self) -> String {
        let mut said = format!(
            "{} virtual slot(s) of this program's types named as the slot of a base, an interface \
             or a generic type they are one method with",
            self.named
        );
        if self.runtime > 0 {
            said.push_str(&format!(
                ", {} of them by a runtime method a vtable holds",
                self.runtime
            ));
        }
        if self.standard + self.shared + self.left + self.ordered > 0 {
            said.push_str(&format!(
                "; likely readings, off with --no slot-likely: {} by shape alone, the one member \
                 of a standard library interface whose count of arguments and whether it returns \
                 a value fit every function filling the slot, {} as another slot of their type \
                 that holds the same function is named, {} as the one member of their shape no \
                 other slot of their interface is, and {} by their interface's order, which every \
                 slot of it named so agrees with",
                self.standard, self.shared, self.left, self.ordered
            ));
        }
        said
    }
}

impl std::fmt::Display for Derived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} virtual slot(s) named as the slot of a base, an interface or a generic type they \
             are one method with, {} of them by a runtime method a vtable holds, {} by shape \
             alone, {} by another slot of their type holding the same function, {} as the one \
             member of their shape left and {} by their interface's order; {} line(s) of slots \
             left unnamed where two names meet, {} \
             where two slots of one type do; {} layout(s) of generic instances held apart from \
             their generic type",
            self.named,
            self.runtime,
            self.standard,
            self.shared,
            self.left,
            self.ordered,
            self.refused,
            self.crossed,
            self.apart
        )
    }
}

/// What [`derive`] named over all programs and of each program's own types.
#[derive(Clone, Debug, Default)]
pub struct Slots {
    pub all: Derived,
    /// By program hash: the places of the types each program states.
    pub programs: HashMap<u32, Derived>,
    /// Each place named, with how.
    pub places: HashMap<(TypeKey, u32), Grade>,
}

impl Slots {
    /// What was named of the types the program `program` states.
    pub fn of(&self, program: u32) -> Derived {
        self.programs.get(&program).copied().unwrap_or_default()
    }
}

/// The column names of [`table`], a names list of slots.
pub const TABLE_HEAD: &str = "owner_type_hash64\tslot\tname\tgrade";

/// Every slot `names` names as a names list of slots, sorted: the grade is `stated` for a list's or a record's name, `line` for one [`derive`] carried down a line, `shape` for one it read by shape alone.
pub fn table(names: &Names) -> String {
    let mut rows: Vec<_> = names.methods.iter().collect();
    rows.sort_unstable();
    let mut out = format!("{TABLE_HEAD}\n");
    for ((owner, slot), name) in rows {
        let grade = match names.slots.places.get(&(*owner, *slot)) {
            None => "stated",
            Some(Grade::Line | Grade::Runtime) => "line",
            Some(Grade::Shape) => "shape",
            Some(Grade::Function) => "function",
            Some(Grade::Left) => "left",
            Some(Grade::Order) => "order",
        };
        out.push_str(&format!("0x{:016X}\t{slot}\t{name}\t{grade}\n", owner.0));
    }
    out
}

/// The places that are one slot, by union.
#[derive(Default)]
struct Joined {
    at: HashMap<Place, usize>,
    up: Vec<usize>,
}

impl Joined {
    fn node(&mut self, place: Place) -> usize {
        let next = self.up.len();
        let n = *self.at.entry(place).or_insert(next);
        if n == next {
            self.up.push(next);
        }
        n
    }

    fn root(&mut self, mut n: usize) -> usize {
        while self.up[n] != n {
            self.up[n] = self.up[self.up[n]];
            n = self.up[n];
        }
        n
    }

    fn join(&mut self, a: Place, b: Place) {
        let (a, b) = (self.node(a), self.node(b));
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.up[a.max(b)] = a.min(b);
        }
    }
}

/// What a member of a standard interface gives back, as far as the kind of a function's result tells members apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gives {
    Nothing,
    Int,
    Bool,
    /// A value of the interface's type argument at this place.
    Argument(usize),
    /// An object of a type named `….KeyCollection`.
    Keys,
    /// An object of a type named `….ValueCollection`.
    Values,
    /// An object.
    Object,
}

/// An interface's members: a name, its arguments past the receiver, and what it gives back.
type Members = &'static [(&'static str, u32, Gives)];

/// The members of the standard library's generic interfaces, by the name a list gives the
/// interface in C#'s spelling: a name, its arguments past the receiver, and what it gives back.
// ⚠ Only the interface's own members, in the order their slots were measured to hold them:
// accessors first, then methods as Mono declares them, which is not the documented order of the
// two dictionaries. The order names a slot only where every slot of the interface named by
// other evidence is where it says (`Grade::Order`).
const STANDARD: [(&str, Members); 8] = [
    (
        "System.Collections.Generic.IEnumerable",
        &[("GetEnumerator", 0, Gives::Object)],
    ),
    (
        "System.Collections.Generic.IEnumerator",
        &[("get_Current", 0, Gives::Argument(0))],
    ),
    (
        "System.Collections.Generic.IReadOnlyCollection",
        &[("get_Count", 0, Gives::Int)],
    ),
    (
        "System.Collections.Generic.IReadOnlyList",
        &[("get_Item", 1, Gives::Argument(0))],
    ),
    (
        "System.Collections.Generic.ICollection",
        &[
            ("get_Count", 0, Gives::Int),
            ("get_IsReadOnly", 0, Gives::Bool),
            ("Add", 1, Gives::Nothing),
            ("Clear", 0, Gives::Nothing),
            ("Contains", 1, Gives::Bool),
            ("CopyTo", 2, Gives::Nothing),
            ("Remove", 1, Gives::Bool),
        ],
    ),
    (
        "System.Collections.Generic.IList",
        &[
            ("get_Item", 1, Gives::Argument(0)),
            ("set_Item", 2, Gives::Nothing),
            ("IndexOf", 1, Gives::Int),
            ("Insert", 2, Gives::Nothing),
            ("RemoveAt", 1, Gives::Nothing),
        ],
    ),
    (
        "System.Collections.Generic.IDictionary",
        &[
            ("get_Item", 1, Gives::Argument(1)),
            ("set_Item", 2, Gives::Nothing),
            ("get_Keys", 0, Gives::Keys),
            ("get_Values", 0, Gives::Values),
            ("Add", 2, Gives::Nothing),
            ("ContainsKey", 1, Gives::Bool),
            ("Remove", 1, Gives::Bool),
            ("TryGetValue", 2, Gives::Bool),
        ],
    ),
    (
        "System.Collections.Generic.IReadOnlyDictionary",
        &[
            ("get_Item", 1, Gives::Argument(1)),
            ("get_Keys", 0, Gives::Keys),
            ("get_Values", 0, Gives::Values),
            ("ContainsKey", 1, Gives::Bool),
            ("TryGetValue", 2, Gives::Bool),
        ],
    ),
];

/// What the kind of a function's result says of it, as [`Gives`] is told apart by.
// ⚠ An int and a truth are one here: telling them apart by a result's kind picked members that
// contradicted the member a unique shape named in two lines of the corpus.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    /// An integer or a truth.
    Scalar,
    /// An object, of the type named where the kind names one.
    Object(Option<TypeKey>),
    /// Nothing that tells.
    Unsure,
}

impl Seen {
    fn of(kind: &Kind) -> Seen {
        match kind {
            Kind::I8
            | Kind::I16
            | Kind::U16
            | Kind::I32
            | Kind::U32
            | Kind::I64
            | Kind::U64
            | Kind::Bool => Seen::Scalar,
            Kind::Object(ty) => Seen::Object(TypeKey::of_name(ty)),
            Kind::Pointer | Kind::String | Kind::Array(_) => Seen::Object(None),
            _ => Seen::Unsure,
        }
    }

    /// What a value of the type `ty` is seen as: an integer or a truth of the runtime by the name a list gives it, any object, else unsure.
    fn of_type(ty: TypeKey, names: &Names, project: &Project) -> Seen {
        match runtime_name(ty, names) {
            Some(name) if name == BOOLEAN || INTEGERS.contains(&name) => Seen::Scalar,
            Some(_) => Seen::Unsure,
            None => match project.types.get(&ty) {
                Some(facts) if !facts.is_value() => Seen::Object(None),
                _ => Seen::Unsure,
            },
        }
    }
}

/// The name a list gives the runtime's type `ty`; `None` for a type of the programs.
fn runtime_name(ty: TypeKey, names: &Names) -> Option<&str> {
    ty.builtin()?;
    Some(names.types.get(&ty.0).map_or("", String::as_str))
}

/// The runtime's truth, by the name the programs give it.
const BOOLEAN: &str = "System.Boolean";

/// The runtime's integers, by the names the programs give them.
const INTEGERS: [&str; 9] = [
    "System.SByte",
    "System.Byte",
    "System.Int16",
    "System.UInt16",
    "System.Char",
    "System.Int32",
    "System.UInt32",
    "System.Int64",
    "System.UInt64",
];

/// The runtime's types a value of which takes one cell, besides its integers and its truth.
const ONE_CELL: [&str; 4] = [
    "System.Object",
    "System.String",
    "System.Single",
    "System.Double",
];

/// Whether a member that gives `gives` can be the function whose result is seen as `seen`.
fn fits(
    gives: Gives,
    seen: &Seen,
    arguments: &[TypeKey],
    names: &Names,
    project: &Project,
) -> bool {
    let named = |ty: &Option<TypeKey>, end: &str| {
        ty.and_then(|ty| names.type_name(ty.0))
            .is_none_or(|name| name.ends_with(end))
    };
    match (gives, seen) {
        (_, Seen::Unsure) => true,
        (Gives::Int | Gives::Bool, Seen::Scalar) | (Gives::Object, Seen::Object(_)) => true,
        (Gives::Keys, Seen::Object(ty)) => named(ty, ".KeyCollection"),
        (Gives::Values, Seen::Object(ty)) => named(ty, ".ValueCollection"),
        (Gives::Argument(at), seen) => {
            let of = arguments
                .get(at)
                .map(|ty| Seen::of_type(*ty, names, project));
            match (of, seen) {
                (None | Some(Seen::Unsure), _) => true,
                (Some(Seen::Object(_)), Seen::Object(_)) => true,
                (Some(of), seen) => of == *seen,
            }
        }
        _ => false,
    }
}

/// What one type's own table states of its slots.
struct Table<'p> {
    program: &'p Program,
    vtable: &'p [SlotRow],
    /// Each interface the type implements, past its ancestors, with the slot its methods begin at.
    interfaces: Vec<(TypeKey, u32)>,
}

/// How a type lays out its slots: how many, and where each interface it implements past its ancestors begins.
type Layout = (u32, Vec<u32>);

impl Table<'_> {
    fn layout(&self) -> Layout {
        let firsts = self.interfaces.iter().map(|(_, first)| *first).collect();
        (self.vtable.len() as u32, firsts)
    }
}

/// Names each slot of the programs' types that a place of its line has a name for, where `slot-names` is on: the type's own and its bases', the interface slots it fills, and every instance of its generic type of the same layout.
pub fn derive<'p>(
    names: &mut Names,
    programs: impl IntoIterator<Item = &'p Program>,
    project: &Project,
    options: &Options,
) -> Derived {
    if !options.on(Pass::SlotNames) {
        return Derived::default();
    }
    let likely_on = options.on(Pass::SlotLikely);
    let mut tables: HashMap<TypeKey, Table<'p>> = HashMap::new();
    // The types each program states, for what its header says.
    let mut stating: Vec<(u32, Vec<TypeKey>)> = Vec::new();
    for program in programs {
        let mut stated = Vec::new();
        for (id, row) in (0u32..).zip(&program.types) {
            let Some(key) = project.type_key(program.program, id) else {
                continue;
            };
            stated.push(key);
            let listed = (row.interfaces.iter().zip(&row.first_slots))
                .filter_map(|(id, first)| Some((project.type_key(program.program, *id)?, *first)));
            let ancestors = ancestors(key, project);
            let interfaces = listed.filter(|(ty, _)| !ancestors.contains(ty)).collect();
            tables.entry(key).or_insert(Table {
                program,
                vtable: &row.vtable,
                interfaces,
            });
        }
        stating.push((program.program, stated));
    }
    let mut joined = Joined::default();
    // The slots of a runtime type: as many as any type directly under it holds of the runtime's
    // own methods before the slots of its interfaces.
    let mut runtime_len: BTreeMap<TypeKey, u32> = BTreeMap::new();
    let mut runtime: BTreeMap<Place, String> = BTreeMap::new();
    for (key, table) in &tables {
        let base = project.types.get(key).and_then(|facts| facts.base);
        let own_end = table.interfaces.iter().map(|(_, first)| *first).min();
        for (slot, row) in (0u32..).zip(table.vtable) {
            joined.node((*key, slot));
            let SlotRow::Builtin { ty, method, .. } = row else {
                continue;
            };
            let named = names
                .builtin(*ty, *method)
                .and_then(|path| path.rsplit('.').next());
            if let Some(name) = named.filter(|name| identifier(name)) {
                runtime.insert((*key, slot), name.to_owned());
            }
            let root = base.and_then(|b| Some((b, b.builtin()?)));
            let below = own_end.is_none_or(|end| slot < end);
            if let Some((root, _)) =
                root.filter(|(_, index)| below && (*ty == 0 || *ty == index & 0x7FFF_FFFF))
            {
                let len = runtime_len.entry(root).or_default();
                *len = (*len).max(slot + 1);
            }
        }
    }
    // The arguments and whether a value comes back of each function that fills an interface's
    // slot, and what the kind of its result says.
    let mut shapes: HashMap<Place, BTreeSet<Option<(u32, bool)>>> = HashMap::new();
    let mut results: HashMap<Place, Vec<Seen>> = HashMap::new();
    let mut instances: BTreeMap<TypeKey, BTreeMap<Layout, BTreeSet<TypeKey>>> = BTreeMap::new();
    let mut derived = Derived::default();
    for (key, table) in &tables {
        let len = table.vtable.len() as u32;
        let facts = project.types.get(key);
        if let Some(base) = facts.and_then(|facts| facts.base) {
            let held = match tables.get(&base) {
                Some(base) => base.vtable.len() as u32,
                None => runtime_len.get(&base).copied().unwrap_or(0),
            };
            for slot in 0..held.min(len) {
                joined.join((*key, slot), (base, slot));
            }
        }
        // ⚠ An interface's table holds as many slots as it has methods, each empty: one that
        // extends another fills none of them.
        let fills = table.vtable.iter().any(|row| *row != SlotRow::Empty);
        for (interface, first) in table.interfaces.iter().filter(|_| fills) {
            for slot in 0..interface_slots(*interface, &tables, names) {
                if first + slot >= len {
                    break;
                }
                joined.join((*key, first + slot), (*interface, slot));
                // A runtime method in the slot is no function of the script's to measure.
                let filled = table.vtable.get((first + slot) as usize);
                if let Some(shape) = filled.and_then(|row| shape(row, table.program, project)) {
                    let seen = shape
                        .as_ref()
                        .map_or(Seen::Unsure, |(_, _, seen)| seen.clone());
                    results.entry((*interface, slot)).or_default().push(seen);
                    let shape = shape.map(|(args, value, _)| (args, value));
                    shapes.entry((*interface, slot)).or_default().insert(shape);
                }
            }
        }
        if let Some((of, _)) = facts.and_then(|facts| facts.generic.as_ref()) {
            let laid = instances.entry(*of).or_default();
            laid.entry(table.layout()).or_default().insert(*key);
        }
    }
    // ⚠ Instances of one generic type need not be laid out alike: one may hold slots of its own
    // before its interfaces. Only instances of one layout share their slots, and the generic type
    // itself only with those of its own layout, or with all where it states no slot and they
    // have one layout.
    for (of, layouts) in &instances {
        let own = (tables.get(of))
            .filter(|g| !g.vtable.is_empty())
            .map(Table::layout);
        for (layout, keys) in layouts {
            let with_definition = match &own {
                Some(own) => own == layout,
                None => layouts.len() == 1,
            };
            derived.apart += usize::from(!with_definition);
            let mut each = keys.iter();
            let Some(first) = each.next() else {
                continue;
            };
            for slot in 0..layout.0 {
                if with_definition {
                    joined.join((*first, slot), (*of, slot));
                }
                for key in each.clone() {
                    joined.join((*key, slot), (*first, slot));
                }
            }
        }
    }
    // What a member's one shape names, and what the kind of the results picks of twins of one
    // shape: the second only names a line nothing else names, and two such picks name nothing.
    let mut standard: BTreeMap<Place, &'static str> = BTreeMap::new();
    let mut picked: BTreeMap<Place, &'static str> = BTreeMap::new();
    let filled: BTreeSet<TypeKey> = shapes.keys().map(|(ty, _)| *ty).collect();
    // The slots of one shape of each interface, where as many as its members of that shape.
    let mut kinds: Vec<(Vec<Place>, Vec<&'static str>)> = Vec::new();
    // Each standard interface's slots in order, with whether each one's shape is its member's.
    let mut orders: Vec<(Vec<Place>, Vec<&'static str>, Vec<bool>)> = Vec::new();
    for key in filled.iter().filter(|_| likely_on) {
        let Some((members, arguments)) = members(*key, names, project) else {
            continue;
        };
        if interface_slots(*key, &tables, names) != members.len() as u32 {
            continue;
        }
        let mut slots_of: BTreeMap<(u32, bool), Vec<Place>> = BTreeMap::new();
        let mut members_of: BTreeMap<(u32, bool), Vec<&'static str>> = BTreeMap::new();
        for member in members.iter() {
            let of = (member.1, member.2 != Gives::Nothing);
            members_of.entry(of).or_default().push(member.0);
        }
        for slot in 0..members.len() as u32 {
            let Some(&Some((args, value))) = (shapes.get(&(*key, slot))).and_then(only) else {
                continue;
            };
            slots_of
                .entry((args, value))
                .or_default()
                .push((*key, slot));
            let shaped: Vec<_> = (members.iter())
                .filter(|m| (m.1, m.2 != Gives::Nothing) == (args, value))
                .collect();
            // Of members of one shape, the one every result's kind can be, where one tells.
            let seen = results.get(&(*key, slot)).map_or(&[][..], Vec::as_slice);
            let told = seen.iter().any(|seen| *seen != Seen::Unsure);
            let fitting: Vec<_> = (shaped.iter())
                .filter(|m| seen.iter().all(|s| fits(m.2, s, arguments, names, project)))
                .collect();
            match (shaped.as_slice(), fitting.as_slice()) {
                ([one], _) => {
                    standard.insert((*key, slot), one.0);
                }
                (_, [one]) if told => {
                    picked.insert((*key, slot), one.0);
                }
                _ => {}
            }
        }
        for (of, slots) in slots_of {
            let twins = members_of.remove(&of).unwrap_or_default();
            if twins.len() > 1 && twins.len() == slots.len() {
                kinds.push((slots, twins));
            }
        }
        let fit = |(slot, member): (u32, &(&str, u32, Gives))| {
            let held = (shapes.get(&(*key, slot))).and_then(only);
            held == Some(&Some((member.1, member.2 != Gives::Nothing)))
        };
        let places = (0..members.len() as u32).map(|slot| (*key, slot)).collect();
        let fits = (0u32..).zip(members.iter()).map(fit).collect();
        orders.push((places, members.iter().map(|m| m.0).collect(), fits));
    }
    // The names each line holds: a list's, and the runtime's.
    let mut listed: HashMap<usize, BTreeSet<String>> = HashMap::new();
    let mut ran: HashMap<usize, BTreeSet<String>> = HashMap::new();
    let mut stated: HashMap<usize, BTreeSet<String>> = HashMap::new();
    let mut picks: HashMap<usize, BTreeSet<String>> = HashMap::new();
    let mut places: Vec<(Place, usize)> = joined.at.iter().map(|(p, n)| (*p, *n)).collect();
    places.sort_unstable();
    for (place, n) in &places {
        let root = joined.root(*n);
        if let Some(name) = names.method(place.0, place.1) {
            listed.entry(root).or_default().insert(name.to_owned());
        }
        if let Some(name) = runtime.get(place) {
            ran.entry(root).or_default().insert(name.clone());
        }
        if let Some(name) = standard.get(place) {
            stated.entry(root).or_default().insert((*name).to_owned());
        }
        if let Some(name) = picked.get(place) {
            picks.entry(root).or_default().insert((*name).to_owned());
        }
    }
    // A line that holds two slots of one type joined two methods.
    let mut first_of: HashMap<(usize, TypeKey), u32> = HashMap::new();
    let mut crossed: HashSet<usize> = HashSet::new();
    for (place, n) in &places {
        let root = joined.root(*n);
        let slot = *first_of.entry((root, place.0)).or_insert(place.1);
        if slot != place.1 {
            crossed.insert(root);
        }
    }
    derived.crossed = crossed.len();
    let root_of: HashMap<Place, usize> = (places.iter())
        .map(|(place, n)| (*place, joined.root(*n)))
        .collect();
    // The one name each line has, and how it came by it.
    let mut lines: HashMap<usize, (String, Grade)> = HashMap::new();
    let mut closed = crossed;
    let roots: BTreeSet<usize> = (root_of.values().copied())
        .filter(|root| !closed.contains(root))
        .collect();
    for root in roots {
        let mut all = listed.get(&root).cloned().unwrap_or_default();
        all.extend(ran.get(&root).into_iter().flatten().cloned());
        all.extend(stated.get(&root).into_iter().flatten().cloned());
        let grade = match (listed.contains_key(&root), ran.contains_key(&root)) {
            (true, _) => Grade::Line,
            (false, true) => Grade::Runtime,
            (false, false) => Grade::Shape,
        };
        if all.is_empty() {
            all = picks.get(&root).cloned().unwrap_or_default();
        }
        if all.len() > 1 {
            derived.refused += 1;
            closed.insert(root);
        }
        if let Some(one) = only(&all) {
            lines.insert(root, (one.clone(), grade));
        }
    }
    if likely_on {
        let roots = |slots: &[Place]| -> Option<Vec<usize>> {
            slots
                .iter()
                .map(|place| root_of.get(place).copied())
                .collect()
        };
        let kinds: Vec<(Vec<usize>, Vec<&str>)> = (kinds.into_iter())
            .filter_map(|(slots, twins)| Some((roots(&slots)?, twins)))
            .collect();
        let orders: Vec<Order> = (orders.into_iter())
            .filter_map(|(slots, members, fits)| Some((roots(&slots)?, members, fits)))
            .collect();
        let held = Held {
            kinds: &kinds,
            orders: &orders,
        };
        shared(&tables, &root_of, held, &mut lines, &closed, names);
    }
    let mut by_place: HashMap<Place, Grade> = HashMap::new();
    for (place, root) in &root_of {
        let Some((name, grade)) = lines.get(root) else {
            continue;
        };
        if names.method(place.0, place.1).is_some() {
            continue;
        }
        names.methods.insert(*place, name.clone());
        by_place.insert(*place, *grade);
    }
    let count = |into: &mut Derived, grade: Grade| {
        into.named += 1;
        into.runtime += usize::from(grade == Grade::Runtime);
        into.standard += usize::from(grade == Grade::Shape);
        into.shared += usize::from(grade == Grade::Function);
        into.left += usize::from(grade == Grade::Left);
        into.ordered += usize::from(grade == Grade::Order);
    };
    let mut by_type: HashMap<TypeKey, Vec<Grade>> = HashMap::new();
    for ((ty, _), how) in &by_place {
        count(&mut derived, *how);
        by_type.entry(*ty).or_default().push(*how);
    }
    let mut programs = HashMap::new();
    for (program, stated) in stating {
        let mut of: Derived = Derived::default();
        let mut seen = HashSet::new();
        for key in stated.into_iter().filter(|key| seen.insert(*key)) {
            for how in by_type.get(&key).into_iter().flatten() {
                count(&mut of, *how);
            }
        }
        if of.named > 0 {
            programs.insert(program, of);
        }
    }
    // The grades of the places a table of slots read back named stay beside those derived now.
    let mut places = std::mem::take(&mut names.slots.places);
    places.extend(by_place);
    names.slots = Slots {
        all: derived,
        programs,
        places,
    };
    derived
}

/// A standard interface's lines in order, its members in that order, and whether each line's shape is its member's.
type Order<'a> = (Vec<usize>, Vec<&'a str>, Vec<bool>);

/// What [`shared`] holds of the standard interfaces: the lines of twins of one shape with their members, and each interface in order.
#[derive(Clone, Copy)]
struct Held<'a> {
    kinds: &'a [(Vec<usize>, Vec<&'a str>)],
    orders: &'a [Order<'a>],
}

impl Grade {
    /// The grade a row of [`table`] states: `None` for a list's or a record's name, and an outer `None` for a word no grade is, which another table of slots may hold there.
    pub fn of_table(word: &str) -> Option<Option<Grade>> {
        Some(Some(match word {
            "" | "stated" => return Some(None),
            "line" => Grade::Line,
            "shape" => Grade::Shape,
            "function" => Grade::Function,
            "left" => Grade::Left,
            "order" => Grade::Order,
            _ => return None,
        }))
    }

    /// Whether a name of this grade is a likely reading, which `slot-likely` writes.
    pub fn likely(self) -> bool {
        !matches!(self, Grade::Line | Grade::Runtime)
    }
}

/// How a line came by the name [`derive`] gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    /// A list's name, or a record's, down the line.
    Line,
    /// The name a builtins list gives a runtime method a vtable holds.
    Runtime,
    /// The one member of a standard library interface whose shape fits: a likely reading.
    Shape,
    /// The name of a slot of one type that holds the same function: a likely reading.
    Function,
    /// The one member of its shape no other slot of its standard interface is: a likely reading.
    Left,
    /// The member a standard interface's order puts at the slot, where every other slot named agrees: a likely reading.
    Order,
}

/// Names each line no name reaches that a slot of some type is on, where every other slot of that type holding the same function is on a line of one name, and the one slot of a standard interface's twins of one shape whose other twins are named: in rounds, until a round names nothing.
// ⚠ One function in two slots is two methods where the code of two was folded into one: a line
// two such names reach, or one that would leave two slots of one interface with one name, takes
// none, and a line two names meet in or one that holds two slots of a type takes none.
fn shared(
    tables: &HashMap<TypeKey, Table<'_>>,
    root_of: &HashMap<Place, usize>,
    held: Held<'_>,
    lines: &mut HashMap<usize, (String, Grade)>,
    closed: &HashSet<usize>,
    names: &Names,
) {
    // The slots of each type that one function fills, where it fills two or more.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (key, table) in tables {
        let mut by: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (slot, row) in (0u32..).zip(table.vtable) {
            if let (SlotRow::Function { import, at, .. }, Some(root)) =
                (row, root_of.get(&(*key, slot)))
            {
                by.entry((*import, *at)).or_default().push(*root);
            }
        }
        groups.extend(by.into_values().filter(|roots| roots.len() > 1));
    }
    // The lines each interface's slots are on, to hold the names of an interface apart.
    let interfaces: Vec<Vec<usize>> = (root_of.keys().map(|(ty, _)| *ty))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|ty| match tables.get(ty) {
            Some(own) => own.vtable.iter().all(|row| *row == SlotRow::Empty),
            None => ty.builtin().is_some(),
        })
        .map(|ty| {
            (0..interface_slots(ty, tables, names))
                .filter_map(|slot| root_of.get(&(ty, slot)).copied())
                .collect()
        })
        .collect();
    for _ in 0..16 {
        let mut votes: HashMap<usize, BTreeSet<String>> = HashMap::new();
        for roots in &groups {
            let held: BTreeSet<&String> = roots
                .iter()
                .filter_map(|r| lines.get(r))
                .map(|l| &l.0)
                .collect();
            let Some(name) = only(&held) else {
                continue;
            };
            for root in roots
                .iter()
                .filter(|r| !lines.contains_key(r) && !closed.contains(r))
            {
                votes.entry(*root).or_default().insert((*name).clone());
            }
        }
        let mut fresh: HashMap<usize, (String, Grade)> = (votes.into_iter())
            .filter_map(|(root, said)| Some((root, (only(&said)?.clone(), Grade::Function))))
            .collect();
        // Of twins of one shape, the one member left where every other slot of them is named by another.
        for (roots, twins) in held.kinds {
            let name = |root: &usize| {
                fresh
                    .get(root)
                    .or_else(|| lines.get(root))
                    .map(|l| l.0.as_str())
            };
            let held: BTreeSet<&str> = roots.iter().filter_map(name).collect();
            let open: Vec<usize> = (roots.iter().copied())
                .filter(|root| name(root).is_none() && !closed.contains(root))
                .collect();
            let left: Vec<&&str> = twins.iter().filter(|twin| !held.contains(**twin)).collect();
            let members = held.iter().all(|name| twins.contains(name));
            if let ([root], [twin], true) = (open.as_slice(), left.as_slice(), members) {
                if held.len() + 1 == roots.len() {
                    fresh.insert(*root, ((**twin).to_owned(), Grade::Left));
                }
            }
        }
        // Where nothing else names more: a standard interface's slots in its order, where at least
        // half of them are named so by other evidence and none otherwise.
        if fresh.is_empty() {
            for (roots, members, fits) in held.orders {
                let named: Vec<Option<&str>> = (roots.iter())
                    .map(|root| lines.get(root).map(|l| l.0.as_str()))
                    .collect();
                let agree = (named.iter().zip(members)).all(|(n, m)| n.is_none_or(|n| n == *m));
                if !agree || named.iter().flatten().count() * 2 < roots.len() {
                    continue;
                }
                for (at, root) in roots.iter().enumerate() {
                    if named[at].is_none() && fits[at] && !closed.contains(root) {
                        fresh.insert(*root, (members[at].to_owned(), Grade::Order));
                    }
                }
            }
        }
        for slots in &interfaces {
            let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
            for root in slots {
                let name = fresh.get(root).or_else(|| lines.get(root)).map(|l| &l.0);
                if let Some(name) = name {
                    by_name.entry(name.as_str()).or_default().push(*root);
                }
            }
            let twice: Vec<usize> = (by_name.into_values())
                .filter(|roots| roots.len() > 1)
                .flatten()
                .collect();
            for root in twice {
                fresh.remove(&root);
            }
        }
        if fresh.is_empty() {
            break;
        }
        lines.extend(fresh);
    }
}

/// The one element of a set of one.
fn only<T>(set: &BTreeSet<T>) -> Option<&T> {
    let mut each = set.iter();
    match (each.next(), each.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

/// The arguments past the receiver, whether a value comes back and what its kind says, of the function a slot holds, where each argument takes one cell: `Some(None)` where the project states no signature of it, `None` where the slot holds no function of a program.
fn shape(row: &SlotRow, program: &Program, project: &Project) -> Option<Option<(u32, bool, Seen)>> {
    let SlotRow::Function { import, at, .. } = row else {
        return None;
    };
    let key = program
        .imported(*import)
        .map(|of| FunctionKey::new(of, *at));
    let signature = key.and_then(|key| project.signatures.get(&key));
    Some(signature.and_then(|signature| {
        let cells: u32 = signature.params.iter().map(|p| p.cells).sum();
        let seen = Seen::of(&signature.result);
        Some((cells.checked_sub(1)?, signature.returns > 0, seen))
    }))
}

/// The runtime's own interfaces the programs implement, by the name a list gives each, as [`STANDARD`] holds them: their slots are in no program's table.
// ⚠ In the ordinal order of their names, which is where their slots were measured to hold them:
// MoveNext, Reset, get_Current by every call through them, and the slots of IList and IDictionary
// that functions shared with named slots name.
const RUNTIME: [(&str, Members); 9] = [
    ("System.IDisposable", &[("Dispose", 0, Gives::Nothing)]),
    (
        "System.Runtime.CompilerServices.IAsyncStateMachine",
        &[
            ("MoveNext", 0, Gives::Nothing),
            ("SetStateMachine", 1, Gives::Nothing),
        ],
    ),
    ("System.IComparable", &[("CompareTo", 1, Gives::Int)]),
    (
        "System.Collections.IEnumerable",
        &[("GetEnumerator", 0, Gives::Object)],
    ),
    (
        "System.Collections.IEnumerator",
        &[
            ("MoveNext", 0, Gives::Bool),
            ("get_Current", 0, Gives::Object),
            ("Reset", 0, Gives::Nothing),
        ],
    ),
    (
        "System.Collections.ICollection",
        &[
            ("CopyTo", 2, Gives::Nothing),
            ("get_Count", 0, Gives::Int),
            ("get_IsSynchronized", 0, Gives::Bool),
            ("get_SyncRoot", 0, Gives::Object),
        ],
    ),
    (
        "System.Collections.IDictionaryEnumerator",
        &[
            ("get_Entry", 0, Gives::Object),
            ("get_Key", 0, Gives::Object),
            ("get_Value", 0, Gives::Object),
        ],
    ),
    (
        "System.Collections.IList",
        &[
            ("Add", 1, Gives::Int),
            ("Clear", 0, Gives::Nothing),
            ("Contains", 1, Gives::Bool),
            ("IndexOf", 1, Gives::Int),
            ("Insert", 2, Gives::Nothing),
            ("Remove", 1, Gives::Nothing),
            ("RemoveAt", 1, Gives::Nothing),
            ("get_IsFixedSize", 0, Gives::Bool),
            ("get_IsReadOnly", 0, Gives::Bool),
            ("get_Item", 1, Gives::Object),
            ("set_Item", 2, Gives::Nothing),
        ],
    ),
    (
        "System.Collections.IDictionary",
        &[
            ("Add", 2, Gives::Nothing),
            ("Clear", 0, Gives::Nothing),
            ("Contains", 1, Gives::Bool),
            ("GetEnumerator", 0, Gives::Object),
            ("Remove", 1, Gives::Nothing),
            ("get_IsFixedSize", 0, Gives::Bool),
            ("get_IsReadOnly", 0, Gives::Bool),
            ("get_Item", 1, Gives::Object),
            ("get_Keys", 0, Gives::Object),
            ("get_Values", 0, Gives::Object),
            ("set_Item", 2, Gives::Nothing),
        ],
    ),
];

/// How many slots an interface holds: as its own table states, else as many as the runtime's interface a list names it has members.
fn interface_slots(ty: TypeKey, tables: &HashMap<TypeKey, Table<'_>>, names: &Names) -> u32 {
    if let Some(own) = tables.get(&ty) {
        return own.vtable.len() as u32;
    }
    let runtime =
        runtime_name(ty, names).and_then(|name| RUNTIME.iter().find(|(of, _)| *of == name));
    runtime.map_or(0, |(_, members)| members.len() as u32)
}

/// The members of the standard library interface `ty` is, or is an instance of with its type arguments, where a list names it so and each of its type arguments takes one cell.
// ⚠ An argument of more cells would take more than one cell of a call: the shapes would not
// count arguments.
fn members<'p>(
    ty: TypeKey,
    names: &Names,
    project: &'p Project,
) -> Option<(Members, &'p [TypeKey])> {
    if let Some(name) = runtime_name(ty, names) {
        let (_, members) = RUNTIME.iter().find(|(of, _)| *of == name)?;
        return Some((*members, &[]));
    }
    // `Name<A, B>`, and never a type nested in one, `Name<A, B>.Inner`.
    let (definition, arguments) = names.type_name(ty.0)?.split_once('<')?;
    if !arguments.ends_with('>') {
        return None;
    }
    let (_, members) = STANDARD.iter().find(|(of, _)| *of == definition)?;
    let (_, arguments) = project.types.get(&ty)?.generic.as_ref()?;
    // A runtime type takes one cell only where a list names it as one that does.
    let one_cell = |arg: &TypeKey| match (runtime_name(*arg, names), project.types.get(arg)) {
        (Some(name), _) => name == BOOLEAN || INTEGERS.contains(&name) || ONE_CELL.contains(&name),
        (None, Some(facts)) => !facts.is_value() || facts.byte_size <= 8,
        (None, None) => false,
    };
    arguments
        .iter()
        .all(one_cell)
        .then_some((*members, arguments.as_slice()))
}

/// The bases of `key`, nearest first.
fn ancestors(key: TypeKey, project: &Project) -> BTreeSet<TypeKey> {
    let mut held = BTreeSet::new();
    let mut at = key;
    for _ in 0..64 {
        let Some(base) = project.types.get(&at).and_then(|facts| facts.base) else {
            break;
        };
        if !held.insert(base) {
            break;
        }
        at = base;
    }
    held
}

fn identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
#[path = "names_slots_tests.rs"]
mod tests;
