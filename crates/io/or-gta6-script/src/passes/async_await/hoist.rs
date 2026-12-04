//! A state machine's fields read as the variables of the method it was compiled from: what the
//! method held across an await and what its kick-off copied in, each a variable of the body.

// The method is written from a copy whose code reaches no field of the machine: a field read
// whole is its variable, a field reached by its address is that variable's address, and what
// the compiler alone wrote keeps the machine as it was. [`Hoisted::back`] gives the function the
// copy was made of, written back from the copy itself, which the before/after check runs.
//
// ⚠ The copy is written and read back, and never run: a field holds its value across an await,
// where a variable of a function's frame would not. Read as the method's own variable, it says
// what the source said.

use std::collections::{BTreeMap, BTreeSet};

use crate::class::{Class, Field, Method, Unit};
use crate::ir::{
    Callee, Const, Expr, ExprSugar, FunctionKey, Head, Kind, Scalar, Stmt, StoreKind, TypeKey, Var,
    VarInfo, Width,
};
use crate::tree::{self, Sugar};
use crate::{Context, Pass, Project};

use super::{constant, BOX, BUILDER, FIELDS, RUNNING};

/// A variable no function has: what an address of the machine is written by while the copy is made.
const MARK: Var = Var::Value {
    at: u32::MAX,
    index: u32::MAX,
};
/// The variables no function has that stand, while the copy is written back, for the variable of a field read under a cast, by the field's offset.
const CUT: u32 = u32::MAX - 1;

/// Where the code reaches its machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Machine {
    /// A step function's: through its one parameter.
    Param,
    /// A kick-off's: the local it holds the machine in, by its address.
    Local(Var),
}

/// How a field is read whole, or written whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whole {
    Load(Scalar),
    Store(StoreKind),
    Bytes,
}

impl Whole {
    /// Whether two scalar loads produce identical cell bits.
    fn same_load(a: Scalar, b: Scalar) -> bool {
        a == b
            || matches!(
                (a, b),
                (
                    Scalar::I64 | Scalar::U64 | Scalar::F64,
                    Scalar::I64 | Scalar::U64 | Scalar::F64
                ) | (Scalar::U32 | Scalar::F32, Scalar::U32 | Scalar::F32)
            )
    }

    /// Whether two whole-field accesses of the same field width produce identical runtime behaviour.
    fn same(a: Whole, b: Whole) -> bool {
        match (a, b) {
            (Whole::Load(x), Whole::Load(y)) => Whole::same_load(x, y),
            (Whole::Store(x), Whole::Store(y)) => {
                x == y
                    || matches!(
                        (x, y),
                        (
                            StoreKind::U64 | StoreKind::Ref,
                            StoreKind::U64 | StoreKind::Ref
                        )
                    )
            }
            (Whole::Load(Scalar::I64 | Scalar::U64 | Scalar::F64), Whole::Bytes)
            | (Whole::Bytes, Whole::Load(Scalar::I64 | Scalar::U64 | Scalar::F64))
            | (Whole::Store(StoreKind::U64 | StoreKind::Ref), Whole::Bytes)
            | (Whole::Bytes, Whole::Store(StoreKind::U64 | StoreKind::Ref))
            | (Whole::Bytes, Whole::Bytes) => true,
            _ => false,
        }
    }
}

/// How the variable of a field narrower than a cell holds it.
// ⚠ A load of a field narrower than a cell reads its bytes widened as the load says; a store puts
// only the bytes that fit. A variable is a whole cell: what it holds past the field's bytes must
// never be read as the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Narrow {
    /// A cell or more: the variable is the field.
    No,
    /// The variable holds what each store of it whole put there, cut to the field and widened as `T` reads it: a load of it whole as a `T` is the variable.
    Stored(Scalar),
    /// The variable's first bytes are the field: a load of it whole is the variable read as that load reads, a parameter's, whose callers hand a whole cell.
    Read,
    /// Of a width no load reads whole: reached only through the variable's address.
    Odd,
}

/// One field of the machine and the variable it reads as.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Slot {
    offset: u32,
    bytes: u32,
    kind: Kind,
    var: Var,
    load: Option<Whole>,
    store: Option<Whole>,
    /// Whether the copy takes the variable's address.
    addressed: bool,
    narrow: Narrow,
}

impl Slot {
    fn end(&self) -> u64 {
        u64::from(self.offset) + u64::from(self.bytes)
    }

    fn holds(&self, at: u32, bytes: u32) -> bool {
        at >= self.offset && u64::from(at) + u64::from(bytes) <= self.end()
    }
}

/// A function written with its machine's fields as variables, and what gives the function back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hoisted {
    /// The copy: what is written.
    pub whole: tree::Function,
    machine: Machine,
    slots: Vec<Slot>,
    /// What a step's hidden code reaches its machine by in the copy, whose parameters are the fields given.
    stand: Option<Var>,
    /// The statements of the body, by place, that the copy holds out of sight: the copies of a parameter into the machine.
    unshown: Vec<usize>,
    head: Head,
    /// Where each field starts whose variable of its own, no parameter, the copy may read before anything is assigned to it.
    unset: BTreeSet<u32>,
    /// Synthesized default-zero initializations prepended to `whole.body` for `unset` fields.
    zeroed: Vec<tree::Stmt>,
}

/// The address `e` is of the machine, and how many bytes into it, while the copy is made.
fn marked(e: &Expr) -> Option<u32> {
    match e {
        Expr::Var(var) if *var == MARK => Some(0),
        Expr::ByteOffset { addr, offset } => match (&**addr, &**offset) {
            (Expr::Var(var), Expr::Const(by)) if *var == MARK => u32::try_from(by.bits).ok(),
            _ => None,
        },
        _ => None,
    }
}

/// The address `at` bytes into the machine, while the copy is made.
fn mark(at: u32) -> Expr {
    match at {
        0 => Expr::Var(MARK),
        _ => Expr::ByteOffset {
            addr: Box::new(Expr::Var(MARK)),
            offset: Box::new(Expr::Const(Const {
                bits: u64::from(at),
                kind: Kind::Unknown,
            })),
        },
    }
}

/// `at` bytes from the address `base`.
fn past(base: Expr, at: u32) -> Expr {
    match at {
        0 => base,
        _ => Expr::ByteOffset {
            addr: Box::new(base),
            offset: Box::new(Expr::Const(Const {
                bits: u64::from(at),
                kind: Kind::Unknown,
            })),
        },
    }
}

/// The statement lists nested in `stmt`, each with whether only the compiler wrote it.
fn lists(stmt: &mut tree::Stmt, hidden: bool) -> Vec<(&mut Vec<tree::Stmt>, bool)> {
    match stmt {
        tree::Stmt::Sugar(sugar) => match &mut **sugar {
            Sugar::Hidden(stmts) => vec![(stmts, true)],
            Sugar::Await {
                suspend, resume, ..
            }
            | Sugar::Yield {
                suspend, resume, ..
            } => vec![(suspend, true), (resume, true)],
            other => other
                .parts_mut()
                .bodies
                .into_iter()
                .map(|list| (list, hidden))
                .collect(),
        },
        other => tree::nested_mut(other)
            .into_iter()
            .map(|list| (list, hidden))
            .collect(),
    }
}

/// Calls `simple` on each simple statement of `body` and `expr` on each test, with whether only the compiler wrote it.
fn each_part(
    body: &mut Vec<tree::Stmt>,
    simple: &mut impl FnMut(&mut Stmt, bool),
    expr: &mut impl FnMut(&mut Expr, bool),
) {
    // An explicit stack: a body nests as deep as its listing does.
    let mut work: Vec<(&mut Vec<tree::Stmt>, bool)> = vec![(body, false)];
    while let Some((list, hidden)) = work.pop() {
        for stmt in list.iter_mut() {
            match &mut *stmt {
                tree::Stmt::Simple(s) => simple(s, hidden),
                tree::Stmt::For {
                    init, step, cond, ..
                } => {
                    for s in init.iter_mut().chain(step.iter_mut()) {
                        simple(s, hidden);
                    }
                    if let Some(cond) = cond {
                        expr(cond, hidden);
                    }
                }
                tree::Stmt::Sugar(sugar) => {
                    if !matches!(**sugar, Sugar::Hidden(_)) {
                        let parts = sugar.parts_mut();
                        for s in parts.simples {
                            simple(s, hidden);
                        }
                        for e in parts.exprs {
                            expr(e, hidden);
                        }
                    }
                }
                other => tree::own_exprs_mut(other, &mut |e| expr(e, hidden)),
            }
            work.extend(lists(stmt, hidden));
        }
    }
}

/// How far into the machine the address `e` is, where it is one.
pub(super) fn into_machine(e: &Expr, machine: Machine) -> Option<u32> {
    match (e, machine) {
        (Expr::Var(Var::Param(0)), Machine::Param) => Some(0),
        (Expr::AddrOf { var, cell }, Machine::Local(local)) if *var == local => cell.checked_mul(8),
        (Expr::ByteOffset { addr, offset }, _) => {
            let by = u32::try_from(super::constant(offset)?.bits).ok()?;
            into_machine(addr, machine)?.checked_add(by)
        }
        (
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            },
            _,
        ) => into_machine(inner, machine),
        _ => None,
    }
}

/// The runs of bytes of the machine past its builder that `body` reaches or `declared` states, by offset: each a load's, a store's, a clear's, a step's or a field's, runs over one byte one; `None` where an address of the machine is handed on to no run of them, or where a run starts before the fields and ends among them.
// ⚠ Read off every access, the compiler's own among them: an address handed on reaches what the
// field there holds, and no more is known of how much that is.
fn spans(
    body: &[tree::Stmt],
    machine: Machine,
    declared: &[Field],
    floor: u32,
) -> Option<Vec<(u32, u32)>> {
    let mut runs: Vec<(u64, u64)> = Vec::new();
    let mut points: Vec<u64> = Vec::new();
    let mut fits = true;
    let note = |at: Option<u32>, past: u32, bytes: u32, runs: &mut Vec<(u64, u64)>| {
        if let Some(at) = at {
            let from = u64::from(at) + u64::from(past);
            runs.push((from, from + u64::from(bytes)));
        }
    };
    // What each expression reads, and the addresses it hands on: each of the machine that is no
    // part of a larger one and that no load goes through.
    let exprs = |top: &Expr, runs: &mut Vec<(u64, u64)>, points: &mut Vec<u64>| {
        let mut addresses: Vec<(*const Expr, u64)> = Vec::new();
        let mut inner: Vec<*const Expr> = Vec::new();
        top.walk(&mut |e| {
            let read = match e {
                Expr::Load { ty, addr, offset } => Some((addr, *offset, ty.bytes())),
                Expr::LoadBytes {
                    addr,
                    offset,
                    bytes,
                } => Some((addr, *offset, *bytes)),
                _ => None,
            };
            if let Some((addr, past, bytes)) = read {
                inner.push(&**addr as *const Expr);
                if let Some(at) = into_machine(addr, machine) {
                    let from = u64::from(at) + u64::from(past);
                    runs.push((from, from + u64::from(bytes)));
                }
            }
            if let Some(at) = into_machine(e, machine) {
                addresses.push((e as *const Expr, u64::from(at)));
                match e {
                    Expr::ByteOffset { addr: part, .. } | Expr::Cast { e: part, .. } => {
                        inner.push(&**part as *const Expr);
                    }
                    _ => {}
                }
            }
        });
        for (e, at) in addresses {
            if !inner.contains(&e) {
                points.push(at);
            }
        }
    };
    tree::each_simple(body, &mut |stmt| {
        let (addr, past, bytes) = match stmt {
            Stmt::Store {
                kind, addr, offset, ..
            } => (Some(addr), *offset, kind.bytes()),
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                ..
            } => (Some(addr), *offset, *bytes),
            Stmt::ZeroBytes { addr, bytes } => (Some(addr), 0, *bytes),
            Stmt::StepI32 { addr, offset, .. } => (Some(addr), *offset, 4),
            Stmt::StoreF32Slots {
                addr,
                offset,
                value,
            } => match value {
                Expr::Cells(items) => (
                    Some(addr),
                    *offset,
                    u32::try_from(items.len())
                        .unwrap_or(u32::MAX)
                        .saturating_mul(4),
                ),
                _ => {
                    fits &= into_machine(addr, machine).is_none();
                    (None, 0, 0)
                }
            },
            _ => (None, 0, 0),
        };
        if let Some(addr) = addr {
            note(into_machine(addr, machine), past, bytes, &mut runs);
        }
    });
    tree::each_expr(body, &mut |top| exprs(top, &mut runs, &mut points));
    if !fits {
        return None;
    }
    // A field the program states is a run of its own, whatever reaches it here.
    for field in declared
        .iter()
        .filter(|field| !field.is_static && field.bytes > 0)
    {
        let from = u64::from(field.offset);
        runs.push((from, from + u64::from(field.bytes)));
    }
    // The addresses a store or a clear goes through are its own, not handed on.
    let mut stored: Vec<u64> = Vec::new();
    tree::each_simple(body, &mut |stmt| {
        if let Stmt::Store { addr, .. }
        | Stmt::StoreBytes { addr, .. }
        | Stmt::ZeroBytes { addr, .. }
        | Stmt::StepI32 { addr, .. }
        | Stmt::StoreF32Slots { addr, .. } = stmt
        {
            if let Some(at) = into_machine(addr, machine) {
                stored.push(u64::from(at));
            }
        }
    });
    for at in stored {
        if let Some(place) = points.iter().position(|point| *point == at) {
            points.remove(place);
        }
    }
    let fields = u64::from(floor);
    runs.retain(|(from, to)| *to > fields || *from >= fields);
    if runs.iter().any(|(from, _)| *from < fields) {
        return None;
    }
    runs.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (from, to) in runs {
        match merged.last_mut() {
            Some(last) if from < last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    // An address handed on is of the start of a run, or within one: else nothing says what it reaches.
    let held = |point: u64| {
        point < fields
            || merged
                .iter()
                .any(|(from, to)| *from <= point && point < *to)
    };
    if points.iter().any(|point| !held(*point)) {
        return None;
    }
    merged
        .into_iter()
        .map(|(from, to)| Some((u32::try_from(from).ok()?, u32::try_from(to - from).ok()?)))
        .collect()
}

/// The fields of the machine past its builder `body` reaches, by offset, each with the variable it reads as: one of `given` where that names it, else a local of its own from `free` on; of the kind `declared` states of a field just as wide there.
fn slots(
    body: &[tree::Stmt],
    machine: Machine,
    declared: &[Field],
    given: &BTreeMap<u32, Var>,
    (free, floor): (u32, u32),
) -> Option<Vec<Slot>> {
    let mut slots: Vec<Slot> = Vec::new();
    let mut next = free;
    for (offset, bytes) in spans(body, machine, declared, floor)? {
        let var = match given.get(&offset) {
            Some(var) => *var,
            None => {
                let var = Var::Local(next);
                next = next.checked_add(1)?;
                var
            }
        };
        let stated = declared
            .iter()
            .find(|field| !field.is_static && field.offset == offset && field.bytes == bytes);
        slots.push(Slot {
            offset,
            bytes,
            kind: stated.map_or(Kind::Unknown, |field| field.kind.clone()),
            var,
            load: None,
            store: None,
            addressed: false,
            narrow: Narrow::No,
        });
    }
    // Every field given is one of the machine's.
    given
        .keys()
        .all(|at| slots.iter().any(|slot| slot.offset == *at))
        .then_some(slots)
}

/// Builds the copy, field by field.
struct Making<'a> {
    machine: Machine,
    slots: &'a mut [Slot],
    stand: Option<Var>,
    fits: bool,
    /// The first byte of the machine a field of the source may start at.
    floor: u32,
}

impl Making<'_> {
    fn slot(&mut self, at: u32, bytes: u32) -> Option<&mut Slot> {
        let found = self.slots.iter_mut().find(|slot| slot.holds(at, bytes));
        if found.is_none() {
            self.fits = false;
        }
        found
    }

    /// Records the one way a field is read or written whole; `false` where it is done two incompatible ways.
    fn whole(held: &mut Option<Whole>, how: Whole) -> bool {
        match *held {
            None => {
                *held = Some(how);
                true
            }
            Some(was) if Whole::same(was, how) => {
                if matches!(was, Whole::Bytes) && !matches!(how, Whole::Bytes) {
                    *held = Some(how);
                }
                true
            }
            Some(_) => false,
        }
    }

    /// The address of the variable of the field that holds byte `at`, and how far past its start `at` is.
    fn address(&mut self, at: u32) -> Option<(Expr, u32)> {
        let slot = self.slot(at, 1)?;
        slot.addressed = true;
        let var = slot.var;
        Some((Expr::AddrOf { var, cell: 0 }, at - slot.offset))
    }

    /// Writes the machine's address in `e` as the mark, and each read of a field through it as the field's variable.
    fn read(&mut self, e: &mut Expr) {
        e.walk_mut(&mut |node| {
            // A 64-bit reading of the address changes none of its bits; a source reading of it, as
            // `ref`, stays around what it is read as.
            let bare = match &*node {
                Expr::Cast {
                    to: Scalar::I64 | Scalar::U64,
                    e: inner,
                } => marked(inner).map(mark),
                _ => None,
            };
            if let Some(bare) = bare {
                *node = bare;
                return;
            }
            let rooted = match (self.machine, &*node) {
                (Machine::Param, Expr::Var(Var::Param(0))) => Some(0),
                (Machine::Local(local), Expr::AddrOf { var, cell }) if *var == local => {
                    cell.checked_mul(8)
                }
                _ => None,
            };
            if let Some(at) = rooted {
                *node = mark(at);
                return;
            }
            let read = match &*node {
                Expr::ByteOffset { addr, offset } => match (marked(addr), &**offset) {
                    (Some(at), Expr::Const(by)) => {
                        let by = u32::try_from(by.bits).ok();
                        Some(by.and_then(|by| at.checked_add(by)).map(mark))
                    }
                    _ => None,
                },
                Expr::Load { ty, addr, offset } => marked(addr).map(|at| {
                    let at = at.checked_add(*offset)?;
                    self.load(at, ty.bytes(), Whole::Load(*ty))
                }),
                Expr::LoadBytes {
                    addr,
                    offset,
                    bytes,
                } => marked(addr).map(|at| {
                    let at = at.checked_add(*offset)?;
                    self.load(at, *bytes, Whole::Bytes)
                }),
                _ => None,
            };
            match read {
                Some(Some(made)) => *node = made,
                Some(None) => self.fits = false,
                None => {}
            }
        });
    }

    /// A read of `bytes` bytes at byte `at` of the machine: the field's variable where it is the whole field, else a read through that variable's address.
    fn load(&mut self, at: u32, bytes: u32, how: Whole) -> Option<Expr> {
        let slot = self.slot(at, bytes)?;
        if at == slot.offset && bytes == slot.bytes {
            let var = Expr::Var(slot.var);
            match (slot.narrow, how) {
                (Narrow::No, _) if Making::whole(&mut slot.load, how) => return Some(var),
                (Narrow::Stored(read), Whole::Load(ty)) if Whole::same_load(ty, read) => {
                    return Some(var)
                }
                (Narrow::Read, Whole::Load(ty)) => {
                    return Some(Expr::Cast {
                        to: ty,
                        e: Box::new(var),
                    })
                }
                _ => {}
            }
        }
        let (addr, past) = self.address(at)?;
        Some(match how {
            Whole::Load(ty) => Expr::Load {
                ty,
                addr: Box::new(addr),
                offset: past,
            },
            _ => Expr::LoadBytes {
                addr: Box::new(addr),
                offset: past,
                bytes,
            },
        })
    }

    /// Writes what is left of the mark in `e`, an address of a field handed on, as the address of the field's variable.
    // ⚠ A walk reaches the mark inside an address past it before the address: those past the
    // machine's start go first, and only then the bare mark, the machine's own address.
    fn addresses(&mut self, e: &mut Expr) {
        for bare in [false, true] {
            e.walk_mut(&mut |node| {
                let Some(at) = marked(node) else {
                    return;
                };
                if !bare && matches!(node, Expr::Var(_)) {
                    return;
                }
                if at < self.floor {
                    self.fits = false;
                    return;
                }
                match self.address(at) {
                    Some((addr, by)) => *node = past(addr, by),
                    None => self.fits = false,
                }
            });
        }
    }

    /// Rewrites one simple statement the source wrote.
    fn shown(&mut self, stmt: &mut Stmt) {
        // The call that hands the builder the method's result reaches the machine by the builder's
        // address, as the compiler's code does; what it hands is the source's.
        if let Stmt::Eval(Expr::Call { args, .. }) = stmt {
            if args
                .first()
                .is_some_and(|first| into_machine(first, self.machine) == Some(BUILDER))
            {
                if let Some((first, rest)) = args.split_first_mut() {
                    if let Some(stand) = self.stand {
                        rename_in(first, Var::Param(0), stand);
                    }
                    for e in rest {
                        self.tested(e);
                    }
                }
                return;
            }
        }
        stmt.each_expr_mut(&mut |e| self.read(e));
        // A store of a whole field is the assignment of its variable; of part of one, a store through the variable's address.
        let written = match &*stmt {
            Stmt::Store {
                kind, addr, offset, ..
            } => marked(addr).map(|at| (at, *offset, kind.bytes(), Whole::Store(*kind))),
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                ..
            } => marked(addr).map(|at| (at, *offset, *bytes, Whole::Bytes)),
            _ => None,
        };
        if let Some((at, offset, bytes, how)) = written {
            let Some(at) = at.checked_add(offset) else {
                self.fits = false;
                return;
            };
            let whole = match self.slot(at, bytes) {
                Some(slot) => {
                    let fills = at == slot.offset && bytes == slot.bytes;
                    let cut = match (slot.narrow, how) {
                        (Narrow::No, _) => Some(None),
                        (Narrow::Stored(read), Whole::Store(_)) => Some(Some(read)),
                        (Narrow::Read, Whole::Store(_)) => Some(None),
                        _ => None,
                    };
                    match (fills, cut) {
                        (true, Some(cut)) if Making::whole(&mut slot.store, how) => {
                            Some((slot.var, cut))
                        }
                        _ => None,
                    }
                }
                None => return,
            };
            match (whole, &mut *stmt) {
                (
                    Some((target, cut)),
                    Stmt::Store { value, .. } | Stmt::StoreBytes { value, .. },
                ) => {
                    let mut value = std::mem::replace(value, Expr::GuidEmpty);
                    self.addresses(&mut value);
                    let value = match cut {
                        Some(read) if !fits_as(&value, read) => Expr::Cast {
                            to: read,
                            e: Box::new(value),
                        },
                        _ => value,
                    };
                    *stmt = Stmt::Assign { target, value };
                    return;
                }
                _ => match self.address(at) {
                    Some((place, by)) => {
                        if let Stmt::Store { addr, offset, .. }
                        | Stmt::StoreBytes { addr, offset, .. } = &mut *stmt
                        {
                            *addr = place;
                            *offset = by;
                        }
                    }
                    None => self.fits = false,
                },
            }
        }
        // A step of the whole int a variable holds is that variable's assignment.
        if let Stmt::StepI32 { addr, offset, down } = &*stmt {
            let at = marked(addr).and_then(|at| at.checked_add(*offset));
            if let Some(assigned) = at.and_then(|at| self.stepped(at, *down)) {
                *stmt = assigned;
                return;
            }
        }
        // A step of an int and a store of floats reach their place by its address and an offset.
        let stepped = match &*stmt {
            Stmt::StepI32 { addr, offset, .. } | Stmt::StoreF32Slots { addr, offset, .. } => {
                marked(addr).map(|at| at.checked_add(*offset))
            }
            _ => None,
        };
        if let Some(at) = stepped {
            match at.and_then(|at| self.address(at)) {
                Some((place, by)) => {
                    if let Stmt::StepI32 { addr, offset, .. }
                    | Stmt::StoreF32Slots { addr, offset, .. } = &mut *stmt
                    {
                        *addr = place;
                        *offset = by;
                    }
                }
                None => self.fits = false,
            }
        }
        stmt.each_expr_mut(&mut |e| self.addresses(e));
    }

    /// The assignment a step of the int at byte `at` is, where the variable of the field there holds that int and is stored whole as one.
    fn stepped(&mut self, at: u32, down: bool) -> Option<Stmt> {
        let slot = self
            .slots
            .iter_mut()
            .find(|slot| slot.offset == at && slot.bytes == 4)?;
        let (Narrow::Stored(read @ (Scalar::I32 | Scalar::U32)), Some(Whole::Load(loaded))) =
            (slot.narrow, slot.load)
        else {
            return None;
        };
        if loaded != read || !Making::whole(&mut slot.store, Whole::Store(StoreKind::I32)) {
            return None;
        }
        let kind = match read {
            Scalar::I32 => Kind::I32,
            _ => Kind::U32,
        };
        let one = Expr::Const(Const {
            bits: 1,
            kind: kind.clone(),
        });
        let op = match down {
            true => crate::ir::BinOp::Sub,
            false => crate::ir::BinOp::Add,
        };
        Some(Stmt::Assign {
            target: slot.var,
            value: Expr::Binary {
                op,
                at: kind,
                l: Box::new(Expr::Var(slot.var)),
                r: Box::new(one),
            },
        })
    }

    /// A test the source wrote.
    fn tested(&mut self, e: &mut Expr) {
        self.read(e);
        self.addresses(e);
    }

    /// A statement only the compiler wrote: in a step, the parameter that holds the machine is renamed, as the copy's parameters are the fields given.
    fn unshown(&mut self, stmt: &mut Stmt) {
        if let Some(stand) = self.stand {
            rename(stmt, Var::Param(0), stand);
        }
    }

    fn unshown_test(&mut self, e: &mut Expr) {
        if let Some(stand) = self.stand {
            rename_in(e, Var::Param(0), stand);
        }
    }
}

/// Writes `to` for each mention of `from` in `stmt`, its target included.
fn rename(stmt: &mut Stmt, from: Var, to: Var) {
    match stmt {
        Stmt::Assign { target, .. } if *target == from => *target = to,
        Stmt::AssignMany { targets, .. } => {
            for target in targets.iter_mut().filter(|target| **target == from) {
                *target = to;
            }
        }
        _ => {}
    }
    stmt.each_expr_mut(&mut |e| rename_in(e, from, to));
}

fn rename_in(e: &mut Expr, from: Var, to: Var) {
    e.walk_mut(&mut |node| match node {
        Expr::Var(var) | Expr::AddrOf { var, .. } if *var == from => *var = to,
        _ => {}
    });
}

/// The highest local `body` or `head` names, and one past it.
fn free_local(head: &Head, body: &[tree::Stmt]) -> Option<u32> {
    let mut free = head.locals;
    let mut note = |var: &Var| {
        if let Var::Local(n) = var {
            free = free.max(n.saturating_add(1));
        }
    };
    head.vars.keys().for_each(&mut note);
    tree::each_simple(body, &mut |stmt| stmt.targets().iter().for_each(&mut note));
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                note(var);
            }
        });
    });
    (free < u32::MAX - 1024).then_some(free)
}

/// How often `body` mentions `var`, visible or not, and whether anything assigns it.
fn mentions(body: &[tree::Stmt], var: Var) -> (usize, bool) {
    let mut seen = 0usize;
    let mut set = false;
    tree::each_simple(body, &mut |stmt| set |= stmt.targets().contains(&var));
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(v) | Expr::AddrOf { var: v, .. } = e {
                seen += usize::from(*v == var);
            }
        });
    });
    (seen, set)
}

/// A copy of `f` in which no code the source wrote reaches the machine but through its fields' variables, each field of `fields` one; `None` where some does.
// `given`: the fields a kick-off's own parameter is copied into, by offset, each read as that
// parameter, the statement of the body, by place, that copies it, and how many bytes it copies.
// `params`: for a step written as its method, the fields its kick-off copies parameters into, in
// the parameters' order: the copy takes them as its parameters, and its hidden code reaches the
// machine by a local of its own. `widths`: how many bytes each call copies into each field.
pub(super) fn hoisted(
    f: &tree::Function,
    machine: Machine,
    fields: &[Field],
    given: &[(u32, Var, usize, u32)],
    params: &[u32],
    widths: &BTreeMap<u32, u32>,
    filling: Filled<'_>,
) -> Option<Hoisted> {
    let params: Vec<Option<u32>> = params.iter().copied().map(Some).collect();
    hoisted_from(f, machine, fields, given, &params, widths, FIELDS, filling)
}

/// What says a call fills a variable whose address it is handed: the project's proof, and under `filled-locals` the compiler's way with a variable no statement assigns first.
#[derive(Clone, Copy)]
pub(super) struct Filled<'a> {
    pub project: &'a Project,
    pub likely: bool,
}

impl<'a> Filled<'a> {
    pub(super) fn of(cx: &Context<'a>) -> Filled<'a> {
        Filled {
            project: cx.project,
            likely: cx.options.on(Pass::FilledLocals),
        }
    }

    /// The project's proof alone.
    #[cfg(test)]
    pub(super) fn proved(project: &'a Project) -> Filled<'a> {
        Filled {
            project,
            likely: false,
        }
    }
}

/// A step written with the fields of its machine from `floor` on as variables, parameter `k` the field `params[k]` names where it names one: an enumerator's `MoveNext` as its iterator method.
pub(super) fn hoisted_at(
    f: &tree::Function,
    machine: Machine,
    fields: &[Field],
    params: &[Option<u32>],
    widths: &BTreeMap<u32, u32>,
    floor: u32,
    filling: Filled<'_>,
) -> Option<Hoisted> {
    hoisted_from(f, machine, fields, &[], params, widths, floor, filling)
}

#[allow(clippy::too_many_arguments)]
fn hoisted_from(
    f: &tree::Function,
    machine: Machine,
    fields: &[Field],
    given: &[(u32, Var, usize, u32)],
    params: &[Option<u32>],
    widths: &BTreeMap<u32, u32>,
    floor: u32,
    filling: Filled<'_>,
) -> Option<Hoisted> {
    if f.head.incomplete.is_some() || (machine == Machine::Param && !given.is_empty()) {
        return None;
    }
    let free = free_local(&f.head, &f.body)?;
    // ⚠ A parameter read in the place of its field is read nowhere else, and never set: one that
    // is leaves its field a variable of its own, given the parameter where the copy stands.
    let mut given: Vec<(u32, Var, usize, u32)> = given
        .iter()
        .copied()
        .filter(|(_, var, _, _)| mentions(&f.body, *var) == (1, false))
        .collect();
    // A field the program states keeps the kind it states: it goes first, ahead of a width alone.
    // A field a call copies a value into is as wide as what it copies, whatever reaches it here.
    let copied: Vec<Field> = (fields.iter().cloned())
        .chain(widths.iter().map(|(offset, bytes)| Field {
            offset: *offset,
            bytes: *bytes,
            kind: Kind::Unknown,
            is_static: false,
        }))
        .collect();
    let named = |given: &[(u32, Var, usize, u32)]| -> Option<BTreeMap<u32, Var>> {
        let mut named: BTreeMap<u32, Var> =
            given.iter().map(|(at, var, _, _)| (*at, *var)).collect();
        for (k, at) in params.iter().enumerate() {
            if let Some(at) = at {
                named.insert(*at, Var::Param(u32::try_from(k).ok()?));
            }
        }
        Some(named)
    };
    let mut slots = slots(&f.body, machine, &copied, &named(&given)?, (free, floor))?;
    // ⚠ A field is a parameter's only where what is copied into it fills it: the bytes past what a
    // copy puts there hold what the machine held before.
    let filled = |slots: &[Slot], at: u32, bytes: u32| {
        slots
            .iter()
            .any(|slot| slot.offset == at && slot.bytes == bytes)
    };
    let before = given.len();
    given.retain(|(at, _, _, bytes)| filled(&slots, *at, *bytes));
    if given.len() < before {
        slots = self::slots(&f.body, machine, &copied, &named(&given)?, (free, floor))?;
    }
    for at in params.iter().flatten() {
        if !widths
            .get(at)
            .is_some_and(|bytes| filled(&slots, *at, *bytes))
        {
            return None;
        }
    }
    let handed: BTreeSet<Var> = (given.iter().map(|(_, var, _, _)| *var))
        .chain(
            (params.iter().enumerate())
                .filter_map(|(k, at)| at.and_then(|_| Some(Var::Param(u32::try_from(k).ok()?)))),
        )
        .collect();
    let reads = wholly_read(&f.body, machine);
    for slot in slots.iter_mut() {
        slot.narrow = match slot.bytes {
            8.. => Narrow::No,
            _ if handed.contains(&slot.var) => Narrow::Read,
            1 | 2 | 4 => Narrow::Stored(stored_read(slot, &reads)),
            _ => Narrow::Odd,
        };
        if let Narrow::Stored(read) = slot.narrow {
            slot.load = Some(Whole::Load(read));
        }
    }
    let made = written_copy(f, machine, &mut slots, (free, floor), &given)?;
    // ⚠ A field read whole as its variable and reached by the variable's address as well holds,
    // past its bytes, what a store through the address leaves: such a variable is read as a field.
    let mixed: Vec<usize> = (slots.iter().enumerate())
        .filter(|(_, slot)| matches!(slot.narrow, Narrow::Stored(_)) && slot.addressed)
        .map(|(k, _)| k)
        .collect();
    let (whole, stand) = match mixed.is_empty() {
        true => made,
        false => {
            for k in mixed {
                if let Some(slot) = slots.get_mut(k) {
                    slot.narrow = Narrow::Read;
                }
            }
            for slot in slots.iter_mut() {
                slot.load = match slot.narrow {
                    Narrow::Stored(read) => Some(Whole::Load(read)),
                    _ => None,
                };
                slot.store = None;
                slot.addressed = false;
            }
            written_copy(f, machine, &mut slots, (free, floor), &given)?
        }
    };
    let head = f.head.clone();
    let mut copy_head = head.clone();
    if machine == Machine::Param {
        copy_head.params = u32::try_from(params.len()).ok()?;
        copy_head
            .vars
            .retain(|var, _| !matches!(var, Var::Param(_)));
        if let Some(stand) = stand {
            copy_head.vars.insert(stand, VarInfo::new(Width::Cell));
        }
    }
    for slot in &slots {
        // A field of no stated kind that each store keeps as one integer holds that integer.
        let kind = match (&slot.kind, slot.narrow) {
            (Kind::Unknown, Narrow::Stored(read)) if read.kind().is_integer() => read.kind(),
            (kind, _) => kind.clone(),
        };
        let info = VarInfo {
            width: match slot.bytes > 8 {
                true => Width::Cells,
                false => Width::Cell,
            },
            kind,
            name: None,
            single: slot.bytes <= 8 && !slot.addressed,
        };
        // A kick-off's own parameter keeps what it was declared as.
        if !given.iter().any(|(at, _, _, _)| *at == slot.offset) {
            copy_head.vars.insert(slot.var, info);
        }
    }
    let mut whole = whole;
    whole.head = copy_head;
    refine_hoisted_kinds(
        &mut whole.body,
        &mut whole.head,
        &slots,
        &given,
        machine,
        filling.project,
    );
    let own: BTreeSet<Var> = (slots.iter().map(|slot| slot.var))
        .filter(|var| !handed.contains(var))
        .collect();
    let unset = (super::assigned::unset(
        &whole.body,
        &own,
        &whole.head,
        filling.project,
        filling.likely,
    )
    .into_iter())
    .filter_map(|var| slots.iter().find(|slot| slot.var == var))
    .map(|slot| slot.offset)
    .collect();
    Some(Hoisted {
        whole,
        machine,
        slots,
        stand,
        unshown: given.iter().map(|(_, _, at, _)| *at).collect(),
        head,
        unset,
        zeroed: Vec::new(),
    })
}

/// Bitmask of `VmType::flags` / `TypeFacts::flags` marking a value type held in place.
const VALUE_FLAGS: u32 = 0x1C;
/// Canonical managed root object name.
const SYSTEM_OBJECT: &str = "System.Object";
/// Maximum propagation rounds across chains of hoisted locals.
const REFINE_ROUNDS: usize = 8;

fn is_managed_ref(kind: &Kind) -> bool {
    matches!(kind, Kind::Object(_) | Kind::Array(_) | Kind::String)
}

/// A reference to script object type `key`, where the project proves it is no value type.
fn object_of(project: &Project, key: TypeKey) -> Option<Kind> {
    let facts = project
        .types
        .get(&key)
        .filter(|_| key.builtin().is_none())?;
    (!facts.is_value()).then(|| Kind::Object(key.to_string()))
}

/// The managed reference kind of `this` (`Var::Param(0)`) for an instance method of a reference class.
fn receiver_object(head: &Head, machine: Machine, project: &Project) -> Option<Kind> {
    if machine == Machine::Param || head.params == 0 {
        return None;
    }
    let own = FunctionKey::new(head.program, head.at);
    let member = project.members.get(&own)?;
    if member.is_static {
        return None;
    }
    object_of(project, member.owner)
}

/// Strips 64-bit identity casts and expression sugar around a variable.
fn unwrapped_var(mut e: &Expr) -> Option<Var> {
    loop {
        match e {
            Expr::Var(var) => return Some(*var),
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            }
            | Expr::Sugar { e: inner, .. } => e = inner,
            _ => return None,
        }
    }
}

/// One visible item visited by [`each_shown`].
enum Shown<'a> {
    Stmt(&'a Stmt, Option<TypeKey>),
    Expr(&'a Expr),
}

/// Walks every visible simple statement and expression in `body` (skipping `Sugar::Hidden` and `Await`/`Yield` suspend & resume blocks).
fn each_shown<'a>(body: &'a [tree::Stmt], f: &mut impl FnMut(Shown<'a>)) {
    let mut work: Vec<&'a [tree::Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                tree::Stmt::Simple(s) => f(Shown::Stmt(s, None)),
                tree::Stmt::If { cond, then, els } => {
                    f(Shown::Expr(cond));
                    work.push(els);
                    work.push(then);
                }
                tree::Stmt::While { cond, body } | tree::Stmt::DoWhile { body, cond } => {
                    f(Shown::Expr(cond));
                    work.push(body);
                }
                tree::Stmt::For {
                    init,
                    cond,
                    step,
                    body,
                } => {
                    if let Some(s) = init.as_deref() {
                        f(Shown::Stmt(s, None));
                    }
                    if let Some(cond) = cond {
                        f(Shown::Expr(cond));
                    }
                    if let Some(s) = step.as_deref() {
                        f(Shown::Stmt(s, None));
                    }
                    work.push(body);
                }
                tree::Stmt::Switch { value, cases } => {
                    f(Shown::Expr(value));
                    for case in cases {
                        work.push(&case.body);
                    }
                }
                tree::Stmt::Return(Some(e)) => f(Shown::Expr(e)),
                tree::Stmt::Return(None)
                | tree::Stmt::Break
                | tree::Stmt::Continue
                | tree::Stmt::Goto(_)
                | tree::Stmt::Label(_)
                | tree::Stmt::Unreachable => {}
                tree::Stmt::Sugar(sugar) => {
                    if !matches!(**sugar, Sugar::Hidden(_)) {
                        let parts = sugar.parts();
                        let field_owner = match &**sugar {
                            Sugar::Group {
                                kind: tree::Group::Field { owner },
                                ..
                            } => Some(*owner),
                            _ => None,
                        };
                        for s in parts.simples {
                            f(Shown::Stmt(s, field_owner));
                        }
                        for e in parts.exprs {
                            f(Shown::Expr(e));
                        }
                        if !matches!(**sugar, Sugar::Await { .. } | Sugar::Yield { .. }) {
                            work.extend(parts.bodies);
                        }
                    }
                }
            }
        }
    }
}

/// Whether `addr` is rooted at `Expr::AddrOf { var, .. }` (directly or through constant byte offsets / 64-bit casts / sugar).
fn addr_of_var(mut e: &Expr, target: Var) -> bool {
    loop {
        match e {
            Expr::AddrOf { var, .. } => return *var == target,
            Expr::ByteOffset { addr, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: addr,
            }
            | Expr::Sugar { e: addr, .. } => e = addr,
            _ => return false,
        }
    }
}

/// Whether visible code in `body` mutates `var` through its address (`Store`/`StoreBytes`/`ZeroBytes`/`StepI32`/`StoreF32Slots`).
fn mutated_via_addr(body: &[tree::Stmt], var: Var) -> bool {
    let mut mutated = false;
    each_shown(body, &mut |item| {
        if let Shown::Stmt(
            Stmt::Store { addr, .. }
            | Stmt::StoreBytes { addr, .. }
            | Stmt::ZeroBytes { addr, .. }
            | Stmt::StepI32 { addr, .. }
            | Stmt::StoreF32Slots { addr, .. },
            _,
        ) = item
        {
            mutated |= addr_of_var(addr, var);
        }
    });
    mutated
}

/// Whether an expression performs raw pointer arithmetic or an unsugared load through `var`.
fn expr_has_raw_ptr_op(top: &Expr, var: Var) -> bool {
    let mut open: Vec<(&Expr, bool)> = vec![(top, false)];
    while let Some((e, in_field)) = open.pop() {
        match e {
            Expr::Sugar {
                kind: ExprSugar::Field { .. },
                e: inner,
            } => open.push((inner, true)),
            Expr::Sugar { e: inner, .. } => open.push((inner, in_field)),
            Expr::ByteOffset { addr, offset } => {
                if unwrapped_var(addr) == Some(var) {
                    return true;
                }
                open.push((addr, false));
                open.push((offset, false));
            }
            Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => {
                if !in_field && unwrapped_var(addr) == Some(var) {
                    return true;
                }
                open.push((addr, false));
            }
            Expr::Call { callee, args, .. } => {
                if matches!(callee, Callee::Intrinsic { name, .. } if name == "byte_offset")
                    && args.first().and_then(unwrapped_var) == Some(var)
                {
                    return true;
                }
                for arg in args {
                    open.push((arg, false));
                }
            }
            Expr::Cell { base: inner, .. }
            | Expr::Cast { e: inner, .. }
            | Expr::Truth(inner)
            | Expr::Unary { e: inner, .. }
            | Expr::ExtractBytes { value: inner, .. }
            | Expr::NewArray { len: inner, .. }
            | Expr::VirtualFunctionRef {
                receiver: inner, ..
            } => open.push((inner, false)),
            Expr::Binary { l, r, .. } => {
                open.push((l, false));
                open.push((r, false));
            }
            Expr::Select { cond, then, els } => {
                open.push((cond, false));
                open.push((then, false));
                open.push((els, false));
            }
            Expr::Cells(items) => {
                for item in items {
                    open.push((item, false));
                }
            }
            Expr::Vector3(items) => {
                for item in items.iter() {
                    open.push((item, false));
                }
            }
            Expr::Const(_)
            | Expr::Var(_)
            | Expr::GuidEmpty
            | Expr::AddrOf { .. }
            | Expr::ZeroSlots(_)
            | Expr::NewObject(_)
            | Expr::FunctionRef { .. }
            | Expr::BuiltinFunctionRef { .. }
            | Expr::StringConstant { .. }
            | Expr::BuiltinGlobal(_) => {}
        }
    }
    false
}

/// Whether visible code in `body` uses `var` for raw pointer arithmetic or unsugared pointer loads/stores.
fn has_raw_ptr_op(body: &[tree::Stmt], var: Var) -> bool {
    let mut raw = false;
    each_shown(body, &mut |item| {
        if raw {
            return;
        }
        match item {
            Shown::Stmt(stmt, field_owner) => {
                if field_owner.is_none() {
                    if let Stmt::Store { addr, .. }
                    | Stmt::StoreBytes { addr, .. }
                    | Stmt::ZeroBytes { addr, .. }
                    | Stmt::StepI32 { addr, .. }
                    | Stmt::StoreF32Slots { addr, .. } = stmt
                    {
                        if unwrapped_var(addr) == Some(var) {
                            raw = true;
                            return;
                        }
                    }
                }
                stmt.each_expr(&mut |e| raw |= expr_has_raw_ptr_op(e, var));
            }
            Shown::Expr(e) => raw |= expr_has_raw_ptr_op(e, var),
        }
    });
    raw
}

/// Classification of an expression assigned to a hoisted 8-byte local.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RhsKind {
    /// Null literal (`Const { bits: 0, .. }`) or self-assignment: compatible with any managed reference.
    Null,
    /// Proved managed reference (`Kind::Object(_)`, `Kind::Array(_)`, or `Kind::String`).
    Managed(Kind),
    /// Untyped 64-bit cell (`Kind::Unknown` var, untyped call, untyped 8-byte load): boxes to `object`.
    Cell,
    /// A `Kind::Pointer`-typed variable/value (may resolve in a later round if another hoisted local).
    Pointer,
    /// Non-managed value (scalar, struct/aggregate, non-zero constant, or raw address `AddrOf`/`ByteOffset`).
    Conflict,
}

/// Common managed supertype of two managed reference kinds.
fn join_managed(a: &Kind, b: &Kind, project: &Project) -> Kind {
    if a == b {
        return a.clone();
    }
    if let (Kind::Object(na), Kind::Object(nb)) = (a, b) {
        if let (Some(ka), Some(kb)) = (TypeKey::of_name(na), TypeKey::of_name(nb)) {
            if project.is_a(ka, kb) {
                return b.clone();
            }
            if project.is_a(kb, ka) {
                return a.clone();
            }
        }
    }
    Kind::Object(SYSTEM_OBJECT.to_owned())
}

/// Most specific common class of two object use-site requirements; `None` if unrelated.
fn meet_object(a: &Kind, b: &Kind, project: &Project) -> Option<Kind> {
    if a == b {
        return Some(a.clone());
    }
    let (Kind::Object(na), Kind::Object(nb)) = (a, b) else {
        return None;
    };
    let (ka, kb) = (TypeKey::of_name(na)?, TypeKey::of_name(nb)?);
    if project.is_a(ka, kb) {
        Some(a.clone())
    } else if project.is_a(kb, ka) {
        Some(b.clone())
    } else {
        None
    }
}

fn join_rhs(a: RhsKind, b: RhsKind, project: &Project) -> RhsKind {
    match (a, b) {
        (RhsKind::Null, x) | (x, RhsKind::Null) => x,
        (RhsKind::Conflict, _) | (_, RhsKind::Conflict) => RhsKind::Conflict,
        (RhsKind::Pointer, _) | (_, RhsKind::Pointer) => RhsKind::Pointer,
        (RhsKind::Cell, _) | (_, RhsKind::Cell) => RhsKind::Cell,
        (RhsKind::Managed(ka), RhsKind::Managed(kb)) => {
            RhsKind::Managed(join_managed(&ka, &kb, project))
        }
    }
}

fn classify_stated(kind: &Kind) -> RhsKind {
    if is_managed_ref(kind) {
        RhsKind::Managed(kind.clone())
    } else if *kind == Kind::Pointer {
        RhsKind::Pointer
    } else if *kind == Kind::Unknown {
        RhsKind::Cell
    } else {
        RhsKind::Conflict
    }
}

/// Classifies an assignment RHS expression `e` for `target`.
#[allow(clippy::too_many_arguments)]
fn classify_rhs(
    e: &Expr,
    target: Var,
    head: &Head,
    machine: Machine,
    param_objects: &BTreeMap<Var, Kind>,
    project: &Project,
    depth: u32,
) -> RhsKind {
    if depth > 16 {
        return RhsKind::Cell;
    }
    match e {
        Expr::Cast {
            to: Scalar::I64 | Scalar::U64,
            e: inner,
        } => classify_rhs(
            inner,
            target,
            head,
            machine,
            param_objects,
            project,
            depth + 1,
        ),
        Expr::Cast { .. } => RhsKind::Conflict,
        Expr::Sugar { kind, e: inner } => match kind {
            ExprSugar::Field { owner } => {
                let offset = match &**inner {
                    Expr::Load {
                        ty: Scalar::U64,
                        offset,
                        ..
                    }
                    | Expr::LoadBytes {
                        offset, bytes: 8, ..
                    } => Some(*offset),
                    _ => None,
                };
                if let Some(field) = offset
                    .and_then(|off| project.field(*owner, off))
                    .filter(|field| field.bytes == 8)
                {
                    return classify_stated(&field.kind);
                }
                classify_rhs(
                    inner,
                    target,
                    head,
                    machine,
                    param_objects,
                    project,
                    depth + 1,
                )
            }
            ExprSugar::NullConditional => match &**inner {
                Expr::Select { then, .. } => classify_rhs(
                    then,
                    target,
                    head,
                    machine,
                    param_objects,
                    project,
                    depth + 1,
                ),
                _ => classify_rhs(
                    inner,
                    target,
                    head,
                    machine,
                    param_objects,
                    project,
                    depth + 1,
                ),
            },
            ExprSugar::Coalesce => match &**inner {
                Expr::Select { then, els, .. } => {
                    let a = classify_rhs(
                        then,
                        target,
                        head,
                        machine,
                        param_objects,
                        project,
                        depth + 1,
                    );
                    let b = classify_rhs(
                        els,
                        target,
                        head,
                        machine,
                        param_objects,
                        project,
                        depth + 1,
                    );
                    join_rhs(a, b, project)
                }
                _ => classify_rhs(
                    inner,
                    target,
                    head,
                    machine,
                    param_objects,
                    project,
                    depth + 1,
                ),
            },
            _ => classify_rhs(
                inner,
                target,
                head,
                machine,
                param_objects,
                project,
                depth + 1,
            ),
        },
        Expr::Const(c) => {
            if c.bits == 0 && !c.kind.is_float() && c.kind != Kind::Bool {
                RhsKind::Null
            } else {
                RhsKind::Conflict
            }
        }
        Expr::Var(var) => {
            if *var == target {
                return RhsKind::Null;
            }
            if let Some(info) = head.vars.get(var) {
                if is_managed_ref(&info.kind) {
                    return RhsKind::Managed(info.kind.clone());
                }
                if *var == Var::Param(0) {
                    if let Some(recv) = receiver_object(head, machine, project) {
                        return RhsKind::Managed(recv);
                    }
                }
                if let Some(kind) = param_objects.get(var) {
                    return RhsKind::Managed(kind.clone());
                }
                return classify_stated(&info.kind);
            }
            if *var == Var::Param(0) {
                if let Some(recv) = receiver_object(head, machine, project) {
                    return RhsKind::Managed(recv);
                }
            }
            if let Some(kind) = param_objects.get(var) {
                return RhsKind::Managed(kind.clone());
            }
            if let Var::Global {
                program,
                offset,
                statics,
            } = *var
            {
                let stated = project
                    .programs
                    .get(&program)
                    .and_then(|info| match statics {
                        true => info.statics.get(&offset),
                        false => info.globals.get(&offset),
                    });
                let seen = project
                    .cell(program, offset, statics)
                    .filter(|cell| cell.bytes == 8)
                    .map(|cell| &cell.kind);
                if let Some(kind) = stated.or(seen) {
                    return classify_stated(kind);
                }
            }
            RhsKind::Cell
        }
        Expr::NewObject(ty) => RhsKind::Managed(Kind::Object(ty.name.clone())),
        Expr::NewArray { ty, .. } => {
            let element = match ty.flags & VALUE_FLAGS != 0 {
                true => Kind::Value {
                    ty: ty.name.clone(),
                    cells: ty.byte_size.div_ceil(8).max(1),
                },
                false => Kind::Object(ty.name.clone()),
            };
            RhsKind::Managed(Kind::Array(Box::new(element)))
        }
        Expr::StringConstant { .. } => RhsKind::Managed(Kind::String),
        Expr::Select { then, els, .. } => {
            let a = classify_rhs(
                then,
                target,
                head,
                machine,
                param_objects,
                project,
                depth + 1,
            );
            let b = classify_rhs(
                els,
                target,
                head,
                machine,
                param_objects,
                project,
                depth + 1,
            );
            join_rhs(a, b, project)
        }
        Expr::Load {
            ty: Scalar::U64,
            addr,
            offset,
        }
        | Expr::LoadBytes {
            addr,
            offset,
            bytes: 8,
        } => {
            if let RhsKind::Managed(Kind::Object(owner_name)) = classify_rhs(
                addr,
                target,
                head,
                machine,
                param_objects,
                project,
                depth + 1,
            ) {
                if let Some(field) = TypeKey::of_name(&owner_name)
                    .and_then(|owner| project.field(owner, *offset))
                    .filter(|field| field.bytes == 8)
                {
                    return classify_stated(&field.kind);
                }
            }
            RhsKind::Cell
        }
        Expr::Load { .. } | Expr::LoadBytes { .. } => RhsKind::Conflict,
        Expr::Call {
            callee,
            args,
            returns,
        } => {
            if let Callee::Intrinsic { name, ty, .. } = callee {
                if name == "array_get_u64" && args.len() == 2 {
                    if let RhsKind::Managed(Kind::Array(elem)) = classify_rhs(
                        &args[0],
                        target,
                        head,
                        machine,
                        param_objects,
                        project,
                        depth + 1,
                    ) {
                        if is_managed_ref(&elem) {
                            return RhsKind::Managed(*elem);
                        }
                    }
                }
                if matches!(name.as_str(), "box" | "box_at") {
                    return RhsKind::Managed(Kind::Object(SYSTEM_OBJECT.to_owned()));
                }
                if matches!(name.as_str(), "array_element_address" | "byte_offset") {
                    return RhsKind::Conflict;
                }
                if let Some(inner) = ["try_cast<", "cast<"]
                    .iter()
                    .find_map(|stem| name.strip_prefix(stem))
                    .and_then(|rest| rest.strip_suffix('>'))
                {
                    if let Some(kind) = TypeKey::of_name(inner).and_then(|k| object_of(project, k))
                    {
                        return RhsKind::Managed(kind);
                    }
                }
                if matches!(name.as_str(), "cast" | "try_cast") {
                    if let Some(vm_ty) = ty {
                        if vm_ty.flags & VALUE_FLAGS == 0 {
                            return RhsKind::Managed(Kind::Object(vm_ty.name.clone()));
                        }
                    }
                }
            }
            if returns.is_none_or(|r| r == 1) {
                let result = match callee {
                    Callee::Local { at, .. } => project
                        .signatures
                        .get(&FunctionKey::new(head.program, *at))
                        .filter(|sig| sig.returns == 1)
                        .map(|sig| &sig.result),
                    Callee::Import { program, at, .. } => project
                        .signatures
                        .get(&FunctionKey::new(*program, *at))
                        .filter(|sig| sig.returns == 1)
                        .map(|sig| &sig.result),
                    Callee::Virtual { ty, slot, .. } => TypeKey::of_name(ty).and_then(|key| {
                        project.slot_result(key, *slot).or_else(|| {
                            let func = project.slot(key, *slot)?;
                            project
                                .signatures
                                .get(&func)
                                .filter(|sig| sig.returns == 1)
                                .map(|sig| &sig.result)
                        })
                    }),
                    _ => None,
                };
                if let Some(result) = result {
                    return classify_stated(result);
                }
            }
            RhsKind::Cell
        }
        Expr::AddrOf { .. }
        | Expr::ByteOffset { .. }
        | Expr::Truth(_)
        | Expr::Unary { .. }
        | Expr::Binary { .. }
        | Expr::Vector3(_)
        | Expr::GuidEmpty
        | Expr::ZeroSlots(_)
        | Expr::Cells(_) => RhsKind::Conflict,
        Expr::Cell { .. }
        | Expr::ExtractBytes { .. }
        | Expr::FunctionRef { .. }
        | Expr::BuiltinFunctionRef { .. }
        | Expr::VirtualFunctionRef { .. }
        | Expr::BuiltinGlobal(_) => RhsKind::Cell,
    }
}

/// Concrete managed object class proved by visible field accesses or virtual/instance calls on `var`.
fn use_site_object(body: &[tree::Stmt], var: Var, head: &Head, project: &Project) -> Option<Kind> {
    let mut found: Option<Kind> = None;
    let mut conflict = false;
    let mut note = |kind: Kind| {
        if conflict {
            return;
        }
        match &found {
            None => found = Some(kind),
            Some(prev) => match meet_object(prev, &kind, project) {
                Some(narrower) => found = Some(narrower),
                None => conflict = true,
            },
        }
    };
    let scan_expr = |top: &Expr, note: &mut dyn FnMut(Kind)| {
        top.walk(&mut |e| match e {
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } => {
                let through = matches!(
                    &**inner,
                    Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. }
                        if unwrapped_var(addr) == Some(var)
                );
                if through {
                    if let Some(kind) = object_of(project, *owner) {
                        note(kind);
                    }
                }
            }
            Expr::Call { callee, args, .. }
                if args.first().and_then(unwrapped_var) == Some(var) =>
            {
                let kind = match callee {
                    Callee::Virtual { ty, .. } => {
                        TypeKey::of_name(ty).and_then(|k| object_of(project, k))
                    }
                    Callee::Local { at, .. } => project
                        .members
                        .get(&FunctionKey::new(head.program, *at))
                        .filter(|m| !m.is_static)
                        .and_then(|m| object_of(project, m.owner)),
                    Callee::Import { program, at, .. } => project
                        .members
                        .get(&FunctionKey::new(*program, *at))
                        .filter(|m| !m.is_static)
                        .and_then(|m| object_of(project, m.owner)),
                    _ => None,
                };
                if let Some(kind) = kind {
                    note(kind);
                }
            }
            _ => {}
        });
    };
    each_shown(body, &mut |item| match item {
        Shown::Stmt(stmt, field_owner) => {
            if let Some(owner) = field_owner {
                let through = matches!(
                    stmt,
                    Stmt::Store { addr, .. } | Stmt::StoreBytes { addr, .. }
                        if unwrapped_var(addr) == Some(var)
                );
                if through {
                    if let Some(kind) = object_of(project, owner) {
                        note(kind);
                    }
                }
            }
            stmt.each_expr(&mut |e| scan_expr(e, &mut note));
        }
        Shown::Expr(e) => scan_expr(e, &mut note),
    });
    (!conflict).then_some(found).flatten()
}

/// Promotes hoisted 8-byte locals whose state-machine field stayed `Kind::Pointer` or `Kind::Unknown`
/// to the concrete managed reference type proved by their assignments (such as `this`, managed locals,
/// `NewObject`, `NewArray`, `StringConstant`, or typed calls/fields) or managed use sites.
fn refine_hoisted_kinds(
    body: &mut Vec<tree::Stmt>,
    head: &mut Head,
    slots: &[Slot],
    given: &[(u32, Var, usize, u32)],
    machine: Machine,
    project: &Project,
) {
    // Candidate hoisted 8-byte locals that started as `Kind::Pointer` or `Kind::Unknown`.
    let candidates: Vec<(Var, bool)> = slots
        .iter()
        .filter(|slot| {
            slot.bytes == 8
                && matches!(slot.var, Var::Local(_))
                && !given.iter().any(|(at, _, _, _)| *at == slot.offset)
        })
        .filter_map(|slot| {
            let kind = &head.vars.get(&slot.var)?.kind;
            match kind {
                Kind::Pointer if !mutated_via_addr(body, slot.var) => Some((slot.var, true)),
                Kind::Unknown if !slot.addressed => Some((slot.var, false)),
                _ => None,
            }
        })
        .collect();
    if candidates.is_empty() {
        return;
    }

    // For `Machine::Param`, infer read-only object classes on `Kind::Pointer` hoisted parameters
    // from their managed use sites so hoisted locals assigned from them (e.g. `local_x = p0`) get typed.
    let mut param_objects: BTreeMap<Var, Kind> = BTreeMap::new();
    if machine == Machine::Param {
        for slot in slots {
            if slot.bytes == 8
                && matches!(slot.var, Var::Param(_))
                && head
                    .vars
                    .get(&slot.var)
                    .is_some_and(|info| info.kind == Kind::Pointer)
                && !has_raw_ptr_op(body, slot.var)
            {
                if let Some(kind) = use_site_object(body, slot.var, head, project) {
                    param_objects.insert(slot.var, kind);
                }
            }
        }
    }

    let candidate_set: BTreeSet<Var> = candidates.iter().map(|(var, _)| *var).collect();
    let mut promoted: BTreeSet<Var> = BTreeSet::new();

    // Propagate concrete managed types from visible assignments to fixed point.
    let propagate = |body: &[tree::Stmt], head: &mut Head, promoted: &mut BTreeSet<Var>| -> bool {
        let mut any = false;
        for _ in 0..REFINE_ROUNDS {
            let mut assigned: BTreeMap<Var, Vec<RhsKind>> = BTreeMap::new();
            each_shown(body, &mut |item| {
                let Shown::Stmt(stmt, _) = item else {
                    return;
                };
                match stmt {
                    Stmt::Assign { target, value } if candidate_set.contains(target) => {
                        let rhs =
                            classify_rhs(value, *target, head, machine, &param_objects, project, 0);
                        assigned.entry(*target).or_default().push(rhs);
                    }
                    Stmt::AssignMany { targets, values } => {
                        for (target, value) in targets.iter().zip(values) {
                            if candidate_set.contains(target) {
                                let rhs = classify_rhs(
                                    value,
                                    *target,
                                    head,
                                    machine,
                                    &param_objects,
                                    project,
                                    0,
                                );
                                assigned.entry(*target).or_default().push(rhs);
                            }
                        }
                    }
                    _ => {}
                }
            });
            let mut changed = false;
            for (var, _) in &candidates {
                if promoted.contains(var) {
                    continue;
                }
                let Some(kinds) = assigned.get(var) else {
                    continue;
                };
                let mut combined = RhsKind::Null;
                for k in kinds {
                    combined = join_rhs(combined, k.clone(), project);
                }
                if let RhsKind::Managed(kind) = combined {
                    if let Some(info) = head.vars.get_mut(var) {
                        info.kind = kind;
                        promoted.insert(*var);
                        changed = true;
                        any = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        any
    };

    propagate(body, head, &mut promoted);

    // For hoisted locals that STILL hold `Kind::Pointer` and have no raw pointer ops or conflicting
    // assignments, fall back to managed use-site class inference or `System.Object` when safe.
    let mut use_promoted = false;
    for &(var, was_pointer) in &candidates {
        if !was_pointer || promoted.contains(&var) || has_raw_ptr_op(body, var) {
            continue;
        }
        let mut has_conflict = false;
        let mut has_pointer = false;
        let mut has_managed = false;
        let mut has_any = false;
        let mut all_null = true;
        each_shown(body, &mut |item| {
            let Shown::Stmt(stmt, _) = item else {
                return;
            };
            match stmt {
                Stmt::Assign { target, value } if *target == var => {
                    has_any = true;
                    match classify_rhs(value, var, head, machine, &param_objects, project, 0) {
                        RhsKind::Null => {}
                        RhsKind::Managed(_) => {
                            has_managed = true;
                            all_null = false;
                        }
                        RhsKind::Cell => all_null = false,
                        RhsKind::Pointer => {
                            has_pointer = true;
                            all_null = false;
                        }
                        RhsKind::Conflict => {
                            has_conflict = true;
                            all_null = false;
                        }
                    }
                }
                Stmt::AssignMany { targets, values } => {
                    for (target, value) in targets.iter().zip(values) {
                        if *target == var {
                            has_any = true;
                            match classify_rhs(
                                value,
                                var,
                                head,
                                machine,
                                &param_objects,
                                project,
                                0,
                            ) {
                                RhsKind::Null => {}
                                RhsKind::Managed(_) => {
                                    has_managed = true;
                                    all_null = false;
                                }
                                RhsKind::Cell => all_null = false,
                                RhsKind::Pointer => {
                                    has_pointer = true;
                                    all_null = false;
                                }
                                RhsKind::Conflict => {
                                    has_conflict = true;
                                    all_null = false;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        });
        if has_conflict || has_pointer {
            continue;
        }
        if let Some(kind) = use_site_object(body, var, head, project) {
            if let Some(info) = head.vars.get_mut(&var) {
                info.kind = kind;
                promoted.insert(var);
                use_promoted = true;
            }
        } else if has_managed || (has_any && all_null) {
            if let Some(info) = head.vars.get_mut(&var) {
                info.kind = Kind::Object(SYSTEM_OBJECT.to_owned());
                promoted.insert(var);
                use_promoted = true;
            }
        }
    }
    if use_promoted {
        propagate(body, head, &mut promoted);
    }

    // Retype zero-constant assignments to promoted managed locals as `null` (`Const { bits: 0, kind: Kind::Pointer }`)
    // so the C# printer emits `local_x = null;` instead of `local_x = 0;`.
    if !promoted.is_empty() {
        each_part(
            body,
            &mut |stmt, hidden| {
                if hidden {
                    return;
                }
                let retype_null = |target: Var, value: &mut Expr| {
                    if promoted.contains(&target) {
                        if let Expr::Const(c) = value {
                            if c.bits == 0
                                && !c.kind.is_float()
                                && c.kind != Kind::Bool
                                && c.kind != Kind::Pointer
                            {
                                c.kind = Kind::Pointer;
                            }
                        }
                    }
                };
                match stmt {
                    Stmt::Assign { target, value } => retype_null(*target, value),
                    Stmt::AssignMany { targets, values } => {
                        for (target, value) in targets.iter().zip(values.iter_mut()) {
                            retype_null(*target, value);
                        }
                    }
                    _ => {}
                }
            },
            &mut |_, _| {},
        );
    }
}

/// The copy of `f` with the fields `slots` names read as their variables, and the variable its hidden code reaches the machine by; `None` where code the source wrote reaches the machine otherwise.
fn written_copy(
    f: &tree::Function,
    machine: Machine,
    slots: &mut [Slot],
    (free, floor): (u32, u32),
    given: &[(u32, Var, usize, u32)],
) -> Option<(tree::Function, Option<Var>)> {
    let stand = match machine {
        Machine::Param => Some(Var::Local(
            free.checked_add(u32::try_from(slots.len()).ok()?)?,
        )),
        Machine::Local(_) => None,
    };
    let mut whole = f.clone();
    for (_, _, at, _) in given {
        let stmt = whole.body.get_mut(*at)?;
        let held = std::mem::replace(stmt, tree::Stmt::Unreachable);
        *stmt = tree::Stmt::Sugar(Box::new(Sugar::Hidden(vec![held])));
    }
    // A kick-off's every way out returns the builder's task, which the method hands back by `return;`.
    let handed = super::handed_back(&f.body).cloned();
    let mut making = Making {
        machine,
        slots,
        stand,
        fits: true,
        floor,
    };
    // `each_part` hands out one mutable borrow at a time: the two rewrites share `making`.
    let cell = std::cell::RefCell::new(&mut making);
    each_part(
        &mut whole.body,
        &mut |stmt, hidden| match hidden {
            true => cell.borrow_mut().unshown(stmt),
            false => cell.borrow_mut().shown(stmt),
        },
        &mut |e, hidden| match hidden {
            true => cell.borrow_mut().unshown_test(e),
            false if handed.as_ref() == Some(&*e) => {}
            false => cell.borrow_mut().tested(e),
        },
    );
    let steps: BTreeSet<Var> = (making.slots.iter())
        .filter(|slot| matches!(slot.narrow, Narrow::Stored(_)))
        .map(|slot| slot.var)
        .collect();
    let fits = making.fits;
    compounded(&mut whole.body, &steps);
    (fits && !marks(&whole.body)).then_some((whole, stand))
}

/// Writes each assignment of a variable of `steps` that adds one to it or takes one off as the one statement that does: `x++`.
fn compounded(body: &mut Vec<tree::Stmt>, steps: &BTreeSet<Var>) {
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            let step = matches!(
                &*stmt,
                tree::Stmt::Simple(Stmt::Assign { target, value: Expr::Binary { op, l, r, .. } })
                    if steps.contains(target)
                        && matches!(op, crate::ir::BinOp::Add | crate::ir::BinOp::Sub)
                        && **l == Expr::Var(*target)
                        && matches!(&**r, Expr::Const(c) if c.bits == 1)
            );
            if step {
                if let tree::Stmt::Simple(assign) = std::mem::replace(stmt, tree::Stmt::Unreachable)
                {
                    let kind = tree::Group::Compound;
                    *stmt = tree::Stmt::Sugar(Box::new(Sugar::Group {
                        kind,
                        parts: vec![assign],
                    }));
                }
                continue;
            }
            // What only the compiler wrote is no statement of the source.
            if matches!(&*stmt, tree::Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_) | Sugar::Await { .. } | Sugar::Yield { .. }))
            {
                continue;
            }
            work.extend(tree::nested_mut(stmt));
        }
    }
}

/// Each reading the body's loads make of a field of the machine as a whole, by the field's offset, in the order met.
fn wholly_read(body: &[tree::Stmt], machine: Machine) -> BTreeMap<u32, Vec<Scalar>> {
    let mut reads: BTreeMap<u32, Vec<Scalar>> = BTreeMap::new();
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Load { ty, addr, offset } = e {
                let at = into_machine(addr, machine).and_then(|at| at.checked_add(*offset));
                if let Some(at) = at {
                    reads.entry(at).or_default().push(*ty);
                }
            }
        });
    });
    reads
}

/// The reading the variable of a narrow field holds it by: the first a load of it whole makes, else one of its width, as a store fills it.
fn stored_read(slot: &Slot, reads: &BTreeMap<u32, Vec<Scalar>>) -> Scalar {
    let first = (reads.get(&slot.offset).into_iter().flatten())
        .copied()
        .find(|ty| ty.bytes() == slot.bytes);
    first.unwrap_or(match slot.bytes {
        1 => Scalar::U8,
        2 => Scalar::U16,
        _ => Scalar::I32,
    })
}

/// What a cast makes of a cell, as the code runs it.
fn cast(to: Scalar, bits: u64) -> u64 {
    match to {
        Scalar::I8 => bits as i8 as i64 as u64,
        Scalar::U8 => u64::from(bits as u8),
        Scalar::I16 => bits as i16 as i64 as u64,
        Scalar::U16 => u64::from(bits as u16),
        Scalar::I32 => bits as i32 as i64 as u64,
        Scalar::U32 | Scalar::F32 => u64::from(bits as u32),
        Scalar::I64 | Scalar::U64 | Scalar::F64 => bits,
    }
}

/// Whether `value` is already what a cast to `to` makes of it, however it runs: a constant that fits, a load or a cast no wider and widened as `to` widens, a test.
fn fits_as(value: &Expr, to: Scalar) -> bool {
    let signed = |ty: Scalar| matches!(ty, Scalar::I8 | Scalar::I16 | Scalar::I32);
    let within =
        |from: Scalar| from == to || (from.bytes() < to.bytes() && (signed(to) || !signed(from)));
    match value {
        Expr::Const(c) => cast(to, c.bits) == c.bits,
        Expr::Load { ty, .. } | Expr::Cast { to: ty, .. } => within(*ty),
        Expr::Truth(_)
        | Expr::Unary {
            op: crate::ir::UnOp::Not,
            ..
        } => true,
        Expr::Binary { op, at, .. } => {
            use crate::ir::BinOp;
            // An operation at a 32-bit integer gives that integer, widened as it reads.
            let at_read = matches!(
                (at, to),
                (Kind::I32, Scalar::I32) | (Kind::U32, Scalar::U32)
            ) && matches!(op, BinOp::Add | BinOp::Sub);
            *at == Kind::Bool
                || at_read
                || matches!(
                    op,
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                )
        }
        _ => false,
    }
}

/// Whether the mark is left anywhere in `body`.
fn marks(body: &[tree::Stmt]) -> bool {
    let mut left = false;
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| left |= matches!(e, Expr::Var(var) if *var == MARK));
    });
    left
}

impl Hoisted {
    /// What a step's hidden code reaches its machine by in the copy.
    pub(super) fn stand(&self) -> Option<Var> {
        self.stand
    }

    /// Where each field the copy reads as a variable starts, and how many bytes it is, by rising offset.
    pub(super) fn slot_spans(&self) -> Vec<(u32, u32)> {
        self.slots
            .iter()
            .map(|slot| (slot.offset, slot.bytes))
            .collect()
    }

    /// Where each field starts whose variable of its own, no parameter, the copy may read before anything is assigned to it.
    pub(super) fn unset(&self) -> &BTreeSet<u32> {
        &self.unset
    }

    /// Prepends default-zero initializations for every field in `unset` to `whole.body`, clearing `unset`.
    // ⚠ Call only where every uncopied field of the machine is proved to start zero (a fresh
    // `NewObject` or a fresh non-reused local). `back_of` verifies and strips these synthesized statements.
    pub(super) fn zero_unset(&mut self) {
        if self.unset.is_empty() {
            return;
        }
        let mut inits: Vec<tree::Stmt> = Vec::with_capacity(self.unset.len());
        for offset in std::mem::take(&mut self.unset) {
            let Some(slot) = self.slots.iter().find(|slot| slot.offset == offset) else {
                continue;
            };
            let kind = self
                .whole
                .head
                .vars
                .get(&slot.var)
                .map(|info| info.kind.clone())
                .unwrap_or(Kind::Unknown);
            let value = match (&kind, slot.bytes > 8) {
                (Kind::Value { .. } | Kind::Aggregate(_) | Kind::Vector | Kind::Handle, _)
                | (_, true) => Expr::ZeroSlots(slot.bytes.div_ceil(8)),
                (Kind::Object(_) | Kind::Array(_) | Kind::String, false) => Expr::Const(Const {
                    bits: 0,
                    kind: Kind::Pointer,
                }),
                _ => Expr::Const(Const { bits: 0, kind }),
            };
            inits.push(tree::Stmt::Simple(Stmt::Assign {
                target: slot.var,
                value,
            }));
        }
        if !inits.is_empty() {
            let rest = std::mem::take(&mut self.whole.body);
            self.whole.body = inits.clone();
            self.whole.body.extend(rest);
            self.zeroed = inits;
        }
    }

    /// The function the copy `f` was made of, written back from it: each variable of a field the field read or written through the machine; `None` where `f` does not go back.
    // ⚠ Read from the copy itself: one that lost or moved a statement gives back another function.
    pub(super) fn back_of(&self, f: &tree::Function) -> Option<tree::Function> {
        let mut body = f.body.clone();
        if !self.zeroed.is_empty() {
            let n = self.zeroed.len();
            if body.get(..n) != Some(self.zeroed.as_slice()) {
                return None;
            }
            body.drain(..n);
        }
        let fits = std::cell::Cell::new(true);
        each_part(
            &mut body,
            &mut |stmt, hidden| match (hidden, self.stand) {
                (true, Some(stand)) => rename(stmt, stand, Var::Param(0)),
                (true, None) => {}
                (false, _) => self.written_back(stmt, &fits),
            },
            &mut |e, hidden| match (hidden, self.stand) {
                (true, Some(stand)) => rename_in(e, stand, Var::Param(0)),
                (true, None) => {}
                (false, _) => self.read_back(e, &fits),
            },
        );
        // ⚠ The copies of a parameter into the machine stood out of sight while the rest was written
        // back: what they read is the parameter itself, and no field's variable.
        for at in &self.unshown {
            let stmt = body.get_mut(*at)?;
            let held = std::mem::replace(stmt, tree::Stmt::Unreachable);
            let tree::Stmt::Sugar(sugar) = held else {
                return None;
            };
            let Sugar::Hidden(mut run) = *sugar else {
                return None;
            };
            if run.len() != 1 {
                return None;
            }
            *stmt = run.pop()?;
        }
        // ⚠ A field read whole under no cast where its variable holds more than the field is read as no field is.
        let mut cut = false;
        tree::each_expr(&body, &mut |top| {
            top.walk(&mut |e| cut |= matches!(e, Expr::Var(Var::Value { at: CUT, .. })));
        });
        (fits.get() && !cut).then(|| tree::Function {
            head: self.head.clone(),
            body,
        })
    }

    /// The machine's address, as the function the copy was made of writes it.
    fn machine(&self) -> Expr {
        match self.machine {
            Machine::Param => Expr::Var(Var::Param(0)),
            Machine::Local(local) => Expr::AddrOf {
                var: local,
                cell: 0,
            },
        }
    }

    fn slot_of(&self, var: Var) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.var == var)
    }

    fn slot_at(&self, offset: u32) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.offset == offset)
    }

    /// Writes each read of a field's variable in `e` as the read of the field, and each address of one as the field's.
    fn read_back(&self, e: &mut Expr, fits: &std::cell::Cell<bool>) {
        e.walk_mut(&mut |node| {
            let made = match &*node {
                // The variable of a field it holds more than is read under the cast a load of the field makes.
                Expr::Cast { to, e: inner } => match &**inner {
                    Expr::Var(Var::Value { at: CUT, index }) => (self.slot_at(*index))
                        .filter(|slot| slot.narrow == Narrow::Read && to.bytes() == slot.bytes)
                        .map(|slot| {
                            Some(Expr::Load {
                                ty: *to,
                                addr: Box::new(self.machine()),
                                offset: slot.offset,
                            })
                        }),
                    _ => None,
                },
                Expr::Var(var) => self
                    .slot_of(*var)
                    .map(|slot| match (slot.narrow, slot.load) {
                        (Narrow::Read, _) => Some(Expr::Var(Var::Value {
                            at: CUT,
                            index: slot.offset,
                        })),
                        (_, Some(Whole::Load(ty))) => Some(Expr::Load {
                            ty,
                            addr: Box::new(self.machine()),
                            offset: slot.offset,
                        }),
                        (_, Some(Whole::Bytes)) => Some(Expr::LoadBytes {
                            addr: Box::new(self.machine()),
                            offset: slot.offset,
                            bytes: slot.bytes,
                        }),
                        _ => None,
                    }),
                Expr::AddrOf { var, cell: 0 } => self
                    .slot_of(*var)
                    .map(|slot| Some(past(self.machine(), slot.offset))),
                Expr::AddrOf { var, .. } => self.slot_of(*var).map(|_| None),
                _ => None,
            };
            match made {
                Some(Some(made)) => *node = made,
                Some(None) => fits.set(false),
                None => {}
            }
        });
    }

    /// Writes one simple statement of the source back: an assignment of a field's variable is the store of the field.
    fn written_back(&self, stmt: &mut Stmt, fits: &std::cell::Cell<bool>) {
        let assigned = match stmt {
            Stmt::Assign { target, value } => self
                .slot_of(*target)
                .map(|slot| (slot, std::mem::replace(value, Expr::GuidEmpty))),
            _ => None,
        };
        if let Some((slot, mut value)) = assigned {
            self.read_back(&mut value, fits);
            // A store of a narrow field puts the bytes that fit: the cut its variable was assigned under is the store's.
            if let Narrow::Stored(read) = slot.narrow {
                value = match value {
                    Expr::Cast { to, e } if to == read => *e,
                    value if fits_as(&value, read) => value,
                    _ => {
                        fits.set(false);
                        return;
                    }
                };
            }
            *stmt = match slot.store {
                Some(Whole::Store(kind)) => Stmt::Store {
                    kind,
                    addr: self.machine(),
                    offset: slot.offset,
                    value,
                },
                Some(Whole::Bytes) => Stmt::StoreBytes {
                    addr: self.machine(),
                    offset: slot.offset,
                    bytes: slot.bytes,
                    value,
                },
                _ => {
                    fits.set(false);
                    return;
                }
            };
            return;
        }
        if stmt
            .targets()
            .iter()
            .any(|var| self.slot_of(*var).is_some())
        {
            fits.set(false);
        }
        stmt.each_expr_mut(&mut |e| self.read_back(e, fits));
        // The builder's address the result is handed with, the one place in sight the copy names the machine by.
        if let Some(stand) = self.stand {
            rename(stmt, stand, Var::Param(0));
        }
    }
}

/// The local a method holds the machine its awaits run on in: the one every resume point sets running through.
pub(super) fn machine_local(body: &[tree::Stmt]) -> Option<Var> {
    let mut found: BTreeSet<Var> = BTreeSet::new();
    let mut awaits = 0usize;
    tree::each_sugar(body, &mut |sugar| {
        let Sugar::Await { resume, .. } = sugar else {
            return;
        };
        awaits += 1;
        tree::each_simple(resume, &mut |stmt| {
            if let Stmt::Store {
                kind: StoreKind::I32,
                addr: Expr::AddrOf { var, cell: 0 },
                offset: 0,
                value,
            } = stmt
            {
                if constant(value).is_some_and(|c| c.bits as i32 == RUNNING) {
                    found.insert(*var);
                }
            }
        });
    });
    match (awaits, found.len()) {
        (1.., 1) => found.into_iter().next(),
        _ => None,
    }
}

/// The type of the machine a body's awaits suspend: the type its first suspension boxes, in the body or in the function of `unit` or of `apart` each suspension hands control back through.
// `apart`: the functions of the program that are no more written, the runtime's code an await hands control back through.
pub(super) fn machine_type(body: &[tree::Stmt], unit: &Unit, apart: &[Method]) -> Option<TypeKey> {
    let mut found: BTreeSet<TypeKey> = BTreeSet::new();
    let mut through: BTreeSet<u32> = BTreeSet::new();
    let note = |top: &Expr, found: &mut BTreeSet<TypeKey>, through: &mut BTreeSet<u32>| {
        top.walk(&mut |e| match e {
            Expr::Call {
                callee:
                    Callee::Intrinsic {
                        name, ty: Some(ty), ..
                    },
                ..
            } if name == BOX => {
                found.extend(TypeKey::of(ty));
            }
            Expr::Call {
                callee: Callee::Local { at, .. },
                args,
                ..
            } if args.len() == 3 => {
                through.insert(*at);
            }
            _ => {}
        });
    };
    tree::each_sugar(body, &mut |sugar| {
        if let Sugar::Await { suspend, .. } = sugar {
            tree::each_expr(suspend, &mut |top| note(top, &mut found, &mut through));
        }
    });
    for at in through {
        let held = (functions(unit).chain(apart)).find(|method| method.function.head.at == at);
        if let Some(method) = held {
            let mut none = BTreeSet::new();
            tree::each_expr(&method.function.body, &mut |top| {
                note(top, &mut found, &mut none)
            });
        }
    }
    match found.len() {
        1 => found.into_iter().next(),
        _ => None,
    }
}

/// Every method of `unit`, of every class at every depth and free.
fn functions(unit: &Unit) -> impl Iterator<Item = &Method> {
    let mut classes: Vec<&Class> = Vec::new();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        classes.push(class);
        open.extend(&class.nested);
    }
    unit.functions
        .iter()
        .chain(classes.into_iter().flat_map(|class| class.methods.iter()))
}

/// The statements at the top of a body that copy a parameter into the machine in `local`, each with its field, its place and the bytes it copies: those before the first the compiler did not write.
fn copied_in(body: &[tree::Stmt], local: Var) -> Vec<(u32, Var, usize, u32)> {
    let mut found = Vec::new();
    for (at, stmt) in body.iter().enumerate() {
        match stmt {
            tree::Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_)) => {}
            tree::Stmt::Simple(Stmt::Store {
                kind,
                addr: Expr::AddrOf { var, cell: 0 },
                offset,
                value,
            }) if *var == local && *offset >= FIELDS => {
                if let Expr::Var(param @ Var::Param(_)) = super::unwide(value) {
                    found.push((*offset, *param, at, kind.bytes()));
                }
            }
            tree::Stmt::Simple(Stmt::StoreBytes {
                addr: Expr::AddrOf { var, cell: 0 },
                offset,
                value,
                bytes,
            }) if *var == local && *offset >= FIELDS => {
                if let Expr::Var(param @ Var::Param(_)) = super::unwide(value) {
                    found.push((*offset, *param, at, *bytes));
                }
            }
            tree::Stmt::Simple(Stmt::ZeroBytes { addr, .. })
                if into_machine(addr, Machine::Local(local)).is_some_and(|at| at >= FIELDS) => {}
            _ => break,
        }
    }
    found
}

/// The fields `project` states of `key`.
fn fields_of(cx: &Context<'_>, key: TypeKey) -> Option<Vec<Field>> {
    let facts = cx.project.fields.get(&key)?;
    Some(
        facts
            .iter()
            .map(|field| Field {
                offset: field.offset,
                bytes: field.bytes,
                kind: field.kind.clone(),
                is_static: false,
            })
            .collect(),
    )
}

/// The types whose fields a function that holds the machine of its awaits in a local reads or writes through it, the machine's own among them; `None` where it holds none.
pub(super) fn local_owners(
    f: &tree::Function,
    unit: &Unit,
    apart: &[Method],
) -> Option<BTreeSet<TypeKey>> {
    let local = machine_local(&f.body)?;
    let machine = Machine::Local(local);
    // The type a reading of a field of the machine names, and the one its suspensions box.
    let mut owners: BTreeSet<TypeKey> = machine_type(&f.body, unit, apart).into_iter().collect();
    tree::each_expr(&f.body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Sugar {
                kind: crate::ir::ExprSugar::Field { owner },
                e: inner,
            } = e
            {
                let read = match &**inner {
                    Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => {
                        into_machine(addr, machine)
                    }
                    _ => None,
                };
                if read.is_some() {
                    owners.insert(*owner);
                }
            }
        });
    });
    tree::each_sugar(&f.body, &mut |sugar| {
        if let Sugar::Group {
            kind: tree::Group::Field { owner },
            parts,
        } = sugar
        {
            let stored = parts.iter().any(|stmt| match stmt {
                Stmt::Store { addr, .. } | Stmt::StoreBytes { addr, .. } => {
                    into_machine(addr, machine).is_some()
                }
                _ => false,
            });
            if stored {
                owners.insert(*owner);
            }
        }
    });
    Some(owners)
}

/// The copy of a function that holds the machine of its awaits in a local, the machine's fields read as variables; `None` where it holds none, or where code the source wrote reaches the machine otherwise.
// ⚠ `f` reads the fields of `owners` with their readings taken off ([`local_owners`], `unfielded`).
pub(super) fn hoisted_local(
    f: &tree::Function,
    owners: &BTreeSet<TypeKey>,
    cx: &Context<'_>,
) -> Option<Hoisted> {
    let local = machine_local(&f.body)?;
    let machine = Machine::Local(local);
    let declared = match owners.len() {
        1 => owners
            .iter()
            .find_map(|key| fields_of(cx, *key))
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let given = copied_in(&f.body, local);
    hoisted(
        f,
        machine,
        &declared,
        &given,
        &[],
        &BTreeMap::new(),
        Filled::of(cx),
    )
}
