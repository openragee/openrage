//! Signatures and the call graph: what each function takes and returns, from its own table row
//! and its own code, then carried along the calls, and who calls whom.
//!
//! A result's kind is stated only where every cell the function can hand back is widened as that
//! kind, so that reading the result as that kind says nothing. A parameter's kind is how the
//! function reads the cell, and how the functions it passes the cell on to read it.
//!
//! Then the calls say what a function's own code does not: a result of constants alone takes the
//! kind every use of it reads, where each constant is a value of that kind; a parameter nothing
//! types takes the one kind the arguments of every call agree on, never an integer, whose sign
//! is the callee's to say; and the functions that fill one virtual slot down a line of types
//! share what they agree on. A function a slot or a delegate reaches takes nothing from the
//! calls that name it, which are not all its calls.
//!
//! ⚠ Between [`of_function`] and [`settle`] a signature may end in a parameter of no cells, which
//! carries what its kinds still wait on. Until `settle` has taken it off, `result` is the word of
//! the function's own code alone and proves nothing: `settled` tells.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Param, Project, Signature};
use crate::cfg::{self, Terminator};
use crate::ir::{
    Callee, Const, Expr, FunctionKey, Head, Kind, Returns, Scalar, Stmt, TypeKey, Var, Width,
    FUNCTION_OFFSET,
};
use crate::passes::types::yielded_shape;
use crate::print::cells_of;
use crate::program::Program;
use crate::{Names, Options, Pass};

mod arguments;
mod shared;
mod sites;

#[cfg(test)]
pub(crate) use arguments::census;
pub(crate) use arguments::{apply_param_hints, revert_param_hints, take_param_hints};
pub use arguments::{by_calls, by_calls_before_fields, Arguments};
use shared::Shared;
pub(crate) use sites::native_key;
use sites::{Firsts, Given, Sites, Slot, Usage, Widening};

/// The offset [`Project::unseen`] names a program by where any function of it may be called by code no part read.
pub const ANY: u32 = u32::MAX;

/// What one function's code says of its calls as first read, before any pass: kept for [`of_function_read`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirstRead(Firsts);

/// Reads `f` as it is, before any pass changes it.
pub fn first_read(f: &cfg::Function) -> FirstRead {
    FirstRead(Firsts::of(f))
}

/// The parameter cells a function may have: a table or a head that states more is not believed.
const MAX_PARAMS: u32 = 1024;
/// The rounds a fixed point is given; what has not settled by then stays unknown.
const ROUNDS: usize = 64;
/// Expressions nested deeper than this are taken to be of no known kind.
const MAX_DEPTH: u32 = 192;
/// The functions the cells of one result may come from; past that, the result is taken to be of no known kind.
const MAX_FROM: usize = 64;
/// A count of returned cells that two functions state differently.
const CLASH: u32 = u32::MAX;
/// The runtime's own comparisons of two 16-byte handles, each handle given as two cells.
const HANDLE_TESTS: [&str; 2] = ["System.Guid.op_Equality", "System.Guid.op_Inequality"];
/// The base types a walk up a line of types follows: no line is that deep, and a ring of bases must end.
const BASES: usize = 64;

/// Adds the cells each function of a compiled program takes and returns, as its table states them.
pub fn of_program(project: &mut Project, program: &Program) {
    let one = Param {
        kind: Kind::Unknown,
        cells: 1,
    };
    // ⚠ Every parameter cell is an entry: the cells a table may state in all are held to the bytes of its code.
    let mut left = program.code.len();
    for row in &program.functions {
        let cells = row.params as usize;
        if row.params > MAX_PARAMS || cells > left {
            continue;
        }
        left -= cells;
        let signature = Signature {
            params: vec![one.clone(); cells],
            returns: row.returns,
            result: Kind::Unknown,
        };
        let key = FunctionKey::new(program.program, row.at);
        project.signatures.insert(key, signature);
    }
    // ⚠ The engine runs these by a name's hash or by the header's word: it hands them what it will
    // and reads what they return as it will.
    let engine = program.entries.iter().map(|entry| entry.at);
    let engine = engine.chain(program.main).chain(program.initialize);
    let called = engine.map(|at| FunctionKey::new(program.program, at));
    project.unseen.extend(called);
    arguments::of_program(project, program);
}

/// Adds the calls one function makes, and what its code shows of its own parameters and result, where `f` is as first read.
pub fn of_function(project: &mut Project, f: &cfg::Function) {
    of_function_read(project, f, first_read(f));
}

/// [`of_function`] of `f` as the passes left it, with what [`first_read`] read of it before them.
pub fn of_function_read(project: &mut Project, f: &cfg::Function, first: FirstRead) {
    let FirstRead(first) = first;
    let head = &f.head;
    let key = FunctionKey::new(head.program, head.at);
    let body = Body::of(f);
    if !body.calls.is_empty() {
        project
            .calls
            .insert(key, body.calls.iter().copied().collect());
    }
    // A compiled program's table has said the cells already; a listing says them here.
    let stated = project.signatures.remove(&key).map(|held| held.returns);
    if head.params > MAX_PARAMS {
        unread(project, f, &first.taken);
        return;
    }
    let mut open = Open::default();
    let returns = match head.returns {
        Returns::Void => Some(0),
        Returns::Cell => Some(1),
        Returns::Cells => stated.or_else(|| several(f, &mut open)),
    };
    let Some(returns) = returns else {
        unread(project, f, &first.taken);
        return;
    };
    arguments::of_function(project, f, &body, &first.delegates, &first.ref_counts);
    let names = Names::default();
    let reader = Reader::of(f, &names, &body);
    let mut result = Kind::Unknown;
    if head.returns == Returns::Cell {
        let found = returned(f, &reader);
        // Constants alone are of no kind, but a function that hands them on must know of them;
        // objects of several types wait on every type being known.
        let waits = !found.from.is_empty() || found.kind.is_none() || !found.objects.is_empty();
        match (found.dead, waits) {
            (true, _) => {}
            (false, true) => {
                open.live = true;
                (open.lo, open.hi, open.odd) = (found.lo, found.hi, found.odd);
                open.returned = found.from.iter().copied().collect();
                open.objects = found.objects.iter().cloned().collect();
                result = found.kind.clone().unwrap_or(Kind::Unknown);
            }
            (false, false) => {
                let kind = found.kind.clone().filter(|kind| holds(kind, &found));
                result = kind.unwrap_or(Kind::Unknown);
            }
        }
        open.backs = truth_backs(f, &reader, &body);
    } else if head.returns == Returns::Cells {
        let found = returned_cells(f, project, &body, returns);
        let waits = !found.from.is_empty() || found.kind.is_none();
        match (found.dead, waits) {
            (true, _) => {}
            (false, true) => {
                open.live = true;
                if !open.wide {
                    open.returned = found.from.iter().copied().collect();
                } else if !found.from.is_empty() {
                    let mut all: BTreeSet<FunctionKey> = open.returned.iter().copied().collect();
                    all.extend(found.from.iter().copied());
                    open.returned = all.into_iter().collect();
                }
                result = found.kind.clone().unwrap_or(Kind::Unknown);
            }
            (false, false) => {
                if let Some(kind) = found.kind {
                    result = kind;
                }
            }
        }
    }

    let groups = body.groups();
    let changed = sites::changed(f);
    let copied = copied_params(f);
    let mut params = Vec::new();
    let mut waiting = BTreeSet::new();
    let mut untyped = BTreeSet::new();
    let mut cell = 0;
    while cell < head.params {
        if let Some((cells, handle)) = groups.get(&cell).copied() {
            let kind = match handle {
                true => Kind::Handle,
                false => Kind::Aggregate(cells),
            };
            params.push(Param { kind, cells });
            cell += cells;
            continue;
        }
        let kind = own_kind(head, cell);
        // ⚠ What a parameter the function assigns refers to is read off every value it holds,
        // its assignments among them, and what one it copies into another variable refers to is
        // read off that variable's values too: what it is handed is the calls' to say
        // (`p ??= new T()`, `t = p ?? new T()`).
        let named = matches!(kind, Kind::Object(_) | Kind::Array(_));
        let kind = match named && (changed.contains(&cell) || copied.contains(&cell)) {
            true => Kind::Unknown,
            false => kind,
        };
        let passed = body.cells.get(cell as usize).is_some_and(Cell::only_passed);
        if kind == Kind::Unknown && passed {
            waiting.insert(cell);
        }
        let info = head.vars.get(&Var::Param(cell));
        let one = info.is_none_or(|info| info.width == Width::Cell);
        if kind == Kind::Unknown && one && !changed.contains(&cell) {
            untyped.insert(cell);
        }
        params.push(Param { kind, cells: 1 });
        cell += 1;
    }
    let forwards = body.forwards.iter();
    open.forwards = forwards
        .filter(|forward| waiting.contains(&forward.0))
        .copied()
        .collect();
    open.forwards.sort_unstable();
    open.forwards.dedup();
    // ⚠ A parameter the function assigns or takes the address of passes on what it then holds,
    // which its calls carry as an argument of their own.
    open.passes = (body.forwards.iter())
        .filter(|(cell, _, _)| !changed.contains(cell))
        .copied()
        .collect();
    open.passes.sort_unstable();
    open.passes.dedup();
    // ⚠ A cell at or above a parameter whose address is taken may be read through that address.
    let cells = (0u32..).zip(&body.cells);
    let reached = |n: u32| body.lowest_param.is_some_and(|low| n >= low);
    open.unread = cells
        .filter(|(n, cell)| cell.mentions == 0 && !reached(*n))
        .map(|(n, _)| n)
        .collect();
    untyped.retain(|n| !reached(*n));
    let counts: Vec<(u32, u32)> = (body.cells.iter())
        .map(|cell| (cell.mentions, cell.passed))
        .collect();
    open.alone = sites::read_alone(f, &untyped, &counts);
    let sites = Sites::of(f, &reader);
    for (native, usage) in &sites.natives {
        *project.native_uses.entry(*native).or_insert(true) &= *usage == Usage::Truth;
    }
    for native in &sites.returned_natives {
        project.native_uses.entry(*native).or_insert(true);
    }
    open.returned_natives.clone_from(&sites.returned_natives);
    open.uses = sites.uses;
    open.handed = sites.handed;
    // A reference a pass took off as dead was still taken by the code as it is.
    let mut taken: BTreeSet<FunctionKey> = sites.taken.into_iter().collect();
    taken.extend(first.taken);
    open.taken = taken.into_iter().collect();
    open.gives = sites.gives;
    open.narrow = sites.narrow;
    open.widening = first.widening;
    open.slot_uses = sites.slot_uses;
    open.handed_slots = sites.handed_slots;

    let mut signature = Signature {
        params,
        returns,
        result,
    };
    if open != Open::default() && !park(&mut signature, &open) {
        // What its calls said is lost with what it waited on.
        let taken = std::mem::take(&mut open.taken);
        unread(project, f, &taken);
        if open.wide {
            return;
        }
        signature.result = Kind::Unknown;
    }
    project.signatures.insert(key, signature);
}

/// Moves the signatures and the calls of `from` into `into`; a function both hold keeps what `into` has.
pub fn absorb(into: &mut Project, from: &mut Project) {
    for (key, signature) in std::mem::take(&mut from.signatures) {
        into.signatures.entry(key).or_insert(signature);
    }
    for (key, callees) in std::mem::take(&mut from.calls) {
        into.calls.entry(key).or_insert(callees);
    }
    for (native, truth) in std::mem::take(&mut from.native_uses) {
        *into.native_uses.entry(native).or_insert(true) &= truth;
    }
    arguments::absorb(into, from);
    into.unseen.append(&mut from.unseen);
    into.unseen_slots.append(&mut from.unseen_slots);
    into.blind_natives |= from.blind_natives;
}

/// Once every part is in: carries kinds along the calls until nothing changes, a bounded number of rounds.
pub fn settle(project: &mut Project) {
    let mut open = BTreeMap::new();
    for (key, signature) in &mut project.signatures {
        if let Some(waits) = unpark(signature) {
            open.insert(*key, waits);
        }
    }
    // ⚠ Before any kind the calls agree on: those say what a cell holds, these how it is read.
    shared::alone(project, &open);
    let shared = Shared::of(project, &open);
    let kinds = results(project, &open, &shared);
    for _ in 0..ROUNDS {
        let mut changed = shared::truths(project, &open, &shared);
        changed |= shared::agreed(project, &open, &kinds, &shared);
        if !changed {
            break;
        }
    }
    parameters(project, &open);
    shared::alone(project, &open);
    shared::passed(project, &open, &shared);
    shared::overridden(project, &shared);
    shared::slot_results(project, &shared);
    shared::slot_params(project, &open, &shared);
    shared::widened(project, &open, &shared);
    arguments::settle(project, &open, &shared);
    // ⚠ A native's result a function hands back is read as that function's result is, and is no
    // truth where a call no code names may read it.
    let mut handing: BTreeMap<u64, Vec<FunctionKey>> = BTreeMap::new();
    for (key, waits) in &open {
        for native in &waits.returned_natives {
            handing.entry(*native).or_default().push(*key);
        }
    }
    let uses = std::mem::take(&mut project.native_uses);
    project.native_truths = uses
        .into_iter()
        .filter(|(native, truth)| {
            let handers = handing.get(native).map(Vec::as_slice).unwrap_or_default();
            *truth && handers.iter().all(|key| shared.read_only_as_truth(key))
        })
        .map(|(native, _)| native)
        .collect();
    if project.blind_natives {
        project.native_truths.clear();
    }
    project.unseen.clear();
    project.unseen_slots.clear();
    project.blind_natives = false;
}

/// Gives [`by_calls`] the plain kind a natives list states each native's result is, by the key a call names the native by, with the cells the list says its arguments fill; what a typing after it rests on it is kept apart in [`Project::stated`].
// ⚠ The list's word, which may be another title's, and which says nothing of what the native
// leaves in the cell's upper half: a grade of its own, never a proof of how a cell is widened.
pub fn state_natives(project: &mut Project, names: &Names) {
    let mut stated = BTreeMap::new();
    let of = |hash: u64| {
        let signature = names.native_signature(hash)?;
        let (result, cells) = (signature.result.as_ref()?, signature.param_cells()?);
        let plain = result.cells == 1 && arguments::Plain::of(&result.kind).is_some();
        plain.then(|| (result.kind.clone(), cells))
    };
    // A compiled program names a native by its handler's address, a listing by its hash.
    let hashes = names.natives.iter().flat_map(|list| list.hashes());
    for hash in hashes {
        stated.extend(of(hash).map(|held| (hash, held)));
    }
    for (rva, hash) in &names.native_hashes {
        stated.extend(of(*hash).map(|held| (u64::from(*rva), held)));
    }
    project.natives_stated = stated;
}

/// The places of `program`, its parameters and results, that [`by_calls`] typed on a natives list's word, each by its function's name, for the header; `None` where none, or where `native-types` is off.
pub fn stated_places(
    project: &Project,
    names: &Names,
    options: &Options,
    program: u32,
) -> Option<Vec<String>> {
    let stated = &project.stated;
    if !options.on(Pass::NativeTypes) || !stated.touches(program) {
        return None;
    }
    let name = |key: &FunctionKey| match names.function(*key) {
        Some(name) => name.to_owned(),
        None => format!("func_{:06X}", key.at()),
    };
    let mut places: Vec<String> = Vec::new();
    for (key, cells) in stated
        .cells
        .iter()
        .filter(|(key, _)| key.program() == program)
    {
        places.extend(cells.iter().map(|cell| format!("{} p{cell}", name(key))));
    }
    let results = stated.results.iter().filter(|key| key.program() == program);
    places.extend(results.map(|key| format!("the result of {}", name(key))));
    let slots = stated.slots.iter().filter(|key| key.program() == program);
    places
        .extend(slots.map(|key| format!("the result of a call through the slot of {}", name(key))));
    (!places.is_empty()).then_some(places)
}

/// What a place the header names as stated by a natives list is, said once among the conventions.
pub const STATED_SAID: &str = "a place the natives' line of a header names as stated by it, by the natives list \
                               (func_X p1, the result of func_X), or counts so, is of the kind the list states \
                               of a native's result some call hands it or some return hands back: the list's \
                               word, which says nothing of the cell above 32 bits, and no proof; off with --no \
                               native-types";

/// Extracts newly inferred 1-cell parameter kinds from `f.head.vars` for slots that are currently
/// 1-cell `Kind::Unknown` in `base.signatures`.
pub(crate) fn typed_param_hints(f: &cfg::Function, base: &Project) -> Vec<(u32, Kind)> {
    let own = FunctionKey::new(f.head.program, f.head.at);
    let Some(sig) = base.signatures.get(&own).filter(|sig| settled(sig)) else {
        return Vec::new();
    };
    let mut cell = 0u32;
    let mut raw: Vec<(u32, Kind)> = Vec::new();
    let mut needs_named_guard = false;
    for param in &sig.params {
        if param.cells == 1 && param.kind == Kind::Unknown {
            let kind = own_kind(&f.head, cell);
            if kind != Kind::Unknown {
                needs_named_guard |= matches!(kind, Kind::Object(_) | Kind::Array(_));
                raw.push((cell, kind));
            }
        }
        let Some(next) = cell.checked_add(param.cells) else {
            break;
        };
        cell = next;
    }
    if !needs_named_guard {
        return raw;
    }
    let changed = sites::changed(f);
    let copied = copied_params(f);
    raw.retain(|(cell, kind)| {
        let named = matches!(kind, Kind::Object(_) | Kind::Array(_));
        !(named && (changed.contains(cell) || copied.contains(cell)))
    });
    raw
}

/// Records extracted 1-cell parameter hints for `key` into `part` (`stated == true` records into `part.stated.cells` too).
pub(crate) fn record_param_hints(
    part: &mut Project,
    key: FunctionKey,
    hints: Vec<(u32, Kind)>,
    stated: bool,
) {
    for (cell, kind) in hints {
        arguments::record_param_hint(part, key, cell, kind, stated);
    }
}

/// Takes back what [`by_calls`] typed that `options` turn off: every plain kind and every widening it proved with `interproc` off, and every kind that rests on a natives list's word with `native-types` off; objects stay.
// ⚠ A plain kind is given only to a cell, a result or a slot result of no kind before, so what
// is taken back is `Unknown` again, as a project built with the pass off holds.
pub fn switched(project: &mut Project, options: &Options) {
    // ⚠ A likely type may name a type outside its home that nothing else does.
    let likely = options.on(Pass::LikelyParams) && options.on(Pass::Interproc);
    if arguments::switch_likely(project, likely) && likely {
        super::outside::close(project);
    }
    let plain = !options.on(Pass::Interproc) || !options.on(Pass::CallKinds);
    if !plain && options.on(Pass::NativeTypes) {
        return;
    }
    let stated = std::mem::take(&mut project.stated);
    let mut handed = std::mem::take(&mut project.handed);
    let mut reverted_cells: BTreeMap<FunctionKey, BTreeSet<u32>> = BTreeMap::new();
    for (key, cells) in &mut handed {
        let said = stated.cells.get(key);
        let Some(held) = project.signatures.get_mut(key) else {
            continue;
        };
        cells.retain(|cell| {
            let param = param_at(held, *cell).and_then(|n| held.params.get_mut(n));
            let Some(param) = param.filter(|param| arguments::Plain::of(&param.kind).is_some())
            else {
                return true;
            };
            let gone = plain || said.is_some_and(|said| said.contains(cell));
            if gone {
                param.kind = Kind::Unknown;
                reverted_cells.entry(*key).or_default().insert(*cell);
            }
            !gone
        });
    }
    handed.retain(|_, cells| !cells.is_empty());
    project.handed = handed;
    // Revert any parameter cell typed on a natives list's word outside `handed` (e.g., inferred by
    // `passes::types` with `Pass::NativeTypes` during `typed_part` or propagated across a slot line).
    for (key, cells) in &stated.cells {
        let Some(held) = project.signatures.get_mut(key) else {
            continue;
        };
        for cell in cells {
            let param = param_at(held, *cell).and_then(|n| held.params.get_mut(n));
            if let Some(param) =
                param.filter(|param| param.cells == 1 && param.kind != Kind::Unknown)
            {
                param.kind = Kind::Unknown;
                reverted_cells.entry(*key).or_default().insert(*cell);
            }
        }
    }
    for (key, cells) in &reverted_cells {
        if let Some(params) = project.slot_params.get_mut(key) {
            for cell in cells {
                let mut at = 0u32;
                for param in params.iter_mut() {
                    if at == *cell && param.cells == 1 {
                        param.kind = Kind::Unknown;
                        break;
                    }
                    at = at.saturating_add(param.cells);
                    if at > *cell {
                        break;
                    }
                }
            }
            if params.iter().all(|param| param.kind == Kind::Unknown) {
                project.slot_params.remove(key);
            }
        }
    }
    arguments::clear_stated_hints(project);
    let returned = std::mem::take(&mut project.returned);
    for key in returned {
        let held = project.signatures.get_mut(&key);
        let Some(held) = held.filter(|held| arguments::Plain::of(&held.result).is_some()) else {
            project.returned.insert(key);
            continue;
        };
        match plain || stated.results.contains(&key) {
            true => held.result = Kind::Unknown,
            false => {
                project.returned.insert(key);
            }
        }
    }
    if plain {
        arguments::unwiden(project);
        project.result_widths.clear();
        project.slot_widths.clear();
    }
    for (owner, offsets) in stated.fields {
        if let Some(fields) = project.fields.get_mut(&owner) {
            for field in fields.iter_mut() {
                if offsets.contains(&field.offset) {
                    field.kind = match (field.bytes, &field.kind) {
                        (1, Kind::Bool) => Kind::U8,
                        _ => Kind::Unknown,
                    };
                }
            }
        }
    }
    for function in std::mem::take(&mut project.slots_typed) {
        match plain || stated.slots.contains(&function) {
            true => {
                project.slot_results.remove(&function);
            }
            false => {
                project.slots_typed.insert(function);
            }
        }
    }
}

/// Notes what code that no part reads may call or refer to: `named`, or, where its instructions were not read either, any function of `program` and of each program in `imports`.
pub fn unseen(
    project: &mut Project,
    program: u32,
    imports: &[u32],
    named: Option<BTreeSet<FunctionKey>>,
) {
    match named {
        Some(named) => project.unseen.extend(named),
        None => {
            let programs = std::iter::once(program).chain(imports.iter().copied());
            project
                .unseen
                .extend(programs.map(|program| FunctionKey::new(program, ANY)));
            unseen_calls(project, None);
        }
    }
}

/// Notes the slots and natives code no part reads calls: a call through such a slot may reach any line of it, and the native's result is read as anything; `None` where any slot and native may be called.
pub fn unseen_calls(project: &mut Project, calls: Option<(BTreeSet<u32>, BTreeSet<u64>)>) {
    match calls {
        Some((slots, natives)) => {
            project.unseen_slots.extend(slots);
            for native in natives {
                project.native_uses.insert(native, false);
            }
        }
        None => {
            project.unseen_slots.insert(ANY);
            project.blind_natives = true;
        }
    }
}

/// Notes what `f` calls and refers to, and the functions `taken` says its code as first read refers to, as code no part read: a function whose signature is not kept has its calls read by nothing.
// ⚠ How it reads a result and what it hands a parameter are then not counted, so every function,
// slot and native it names is read as anything. A reference a pass took off as dead was still
// taken by the code as it is.
fn unread(project: &mut Project, f: &cfg::Function, taken: &[FunctionKey]) {
    let program = f.head.program;
    let mut functions: BTreeSet<FunctionKey> = BTreeSet::new();
    let mut slots: BTreeSet<u32> = BTreeSet::new();
    let mut through: BTreeSet<(Option<TypeKey>, u32)> = BTreeSet::new();
    let mut natives: BTreeSet<u64> = BTreeSet::new();
    let mut note = |e: &Expr| match e {
        Expr::Call { callee, .. } => {
            functions.extend(key_of(program, callee));
            if let Callee::Virtual { ty, slot, .. } = callee {
                slots.insert(*slot);
                through.insert((TypeKey::of_name(ty), *slot));
            }
            natives.extend(native_key(callee));
        }
        Expr::FunctionRef { program, at } => {
            functions.insert(FunctionKey::new(*program, *at & FUNCTION_OFFSET));
        }
        Expr::VirtualFunctionRef { ty, slot, .. } => {
            slots.insert(*slot);
            through.insert((TypeKey::of(ty), *slot));
        }
        _ => {}
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            stmt.each_expr(&mut |top| top.walk(&mut note));
        }
        if let Some(e) = block.term.expr() {
            e.walk(&mut note);
        }
    }
    project.unseen.extend(functions);
    project.unseen.extend(taken.iter().copied());
    unseen_calls(project, Some((slots, natives)));
    unseen_through(project, through);
}

/// Notes the slots code no part read calls through or takes a delegate of, each with the type it names, `None` where no key names it: a call through one may reach what that slot of that type may run.
// ⚠ Beside `unseen_calls`, which keeps the slot's number alone: a number this names no type for is
// still taken to be called through every type.
pub fn unseen_through(project: &mut Project, slots: BTreeSet<(Option<TypeKey>, u32)>) {
    arguments::unseen_through(project, slots);
}

/// The function a call reaches, where it is a function of a program: this one's, or another's by its hash and offset.
pub(crate) fn key_of(program: u32, callee: &Callee) -> Option<FunctionKey> {
    match callee {
        Callee::Local { at, .. } => Some(FunctionKey::new(program, *at)),
        Callee::Import { program, at, .. } => Some(FunctionKey::new(*program, *at)),
        _ => None,
    }
}

/// Whether a signature waits on nothing: [`settle`] has run over it, or it never waited.
pub(crate) fn settled(signature: &Signature) -> bool {
    signature.params.last().is_none_or(|last| last.cells != 0)
}

/// The place in `params` of the parameter that starts at cell `cell` of a function's parameters.
pub(crate) fn param_at(signature: &Signature, cell: u32) -> Option<usize> {
    let mut at = 0u32;
    for (n, param) in signature.params.iter().enumerate() {
        if at == cell && param.cells > 0 {
            return Some(n);
        }
        at = at.checked_add(param.cells)?;
        if at > cell {
            return None;
        }
    }
    None
}

/// The parameter cells a function only ever passes whole to functions of a program, so that no reading of its own types them.
pub(crate) fn passed_on(f: &cfg::Function) -> Vec<u32> {
    let body = Body::of(f);
    let cells = (0u32..).zip(&body.cells);
    cells
        .filter(|(_, cell)| cell.only_passed())
        .map(|(n, _)| n)
        .collect()
}

/// What a signature still waits on once the function's own code is read; kept at its end until [`settle`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Open {
    /// Whether the result's kind is still to be found: `result` is then what the function's own code says so far.
    live: bool,
    /// The lowest and the highest constant the function returns, as signed cells.
    lo: i64,
    hi: i64,
    /// Whether the function returns several cells and its own code does not say how many.
    wide: bool,
    /// The functions whose result the function hands back as its own.
    returned: Vec<FunctionKey>,
    /// Each parameter cell the function only passes on: the cell, the function given it, and the cell of that function's parameters it lands in.
    forwards: Vec<(u32, FunctionKey, u32)>,
    /// Whether an integer the function returns is no float's bits.
    #[serde(default)]
    odd: bool,
    /// Each parameter cell the function passes whole, whatever else it does with it: the cell, the function given it, and the cell it lands in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    passes: Vec<(u32, FunctionKey, u32)>,
    /// How the function reads the result of each function it calls, where a read says anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    uses: Vec<(FunctionKey, Usage)>,
    /// The functions a call of which the function returns, whatever else it returns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    handed: Vec<FunctionKey>,
    /// The functions the function takes a reference to, as a delegate is made of one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    taken: Vec<FunctionKey>,
    /// What the function passes for each parameter cell of the functions it calls, where an argument says anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gives: Vec<Given>,
    /// For each parameter cell of each function it calls, whether every argument of one cell it passes there is an `int` widened by its sign.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    narrow: Vec<(FunctionKey, u32, bool)>,
    /// The natives, by key, whose result the function hands back as its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    returned_natives: Vec<u64>,
    /// Where every `return` is zero, one, a truth or a result handed on, and some hands one on: the calls and slots whose results it hands on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backs: Option<Vec<Back>>,
    /// Where the result is a pointer to objects of two or more types alone: those types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    objects: Vec<String>,
    /// The parameter cells the function's code never mentions, in rising order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unread: Vec<u32>,
    /// What the function's calls, as first read, hand each parameter cell of their callees, as `int`s widened by their sign.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    widening: Vec<Widening>,
    /// How the function reads the result of each virtual slot it calls through, where a read says anything.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    slot_uses: Vec<(Slot, Usage)>,
    /// The virtual slots a call through which the function returns, whatever else it returns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    handed_slots: Vec<Slot>,
    /// Each parameter cell nothing types that the function reads only as 32 bits of one kind, besides passing it whole to functions of a program: the cell and that kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    alone: Vec<(u32, Kind)>,
}

/// A result one `return` hands on as its own.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Back {
    /// Of a call of this function.
    Call(FunctionKey),
    /// Of a call through this virtual slot of an object of this type.
    Slot(TypeKey, u32),
    /// Of nothing handed on: a truth, a zero or a one of the function's own.
    Ground,
}

/// Puts what a signature waits on at its end, as a parameter of no cells; `false` where it cannot be written.
fn park(signature: &mut Signature, open: &Open) -> bool {
    let Ok(text) = serde_json::to_string(open) else {
        return false;
    };
    let kind = Kind::Value { ty: text, cells: 0 };
    signature.params.push(Param { kind, cells: 0 });
    true
}

/// Takes what [`park`] put off a signature; `None` for one that waits on nothing.
fn unpark(signature: &mut Signature) -> Option<Open> {
    if settled(signature) {
        return None;
    }
    let open: Option<Open> = match signature.params.pop()?.kind {
        Kind::Value { ty, .. } => serde_json::from_str(&ty).ok(),
        _ => None,
    };
    if open.is_none() {
        // What was waited on is lost, so what the function's own code said proves nothing.
        signature.result = Kind::Unknown;
    }
    open
}

/// What a run of cells is, as far as has been found.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    /// The kind every cell so far is widened as, where they have one.
    kind: Option<Kind>,
    /// A cell of no known kind is among them, or cells of two kinds are.
    dead: bool,
    /// The lowest and the highest integer constant among them, as signed cells; zero is a value of every kind.
    lo: i64,
    hi: i64,
    /// An integer constant among them is no float's bits.
    odd: bool,
    /// The functions whose results are among them.
    from: BTreeSet<FunctionKey>,
    /// Where `kind` is a pointer only because the cells are objects of two or more types: the names of those types; empty for any other pointer.
    objects: BTreeSet<String>,
}

impl Found {
    fn dead() -> Found {
        Found {
            dead: true,
            ..Found::default()
        }
    }

    fn of(kind: Kind) -> Found {
        Found {
            kind: Some(kind),
            ..Found::default()
        }
    }

    /// The same, as what a caller may say of a parameter: an integer is of no kind a caller states.
    // ⚠ An integer's sign, and whether it counts or names, is for the callee's own reads to say:
    // a kind stated on a caller's word would be held against them, and both would be lost.
    fn unnumbered(self) -> Found {
        match self.kind.as_ref().is_some_and(number) {
            true => Found::dead(),
            false => self,
        }
    }

    /// Adds what `other` says; returns whether that changed anything.
    fn join(&mut self, other: &Found) -> bool {
        if self.dead {
            return false;
        }
        let referred = referred(self, other);
        let clash = referred.is_none()
            && matches!((&self.kind, &other.kind), (Some(mine), Some(theirs)) if mine != theirs);
        let held = self.from.len();
        self.from.extend(other.from.iter().copied());
        if other.dead || clash || self.from.len() > MAX_FROM {
            *self = Found::dead();
            return true;
        }
        let mut changed = self.from.len() != held;
        if let Some((kind, objects)) = referred {
            changed |= self.kind.as_ref() != Some(&kind) || self.objects != objects;
            self.kind = Some(kind);
            self.objects = objects;
        } else if self.kind.is_none() && other.kind.is_some() {
            self.kind.clone_from(&other.kind);
            self.objects.clone_from(&other.objects);
            changed = true;
        }
        let (lo, hi) = (self.lo.min(other.lo), self.hi.max(other.hi));
        changed |= (lo, hi) != (self.lo, self.hi);
        (self.lo, self.hi) = (lo, hi);
        changed |= other.odd && !self.odd;
        self.odd |= other.odd;
        changed
    }

    /// Adds what `other` says where two kinds of any sort are no kind: what the functions given a cell each read it as, of which no common base is one.
    // ⚠ Two references read as two types ask for a type that is both, never one both are.
    fn join_exact(&mut self, other: &Found) -> bool {
        let differ =
            matches!((&self.kind, &other.kind), (Some(mine), Some(theirs)) if mine != theirs);
        if self.dead || !differ {
            return self.join(other);
        }
        *self = Found::dead();
        true
    }
}

/// The objects a reference may be: `Some(None)` for a pointer to anything, `None` for a kind that is no object nor pointer.
fn objects_of<'a>(
    kind: &'a Kind,
    objects: &'a BTreeSet<String>,
) -> Option<Option<Vec<&'a String>>> {
    match kind {
        Kind::Object(name) => Some(Some(vec![name])),
        Kind::Pointer if objects.is_empty() => Some(None),
        Kind::Pointer => Some(Some(objects.iter().collect())),
        _ => None,
    }
}

/// What two references are together, where both kinds are an object or a pointer: the one type both are of, else a pointer, with every type of object the cells are where each is an object.
fn referred(mine: &Found, theirs: &Found) -> Option<(Kind, BTreeSet<String>)> {
    let (Some(a), Some(b)) = (&mine.kind, &theirs.kind) else {
        return None;
    };
    let (a, b) = (
        objects_of(a, &mine.objects)?,
        objects_of(b, &theirs.objects)?,
    );
    let (Some(a), Some(b)) = (a, b) else {
        return Some((Kind::Pointer, BTreeSet::new()));
    };
    let mut all: BTreeSet<String> = a.into_iter().cloned().collect();
    all.extend(b.into_iter().cloned());
    if all.len() > MAX_FROM {
        return Some((Kind::Pointer, BTreeSet::new()));
    }
    if all.len() == 1 {
        let one = all.into_iter().next()?;
        return Some((Kind::Object(one), BTreeSet::new()));
    }
    Some((Kind::Pointer, all))
}

/// The kind `found` settles as: a pointer to objects of several types is the nearest type every one of them is, where the project knows one.
fn resolved(project: &Project, found: &Found) -> Option<Kind> {
    match &found.kind {
        Some(Kind::Pointer) if !found.objects.is_empty() => {
            let common = common_type(project, &found.objects);
            Some(common.map_or(Kind::Pointer, |ty| Kind::Object(ty.to_string())))
        }
        kind => kind.clone(),
    }
}

/// The nearest type every type named is: the first base of the first of them that all derive from, else the one interface they all implement.
// ⚠ Never a type below one of them: that would say more of the objects than the code does. A
// builtin root gives way to the one interface all implement, where there is one.
fn common_type(project: &Project, names: &BTreeSet<String>) -> Option<TypeKey> {
    let keys = names
        .iter()
        .map(|name| TypeKey::of_name(name))
        .collect::<Option<Vec<TypeKey>>>()?;
    let first = *keys.first()?;
    let shared = |ty: TypeKey| keys.iter().all(|key| project.is_a(*key, ty));
    let mut class = None;
    let mut interfaces = BTreeSet::new();
    let mut at = Some(first);
    for _ in 0..BASES {
        let Some(ty) = at else {
            break;
        };
        if class.is_none() && shared(ty) {
            if ty.builtin().is_none() {
                return Some(ty);
            }
            class = Some(ty);
        }
        let facts = project.types.get(&ty);
        if let Some(facts) = facts {
            let common = facts.interfaces.iter().copied().filter(|i| shared(*i));
            interfaces.extend(common);
        }
        at = facts.and_then(|facts| facts.base);
    }
    match interfaces.len() {
        1 => interfaces.into_iter().next(),
        _ => class,
    }
}

/// Whether every integer constant among the cells of `found` is, as a cell, what a value of `kind` widens to.
fn holds(kind: &Kind, found: &Found) -> bool {
    let (lo, hi) = (found.lo, found.hi);
    let within = |least: i64, most: i64| least <= lo && hi <= most;
    match kind {
        Kind::Bool => within(0, 1),
        Kind::I8 => within(i8::MIN.into(), i8::MAX.into()),
        Kind::U8 => within(0, u8::MAX.into()),
        Kind::I16 => within(i16::MIN.into(), i16::MAX.into()),
        Kind::U16 => within(0, u16::MAX.into()),
        Kind::I32 => within(i32::MIN.into(), i32::MAX.into()),
        Kind::U32 | Kind::Hash => within(0, u32::MAX.into()),
        Kind::I64 | Kind::U64 => true,
        // An integer among floats is one only as the bits of a float.
        Kind::F32 => !found.odd,
        // An integer among references is one only as zero.
        _ => within(0, 0),
    }
}

/// Whether a cell is the bits of a float a source would hold: nothing above them, or, unless `exact`, the sign an `int` of those bits widens with.
pub(crate) fn float_bits(cell: u64, exact: bool) -> bool {
    let (low, high) = (cell & 0xFFFF_FFFF, cell >> 32);
    let widened = !exact && high == 0xFFFF_FFFF && low >> 31 == 1;
    plausible(low) && (high == 0 || widened)
}

/// Whether 32 bits are a float a source would hold: not a denormal, which is a small integer, nor a NaN.
fn plausible(bits: u64) -> bool {
    let exponent = (bits >> 23) & 0xFF;
    let no_number = exponent == 0xFF && bits & 0x007F_FFFF != 0;
    bits <= u64::from(u32::MAX) && exponent != 0 && !no_number
}

/// What a constant says of the cells it is among: a kind for a truth or a float, a bound for an integer, nothing for zero.
// `exact` asks of an integer that is a float's bits that its cell be the float's cell too.
fn constant(c: &Const, exact: bool) -> Found {
    match &c.kind {
        _ if c.bits == 0 => Found::default(),
        Kind::Bool if c.bits == 1 => Found::of(Kind::Bool),
        Kind::F32 if plausible(c.bits) => Found::of(Kind::F32),
        Kind::F64 => Found::of(Kind::F64),
        kind if kind.is_integer() || matches!(kind, Kind::Hash | Kind::F32) => {
            let cell = c.bits as i64;
            Found {
                lo: cell.min(0),
                hi: cell.max(0),
                odd: !float_bits(c.bits, exact),
                ..Found::default()
            }
        }
        _ => Found::dead(),
    }
}

/// What an operator that works at `kind` yields: a cell widened as that kind, for a kind operators work at.
fn computed(kind: Kind) -> Found {
    match kind {
        Kind::Bool | Kind::I32 | Kind::U32 | Kind::I64 | Kind::U64 | Kind::F32 | Kind::F64 => {
            Found::of(kind)
        }
        _ => Found::dead(),
    }
}

/// Reads what the expressions of one function are, by their form and by what its variables hold.
struct Reader<'a> {
    head: &'a Head,
    names: &'a Names,
    /// What each variable that only assignments write holds, joined over those assignments.
    vars: HashMap<Var, Found>,
}

impl<'a> Reader<'a> {
    /// Reads what each variable of `f` that only assignments write holds.
    fn of(f: &'a cfg::Function, names: &'a Names, body: &Body) -> Reader<'a> {
        let mut reader = Reader {
            head: &f.head,
            names,
            vars: HashMap::new(),
        };
        // ⚠ Only a variable nothing but an assignment writes: a parameter is the caller's, and a
        // local at or above one whose address is taken may be written through that address.
        let sealed = |var: Var| match var {
            Var::Local(n) => body.lowest_local.is_none_or(|low| n < low),
            Var::Value { .. } | Var::Stack { .. } => !body.addressed.contains(&var),
            Var::Param(_) | Var::Global { .. } => false,
        };
        let mut sets: Vec<(Var, &Expr)> = Vec::new();
        for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
            match stmt {
                Stmt::Assign { target, value } => sets.push((*target, value)),
                Stmt::AssignMany { targets, values } => {
                    sets.extend(targets.iter().copied().zip(values));
                }
                _ => {}
            }
        }
        sets.retain(|(target, _)| sealed(*target));
        for (target, _) in &sets {
            reader.vars.entry(*target).or_default();
        }
        let mut moving = true;
        for _ in 0..ROUNDS {
            moving = false;
            for (target, value) in &sets {
                let given = reader.expr(value, 0);
                if let Some(held) = reader.vars.get_mut(target) {
                    moving |= held.join(&given);
                }
            }
            if !moving {
                break;
            }
        }
        if moving {
            // A join stopped early has not met all it holds.
            reader.vars.clear();
        }
        reader
    }
}

impl Reader<'_> {
    fn expr(&self, e: &Expr, depth: u32) -> Found {
        if depth > MAX_DEPTH {
            return Found::dead();
        }
        let d = depth + 1;
        match e {
            Expr::Const(c) => constant(c, true),
            Expr::Var(var) => self.var(*var),
            Expr::Sugar { e: inner, .. } => self.expr(inner, d),
            // All 64 bits are the cell itself.
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => self.expr(inner, d),
            Expr::Cast { to, .. } => Found::of(to.kind()),
            Expr::Truth(_) => Found::of(Kind::Bool),
            Expr::Binary { op, .. } if op.is_logical() => Found::of(Kind::Bool),
            Expr::Binary { at, .. } => computed(at.clone()),
            Expr::Unary { .. } => computed(e.listed_kind()),
            Expr::Select { then, els, .. } => {
                let mut found = self.expr(then, d);
                found.join(&self.expr(els, d));
                found
            }
            Expr::Call {
                callee, returns, ..
            } => match key_of(self.head.program, callee) {
                Some(key) if matches!(returns, None | Some(1)) => Found {
                    from: BTreeSet::from([key]),
                    ..Found::default()
                },
                Some(_) => Found::dead(),
                // The runtime's own operations say how they widen what they yield.
                None => match yielded_shape(self.names, callee, *returns) {
                    Kind::Unknown => Found::dead(),
                    shape => Found::of(shape),
                },
            },
            // Four bytes and eight are loaded as they lie, whatever they are.
            Expr::Load {
                ty: Scalar::I32 | Scalar::U64,
                ..
            } => Found::dead(),
            Expr::Load { ty, .. } => Found::of(ty.kind()),
            Expr::NewObject(ty) => Found::of(Kind::Object(ty.name.clone())),
            Expr::NewArray { .. } | Expr::AddrOf { .. } | Expr::ByteOffset { .. } => {
                Found::of(Kind::Pointer)
            }
            Expr::StringConstant { .. } => Found::of(Kind::String),
            _ => Found::dead(),
        }
    }

    fn var(&self, var: Var) -> Found {
        let info = self.head.vars.get(&var);
        if info.is_some_and(|info| info.width == Width::Cells) {
            return Found::dead();
        }
        // A kind that fills the cell and that the uses of the variable prove is the cell, however it came there.
        let filling = info.map(|info| &info.kind).filter(|kind| {
            matches!(
                kind,
                Kind::I64 | Kind::U64 | Kind::F64 | Kind::Pointer | Kind::String
            )
        });
        match (filling, self.vars.get(&var)) {
            (Some(kind), _) => Found::of(kind.clone()),
            (None, Some(found)) => found.clone(),
            (None, None) => Found::dead(),
        }
    }

    /// What an argument says of the parameter it is passed as: a kind where the code states one, nothing where it states none.
    // ⚠ Not what `expr` proves: a variable's declared kind is how its function reads it, never
    // how its cell is widened, so this types a parameter and may take no cast off anything.
    fn given(&self, e: &Expr, depth: u32) -> Found {
        if depth > MAX_DEPTH {
            return Found::default();
        }
        let d = depth + 1;
        match e {
            Expr::Var(var) => self.held(*var),
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => self.given(inner, d),
            // Two kinds on the two ways of one argument are a parameter of neither.
            Expr::Select { then, els, .. } => {
                let mut found = self.given(then, d);
                found.join(&self.given(els, d));
                found
            }
            Expr::Const(c) => said(constant(c, false)),
            other => said(self.expr(other, d)),
        }
    }

    /// What a variable passed as an argument is: the kind its function's reads gave it, else what its assignments make it.
    fn held(&self, var: Var) -> Found {
        let info = self.head.vars.get(&var);
        if info.is_some_and(|info| info.width == Width::Cells) {
            return Found::default();
        }
        match info.map(|info| own_kind_of(&info.kind)) {
            Some(Kind::Unknown) | None => said(self.vars.get(&var).cloned().unwrap_or_default()),
            Some(kind) => said(Found::of(kind)),
        }
    }
}

/// What an argument's reading says of a parameter: nothing where nothing is known, and no kind this may state where it is an integer.
fn said(found: Found) -> Found {
    match found.dead {
        true => Found::default(),
        false => found.unnumbered(),
    }
}

/// Whether a kind is an integer of some width, or a hash.
fn number(kind: &Kind) -> bool {
    kind.is_integer() || *kind == Kind::Hash
}

/// A kind as a kind of one cell: one that takes several cells is unknown.
fn own_kind_of(kind: &Kind) -> Kind {
    match kind {
        Kind::Aggregate(_) | Kind::Vector | Kind::Handle | Kind::Value { .. } => Kind::Unknown,
        kind => kind.clone(),
    }
}

/// What the cells a function of one returned cell hands back are, by its own code.
fn returned(f: &cfg::Function, reader: &Reader<'_>) -> Found {
    let mut found = Found::default();
    // Every block, reached or not: a handler's `return` is reached by no jump.
    for block in &f.cfg.blocks {
        if let Terminator::Return(Some(e)) = &block.term {
            found.join(&reader.expr(e, 0));
        }
    }
    found
}

/// The cell count of a concrete multi-cell kind (`Vector`, `Handle`, or `Value` of 2+ cells).
pub(super) fn wide_cells_of(kind: &Kind) -> Option<u32> {
    match kind {
        Kind::Vector | Kind::Handle => Some(2),
        Kind::Value { ty, cells } if *cells >= 2 && !ty.is_empty() => Some(*cells),
        _ => None,
    }
}

/// The concrete multi-cell kind `head` states for `var` matching `want` cells (or any 2+ cells when `want == 0`).
fn var_wide_kind(head: &Head, var: Var, want: u32) -> Option<Kind> {
    if let Some(info) = head.vars.get(&var) {
        if let Some(cells) = wide_cells_of(&info.kind) {
            if want == 0 || cells == want {
                return Some(info.kind.clone());
            }
        }
    }
    if let Some(Some((ty, cells))) = head.value_types.get(&var) {
        if ty.builtin().is_none() && *cells >= 2 && (want == 0 || *cells == want) {
            return Some(Kind::Value {
                ty: ty.to_string(),
                cells: *cells,
            });
        }
    }
    None
}

/// The owner type of a non-static receiver for `own`, from `members` or a unique vtable slot owner in `project.types`.
fn receiver_owner(project: &Project, own: FunctionKey) -> Option<TypeKey> {
    if let Some(member) = project.members.get(&own).filter(|m| !m.is_static) {
        return Some(member.owner);
    }
    let mut found: Option<TypeKey> = None;
    for (ty, facts) in &project.types {
        if facts.slots.values().any(|f| *f == own) {
            if found.is_some() {
                return None;
            }
            found = Some(*ty);
        }
    }
    found
}

/// Unwraps constant `ByteOffset`s around `addr` into `offset`.
fn fold_byte_offset(mut addr: &Expr, offset: u32) -> (&Expr, Option<u32>) {
    let mut at = Some(offset);
    for _ in 0..8 {
        let Expr::ByteOffset {
            addr: inner,
            offset: by,
        } = handed(addr)
        else {
            break;
        };
        let by = match handed(by) {
            Expr::Const(c) => u32::try_from(c.bits).ok(),
            _ => None,
        };
        at = at.zip(by).and_then(|(a, b)| a.checked_add(b));
        addr = inner;
    }
    (addr, at)
}

/// What a multi-cell expression evaluates to (`Vector`, `Handle`, or `Value` of matching cells).
#[allow(clippy::too_many_arguments)]
fn wide_expr(
    e: &Expr,
    head: &Head,
    project: &Project,
    owner: Option<TypeKey>,
    groups: &BTreeMap<u32, (u32, bool)>,
    vars: &HashMap<Var, Found>,
    returns: u32,
    depth: u32,
) -> Found {
    if depth > MAX_DEPTH {
        return Found::dead();
    }
    let d = depth + 1;
    match e {
        Expr::Sugar { e: inner, .. } => {
            wide_expr(inner, head, project, owner, groups, vars, returns, d)
        }
        Expr::Vector3(_) if returns == 0 || returns == 2 => Found::of(Kind::Vector),
        Expr::GuidEmpty if returns == 0 || returns == 2 => Found::of(Kind::Handle),
        Expr::ZeroSlots(cells) if *cells >= 2 && (returns == 0 || *cells == returns) => {
            Found::default()
        }
        Expr::Select { then, els, .. } => {
            let mut found = wide_expr(then, head, project, owner, groups, vars, returns, d);
            found.join(&wide_expr(
                els, head, project, owner, groups, vars, returns, d,
            ));
            found
        }
        Expr::Var(var) => {
            if let Some(kind) = var_wide_kind(head, *var, returns) {
                return Found::of(kind);
            }
            vars.get(var).cloned().unwrap_or_else(Found::dead)
        }
        Expr::Cells(items) => match run(items) {
            Some((first, 2))
                if (returns == 0 || returns == 2) && groups.get(&first) == Some(&(2, true)) =>
            {
                Found::of(Kind::Handle)
            }
            _ => Found::dead(),
        },
        Expr::LoadBytes {
            addr,
            offset,
            bytes,
        } => {
            let cells = bytes.div_ceil(8);
            if cells < 2 || (returns != 0 && cells != returns) {
                return Found::dead();
            }
            let (base_addr, total_offset) = fold_byte_offset(addr, *offset);
            match handed(base_addr) {
                Expr::AddrOf { var, cell: 0 } if total_offset == Some(0) => {
                    var_wide_kind(head, *var, cells).map_or_else(Found::dead, Found::of)
                }
                Expr::Var(Var::Param(0)) => {
                    let Some((owner, at)) = owner.zip(total_offset) else {
                        return Found::dead();
                    };
                    let field = project
                        .field(owner, at)
                        .filter(|f| f.bytes == *bytes && wide_cells_of(&f.kind) == Some(cells));
                    field.map_or_else(Found::dead, |f| Found::of(f.kind.clone()))
                }
                _ => Found::dead(),
            }
        }
        Expr::Call {
            callee,
            returns: call_returns,
            ..
        } => {
            let ok_cells = call_returns.is_none_or(|c| c >= 2 && (returns == 0 || c == returns));
            match (key_of(head.program, callee), callee) {
                (Some(key), _) if ok_cells => Found {
                    from: BTreeSet::from([key]),
                    ..Found::default()
                },
                (None, Callee::Intrinsic { name, .. })
                    if name.starts_with("packed_vector_")
                        && *call_returns == Some(2)
                        && (returns == 0 || returns == 2) =>
                {
                    Found::of(Kind::Vector)
                }
                _ => Found::dead(),
            }
        }
        _ => Found::dead(),
    }
}

/// What the cells a function of several returned cells hands back are, by its own code.
fn returned_cells(f: &cfg::Function, project: &Project, body: &Body, returns: u32) -> Found {
    let head = &f.head;
    let own = FunctionKey::new(head.program, head.at);
    let groups = body.groups();
    let owner = receiver_owner(project, own);
    let sealed = |var: Var| match var {
        Var::Local(n) => body.lowest_local.is_none_or(|low| n < low),
        Var::Value { .. } | Var::Stack { .. } => !body.addressed.contains(&var),
        Var::Param(_) | Var::Global { .. } => false,
    };
    let mut sets: Vec<(Var, &Expr)> = Vec::new();
    for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
        match stmt {
            Stmt::Assign { target, value } => sets.push((*target, value)),
            Stmt::AssignMany { targets, values } => {
                sets.extend(targets.iter().copied().zip(values));
            }
            _ => {}
        }
    }
    sets.retain(|(target, _)| sealed(*target));
    let mut vars: HashMap<Var, Found> = HashMap::new();
    for (target, _) in &sets {
        vars.entry(*target).or_default();
    }
    let mut moving = true;
    for _ in 0..ROUNDS {
        moving = false;
        for (target, value) in &sets {
            let given = wide_expr(value, head, project, owner, &groups, &vars, returns, 0);
            if let Some(held) = vars.get_mut(target) {
                moving |= held.join(&given);
            }
        }
        if !moving {
            break;
        }
    }
    if moving {
        vars.clear();
    }
    let mut found = Found::default();
    for block in &f.cfg.blocks {
        if let Terminator::Return(Some(e)) = &block.term {
            found.join(&wide_expr(
                e, head, project, owner, &groups, &vars, returns, 0,
            ));
        }
    }
    found
}

/// The results a function of one returned cell hands on, where every `return` is zero, one, a truth, or such a result, and some `return` hands one on.
// ⚠ What a variable returned holds counts only where nothing but its assignments writes it, as
// the reader has it; a slot's result only as the call yields it, one cell.
fn truth_backs(f: &cfg::Function, reader: &Reader<'_>, body: &Body) -> Option<Vec<Back>> {
    let mut backs: BTreeSet<Back> = BTreeSet::new();
    for block in &f.cfg.blocks {
        let Terminator::Return(Some(e)) = &block.term else {
            continue;
        };
        let mut take = |held: Vec<Back>| match held.is_empty() {
            true => {
                backs.insert(Back::Ground);
            }
            false => backs.extend(held),
        };
        match handed(e) {
            Expr::Var(var) if reader.expr(e, 0).dead => {
                for value in sealed_values(f, body, *var)? {
                    take(truth_back(reader, value)?);
                }
            }
            _ => take(truth_back(reader, e)?),
        }
    }
    // ⚠ A function of its own truths alone is left to what types it: only a result handed on is
    // proved here.
    let handed_on = backs.iter().any(|back| *back != Back::Ground);
    handed_on.then(|| backs.into_iter().collect())
}

/// What one value returned hands on, where it is zero, one, a truth or results handed on; `None` for anything else.
fn truth_back(reader: &Reader<'_>, e: &Expr) -> Option<Vec<Back>> {
    if let Expr::Call {
        callee: Callee::Virtual { ty, slot, .. },
        returns: None | Some(1),
        ..
    } = handed(e)
    {
        return Some(vec![Back::Slot(TypeKey::of_name(ty)?, *slot)]);
    }
    let found = reader.expr(e, 0);
    let truth = matches!(found.kind, None | Some(Kind::Bool));
    let within = 0 <= found.lo && found.hi <= 1;
    if found.dead || !truth || !within || !found.objects.is_empty() {
        return None;
    }
    Some(found.from.iter().copied().map(Back::Call).collect())
}

/// `e` under the readings that hand on its whole cell.
fn handed(e: &Expr) -> &Expr {
    let mut at = e;
    for _ in 0..MAX_DEPTH {
        match at {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => at = &**inner,
            _ => break,
        }
    }
    at
}

/// Every value assigned to `var`, where nothing but those assignments writes it and it is a variable of one cell.
fn sealed_values<'f>(f: &'f cfg::Function, body: &Body, var: Var) -> Option<Vec<&'f Expr>> {
    let sealed = match var {
        Var::Local(n) => body.lowest_local.is_none_or(|low| n < low),
        Var::Value { .. } | Var::Stack { .. } => !body.addressed.contains(&var),
        Var::Param(_) | Var::Global { .. } => false,
    };
    let one = f
        .head
        .vars
        .get(&var)
        .is_none_or(|info| info.width == Width::Cell);
    if !sealed || !one {
        return None;
    }
    let mut values = Vec::new();
    for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
        match stmt {
            Stmt::Assign { target, value } if *target == var => values.push(value),
            Stmt::AssignMany {
                targets,
                values: all,
            } => {
                let set = targets
                    .iter()
                    .zip(all)
                    .filter(|(target, _)| **target == var);
                values.extend(set.map(|(_, value)| value));
            }
            _ => {}
        }
    }
    (!values.is_empty()).then_some(values)
}

/// The cells a function of several returns, by its `return`s; where only the functions it hands the result of can say, `open` waits on them.
fn several(f: &cfg::Function, open: &mut Open) -> Option<u32> {
    let mut stated: Option<u32> = None;
    let mut from = BTreeSet::new();
    for block in &f.cfg.blocks {
        let Terminator::Return(Some(e)) = &block.term else {
            continue;
        };
        match (cells_of(e, &f.head), e) {
            (Some(cells), _) => {
                if stated.is_some_and(|held| held != cells) {
                    return None;
                }
                stated = Some(cells);
            }
            (None, Expr::Call { callee, .. }) => from.extend(key_of(f.head.program, callee)),
            (None, _) => {}
        }
    }
    if stated.is_none() && !from.is_empty() {
        open.wide = true;
        open.returned = from.into_iter().collect();
        return Some(0);
    }
    stated
}

/// The kind a function's own code gives one of its parameter cells, where it is a kind of one cell.
fn own_kind(head: &Head, cell: u32) -> Kind {
    match head.vars.get(&Var::Param(cell)) {
        Some(info) if info.width == Width::Cell => match &info.kind {
            Kind::Aggregate(_) | Kind::Vector | Kind::Handle | Kind::Value { .. } => Kind::Unknown,
            kind => kind.clone(),
        },
        _ => Kind::Unknown,
    }
}

/// The parameters `f` copies whole into another variable, alone or among the values of a row.
fn copied_params(f: &cfg::Function) -> BTreeSet<u32> {
    let mut copied = BTreeSet::new();
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            let values = match stmt {
                Stmt::Assign { value, .. } => std::slice::from_ref(value),
                Stmt::AssignMany { values, .. } => values.as_slice(),
                _ => continue,
            };
            for value in values {
                if let Expr::Var(Var::Param(n)) = value {
                    copied.insert(*n);
                }
            }
        }
    }
    copied
}

/// How a function's code mentions one of its parameter cells.
#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    /// Every mention: a read, an assignment, its address taken.
    mentions: u32,
    /// Mentions as one item among a call's arguments or a group's cells, or as the first of cells read at once.
    listed: u32,
    /// Mentions as a whole argument of a function of a program, at a cell of its parameters that is known.
    passed: u32,
    /// Some such item does not follow the cell before this one.
    split: bool,
    /// Some such item is not followed by the cell after this one.
    cut: bool,
}

impl Cell {
    fn only_passed(&self) -> bool {
        self.passed > 0 && self.passed == self.mentions
    }
}

/// What one reading of a function's code finds of its calls and of how it uses its parameters.
#[derive(Default)]
struct Body {
    /// The functions of a program the function calls.
    calls: BTreeSet<FunctionKey>,
    /// One entry a parameter cell.
    cells: Vec<Cell>,
    /// Runs of parameter cells used as one value: the first cell and the cells, and whether as a handle.
    runs: BTreeMap<(u32, u32), bool>,
    /// Each parameter cell passed whole to a function of a program: the cell, the function, and the cell of its parameters.
    forwards: Vec<(u32, FunctionKey, u32)>,
    /// The lowest local whose address is taken.
    lowest_local: Option<u32>,
    /// The lowest parameter cell whose address is taken: the cells from it on may be read through that address.
    lowest_param: Option<u32>,
    /// The temporaries whose address is taken.
    addressed: HashSet<Var>,
}

impl Body {
    fn of(f: &cfg::Function) -> Body {
        let mut body = Body {
            cells: vec![Cell::default(); f.head.params.min(MAX_PARAMS) as usize],
            ..Body::default()
        };
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                for target in stmt.targets() {
                    body.mention(*target);
                }
                stmt.each_expr(&mut |top| body.expr(&f.head, top));
            }
            if let Some(e) = block.term.expr() {
                body.expr(&f.head, e);
            }
        }
        body
    }

    fn mention(&mut self, var: Var) {
        if let Var::Param(n) = var {
            if let Some(cell) = self.cells.get_mut(n as usize) {
                cell.mentions += 1;
            }
        }
    }

    fn expr(&mut self, head: &Head, top: &Expr) {
        top.walk(&mut |e| match e {
            Expr::Var(var) => self.mention(*var),
            Expr::AddrOf { var, .. } => {
                self.mention(*var);
                match *var {
                    Var::Local(n) => {
                        self.lowest_local = Some(self.lowest_local.map_or(n, |low| low.min(n)));
                    }
                    Var::Value { .. } | Var::Stack { .. } => {
                        self.addressed.insert(*var);
                    }
                    Var::Param(n) => {
                        self.lowest_param = Some(self.lowest_param.map_or(n, |low| low.min(n)));
                    }
                    Var::Global { .. } => {}
                }
            }
            Expr::LoadBytes {
                addr,
                offset: 0,
                bytes,
            } => {
                if let Expr::AddrOf {
                    var: Var::Param(first),
                    cell: 0,
                } = &**addr
                {
                    self.whole(*first, bytes.div_ceil(8));
                }
            }
            Expr::Cells(items) => {
                self.list(items);
                if let Some(whole) = run(items) {
                    self.runs.entry(whole).or_insert(false);
                }
            }
            Expr::Call { callee, args, .. } => self.call(head, callee, args),
            _ => {}
        });
    }

    /// Notes `cells` parameter cells from `first` on read at once through the address of the first.
    // The address is the one mention, and stands for the cells as a group of them would.
    fn whole(&mut self, first: u32, cells: u32) {
        let last = match cells {
            0 | 1 => None,
            _ => first.checked_add(cells - 1),
        };
        let Some(last) = last else {
            return;
        };
        if let Some(cell) = self.cells.get_mut(first as usize) {
            cell.listed += 1;
            cell.split = true;
        }
        if let Some(cell) = self.cells.get_mut(last as usize) {
            cell.cut = true;
        }
        self.runs.entry((first, cells)).or_insert(false);
    }

    /// Notes each parameter cell that is an item of `items`, and whether its neighbours there are the cells beside it.
    fn list(&mut self, items: &[Expr]) {
        let param = |at: usize| match items.get(at) {
            Some(Expr::Var(Var::Param(n))) => Some(*n),
            _ => None,
        };
        for at in 0..items.len() {
            let Some(n) = param(at) else {
                continue;
            };
            let follows = at > 0 && n > 0 && param(at - 1) == Some(n - 1);
            let followed = n
                .checked_add(1)
                .is_some_and(|next| param(at + 1) == Some(next));
            if let Some(cell) = self.cells.get_mut(n as usize) {
                cell.listed += 1;
                cell.split |= !follows;
                cell.cut |= !followed;
            }
        }
    }

    fn call(&mut self, head: &Head, callee: &Callee, args: &[Expr]) {
        self.list(args);
        let handles =
            matches!(callee, Callee::Builtin { path, .. } if HANDLE_TESTS.contains(&path.as_str()));
        if handles && args.len() == 4 {
            for pair in args.chunks(2) {
                if let Some(handle) = run(pair) {
                    self.runs.insert(handle, true);
                }
            }
        }
        let Some(key) = key_of(head.program, callee) else {
            return;
        };
        self.calls.insert(key);
        // The cell of the callee's parameters each argument starts at, while the arguments before it say their cells.
        let mut at = Some(0u32);
        for arg in args {
            let Some(cell) = at else {
                break;
            };
            if let Expr::Var(Var::Param(n)) = arg {
                if let Some(own) = self.cells.get_mut(*n as usize) {
                    own.passed += 1;
                    self.forwards.push((*n, key, cell));
                }
            }
            at = cells_of(arg, head).and_then(|cells| cell.checked_add(cells));
        }
    }

    /// The runs of parameter cells that are one value wherever the function mentions them: by first cell, the cells and whether a handle.
    // A run stands only where no other run takes some of its cells and not all.
    fn groups(&self) -> BTreeMap<u32, (u32, bool)> {
        let mut groups = BTreeMap::new();
        // One past the last cell of the runs before this one.
        let mut reach = 0u64;
        let mut runs = self.runs.iter().peekable();
        while let Some((&(first, cells), &handle)) = runs.next() {
            let end = u64::from(first) + u64::from(cells);
            let next_starts = runs.peek().map(|next| u64::from(next.0 .0));
            let apart = reach <= u64::from(first) && next_starts.is_none_or(|next| next >= end);
            reach = reach.max(end);
            if apart && self.whole_run(first, cells) {
                groups.insert(first, (cells, handle));
            }
        }
        groups
    }

    /// Whether every mention of each cell of a run is of the run whole and in order.
    fn whole_run(&self, first: u32, cells: u32) -> bool {
        let range = first
            .checked_add(cells)
            .map(|end| first as usize..end as usize);
        let Some(run) = range.and_then(|range| self.cells.get(range)) else {
            return false;
        };
        run.iter().enumerate().all(|(at, cell)| {
            let inside = (at == 0 || !cell.split) && (at + 1 == run.len() || !cell.cut);
            cell.mentions == cell.listed && inside
        })
    }
}

/// The parameter cells a list of expressions is made of, where it is two or more of them in a row and nothing else: the first and how many.
fn run(items: &[Expr]) -> Option<(u32, u32)> {
    let Some(Expr::Var(Var::Param(first))) = items.first() else {
        return None;
    };
    let cells = u32::try_from(items.len())
        .ok()
        .filter(|cells| *cells >= 2)?;
    let in_order = (0..cells).zip(items).all(
        |(at, item)| matches!(item, Expr::Var(Var::Param(n)) if first.checked_add(at) == Some(*n)),
    );
    in_order.then_some((*first, cells))
}

/// What a function that waits on nothing returns, by its signature; one the project does not hold returns what nothing knows.
fn stated(project: &Project, function: &FunctionKey) -> Found {
    match project.signatures.get(function) {
        Some(held) if held.returns >= 1 && held.result != Kind::Unknown => {
            Found::of(held.result.clone())
        }
        _ => Found::dead(),
    }
}

/// Settles the result of each function that waited: its kind where all it hands on agree, its cells where they say.
// A result that is constants alone, its own and those of the functions it hands on, is of no
// kind by that: it takes the kind its uses read, then the kind its line of a slot agrees on.
fn results(
    project: &mut Project,
    open: &BTreeMap<FunctionKey, Open>,
    shared: &Shared,
) -> BTreeMap<FunctionKey, Found> {
    let mut kinds: BTreeMap<FunctionKey, Found> = BTreeMap::new();
    let mut cells: BTreeMap<FunctionKey, u32> = BTreeMap::new();
    for (key, waits) in open {
        let Some(held) = project.signatures.get(key).filter(|_| waits.live) else {
            continue;
        };
        let own = Found {
            kind: (held.result != Kind::Unknown).then(|| held.result.clone()),
            lo: waits.lo,
            hi: waits.hi,
            odd: waits.odd,
            objects: waits.objects.iter().cloned().collect(),
            ..Found::default()
        };
        kinds.insert(*key, own);
    }
    let mut moving = true;
    for _ in 0..ROUNDS {
        moving = false;
        for (key, waits) in open {
            for callee in &waits.returned {
                if waits.live {
                    let theirs = match kinds.get(callee) {
                        Some(found) => found.clone(),
                        None => stated(project, callee),
                    };
                    if let Some(mine) = kinds.get_mut(key) {
                        moving |= mine.join(&theirs);
                    }
                }
                if waits.wide {
                    let theirs = match open.get(callee) {
                        Some(other) if other.wide => cells.get(callee).copied(),
                        _ => project.signatures.get(callee).map(|held| held.returns),
                    };
                    let mine = cells.get(key).copied();
                    let joined = match (mine, theirs) {
                        (_, None) => mine,
                        (None, _) => theirs,
                        (Some(a), Some(b)) if a == b => mine,
                        _ => Some(CLASH),
                    };
                    if let (true, Some(count)) = (joined != mine, joined) {
                        cells.insert(*key, count);
                        moving = true;
                    }
                }
            }
        }
        if !moving {
            break;
        }
    }
    for (key, waits) in open {
        // A function still changing when the rounds ran out has not met all it waits on.
        let unsettled = moving && !waits.returned.is_empty();
        if waits.wide {
            let count = cells.get(key).copied();
            let count = count.filter(|count| *count != CLASH && *count > 0 && !unsettled);
            match count {
                Some(count) => {
                    if let Some(held) = project.signatures.get_mut(key) {
                        held.returns = count;
                    }
                }
                // A count nothing states is no signature: a call of the function keeps saying none.
                None => {
                    project.signatures.remove(key);
                }
            }
        }
        if waits.live {
            let found = kinds.get(key).filter(|found| !found.dead && !unsettled);
            let returns = project.signatures.get(key).map(|held| held.returns);
            let kind = found.and_then(|found| match returns {
                Some(1) => {
                    let kind = resolved(project, found).or_else(|| shared.read_as(key, found));
                    let kind = kind.or_else(|| shared.line_read_as(key, found));
                    kind.filter(|kind| wide_cells_of(kind).is_none() && holds(kind, found))
                }
                Some(cells) if cells >= 2 => {
                    resolved(project, found).filter(|kind| wide_cells_of(kind) == Some(cells))
                }
                _ => None,
            });
            if let Some(held) = project.signatures.get_mut(key) {
                held.result = kind.unwrap_or(Kind::Unknown);
            }
            if unsettled {
                kinds.remove(key);
            }
        }
    }
    let _ = shared::agreed(project, open, &kinds, shared);
    kinds
}

/// Gives each parameter cell a function only passes on the one kind the functions given it read it as.
fn parameters(project: &mut Project, open: &BTreeMap<FunctionKey, Open>) {
    let mut kinds: BTreeMap<(FunctionKey, u32), Found> = BTreeMap::new();
    let mut moving = true;
    for _ in 0..ROUNDS {
        moving = false;
        for (key, waits) in open {
            for (cell, callee, at) in &waits.forwards {
                let theirs = match kinds.get(&(*callee, *at)) {
                    Some(found) => found.clone(),
                    None => {
                        let held = project.signatures.get(callee);
                        let param = held.and_then(|held| held.params.get(param_at(held, *at)?));
                        match param {
                            Some(param) if param.cells == 1 && param.kind != Kind::Unknown => {
                                Found::of(param.kind.clone())
                            }
                            // A cell nothing types says nothing.
                            _ => continue,
                        }
                    }
                };
                moving |= kinds.entry((*key, *cell)).or_default().join_exact(&theirs);
            }
        }
        if !moving {
            break;
        }
    }
    if moving {
        return;
    }
    for ((key, cell), found) in kinds {
        let (false, Some(kind)) = (found.dead, resolved(project, &found)) else {
            continue;
        };
        let Some(held) = project.signatures.get_mut(&key) else {
            continue;
        };
        let param = param_at(held, cell).and_then(|n| held.params.get_mut(n));
        if let Some(param) = param.filter(|param| param.cells == 1 && param.kind == Kind::Unknown) {
            param.kind = kind;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
