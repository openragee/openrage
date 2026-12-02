//! The tests of the state the one body the awaits are read as still holds: the guard of a `finally`
//! that runs its cleanup only where the machine is not suspending, as `if (state < 0 && e != null)
//! e.Dispose()`.

// Where every state the variable the state was read into may hold at such a test, on the ways the
// one body runs, gives the test one outcome, the test goes out of sight and the block goes on
// where that outcome leads. The test stays in a hidden piece that jumps to a label hidden where
// the other arm starts, so what `run` puts back runs as the step function did whatever the state.

use std::collections::BTreeSet;

use crate::gta6::script::cfg::{Block, BlockId, Terminator, ENTRY};
use crate::gta6::script::ir::{BinOp, Expr, Kind, Scalar, Stmt, UnOp, Var};

use super::{reads_state, Again, Reach, Site, RUNNING};

/// The most states one variable is followed through holding at once; past it, any.
const HELD: usize = 16;
/// The sweeps given to the states of the one body; past them no test is read.
const SWEEPS: usize = 64;

/// A test of the state the one body takes one way only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Guard {
    pub(super) at: BlockId,
    /// Where the one body goes on, and where only another state would lead.
    pub(super) keep: BlockId,
    pub(super) skip: BlockId,
}

/// The cells a variable may hold: `None` for any.
type Held = Option<BTreeSet<u64>>;

fn join(into: &mut Held, more: &Held) -> bool {
    let joined = match (&*into, more) {
        (None, _) => return false,
        (_, None) => None,
        (Some(have), Some(more)) => {
            let all: BTreeSet<u64> = have.union(more).copied().collect();
            (all.len() <= HELD).then_some(all)
        }
    };
    let changed = joined != *into;
    *into = joined;
    changed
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

/// The cell the entry's read of the state, `e`, leaves where the machine's state is `state`: what a load of its four bytes and the casts around it make; `None` where it reads otherwise.
fn read_of(e: &Expr, state: i32) -> Option<u64> {
    match e {
        Expr::Cast { to, e } => Some(cast(*to, read_of(e, state)?)),
        Expr::Load { ty, .. } => Some(cast(*ty, u64::from(state as u32))),
        _ => None,
    }
}

/// The cell the state variable holds where the entry's read of it is `stmt` and the machine's state is `state`; `None` where `stmt` is no such read.
fn entered_as(stmt: &Stmt, state: Var, reach: Reach, value: i32) -> Option<u64> {
    match stmt {
        Stmt::Assign {
            target,
            value: read,
        } if *target == state && reads_state(read, reach) => read_of(read, value),
        _ => None,
    }
}

/// What `stmt` leaves the state variable holding, from `held`; `in_entry` where the statement is the entry's own read of the state.
fn after(stmt: &Stmt, state: Var, held: Held, reach: Reach, in_entry: bool) -> Held {
    if !stmt.targets().contains(&state) {
        return held;
    }
    match stmt {
        Stmt::Assign { value, .. } => match number(value, state, None) {
            Some(cell) => Some(BTreeSet::from([cell])),
            // ⚠ A first call finds the state a set-up stored: running.
            None if in_entry => {
                entered_as(stmt, state, reach, RUNNING).map(|c| BTreeSet::from([c]))
            }
            None => {
                let held = held?;
                held.iter()
                    .map(|cell| number(value, state, Some(*cell)))
                    .collect::<Option<BTreeSet<u64>>>()
            }
        },
        _ => None,
    }
}

/// The truth of `cond` where the state variable holds `cell`, as the code works it out; `None` where it reads anything else or is no test this reads.
fn truth(cond: &Expr, state: Var, cell: u64) -> Option<bool> {
    match cond {
        Expr::Truth(inner) | Expr::Sugar { e: inner, .. } => truth(inner, state, cell),
        Expr::Unary {
            op: UnOp::Not,
            e: inner,
        } => truth(inner, state, cell).map(|holds| !holds),
        Expr::Binary { op, at, l, r } => {
            let l = number(l, state, Some(cell))?;
            let r = number(r, state, Some(cell))?;
            compared(*op, at, l, r)
        }
        other => number(other, state, Some(cell)).map(|n| n != 0),
    }
}

/// What the comparison `op` at the kind `at` makes of two cells; `None` for any other operator or kind.
fn compared(op: BinOp, at: &Kind, l: u64, r: u64) -> Option<bool> {
    let order = match at {
        Kind::Bool => (l != 0).cmp(&(r != 0)),
        Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 | Kind::I32 => (l as i32).cmp(&(r as i32)),
        Kind::U32 | Kind::Hash => (l as u32).cmp(&(r as u32)),
        Kind::I64 => (l as i64).cmp(&(r as i64)),
        Kind::U64 => l.cmp(&r),
        // Whole cells, which only equality compares.
        _ => {
            return match op {
                BinOp::Eq => Some(l == r),
                BinOp::Ne => Some(l != r),
                _ => None,
            }
        }
    };
    Some(match op {
        BinOp::Lt => order.is_lt(),
        BinOp::Le => order.is_le(),
        BinOp::Gt => order.is_gt(),
        BinOp::Ge => order.is_ge(),
        BinOp::Eq => order.is_eq(),
        BinOp::Ne => order.is_ne(),
        _ => return None,
    })
}

/// The cell `e` is where the state variable holds `cell`: a constant, the variable, or a cast of either; `None` where it is anything else, or the variable where `cell` is `None`.
fn number(e: &Expr, state: Var, cell: Option<u64>) -> Option<u64> {
    match e {
        Expr::Var(var) if *var == state => cell,
        Expr::Const(c) => Some(c.bits),
        Expr::Cast { to, e } => Some(cast(*to, number(e, state, cell)?)),
        Expr::Sugar { e, .. } => number(e, state, cell),
        _ => None,
    }
}

/// Whether `e` names the state variable, by its value or its address.
fn names(e: &Expr, state: Var) -> bool {
    let mut found = false;
    e.walk(&mut |node| {
        if let Expr::Var(var) | Expr::AddrOf { var, .. } = node {
            found |= *var == state;
        }
    });
    found
}

/// The tests of the state the one body takes one way only, and whether they are every mention of the state variable the one body keeps; `None` where a test of a state again may lead the one body to its resume point.
// ⚠ `sites` are in the order of their states, from 0. A test of a state again goes out of sight
// as one the one body never takes to the resume point: every state the variable may hold on the
// ways the one body runs to it must lead on.
pub(super) fn guards(
    blocks: &[Block],
    gone: &[bool],
    start: BlockId,
    sites: &[Site],
    again: &[Again],
    reach: Reach,
) -> Option<(Vec<Guard>, bool)> {
    let Some(state) = reach.state else {
        return again.is_empty().then_some((Vec::new(), false));
    };
    let n = blocks.len();
    let ways = |b: BlockId| -> Vec<BlockId> {
        if b == ENTRY {
            return vec![start];
        }
        if let Some(site) = sites.iter().find(|site| site.test == b) {
            return vec![site.on];
        }
        if let Some(again) = again.iter().find(|again| again.at == b) {
            return vec![again.on];
        }
        let next = blocks[b].term.successors();
        next.into_iter().filter(|to| !gone[*to]).collect()
    };
    let through = |b: BlockId, mut held: Held| -> Held {
        for stmt in &blocks[b].stmts {
            held = after(stmt, state, held, reach, b == ENTRY);
        }
        held
    };
    // What a resumed call holds where it goes on: the state it was resumed in, then what its resume point sets.
    // ⚠ A resumed call's entry read the state it was resumed in into the variable.
    let read = blocks[ENTRY]
        .stmts
        .iter()
        .rev()
        .find(|stmt| stmt.targets().contains(&state));
    let resumed: Vec<Held> = (sites.iter().zip(0i32..))
        .map(|(site, k)| {
            let mut held = read
                .and_then(|stmt| entered_as(stmt, state, reach, k))
                .map(|cell| BTreeSet::from([cell]));
            for stmt in &blocks[site.resume].stmts {
                held = after(stmt, state, held, reach, false);
            }
            held
        })
        .collect();
    let mut entered: Vec<Held> = vec![Some(BTreeSet::new()); n];
    entered[ENTRY] = None;
    for (site, held) in sites.iter().zip(&resumed) {
        join(&mut entered[site.on], held);
    }
    let mut settled = false;
    for _ in 0..SWEEPS {
        let mut changed = false;
        for b in 0..n {
            if gone[b] && b != ENTRY {
                continue;
            }
            let left = through(b, entered[b].clone());
            for to in ways(b) {
                changed |= join(&mut entered[to], &left);
            }
        }
        if !changed {
            settled = true;
            break;
        }
    }
    if !settled {
        return again.is_empty().then_some((Vec::new(), false));
    }
    for again in again {
        let Terminator::Branch { cond, then, els } = &blocks[again.at].term else {
            return None;
        };
        let held = through(again.at, entered[again.at].clone())?;
        for cell in held {
            let to = match truth(cond, state, cell)? {
                true => *then,
                false => *els,
            };
            if to != again.on {
                return None;
            }
        }
    }
    let mut found = Vec::new();
    let mut every = true;
    for (b, block) in blocks.iter().enumerate() {
        if b == ENTRY || gone[b] {
            continue;
        }
        let tested = again.iter().any(|again| again.at == b) || sites.iter().any(|s| s.test == b);
        every &= block
            .stmts
            .iter()
            .all(|stmt| !stmt.targets().contains(&state) && !mentions(stmt, state));
        let Some(cond) = block.term.expr() else {
            continue;
        };
        if tested || !names(cond, state) {
            continue;
        }
        let guard = match (&block.term, &entered[b]) {
            (Terminator::Branch { cond, then, els }, Some(held)) if then != els => {
                let held = through(b, Some(held.clone()));
                let outcomes: Option<BTreeSet<bool>> = held.map(|held| {
                    held.iter()
                        .map(|value| truth(cond, state, *value))
                        .collect::<Option<BTreeSet<bool>>>()
                        .unwrap_or_default()
                });
                match outcomes
                    .as_ref()
                    .map(|o| o.iter().copied().collect::<Vec<_>>())
                {
                    Some(one) if one == [true] => Some((*then, *els)),
                    Some(one) if one == [false] => Some((*els, *then)),
                    _ => None,
                }
            }
            _ => None,
        };
        match guard {
            Some((keep, skip)) if !gone[skip] && skip != b && skip != ENTRY => {
                found.push(Guard { at: b, keep, skip })
            }
            _ => every = false,
        }
    }
    Some((found, every))
}

/// Whether a statement reads the state variable or takes its address.
fn mentions(stmt: &Stmt, state: Var) -> bool {
    let mut found = false;
    stmt.each_expr(&mut |top| found |= names(top, state));
    found
}

/// Makes each jump that, with the one state the state variable holds on every way to it, runs only through tests of it to a `return` that stands alone, that `return`.
// A suspend path that leaves through a `finally` goes through the guard of its cleanup, which the
// state it stored skips.
pub(super) fn past(blocks: &mut [Block], reach: Reach, leave: &Terminator) {
    let Some(state) = reach.state else {
        return;
    };
    // ⚠ A variable whose address is taken may be written through it.
    let addressed = blocks.iter().any(|block| {
        let mut found = false;
        for stmt in &block.stmts {
            stmt.each_expr(&mut |top| {
                top.walk(&mut |e| {
                    found |= matches!(e, Expr::AddrOf { var, .. } if *var == state);
                });
            });
        }
        if let Some(test) = block.term.expr() {
            test.walk(&mut |e| found |= matches!(e, Expr::AddrOf { var, .. } if *var == state));
        }
        found
    });
    if addressed {
        return;
    }
    let n = blocks.len();
    // What the state variable holds where each block ends, on every way to it: a suspend path stores
    // the state where it starts and leaves where it ends.
    let through = |b: usize, mut held: Held| -> Held {
        for stmt in &blocks[b].stmts {
            held = after(stmt, state, held, reach, false);
        }
        held
    };
    let mut entered: Vec<Held> = vec![Some(BTreeSet::new()); n];
    if let Some(first) = entered.first_mut() {
        *first = None;
    }
    let mut settled = false;
    for _ in 0..SWEEPS {
        let mut changed = false;
        for b in 0..n {
            let left = through(b, entered[b].clone());
            for to in blocks[b].term.successors() {
                if let Some(into) = entered.get_mut(to) {
                    changed |= join(into, &left);
                }
            }
        }
        if !changed {
            settled = true;
            break;
        }
    }
    if !settled {
        return;
    }
    let left: Vec<Held> = (0..n).map(|b| through(b, entered[b].clone())).collect();
    for (b, held) in left.into_iter().enumerate() {
        let Terminator::Jump(first) = blocks[b].term else {
            continue;
        };
        let value = match held
            .map(|held| held.into_iter().collect::<Vec<_>>())
            .as_deref()
        {
            Some([value]) => *value,
            _ => continue,
        };
        let mut to = first;
        let mut leaves = false;
        for _ in 0..n {
            let block = &blocks[to];
            if !block.stmts.is_empty() {
                break;
            }
            if block.term == *leave {
                leaves = true;
                break;
            }
            to = match &block.term {
                Terminator::Jump(next) => *next,
                Terminator::Branch { cond, then, els } => match truth(cond, state, value) {
                    Some(true) => *then,
                    Some(false) => *els,
                    None => break,
                },
                _ => break,
            };
        }
        if leaves {
            blocks[b].term = leave.clone();
        }
    }
}
