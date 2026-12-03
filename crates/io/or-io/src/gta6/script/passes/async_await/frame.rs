//! What a frame holds across an await: the check that the one body the awaits are read as reads
//! no variable a resumed call would find empty.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::cfg::{Block, BlockId, Cfg, ENTRY};
use crate::gta6::script::ir::{Callee, Expr, FunctionKey, Stmt, StoreKind, Var};
use crate::gta6::script::passes::forward::flow::{self, Set};
use crate::gta6::script::{Context, Pass};

use super::{constant, framed, unwide, Reach, Site, BUILDER, FIELDS, RUNNING, TASK};

/// The sweeps given to finding what each block may still read of the frame, and the words its sets may take; past either the machine is left as it is.
const LIVE_SWEEPS: usize = 64;
const LIVE_WORDS: usize = 1 << 20;

/// The variables of the frame a block mentions, each with a number; a kick-off's machine, the variable that holds its address and the machines of the calls it makes in line are none.
fn frame_of(
    blocks: &[Block],
    reach: Reach,
    spared: Option<Var>,
    newer: bool,
) -> BTreeMap<Var, usize> {
    let mut frame = BTreeMap::new();
    let machines = match newer {
        true => started(blocks),
        false => BTreeSet::new(),
    };
    let mut note = |var: Var| {
        let own = var == reach.pointer
            || Some(var) == reach.storage
            || Some(var) == spared
            || machines.contains(&var);
        if framed(var) && !own {
            let next = frame.len();
            frame.entry(var).or_insert(next);
        }
    };
    for block in blocks {
        for stmt in &block.stmts {
            stmt.targets().iter().for_each(|var| note(*var));
            stmt.each_expr(&mut |top| {
                top.walk(&mut |e| {
                    if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                        note(*var);
                    }
                });
            });
        }
        if let Some(test) = block.term.expr() {
            test.walk(&mut |e| {
                if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                    note(*var);
                }
            });
        }
    }
    frame
}

/// The variable of the frame `e` points into, and how many bytes in.
fn into_var(e: &Expr) -> Option<(Var, u64)> {
    let mut root = e;
    let mut by = 0u64;
    while let Expr::ByteOffset {
        addr: under,
        offset,
    } = root
    {
        by = by.checked_add(constant(offset)?.bits)?;
        root = &**under;
    }
    match root {
        Expr::AddrOf { var, cell } if framed(*var) => {
            Some((*var, by.checked_add(u64::from(*cell).checked_mul(8)?)?))
        }
        _ => None,
    }
}

/// What one statement does with the machine of a call made in line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// A store or a clear through its address; `running` where it stores the running state, `cleared` where it clears the builder.
    Write {
        running: bool,
        cleared: bool,
    },
    /// A call of a script function it is handed to.
    Start,
    /// A call of a script function handed its builder alone: the start, or the getter of its task after the start.
    Builder,
    /// A read of its builder's task.
    Task,
    Other,
}

/// What `stmt`, which names `var` `named` times, does with it as the machine of a call made in line.
fn use_of(stmt: &Stmt, var: Var, named: usize) -> Use {
    let into = |e: &Expr| into_var(e).filter(|(at, _)| *at == var).map(|(_, by)| by);
    let alone = named == 1;
    // A store into the builder or its task, as a set-up clears the builder.
    let builder = |at: Option<u64>| matches!(at, Some(at) if at == u64::from(BUILDER) || at == u64::from(TASK));
    match stmt {
        Stmt::Store {
            kind,
            addr,
            offset,
            value,
        } if alone => match into(addr) {
            Some(by) => {
                let at = by.checked_add(u64::from(*offset));
                let running = at == Some(0)
                    && *kind == StoreKind::I32
                    && constant(value).is_some_and(|c| c.bits as i32 == RUNNING);
                Use::Write {
                    running,
                    cleared: builder(at),
                }
            }
            None => Use::Other,
        },
        Stmt::ZeroBytes { addr, .. } if alone && into(addr).is_some() => Use::Write {
            running: false,
            cleared: builder(into(addr)),
        },
        Stmt::StoreBytes { addr, offset, .. } if alone && into(addr).is_some() => Use::Write {
            running: false,
            cleared: builder(into(addr).and_then(|by| by.checked_add(u64::from(*offset)))),
        },
        Stmt::StoreF32Slots { addr, .. } if alone && into(addr).is_some() => Use::Write {
            running: false,
            cleared: false,
        },
        Stmt::Eval(call) | Stmt::Assign { value: call, .. } => match unwide(call) {
            Expr::Call {
                callee: Callee::Local { .. } | Callee::Import { .. },
                args,
                ..
            } if args
                .iter()
                .filter(|arg| matches!(into(arg), Some(0) | Some(8)))
                .count()
                == named =>
            {
                match named == 1 && args.iter().any(|arg| into(arg) == Some(u64::from(BUILDER))) {
                    true => Use::Builder,
                    false => Use::Start,
                }
            }
            Expr::Load { addr, offset, .. }
                if alone
                    && into(addr).and_then(|by| by.checked_add(u64::from(*offset)))
                        == Some(u64::from(TASK)) =>
            {
                Use::Task
            }
            _ => Use::Other,
        },
        _ => Use::Other,
    }
}

/// The locals that are only ever the machine of a call made in line: in one block each time, its builder cleared, then each other store, the running state among them, then the call of a script function it is handed to, then its task read.
// ⚠ The one body holds what the call before an await left in the machine where a resumed call
// finds it zero. Every store into the machine is then the set-up of the call that follows it,
// and the step that call starts reads, before it writes them, only what its set-up stores: the
// compiler's own code, as a call written in place of the set-up already takes it to be.
fn started(blocks: &[Block]) -> BTreeSet<Var> {
    /// Where one machine is in its way through a block.
    #[derive(Default)]
    struct Way {
        cleared: bool,
        armed: bool,
        called: bool,
        unread: bool,
    }
    let mut fit: BTreeMap<Var, bool> = BTreeMap::new();
    for block in blocks {
        let mut ways: BTreeMap<Var, Way> = BTreeMap::new();
        for stmt in &block.stmts {
            let mut named: BTreeMap<Var, usize> = BTreeMap::new();
            stmt.each_expr(&mut |top| {
                top.walk(&mut |e| {
                    if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                        *named.entry(*var).or_default() += 1;
                    }
                });
            });
            for var in stmt.targets() {
                *named.entry(*var).or_default() += 1;
            }
            for (var, times) in named {
                if !framed(var) {
                    continue;
                }
                let way = ways.entry(var).or_default();
                let fits = match use_of(stmt, var, times) {
                    // A store before the builder is cleared, or after the call and before its task is read, is no set-up's.
                    Use::Write { running, cleared } => {
                        way.cleared |= cleared;
                        way.armed |= running && way.cleared;
                        way.cleared && !way.unread
                    }
                    // A call handed the builder alone after the start reads the task, as a getter of it does.
                    Use::Builder if way.unread => {
                        way.unread = false;
                        way.called
                    }
                    Use::Start | Use::Builder => {
                        let fits = std::mem::replace(&mut way.armed, false) && !way.unread;
                        way.cleared = false;
                        way.called |= fits;
                        way.unread = true;
                        fits
                    }
                    Use::Task => {
                        way.unread = false;
                        way.called
                    }
                    Use::Other => false,
                };
                *fit.entry(var).or_insert(true) &= fits;
            }
        }
        // ⚠ A set-up left without its call, or a call whose task is not read, where the block ends.
        for (var, way) in ways {
            if way.cleared || way.armed || way.unread {
                fit.insert(var, false);
            }
        }
        if let Some(test) = block.term.expr() {
            test.walk(&mut |e| {
                if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                    fit.insert(*var, false);
                }
            });
        }
    }
    fit.into_iter()
        .filter(|(_, fits)| *fits)
        .map(|(var, _)| var)
        .collect()
}

/// The variable of the frame a statement writes through that variable's own address, and the expression that is the address.
fn own_store(stmt: &Stmt) -> Option<(Var, &Expr)> {
    let (Stmt::Store { addr, .. }
    | Stmt::StoreBytes { addr, .. }
    | Stmt::StoreF32Slots { addr, .. }) = stmt
    else {
        return None;
    };
    let mut root = addr;
    while let Expr::ByteOffset {
        addr: under,
        offset,
    } = root
    {
        constant(offset)?;
        root = &**under;
    }
    match root {
        Expr::AddrOf { var, .. } if framed(*var) => Some((*var, root)),
        _ => None,
    }
}

/// Whether argument `index` of a call (its value seen through any widening) is the address of a variable the callee fills, as an `out` argument: it writes every byte of it before it reads any.
pub(super) type Fills<'a> = &'a dyn Fn(&Expr, usize) -> bool;

/// What the frame check is told: which addresses a call fills, and the bytes of each field the machine's type declares, by offset.
pub(super) struct Known<'a> {
    pub fills: Fills<'a>,
    pub fields: BTreeMap<u32, u32>,
    /// Whether a field no type declares ends where the next field the function reaches starts: `field-refs`.
    pub likely: bool,
}

impl<'a> Known<'a> {
    /// What `project` says of the type the function `key` is a method of.
    pub(super) fn of(fills: Fills<'a>, cx: &Context<'_>, key: FunctionKey) -> Known<'a> {
        let project = cx.project;
        let owner = project.members.get(&key).map(|member| member.owner);
        let declared = owner.and_then(|owner| project.fields.get(&owner));
        let fields = (declared.into_iter().flatten())
            .map(|field| (field.offset, field.bytes))
            .collect();
        Known {
            fills,
            fields,
            likely: cx.options.on(Pass::FieldRefs),
        }
    }
}

/// The variables of the frame whose address is taken only to be handed whole to a call that fills it, as an `out` argument: never stored into through it, nor taken otherwise.
// ⚠ What the callee does is proved, never taken from the form: a call handed an address may read
// through it, and then the one body would read what was written before an await.
fn filled_only(blocks: &[Block], fills: Fills<'_>) -> BTreeSet<Var> {
    let mut handed: BTreeSet<Var> = BTreeSet::new();
    let mut other: BTreeSet<Var> = BTreeSet::new();
    for block in blocks {
        for stmt in &block.stmts {
            let out = handed_out(stmt, fills);
            stmt.each_expr(&mut |top| {
                top.walk(&mut |e| {
                    if let Expr::AddrOf { var, .. } = e {
                        match out.iter().any(|(_, at)| std::ptr::eq(*at, e)) {
                            true => handed.insert(*var),
                            false => other.insert(*var),
                        };
                    }
                })
            });
        }
        if let Some(test) = block.term.expr() {
            let out = handed_in(test, fills);
            test.walk(&mut |e| {
                if let Expr::AddrOf { var, .. } = e {
                    match out.iter().any(|(_, at)| std::ptr::eq(*at, e)) {
                        true => handed.insert(*var),
                        false => other.insert(*var),
                    };
                }
            });
        }
    }
    handed.difference(&other).copied().collect()
}

/// The variables of the frame whose whole address a call in the test `test` is handed as an argument it fills, each with the address; none named otherwise in the test.
fn handed_in<'e>(test: &'e Expr, fills: Fills<'_>) -> Vec<(Var, &'e Expr)> {
    let mut found: Vec<(Var, &Expr)> = Vec::new();
    test.walk(&mut |e| {
        if let Expr::Call { args, .. } = e {
            for (index, arg) in args.iter().enumerate() {
                if let a @ Expr::AddrOf { var, cell: 0 } = unwide(arg) {
                    if framed(*var) && fills(e, index) {
                        found.push((*var, a));
                    }
                }
            }
        }
    });
    let mut mentions: BTreeMap<Var, usize> = BTreeMap::new();
    test.walk(&mut |e| {
        if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
            *mentions.entry(*var).or_default() += 1;
        }
    });
    found.retain(|(var, _)| mentions.get(var) == Some(&1));
    found
}

/// The variables of the frame whose whole address a statement's call is handed as an argument it fills, each with the address; none where the statement also names the variable otherwise.
fn handed_out<'s>(stmt: &'s Stmt, fills: Fills<'_>) -> Vec<(Var, &'s Expr)> {
    let (Stmt::Eval(call) | Stmt::Assign { value: call, .. }) = stmt else {
        return Vec::new();
    };
    let call = unwide(call);
    let Expr::Call { args, .. } = call else {
        return Vec::new();
    };
    let handed: Vec<(Var, &Expr)> = (args.iter().enumerate())
        .filter_map(|(index, arg)| match unwide(arg) {
            e @ Expr::AddrOf { var, cell: 0 } if framed(*var) && fills(call, index) => {
                Some((*var, e))
            }
            _ => None,
        })
        .collect();
    // A variable handed twice, or read beside its address, may be read by what the call is handed.
    let mut mentions: BTreeMap<Var, usize> = BTreeMap::new();
    stmt.each_expr(&mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                *mentions.entry(*var).or_default() += 1;
            }
        })
    });
    let alone = |var: &Var| mentions.get(var) == Some(&1) && !stmt.targets().contains(var);
    handed.into_iter().filter(|(var, _)| alone(var)).collect()
}

/// Whether the one body the awaits are read as holds, after each await, what a resumed call holds there.
// ⚠ A resumed call starts on a new frame: the entry and the resume point run and every other
// variable is zero, where the one body still holds what was written before the await. So no
// variable written on a way to an await may be read after it, but the awaiter the suspend path
// kept and one the entry alone writes. A write is an assignment, a store through the
// variable's own address, or that address handed on, which whatever takes it may write
// through; a clear through the address sets the variable back to what a new frame holds.
// ⚠ What a kick-off's entry does before the step's own reads does not run at a resumed call:
// only a variable those reads set, from statement `cut` of the entry on, is set again there.
// ⚠ `spared` is a variable the one body reads only in tests that go out of sight: the state's,
// where the guards take every read of it.
pub(super) fn holds(
    cfg: &Cfg,
    sites: &[Site],
    reach: Reach,
    cut: usize,
    spared: Option<Var>,
    newer: bool,
    known: &Known<'_>,
) -> bool {
    let fills = known.fills;
    let blocks = &cfg.blocks;
    let frame = frame_of(blocks, reach, spared, newer);
    let n = frame.len();
    if n == 0 {
        return true;
    }
    if blocks.len().saturating_mul(n.div_ceil(64)) > LIVE_WORDS {
        return false;
    }
    let outs = match newer {
        true => filled_only(blocks, fills),
        false => BTreeSet::new(),
    };
    let mut written = vec![0u32; n];
    let none = || vec![Set::new(n); blocks.len()];
    // What each block reads of what it is entered with and what it sets whole; what it leaves written and what it leaves cleared.
    let (mut reads, mut sets, mut made, mut ended) = (none(), none(), none(), none());
    for (b, block) in blocks.iter().enumerate() {
        let (read, set) = (&mut reads[b], &mut sets[b]);
        let (made, ended) = (&mut made[b], &mut ended[b]);
        let mut write = |at: usize, made: &mut Set, ended: &mut Set| {
            written[at] = written[at].saturating_add(1);
            made.insert(at);
            ended.remove(at);
        };
        for stmt in &block.stmts {
            // A clear of a local runs on into the locals after it.
            if let Stmt::ZeroBytes {
                addr: Expr::AddrOf { var, cell: 0 },
                bytes,
            } = stmt
            {
                let last = match var {
                    Var::Local(first) => {
                        Var::Local(first.saturating_add(bytes.div_ceil(8).saturating_sub(1)))
                    }
                    other => *other,
                };
                for (_, at) in frame.range(*var..=last) {
                    set.insert(*at);
                    made.remove(*at);
                    ended.insert(*at);
                }
                continue;
            }
            let stored = own_store(stmt);
            let mut handed = handed_out(stmt, fills);
            handed.retain(|(var, _)| outs.contains(var));
            let mut named: Vec<(Var, bool)> = Vec::new();
            stmt.each_expr(&mut |top| {
                top.walk(&mut |e| match e {
                    Expr::Var(var) => named.push((*var, false)),
                    // The address a store goes through reads nothing of what it stores into.
                    Expr::AddrOf { .. }
                        if stored.is_some_and(|(_, root)| std::ptr::eq(root, e)) => {}
                    Expr::AddrOf { .. } if handed.iter().any(|(_, at)| std::ptr::eq(*at, e)) => {}
                    Expr::AddrOf { var, .. } => named.push((*var, true)),
                    _ => {}
                });
            });
            for (var, by_address) in named {
                if let Some(at) = frame.get(&var) {
                    if !set.has(*at) {
                        read.insert(*at);
                    }
                    if by_address {
                        write(*at, made, ended);
                    }
                }
            }
            // The address handed to a call that fills it reads nothing of what the variable held.
            for (var, _) in handed {
                if let Some(at) = frame.get(&var) {
                    set.insert(*at);
                    write(*at, made, ended);
                }
            }
            if let Some(at) = stored.and_then(|(var, _)| frame.get(&var)) {
                write(*at, made, ended);
            }
            for var in stmt.targets() {
                if let Some(at) = frame.get(var) {
                    set.insert(*at);
                    write(*at, made, ended);
                }
            }
        }
        if let Some(test) = block.term.expr() {
            // ⚠ A call in a test may not run, as the right of a `&&`: what it fills is read by
            // nothing, and set by nothing either.
            let mut handed = handed_in(test, fills);
            handed.retain(|(var, _)| outs.contains(var));
            test.walk(&mut |e| {
                if handed.iter().any(|(_, at)| std::ptr::eq(*at, e)) {
                    return;
                }
                let (var, by_address) = match e {
                    Expr::Var(var) => (var, false),
                    Expr::AddrOf { var, .. } => (var, true),
                    _ => return,
                };
                if let Some(at) = frame.get(var) {
                    if !set.has(*at) {
                        read.insert(*at);
                    }
                    if by_address {
                        write(*at, made, ended);
                    }
                }
            });
        }
    }
    // ⚠ The entry runs again at each resumed call and once in the one body: a variable it sets is
    // the same in both only where what it reads, the machine's fields, nothing writes between.
    let suspends: BTreeSet<BlockId> = sites.iter().flat_map(Site::leaving).collect();
    let changed = written_fields(blocks, reach, &suspends, (&known.fields, known.likely));
    let mut reread = Set::new(n);
    for stmt in blocks[ENTRY].stmts.iter().skip(cut) {
        let Stmt::Assign { target, value } = stmt else {
            continue;
        };
        let steady = fields_read(value, reach).is_some_and(|runs| {
            (runs.iter()).all(|(a, b)| changed.iter().all(|(c, d)| b <= c || d <= a))
        });
        if let Some(at) = frame.get(target).filter(|_| steady) {
            reread.insert(*at);
        }
    }
    // What a block may read of what it is entered with: its own reads, and those of what follows that it does not set first.
    let mut live = vec![Set::new(n); blocks.len()];
    let mut settled = false;
    for _ in 0..LIVE_SWEEPS {
        let mut changed = false;
        for b in (0..blocks.len()).rev() {
            let mut entered = Set::new(n);
            for to in blocks[b].term.successors() {
                if let Some(next) = live.get(to) {
                    entered.add(next);
                }
            }
            entered.without(&sets[b]);
            entered.add(&reads[b]);
            if entered != live[b] {
                live[b] = entered;
                changed = true;
            }
        }
        if !changed {
            settled = true;
            break;
        }
    }
    // What may have been written on some way to each block, and not cleared since.
    let Some(before) = flow::entering(cfg, n, (&made[..], &ended[..]), &Set::new(n), false) else {
        return false;
    };
    settled
        && sites.iter().all(|site| {
            let mut held = before[site.test].clone();
            held.without(&ended[site.test]);
            held.add(&made[site.test]);
            frame.iter().all(|(var, at)| {
                let entered = reread.has(*at) && written[*at] == 1;
                let fine = !live[site.on].has(*at)
                    || match sets[site.resume].has(*at) || site.restored_store == Some(*var) {
                        // ⚠ What the resume point sets is hidden in the one body: only the awaiter is the same there.
                        true => site.restores(*var),
                        false => entered || !held.has(*at),
                    };
                if !fine {
                    tracing::debug!(var = ?var, resumed = site.resume, set_there = sets[site.resume].has(*at), "a variable of the frame lives across an await");
                }
                fine
            })
        })
}

/// The bytes from the machine's start `e` points at, where it is the machine's address with constant offsets added (`Some(None)` where one is not constant); `None` where it is no address into the machine.
fn machine_offset(e: &Expr, reach: Reach) -> Option<Option<u64>> {
    let mut at = Some(0u64);
    let mut root = e;
    while let Expr::ByteOffset { addr, offset } = root {
        at = at
            .zip(constant(offset))
            .and_then(|(at, by)| at.checked_add(by.bits));
        root = &**addr;
    }
    machine_at(root, reach).then_some(at)
}

/// Whether `e` is the machine's address: the variable that holds it, or the address of the local a kick-off keeps it in.
fn machine_at(e: &Expr, reach: Reach) -> bool {
    match e {
        Expr::Var(var) => *var == reach.pointer,
        Expr::AddrOf { var, cell: 0 } => Some(*var) == reach.storage,
        _ => false,
    }
}

/// The bytes of the machine `value` reads, as runs from its start, where it reads nothing but the machine's fields and constants.
fn fields_read(value: &Expr, reach: Reach) -> Option<Vec<(u64, u64)>> {
    fn go(e: &Expr, reach: Reach, runs: &mut Vec<(u64, u64)>) -> bool {
        match e {
            Expr::Const(_) => true,
            Expr::Cast { e, .. } | Expr::Truth(e) | Expr::Unary { e, .. } => go(e, reach, runs),
            Expr::Binary { l, r, .. } => go(l, reach, runs) && go(r, reach, runs),
            Expr::Load { ty, addr, offset } if machine_at(addr, reach) => {
                let from = u64::from(*offset);
                runs.push((from, from + u64::from(ty.bytes())));
                true
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } if machine_at(addr, reach) => {
                let from = u64::from(*offset);
                runs.push((from, from + u64::from(*bytes)));
                true
            }
            _ => false,
        }
    }
    let mut runs = Vec::new();
    go(value, reach, &mut runs).then_some(runs)
}

/// The bytes of the machine the blocks may write, as runs from its start: each store through its address, and from each address of a field handed on, every byte past it.
// ⚠ The machine handed whole, or a field's address handed on, may be written through anywhere,
// but for two things the compiler's code does: an address into the builder is a reference to the
// builder, a value of its own, and reaches nothing past it; and a suspend path hands the builder the
// machine to keep, which writes nothing of it.
fn written_fields(
    blocks: &[Block],
    reach: Reach,
    suspends: &BTreeSet<BlockId>,
    (fields, likely): (&BTreeMap<u32, u32>, bool),
) -> Vec<(u64, u64)> {
    const ALL: u64 = u64::MAX;
    let mut runs: Vec<(u64, u64)> = Vec::new();
    let starts = match likely {
        true => field_starts(blocks, reach, fields),
        false => fields.keys().map(|at| u64::from(*at)).collect(),
    };
    // The bytes a store or a step reaches through an address: from the field on.
    let stored = |addr: &Expr, offset: u32, bytes: u64| -> Option<(u64, u64)> {
        match machine_offset(addr, reach)? {
            Some(by) => {
                let start = by.saturating_add(u64::from(offset));
                Some((start, start.saturating_add(bytes)))
            }
            None => Some((0, ALL)),
        }
    };
    for (b, block) in blocks.iter().enumerate() {
        let leaving = suspends.contains(&b);
        for stmt in &block.stmts {
            let target = match stmt {
                Stmt::Store {
                    kind, addr, offset, ..
                } => Some((addr, stored(addr, *offset, u64::from(kind.bytes())))),
                Stmt::StoreBytes {
                    addr,
                    offset,
                    bytes,
                    ..
                } => Some((addr, stored(addr, *offset, u64::from(*bytes)))),
                Stmt::StepI32 { addr, offset, .. } => Some((addr, stored(addr, *offset, 4))),
                Stmt::ZeroBytes { addr, bytes } => Some((addr, stored(addr, 0, u64::from(*bytes)))),
                Stmt::StoreF32Slots { addr, offset, .. } => {
                    Some((addr, stored(addr, *offset, ALL)))
                }
                _ => None,
            };
            // The addresses of the machine read as what they reach: a field read, a store's, a field's handed on.
            let mut fair: Vec<*const Expr> = Vec::new();
            if let Some((addr, Some(run))) = target {
                runs.push(run);
                fair.push(addr);
            }
            let mut seen = Seen {
                reach,
                leaving,
                fields,
                starts: &starts,
                likely,
                fair,
                args: Vec::new(),
            };
            stmt.each_expr(&mut |top| seen.handed_on(top, &mut runs));
        }
        if let Some(test) = block.term.expr() {
            let mut seen = Seen {
                reach,
                leaving,
                fields,
                starts: &starts,
                likely,
                fair: Vec::new(),
                args: Vec::new(),
            };
            seen.handed_on(test, &mut runs);
        }
    }
    runs
}

/// The offsets at which a field of the machine starts: each `fields` declares, and each the blocks load, store or take the address of.
fn field_starts(blocks: &[Block], reach: Reach, fields: &BTreeMap<u32, u32>) -> BTreeSet<u64> {
    let mut starts: BTreeSet<u64> = fields.keys().map(|at| u64::from(*at)).collect();
    let note = |e: &Expr, starts: &mut BTreeSet<u64>| match e {
        Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. } => {
            if let Some(Some(by)) = machine_offset(addr, reach) {
                starts.insert(by.saturating_add(u64::from(*offset)));
            }
        }
        Expr::ByteOffset { .. } => starts.extend(machine_offset(e, reach).flatten()),
        _ => {}
    };
    for block in blocks {
        for stmt in &block.stmts {
            if let Stmt::Store { addr, offset, .. }
            | Stmt::StoreBytes { addr, offset, .. }
            | Stmt::StoreF32Slots { addr, offset, .. }
            | Stmt::StepI32 { addr, offset, .. } = stmt
            {
                if let Some(Some(by)) = machine_offset(addr, reach) {
                    starts.insert(by.saturating_add(u64::from(*offset)));
                }
            }
            stmt.each_expr(&mut |top| top.walk(&mut |e| note(e, &mut starts)));
        }
        if let Some(test) = block.term.expr() {
            test.walk(&mut |e| note(e, &mut starts));
        }
    }
    starts
}

/// What [`written_fields`] reads one statement or test with.
struct Seen<'a> {
    reach: Reach,
    /// Whether it stands on a suspend path.
    leaving: bool,
    fields: &'a BTreeMap<u32, u32>,
    /// Where a field of the machine starts: each the type declares, and under `field-refs` each the function reaches.
    starts: &'a BTreeSet<u64>,
    likely: bool,
    /// The addresses of the machine read as what they reach: a field read, a store's, a field's handed on.
    fair: Vec<*const Expr>,
    /// The arguments of the calls met.
    args: Vec<*const Expr>,
}

impl Seen<'_> {
    /// Notes in `runs` what `top` may write of the machine by an address it hands on: a field's handed to a call, that field; any other, every byte past it; the machine's own, every byte.
    // ⚠ A reference to a field reaches that field alone: a call handed one may write it and no other.
    // The machine's fields do not overlap, so the field ends where the type declares it to, else
    // where the next field the function reaches starts.
    fn handed_on(&mut self, top: &Expr, runs: &mut Vec<(u64, u64)>) {
        const ALL: u64 = u64::MAX;
        let reach = self.reach;
        top.walk(&mut |e| match e {
            Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => self.fair.push(&**addr),
            Expr::Call { args, .. } => {
                self.args.extend(args.iter().map(|arg| arg as *const Expr));
                // What a suspend path hands a call to keep.
                if self.leaving {
                    let kept = args.iter().filter(|arg| machine_at(arg, reach));
                    self.fair.extend(kept.map(|arg| arg as *const Expr));
                }
            }
            // ⚠ An address worked out from another is read as the outermost: what reaches it is fair.
            Expr::ByteOffset { addr, .. } => {
                let fair = self.fair.iter().any(|held| std::ptr::eq(*held, e));
                let Some(at) = machine_offset(e, reach) else {
                    if fair {
                        self.fair.push(&**addr);
                    }
                    return;
                };
                self.fair.push(&**addr);
                if fair {
                    return;
                }
                let builder =
                    at.is_some_and(|at| (u64::from(BUILDER)..u64::from(FIELDS)).contains(&at));
                let argument = self.args.iter().any(|held| std::ptr::eq(*held, e));
                let declared = (at.and_then(|at| u32::try_from(at).ok()))
                    .and_then(|at| self.fields.get(&at))
                    .map(|bytes| u64::from(*bytes));
                // ⚠ The next declared field bounds a declared one; one no type declares is bounded only
                // where `field-refs` takes what the function reaches for the fields.
                let end = at.and_then(|at| match declared {
                    Some(bytes) => Some(at + bytes),
                    None => self
                        .starts
                        .range(at + 1..)
                        .next()
                        .copied()
                        .filter(|_| self.likely),
                });
                runs.push(match (at, builder, end.filter(|_| argument)) {
                    (Some(at), true, _) => (at, u64::from(FIELDS)),
                    (Some(at), false, Some(end)) => (at, end),
                    (Some(at), false, None) => (at, ALL),
                    (None, ..) => (0, ALL),
                });
            }
            e if machine_at(e, reach) && !self.fair.iter().any(|held| std::ptr::eq(*held, e)) => {
                runs.push((0, ALL));
            }
            _ => {}
        });
    }
}
