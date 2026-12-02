//! Iterators: an enumerator's `MoveNext` back to the body of the iterator it was compiled from,
//! each `yield return` one statement and each other way out a `yield break`.

// The proof reads no name. An enumerator is known by its protocol: the state at offset 8 of the
// object tested where the function starts, state 0 where a first call starts and state `k` where
// the call after the `k`th `yield return` goes on, each of those storing the running state first;
// before control is handed back with `true`, the value yielded is stored in one field and state
// `k` beside it; every other way out hands back `false`.
//
// What a `finally` adds is the compiler's: the state it stores as it enters and leaves the `try`
// goes out of sight, and the cleanup it runs on the way out stays where it stands.
// ⚠ Its `Dispose` runs the cleanup too, by the state: the class stays written beside the body.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::cfg::{self, Block, BlockId, Terminator, ENTRY};
use crate::gta6::script::class::Role;
use crate::gta6::script::ir::{
    BinOp, Expr, FunctionKey, Returns, Scalar, Stmt, StoreKind, UnOp, Var,
};
use crate::gta6::script::passes::sugar_expressions::fills;
use crate::gta6::script::project::types;
use crate::gta6::script::tree::{self, Label, Sugar};
use crate::gta6::script::Context;

use super::{
    constant, entry_reads, frame, piece_of, predecessors, stand_in, Machine, Reach, Site, RUNNING,
};

/// Where an enumerator holds its state, and the first byte past it.
pub(super) const STATE: u32 = 0x8;
const PAST: u32 = 0xC;
/// The states from here down are an enumerator running inside a `try` whose `finally` its `Dispose` runs.
const GUARDED: i32 = -3;
/// The object an enumerator's own methods are given.
const THIS: Var = Var::Param(0);

/// Why a function is not read as an enumerator's `MoveNext`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum Refused {
    #[error("the entry does more than read the object into the frame")]
    Entry,
    #[error("the dispatch is no chain of tests of the state against a constant")]
    Dispatch,
    #[error("the states are not 0 to n, each where the dispatch alone leads")]
    States,
    #[error("a state's first statement does not store the running state")]
    Running,
    #[error("a way out hands back neither `true` after a yield nor `false`")]
    Leave,
    #[error("a yield does not store the value and then the state, or two store one state")]
    Yield,
    #[error("a variable of the frame set before a yield is read after it")]
    Frame,
    #[error("the state or the object itself is used outside the enumerator's own code")]
    StateUse,
    #[error("a block is part of two pieces, or a piece is not reached once")]
    Shared,
}

/// One `yield return`: the block that stores the value and hands control back, and the block the next call goes on in.
#[derive(Clone, Copy, Debug)]
struct Point {
    suspend: BlockId,
    resume: BlockId,
}

/// A proved enumerator: what `take_out` takes, by block.
struct Plan {
    /// The blocks that test the state, the entry first; all but the entry go.
    tests: Vec<BlockId>,
    start: BlockId,
    /// Where each state goes on, by state from 1.
    points: Vec<Point>,
    /// Where the dispatch hands back `false` for a state no yield stores, and what it hands back.
    miss: BlockId,
    refused: Expr,
    gone: Vec<bool>,
    /// The field each yield keeps its value in, and how many bytes the value is.
    current: (u32, u32),
}

/// Takes a proved enumerator's dispatch and yields out of the blocks; `None`, with the blocks untouched, where none is proved.
pub(super) fn untangle(f: &mut cfg::Function, cx: &Context<'_>) -> Option<Machine> {
    if !shaped(f) || !enumerators(f, cx) {
        return None;
    }
    let whole = f.cfg.clone();
    returned_constants(&mut f.cfg.blocks);
    let state = state_read(&f.cfg.blocks[ENTRY].stmts).map(|(_, var)| var);
    let likely = cx.options.on(crate::gta6::script::Pass::FilledLocals);
    let fills = |call: &Expr, index: usize| likely || fills(call, index, &f.head, cx.project);
    let known = frame::Known::of(&fills, cx, FunctionKey::new(f.head.program, f.head.at));
    let done = proved(f, state, &known).and_then(|plan| {
        let read = state_read(&f.cfg.blocks[ENTRY].stmts).map(|(at, _)| at);
        let current = plan.current;
        let machine = take_out(&mut f.cfg.blocks, &plan, read).ok_or(Refused::Shared)?;
        sound(&f.cfg, &machine, state, current).map(|()| machine)
    });
    match done {
        Ok(machine) => Some(machine),
        Err(why) => {
            f.cfg = whole;
            tracing::debug!(
                function = %f.head.name,
                program = f.head.program,
                reason = %why,
                "an enumerator is left as it is"
            );
            None
        }
    }
}

/// Whether a function is a method of an object whose type the names say is an enumerator: `MoveNext` is no free function, and a caller of one tests what it hands back.
fn enumerators(f: &cfg::Function, cx: &Context<'_>) -> bool {
    let key = FunctionKey::new(f.head.program, f.head.at);
    let Some(member) = cx.project.members.get(&key) else {
        return false;
    };
    let method = !member.is_static && matches!(member.role, Role::Method);
    let owner = cx.project.types.get(&member.owner);
    method
        && owner.is_some_and(|facts| {
            facts.interfaces.iter().any(|interface| {
                let shown = types::display(cx.project, cx.names, *interface);
                shown == "IEnumerator" || shown.ends_with(".IEnumerator")
            })
        })
}

/// Whether a function may be a `MoveNext`: of the object alone, handing back one cell, its entry testing the state.
fn shaped(f: &cfg::Function) -> bool {
    let head = &f.head;
    let marked = (f.cfg.blocks.iter())
        .flat_map(|block| &block.stmts)
        .any(|stmt| piece_of(stmt).is_some());
    head.params == 1
        && head.returns == Returns::Cell
        && head.incomplete.is_none()
        && !marked
        && f.cfg
            .blocks
            .first()
            .is_some_and(|entry| tests_state(&entry.term, state_read(&entry.stmts).map(|(_, v)| v)))
}

/// Makes each way out that hands back a constant through a variable kept for it hand back the constant: `v = 0; return v;` is `return 0;`.
// ⚠ Only where the variable is read by those `return`s alone: what it held is then seen by nothing
// after them.
fn returned_constants(blocks: &mut [Block]) {
    let mut reads: BTreeMap<Var, usize> = BTreeMap::new();
    let mut returns: BTreeMap<Var, usize> = BTreeMap::new();
    for block in blocks.iter() {
        let mut note = |e: &Expr| {
            e.walk(&mut |e| {
                if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                    *reads.entry(*var).or_default() += 1;
                }
            })
        };
        for stmt in &block.stmts {
            stmt.each_expr(&mut |e| note(e));
        }
        if let Some(e) = block.term.expr() {
            note(e);
        }
        if let Terminator::Return(Some(Expr::Var(var))) = &block.term {
            *returns.entry(*var).or_default() += 1;
        }
    }
    let kept = |var: &Var| super::framed(*var) && reads.get(var) == returns.get(var);
    // The `return` each block reaches with nothing done between.
    let leaves: Vec<Option<Var>> = (blocks.iter())
        .map(|block| match &block.term {
            Terminator::Return(Some(Expr::Var(var))) if block.stmts.is_empty() && kept(var) => {
                Some(*var)
            }
            _ => None,
        })
        .collect();
    for block in blocks.iter_mut() {
        let var = match &block.term {
            Terminator::Return(Some(Expr::Var(var))) if kept(var) => Some(*var),
            Terminator::Jump(to) => leaves.get(*to).copied().flatten(),
            _ => None,
        };
        let Some(var) = var else {
            continue;
        };
        // The last assignment of the variable in the block, of a constant; nothing after it names the variable.
        let last = (block.stmts.iter()).rposition(|stmt| stmt.targets().contains(&var));
        let set = last.and_then(|at| match &block.stmts[at] {
            Stmt::Assign { target, value } if *target == var => {
                constant(value).cloned().map(|c| (at, c))
            }
            _ => None,
        });
        if let Some((at, c)) = set {
            block.stmts.remove(at);
            block.term = Terminator::Return(Some(Expr::Const(c)));
        }
    }
}

/// `e` without the integer readings around it.
fn bare(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Cast {
        to: Scalar::I32 | Scalar::U32 | Scalar::I64 | Scalar::U64,
        e: inner,
    } = e
    {
        e = &**inner;
    }
    e
}

/// Whether `e` reads the state: from the object, or from the variable it was read into.
fn reads_state(e: &Expr, state: Option<Var>) -> bool {
    match bare(e) {
        Expr::Var(var) => Some(*var) == state,
        Expr::Load {
            ty: Scalar::I32 | Scalar::U32,
            addr,
            offset,
        } => *offset == STATE && matches!(&**addr, Expr::Var(var) if *var == THIS),
        _ => false,
    }
}

/// The statement of an entry that reads the state into a variable, and the variable.
fn state_read(entry: &[Stmt]) -> Option<(usize, Var)> {
    entry.iter().enumerate().find_map(|(at, stmt)| match stmt {
        Stmt::Assign { target, value } if super::framed(*target) && reads_state(value, None) => {
            Some((at, *target))
        }
        _ => None,
    })
}

/// The state a test names, and whether the test holds where the state is that one.
fn state_test(cond: &Expr, state: Option<Var>) -> Option<(i32, bool)> {
    let (mut e, mut holds) = (cond, true);
    loop {
        match e {
            Expr::Truth(inner) => e = &**inner,
            Expr::Unary {
                op: UnOp::Not,
                e: inner,
            } => {
                holds = !holds;
                e = &**inner;
            }
            Expr::Binary {
                op: op @ (BinOp::Eq | BinOp::Ne),
                l,
                r,
                ..
            } => {
                // ⚠ A state is 0 to n: a constant past `i32::MAX` is no state however the test widens it.
                let named = i32::try_from(constant(r)?.bits).ok()?;
                let is = holds == (*op == BinOp::Eq);
                return reads_state(l, state).then_some((named, is));
            }
            other => return reads_state(other, state).then_some((0, !holds)),
        }
    }
}

/// Whether the test a block ends in reads the state.
fn tests_state(term: &Terminator, state: Option<Var>) -> bool {
    let (Terminator::Branch { cond: e, .. } | Terminator::Switch { value: e, .. }) = term else {
        return false;
    };
    let mut reads = false;
    e.walk(&mut |node| reads |= reads_state(node, state));
    reads
}

/// Whether a statement stores state `k` into the object.
fn stores_state(stmt: &Stmt, mut k: impl FnMut(i32) -> bool) -> bool {
    matches!(
        stmt,
        Stmt::Store { kind: StoreKind::I32, addr: Expr::Var(var), offset, value }
            if *var == THIS && *offset == STATE && constant(value).is_some_and(|c| k(c.bits as i32))
    )
}

/// The constant a block hands back, where it hands one back.
fn handed(block: &Block) -> Option<u64> {
    match &block.term {
        Terminator::Return(Some(e)) => constant(e).map(|c| c.bits),
        _ => None,
    }
}

/// The tests of the state from the entry on, the block each state goes to, and the block the last test's other way leads to.
type Chain = (Vec<BlockId>, BTreeMap<i32, BlockId>, BlockId);

/// Reads the tests of the state from the entry on: a chain where each test's other way leads to the next.
fn dispatch(
    blocks: &[Block],
    preds: &[Vec<BlockId>],
    state: Option<Var>,
) -> Result<Chain, Refused> {
    let mut tests = Vec::new();
    let mut named: BTreeMap<i32, BlockId> = BTreeMap::new();
    let mut at = ENTRY;
    for _ in 0..blocks.len() {
        tests.push(at);
        let miss = match &blocks[at].term {
            Terminator::Branch { cond, then, els } => {
                let (k, holds) = state_test(cond, state).ok_or(Refused::Dispatch)?;
                let (hit, miss) = match holds {
                    true => (*then, *els),
                    false => (*els, *then),
                };
                if named.insert(k, hit).is_some() {
                    return Err(Refused::States);
                }
                miss
            }
            Terminator::Switch {
                value,
                cases,
                default,
            } if reads_state(value, state) => {
                for (k, to) in cases.iter().filter(|(_, to)| to != default) {
                    let k = i32::try_from(*k).map_err(|_| Refused::States)?;
                    if named.insert(k, *to).is_some() {
                        return Err(Refused::States);
                    }
                }
                *default
            }
            _ => return Err(Refused::Dispatch),
        };
        let link = miss != ENTRY
            && blocks[miss].stmts.is_empty()
            && preds[miss] == [at]
            && tests_state(&blocks[miss].term, state);
        if !link {
            return Ok((tests, named, miss));
        }
        at = miss;
    }
    Err(Refused::Dispatch)
}

/// Proves the whole enumerator, reading the blocks and changing none.
fn proved(
    f: &cfg::Function,
    state: Option<Var>,
    known: &frame::Known<'_>,
) -> Result<Plan, Refused> {
    let cfg = &f.cfg;
    let blocks = cfg.blocks.as_slice();
    let preds = predecessors(blocks);
    let reach = Reach {
        pointer: THIS,
        storage: None,
        state,
    };
    if !preds[ENTRY].is_empty() || !entry_reads(&blocks[ENTRY].stmts, reach) {
        return Err(Refused::Entry);
    }
    let (tests, named, miss) = dispatch(blocks, &preds, state)?;
    let n = named.len();
    let counted = named.keys().zip(0i32..).all(|(k, at)| *k == at);
    let start = *named.get(&0).ok_or(Refused::States)?;
    let mut apart = BTreeSet::new();
    let own = named.values().all(|to| {
        !tests.contains(to)
            && *to != miss
            && apart.insert(*to)
            && preds[*to].len() == 1
            && tests.contains(&preds[*to][0])
    });
    if !counted || !own {
        return Err(Refused::States);
    }
    // A first call starts running; a later one may go on inside a `try`, in a state of its own.
    let runs = |b: BlockId, guarded: bool| {
        (blocks[b].stmts.first())
            .is_some_and(|first| stores_state(first, |k| k == RUNNING || (guarded && k <= GUARDED)))
    };
    if !named.iter().all(|(k, to)| runs(*to, *k > 0)) {
        return Err(Refused::Running);
    }
    if !(blocks[miss].stmts.is_empty() && handed(&blocks[miss]) == Some(0)) {
        return Err(Refused::Leave);
    }

    // Every way out: a yield handing back `true`, or `false`.
    let mut suspends: BTreeMap<i32, BlockId> = BTreeMap::new();
    let mut current: Option<(u32, u32)> = None;
    let reached = cfg.reachable();
    for (b, block) in blocks.iter().enumerate() {
        if !reached[b] {
            continue;
        }
        match (&block.term, handed(block)) {
            (Terminator::Return(_), Some(0)) => {}
            (Terminator::Return(_), Some(1)) => {
                let (k, at) = yielded(block, state).ok_or(Refused::Yield)?;
                let first = named.values().any(|to| *to == b);
                if block.stmts.len() < 2 + usize::from(first)
                    || *current.get_or_insert(at) != at
                    || suspends.insert(k, b).is_some()
                {
                    return Err(Refused::Yield);
                }
            }
            (Terminator::Return(_), _) => return Err(Refused::Leave),
            _ => {}
        }
    }
    let points: Vec<Point> = (1..n)
        .map(|k| {
            let k = i32::try_from(k).map_err(|_| Refused::States)?;
            let suspend = *suspends.get(&k).ok_or(Refused::States)?;
            let resume = *named.get(&k).ok_or(Refused::States)?;
            Ok(Point { suspend, resume })
        })
        .collect::<Result<_, Refused>>()?;
    if suspends.len() != points.len() || points.iter().any(|p| p.suspend == p.resume) {
        return Err(Refused::States);
    }

    let mut gone = vec![false; blocks.len()];
    for b in tests.iter().copied().skip(1) {
        gone[b] = true;
    }
    // The block the dispatch hands back `false` in stays where a way of the body goes there too.
    if preds[miss].iter().all(|from| tests.contains(from)) {
        gone[miss] = true;
    }
    for (b, reached) in reached.iter().enumerate() {
        gone[b] |= !reached;
    }
    let sites: Vec<Site> = (points.iter())
        .map(|p| Site {
            test: p.suspend,
            on: p.resume,
            suspend: p.suspend,
            first: None,
            resume: p.resume,
            kept: None,
            kept_cells: Vec::new(),
            restored_store: None,
            fetch: false,
        })
        .collect();
    if !frame::holds(cfg, &sites, reach, 0, state, true, known) {
        return Err(Refused::Frame);
    }
    let Terminator::Return(Some(refused)) = blocks[miss].term.clone() else {
        return Err(Refused::Leave);
    };
    Ok(Plan {
        tests,
        start,
        points,
        miss,
        refused,
        gone,
        current: current.ok_or(Refused::Yield)?,
    })
}

/// The state a yield stores, and the field it keeps the value in with the bytes it stores: the block's last two statements store the value and then the state.
fn yielded(block: &Block, state: Option<Var>) -> Option<(i32, (u32, u32))> {
    let (var, offset, value, bytes) = match block.stmts.as_slice() {
        [.., Stmt::Store {
            kind,
            addr: Expr::Var(var),
            offset,
            value,
        }, _] => (var, offset, value, kind.bytes()),
        [.., Stmt::StoreBytes {
            addr: Expr::Var(var),
            offset,
            value,
            bytes,
        }, _] => (var, offset, value, *bytes),
        _ => return None,
    };
    let last = block.stmts.last()?;
    let mut k = None;
    let stored = stores_state(last, |at| {
        k = Some(at);
        at > 0
    });
    let mut reads = false;
    value.walk(&mut |e| reads |= reads_state(e, state));
    (stored && *var == THIS && *offset >= PAST && !reads).then_some((k?, (*offset, bytes)))
}

/// Takes the pieces of a proved enumerator out of the blocks, a call standing where each stood; `None` where a block is not what the proof took it for.
// ⚠ On `None` the blocks are half taken apart: the caller puts back the copy it kept.
fn take_out(blocks: &mut Vec<Block>, plan: &Plan, read: Option<usize>) -> Option<Machine> {
    let mut pieces: Vec<tree::Stmt> = Vec::new();
    let mut put = |stmts: &mut Vec<Stmt>, at: usize, piece: Sugar| {
        stmts.insert(at, stand_in(pieces.len()));
        pieces.push(tree::Stmt::Sugar(Box::new(piece)));
    };
    // A state goes on at a label of its own offset, else of a number no block is numbered by.
    let labels: BTreeMap<BlockId, Label> = (plan.points.iter().zip(0u32..))
        .map(|(p, k)| {
            let at = blocks[p.resume].at;
            (p.resume, at.map_or(Label::Block(u32::MAX - k), Label::At))
        })
        .collect();

    // The entry: the read of the state where it stood, and the tests of it where the entry ends.
    if let Some(read) = read {
        let entry = &mut blocks[ENTRY].stmts;
        if read >= entry.len() {
            return None;
        }
        let stmt = entry.remove(read);
        put(entry, read, Sugar::Hidden(vec![tree::Stmt::Simple(stmt)]));
    }
    let mut tested = BTreeMap::new();
    for b in &plan.tests {
        let term = std::mem::replace(&mut blocks[*b].term, Terminator::Jump(plan.start));
        tested.insert(*b, term);
    }
    let tests = dispatched(&mut tested, ENTRY, plan, &labels, 0)?;
    let at = blocks[ENTRY].stmts.len();
    put(&mut blocks[ENTRY].stmts, at, Sugar::Hidden(tests));

    // Each yield: the value and the state stored, control handed back, and where the next call goes on.
    for p in &plan.points {
        let resumed = *labels.get(&p.resume)?;
        let stmts = &mut blocks[p.suspend].stmts;
        let stored = stmts.pop()?;
        let value = stmts.pop()?;
        let back = std::mem::replace(&mut blocks[p.suspend].term, Terminator::Jump(p.resume));
        let Terminator::Return(handed) = back else {
            return None;
        };
        let running = blocks[p.resume].stmts.first()?.clone();
        let piece = Sugar::Yield {
            value: vec![value],
            suspend: vec![tree::Stmt::Simple(stored), tree::Stmt::Return(handed)],
            resumed,
            resume: vec![tree::Stmt::Simple(running)],
        };
        let at = blocks[p.suspend].stmts.len();
        put(&mut blocks[p.suspend].stmts, at, piece);
    }
    // ⚠ After the yields: a block a state goes on in may itself end in a yield, whose statements are read from its end.
    // Its label is the piece's now: the block is reached from the yield alone.
    for p in &plan.points {
        blocks[p.resume].at = None;
        let stmts = &mut blocks[p.resume].stmts;
        if stmts.is_empty() {
            return None;
        }
        stmts.remove(0);
    }
    let stmts = &mut blocks[plan.start].stmts;
    if stmts.is_empty() {
        return None;
    }
    let running = stmts.remove(0);
    put(stmts, 0, Sugar::Hidden(vec![tree::Stmt::Simple(running)]));
    // The state a `try` stores as it is entered or left, where the body stands.
    for (b, block) in blocks.iter_mut().enumerate() {
        if plan.gone[b] {
            continue;
        }
        let mut at = 0;
        while at < block.stmts.len() {
            let guards = stores_state(&block.stmts[at], |k| k == RUNNING || k <= GUARDED);
            if guards {
                let stmt = block.stmts.remove(at);
                put(
                    &mut block.stmts,
                    at,
                    Sugar::Hidden(vec![tree::Stmt::Simple(stmt)]),
                );
            }
            at += 1;
        }
    }

    // What is left, renumbered: nothing left jumps to a block that goes.
    let mut renumbered = vec![usize::MAX; blocks.len()];
    let mut kept = 0;
    for (b, gone) in plan.gone.iter().enumerate() {
        if !gone {
            renumbered[b] = kept;
            kept += 1;
        }
    }
    let all = std::mem::take(blocks);
    for (mut block, gone) in all.into_iter().zip(&plan.gone) {
        if !gone {
            block.term.retarget(|to| renumbered[to]);
            blocks.push(block);
        }
    }
    Some(Machine {
        pieces,
        kick: None,
        yields: true,
    })
}

/// The tests of the state block `at` ends in, as statements: a state's own block is a jump to its label, the first call's block what follows, the block that hands back `false` a `return`.
fn dispatched(
    tested: &mut BTreeMap<BlockId, Terminator>,
    at: BlockId,
    plan: &Plan,
    labels: &BTreeMap<BlockId, Label>,
    depth: usize,
) -> Option<Vec<tree::Stmt>> {
    if depth > plan.tests.len() {
        return None;
    }
    let term = tested.remove(&at)?;
    let arm = |to: BlockId, tested: &mut BTreeMap<BlockId, Terminator>| {
        if to == plan.start {
            Some(Vec::new())
        } else if let Some(label) = labels.get(&to) {
            Some(vec![tree::Stmt::Goto(*label)])
        } else if to == plan.miss {
            Some(vec![tree::Stmt::Return(Some(plan.refused.clone()))])
        } else if tested.contains_key(&to) {
            dispatched(tested, to, plan, labels, depth + 1)
        } else {
            None
        }
    };
    match term {
        Terminator::Branch { cond, then, els } => {
            let then = arm(then, tested)?;
            let els = arm(els, tested)?;
            Some(vec![tree::Stmt::If { cond, then, els }])
        }
        Terminator::Switch {
            value,
            cases,
            default,
        } => {
            // A case that leads where the first call starts leaves the switch; one of the default's
            // block is left out, as no case runs it.
            let mut arms = Vec::with_capacity(cases.len() + 1);
            let ended = |mut body: Vec<tree::Stmt>| {
                if !matches!(
                    body.last(),
                    Some(tree::Stmt::Goto(_) | tree::Stmt::Return(_))
                ) {
                    body.push(tree::Stmt::Break);
                }
                body
            };
            for (k, to) in cases.into_iter().filter(|(_, to)| *to != default) {
                arms.push(tree::Case {
                    labels: vec![Some(k)],
                    body: ended(arm(to, tested)?),
                });
            }
            arms.push(tree::Case {
                labels: vec![None],
                body: ended(arm(default, tested)?),
            });
            Some(vec![tree::Stmt::Switch { value, cases: arms }])
        }
        _ => None,
    }
}

/// How one statement left in the blocks names the object.
fn fair(stmt: &Stmt, state: Option<Var>) -> bool {
    let mut named = 0usize;
    let mut through = 0usize;
    let mut stated = false;
    let past = |offset: u32, bytes: u32| {
        u64::from(offset) >= u64::from(PAST)
            || u64::from(offset) + u64::from(bytes) <= u64::from(STATE)
    };
    let mut look = |top: &Expr| {
        top.walk(&mut |e| match e {
            Expr::Var(var) => {
                named += usize::from(*var == THIS);
                stated |= Some(*var) == state;
            }
            Expr::AddrOf { var, .. } => stated |= Some(*var) == state || *var == THIS,
            Expr::Load { ty, addr, offset } if matches!(&**addr, Expr::Var(var) if *var == THIS) => {
                through += usize::from(past(*offset, ty.bytes()));
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } if matches!(&**addr, Expr::Var(var) if *var == THIS) => {
                through += usize::from(past(*offset, *bytes));
            }
            Expr::ByteOffset { addr, offset } if matches!(&**addr, Expr::Var(var) if *var == THIS) => {
                through += usize::from(constant(offset).is_some_and(|by| by.bits >= u64::from(PAST)));
            }
            _ => {}
        })
    };
    stmt.each_expr(&mut look);
    // The address a store goes through is a fair mention of its own.
    through += match stmt {
        Stmt::Store {
            kind,
            addr: Expr::Var(THIS),
            offset,
            ..
        } => usize::from(past(*offset, kind.bytes())),
        Stmt::StoreBytes {
            addr: Expr::Var(THIS),
            offset,
            bytes,
            ..
        } => usize::from(past(*offset, *bytes)),
        Stmt::StepI32 {
            addr: Expr::Var(THIS),
            offset,
            ..
        } => usize::from(past(*offset, 4)),
        _ => 0,
    };
    let own = |target: &Var| *target == THIS || Some(*target) == state;
    !stated && named == through && !stmt.targets().iter().any(own)
}

/// Checks what `take_out` left: every piece stands once where the entry reaches it, and nothing left reads the state or hands the object itself on.
fn sound(
    cfg: &cfg::Cfg,
    machine: &Machine,
    state: Option<Var>,
    current: (u32, u32),
) -> Result<(), Refused> {
    let blocks = &cfg.blocks;
    if blocks
        .iter()
        .any(|block| block.term.successors().iter().any(|to| *to >= blocks.len()))
    {
        return Err(Refused::Shared);
    }
    let reached = cfg.reachable();
    let mut stood = vec![0u32; machine.pieces.len()];
    for (block, _) in blocks.iter().zip(&reached).filter(|(_, reached)| **reached) {
        for index in block.stmts.iter().filter_map(piece_of) {
            *stood.get_mut(index).ok_or(Refused::Shared)? += 1;
        }
    }
    if stood.iter().any(|times| *times != 1) {
        return Err(Refused::Shared);
    }
    // A yield's value is worked out in sight.
    let values = (machine.pieces.iter()).filter_map(|piece| match piece {
        tree::Stmt::Sugar(sugar) => match &**sugar {
            Sugar::Yield { value, .. } => match value.as_slice() {
                [Stmt::Store { value, .. } | Stmt::StoreBytes { value, .. }] => {
                    Some(Stmt::Eval(value.clone()))
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    });
    let values: Vec<Stmt> = values.collect();
    let stmts = blocks.iter().flat_map(|block| &block.stmts).chain(&values);
    let tests_fair = blocks
        .iter()
        .filter_map(|block| block.term.expr())
        .all(|test| fair(&Stmt::Eval(test.clone()), state));
    let all = stmts
        .filter(|stmt| piece_of(stmt).is_none())
        .all(|stmt| fair(stmt, state) && !keeps(stmt, current));
    // ⚠ `yield return v` writes no field: what the body reads or writes of the value's field
    // would be read by no visible statement.
    let tests_apart = (blocks.iter())
        .filter_map(|block| block.term.expr())
        .all(|test| !keeps(&Stmt::Eval(test.clone()), current));
    (all && tests_fair && tests_apart)
        .then_some(())
        .ok_or(Refused::StateUse)
}

/// Whether a statement touches a byte of the field a yield keeps its value in, `(offset, bytes)`: a load or a store of it, or an address that may reach it.
fn keeps(stmt: &Stmt, (at, bytes): (u32, u32)) -> bool {
    let (from, to) = (u64::from(at), u64::from(at) + u64::from(bytes));
    let meets = |offset: u32, wide: u64| u64::from(offset) < to && from < u64::from(offset) + wide;
    let this = |e: &Expr| matches!(e, Expr::Var(var) if *var == THIS);
    let mut found = match stmt {
        Stmt::Store {
            kind, addr, offset, ..
        } => this(addr) && meets(*offset, u64::from(kind.bytes())),
        Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            ..
        } => this(addr) && meets(*offset, u64::from(*bytes)),
        Stmt::StepI32 { addr, offset, .. } => this(addr) && meets(*offset, 4),
        _ => false,
    };
    stmt.each_expr(&mut |top| {
        top.walk(&mut |e| match e {
            Expr::Load { ty, addr, offset } if this(addr) => {
                found |= meets(*offset, u64::from(ty.bytes()));
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } if this(addr) => found |= meets(*offset, u64::from(*bytes)),
            // An address below the field's end may be walked on into it.
            Expr::ByteOffset { addr, offset } if this(addr) => {
                found |= constant(offset).is_none_or(|by| by.bits < to);
            }
            _ => {}
        })
    });
    found
}

/// Whether a construct is the `yield break` [`breaks_out`] makes: a `return` of `false` alone.
pub fn breaks(sugar: &Sugar) -> bool {
    matches!(
        sugar,
        Sugar::Yield { value, suspend, resume, .. }
            if value.is_empty()
                && resume.is_empty()
                && matches!(suspend.as_slice(), [tree::Stmt::Return(Some(e))] if constant(e).is_some_and(|c| c.bits == 0))
    )
}

/// Writes each `return` of `false` left in sight in an enumerator's body as a `yield break`, at a label of its own counted down from `spare`; the one the body ends in goes out of sight, as the source ends there.
pub(super) fn breaks_out(body: &mut Vec<tree::Stmt>, spare: &mut u32) {
    let ends = matches!(body.last(), Some(tree::Stmt::Return(Some(e))) if constant(e).is_some_and(|c| c.bits == 0));
    if ends {
        if let Some(last) = body.last_mut() {
            let back = std::mem::replace(last, tree::Stmt::Unreachable);
            *last = tree::Stmt::Sugar(Box::new(Sugar::Hidden(vec![back])));
        }
    }
    // An explicit stack: a body nests as deep as its listing does.
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            let leaves = matches!(&*stmt, tree::Stmt::Return(Some(e)) if constant(e).is_some_and(|c| c.bits == 0));
            if leaves {
                *spare = spare.wrapping_sub(1);
                let back = std::mem::replace(stmt, tree::Stmt::Unreachable);
                *stmt = tree::Stmt::Sugar(Box::new(Sugar::Yield {
                    value: Vec::new(),
                    suspend: vec![back],
                    resumed: Label::Block(*spare),
                    resume: Vec::new(),
                }));
                continue;
            }
            // What the enumerator's own code holds is no way out of the source.
            if matches!(&*stmt, tree::Stmt::Sugar(_)) {
                continue;
            }
            work.extend(tree::nested_mut(stmt));
        }
    }
}

#[cfg(test)]
#[path = "async_await_yield_tests.rs"]
mod tests;
