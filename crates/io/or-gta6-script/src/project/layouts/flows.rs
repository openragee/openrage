//! The ways into the reference fields of the project's classes, as the second reading sees them,
//! and the least typing of those fields every one of them agrees with.

// A store, a copy of bytes or an address handed on is noted with what its base is made of: an
// object of a type the reading proves, a parameter as its caller handed it, a field of what
// another such base refers to, or the result of a call. Once the project is settled each base is
// read as the project types it, a field's by what the stores into that field put, from no
// object at all up, until nothing changes: a field is then of the nearest type every object any
// store may put in it is of, where no store through a base of no type may write it.

use std::collections::{BTreeMap, BTreeSet};

use super::{declarer, holder, object_of, waits, Project, MAX_BASES};
use crate::ir::{FunctionKey, Kind, TypeKey};
use crate::project::{signatures, FieldFacts, TypeFacts};

/// The fields one origin may be loaded through, one after another.
pub(super) const CHAIN: usize = 4;
/// The origins one value may be made of, past which it is made of anything.
pub(super) const UNION: usize = 8;
/// The passes [`solve`] takes at most; past them no field is typed by its stores.
const PASSES: usize = 64;

/// What a reference read in a second reading is made of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// An object of the type the reading proves, or of one under it.
    Typed(TypeKey),
    /// An array of the script type's values held in place, of so many cells each, or of its objects where none.
    Array(TypeKey, u32),
    Null,
    /// The parameter cell as the caller handed it.
    Param(u32),
    /// The eight bytes at the offset of what the origin refers to.
    Field(Box<Origin>, u32),
    /// An element read whole from the array the origin refers to.
    Element(Box<Origin>),
    /// The one cell a call of the function hands back.
    Result(FunctionKey),
    /// What the reading says nothing of.
    Any,
}

impl Origin {
    /// The fields loaded one after another under it.
    pub(super) fn depth(&self) -> usize {
        match self {
            Origin::Field(of, _) | Origin::Element(of) => 1 + of.depth(),
            _ => 0,
        }
    }
}

/// What a way into a field does there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    /// Stores a reference made of one of these; none is null alone, `None` anything.
    Store(Option<Vec<Origin>>),
    /// Writes these many bytes that are no reference store over what may be a reference.
    Cover(u32),
    /// Hands the address on, through which anything may be written past it.
    Lend,
}

/// One way into a field, as a function's code takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub function: FunctionKey,
    pub base: Origin,
    /// The offset from the base; `u32::MAX` where it is moved by what is no constant.
    pub offset: u32,
    pub does: Does,
}

/// What a reference is, as far as the stores seen so far say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Val {
    /// No object reaches it yet: null, or nothing at all.
    None,
    /// Objects of the type, or of types under it.
    Of(TypeKey),
    /// Arrays of the script type's values of so many cells, or of its objects where none.
    Array(TypeKey, u32),
    /// The address of a value held in place: in a frame, an element or an object's field, whose address a lending made; holds its script value type when known.
    Place(Option<TypeKey>),
    /// Anything.
    Any,
}

impl Val {
    /// The kind of a field that holds what this is: an object of a type or an array, where it is one.
    fn kind(self) -> Option<Kind> {
        let element = match self {
            Val::Of(ty) => return Some(Kind::Object(ty.to_string())),
            Val::Array(of, 0) => Kind::Object(of.to_string()),
            Val::Array(of, cells) => Kind::Value {
                ty: of.to_string(),
                cells,
            },
            Val::None | Val::Place(_) | Val::Any => return None,
        };
        Some(Kind::Array(Box::new(element)))
    }
}

/// The nearest script class every object of `a` and of `b` is, whichever is given first.
fn join(project: &Project, a: Val, b: Val) -> Val {
    match (a, b) {
        (Val::None, other) | (other, Val::None) => other,
        (Val::Any, _) | (_, Val::Any) => Val::Any,
        (Val::Of(a), Val::Of(b)) if a == b => Val::Of(a),
        (Val::Array(a, n), Val::Array(b, m)) if a == b && n == m => Val::Array(a, n),
        (Val::Array(..) | Val::Place(_), _) | (_, Val::Array(..) | Val::Place(_)) => Val::Any,
        (Val::Of(a), Val::Of(b)) => {
            // ⚠ Each side's bases are walked: an interface lies on no class's chain of bases,
            // yet the class is one.
            let nearest = match (above(project, a, b), above(project, b, a)) {
                (Some(x), Some(y)) if x == y || project.is_a(x, y) => Some(x),
                (Some(x), Some(y)) if project.is_a(y, x) => Some(y),
                (Some(_), Some(_)) => None,
                (one, other) => one.or(other),
            };
            let nearest = nearest.and_then(|ty| object_of(project, &Kind::Object(ty.to_string())));
            nearest.map_or(Val::Any, Val::Of)
        }
    }
}

/// The nearest of `a` and the script types it derives from that `b` is one of.
fn above(project: &Project, a: TypeKey, b: TypeKey) -> Option<TypeKey> {
    let mut at = Some(a);
    for _ in 0..MAX_BASES {
        let ty = at?;
        if ty.builtin().is_some() || waits(ty) {
            return None;
        }
        if project.is_a(b, ty) {
            return Some(ty);
        }
        at = project.types.get(&ty).and_then(|facts| facts.base);
    }
    None
}

/// The join of every value of `vals`, taken in one order whatever order they were found in.
fn joined(project: &Project, vals: &BTreeSet<Val>) -> Val {
    vals.iter()
        .fold(Val::None, |held, val| join(project, held, *val))
}

/// The ways into the fields at one pass: offsets written through a base of no type, the lowest offsets addresses are handed on at, and what is put in each field.
#[derive(Default)]
struct Pass {
    /// Offsets of objects stores or copies through a base of no known type write; `u32::MAX` for any.
    blind: BTreeSet<u32>,
    /// The lowest offset an address of a base of no known type is handed on at.
    lent_low: Option<u32>,
    /// The lowest offset an address is handed on at, by the type that declares a field there.
    lent_by: BTreeMap<TypeKey, u32>,
    /// What the stores into each field put, by the type that declares it; `Any` also for one a copy lies over.
    put: BTreeMap<(TypeKey, u32), BTreeSet<Val>>,
    /// What the stores through a base of no known type put at each offset, where what they put is known; `u32::MAX` for those at an offset no constant gives.
    blind_put: BTreeMap<u32, BTreeSet<Val>>,
    /// The script class types stored into class and value-type reference fields (for `holder` when reached through).
    flow_held: ValueHeld,
}

/// One reading of the flows against a settled project and what the fields hold so far.
struct Reader<'a> {
    project: &'a Project,
    /// The fields typed by calls on what they hold: of that type whatever is stored.
    called: &'a BTreeMap<(TypeKey, u32), TypeKey>,
    held: &'a BTreeMap<(TypeKey, u32), Val>,
    /// Fields resolved by `holder` from `initial_held`, `flow_held`, and `reached` on prior passes.
    reached_held: &'a BTreeMap<(TypeKey, u32), TypeKey>,
}

impl Reader<'_> {
    fn origin(&self, function: &FunctionKey, origin: &Origin) -> Val {
        let project = self.project;
        // ⚠ A generic type itself is no type an object is made of: code that goes through one
        // may go through any instance of it.
        let object = |kind: &Kind| {
            let value = match kind {
                Kind::Object(name) => TypeKey::of_name(name).and_then(|key| {
                    project
                        .types
                        .get(&key)
                        .is_some_and(TypeFacts::is_value)
                        .then_some(key)
                }),
                _ => None,
            };
            if let Some(key) = value {
                let script = (key.builtin().is_none() && !waits(key)).then_some(key);
                return Val::Place(script);
            }
            let key = object_of(project, kind);
            let open = key
                .and_then(|key| project.types.get(&key))
                .is_some_and(|f| f.parameters > 0);
            match key {
                Some(key) if !open => Val::Of(key),
                _ => Val::Any,
            }
        };
        match origin {
            Origin::Typed(ty) => object(&Kind::Object(ty.to_string())),
            Origin::Null => Val::None,
            Origin::Any => Val::Any,
            Origin::Array(of, cells) => Val::Array(*of, *cells),
            Origin::Element(of) => match self.origin(function, of) {
                Val::None => Val::None,
                Val::Array(of, 0) => object(&Kind::Object(of.to_string())),
                _ => Val::Any,
            },
            Origin::Param(cell) => {
                let member = project.members.get(function).filter(|m| !m.is_static);
                if let (0, Some(member)) = (*cell, member) {
                    return object(&Kind::Object(member.owner.to_string()));
                }
                let param = project.signatures.get(function).and_then(|held| {
                    let n = signatures::param_at(held, *cell)?;
                    held.params.get(n).filter(|param| param.cells == 1)
                });
                param.map_or(Val::Any, |param| object(&param.kind))
            }
            Origin::Result(key) => {
                let held = project.signatures.get(key);
                let held = held.filter(|held| signatures::settled(held) && held.returns == 1);
                held.map_or(Val::Any, |held| object(&held.result))
            }
            Origin::Field(of, offset) => match self.origin(function, of) {
                Val::None => Val::None,
                Val::Any | Val::Array(..) | Val::Place(None) => Val::Any,
                Val::Of(ty) | Val::Place(Some(ty))
                    if project.types.get(&ty).is_some_and(|f| f.parameters > 0) =>
                {
                    Val::Any
                }
                Val::Of(ty) => {
                    let row = FieldFacts {
                        offset: *offset,
                        bytes: 8,
                        kind: Kind::Pointer,
                    };
                    let Some(owner) = declarer(&project.types, ty, &row) else {
                        return Val::Any;
                    };
                    if let Some(called) = self.called.get(&(owner, *offset)) {
                        return Val::Of(*called);
                    }
                    match self.held.get(&(owner, *offset)).copied() {
                        Some(Val::Any) | None => self
                            .reached_held
                            .get(&(owner, *offset))
                            .copied()
                            .map_or(Val::Any, Val::Of),
                        Some(Val::None) => self
                            .reached_held
                            .get(&(owner, *offset))
                            .copied()
                            .map_or(Val::None, Val::Of),
                        Some(val) => val,
                    }
                }
                Val::Place(Some(ty)) => {
                    let row = FieldFacts {
                        offset: *offset,
                        bytes: 8,
                        kind: Kind::Pointer,
                    };
                    let Some(owner) = declarer(&project.types, ty, &row) else {
                        return Val::Any;
                    };
                    if let Some(called) = self.called.get(&(owner, *offset)) {
                        return Val::Of(*called);
                    }
                    self.reached_held
                        .get(&(owner, *offset))
                        .copied()
                        .map_or(Val::Any, Val::Of)
                }
            },
        }
    }

    /// What a store puts: the nearest type of what its value may be made of.
    fn put(&self, function: &FunctionKey, values: &Option<Vec<Origin>>) -> Val {
        match values {
            None => Val::Any,
            Some(values) => {
                let vals = values.iter().map(|value| self.origin(function, value));
                joined(self.project, &vals.collect())
            }
        }
    }

    fn pass(&self, flows: &[Flow]) -> Pass {
        let mut pass = Pass::default();
        let places = &self.project.rows.calls.places;
        for flow in flows {
            let base = self.origin(&flow.function, &flow.base);
            let at = flow.offset;
            // ⚠ A static function handed the address of a value held in place stores into that
            // value's field: one more type the field may hold, whatever else the base may be.
            if let (Origin::Param(cell), Does::Store(Some(values)), true) =
                (&flow.base, &flow.does, at != u32::MAX)
            {
                let row = FieldFacts {
                    offset: at,
                    bytes: 8,
                    kind: Kind::Unknown,
                };
                let handed = places.get(&(flow.function, *cell)).into_iter().flatten();
                let untyped = matches!(base, Val::Any);
                for ty in handed.filter(|_| untyped) {
                    let Some(owner) = declarer(&self.project.types, *ty, &row) else {
                        continue;
                    };
                    for value in values {
                        if let Val::Of(rhs) = self.origin(&flow.function, value) {
                            pass.flow_held.entry((owner, at)).or_default().insert(rhs);
                        }
                    }
                }
            }
            match (base, &flow.does) {
                (Val::None, _) => {}
                // An array's elements are written as elements, through what no field is.
                (Val::Array(..), _) => {}
                // A value held in place is no class field (so never feeds `blind`), but a reference
                // store into a known script value type records the stored class types for `holder`.
                (Val::Place(Some(ty)), Does::Store(Some(values))) if at != u32::MAX => {
                    let row = FieldFacts {
                        offset: at,
                        bytes: 8,
                        kind: Kind::Unknown,
                    };
                    if let Some(owner) = declarer(&self.project.types, ty, &row) {
                        for value in values {
                            if let Val::Of(rhs) = self.origin(&flow.function, value) {
                                pass.flow_held.entry((owner, at)).or_default().insert(rhs);
                            }
                        }
                    }
                }
                (Val::Place(_), _) => {}
                // ⚠ It may write the field at its offset of any type: null there changes nothing,
                // an object of a type is one more every such field may hold.
                (Val::Any, Does::Store(values)) => match self.put(&flow.function, values) {
                    Val::None => {}
                    Val::Any => {
                        pass.blind.insert(at);
                    }
                    put => {
                        pass.blind_put.entry(at).or_default().insert(put);
                    }
                },
                (Val::Any, Does::Cover(bytes)) => cover(&mut pass.blind, at, *bytes),
                (Val::Any, Does::Lend) => {
                    pass.lent_low = Some(pass.lent_low.map_or(at, |low| low.min(at)));
                }
                (Val::Of(ty), does) => {
                    let types = &self.project.types;
                    let declares = |offset: u32, bytes: u32| {
                        let row = FieldFacts {
                            offset,
                            bytes,
                            kind: Kind::Unknown,
                        };
                        declarer(types, ty, &row)
                    };
                    // ⚠ Moved by what is no constant: anywhere in the object, a field of any
                    // type above its type's too.
                    if at == u32::MAX {
                        pass.lent_by.insert(declares(0, 0).unwrap_or(ty), 0);
                        continue;
                    }
                    match does {
                        Does::Store(values) => {
                            let Some(owner) = declares(at, 8) else {
                                pass.blind.insert(at);
                                continue;
                            };
                            let put = self.put(&flow.function, values);
                            pass.put.entry((owner, at)).or_default().insert(put);
                            if let Some(values) = values {
                                for value in values {
                                    if let Val::Of(rhs) = self.origin(&flow.function, value) {
                                        pass.flow_held.entry((owner, at)).or_default().insert(rhs);
                                    }
                                }
                            }
                        }
                        Does::Cover(bytes) => {
                            let end = u64::from(at) + u64::from(*bytes);
                            let mut field = u64::from(at) & !7;
                            while field < end {
                                if let Ok(field) = u32::try_from(field) {
                                    match declares(field, 8) {
                                        Some(owner) => {
                                            pass.put
                                                .entry((owner, field))
                                                .or_default()
                                                .insert(Val::Any);
                                        }
                                        None => {
                                            pass.blind.insert(field);
                                        }
                                    }
                                }
                                field += 8;
                            }
                        }
                        Does::Lend => {
                            let owner = declares(at, 0).unwrap_or(ty);
                            let low = pass.lent_by.entry(owner).or_insert(at);
                            *low = (*low).min(at);
                        }
                    }
                }
            }
        }
        pass
    }
}

/// Counts each reference `bytes` bytes written at `at` may lie over, every reference's eight bytes starting at a multiple of eight; all of them where `at` is `u32::MAX`.
pub(super) fn cover(blind: &mut BTreeSet<u32>, at: u32, bytes: u32) {
    if at == u32::MAX {
        blind.insert(at);
        return;
    }
    let end = u64::from(at) + u64::from(bytes);
    let mut field = u64::from(at) & !7;
    while field < end {
        if let Ok(field) = u32::try_from(field) {
            blind.insert(field);
        }
        field += 8;
    }
}

/// Whether the stores may type the reference field at `offset` of `owner`: a class's, which no code that does not lift, no store or copy through a base of no type and no address lent may write.
fn open(
    project: &Project,
    pass: &Pass,
    unread: &BTreeSet<u32>,
    owner: TypeKey,
    offset: u32,
) -> bool {
    if project.types.get(&owner).is_none_or(TypeFacts::is_value) {
        return false;
    }
    let shut = |at: u32| unread.contains(&at) || pass.blind.contains(&at);
    if shut(u32::MAX) || shut(offset) || pass.lent_low.is_some_and(|low| low <= offset) {
        return false;
    }
    let mut at = Some(owner);
    for _ in 0..MAX_BASES {
        let Some(ty) = at else {
            break;
        };
        if pass.lent_by.get(&ty).is_some_and(|low| *low <= offset) {
            return false;
        }
        at = project.types.get(&ty).and_then(|facts| facts.base);
    }
    true
}

/// Resolved field kinds keyed by owning type and byte offset.
pub type FieldKinds = BTreeMap<(TypeKey, u32), Kind>;

/// Class types observed stored into class and value-type reference fields, keyed by owning type and byte offset.
pub type ValueHeld = BTreeMap<(TypeKey, u32), BTreeSet<TypeKey>>;

/// Maximum byte offset reached through each untyped reference field.
pub type Reached = BTreeMap<(TypeKey, u32), u64>;

/// The least typing of the reference fields of `candidates`, the fields no call types, that every flow agrees with, and the class types stored into reference fields.
// ⚠ Each field starts holding no object and takes in what each pass finds stored, so a pass
// only ever widens what a field holds or shuts it: the passes end, and what they end on agrees
// with every flow, read with the types it gives.
pub fn solve(
    project: &Project,
    flows: &[Flow],
    unread: &BTreeSet<u32>,
    called: &BTreeMap<(TypeKey, u32), TypeKey>,
    candidates: &BTreeSet<(TypeKey, u32)>,
    reached: &Reached,
    initial_held: &ValueHeld,
) -> (FieldKinds, ValueHeld) {
    let mut held: BTreeMap<(TypeKey, u32), Val> =
        candidates.iter().map(|place| (*place, Val::None)).collect();
    let mut reached_held: BTreeMap<(TypeKey, u32), TypeKey> = BTreeMap::new();
    let mut flow_held: ValueHeld = BTreeMap::new();
    for _ in 0..PASSES {
        let reader = Reader {
            project,
            called,
            held: &held,
            reached_held: &reached_held,
        };
        let pass = reader.pass(flows);
        for (place, types) in &pass.flow_held {
            flow_held.entry(*place).or_default().extend(types);
        }
        let mut next = BTreeMap::new();
        let mut next_reached_held = BTreeMap::new();
        for place in candidates {
            let value = match open(project, &pass, unread, place.0, place.1) {
                // ⚠ A store through a base of no type at an offset no constant gives may put
                // its object in a field at any offset.
                true => {
                    let mut vals = pass.put.get(place).cloned().unwrap_or_default();
                    for at in [place.1, u32::MAX] {
                        vals.extend(pass.blind_put.get(&at).into_iter().flatten());
                    }
                    joined(project, &vals)
                }
                false => Val::Any,
            };
            if value.kind().is_none() {
                if let Some(&end) = reached.get(place) {
                    let resolved = match (initial_held.get(place), flow_held.get(place)) {
                        (Some(a), Some(b)) => {
                            let mut both = a.clone();
                            both.extend(b);
                            holder(project, &both, end)
                        }
                        (Some(a), None) => holder(project, a, end),
                        (None, Some(b)) => holder(project, b, end),
                        (None, None) => None,
                    };
                    if let Some(ty) = resolved {
                        next_reached_held.insert(*place, ty);
                    }
                }
            }
            next.insert(*place, value);
        }
        if next == held && next_reached_held == reached_held {
            let solved = (held.into_iter())
                .filter_map(|(place, value)| Some((place, value.kind()?)))
                .collect();
            return (solved, flow_held);
        }
        held = next;
        reached_held = next_reached_held;
    }
    (BTreeMap::new(), BTreeMap::new())
}
