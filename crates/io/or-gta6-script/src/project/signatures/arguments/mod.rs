//! The object type of a parameter cell, from what every call of its function hands it: each
//! argument read off the code by what makes it, and settled only once the whole project is.

// A cell is typed only where every way a value reaches it is a call some read code makes, and
// every such call hands it an object of a script type, or null: the cell is then of the nearest
// type every one of those objects is. An argument is of a type by what makes it, never by how
// its function reads it: an object made or cast, a receiver, a field or an element the layouts
// type read through an object of a known type, a result a signature types, or a parameter
// passed on as it came, which is what that parameter's own calls hand it.
//
// A function a virtual slot holds is typed with its whole line: the functions that fill that slot
// down a line of classes. A call through the slot of any of them may run any function of the
// line, so each cell of the line is the nearest type every call through the line's slot and
// every call naming a function of it hands; the receiver is its member's type already.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{
    holds, key_of, native_key, param_at, resolved, settled, Body, Found, Open, ANY, MAX_DEPTH,
    ROUNDS,
};
use crate::cfg::{self, Terminator};
use crate::ir::{
    BinOp, Callee, Expr, FunctionKey, Head, Kind, Returns, Scalar, Stmt, TypeKey, Var, Width,
    FUNCTION_OFFSET,
};
use crate::print::cells_of;
use crate::program::{Program, SlotRow};
use crate::project::{Param, Project, Signature};
use crate::Names;

use super::shared::{self, Shared};
use super::sites::{self, Slot};

/// The sources one argument, or one variable, is taken to be made of at most: past them it may be anything.
const MAX_SOURCES: usize = 16;
/// The fields one chain of loads goes through at most.
const MAX_CHAIN: usize = 4;
/// The cells of one argument past which a call is taken to say nothing: more than any function's parameters.
const SEVERAL: u32 = 1024;
/// The rounds a field read through a parameter typed by the round before is given; what has not settled by then stays untyped.
// Each round types only cells the one before left untyped, and none another way, so the rounds
// end; a chain of fields through parameters deeper than this is left untyped.
pub(super) const FIELD_ROUNDS: usize = 8;
/// The stems of the two casts to a type that yield the object or null; a cast of another mode names it.
const CASTS: [&str; 2] = ["try_cast<", "cast<"];
/// The intrinsic that reads an element of eight bytes whole: a reference, where the array holds references.
const ELEMENT: &str = "array_get_u64";
/// The stem of every intrinsic that reads an element.
const ELEMENTS: &str = "array_get_";
/// The cell of a [`Sent`] that marks a call whose arguments do not all state their cells.
const UNSAID: u32 = u32::MAX;
/// The runtime's type every class's line runs up to.
const OBJECT: TypeKey = TypeKey(0x8000_0000);
/// The slots of the runtime's object type: a class that adds no virtual method has a table of these alone, each the runtime's own method.
// ⚠ The runtime may call any of them on any object, a function of a script that fills one too.
const OBJECT_SLOTS: u32 = 4;
/// The bases followed up from a type that holds a function of a line: no line is that long, and a ring of bases must end.
const MAX_BASES: usize = 64;

/// What a call goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum To {
    /// The function the call names.
    Function(FunctionKey),
    /// A slot of the type a virtual call goes through.
    Slot(Slot),
}

/// What an argument may be made of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Source {
    /// An object the code makes of this type.
    Made(TypeKey),
    /// The caller's own parameter cell, as its caller handed it.
    Param(u32),
    /// The one cell a call of this function hands back.
    Result(FunctionKey),
    /// The one cell a call through this slot of an object of this type hands back.
    Slot(TypeKey, u32),
    /// What a cast to this type yields: an object of it, or null.
    Cast(TypeKey),
    /// An element read whole from the array the source refers to.
    Element(Box<Source>),
    /// Eight bytes loaded at `offset` from the object `of` refers to.
    Field { of: Box<Source>, offset: u32 },
    /// A value its own form proves of this kind, widened to its cell as the kind is: an operator, a truth, a runtime call of one answer.
    Is(Plain),
    /// A value its own form says only how its cell is widened, as this kind widens it: a load, a cast or an element of fewer than eight bytes.
    // ⚠ The bytes of a float are moved as an `int`'s, and a truth's as a byte's: how the cell is
    // filled is no type.
    Wide(Plain),
    /// An integer constant other than zero, as a signed cell, and whether it is no float's bits.
    Number(i64, bool),
    /// The one cell a call of the native of this key, by `native_key`, hands back, with the cells its arguments fill; [`UNSAID`] where they are not known.
    Native(u64, u32),
    /// A global or static cell of a program: what the project proves the cell holds.
    Global {
        program: u32,
        offset: u32,
        statics: bool,
    },
}

/// A kind of one cell that a value's form, or the calls and returns, prove the cell is widened as.
// ⚠ Width and sign are the kind: a 32-bit integer of each sign, and a truth, are cells of their
// own; a whole cell is none of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Plain {
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    Hash,
    F32,
}

impl Plain {
    /// The plain kind `kind` is, where it is one.
    pub(super) fn of(kind: &Kind) -> Option<Plain> {
        Some(match kind {
            Kind::Bool => Plain::Bool,
            Kind::I8 => Plain::I8,
            Kind::U8 => Plain::U8,
            Kind::I16 => Plain::I16,
            Kind::U16 => Plain::U16,
            Kind::I32 => Plain::I32,
            Kind::U32 => Plain::U32,
            Kind::Hash => Plain::Hash,
            Kind::F32 => Plain::F32,
            _ => return None,
        })
    }

    pub(super) fn kind(self) -> Kind {
        match self {
            Plain::Bool => Kind::Bool,
            Plain::I8 => Kind::I8,
            Plain::U8 => Kind::U8,
            Plain::I16 => Kind::I16,
            Plain::U16 => Kind::U16,
            Plain::I32 => Kind::I32,
            Plain::U32 => Kind::U32,
            Plain::Hash => Kind::Hash,
            Plain::F32 => Kind::F32,
        }
    }
}

/// The plain kind an operator that works at `kind` yields its cell as; `None` for one that yields a whole cell.
fn computed_plain(kind: &Kind) -> Option<Plain> {
    match kind {
        Kind::Bool | Kind::I32 | Kind::U32 | Kind::Hash | Kind::F32 => Plain::of(kind),
        _ => None,
    }
}

/// What the arguments one function hands one parameter cell of another may be made of; `spoiled` where one of them may be anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sent {
    pub(super) to: To,
    /// The cell of the callee's parameters; [`UNSAID`] where a call's arguments do not all state their cells.
    pub(super) cell: u32,
    pub(super) from: BTreeSet<Source>,
    pub(super) spoiled: bool,
}

/// How many arguments read as what may be anything each form is, over every reading since the count was last taken: for reading a run over a corpus.
#[cfg(test)]
static SPOILERS: std::sync::Mutex<BTreeMap<String, usize>> = std::sync::Mutex::new(BTreeMap::new());

#[cfg(test)]
fn spoiled_by(what: String) {
    if let Ok(mut held) = SPOILERS.lock() {
        *held.entry(what).or_default() += 1;
    }
}

/// The count [`SPOILERS`] holds, taken.
#[cfg(test)]
pub(crate) fn spoilers() -> BTreeMap<String, usize> {
    SPOILERS
        .lock()
        .map(|mut held| std::mem::take(&mut *held))
        .unwrap_or_default()
}

/// Compact per-parameter-cell body usage summary for safe multi-cell parameter merging.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct BodyCell {
    /// Whether the cell was mentioned outside a call argument / `Cells` / `LoadBytes` list (`mentions != listed`).
    unlisted: bool,
    /// Whether some listed mention did not immediately follow `cell - 1`.
    split: bool,
    /// Whether some listed mention was not immediately followed by `cell + 1`.
    cut: bool,
}

/// Concrete multi-cell kind evidence carried by a single caller argument of width `k >= 2`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WideSource {
    /// `Expr::ZeroSlots(k)` — compatible with any `k`-cell kind.
    Zero,
    /// A concrete `k`-cell kind (`Kind::Vector`, `Kind::Handle`, or `Kind::Value { ty, cells: k }`).
    Known(Kind),
    /// Return value of a script function whose settled multi-cell result is resolved in `settle`.
    Result(FunctionKey),
    /// Generic `k`-cell aggregate (`Kind::Aggregate(k)`).
    Aggregate,
}

/// Observed argument cell spans across all calls to one target (`To`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ArgSpans {
    /// For each touched parameter cell `c`: `Some((start, width))` when every observed call touching `c`
    /// passed one argument covering `[start .. start + width]`, or `None` on conflict/omission.
    cells: BTreeMap<u32, Option<(u32, u32)>>,
    /// Concrete kind sources for multi-cell `(start, width)` (`width >= 2`) arguments passed at calls.
    wide: BTreeMap<(u32, u32), Vec<WideSource>>,
    /// Whether some call to this target had an argument with unknown cell count (`UNSAID`).
    unsaid: bool,
}

impl ArgSpans {
    fn note_arg(&mut self, cell: u32, width: u32, wide_source: Option<WideSource>) {
        let span = (cell, width);
        for taken in cell..cell.saturating_add(width) {
            match self.cells.entry(taken) {
                Entry::Vacant(slot) => {
                    slot.insert(Some(span));
                }
                Entry::Occupied(mut slot) => {
                    if *slot.get() != Some(span) {
                        slot.insert(None);
                    }
                }
            }
        }
        if let Some(src) = wide_source {
            let held = self.wide.entry(span).or_default();
            if held.contains(&WideSource::Aggregate) || held.contains(&src) {
                return;
            }
            if src == WideSource::Aggregate || held.len() >= MAX_SOURCES {
                held.clear();
                held.push(WideSource::Aggregate);
            } else {
                held.push(src);
            }
        }
    }

    fn merge_from(&mut self, other: &ArgSpans) {
        self.unsaid |= other.unsaid;
        for (&cell, &span) in &other.cells {
            match self.cells.entry(cell) {
                Entry::Vacant(slot) => {
                    slot.insert(span);
                }
                Entry::Occupied(mut slot) => {
                    if *slot.get() != span {
                        slot.insert(None);
                    }
                }
            }
        }
        for (&span, sources) in &other.wide {
            let held = self.wide.entry(span).or_default();
            if held.contains(&WideSource::Aggregate) {
                continue;
            }
            for src in sources {
                if held.contains(src) {
                    continue;
                }
                if *src == WideSource::Aggregate || held.len() >= MAX_SOURCES {
                    held.clear();
                    held.push(WideSource::Aggregate);
                    break;
                }
                held.push(src.clone());
            }
        }
    }

    fn taint_from(&mut self, from_cell: u32, total_cells: u32) {
        for cell in from_cell..total_cells.min(SEVERAL) {
            self.cells.insert(cell, None);
        }
    }

    /// True iff at least one call passed `(c, k)` (`k >= 2`), no call was unsaid, and every call
    /// touching `[c .. c + k]` passed that exact `(c, k)` span.
    fn agrees_on(&self, c: u32, k: u32) -> bool {
        !self.unsaid
            && k >= 2
            && c.checked_add(k).is_some_and(|end| {
                (c..end).all(|taken| self.cells.get(&taken) == Some(&Some((c, k))))
            })
    }

    /// True iff no observed call passed a conflicting span (e.g. separate 1-cell args) at `[c .. c + k]`.
    fn no_conflict(&self, c: u32, k: u32) -> bool {
        k >= 2
            && c.checked_add(k).is_some_and(|end| {
                (c..end).all(|taken| match self.cells.get(&taken) {
                    None => true,
                    Some(Some(span)) => *span == (c, k),
                    Some(None) => false,
                })
            })
    }
}

/// What one function's calls hand the functions they call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Calls {
    pub(super) sent: Vec<Sent>,
    /// The fewest cells a call of each function, or through each slot, hands it.
    pub(super) cells: Vec<(To, u32)>,
    /// Observed argument cell spans passed at each direct or virtual call target.
    pub(super) spans: Vec<(To, ArgSpans)>,
    /// The slots the function takes a delegate of.
    pub(super) delegates: Vec<Slot>,
    /// The functions bound as instance delegates with a non-null target in this function.
    pub(super) delegate_bound: Vec<FunctionKey>,
    /// The functions referred to outside a proved instance delegate bind in this function.
    pub(super) raw_taken: Vec<FunctionKey>,
    /// What the one cell the function hands back may be made of.
    pub(super) returned: Returned,
    /// The function's own parameter cells that may no longer hold what a caller handed.
    pub(super) changed: BTreeSet<u32>,
    /// The function's own parameter cells directly assigned (`Stmt::Assign` / `AssignMany`), excluding `lowest_param`.
    pub(super) direct_changed: BTreeSet<u32>,
    /// Per-parameter-cell body usage summary for safe multi-cell merging.
    pub(super) body_cells: Vec<BodyCell>,
}

/// What every `return` of a function of one returned cell hands back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Returned {
    /// The function returns no one cell.
    #[default]
    Not,
    /// Some `return` hands back what may be anything.
    Vague,
    /// What every `return` may be made of: empty where each is null.
    Of(BTreeSet<Source>),
}

/// What one typing of the calls types: a parameter cell, a function's result, or a line's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    /// A parameter cell of a function, or of a kept line under its least function.
    Cell(FunctionKey, u32),
    /// The one cell a function hands back.
    Result(FunctionKey),
    /// The one cell a call through the slot of a kept line hands back, under the line's least function.
    Line(FunctionKey),
}

/// What every call hands one parameter cell that may be typed by them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Gathered {
    /// The cell's kind before the calls typed it.
    prior: Kind,
    /// Some call hands it what may be anything.
    spoiled: bool,
    /// The functions some call of which hands it what may be anything.
    vague: usize,
    /// What each call hands it, by the function that makes the call; beside `spoiled`, what the calls that say hand it.
    from: Vec<(FunctionKey, Source)>,
}

/// What the calls of a project hand each parameter, from the first reading of each function until [`by_calls`] types the cells it may.
// ⚠ Held in memory only: a project file keeps what was typed, never what typed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// What each function read hands the functions it calls, until the signatures settle.
    read: BTreeMap<FunctionKey, Calls>,
    /// Once they have: what every call hands each cell that may be typed by the calls.
    cells: BTreeMap<(FunctionKey, u32), Gathered>,
    /// Once they have: what the calls read hand each open cell of a function some way into which no call shows, where no slot holds it and no reference is taken to it: for the likely reading alone.
    dim: BTreeMap<(FunctionKey, u32), Gathered>,
    /// The functions some way into which is no call read code makes.
    blind: BTreeSet<FunctionKey>,
    /// Functions blind only because of proved instance delegate binds: cell 0 is closed and typed as an object, while cells >= 1 stay blind.
    receiver_only_open: BTreeSet<FunctionKey>,
    /// The programs whose type tables were read, until the signatures settle.
    compiled: BTreeSet<u32>,
    /// The slots code no part read calls through or takes a delegate of, each with the type it names, until the signatures settle.
    unseen: BTreeSet<Slot>,
    /// The functions some type's table holds in a slot, of the table's own program, until the signatures settle.
    tabled: BTreeSet<FunctionKey>,
    /// The functions some type's table holds in a slot, of another program than the table's, with the type and the slot, until the signatures settle.
    foreign: BTreeSet<(TypeKey, u32, FunctionKey)>,
    /// The least function of the line each function of a line of slots stands in, where every way into the line but through the programs being read is a call read code makes.
    lines: BTreeMap<FunctionKey, FunctionKey>,
    /// Each such line, by its least function.
    members: BTreeMap<FunctionKey, Line>,
    /// What each parameter cell of a function of such a line was before the calls typed it.
    priors: BTreeMap<(FunctionKey, u32), Kind>,
    /// The parameter cells each function's own code assigns, or may write through an address: what every call hands is not all such a cell holds.
    changed: BTreeSet<(FunctionKey, u32)>,
    /// What every `return` hands back, of each function whose one cell the returns may type.
    results: BTreeMap<FunctionKey, Gathered>,
    /// The least functions of the lines a call through each slot may run a function of; `None` where that is not known.
    slots: BTreeMap<Slot, Option<Vec<FunctionKey>>>,
    /// What each function's slot result was before a kept line's result typed it; `None` where it had none.
    slot_priors: BTreeMap<FunctionKey, Option<Kind>>,
    settled: bool,
    /// The rounds the last typing took.
    rounds: usize,
    /// Virtual slot lines saved during `settle` (including interface lines before `implemented` is cleared), for `refine`.
    slot_families: BTreeMap<FunctionKey, Vec<FunctionKey>>,
    /// Per-function unread parameter cells saved during `settle`, for refreshing `slot_params` in `refine`.
    unread_params: BTreeMap<FunctionKey, Vec<u32>>,
    /// Proved 1-cell parameter kinds inferred by `passes::types` (without natives) during `typed_part`.
    proved_param_hints: BTreeMap<(FunctionKey, u32), Kind>,
    /// Additional 1-cell parameter kinds inferred by `passes::types` with `names` + `Pass::NativeTypes` during `typed_part`.
    stated_param_hints: BTreeMap<(FunctionKey, u32), Kind>,
    /// Parameter cells currently written into `project.signatures` from `proved_param_hints` / `stated_param_hints`
    /// (value = `true` when stated-grade), reverted before `by_calls` and re-applied after.
    applied_param_hints: BTreeMap<(FunctionKey, u32), bool>,
    /// How many functions each way no call shows reaches, for [`census`].
    #[cfg(test)]
    ways: BTreeMap<&'static str, usize>,
}

impl Arguments {
    /// The rounds [`by_calls`] last took to type the cells, as many as its bound where they had not settled by then; 0 where it has not run.
    pub fn rounds(&self) -> usize {
        self.rounds
    }
}

/// The functions of one line of slots every way into which is counted, and what must be read for that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Line {
    functions: Vec<FunctionKey>,
    /// The parameter cells each of them takes.
    cells: u32,
    /// The programs every way into which must have been read: those of the functions, and the homes of the types that hold them and of every type under those.
    homes: BTreeSet<u32>,
}

/// Notes what the calls of `f`, read as it is, hand the functions they call, and the slots `delegates` says its code as first read takes a delegate of.
pub(super) fn of_function(
    project: &mut Project,
    f: &cfg::Function,
    body: &Body,
    delegates: &[Slot],
    first_refs: &[(FunctionKey, u32)],
) {
    let key = FunctionKey::new(f.head.program, f.head.at);
    let reading = Reading::of(f, body);
    let mut calls = reading.calls(f, first_refs);
    calls.returned = reading.returned(f);
    calls.changed = reading.changed.clone();
    calls.direct_changed = sites::changed(f);
    calls.body_cells = body
        .cells
        .iter()
        .map(|cell| BodyCell {
            unlisted: cell.mentions != cell.listed,
            split: cell.split,
            cut: cell.cut,
        })
        .collect();
    // A delegate a pass took off as dead was still taken by the code as it is.
    calls.delegates.extend(delegates.iter().copied());
    calls.delegates.sort_unstable();
    calls.delegates.dedup();
    project.arguments.read.insert(key, calls);
}

/// Notes the functions the type table of `program` holds in its slots, its own and other programs'.
// ⚠ A table holds another program's function where a type inherits it from a type of that
// program, or is an instance of a generic type of it: the project keeps no slot of the type for
// it, so a call through the type is seen to reach it only where a base holds it there.
pub(super) fn of_program(project: &mut Project, program: &Program) {
    let arguments = &mut project.arguments;
    arguments.compiled.insert(program.program);
    for row in &program.types {
        for (slot, held) in (0u32..).zip(&row.vtable) {
            let SlotRow::Function { import, at, .. } = held else {
                continue;
            };
            let Some(of) = program.imported(*import) else {
                continue;
            };
            let held = FunctionKey::new(of, *at);
            match of == program.program {
                true => arguments.tabled.insert(held),
                false => arguments.foreign.insert((TypeKey(row.name), slot, held)),
            };
        }
    }
}

/// Notes the slots code no part read calls through or takes a delegate of, each with the type it names.
pub(super) fn unseen_through(project: &mut Project, slots: BTreeSet<Slot>) {
    project.arguments.unseen.extend(slots);
}

/// The functions a compiled table holds in a slot, until the signatures settle: its own program's and others'.
pub(super) fn tabled(project: &Project) -> impl Iterator<Item = &FunctionKey> + '_ {
    let arguments = &project.arguments;
    let foreign = arguments.foreign.iter().map(|(_, _, key)| key);
    arguments.tabled.iter().chain(foreign)
}

/// Moves what `from` read of its functions' calls into `into`; a function both read keeps what `into` has.
pub(super) fn absorb(into: &mut Project, from: &mut Project) {
    for (key, calls) in std::mem::take(&mut from.arguments.read) {
        into.arguments.read.entry(key).or_insert(calls);
    }
    let (theirs, mine) = (&mut from.arguments, &mut into.arguments);
    mine.compiled.append(&mut theirs.compiled);
    mine.unseen.append(&mut theirs.unseen);
    mine.tabled.append(&mut theirs.tabled);
    mine.foreign.append(&mut theirs.foreign);
}

/// The most local cells a single bounded in-place write spans before it is treated as escaping.
const MAX_LOCAL_SPAN: u32 = 256;

/// What a bounded in-place write through an address touches.
enum WriteSpan {
    /// Zero bytes written.
    None,
    /// Inclusive range of local cells `[first..=last]`.
    Locals(u32, u32),
    /// A single-cell temporary variable.
    Temp(Var),
}

/// Peels 64-bit casts, source sugar and pointer moves down to an `AddrOf`, for read-only derefs.
fn peeled_addrof(mut e: &Expr) -> Option<*const Expr> {
    for _ in 0..MAX_DEPTH {
        match e {
            Expr::AddrOf { .. } => return Some(std::ptr::from_ref(e)),
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            }
            | Expr::ByteOffset { addr: inner, .. } => e = inner,
            _ => return None,
        }
    }
    None
}

/// The bounded frame cells written by `bytes` bytes at `offset` past `addr`, where `addr` is a
/// local's or temporary's address moved only by constant non-negative counts.
fn local_write_span(addr: &Expr, offset: u32, bytes: u32) -> Option<(*const Expr, WriteSpan)> {
    let mut e = addr;
    let mut moved: u64 = 0;
    for _ in 0..MAX_DEPTH {
        match e {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => e = inner,
            Expr::ByteOffset {
                addr: inner,
                offset: by,
            } => match &**by {
                Expr::Const(c) if c.bits < 0x8000_0000 => {
                    moved = moved.checked_add(c.bits)?;
                    e = inner;
                }
                _ => return None,
            },
            Expr::AddrOf { var, cell } => {
                let total = moved.checked_add(u64::from(offset))?;
                let ptr = std::ptr::from_ref(e);
                return match *var {
                    Var::Local(n) => {
                        let start = u64::from(n)
                            .checked_add(u64::from(*cell))?
                            .checked_mul(8)?
                            .checked_add(total)?;
                        if bytes == 0 {
                            return Some((ptr, WriteSpan::None));
                        }
                        let first = u32::try_from(start / 8).ok()?;
                        let last =
                            u32::try_from(start.checked_add(u64::from(bytes - 1))? / 8).ok()?;
                        Some((ptr, WriteSpan::Locals(first, last)))
                    }
                    Var::Value { .. } | Var::Stack { .. } if *cell == 0 => {
                        if total.checked_add(u64::from(bytes))? > 8 {
                            return None;
                        }
                        match bytes == 0 {
                            true => Some((ptr, WriteSpan::None)),
                            false => Some((ptr, WriteSpan::Temp(*var))),
                        }
                    }
                    _ => None,
                };
            }
            _ => return None,
        }
    }
    None
}

/// The bounded in-place write span of `stmt`, where `stmt` writes only through a bounded local or
/// temporary address.
fn stmt_write_span(stmt: &Stmt) -> Option<(*const Expr, WriteSpan)> {
    match stmt {
        Stmt::ZeroBytes { addr, bytes } => local_write_span(addr, 0, *bytes),
        Stmt::Store {
            kind, addr, offset, ..
        } => local_write_span(addr, *offset, kind.bytes()),
        Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            ..
        } => local_write_span(addr, *offset, *bytes),
        Stmt::StepI32 { addr, offset, .. } => local_write_span(addr, *offset, 4),
        _ => None,
    }
}

/// Marks `AddrOf` nodes inside `top` that are consumed only by read-only derefs or boxing (`Load`,
/// `LoadBytes`, `box_at`, `bytes_equal_*`).
fn mark_read_only_addrofs(top: &Expr, accounted: &mut BTreeSet<*const Expr>) {
    top.walk(&mut |e| match e {
        Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => {
            if let Some(ptr) = peeled_addrof(addr) {
                accounted.insert(ptr);
            }
        }
        Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            args,
            ..
        } if name == "box_at"
            || name.starts_with("box_at<")
            || name.starts_with("bytes_equal_") =>
        {
            for arg in args {
                if let Some(ptr) = peeled_addrof(arg) {
                    accounted.insert(ptr);
                }
            }
        }
        _ => {}
    });
}

/// Whether an intrinsic is pure, read-only, or boxing and therefore cannot write an escaped local.
fn intrinsic_read_only(name: &str) -> bool {
    let base = name.split('<').next().unwrap_or(name);
    let converts = base.split_once("_to_").is_some_and(|(from, to)| {
        Scalar::from_name(from).is_some() && Scalar::from_name(to).is_some()
    });
    let family = ["abs_", "min_", "max_", "clamp_", "packed_vector_"]
        .iter()
        .any(|prefix| base.starts_with(*prefix));
    converts
        || family
        || base.starts_with("array_get_")
        || base.starts_with("bytes_equal_")
        || matches!(
            base,
            "array_length"
                | "array_element_address"
                | "try_cast"
                | "cast"
                | "box"
                | "box_at"
                | "stack_alloc_zeroed"
                | "lerp_f32"
                | "sign_f32"
                | "round_half_up_f32"
                | "sinf"
                | "cosf"
                | "tanf"
                | "asinf"
                | "acosf"
                | "atanf"
                | "atan2f"
                | "sqrtf"
                | "powf"
                | "floorf"
                | "ceilf"
        )
}

/// Which local and temporary addresses in a function escape versus only perform bounded in-place
/// reads or writes.
#[derive(Default)]
struct LocalAddresses {
    /// The lowest local cell whose address escapes (not accounted for by a read-only or bounded
    /// in-place access); locals at or above this may be aliased by pointers.
    escaping_lowest_local: Option<u32>,
    /// Individual local cells written by a bounded in-place statement (`ZeroBytes`, `Store`, etc.).
    written_locals: BTreeSet<u32>,
    /// Temporaries whose address escapes.
    escaping_temps: BTreeSet<Var>,
    /// Temporaries written by a bounded in-place statement.
    written_temps: BTreeSet<Var>,
}

impl LocalAddresses {
    fn of(f: &cfg::Function) -> LocalAddresses {
        let mut info = LocalAddresses::default();
        let mut accounted: BTreeSet<*const Expr> = BTreeSet::new();
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                accounted.clear();
                if let Some((ptr, span)) = stmt_write_span(stmt) {
                    match span {
                        WriteSpan::None => {
                            accounted.insert(ptr);
                        }
                        WriteSpan::Locals(first, last)
                            if last.saturating_sub(first) <= MAX_LOCAL_SPAN =>
                        {
                            accounted.insert(ptr);
                            for cell in first..=last {
                                info.written_locals.insert(cell);
                            }
                        }
                        WriteSpan::Temp(var) => {
                            accounted.insert(ptr);
                            info.written_temps.insert(var);
                        }
                        WriteSpan::Locals(..) => {}
                    }
                }
                stmt.each_expr(&mut |top| mark_read_only_addrofs(top, &mut accounted));
                stmt.each_expr(&mut |top| info.note_escapes(top, &accounted));
            }
            if let Some(top) = block.term.expr() {
                accounted.clear();
                mark_read_only_addrofs(top, &mut accounted);
                info.note_escapes(top, &accounted);
            }
        }
        info
    }

    fn note_escapes(&mut self, top: &Expr, accounted: &BTreeSet<*const Expr>) {
        top.walk(&mut |e| {
            let Expr::AddrOf { var, .. } = e else {
                return;
            };
            if accounted.contains(&std::ptr::from_ref(e)) {
                return;
            }
            match *var {
                Var::Local(n) => {
                    self.escaping_lowest_local =
                        Some(self.escaping_lowest_local.map_or(n, |low| low.min(n)));
                }
                Var::Value { .. } | Var::Stack { .. } => {
                    self.escaping_temps.insert(*var);
                }
                Var::Param(_) | Var::Global { .. } => {}
            }
        });
    }

    /// Whether an escaping pointer in the function may alias `var`.
    fn escapes(&self, var: Var) -> bool {
        match var {
            Var::Local(n) => self.escaping_lowest_local.is_some_and(|low| n >= low),
            Var::Value { .. } | Var::Stack { .. } => self.escaping_temps.contains(&var),
            Var::Param(_) | Var::Global { .. } => true,
        }
    }

    /// Whether `var` is written only by direct assignments (neither escaped nor written in place).
    fn sealed(&self, var: Var) -> bool {
        match var {
            Var::Local(n) => !self.escapes(var) && !self.written_locals.contains(&n),
            Var::Value { .. } | Var::Stack { .. } => {
                !self.escapes(var) && !self.written_temps.contains(&var)
            }
            Var::Param(_) | Var::Global { .. } => false,
        }
    }
}

/// One reading of a function for what its arguments are made of.
struct Reading<'f> {
    head: &'f Head,
    /// The parameter cells that may no longer hold what the caller handed: assigned, or at or past one whose address is taken.
    changed: BTreeSet<u32>,
    /// What local and temporary addresses escape versus stay bounded in place.
    addresses: LocalAddresses,
    /// What each variable only its assignments write is made of, over all of them; `None` where it may be anything.
    vars: HashMap<Var, Option<BTreeSet<Source>>>,
}

impl<'f> Reading<'f> {
    fn of(f: &'f cfg::Function, body: &Body) -> Reading<'f> {
        let head = &f.head;
        let mut changed = sites::changed(f);
        if let Some(low) = body.lowest_param {
            changed.extend(low..head.params.max(low));
        }
        let addresses = LocalAddresses::of(f);
        let one = |var: &Var| {
            head.vars
                .get(var)
                .is_none_or(|info| info.width == Width::Cell)
        };
        // ⚠ Only a variable nothing but an assignment writes: a local at or past one whose
        // address escapes, one written in place through its address, or a temporary so reached,
        // may be written outside direct assignments.
        let mut sets: Vec<(Var, Option<&Expr>)> = Vec::new();
        for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
            match stmt {
                Stmt::Assign { target, value } => sets.push((*target, Some(value))),
                // A value of several cells spread over the targets is no one value of each.
                Stmt::AssignMany { targets, values } => {
                    let paired = targets.len() == values.len();
                    for (n, target) in targets.iter().enumerate() {
                        sets.push((*target, values.get(n).filter(|_| paired)));
                    }
                }
                _ => {}
            }
        }
        let mut reading = Reading {
            head,
            changed,
            addresses,
            vars: HashMap::new(),
        };
        for (target, _) in &sets {
            let held = (reading.addresses.sealed(*target) && one(target)).then(BTreeSet::new);
            reading.vars.insert(*target, held);
        }
        // Each round only adds to what a variable is made of, or makes it anything: the least
        // that every assignment keeps.
        let mut moving = true;
        for _ in 0..ROUNDS {
            moving = false;
            for (target, value) in &sets {
                let Some(Some(held)) = reading.vars.get(target) else {
                    continue;
                };
                let given = value.and_then(|value| reading.sources(value, 0));
                let joined = given.and_then(|given| union(held.clone(), given));
                if joined.as_ref() != Some(held) {
                    moving = true;
                    reading.vars.insert(*target, joined);
                }
            }
            if !moving {
                break;
            }
        }
        if moving {
            // A join stopped early has not met every assignment.
            reading.vars.values_mut().for_each(|held| *held = None);
        }
        reading
    }

    fn is_one_cell(&self, var: Var) -> bool {
        self.head
            .vars
            .get(&var)
            .is_none_or(|info| info.width == Width::Cell)
    }

    /// What `e` may be made of using function-wide facts alone; `None` where it may be anything, empty where it is null alone.
    fn sources(&self, e: &Expr, depth: u32) -> Option<BTreeSet<Source>> {
        self.sources_with(e, None, depth)
    }

    /// What `e` may be made of, consulting intra-block `reaching` values before falling back to
    /// function-wide `self.vars`; `None` where it may be anything, empty where it is null alone.
    fn sources_with(
        &self,
        e: &Expr,
        reaching: Option<&HashMap<Var, Option<BTreeSet<Source>>>>,
        depth: u32,
    ) -> Option<BTreeSet<Source>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        let one = |source: Source| Some(BTreeSet::from([source]));
        match e {
            Expr::Const(c) if c.bits == 0 => Some(BTreeSet::new()),
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => self.sources_with(inner, reaching, d),
            Expr::Select { then, els, .. } => union(
                self.sources_with(then, reaching, d)?,
                self.sources_with(els, reaching, d)?,
            ),
            Expr::NewObject(ty) => one(Source::Made(TypeKey::of(ty)?)),
            Expr::Var(var @ Var::Param(n)) => {
                let whole = self.is_one_cell(*var);
                (whole && !self.changed.contains(n)).then(|| BTreeSet::from([Source::Param(*n)]))
            }
            Expr::Var(
                var @ Var::Global {
                    program,
                    offset,
                    statics,
                },
            ) => {
                let whole = self.is_one_cell(*var);
                whole.then(|| {
                    BTreeSet::from([Source::Global {
                        program: *program,
                        offset: *offset,
                        statics: *statics,
                    }])
                })
            }
            Expr::Var(var) => match reaching.and_then(|map| map.get(var)) {
                Some(held) => held.clone(),
                None => self.vars.get(var).cloned().flatten(),
            },
            Expr::Call {
                callee,
                returns: None | Some(1),
                args,
            } => match (key_of(self.head.program, callee), callee) {
                (Some(key), _) => one(Source::Result(key)),
                (None, Callee::Virtual { ty, slot, .. }) => {
                    one(Source::Slot(TypeKey::of_name(ty)?, *slot))
                }
                // ⚠ Either cast yields the object it is given or null, or does not return.
                (None, Callee::Intrinsic { name, .. }) => match (cast_to(name), args.as_slice()) {
                    (Some(ty), _) => one(Source::Cast(ty)),
                    (None, [array, _]) if name == ELEMENT => {
                        let mut held = BTreeSet::new();
                        for of in self.sources_with(array, reaching, d)? {
                            if chain(&of) >= MAX_CHAIN {
                                return None;
                            }
                            held.insert(Source::Element(Box::new(of)));
                        }
                        Some(held)
                    }
                    _ => plain(self.head, e).map(|source| BTreeSet::from([source])),
                },
                _ => plain(self.head, e).map(|source| BTreeSet::from([source])),
            },
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr,
                offset,
            } => {
                let mut fields = BTreeSet::new();
                for of in self.sources_with(addr, reaching, d)? {
                    if chain(&of) >= MAX_CHAIN {
                        return None;
                    }
                    fields.insert(Source::Field {
                        of: Box::new(of),
                        offset: *offset,
                    });
                }
                Some(fields)
            }
            _ => plain(self.head, e).map(|source| BTreeSet::from([source])),
        }
    }

    /// Walks `e` in left-to-right execution order while updating intra-block `reaching` state on
    /// side-effecting calls, invoking `on_ref` for function references and `on_call` for calls.
    fn walk_expr_exec<'e>(
        &self,
        e: &'e Expr,
        reaching: &mut HashMap<Var, Option<BTreeSet<Source>>>,
        on_ref: &mut impl FnMut(&'e Expr),
        on_call: &mut impl FnMut(&'e Expr, &'e Callee, &'e [Expr], Vec<Option<BTreeSet<Source>>>),
        record_call_args: bool,
    ) {
        match e {
            Expr::Const(_)
            | Expr::Var(_)
            | Expr::GuidEmpty
            | Expr::AddrOf { .. }
            | Expr::ZeroSlots(_)
            | Expr::NewObject(_)
            | Expr::BuiltinFunctionRef { .. }
            | Expr::StringConstant { .. }
            | Expr::BuiltinGlobal(_) => {}
            Expr::FunctionRef { .. } => on_ref(e),
            Expr::VirtualFunctionRef { receiver, .. } => {
                self.walk_expr_exec(receiver, reaching, on_ref, on_call, record_call_args);
                on_ref(e);
            }
            Expr::Cell { base: inner, .. }
            | Expr::Sugar { e: inner, .. }
            | Expr::Cast { e: inner, .. }
            | Expr::Truth(inner)
            | Expr::Unary { e: inner, .. }
            | Expr::Load { addr: inner, .. }
            | Expr::LoadBytes { addr: inner, .. }
            | Expr::ExtractBytes { value: inner, .. }
            | Expr::NewArray { len: inner, .. } => {
                self.walk_expr_exec(inner, reaching, on_ref, on_call, record_call_args);
            }
            Expr::Binary { l, r, .. } => {
                self.walk_expr_exec(l, reaching, on_ref, on_call, record_call_args);
                self.walk_expr_exec(r, reaching, on_ref, on_call, record_call_args);
            }
            Expr::ByteOffset { addr, offset } => {
                self.walk_expr_exec(addr, reaching, on_ref, on_call, record_call_args);
                self.walk_expr_exec(offset, reaching, on_ref, on_call, record_call_args);
            }
            Expr::Select { cond, then, els } => {
                self.walk_expr_exec(cond, reaching, on_ref, on_call, record_call_args);
                let mut els_reaching = reaching.clone();
                self.walk_expr_exec(then, reaching, on_ref, on_call, record_call_args);
                self.walk_expr_exec(els, &mut els_reaching, on_ref, on_call, record_call_args);
                // Only escaped vars could have been invalidated by a call in either branch.
                reaching.retain(|var, _| els_reaching.contains_key(var));
            }
            Expr::Cells(items) => {
                for item in items {
                    self.walk_expr_exec(item, reaching, on_ref, on_call, record_call_args);
                }
            }
            Expr::Vector3(items) => {
                for item in items.iter() {
                    self.walk_expr_exec(item, reaching, on_ref, on_call, record_call_args);
                }
            }
            Expr::Call { callee, args, .. } => {
                let delegate_ctor = matches!(
                    (callee, args.as_slice()),
                    (Callee::Builtin { .. }, [_, _, Expr::FunctionRef { .. }])
                );
                let tracked_call = record_call_args
                    && (delegate_ctor
                        || key_of(self.head.program, callee).is_some()
                        || matches!(callee, Callee::Virtual { .. }));
                let mut arg_sources = if tracked_call {
                    Vec::with_capacity(args.len())
                } else {
                    Vec::new()
                };
                for arg in args {
                    self.walk_expr_exec(arg, reaching, on_ref, on_call, record_call_args);
                    if tracked_call {
                        arg_sources.push(self.sources_with(arg, Some(reaching), 0));
                    }
                }
                if tracked_call {
                    on_call(e, callee, args, arg_sources);
                }
                if !matches!(callee, Callee::Intrinsic { name, .. } if intrinsic_read_only(name)) {
                    reaching.retain(|var, _| !self.addresses.escapes(*var));
                }
            }
        }
    }

    /// Updates intra-block `reaching` after `stmt`'s expressions have been evaluated and its write
    /// takes effect.
    fn apply_stmt_write(
        &self,
        stmt: &Stmt,
        reaching: &mut HashMap<Var, Option<BTreeSet<Source>>>,
        assigned_sources: Vec<Option<BTreeSet<Source>>>,
    ) {
        let clear_target = |reaching: &mut HashMap<Var, Option<BTreeSet<Source>>>,
                            target: Var,
                            cells: Option<u32>| {
            match target {
                Var::Local(k) => {
                    if cells == Some(1) && self.is_one_cell(target) {
                        reaching.insert(target, None);
                    } else if let Some(c) = cells.filter(|c| *c > 1 && *c <= MAX_LOCAL_SPAN) {
                        for m in k..k.saturating_add(c) {
                            reaching.insert(Var::Local(m), None);
                        }
                    } else {
                        reaching.retain(|v, _| !matches!(v, Var::Local(m) if *m >= k));
                        reaching.insert(target, None);
                    }
                }
                Var::Value { .. } | Var::Stack { .. } => {
                    reaching.insert(target, None);
                }
                Var::Param(_) | Var::Global { .. } => {}
            }
        };
        match stmt {
            Stmt::Assign { target, value } => {
                let tracked = matches!(
                    target,
                    Var::Local(_) | Var::Value { .. } | Var::Stack { .. }
                );
                let width = cells_of(value, self.head);
                if tracked && self.is_one_cell(*target) && width.is_none_or(|n| n == 1) {
                    let val = assigned_sources.into_iter().next().flatten();
                    reaching.insert(*target, val);
                } else {
                    clear_target(reaching, *target, width);
                }
            }
            Stmt::AssignMany { targets, values } => {
                if targets.len() == values.len() {
                    let mut sources = assigned_sources.into_iter();
                    for (target, value) in targets.iter().zip(values) {
                        let val = sources.next().flatten();
                        let tracked = matches!(
                            target,
                            Var::Local(_) | Var::Value { .. } | Var::Stack { .. }
                        );
                        let width = cells_of(value, self.head);
                        if tracked && self.is_one_cell(*target) && width.is_none_or(|n| n == 1) {
                            reaching.insert(*target, val);
                        } else {
                            clear_target(reaching, *target, width);
                        }
                    }
                } else {
                    for target in targets {
                        clear_target(reaching, *target, None);
                    }
                }
            }
            Stmt::ZeroBytes { .. }
            | Stmt::Store { .. }
            | Stmt::StoreBytes { .. }
            | Stmt::StepI32 { .. } => match stmt_write_span(stmt) {
                Some((_, WriteSpan::None)) => {}
                Some((_, WriteSpan::Locals(first, last)))
                    if last.saturating_sub(first) <= MAX_LOCAL_SPAN =>
                {
                    for m in first..=last {
                        reaching.insert(Var::Local(m), None);
                    }
                }
                Some((_, WriteSpan::Temp(var))) => {
                    reaching.insert(var, None);
                }
                _ => {
                    reaching.retain(|var, _| !self.addresses.escapes(*var));
                }
            },
            Stmt::StoreF32Slots { .. } => {
                reaching.retain(|var, _| !self.addresses.escapes(*var));
            }
            Stmt::Eval(_) => {}
        }
    }

    /// Evaluates `stmt`'s expressions in execution order and applies its write to `reaching`.
    fn step_stmt<'e>(
        &self,
        stmt: &'e Stmt,
        reaching: &mut HashMap<Var, Option<BTreeSet<Source>>>,
        on_ref: &mut impl FnMut(&'e Expr),
        on_call: &mut impl FnMut(&'e Expr, &'e Callee, &'e [Expr], Vec<Option<BTreeSet<Source>>>),
        record_call_args: bool,
    ) {
        let mut assigned_sources = Vec::new();
        match stmt {
            Stmt::Assign { value, .. } => {
                self.walk_expr_exec(value, reaching, on_ref, on_call, record_call_args);
                assigned_sources.push(self.sources_with(value, Some(reaching), 0));
            }
            Stmt::AssignMany { targets, values } => {
                let paired = targets.len() == values.len();
                for value in values {
                    self.walk_expr_exec(value, reaching, on_ref, on_call, record_call_args);
                    if paired {
                        assigned_sources.push(self.sources_with(value, Some(reaching), 0));
                    }
                }
            }
            other => {
                other.each_expr(&mut |top| {
                    self.walk_expr_exec(top, reaching, on_ref, on_call, record_call_args);
                });
            }
        }
        self.apply_stmt_write(stmt, reaching, assigned_sources);
    }

    /// What every call of a function of a program, or through a virtual slot, in `f` hands each parameter cell, the fewest cells each such call hands, and the slots `f` takes a delegate of.
    // ⚠ The same accounting as the calls' other readings: a value of several cells lands in each
    // of them as what may be anything, and where an argument's cells are not known no argument
    // says where it lands, so the call says nothing of its callee. A call through a slot hands
    // its receiver first, in the cells of the function it runs, as a call by name does.
    fn calls(&self, f: &cfg::Function, first_refs: &[(FunctionKey, u32)]) -> Calls {
        let mut sent: BTreeMap<(To, u32), (BTreeSet<Source>, bool)> = BTreeMap::new();
        let mut cells: BTreeMap<To, u32> = BTreeMap::new();
        let mut spans: BTreeMap<To, ArgSpans> = BTreeMap::new();
        let mut delegates: BTreeSet<Slot> = BTreeSet::new();
        let mut delegate_bound: BTreeSet<FunctionKey> = BTreeSet::new();
        let mut handled_refs: BTreeSet<*const Expr> = BTreeSet::new();
        let mut handled_counts: BTreeMap<FunctionKey, u32> = BTreeMap::new();
        let mut seen_refs: Vec<(*const Expr, FunctionKey)> = Vec::new();
        let mut on_ref = |e: &Expr| match e {
            Expr::VirtualFunctionRef { ty, slot, .. } => {
                delegates.insert((TypeKey::of(ty), *slot));
            }
            Expr::FunctionRef { program, at } => {
                seen_refs.push((
                    std::ptr::from_ref(e),
                    FunctionKey::new(*program, *at & FUNCTION_OFFSET),
                ));
            }
            _ => {}
        };
        let mut on_call = |_e: &Expr,
                           callee: &Callee,
                           args: &[Expr],
                           arg_sources: Vec<Option<BTreeSet<Source>>>| {
            // An instance delegate constructor binds `target` as cell 0 of the bound function.
            // Static delegates pass `null` (`0`) as target and pass caller arg 0 as cell 0, so
            // only a proved non-null target with non-empty sources closes cell 0.
            if let (
                Callee::Builtin { ty: of, .. },
                [_object, target, bound @ Expr::FunctionRef { program: home, at }],
            ) = (callee, args)
            {
                let is_delegate =
                    arg_sources
                        .first()
                        .and_then(Option::as_ref)
                        .is_some_and(|from| {
                            from.len() == 1
                                && matches!(
                                    from.first(),
                                    Some(Source::Made(ty))
                                        if ty.builtin().is_some_and(|id| (id & !0x8000_0000) == *of)
                                )
                        });
                let non_null = !matches!(target, Expr::Const(c) if c.bits == 0)
                    && cells_of(target, self.head) == Some(1)
                    && !matches!(target, Expr::Cells(_));
                if is_delegate && non_null {
                    if let Some(from) = arg_sources
                        .get(1)
                        .and_then(|from| from.as_ref())
                        .filter(|from| !from.is_empty())
                    {
                        let fn_key = FunctionKey::new(*home, *at & FUNCTION_OFFSET);
                        let held = sent.entry((To::Function(fn_key), 0)).or_default();
                        match union(held.0.clone(), from.clone()) {
                            Some(joined) => held.0 = joined,
                            None => held.1 = true,
                        }
                        handled_refs.insert(std::ptr::from_ref(bound));
                        *handled_counts.entry(fn_key).or_default() += 1;
                        delegate_bound.insert(fn_key);
                    }
                }
                return;
            }
            let key = match (key_of(self.head.program, callee), callee) {
                (Some(key), _) => To::Function(key),
                (None, Callee::Virtual { ty, slot, .. }) => To::Slot((TypeKey::of_name(ty), *slot)),
                _ => return,
            };
            let target_spans = spans.entry(key).or_default();
            let mut at = Some(0u32);
            for (arg, arg_source) in args.iter().zip(arg_sources) {
                let Some(cell) = at else {
                    break;
                };
                let width = cells_of(arg, self.head);
                at = width.and_then(|width| cell.checked_add(width));
                match width {
                    Some(1) if !matches!(arg, Expr::Cells(_)) => {
                        target_spans.note_arg(cell, 1, None);
                        let held = sent.entry((key, cell)).or_default();
                        match arg_source.and_then(|from| union(held.0.clone(), from)) {
                            Some(from) => held.0 = from,
                            None => {
                                held.1 = true;
                                #[cfg(test)]
                                spoiled_by(self.spoiler(arg));
                            }
                        }
                    }
                    Some(width) if (1..=SEVERAL).contains(&width) => {
                        let wide_src = (width >= 2).then(|| arg_wide_source(arg, self.head, width));
                        target_spans.note_arg(cell, width, wide_src);
                        #[cfg(test)]
                        spoiled_by("a value of several cells".to_owned());
                        for taken in cell..cell.saturating_add(width) {
                            sent.entry((key, taken)).or_default().1 = true;
                        }
                    }
                    _ => at = None,
                }
            }
            match at {
                Some(total) => {
                    let fewest = cells.entry(key).or_insert(total);
                    *fewest = (*fewest).min(total);
                }
                None => {
                    target_spans.unsaid = true;
                    #[cfg(test)]
                    spoiled_by("a call of cells not said".to_owned());
                    sent.entry((key, UNSAID)).or_default().1 = true;
                }
            }
        };
        for block in &f.cfg.blocks {
            let mut reaching: HashMap<Var, Option<BTreeSet<Source>>> = HashMap::new();
            for stmt in &block.stmts {
                self.step_stmt(stmt, &mut reaching, &mut on_ref, &mut on_call, true);
            }
            if let Some(e) = block.term.expr() {
                self.walk_expr_exec(e, &mut reaching, &mut on_ref, &mut on_call, true);
            }
        }
        let mut raw_taken: BTreeSet<FunctionKey> = BTreeSet::new();
        for (ptr, fn_key) in seen_refs {
            if !handled_refs.contains(&ptr) {
                raw_taken.insert(fn_key);
            }
        }
        // Any `FunctionRef` present before passes that was not proved an instance delegate bind
        // here (for example a dead-code-eliminated raw reference) keeps the function raw-taken.
        for &(fn_key, count) in first_refs {
            if handled_counts.get(&fn_key).copied().unwrap_or(0) < count {
                raw_taken.insert(fn_key);
            }
        }
        let sent = sent.into_iter().map(|((to, cell), (from, spoiled))| Sent {
            to,
            cell,
            // ⚠ Kept beside what may be anything: only the likely reading rests on them then.
            from,
            spoiled,
        });
        Calls {
            sent: sent.collect(),
            cells: cells.into_iter().collect(),
            spans: spans.into_iter().collect(),
            delegates: delegates.into_iter().collect(),
            delegate_bound: delegate_bound.into_iter().collect(),
            raw_taken: raw_taken.into_iter().collect(),
            returned: Returned::Not,
            changed: BTreeSet::new(),
            direct_changed: BTreeSet::new(),
            body_cells: Vec::new(),
        }
    }

    /// The form of an argument read as what may be anything, in words a count is kept by.
    #[cfg(test)]
    fn spoiler(&self, e: &Expr) -> String {
        match e {
            Expr::Var(Var::Param(n)) if self.changed.contains(n) => {
                "a parameter changed".to_owned()
            }
            Expr::Var(Var::Param(_)) => "a parameter of several cells".to_owned(),
            Expr::Var(var @ Var::Local(_)) => match self.vars.get(var) {
                None => "a local no assignment writes".to_owned(),
                Some(_) => {
                    "a local an address reaches, of several cells, or assigned what may be anything"
                        .to_owned()
                }
            },
            Expr::Var(Var::Global { .. }) => "a global".to_owned(),
            Expr::Var(_) => "a temporary".to_owned(),
            Expr::Binary { at, .. } => format!("an operator at {at:?}"),
            Expr::Cast { to, .. } => format!("a cast to {to:?}"),
            Expr::Load { ty, addr, .. } => match self.sources(addr, 0) {
                Some(_) => format!("a load of {ty:?} too deep"),
                None => format!("a load of {ty:?} through what may be anything"),
            },
            Expr::Call {
                callee, returns, ..
            } => {
                let what = match callee {
                    Callee::Native { .. } => "a native",
                    Callee::Builtin { .. } => "a runtime method",
                    Callee::Intrinsic { .. } => "an intrinsic",
                    Callee::Virtual { .. } => "a slot",
                    Callee::Local { .. } | Callee::Import { .. } => "a function",
                };
                format!("a call of {what} of {returns:?} cells")
            }
            Expr::Select { .. } => "a choice".to_owned(),
            other => {
                let name = format!("{other:?}");
                name.split(['(', ' ', '{'])
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            }
        }
    }

    /// What every `return` of `f`, where it returns one cell, may hand back.
    // ⚠ Every block, reached or not: a handler's `return` is reached by no jump. A `return` of
    // no value from such a function hands back what the frame holds.
    fn returned(&self, f: &cfg::Function) -> Returned {
        if f.head.returns != Returns::Cell {
            return Returned::Not;
        }
        let mut held = BTreeSet::new();
        let mut noop_ref = |_: &Expr| {};
        let mut noop_call = |_: &Expr, _: &Callee, _: &[Expr], _: Vec<Option<BTreeSet<Source>>>| {};
        for block in &f.cfg.blocks {
            let Terminator::Return(value) = &block.term else {
                continue;
            };
            let Some(value) = value else {
                return Returned::Vague;
            };
            let mut reaching: HashMap<Var, Option<BTreeSet<Source>>> = HashMap::new();
            for stmt in &block.stmts {
                self.step_stmt(stmt, &mut reaching, &mut noop_ref, &mut noop_call, false);
            }
            let top = std::ptr::from_ref(value);
            let mut has_inner_call = false;
            value.walk(&mut |node| {
                if let Expr::Call { callee, .. } = node {
                    let read_only = matches!(
                        callee,
                        Callee::Intrinsic { name, .. } if intrinsic_read_only(name)
                    );
                    if std::ptr::from_ref(node) != top && !read_only {
                        has_inner_call = true;
                    }
                }
            });
            if has_inner_call {
                reaching.retain(|var, _| !self.addresses.escapes(*var));
            }
            let given = self.sources_with(value, Some(&reaching), 0);
            match given.and_then(|given| union(held, given)) {
                Some(joined) => held = joined,
                None => return Returned::Vague,
            }
        }
        Returned::Of(held)
    }
}

/// What `e` is by its own form where that is no object: a plain kind, or an integer constant; `None` where its form says nothing.
// ⚠ A function's result is the calls' to say, and a whole cell of eight bytes may be anything.
fn plain(head: &Head, e: &Expr) -> Option<Source> {
    let program = head.program;
    let is = |kind: Option<Plain>| kind.map(Source::Is);
    match e {
        // ⚠ Exactly as the cell holds it: a float's bits widened by their sign are no float's cell.
        // A constant of no kind its reader says is its bits all the same.
        Expr::Const(c) => {
            let found = super::constant(c, true);
            match &found.kind {
                Some(kind) if !found.dead => is(Plain::of(kind)),
                _ => {
                    let odd = !super::float_bits(c.bits, true);
                    Some(Source::Number(c.bits as i64, odd))
                }
            }
        }
        Expr::Truth(_) => is(Some(Plain::Bool)),
        Expr::Binary { op, .. } if op.is_logical() => is(Some(Plain::Bool)),
        // ⚠ A bit operation yields 32 bits of either sign, whichever its casts name: its cell is
        // widened as they say, and it is no `uint` by that.
        Expr::Binary {
            op: BinOp::And | BinOp::Or | BinOp::Xor,
            at,
            ..
        } => computed_plain(at).map(Source::Wide),
        Expr::Binary { at, .. } => is(computed_plain(at)),
        Expr::Unary { .. } => is(computed_plain(&e.listed_kind())),
        Expr::Cast { to: ty, .. } | Expr::Load { ty, .. } => {
            Plain::of(&ty.kind()).map(Source::Wide)
        }
        Expr::Call {
            callee: callee @ Callee::Native { .. },
            returns: None | Some(1),
            args,
        } => {
            let mut cells = args.iter().map(|arg| cells_of(arg, head));
            let cells = cells.try_fold(0u32, |sum, cells| sum.checked_add(cells?));
            native_key(callee).map(|key| Source::Native(key, cells.unwrap_or(UNSAID)))
        }
        // ⚠ An element read is a load: what the runtime says it widens the cell as is no type.
        Expr::Call {
            callee, returns, ..
        } if key_of(program, callee).is_none() => {
            let shape = super::yielded_shape(&Names::default(), callee, *returns);
            let element =
                matches!(callee, Callee::Intrinsic { name, .. } if name.starts_with(ELEMENTS));
            match element {
                true => Plain::of(&shape).map(Source::Wide),
                false => is(Plain::of(&shape)),
            }
        }
        _ => None,
    }
}

/// The fields and the elements a source is read through.
fn chain(source: &Source) -> usize {
    let mut at = source;
    let mut reads = 0;
    while let Source::Field { of, .. } | Source::Element(of) = at {
        reads += 1;
        at = of;
    }
    reads
}

/// The script type a cast intrinsic of this name casts to, where it is one of the two that yield the object or null.
fn cast_to(name: &str) -> Option<TypeKey> {
    let ty = CASTS.iter().find_map(|stem| name.strip_prefix(stem))?;
    TypeKey::of_name(ty.strip_suffix('>')?)
}

/// Both sets of sources, where together they are few enough to say.
fn union(mut a: BTreeSet<Source>, b: BTreeSet<Source>) -> Option<BTreeSet<Source>> {
    a.extend(b);
    (a.len() <= MAX_SOURCES).then_some(a)
}

/// Whether the signature of `key` holds a parameter of one cell at `cell` that the calls may type: of no kind, or a reference of no type.
fn open_cell(project: &Project, key: &FunctionKey, cell: u32) -> Option<Kind> {
    let held = project.signatures.get(key).filter(|held| settled(held))?;
    let param = held.params.get(param_at(held, cell)?)?;
    let open = param.cells == 1 && matches!(param.kind, Kind::Unknown | Kind::Pointer);
    open.then(|| param.kind.clone())
}

/// Once the signatures are settled: keeps, of what the calls hand, what every call hands each cell some way into whose function is no call read code makes not, and that the calls may type.
// ⚠ Every way a value arrives counts. A function a slot holds, one a reference is taken to, one
// code no part read may call (the engine's entries among them) or a function of a program that
// code may call any of; a function some caller of which was not read, or a call of which states
// no cells for its arguments: each may be handed what no call read shows, so it takes nothing.
// A function a slot holds takes what its whole line is handed, where `open_lines` keeps the line.
pub(super) fn settle(project: &mut Project, open: &BTreeMap<FunctionKey, Open>, shared: &Shared) {
    let read = std::mem::take(&mut project.arguments.read);
    let tabled = std::mem::take(&mut project.arguments.tabled);
    let changed: BTreeSet<(FunctionKey, u32)> = (read.iter())
        .flat_map(|(key, calls)| calls.changed.iter().map(|cell| (*key, *cell)))
        .collect();
    let compiled = std::mem::take(&mut project.arguments.compiled);
    let unseen = std::mem::take(&mut project.arguments.unseen);
    let foreign = std::mem::take(&mut project.arguments.foreign);
    // The functions some way into which no call shows, whatever slot holds them: a function a
    // table holds that no line keeps among them, by `Shared`.
    let mut shut_non_taken: BTreeSet<FunctionKey> = shared.non_taken_opaque().clone();
    // ⚠ A program read from a listing states no type table: any function of it may fill a slot,
    // and a call through the slot hands it what no call that names it shows.
    let untabled = project
        .signatures
        .keys()
        .filter(|key| !compiled.contains(&key.program()));
    shut_non_taken.extend(untabled);
    for waits in open.values() {
        let unsaid = waits.narrow.iter().filter(|(_, cell, _)| *cell == u32::MAX);
        shut_non_taken.extend(unsaid.map(|(to, _, _)| *to));
    }
    for (caller, callees) in &project.calls {
        if !read.contains_key(caller) {
            shut_non_taken.extend(callees.iter().copied());
        }
    }
    for calls in read.values() {
        for sent in calls.sent.iter().filter(|sent| sent.cell == UNSAID) {
            if let To::Function(to) = sent.to {
                shut_non_taken.insert(to);
            }
        }
    }
    let mut shut: BTreeSet<FunctionKey> = shared.opaque().clone();
    shut.extend(shut_non_taken.iter().copied());
    let mut raw_taken: BTreeSet<FunctionKey> = BTreeSet::new();
    let mut delegate_bound: BTreeSet<FunctionKey> = BTreeSet::new();
    for calls in read.values() {
        raw_taken.extend(calls.raw_taken.iter().copied());
        delegate_bound.extend(calls.delegate_bound.iter().copied());
    }
    for (caller, waits) in open {
        if !read.contains_key(caller) {
            raw_taken.extend(waits.taken.iter().copied());
        }
    }
    // The functions a slot may run or a delegate may call: no call that names one says what its
    // parameters are handed, even as a likely reading.
    let mut unnamed: BTreeSet<FunctionKey> = raw_taken.clone();
    unnamed.extend(delegate_bound.iter().copied());
    unnamed.extend(open.values().flat_map(|waits| waits.taken.iter().copied()));
    unnamed.extend(shared.roots().keys().copied());
    unnamed.extend(tabled);
    unnamed.extend(foreign.iter().map(|(_, _, key)| *key));
    let receiver_only_open: BTreeSet<FunctionKey> = delegate_bound
        .into_iter()
        .filter(|key| {
            !raw_taken.contains(key)
                && !shut_non_taken.contains(key)
                && !shared.roots().contains_key(key)
        })
        .collect();
    let mut blind = shared.blind().clone();
    blind.extend(shut.iter().copied());
    let children = shared::children(project);
    // What each slot a call goes through, or a delegate is taken of, may run, worked out once.
    let mut resolved: BTreeMap<Slot, Option<Vec<FunctionKey>>> = BTreeMap::new();
    for calls in read.values() {
        let called =
            (calls.sent.iter().map(|sent| sent.to)).chain(calls.cells.iter().map(|(to, _)| *to));
        let slots = called.filter_map(|to| match to {
            To::Slot(slot) => Some(slot),
            To::Function(_) => None,
        });
        for slot in slots.chain(calls.delegates.iter().copied()) {
            resolved
                .entry(slot)
                .or_insert_with(|| reached(project, shared, &children, slot));
        }
    }
    for slot in &unseen {
        resolved
            .entry(*slot)
            .or_insert_with(|| reached(project, shared, &children, *slot));
    }
    let unread_called: BTreeSet<FunctionKey> = project
        .calls
        .iter()
        .filter(|(caller, _)| !read.contains_key(*caller))
        .flat_map(|(_, callees)| callees.iter().copied())
        .collect();
    if merge_wide_params(
        project,
        &read,
        &resolved,
        &unread_called,
        &raw_taken,
        shared,
    ) {
        shared::slot_params(project, open, shared);
    }
    let slot_families = shared::lines(shared);
    let unread_params: BTreeMap<FunctionKey, Vec<u32>> = shared
        .roots()
        .keys()
        .filter_map(|member| {
            let unread = &open.get(member)?.unread;
            (!unread.is_empty()).then(|| (*member, unread.clone()))
        })
        .collect();
    let calls = Ways {
        read: &read,
        resolved: &resolved,
        shut: &shut,
        foreign: &foreign,
        unseen: &unseen,
    };
    let Kept {
        lines,
        members,
        why: _why,
    } = open_lines(project, shared, &children, &calls);
    // What each cell of a function of a kept line was: a cell is open where every function of its line leaves it so.
    let mut priors: BTreeMap<(FunctionKey, u32), Kind> = BTreeMap::new();
    for line in members.values() {
        for function in &line.functions {
            for cell in 1..line.cells.min(SEVERAL) {
                if let Some(prior) = open_cell(project, function, cell) {
                    priors.insert((*function, cell), prior);
                }
            }
        }
    }
    #[cfg(test)]
    let ways = {
        let mut ways = ways(project, open, &read, &blind);
        ways.extend(_why);
        ways
    };
    // ⚠ A result rests on the function's own code alone: every `return` of it, as read.
    let mut results: BTreeMap<FunctionKey, Gathered> = BTreeMap::new();
    for (key, calls) in &read {
        let Some(prior) = open_result(project, key) else {
            continue;
        };
        let (spoiled, from) = match &calls.returned {
            Returned::Not => continue,
            Returned::Vague => (true, Vec::new()),
            Returned::Of(from) => (false, from.iter().map(|s| (*key, s.clone())).collect()),
        };
        results.insert(
            *key,
            Gathered {
                prior,
                spoiled,
                vague: usize::from(spoiled),
                from,
            },
        );
    }
    let facts: &Project = project;
    // The cell of a kept line, by its least function, where every function of the line leaves it open; never the receiver.
    let line_cell = |root: &FunctionKey, cell: u32| -> Option<Kind> {
        let line = members.get(root)?;
        let open = cell > 0 && cell < line.cells;
        let all = (line.functions.iter()).all(|function| priors.contains_key(&(*function, cell)));
        (open && all).then(|| priors.get(&(*root, cell)).cloned())?
    };
    let mut cells: BTreeMap<(FunctionKey, u32), Gathered> = BTreeMap::new();
    let mut dim: BTreeMap<(FunctionKey, u32), Gathered> = BTreeMap::new();
    let gather = |cells: &mut BTreeMap<(FunctionKey, u32), Gathered>,
                  to: FunctionKey,
                  cell: u32| {
        let prior = match members.contains_key(&to) {
            true => line_cell(&to, cell),
            false if blind.contains(&to) && !(cell == 0 && receiver_only_open.contains(&to)) => {
                None
            }
            false => open_cell(facts, &to, cell),
        };
        let Some(prior) = prior else {
            return false;
        };
        cells.entry((to, cell)).or_insert_with(|| Gathered {
            prior,
            ..Gathered::default()
        });
        true
    };
    // ⚠ A way in no call shows counts as one more function that hands what may be anything.
    let dimly = |to: FunctionKey, cell: u32| -> Option<Gathered> {
        let named = blind.contains(&to)
            && !unnamed.contains(&to)
            && compiled.contains(&to.program())
            && !members.contains_key(&to);
        let prior = open_cell(facts, &to, cell).filter(|_| named)?;
        Some(Gathered {
            prior,
            spoiled: true,
            vague: 1,
            from: Vec::new(),
        })
    };
    // What a call goes to, by what its cells are gathered under: a function, or the least function of each kept line it may run.
    let targets = |to: To| -> Vec<FunctionKey> {
        match to {
            To::Function(key) => vec![lines.get(&key).copied().unwrap_or(key)],
            To::Slot(slot) => {
                let reached = resolved.get(&slot).cloned().flatten().unwrap_or_default();
                reached
                    .into_iter()
                    .filter(|root| members.contains_key(root))
                    .collect()
            }
        }
    };
    for (caller, calls) in read {
        for sent in calls.sent {
            for to in targets(sent.to) {
                let held = match gather(&mut cells, to, sent.cell) {
                    true => cells.get_mut(&(to, sent.cell)),
                    false => match (dim.contains_key(&(to, sent.cell)), sent.to) {
                        (true, _) => dim.get_mut(&(to, sent.cell)),
                        (false, To::Function(_)) => dimly(to, sent.cell)
                            .map(|held| dim.entry((to, sent.cell)).or_insert(held)),
                        (false, To::Slot(_)) => None,
                    },
                };
                let Some(held) = held else {
                    continue;
                };
                held.spoiled |= sent.spoiled;
                held.vague += usize::from(sent.spoiled);
                held.from
                    .extend(sent.from.iter().cloned().map(|source| (caller, source)));
            }
        }
        // ⚠ The cells a call does not hand hold what the caller's own frame holds there.
        for (to, given) in calls.cells {
            for to in targets(to) {
                let all = match members.get(&to) {
                    Some(line) => Some(line.cells),
                    None => facts.signatures.get(&to).and_then(|held| {
                        (held.params.iter())
                            .try_fold(0u32, |sum, param| sum.checked_add(param.cells))
                    }),
                };
                for cell in given..all.unwrap_or(given).min(SEVERAL) {
                    if gather(&mut cells, to, cell) {
                        if let Some(held) = cells.get_mut(&(to, cell)) {
                            held.spoiled = true;
                            held.vague += 1;
                        }
                    }
                }
            }
        }
    }
    project.arguments = Arguments {
        read: BTreeMap::new(),
        cells,
        dim,
        blind,
        receiver_only_open,
        compiled: BTreeSet::new(),
        unseen: BTreeSet::new(),
        tabled: BTreeSet::new(),
        foreign: BTreeSet::new(),
        lines,
        members,
        priors,
        changed,
        results,
        slots: resolved,
        slot_priors: BTreeMap::new(),
        settled: true,
        rounds: 0,
        slot_families,
        unread_params,
        proved_param_hints: BTreeMap::new(),
        stated_param_hints: BTreeMap::new(),
        applied_param_hints: BTreeMap::new(),
        #[cfg(test)]
        ways,
    };
}

/// Concrete multi-cell kind evidence for a caller argument `e` known to span `cells >= 2` cells.
fn arg_wide_source(e: &Expr, head: &Head, cells: u32) -> WideSource {
    match super::handed(e) {
        Expr::ZeroSlots(n) if *n == cells => WideSource::Zero,
        Expr::Vector3(_) if cells == 2 => WideSource::Known(Kind::Vector),
        Expr::GuidEmpty if cells == 2 => WideSource::Known(Kind::Handle),
        Expr::Var(var) => {
            super::var_wide_kind(head, *var, cells).map_or(WideSource::Aggregate, WideSource::Known)
        }
        Expr::LoadBytes {
            addr,
            offset: 0,
            bytes,
        } if bytes.div_ceil(8) == cells => match super::handed(addr) {
            Expr::AddrOf { var, cell: 0 } => super::var_wide_kind(head, *var, cells)
                .map_or(WideSource::Aggregate, WideSource::Known),
            _ => WideSource::Aggregate,
        },
        Expr::Call {
            callee,
            returns: Some(n),
            ..
        } if *n == cells => match callee {
            Callee::Intrinsic { name, .. } if cells == 2 && name.starts_with("packed_vector_") => {
                WideSource::Known(Kind::Vector)
            }
            _ => match key_of(head.program, callee) {
                Some(key) => WideSource::Result(key),
                None => WideSource::Aggregate,
            },
        },
        _ => WideSource::Aggregate,
    }
}

/// Resolves multi-cell kind sources seen across callers for a `cells`-wide parameter.
fn resolve_wide_sources(project: &Project, sources: &[WideSource], cells: u32) -> Kind {
    let mut found: Option<Kind> = None;
    for src in sources {
        let concrete = match src {
            WideSource::Zero => continue,
            WideSource::Aggregate => return Kind::Aggregate(cells),
            WideSource::Known(kind) => Some(kind.clone()),
            WideSource::Result(key) => project
                .signatures
                .get(key)
                .filter(|sig| {
                    settled(sig)
                        && sig.returns == cells
                        && super::wide_cells_of(&sig.result) == Some(cells)
                })
                .map(|sig| sig.result.clone()),
        };
        let Some(concrete) = concrete else {
            return Kind::Aggregate(cells);
        };
        if let Some(prev) = &found {
            if *prev != concrete {
                return Kind::Aggregate(cells);
            }
        } else {
            found = Some(concrete);
        }
    }
    found.unwrap_or(Kind::Aggregate(cells))
}

/// Whether `key` is safe to merge parameter cells `[c .. c + k]` into one `k`-cell parameter:
/// either `key` already has a `k`-cell parameter at `c`, or all `k` entries are 1-cell `Unknown`
/// parameters not widened as ints, not directly assigned, and never split/cut/used outside lists.
fn safe_for_wide(
    project: &Project,
    read: &BTreeMap<FunctionKey, Calls>,
    key: FunctionKey,
    c: u32,
    k: u32,
) -> bool {
    let Some(sig) = project.signatures.get(&key).filter(|sig| settled(sig)) else {
        return false;
    };
    let Some(n) = param_at(sig, c) else {
        return false;
    };
    if sig.params[n].cells == k {
        return true;
    }
    let Some(end) = c.checked_add(k) else {
        return false;
    };
    let Some(slice) = sig.params.get(n..n.saturating_add(k as usize)) else {
        return false;
    };
    if !slice
        .iter()
        .all(|param| param.cells == 1 && param.kind == Kind::Unknown)
    {
        return false;
    }
    if let Some(widened) = project.widened.get(&key) {
        if (c..end).any(|cell| widened.contains(&cell)) {
            return false;
        }
    }
    let Some(calls) = read.get(&key) else {
        return false;
    };
    let Some(body) = calls.body_cells.get(c as usize..end as usize) else {
        return false;
    };
    body.iter().enumerate().all(|(i, cell)| {
        let cell_idx = c + i as u32;
        !calls.direct_changed.contains(&cell_idx)
            && !cell.unlisted
            && (i == 0 || !cell.split)
            && (i + 1 == k as usize || !cell.cut)
    })
}

/// Applies disjoint `(start_cell -> (cells, kind))` multi-cell parameter merges to `sig`.
fn apply_wide_merges(sig: &mut Signature, merges: &BTreeMap<u32, (u32, Kind)>) -> bool {
    if merges.is_empty() {
        return false;
    }
    let mut next = Vec::with_capacity(sig.params.len());
    let mut cell = 0u32;
    let mut idx = 0usize;
    let mut changed = false;
    while idx < sig.params.len() {
        if let Some((k, kind)) = merges.get(&cell) {
            let param = &sig.params[idx];
            if param.cells == *k {
                let upgraded = if matches!(param.kind, Kind::Aggregate(_))
                    && !matches!(kind, Kind::Aggregate(_))
                {
                    changed = true;
                    kind.clone()
                } else {
                    param.kind.clone()
                };
                next.push(Param {
                    kind: upgraded,
                    cells: *k,
                });
                idx += 1;
                cell += *k;
                continue;
            }
            next.push(Param {
                kind: kind.clone(),
                cells: *k,
            });
            idx += *k as usize;
            cell += *k;
            changed = true;
            continue;
        }
        let param = sig.params[idx].clone();
        cell += param.cells;
        next.push(param);
        idx += 1;
    }
    if changed {
        sig.params = next;
    }
    changed
}

/// Joins concrete multi-cell kinds across members and callers for a `k`-cell span, falling back to `Aggregate(k)`.
fn join_wide_kinds(kinds: impl IntoIterator<Item = Kind>, cells: u32) -> Kind {
    let mut concrete: Option<Kind> = None;
    for kind in kinds {
        if matches!(kind, Kind::Aggregate(_) | Kind::Unknown) {
            continue;
        }
        if super::wide_cells_of(&kind) != Some(cells) {
            return Kind::Aggregate(cells);
        }
        if let Some(prev) = &concrete {
            if *prev != kind {
                return Kind::Aggregate(cells);
            }
        } else {
            concrete = Some(kind);
        }
    }
    concrete.unwrap_or(Kind::Aggregate(cells))
}

/// Merges consecutive 1-cell `Kind::Unknown` parameters into one `k`-cell parameter (`k >= 2`) when
/// every observed caller passes a single `k`-cell value there (and no caller passes separate 1-cell
/// arguments), and unifies multi-cell parameter shapes across virtual slot families (`CS7036`/`CS0115`).
fn merge_wide_params(
    project: &mut Project,
    read: &BTreeMap<FunctionKey, Calls>,
    resolved: &BTreeMap<Slot, Option<Vec<FunctionKey>>>,
    unread_called: &BTreeSet<FunctionKey>,
    raw_taken: &BTreeSet<FunctionKey>,
    shared: &Shared,
) -> bool {
    let anywhere: BTreeSet<u32> = project
        .unseen
        .iter()
        .filter(|key| key.at() == ANY)
        .map(|key| key.program())
        .collect();
    let is_unseen =
        |key: &FunctionKey| project.unseen.contains(key) || anywhere.contains(&key.program());

    let roots = shared.roots();
    let slot_lines = shared::lines(shared);

    // Aggregate observed caller spans and fewest passed cell counts per standalone function and per virtual line.
    let mut fn_spans: BTreeMap<FunctionKey, ArgSpans> = BTreeMap::new();
    let mut fn_fewest: BTreeMap<FunctionKey, u32> = BTreeMap::new();
    let mut line_spans: BTreeMap<FunctionKey, ArgSpans> = BTreeMap::new();
    let mut line_fewest: BTreeMap<FunctionKey, u32> = BTreeMap::new();

    for calls in read.values() {
        for (to, span) in &calls.spans {
            match *to {
                To::Function(key) => match roots.get(&key) {
                    Some(&root) => line_spans.entry(root).or_default().merge_from(span),
                    None => fn_spans.entry(key).or_default().merge_from(span),
                },
                To::Slot(slot) => {
                    if let Some(Some(reached)) = resolved.get(&slot) {
                        for &root in reached {
                            line_spans.entry(root).or_default().merge_from(span);
                        }
                    }
                }
            }
        }
        for &(to, given) in &calls.cells {
            match to {
                To::Function(key) => match roots.get(&key) {
                    Some(&root) => {
                        let entry = line_fewest.entry(root).or_insert(given);
                        *entry = (*entry).min(given);
                    }
                    None => {
                        let entry = fn_fewest.entry(key).or_insert(given);
                        *entry = (*entry).min(given);
                    }
                },
                To::Slot(slot) => {
                    if let Some(Some(reached)) = resolved.get(&slot) {
                        for &root in reached {
                            let entry = line_fewest.entry(root).or_insert(given);
                            *entry = (*entry).min(given);
                        }
                    }
                }
            }
        }
    }

    let mut any_changed = false;

    // 1. Virtual slot lines: unify body-proved multi-cell params and caller-agreed multi-cell params across every member.
    for (root, members) in &slot_lines {
        let Some(total_cells) = shared::same_cells(project, members) else {
            continue;
        };
        if members.iter().any(is_unseen) {
            continue;
        }
        let caller_blind = members.iter().any(|m| unread_called.contains(m));
        let mut combined = line_spans.remove(root).unwrap_or_default();
        if let Some(fewest) = line_fewest.get(root).copied() {
            if fewest < total_cells {
                combined.taint_from(fewest, total_cells);
            }
        }
        let mut merges: BTreeMap<u32, (u32, Kind)> = BTreeMap::new();

        // 1a. Existing multi-cell params on any member of the line (from `Body::groups()`):
        // unify across all members when every other member is safe and no caller passed conflicting spans.
        let mut member_wide: BTreeMap<(u32, u32), Vec<Kind>> = BTreeMap::new();
        for member in members {
            let Some(sig) = project.signatures.get(member) else {
                continue;
            };
            let mut cell = 0u32;
            for param in &sig.params {
                if param.cells >= 2 && cell > 0 {
                    member_wide
                        .entry((cell, param.cells))
                        .or_default()
                        .push(param.kind.clone());
                }
                cell = cell.saturating_add(param.cells);
            }
        }
        let mut occupied: BTreeSet<u32> = BTreeSet::new();
        for ((c, k), mut kinds) in member_wide {
            let Some(end) = c.checked_add(k).filter(|&end| end <= total_cells) else {
                continue;
            };
            if (c..end).any(|cell| occupied.contains(&cell)) {
                continue;
            }
            if !combined.no_conflict(c, k) {
                continue;
            }
            if !members
                .iter()
                .all(|m| safe_for_wide(project, read, *m, c, k))
            {
                continue;
            }
            if let Some(sources) = combined.wide.get(&(c, k)) {
                let caller_kind = resolve_wide_sources(project, sources, k);
                if !matches!(caller_kind, Kind::Aggregate(_)) {
                    kinds.push(caller_kind);
                }
            }
            let kind = join_wide_kinds(kinds, k);
            merges.insert(c, (k, kind));
            occupied.extend(c..end);
        }

        // 1b. Caller-driven multi-cell merges: every observed caller passed `(c, k)` at `[c .. c + k]`.
        if !caller_blind {
            for (&(c, k), sources) in &combined.wide {
                if c == 0 {
                    continue;
                }
                let Some(end) = c.checked_add(k).filter(|&end| end <= total_cells) else {
                    continue;
                };
                if (c..end).any(|cell| occupied.contains(&cell)) {
                    continue;
                }
                if !combined.agrees_on(c, k) {
                    continue;
                }
                if !members
                    .iter()
                    .all(|m| safe_for_wide(project, read, *m, c, k))
                {
                    continue;
                }
                let kind = resolve_wide_sources(project, sources, k);
                merges.insert(c, (k, kind));
                occupied.extend(c..end);
            }
        }

        if !merges.is_empty() {
            for member in members {
                if let Some(sig) = project.signatures.get_mut(member) {
                    any_changed |= apply_wide_merges(sig, &merges);
                }
            }
        }
    }

    // 2. Standalone (non-virtual) functions: merge when all observed callers pass `(c, k)` and body is safe.
    for (key, mut combined) in fn_spans {
        if is_unseen(&key) || unread_called.contains(&key) || raw_taken.contains(&key) {
            continue;
        }
        let Some(total_cells) = project
            .signatures
            .get(&key)
            .filter(|sig| settled(sig))
            .and_then(|sig| {
                sig.params
                    .iter()
                    .try_fold(0u32, |sum, p| sum.checked_add(p.cells))
            })
        else {
            continue;
        };
        if let Some(fewest) = fn_fewest.get(&key).copied() {
            if fewest < total_cells {
                combined.taint_from(fewest, total_cells);
            }
        }
        let is_instance = project.members.get(&key).is_some_and(|m| !m.is_static);
        let mut merges: BTreeMap<u32, (u32, Kind)> = BTreeMap::new();
        let mut occupied: BTreeSet<u32> = BTreeSet::new();
        for (&(c, k), sources) in &combined.wide {
            if is_instance && c == 0 {
                continue;
            }
            let Some(end) = c.checked_add(k).filter(|&end| end <= total_cells) else {
                continue;
            };
            if (c..end).any(|cell| occupied.contains(&cell)) {
                continue;
            }
            if !combined.agrees_on(c, k) {
                continue;
            }
            if !safe_for_wide(project, read, key, c, k) {
                continue;
            }
            // Only merge if the function actually has 1-cell Unknown params (not already merged).
            let needs_merge = project.signatures.get(&key).is_some_and(|sig| {
                param_at(sig, c)
                    .and_then(|n| sig.params.get(n))
                    .is_some_and(|p| p.cells == 1)
            });
            if !needs_merge {
                continue;
            }
            let kind = resolve_wide_sources(project, sources, k);
            merges.insert(c, (k, kind));
            occupied.extend(c..end);
        }
        if !merges.is_empty() {
            if let Some(sig) = project.signatures.get_mut(&key) {
                any_changed |= apply_wide_merges(sig, &merges);
            }
        }
    }

    any_changed
}

/// Records one 1-cell parameter hint inferred by `passes::types` during `typed_part`.
pub(super) fn record_param_hint(
    part: &mut Project,
    key: FunctionKey,
    cell: u32,
    kind: Kind,
    stated: bool,
) {
    if stated {
        if part.arguments.proved_param_hints.contains_key(&(key, cell)) {
            return;
        }
        part.arguments
            .stated_param_hints
            .entry((key, cell))
            .or_insert(kind);
        part.stated.cells.entry(key).or_default().insert(cell);
    } else {
        part.arguments
            .proved_param_hints
            .entry((key, cell))
            .or_insert(kind);
    }
}

/// Parameter hints keyed by `(callee, cell)`.
pub(crate) type ParamHintMap = BTreeMap<(FunctionKey, u32), Kind>;

/// Extracts proved and stated parameter hints from `parts` before `layouts::refine` consumes them.
pub(crate) fn take_param_hints(parts: &mut [Project]) -> (ParamHintMap, ParamHintMap) {
    let mut proved = BTreeMap::new();
    let mut stated = BTreeMap::new();
    for part in parts {
        for (k, v) in std::mem::take(&mut part.arguments.proved_param_hints) {
            proved.entry(k).or_insert(v);
        }
        for (k, v) in std::mem::take(&mut part.arguments.stated_param_hints) {
            stated.entry(k).or_insert(v);
        }
    }
    (proved, stated)
}

/// Reverts previously applied `passes::types` parameter hints before `by_calls` re-runs in `refine`.
pub(crate) fn revert_param_hints(project: &mut Project) {
    for ((key, cell), _) in std::mem::take(&mut project.arguments.applied_param_hints) {
        let Some(sig) = project.signatures.get_mut(&key) else {
            continue;
        };
        if let Some(param) = param_at(sig, cell).and_then(|n| sig.params.get_mut(n)) {
            if param.cells == 1 {
                param.kind = Kind::Unknown;
            }
        }
    }
}

/// Applies accumulated proved and stated `passes::types` parameter hints into `project.signatures`
/// (without clobbering already-settled non-`Unknown` kinds), records stated ones in
/// `project.stated.cells`, and refreshes virtual slot overrides and `project.slot_params`.
pub(crate) fn apply_param_hints(
    project: &mut Project,
    proved: BTreeMap<(FunctionKey, u32), Kind>,
    stated: BTreeMap<(FunctionKey, u32), Kind>,
) {
    for (k, v) in proved {
        project.arguments.proved_param_hints.entry(k).or_insert(v);
    }
    for (k, v) in stated {
        project.arguments.stated_param_hints.entry(k).or_insert(v);
    }
    let proved_all = project.arguments.proved_param_hints.clone();
    let stated_all = project.arguments.stated_param_hints.clone();
    let slot_families = project.arguments.slot_families.clone();
    let unread_params = project.arguments.unread_params.clone();

    let mut applied = Vec::new();
    // 1. Apply proved parameter hints first so they are never marked stated.
    for ((key, cell), kind) in &proved_all {
        let Some(sig) = project.signatures.get_mut(key).filter(|s| settled(s)) else {
            continue;
        };
        if let Some(param) = param_at(sig, *cell).and_then(|n| sig.params.get_mut(n)) {
            if param.cells == 1 && param.kind == Kind::Unknown {
                param.kind = kind.clone();
                applied.push((*key, *cell, false));
            }
        }
    }
    applied.extend(shared::overridden_refined(project, &slot_families));

    // 2. Apply stated parameter hints (`names` + `Pass::NativeTypes`) to any remaining `Unknown` slots.
    for ((key, cell), kind) in &stated_all {
        let Some(sig) = project.signatures.get_mut(key).filter(|s| settled(s)) else {
            continue;
        };
        if let Some(param) = param_at(sig, *cell).and_then(|n| sig.params.get_mut(n)) {
            if param.cells == 1 && param.kind == Kind::Unknown {
                param.kind = kind.clone();
                project.stated.cells.entry(*key).or_default().insert(*cell);
                applied.push((*key, *cell, true));
            }
        }
    }
    applied.extend(shared::overridden_refined(project, &slot_families));

    for (key, cell, is_stated) in applied {
        project
            .arguments
            .applied_param_hints
            .insert((key, cell), is_stated);
    }
    shared::refresh_slot_params(project, &slot_families, &unread_params);
}

/// Drops stated-grade parameter hint state when `signatures::switched` reverts stated entries.
pub(super) fn clear_stated_hints(project: &mut Project) {
    project.arguments.stated_param_hints.clear();
    project
        .arguments
        .applied_param_hints
        .retain(|_, is_stated| !*is_stated);
}

/// The kind of the one cell `key` hands back, where its returns may type it: a settled signature of one returned cell that says no more than a reference.
fn open_result(project: &Project, key: &FunctionKey) -> Option<Kind> {
    let held = project.signatures.get(key).filter(|held| settled(held))?;
    let open = held.returns == 1 && matches!(held.result, Kind::Unknown | Kind::Pointer);
    open.then(|| held.result.clone())
}

/// What `open_lines` reads off the calls the code makes, besides the project.
struct Ways<'a> {
    read: &'a BTreeMap<FunctionKey, Calls>,
    resolved: &'a BTreeMap<Slot, Option<Vec<FunctionKey>>>,
    /// The functions some way into which no call shows, whatever slot holds them.
    shut: &'a BTreeSet<FunctionKey>,
    foreign: &'a BTreeSet<(TypeKey, u32, FunctionKey)>,
    /// The slots code no part read calls through, by the type it names.
    unseen: &'a BTreeSet<Slot>,
}

/// The least functions of the lines a call through `slot` may run a function of; `None` where that is not known.
// ⚠ A call through a class runs what the object's type holds in the slot: what the class or a
// base holds, or an override of it, all of one line, or where neither holds one, what a type
// under the class holds. A call through an interface runs what a type that lists it holds from
// the slot its base list states, which the interface's implemented slots name. A call through a
// type of the runtime runs a script's function only in a slot of the runtime's object type, in
// one of a builtin class a line runs up through, or in one an interface's slot names: no line
// `open_lines` keeps holds a function in any of those.
fn reached(
    project: &Project,
    shared: &Shared,
    children: &BTreeMap<TypeKey, Vec<TypeKey>>,
    (ty, slot): Slot,
) -> Option<Vec<FunctionKey>> {
    let ty = ty?;
    if ty.builtin().is_some() {
        return Some(Vec::new());
    }
    let facts = project.types.get(&ty)?;
    let held = project.slot(ty, slot);
    let implemented = (project.implemented.get(&ty)).and_then(|slots| slots.get(&slot));
    let under = match held {
        Some(_) => Vec::new(),
        None => shared::below(project, children, ty, slot),
    };
    let targets: Vec<FunctionKey> = (held.into_iter())
        .chain(implemented.into_iter().flatten().copied())
        .chain(under)
        .collect();
    // ⚠ A class no base of which, up to the runtime, holds the slot runs what a type under it
    // holds there or nothing. One with a base the project does not hold may inherit it from what
    // no table here says.
    if targets.is_empty() && facts.base.is_some() && !stated_up(project, ty) {
        return None;
    }
    let roots = shared.roots();
    let mut found: Vec<FunctionKey> = (targets.iter())
        .map(|target| roots.get(target).copied())
        .collect::<Option<_>>()?;
    found.sort_unstable();
    found.dedup();
    Some(found)
}

/// Whether the project holds every base of `ty` up to a type of the runtime.
fn stated_up(project: &Project, ty: TypeKey) -> bool {
    let mut at = ty;
    for _ in 0..MAX_BASES {
        if at.builtin().is_some() {
            return true;
        }
        match project.types.get(&at).map(|facts| facts.base) {
            Some(Some(base)) => at = base,
            Some(None) | None => return false,
        }
    }
    false
}

/// Whether `ty` is a script class whose bases are script classes up to the runtime's object type, which derives from nothing and implements nothing.
fn rooted(project: &Project, ty: TypeKey) -> bool {
    let mut at = ty;
    for _ in 0..MAX_BASES {
        let Some(facts) = project.types.get(&at).filter(|_| at.builtin().is_none()) else {
            return false;
        };
        match facts.base {
            _ if facts.is_value() => return false,
            Some(OBJECT) => return true,
            Some(base) => at = base,
            None => return false,
        }
    }
    false
}

/// The lines of slots every way into which is a call read code makes, or what a program being read does, by each function of them: the least function of its line; and each such line.
// ⚠ Each way into a function a slot holds, and how it is closed:
// - a call that names a function of the line, or goes through a slot that may run one, in code
//   read: each hands its arguments to the whole line, whichever function it runs;
// - a reference taken to a function of the line, or a delegate of a slot that may run one: the
//   line is left untyped, as is one a call whose cells are not said may run, or a function of
//   which a caller whose calls were not read calls;
// - code no part read, which may call what it names and through any slot it names: a line of a
//   function so named, or one a call through that slot of the type it names may run, is left
//   untyped, and where it names no type, every line with a function in a slot of that number;
// - a call through a slot no table resolves: every line with a function in a slot of its number
//   is left untyped;
// - the runtime, which knows no script type and calls a script's function through a slot only
//   through a type of its own: its object type's slots, any slot of a builtin class a line runs
//   up through, or a slot of its own interfaces. A line is kept only where every type that holds
//   a function of it is a script class whose bases are script classes up to the object type,
//   each in a slot past that type's, and no function of it fills a slot of an interface that is
//   the runtime's or one the project does not hold. A script's interface is called through by
//   script code alone, which `reached` resolves by the slots it implements;
// - a program read from a listing, which states no type table: none of its functions is typed;
// - a table that holds a function of the line where the project keeps no slot of the type for it
//   (an instance, in another program, of a generic type): the line is left untyped;
// - a program no part read, whose types may derive from those that hold the line's functions: the
//   line takes types only where every program its functions, those types and every type under
//   them are of was read whole, which `Round` asks of `Outside::closed`.
fn open_lines(
    project: &Project,
    shared: &Shared,
    children: &BTreeMap<TypeKey, Vec<TypeKey>>,
    ways: &Ways<'_>,
) -> Kept {
    let roots = shared.roots();
    // Why each line is left untyped, the first reason, and why each slot is not resolved: for a census.
    let mut why: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut tell = |what: &'static str| *why.entry(what).or_default() += 1;
    let mut holders: BTreeMap<FunctionKey, Vec<(TypeKey, u32)>> = BTreeMap::new();
    for (ty, facts) in &project.types {
        for (slot, function) in &facts.slots {
            holders.entry(*function).or_default().push((*ty, *slot));
        }
    }
    // ⚠ The runtime calls through its own interfaces only: one that is a script type is called
    // through by script code alone, which `reached` resolves by the slots it implements.
    let runtimes = (project.implemented.iter()).filter(|(interface, _)| {
        interface.builtin().is_some() || !project.types.contains_key(*interface)
    });
    let implementing: BTreeSet<FunctionKey> = runtimes
        .flat_map(|(_, slots)| slots.values().flatten())
        .copied()
        .collect();
    let mut lost: BTreeSet<FunctionKey> = BTreeSet::new();
    // ⚠ A slot number code no part read calls through is taken to be called through every type,
    // but where the type it names is known too: then it reaches what that slot of that type may run.
    let explained: BTreeSet<u32> = ways.unseen.iter().map(|(_, slot)| *slot).collect();
    let mut unresolved: BTreeSet<u32> = (project.unseen_slots.iter())
        .filter(|slot| **slot == ANY || !explained.contains(slot))
        .copied()
        .collect();
    for (ty, slot, function) in ways.foreign {
        if project.slot(*ty, *slot) != Some(*function) {
            lost.extend(roots.get(function));
        }
    }
    for calls in ways.read.values() {
        let unsaid = (calls.sent.iter()).filter(|sent| sent.cell == UNSAID);
        let unsaid = unsaid.filter_map(|sent| match sent.to {
            To::Slot(slot) => Some(slot),
            To::Function(_) => None,
        });
        for slot in unsaid.chain(calls.delegates.iter().copied()) {
            match ways.resolved.get(&slot) {
                Some(Some(reached)) => lost.extend(reached.iter().copied()),
                _ => {
                    unresolved.insert(slot.1);
                }
            }
        }
    }
    for slot in ways.unseen {
        match ways.resolved.get(slot) {
            Some(Some(reached)) => lost.extend(reached.iter().copied()),
            _ => {
                unresolved.insert(slot.1);
            }
        }
    }
    for (slot, reached) in ways.resolved {
        if reached.is_none() {
            unresolved.insert(slot.1);
            tell(match slot.0 {
                None => "slots unresolved: through no key",
                Some(ty) if !project.types.contains_key(&ty) => {
                    "slots unresolved: through a type the project lacks"
                }
                Some(_) => "slots unresolved: through a class whose objects run nothing held",
            });
        }
    }
    let every = unresolved.contains(&ANY);
    let mut by_root: BTreeMap<FunctionKey, Vec<FunctionKey>> = BTreeMap::new();
    for (member, root) in roots {
        by_root.entry(*root).or_default().push(*member);
    }
    // The homes of every type under each type, worked out once a type.
    let mut homes_under: BTreeMap<TypeKey, BTreeSet<u32>> = BTreeMap::new();
    let mut lines = BTreeMap::new();
    let mut kept = BTreeMap::new();
    for (root, functions) in by_root {
        if every || lost.contains(&root) {
            tell(match every {
                true => "lines: code no part read may call through any slot",
                false => "lines: a delegate, a call of unsaid cells or a foreign table reaches",
            });
            continue;
        }
        let mut line = Line {
            functions,
            ..Line::default()
        };
        let mut cells: Option<u32> = None;
        let mut whole = true;
        for function in &line.functions {
            let held = project
                .signatures
                .get(function)
                .filter(|held| settled(held));
            let own = held.and_then(|held| {
                (held.params.iter()).try_fold(0u32, |sum, param| sum.checked_add(param.cells))
            });
            let alike = cells.is_none_or(|cells| Some(cells) == own);
            let holds = holders.get(function).map(Vec::as_slice).unwrap_or_default();
            let shut = ways.shut.contains(function) || implementing.contains(function);
            if own.is_none() || !alike || holds.is_empty() || shut {
                tell(if own.is_none() || !alike {
                    "lines: cells unsettled or unlike"
                } else if holds.is_empty() {
                    "lines: a function no class table holds"
                } else if implementing.contains(function) {
                    "lines: a function fills a slot of an interface of the runtime"
                } else {
                    "lines: a function referred to, or named by code not read"
                });
                whole = false;
                break;
            }
            cells = own;
            line.homes.insert(function.program());
            for (ty, slot) in holds {
                let runtime = *slot < OBJECT_SLOTS || unresolved.contains(slot);
                if runtime || !rooted(project, *ty) {
                    tell(if *slot < OBJECT_SLOTS {
                        "lines: a slot of the runtime's object type"
                    } else if unresolved.contains(slot) {
                        "lines: a slot of a number some call or code not read leaves unresolved"
                    } else {
                        "lines: a class not under the runtime's object type alone"
                    });
                    whole = false;
                    break;
                }
                let homes = homes_under
                    .entry(*ty)
                    .or_insert_with(|| under(project, children, *ty));
                line.homes.extend(homes.iter().copied());
            }
            if !whole {
                break;
            }
        }
        let Some(cells) = cells.filter(|_| whole) else {
            continue;
        };
        line.cells = cells;
        for function in &line.functions {
            lines.insert(*function, root);
        }
        kept.insert(root, line);
    }
    Kept {
        lines,
        members: kept,
        why,
    }
}

/// The lines `open_lines` keeps, and why it leaves each other untyped.
struct Kept {
    lines: BTreeMap<FunctionKey, FunctionKey>,
    members: BTreeMap<FunctionKey, Line>,
    /// For a census.
    why: BTreeMap<&'static str, usize>,
}

/// The homes of `ty` and of every type under it.
// Each type is visited once, so a ring of bases ends.
fn under(
    project: &Project,
    children: &BTreeMap<TypeKey, Vec<TypeKey>>,
    ty: TypeKey,
) -> BTreeSet<u32> {
    let mut homes = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![ty];
    while let Some(at) = pending.pop() {
        if !seen.insert(at) {
            continue;
        }
        homes.extend(project.types.get(&at).map(|facts| facts.home));
        pending.extend(children.get(&at).into_iter().flatten().copied());
    }
    homes
}

/// How many functions with parameters each way no call shows reaches.
#[cfg(test)]
fn ways(
    project: &Project,
    open: &BTreeMap<FunctionKey, Open>,
    read: &BTreeMap<FunctionKey, Calls>,
    blind: &BTreeSet<FunctionKey>,
) -> BTreeMap<&'static str, usize> {
    use super::ANY;
    let with = |key: &FunctionKey| {
        project
            .signatures
            .get(key)
            .is_some_and(|held| !held.params.is_empty())
    };
    let mut slots: BTreeSet<FunctionKey> = BTreeSet::new();
    for facts in project.types.values() {
        slots.extend(facts.slots.values().copied());
    }
    for by in project.implemented.values() {
        slots.extend(by.values().flatten().copied());
    }
    let taken: BTreeSet<FunctionKey> = open
        .values()
        .flat_map(|waits| waits.taken.iter().copied())
        .collect();
    let anywhere: BTreeSet<u32> = (project.unseen.iter())
        .filter(|key| key.at() == ANY)
        .map(|key| key.program())
        .collect();
    let named: BTreeSet<FunctionKey> = project
        .unseen
        .iter()
        .filter(|key| key.at() != ANY)
        .copied()
        .collect();
    let unread: BTreeSet<FunctionKey> = (project.calls.iter())
        .filter(|(caller, _)| !read.contains_key(caller))
        .flat_map(|(_, callees)| callees.iter().copied())
        .collect();
    let mut ways = BTreeMap::new();
    let all = project.signatures.keys().filter(|key| with(key));
    ways.insert("functions with parameters", all.clone().count());
    ways.insert(
        "of them blind",
        all.clone().filter(|key| blind.contains(key)).count(),
    );
    ways.insert(
        "in a slot",
        all.clone().filter(|key| slots.contains(key)).count(),
    );
    ways.insert(
        "taken",
        all.clone().filter(|key| taken.contains(key)).count(),
    );
    ways.insert(
        "of a program code not read may call any of",
        all.clone()
            .filter(|key| anywhere.contains(&key.program()))
            .count(),
    );
    ways.insert(
        "named by code not read",
        all.clone().filter(|key| named.contains(key)).count(),
    );
    ways.insert(
        "called by a function not read",
        all.filter(|key| unread.contains(key)).count(),
    );
    ways.insert("programs code not read may call any of", anywhere.len());
    ways
}

/// What a source is, for the node it is handed to.
enum Value {
    /// What it is, and the plain kind its cell is widened as where its form or a proof says.
    Known(Found, Option<Plain>),
    /// What the nodes this typing types are: a parameter cell passed on, a result handed back, or the results of the lines a call through a slot may run.
    Nodes(Vec<Node>),
    /// What may be anything.
    Vague,
}

/// The script types a project holds of objects not held in place, which a cell may be typed as.
fn object(project: &Project, ty: TypeKey) -> bool {
    let facts = project.types.get(&ty).filter(|_| ty.builtin().is_none());
    facts.is_some_and(|facts| !facts.is_value())
}

/// The script object type `kind` refers to, where it is one.
fn object_kind(project: &Project, kind: &Kind) -> Option<TypeKey> {
    match kind {
        Kind::Object(name) => TypeKey::of_name(name).filter(|ty| object(project, *ty)),
        _ => None,
    }
}

/// `kind` where it is an object of a script type, or an array of such.
fn referred(project: &Project, kind: &Kind) -> Option<Kind> {
    let held = match kind {
        Kind::Array(held) => held,
        kind => kind,
    };
    object_kind(project, held).map(|_| kind.clone())
}

/// The nearest script object type every one of `types` is; `None` for none.
fn nearest(project: &Project, types: &[TypeKey]) -> Option<TypeKey> {
    let mut found = Found::default();
    for ty in types {
        found.join(&Found::of(Kind::Object(ty.to_string())));
    }
    let kind = resolved(project, &found).filter(|_| !found.dead)?;
    object_kind(project, &kind)
}

/// One typing of the nodes, with `typed` what the round before typed, which a field is read through.
struct Round<'a> {
    project: &'a Project,
    arguments: &'a Arguments,
    typed: &'a BTreeMap<Node, Kind>,
    /// Whether a field the layouts type says what it holds: not before the fields are settled for the last time.
    fields: bool,
    /// The kept lines, by their least function, every program of which was read whole.
    live: &'a BTreeSet<FunctionKey>,
}

/// The kept lines of `arguments`, by their least function, every program of which `project` says was read whole.
fn live(project: &Project, arguments: &Arguments) -> BTreeSet<FunctionKey> {
    let closed = |program: &u32| project.outside.closed.binary_search(program).is_ok();
    let members = arguments.members.iter();
    let whole = members.filter(|(_, line)| line.homes.iter().all(closed));
    whole.map(|(root, _)| *root).collect()
}

/// What one typing finds before the nodes are typed: what each is handed, which may be anything, and the nodes each hands on to.
#[derive(Default)]
struct Graph {
    found: BTreeMap<Node, Found>,
    /// The plain kinds each node's values widen its cell as, where they say: of a value proved of a kind, its kind's widening; of a load or a cast, its own.
    widths: BTreeMap<Node, BTreeSet<Plain>>,
    vague: BTreeSet<Node>,
    /// The nodes some value of which is only what a natives list states.
    stated: BTreeSet<Node>,
    /// The nodes some value of which a call through a slot hands back that `resolves` does not: of an object type alone.
    unheld: BTreeSet<Node>,
    onward: BTreeMap<Node, Vec<Node>>,
    edges: usize,
}

impl Round<'_> {
    /// The cell whose calls say what `cell` of `key` is handed, where the calls may type it: its own, or its line's under the line's least function.
    fn at(&self, key: &FunctionKey, cell: u32) -> Option<(FunctionKey, u32)> {
        if let Some(root) = self.arguments.lines.get(key) {
            let open =
                self.live.contains(root) && self.arguments.cells.contains_key(&(*root, cell));
            return open.then_some((*root, cell));
        }
        let open = (!self.arguments.blind.contains(key)
            || (cell == 0 && self.arguments.receiver_only_open.contains(key)))
            && open_cell(self.project, key, cell).is_some();
        open.then_some((*key, cell))
    }

    /// Whether the gathered cell `cell` is one a round types: not one of a line some program of which was not read whole.
    fn counts(&self, cell: &(FunctionKey, u32)) -> bool {
        !self.arguments.members.contains_key(&cell.0) || self.live.contains(&cell.0)
    }

    /// The least functions of the lines a call through slot `slot` of an object of `ty` may run, where each is kept and every program of it was read whole; `None` where the call may run another function, or none a script states.
    // ⚠ A line the runtime may fill a slot of with its own function, or one a program not read
    // whole may hold more of, is never kept.
    fn lines(&self, ty: TypeKey, slot: u32) -> Option<&[FunctionKey]> {
        let roots = self.arguments.slots.get(&(Some(ty), slot))?.as_deref()?;
        let kept = |root: &FunctionKey| {
            self.arguments.members.contains_key(root) && self.live.contains(root)
        };
        (!roots.is_empty() && roots.iter().all(kept)).then_some(roots)
    }

    /// The type of the receiver `cell` of `key` is, where it is one: the first cell of an instance member of a script object type.
    // ⚠ A member is called on its owner's objects alone, through a slot or by name, and a `Param`
    // source is only ever a parameter its function leaves as it came.
    fn receiver(&self, key: &FunctionKey, cell: u32) -> Option<TypeKey> {
        let member = self
            .project
            .members
            .get(key)
            .filter(|member| !member.is_static)?;
        let params = self
            .project
            .signatures
            .get(key)
            .map(|held| held.params.len());
        let owner = Some(member.owner).filter(|owner| object(self.project, *owner))?;
        (cell == 0 && params.is_some_and(|n| n > 0)).then_some(owner)
    }

    /// What the parameter `cell` of `key` is by what else than the calls types it: its receiver's type, its signature's object type, or an `int` every call is proved to widen by its sign that its own code reads as one.
    // ⚠ A plain kind a function's own code gives its parameter is how it reads the cell, never
    // how a caller widened it: only `widened` says that, and only of an `int`.
    fn stated(&self, key: &FunctionKey, cell: u32) -> Option<Kind> {
        if let Some(owner) = self.receiver(key, cell) {
            return Some(Kind::Object(owner.to_string()));
        }
        let held = self.project.signatures.get(key)?;
        let param = held.params.get(param_at(held, cell)?)?;
        if param.cells != 1 {
            return None;
        }
        let widened = (self.project.widened.get(key)).is_some_and(|cells| cells.contains(&cell));
        match &param.kind {
            Kind::I32 if widened => Some(Kind::I32),
            kind => referred(self.project, kind),
        }
    }

    /// What the one cell `key` hands back is by what else than its returns types it: an object of a script type or an array of such, or the plain kind its settled signature proves every cell it hands back is widened as.
    fn stated_result(&self, key: &FunctionKey) -> Option<Kind> {
        let held = self.project.signatures.get(key);
        let held = held.filter(|held| settled(held) && held.returns == 1)?;
        match Plain::of(&held.result) {
            Some(plain) => Some(plain.kind()),
            None => referred(self.project, &held.result),
        }
    }

    /// What the values `source`, read in the code of `caller`, are, where one kind is all of them: an object of one script type, an array of such, or a plain kind.
    fn kind_of(&self, caller: &FunctionKey, source: &Source) -> Option<Kind> {
        let project = self.project;
        let object = |ty: TypeKey| object(project, ty).then(|| Kind::Object(ty.to_string()));
        match source {
            Source::Made(ty) | Source::Cast(ty) => object(*ty),
            Source::Is(plain) => Some(plain.kind()),
            Source::Wide(_) | Source::Number(..) => None,
            // ⚠ A call fits the list's word only where its arguments fill the cells the list says.
            Source::Native(native, cells) => {
                let (stated, takes) = project.natives_stated.get(native)?;
                (takes == cells).then(|| Plain::of(stated).map(Plain::kind))?
            }
            Source::Param(n) => match (self.receiver(caller, *n), self.at(caller, *n)) {
                (Some(owner), _) => object(owner),
                (None, Some(cell)) => self.typed.get(&Node::Cell(cell.0, cell.1)).cloned(),
                // ⚠ Only a likely reading types a cell no round may: the rounds hold none here.
                (None, None) => (self.stated(caller, *n))
                    .or_else(|| self.typed.get(&Node::Cell(*caller, *n)).cloned()),
            },
            Source::Result(key) => match self.arguments.results.contains_key(key) {
                true => self.typed.get(&Node::Result(*key)).cloned(),
                false => self.stated_result(key),
            },
            Source::Slot(ty, slot) => {
                let typed = self.lines(*ty, *slot).and_then(|roots| {
                    let kinds = roots.iter().map(|root| self.typed.get(&Node::Line(*root)));
                    let kinds: Option<Vec<&Kind>> = kinds.collect();
                    let nodes: Vec<Node> = roots.iter().map(|root| Node::Line(*root)).collect();
                    let agreed = agreed(project, &kinds?)?;
                    let held =
                        matches!(agreed, Kind::Object(_)) || self.resolves(*ty, *slot, &nodes);
                    held.then_some(agreed)
                });
                match typed {
                    Some(kind) => Some(kind),
                    None => {
                        let held = project.slot_result(*ty, *slot)?;
                        match Plain::of(held) {
                            Some(plain) => Some(plain.kind()),
                            None => referred(project, held),
                        }
                    }
                }
            }
            Source::Field { .. } | Source::Element(_) if !self.fields => None,
            Source::Field { of, offset } => {
                let ty = object_kind(project, &self.kind_of(caller, of)?)?;
                let field = project.field(ty, *offset)?;
                (field.bytes == 8).then(|| referred(project, &field.kind))?
            }
            Source::Element(of) => match self.kind_of(caller, of)? {
                Kind::Array(held) => referred(project, &held),
                _ => None,
            },
            Source::Global {
                program,
                offset,
                statics,
            } => {
                let info = project.programs.get(program)?;
                let table = match statics {
                    true => &info.statics,
                    false => &info.globals,
                };
                referred(project, table.get(offset)?)
            }
        }
    }

    fn value(&self, caller: &FunctionKey, source: &Source) -> Value {
        match source {
            Source::Param(n) => {
                if let (None, Some(cell)) = (self.receiver(caller, *n), self.at(caller, *n)) {
                    return Value::Nodes(vec![Node::Cell(cell.0, cell.1)]);
                }
            }
            Source::Result(key) if self.arguments.results.contains_key(key) => {
                return Value::Nodes(vec![Node::Result(*key)]);
            }
            // ⚠ A line whose result the project already states a plain kind of is no node a round
            // types plain: what it hands back is that kind.
            Source::Slot(ty, slot) => {
                if let Some(roots) = self.lines(*ty, *slot) {
                    if !roots.iter().all(|root| self.line_said(root)) {
                        return Value::Nodes(roots.iter().map(|root| Node::Line(*root)).collect());
                    }
                }
            }
            // A constant is a bound: a value of every kind that holds it, and of none by itself.
            Source::Number(cell, odd) => {
                let bound = Found {
                    lo: (*cell).min(0),
                    hi: (*cell).max(0),
                    odd: *odd,
                    ..Found::default()
                };
                return Value::Known(bound, None);
            }
            Source::Wide(plain) => return Value::Known(Found::default(), Some(*plain)),
            _ => {}
        }
        match self.kind_of(caller, source).filter(said) {
            Some(kind) => {
                // ⚠ A list's word on a native's result says nothing of the cell above it.
                let width = match source {
                    Source::Native(..) => None,
                    _ => Plain::of(&kind),
                };
                Value::Known(Found::of(kind), width)
            }
            None => {
                let width = match source {
                    Source::Result(key) => self.project.result_widths.get(key).and_then(Plain::of),
                    Source::Slot(ty, slot) => {
                        self.project.slot_width(*ty, *slot).and_then(Plain::of)
                    }
                    _ => None,
                };
                match width {
                    Some(wide) => Value::Known(Found::default(), Some(wide)),
                    None => Value::Vague,
                }
            }
        }
    }

    /// Notes what `held` says `node` is handed, each source read in the code of the function that holds it.
    fn gather(&self, graph: &mut Graph, node: Node, held: &Gathered) {
        let mine = graph.found.entry(node).or_default();
        // What the calls that say hand a cell some call hands anything proves nothing of it.
        if held.spoiled {
            graph.vague.insert(node);
            return;
        }
        for (caller, source) in &held.from {
            match self.value(caller, source) {
                Value::Known(found, width) => {
                    mine.join(&found);
                    if let Some(width) = width {
                        graph.widths.entry(node).or_default().insert(width);
                    }
                    if matches!(source, Source::Native(..)) {
                        graph.stated.insert(node);
                    }
                }
                Value::Nodes(from) => {
                    if let Source::Slot(ty, slot) = source {
                        if !self.resolves(*ty, *slot, &from) {
                            graph.unheld.insert(node);
                        }
                    }
                    for from in from {
                        graph.onward.entry(from).or_default().push(node);
                        graph.edges += 1;
                    }
                }
                Value::Vague => {
                    graph.vague.insert(node);
                }
            }
        }
    }

    /// Whether a call through slot `slot` of `ty` runs the one kept line under `roots` by the function `ty` itself holds in the slot: a plain kind a typing gives the line is then the slot result of that very function.
    // ⚠ A call that may run a function only a type under `ty` holds is still a call of the
    // line, but a run holding the line's kind to it sees no function to hold it by.
    fn resolves(&self, ty: TypeKey, slot: u32, roots: &[Node]) -> bool {
        let held = self.project.slot(ty, slot);
        let root = held.and_then(|held| self.arguments.lines.get(&held));
        matches!((roots, root), ([Node::Line(one)], Some(root)) if one == root)
    }

    /// Notes what a call through the slot of the kept line under `root` hands back: what any function of the line does.
    fn line(&self, graph: &mut Graph, root: FunctionKey, line: &Line) {
        let node = Node::Line(root);
        let mine = graph.found.entry(node).or_default();
        for function in &line.functions {
            if self.arguments.results.contains_key(function) {
                graph
                    .onward
                    .entry(Node::Result(*function))
                    .or_default()
                    .push(node);
                graph.edges += 1;
                continue;
            }
            match self.stated_result(function).filter(said) {
                Some(kind) => {
                    if let Some(width) = Plain::of(&kind) {
                        graph.widths.entry(node).or_default().insert(width);
                    }
                    mine.join(&Found::of(kind));
                }
                None => {
                    if let Some(width) =
                        self.project.result_widths.get(function).and_then(Plain::of)
                    {
                        graph.widths.entry(node).or_default().insert(width);
                    } else {
                        graph.vague.insert(node);
                    }
                }
            }
        }
    }

    /// The script type, or the array of one, each open parameter cell of a function no slot holds is likely of, by what the calls that say hand it: `typed` holds what the rounds proved and what the likely round before read.
    fn likely(&self) -> BTreeMap<(FunctionKey, u32), Kind> {
        let project = self.project;
        let arguments = self.arguments;
        let object = |kind: &Kind| object_kind(project, kind).is_some();
        let mut read = BTreeMap::new();
        for (place, held) in arguments.cells.iter().chain(&arguments.dim) {
            let (key, cell) = *place;
            let shut = arguments.members.contains_key(&key)
                || arguments.receiver_only_open.contains(&key)
                || arguments.changed.contains(place)
                || self.receiver(&key, cell).is_some()
                || open_cell(project, &key, cell).is_none();
            if shut {
                continue;
            }
            let mut all = Found::default();
            // The arrays handed: two kinds of array are no kind, and an array is no object.
            let mut arrays: Vec<Kind> = Vec::new();
            let (mut objects, mut unknown) = (0usize, held.vague);
            let mut refuted = false;
            for (caller, source) in &held.from {
                if let Some(array @ Kind::Array(_)) = self.kind_of(caller, source) {
                    arrays.push(array);
                    continue;
                }
                match self.value(caller, source) {
                    // ⚠ A value of a plain kind, or one widened as one, is no reference.
                    Value::Known(found, width) => {
                        let kind = found.kind.as_ref();
                        refuted |= width.is_some() || kind.is_some_and(|kind| !object(kind));
                        objects += usize::from(kind.is_some());
                        all.join(&found);
                    }
                    Value::Nodes(nodes) => {
                        for node in nodes {
                            match self.typed.get(&node) {
                                Some(kind) if object(kind) => {
                                    objects += 1;
                                    all.join(&Found::of(kind.clone()));
                                }
                                Some(array @ Kind::Array(_)) => arrays.push(array.clone()),
                                Some(_) => refuted = true,
                                None => unknown += 1,
                            }
                        }
                    }
                    Value::Vague => unknown += 1,
                }
            }
            // A constant other than null is neither.
            if refuted || all.dead || !holds(&Kind::Pointer, &all) {
                continue;
            }
            let alike = arrays.windows(2).all(|pair| pair[0] == pair[1]);
            // ⚠ A call that says nothing may hand a sibling of the type the others agree on: so many
            // more must say than do not.
            let enough = |known: usize| known >= 1 && known >= unknown * LIKELY_ENOUGH;
            let kind = match (objects, arrays.len()) {
                (0, known) if enough(known) && alike => arrays.pop(),
                (known, 0) if enough(known) => resolved(project, &all)
                    .and_then(|kind| object_kind(project, &kind))
                    .map(|ty| Kind::Object(ty.to_string())),
                _ => None,
            };
            if let Some(kind) = kind {
                read.insert(*place, kind);
            }
        }
        read
    }

    /// Whether the project states, before this typing, one plain kind of what every function of the kept line under `root` hands back through its slot.
    fn line_said(&self, root: &FunctionKey) -> bool {
        let Some(line) = self.arguments.members.get(root) else {
            return false;
        };
        let said = |function: &FunctionKey| {
            let held = self.project.slot_results.get(function);
            held.and_then(Plain::of)
        };
        let first = line.functions.first().and_then(said);
        first.is_some()
            && line
                .functions
                .iter()
                .all(|function| said(function) == first)
    }

    /// Whether `node` may take a plain kind: what it was before the calls typed it is no kind at all, in every function of its line, and no function's own code writes the cell.
    // ⚠ A reference of no type stays one: what it is handed of a plain kind is a contradiction.
    // A cell its function assigns holds what the calls hand and more, which its head must say.
    fn plain_open(&self, node: &Node) -> bool {
        let unknown = |kind: Option<&Kind>| kind.is_none_or(|kind| *kind == Kind::Unknown);
        let kept = |function: &FunctionKey, cell: u32| {
            !self.arguments.changed.contains(&(*function, cell))
        };
        match node {
            Node::Cell(key, cell) => match self.arguments.members.get(key) {
                Some(line) => (line.functions.iter()).all(|function| {
                    let prior = self.arguments.priors.get(&(*function, *cell));
                    prior == Some(&Kind::Unknown) && kept(function, *cell)
                }),
                None => {
                    !self.arguments.receiver_only_open.contains(key)
                        && (self.arguments.cells.get(&(*key, *cell)))
                            .is_some_and(|held| held.prior == Kind::Unknown && kept(key, *cell))
                }
            },
            Node::Result(key) => {
                (self.arguments.results.get(key)).is_some_and(|held| held.prior == Kind::Unknown)
            }
            Node::Line(root) => {
                let line = self.arguments.members.get(root);
                let mut functions = line.into_iter().flat_map(|line| &line.functions);
                let priors = &self.arguments.slot_priors;
                // What a typing before gave the line is taken back before this one is read.
                functions.all(|function| match priors.get(function) {
                    Some(prior) => unknown(prior.as_ref()),
                    None => unknown(self.project.slot_results.get(function)),
                })
            }
        }
    }

    /// The kind of each node every way into which is an object of a script type, or null, or a value of one plain kind; `None` where what is passed on did not settle.
    /// With the nodes typed only on a natives list's word.
    /// With the cells of no kind every way into which is widened alike, by that widening.
    fn run(&self) -> Option<Typed> {
        let mut graph = Graph::default();
        let cells = self.arguments.cells.iter();
        for (cell, held) in cells.filter(|(cell, _)| self.counts(cell)) {
            self.gather(&mut graph, Node::Cell(cell.0, cell.1), held);
        }
        for (key, held) in &self.arguments.results {
            self.gather(&mut graph, Node::Result(*key), held);
        }
        for (root, line) in &self.arguments.members {
            if self.live.contains(root) {
                self.line(&mut graph, *root, line);
            }
        }
        let Graph {
            mut found,
            mut widths,
            mut vague,
            mut stated,
            mut unheld,
            onward,
            edges,
        } = graph;
        // What a node hands on is held as it is: an object type wherever it goes, and a plain
        // kind only where every call on the way is one a run can hold to it.
        let mut queue: Vec<Node> = unheld.iter().copied().collect();
        while let Some(from) = queue.pop() {
            for to in onward.get(&from).into_iter().flatten() {
                if unheld.insert(*to) {
                    queue.push(*to);
                }
            }
        }
        // A node carries what it is handed, and that it may be anything, to each node it is
        // handed on to, until nothing changes. A node nothing reaches is handed nothing.
        let bound = ROUNDS.saturating_mul(edges.saturating_add(found.len()));
        let mut queue: Vec<Node> = onward.keys().copied().collect();
        let mut steps = 0usize;
        while let Some(from) = queue.pop() {
            steps += 1;
            if steps > bound {
                return None;
            }
            let theirs = found.get(&from).cloned().unwrap_or_default();
            let wide = widths.get(&from).cloned();
            let spoiled = vague.contains(&from);
            for to in onward.get(&from).into_iter().flatten() {
                let mut changed = found.entry(*to).or_default().join(&theirs);
                if let Some(wide) = &wide {
                    let held = widths.entry(*to).or_default();
                    let before = held.len();
                    held.extend(wide.iter().copied());
                    changed |= held.len() != before;
                }
                changed |= spoiled && vague.insert(*to);
                if changed {
                    queue.push(*to);
                }
            }
        }
        let mut typed = BTreeMap::new();
        // The nodes of no kind every value of which widens the cell as one plain kind.
        let mut wides: BTreeMap<Node, Plain> = BTreeMap::new();
        for (node, held) in found {
            if held.dead || vague.contains(&node) {
                continue;
            }
            let wide: Vec<Plain> = (widths.get(&node).into_iter().flatten()).copied().collect();
            let open = self.plain_open(&node) && !unheld.contains(&node);
            // ⚠ Every constant among what a node is handed must be a value of its kind: an
            // integer beside objects is no null, and beside a plain kind one that holds it.
            match resolved(self.project, &held) {
                Some(kind) if !holds(&kind, &held) => {}
                // A cell widened as a narrow value is no reference.
                Some(kind) => match (object_kind(self.project, &kind), Plain::of(&kind)) {
                    (Some(ty), _) if wide.is_empty() => {
                        typed.insert(node, Kind::Object(ty.to_string()));
                    }
                    // ⚠ A load or a cast beside values proved of a kind is of it only where
                    // its cell is widened as the kind's is: the bytes of a float, loaded as an
                    // `int`'s, are of no `float` by that, nor a byte a truth.
                    (None, Some(plain)) if open && wide.iter().all(|w| fits(*w, plain)) => {
                        typed.insert(node, kind);
                    }
                    _ => {}
                },
                None => {
                    if let [wide] = wide.as_slice() {
                        if open && holds(&wide.kind(), &held) {
                            wides.insert(node, *wide);
                        }
                    }
                }
            }
        }
        // ⚠ A plain kind holds only where everything handed on to the node holds it too: a
        // parameter or a result nothing types is any cell to a run of its function, whatever the
        // calls that reach it hand it, and so is a node only code no call shows may run.
        let mut handing: BTreeMap<Node, Vec<Node>> = BTreeMap::new();
        for (from, to) in &onward {
            for to in to {
                handing.entry(*to).or_default().push(*from);
            }
        }
        // A parameter every call widens as an `int` is one to a run, typed or not.
        let widened = |node: &Node| match node {
            Node::Cell(key, cell) => {
                (self.project.widened.get(key)).is_some_and(|cells| cells.contains(cell))
            }
            Node::Result(_) | Node::Line(_) => false,
        };
        // A node of no single kind whose cell is widened alike holds its widening on as well:
        // parameters through `widened`, results through `result_widths`, and slot lines through
        // `slot_widths`.
        loop {
            let plain = |node: &Node| typed.get(node).and_then(Plain::of);
            let held = |node: &Node, kind: Plain| {
                plain(node).is_some()
                    || wides.contains_key(node)
                    || (kind == Plain::I32 && widened(node))
            };
            let narrow = (typed.keys())
                .filter_map(|node| Some((*node, plain(node)?)))
                .chain(wides.iter().map(|(node, wide)| (*node, *wide)));
            let lost: Vec<Node> = narrow
                .filter(|(node, kind)| {
                    let mut from = handing.get(node).into_iter().flatten();
                    from.any(|from| !held(from, *kind))
                })
                .map(|(node, _)| node)
                .collect();
            if lost.is_empty() {
                break;
            }
            for node in lost {
                typed.remove(&node);
                wides.remove(&node);
            }
        }
        // What is handed on of a value a list states rests on the list too.
        let mut queue: Vec<Node> = stated.iter().copied().collect();
        while let Some(from) = queue.pop() {
            for to in onward.get(&from).into_iter().flatten() {
                if stated.insert(*to) {
                    queue.push(*to);
                }
            }
        }
        stated.retain(|node| typed.contains_key(node));
        Some(Typed {
            kinds: typed,
            stated,
            wides,
        })
    }
}

/// Whether a cell widened as `wide` is what a value of `kind` widens to: alike, or one that reads as the same value through it.
fn fits(wide: Plain, kind: Plain) -> bool {
    wide == kind
        || matches!(
            (wide, kind),
            (Plain::U32, Plain::Hash) | (Plain::Hash, Plain::U32)
        )
        || crate::passes::types::widens(&wide.kind(), &kind.kind())
}

/// Takes out of `widened` the cells [`by_calls`] put there.
pub(super) fn unwiden(project: &mut Project) {
    for (key, cells) in std::mem::take(&mut project.widened_by_calls) {
        if let Some(held) = project.widened.get_mut(&key) {
            held.retain(|cell| !cells.contains(cell));
            if held.is_empty() {
                project.widened.remove(&key);
            }
        }
    }
}

/// What one typing of the nodes finds.
struct Typed {
    kinds: BTreeMap<Node, Kind>,
    /// The nodes typed only on a natives list's word.
    stated: BTreeSet<Node>,
    /// The nodes of no kind every value of which widens the cell as one plain kind.
    wides: BTreeMap<Node, Plain>,
}

/// Whether a kind is one a round carries: an object of a script type, or a plain kind.
fn said(kind: &Kind) -> bool {
    matches!(kind, Kind::Object(_)) || Plain::of(kind).is_some()
}

/// The one kind every one of `kinds` agrees on: the nearest script type where all are objects, else the plain kind all are.
fn agreed(project: &Project, kinds: &[&Kind]) -> Option<Kind> {
    let objects: Option<Vec<TypeKey>> = (kinds.iter())
        .map(|kind| object_kind(project, kind))
        .collect();
    if let Some(types) = objects {
        return nearest(project, &types).map(|ty| Kind::Object(ty.to_string()));
    }
    let first = Plain::of(kinds.first()?)?;
    (kinds.iter())
        .all(|kind| Plain::of(kind) == Some(first))
        .then(|| first.kind())
}

/// Types each parameter cell some read code's calls are every way into as the nearest script object type every argument they hand it is, each result as the nearest such type every `return` of it hands back, and each kept line's result as the nearest type its functions' are; again with what the project now holds where it has typed them before.
// Rounds: a field read through a parameter or a result is of a type only once that is, so each
// round reads fields through what the round before typed, until a round types no more. Each
// round's types rest on true ones, so a bound reached leaves nodes untyped, never typed wrong.
pub fn by_calls(project: &mut Project) {
    typed_by_calls(project, true);
}

/// [`by_calls`] with no field read as what the layouts type it: what a read of the code with the project may rest on before the fields are settled again.
// ⚠ A cell so typed rests on no field, so the fields settled again type it the same, and what
// was read through it then stands.
pub fn by_calls_before_fields(project: &mut Project) {
    typed_by_calls(project, false);
}

fn typed_by_calls(project: &mut Project, fields: bool) {
    if !project.arguments.settled {
        return;
    }
    unlikely(project);
    let mut arguments = std::mem::take(&mut project.arguments);
    for (key, cells) in std::mem::take(&mut project.handed) {
        for cell in cells {
            let prior = match arguments.lines.contains_key(&key) {
                true => arguments.priors.get(&(key, cell)),
                false => arguments.cells.get(&(key, cell)).map(|held| &held.prior),
            };
            let Some(prior) = prior else {
                continue;
            };
            let signature = project.signatures.get_mut(&key);
            let param = signature.and_then(|held| {
                let n = param_at(held, cell)?;
                held.params.get_mut(n)
            });
            if let Some(param) = param {
                param.kind = prior.clone();
            }
        }
    }
    // ⚠ What a typing before gave a result, a function's or a line's, is taken back the same way.
    for key in std::mem::take(&mut project.returned) {
        let prior = arguments.results.get(&key).map(|held| held.prior.clone());
        if let (Some(prior), Some(held)) = (prior, project.signatures.get_mut(&key)) {
            held.result = prior;
        }
    }
    for (function, prior) in std::mem::take(&mut arguments.slot_priors) {
        match prior {
            Some(kind) => project.slot_results.insert(function, kind),
            None => project.slot_results.remove(&function),
        };
    }
    unwiden(project);
    project.result_widths.clear();
    project.slot_widths.clear();
    let live = live(project, &arguments);
    let stated_fields = std::mem::take(&mut project.stated.fields);
    project.stated = crate::project::Stated {
        fields: stated_fields,
        ..Default::default()
    };
    project.slots_typed.clear();
    let mut typed: BTreeMap<Node, Kind> = BTreeMap::new();
    let mut stated: BTreeSet<Node> = BTreeSet::new();
    let mut wides: BTreeMap<Node, Plain> = BTreeMap::new();
    let mut rounds = 0;
    for _ in 0..FIELD_ROUNDS {
        rounds += 1;
        let round = Round {
            project,
            arguments: &arguments,
            typed: &typed,
            fields,
            live: &live,
        };
        let Some(next) = round.run() else {
            break;
        };
        wides = next.wides;
        if next.kinds == typed {
            break;
        }
        typed = next.kinds;
        stated = next.stated;
    }
    // ⚠ A cell every way into which is an `int` widened by its sign, or a narrower number or a
    // truth, which widen alike, is proved so as `widened` proves the cells of named calls; results
    // and kept slot lines carry their proved widening in `result_widths` and `slot_widths`.
    for (node, wide) in &wides {
        match *node {
            Node::Cell(key, cell) => {
                let int = matches!(
                    wide,
                    Plain::Bool | Plain::I8 | Plain::U8 | Plain::I16 | Plain::U16 | Plain::I32
                );
                let functions = match arguments.members.get(&key) {
                    Some(line) => line.functions.as_slice(),
                    None => std::slice::from_ref(&key),
                };
                for function in functions.iter().filter(|_| int) {
                    if project.widened.entry(*function).or_default().insert(cell) {
                        project
                            .widened_by_calls
                            .entry(*function)
                            .or_default()
                            .insert(cell);
                    }
                }
            }
            Node::Result(key) => {
                if !typed.contains_key(node) && !wide.kind().is_float() {
                    let unknown = project
                        .signatures
                        .get(&key)
                        .is_some_and(|sig| sig.returns == 1 && sig.result == Kind::Unknown);
                    if unknown {
                        project.result_widths.insert(key, wide.kind());
                    }
                }
            }
            Node::Line(root) => {
                if !typed.contains_key(node) && !wide.kind().is_float() {
                    if let Some(line) = arguments.members.get(&root) {
                        for function in &line.functions {
                            if !project.slot_results.contains_key(function) {
                                project.slot_widths.insert(*function, wide.kind());
                            }
                        }
                    }
                }
            }
        }
    }
    for node in &stated {
        let grade = &mut project.stated;
        match *node {
            Node::Cell(key, cell) => {
                let functions = match arguments.members.get(&key) {
                    Some(line) => line.functions.as_slice(),
                    None => std::slice::from_ref(&key),
                };
                for function in functions {
                    grade.cells.entry(*function).or_default().insert(cell);
                }
            }
            Node::Result(key) => {
                grade.results.insert(key);
            }
            Node::Line(root) => {
                let functions = arguments.members.get(&root);
                grade
                    .slots
                    .extend(functions.into_iter().flat_map(|line| &line.functions));
            }
        }
    }
    for (node, kind) in typed {
        match node {
            Node::Cell(key, cell) => {
                // A cell of a line is typed alike in every function of it.
                let functions = match arguments.members.get(&key) {
                    Some(line) => line.functions.as_slice(),
                    None => std::slice::from_ref(&key),
                };
                for function in functions {
                    let signature = project.signatures.get_mut(function);
                    let param = signature.and_then(|held| {
                        let n = param_at(held, cell)?;
                        held.params.get_mut(n)
                    });
                    if let Some(param) = param {
                        param.kind = kind.clone();
                        project.handed.entry(*function).or_default().insert(cell);
                    }
                }
            }
            Node::Result(key) => {
                if let Some(held) = project.signatures.get_mut(&key) {
                    held.result = kind;
                    project.returned.insert(key);
                }
            }
            Node::Line(root) => {
                let functions = arguments.members.get(&root);
                for function in functions.into_iter().flat_map(|line| &line.functions) {
                    let prior = project.slot_results.get(function).cloned();
                    // A kind every function of the line proves alike says as much or more.
                    if prior
                        .as_ref()
                        .is_some_and(|prior| !matches!(prior, Kind::Unknown | Kind::Pointer))
                    {
                        continue;
                    }
                    project.slot_results.insert(*function, kind.clone());
                    arguments.slot_priors.insert(*function, prior);
                    if Plain::of(&kind).is_some() {
                        project.slots_typed.insert(*function);
                    }
                }
            }
        }
    }
    project.arguments = Arguments {
        rounds,
        ..arguments
    };
    fill_slot_widths(project);
    // ⚠ Only over fields settled for the last time: a likely type read through a field stands
    // with the field.
    if fields {
        likely_by_calls(project);
    }
}

/// Takes every likely kind back out of the signatures, and forgets them.
fn unlikely(project: &mut Project) {
    switch_likely(project, false);
    project.likely.clear();
}

/// Writes each likely kind of `project.likely` into its signature where the signature still says what it did, or with `on` off takes back each one written; returns whether a signature changed.
pub(super) fn switch_likely(project: &mut Project, on: bool) -> bool {
    let mut changed = false;
    for (key, cells) in &mut project.likely {
        let Some(held) = project.signatures.get_mut(key) else {
            continue;
        };
        for (cell, likely) in cells {
            let param = param_at(held, *cell).and_then(|n| held.params.get_mut(n));
            let Some(param) = param.filter(|param| param.cells == 1) else {
                continue;
            };
            let kind = match (on, likely.applied) {
                (true, false) if param.kind == likely.prior => &likely.kind,
                (false, true) if param.kind == likely.kind => &likely.prior,
                _ => continue,
            };
            param.kind = kind.clone();
            likely.applied = on;
            changed = true;
        }
    }
    changed
}

/// The most rounds [`likely_by_calls`] reads the cells again with what the round before read.
const LIKELY_ROUNDS: usize = 8;
/// How many arguments of a known type a cell needs for each call that hands it what may be anything, to be likely of their type.
const LIKELY_ENOUGH: usize = 4;

/// Notes in `project.likely` the script type each parameter cell the calls left untyped is likely of: the nearest type every argument of a known type is, or the one kind of array they all are, where [`LIKELY_ENOUGH`] times as many of the functions that call it hand it such an argument as hand it what may be anything.
// ⚠ A likely reading, never a proof: some call hands the cell what the code read says nothing
// of. No signature is written here: `switched` writes these, or takes them back, by the passes on.
// A function a slot holds, one some way into which no call shows and a cell its own function
// writes are left as they are.
fn likely_by_calls(project: &mut Project) {
    unlikely(project);
    if !project.arguments.settled {
        return;
    }
    let arguments = std::mem::take(&mut project.arguments);
    let live = live(project, &arguments);
    // What the rounds proved, as the signatures now hold it.
    let mut proved: BTreeMap<Node, Kind> = BTreeMap::new();
    for (function, cells) in &project.handed {
        let Some(held) = project.signatures.get(function) else {
            continue;
        };
        for at in cells {
            if let Some(param) = param_at(held, *at).and_then(|n| held.params.get(n)) {
                proved.insert(Node::Cell(*function, *at), param.kind.clone());
            }
        }
    }
    for function in &project.returned {
        if let Some(held) = project.signatures.get(function) {
            proved.insert(Node::Result(*function), held.result.clone());
        }
    }
    let mut likely: BTreeMap<(FunctionKey, u32), Kind> = BTreeMap::new();
    for _ in 0..LIKELY_ROUNDS {
        let mut typed = proved.clone();
        typed.extend(
            (likely.iter()).map(|((key, cell), kind)| (Node::Cell(*key, *cell), kind.clone())),
        );
        let round = Round {
            project,
            arguments: &arguments,
            typed: &typed,
            fields: true,
            live: &live,
        };
        let next = round.likely();
        if next == likely {
            break;
        }
        likely = next;
    }
    for ((key, cell), kind) in likely {
        let Some(prior) = open_cell(project, &key, cell) else {
            continue;
        };
        let held = crate::project::Likely {
            kind,
            prior,
            applied: false,
        };
        project.likely.entry(key).or_default().insert(cell, held);
    }
    project.arguments = arguments;
}

/// Fills `project.slot_widths` across every closed virtual slot line whose members all prove a compatible non-float plain return widening.
fn fill_slot_widths(project: &mut Project) {
    let closed = |program: u32| project.outside.closed.binary_search(&program).is_ok();
    let mut parent: BTreeMap<FunctionKey, FunctionKey> = BTreeMap::new();
    let find = |parent: &mut BTreeMap<FunctionKey, FunctionKey>, mut x: FunctionKey| {
        let mut root = x;
        while let Some(&up) = parent.get(&root) {
            if up == root {
                break;
            }
            root = up;
        }
        while let Some(&up) = parent.get(&x) {
            if up == root {
                break;
            }
            parent.insert(x, root);
            x = up;
        }
        root
    };
    let join = |parent: &mut BTreeMap<FunctionKey, FunctionKey>, a: FunctionKey, b: FunctionKey| {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            parent.insert(hi, lo);
        }
    };
    let mut homes: BTreeMap<FunctionKey, BTreeSet<u32>> = BTreeMap::new();
    for facts in project.types.values() {
        for (slot, function) in &facts.slots {
            parent.entry(*function).or_insert(*function);
            homes.entry(*function).or_default().insert(facts.home);
            if let Some(above) = facts.base.and_then(|base| project.slot(base, *slot)) {
                parent.entry(above).or_insert(above);
                join(&mut parent, *function, above);
            }
        }
    }
    for (iface, slots) in &project.implemented {
        let iface_home = iface
            .builtin()
            .is_none()
            .then(|| project.types.get(iface).map(|facts| facts.home))
            .flatten();
        for functions in slots.values() {
            let Some(&first) = functions.first() else {
                continue;
            };
            parent.entry(first).or_insert(first);
            if let Some(h) = iface_home {
                homes.entry(first).or_default().insert(h);
            }
            for &function in functions {
                parent.entry(function).or_insert(function);
                join(&mut parent, first, function);
            }
        }
    }
    let keys: Vec<FunctionKey> = parent.keys().copied().collect();
    let mut lines: BTreeMap<FunctionKey, Vec<FunctionKey>> = BTreeMap::new();
    let mut line_homes: BTreeMap<FunctionKey, BTreeSet<u32>> = BTreeMap::new();
    for member in keys {
        let root = find(&mut parent, member);
        lines.entry(root).or_default().push(member);
        let entry = line_homes.entry(root).or_default();
        entry.insert(member.program());
        if let Some(member_homes) = homes.get(&member) {
            entry.extend(member_homes.iter().copied());
        }
    }
    for (root, members) in lines {
        if !line_homes
            .get(&root)
            .is_some_and(|hs| hs.iter().all(|h| closed(*h)))
        {
            continue;
        }
        let mut widths: Vec<Plain> = Vec::with_capacity(members.len());
        let mut ok = true;
        for member in &members {
            if project.stated.results.contains(member) {
                ok = false;
                break;
            }
            let Some(sig) = project
                .signatures
                .get(member)
                .filter(|s| settled(s) && s.returns == 1)
            else {
                ok = false;
                break;
            };
            let plain = Plain::of(&sig.result)
                .filter(|p| *p != Plain::F32)
                .or_else(|| {
                    (sig.result == Kind::Unknown)
                        .then(|| project.result_widths.get(member).and_then(Plain::of))
                        .flatten()
                        .filter(|p| *p != Plain::F32)
                });
            match plain {
                Some(p) => widths.push(p),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || widths.is_empty() {
            continue;
        }
        let first = widths[0];
        let common = if widths.iter().all(|w| *w == first) {
            Some(first)
        } else if widths.iter().all(|w| fits(*w, Plain::I32)) {
            Some(Plain::I32)
        } else if widths.iter().all(|w| fits(*w, Plain::U32)) {
            Some(Plain::U32)
        } else {
            None
        };
        let Some(common) = common else {
            continue;
        };
        for member in &members {
            if !project.slot_results.contains_key(member) {
                project
                    .slot_widths
                    .entry(*member)
                    .or_insert_with(|| common.kind());
            }
        }
    }
}

#[cfg(test)]
mod tests;

/// Why each cell and each result the calls and the returns may type is typed or not, counted: for reading a run over a corpus.
#[cfg(test)]
pub(crate) fn census(project: &Project) -> BTreeMap<String, u64> {
    let arguments = &project.arguments;
    let typed: BTreeMap<Node, Kind> = BTreeMap::new();
    let live = live(project, arguments);
    let round = Round {
        project,
        arguments,
        typed: &typed,
        fields: true,
        live: &live,
    };
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    counts.insert("lines kept".to_owned(), arguments.members.len() as u64);
    counts.insert(
        "lines kept, every program read whole".to_owned(),
        live.len() as u64,
    );
    let functions = (arguments.members.iter()).filter(|(root, _)| live.contains(*root));
    let functions = functions.map(|(_, line)| line.functions.len() as u64).sum();
    counts.insert(
        "functions of the lines kept, every program read whole".to_owned(),
        functions,
    );
    let typed_slots = (arguments.lines.keys()).filter(|key| project.handed.contains_key(*key));
    counts.insert(
        "functions of a line with a cell typed".to_owned(),
        typed_slots.count() as u64,
    );
    counts.insert(
        "functions whose slot result a kept line's result types".to_owned(),
        arguments.slot_priors.len() as u64,
    );
    for (way, n) in &arguments.ways {
        counts.insert(format!("ways: {way}"), *n as u64);
    }
    let mut line_cells = 0u64;
    for (root, line) in &arguments.members {
        if live.contains(root) {
            line_cells += u64::from(line.cells.saturating_sub(1));
        }
    }
    counts.insert(
        "line cells past the receiver, every program read whole".to_owned(),
        line_cells,
    );
    let mut count = |what: String| *counts.entry(what).or_default() += 1;
    // Why one gathered node is untyped, by what its sources are.
    let why = |held: &Gathered| -> String {
        if held.spoiled {
            return "spoiled".to_owned();
        }
        let mut why = BTreeSet::new();
        for (caller, source) in &held.from {
            let kind = match source {
                Source::Made(_) => "made",
                Source::Param(_) => "param",
                Source::Result(_) => "result",
                Source::Slot(..) => "slot",
                Source::Field { .. } => "field",
                Source::Cast(_) => "cast",
                Source::Element(_) => "element",
                Source::Is(_) => "plain",
                Source::Wide(_) => "width",
                Source::Number(..) => "constant",
                Source::Native(..) => "native",
                Source::Global { .. } => "global",
            };
            match round.value(caller, source) {
                Value::Vague => why.insert(format!("vague {kind}")),
                Value::Nodes(_) => why.insert(format!("passed on as a {kind}")),
                Value::Known(..) => why.insert(format!("known {kind}")),
            };
        }
        let vague: Vec<&String> = why.iter().filter(|w| w.starts_with("vague")).collect();
        match vague.as_slice() {
            [] if why.is_empty() => "handed only null or nothing".to_owned(),
            [] => format!("untyped, all known or passed on: {why:?}"),
            [one] => format!("untyped by one {one}"),
            _ => "untyped by several vague".to_owned(),
        }
    };
    for ((key, cell), held) in &arguments.cells {
        // A cell of a line is told apart from a function's.
        let line = if arguments.members.contains_key(key) {
            "line "
        } else {
            ""
        };
        let done = project
            .handed
            .get(key)
            .is_some_and(|cells| cells.contains(cell));
        match done {
            true => count(format!("{line}cells typed")),
            false => count(format!("{line}cells {}", why(held))),
        }
    }
    for (key, held) in &arguments.results {
        match project.returned.contains(key) {
            true => count("results typed".to_owned()),
            false => count(format!("results {}", why(held))),
        }
    }
    counts
}

/// What each call hands the parameter cell `cell` of `key` and what the rounds make of each, for reading one case of a run over a corpus.
#[cfg(test)]
pub(crate) fn explain(project: &Project, key: FunctionKey, cell: u32) -> Vec<String> {
    let arguments = &project.arguments;
    let mut typed: BTreeMap<Node, Kind> = BTreeMap::new();
    for (function, cells) in &project.handed {
        let Some(held) = project.signatures.get(function) else {
            continue;
        };
        for at in cells {
            if let Some(param) = param_at(held, *at).and_then(|n| held.params.get(n)) {
                typed.insert(Node::Cell(*function, *at), param.kind.clone());
            }
        }
    }
    for function in &project.returned {
        if let Some(held) = project.signatures.get(function) {
            typed.insert(Node::Result(*function), held.result.clone());
        }
    }
    let live = live(project, arguments);
    let round = Round {
        project,
        arguments,
        typed: &typed,
        fields: true,
        live: &live,
    };
    let at = round.at(&key, cell);
    let mut said = vec![format!(
        "{key:?} cell {cell}: gathered at {at:?}, blind {}, widened {:?}",
        arguments.blind.contains(&key),
        project.widened.get(&key)
    )];
    let held = at.and_then(|at| arguments.cells.get(&at));
    let Some(held) = held.or_else(|| arguments.dim.get(&(key, cell))) else {
        return said;
    };
    said.push(format!(
        "prior {:?}, spoiled {}, by {} function(s); likely {:?}",
        held.prior,
        held.spoiled,
        held.vague,
        project.likely.get(&key).and_then(|cells| cells.get(&cell))
    ));
    for (caller, source) in &held.from {
        let value = match round.value(caller, source) {
            Value::Known(found, width) => format!(
                "known {:?} {}..{}, widened as {width:?}",
                found.kind, found.lo, found.hi
            ),
            Value::Nodes(nodes) => format!("passed on from {nodes:?}"),
            Value::Vague => "may be anything".to_owned(),
        };
        said.push(format!("  from {caller:?}: {source:?}: {value}"));
    }
    said
}
