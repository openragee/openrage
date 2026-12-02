//! An `async` method whose kick-off the compiler wrote in line where the method is called: each
//! such call read as the call of the method, `S(a, b)`, and the step function `S` written as that
//! method, its parameters the fields each call copies a value into.

// A call is the statements that make a machine in a local (its builder cleared, a value copied
// into each field the method takes, the running state stored), the call of the step function
// or of a start function that only calls it, and the statement after them that reads the
// builder's task, where one does. The statements go out of sight and the task is read as the
// call; the step function's copy takes the fields as its parameters (`hoist`).
//
// ⚠ A step function is written so only where every way to it is a call read so: a call left as
// it was would hand it the machine's address, which the method written takes no more.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::class::{Class, ClassKind, Field, Method, Role, Unit};
use crate::gta6::script::ir::{
    Callee, Expr, FunctionKey, Stmt, StoreKind, TypeKey, Var, FUNCTION_OFFSET,
};
use crate::gta6::script::print;
use crate::gta6::script::project::outside::AsyncMethod;
use crate::gta6::script::tree::{self, Sugar};
use crate::gta6::script::{Context, Pass};

use super::hoist::{self, Hoisted, Machine};
use super::kick::{self, asked_of_builder, blank, compilers_own, simple_of, started};
use super::place::awaiter;
use super::{field_read, place, rooted, unwide, Base, Held, Reach, BUILDER, FIELDS, RUNNING, TASK};

#[path = "async_await_across.rs"]
mod across;
#[path = "async_await_twin.rs"]
mod twin;
pub use across::{
    across, agreed, iterators_unseen, twins, unlifted_names, Across, Calls, Candidate, Kicked,
    Seen, Unlifted,
};
pub use twin::twins_of;

/// The statements before a call that its set-up is looked for in.
const RUN: usize = 64;
/// A parameter no function has: what a set-up that hands its machine's address in place keeps it in.
const UNHELD: Var = Var::Param(u32::MAX);

/// One call of an `async` method whose kick-off was written in line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Site {
    /// Where the set-up starts and where the call stands, in their list.
    from: usize,
    call: usize,
    /// The local the machine is made in.
    storage: Var,
    /// The step function, and the start function called in its place where one is.
    step: FunctionKey,
    start: Option<FunctionKey>,
    /// What the call calls.
    callee: Callee,
    /// The fields a value is copied into, in the order the set-up copies them.
    given: Vec<(u32, Expr)>,
    /// How many bytes the set-up copies into each field it copies into.
    widths: BTreeMap<u32, u32>,
    /// What the statement after the call reads the builder's task by, where it reads it.
    task: Option<Expr>,
    /// The variables the set-up gives an address of the machine.
    pointers: BTreeSet<Var>,
    /// The set-up and the call.
    run: Vec<Stmt>,
    /// The cells of the frame the function holding it takes no address into.
    unreached: Unreached,
    /// Whether this site's machine local is used at most once, outside loops and jumps, so every uncopied field starts zero.
    fresh: bool,
}

/// The cells of a function's frame no address its body takes reaches: the locals and the parameters below the lowest of each whose cell it takes an address of, but the address of a machine its body makes in line.
// ⚠ A call handed an address may write through it any cell from there on. A machine's address
// is handed to its step and its builder's calls alone, and reaches the machine's own cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unreached {
    locals: u32,
    params: u32,
}

impl Unreached {
    fn of(body: &[tree::Stmt]) -> Unreached {
        let mut machines: BTreeSet<Var> = BTreeSet::new();
        tree::each_simple(body, &mut |stmt| machines.extend(clears_builder(stmt)));
        let mut below = Unreached {
            locals: u32::MAX,
            params: u32::MAX,
        };
        let note = |e: &Expr, below: &mut Unreached, apart: &BTreeSet<Var>| {
            e.walk(&mut |e| match e {
                Expr::AddrOf { var, .. } if apart.contains(var) => {}
                Expr::AddrOf {
                    var: Var::Local(n), ..
                } => below.locals = below.locals.min(*n),
                Expr::AddrOf {
                    var: Var::Param(n), ..
                } => below.params = below.params.min(*n),
                _ => {}
            });
        };
        tree::each_expr(body, &mut |top| note(top, &mut below, &machines));
        // ⚠ A machine's address stored anywhere may be written through by whatever reads it there.
        let none = BTreeSet::new();
        tree::each_simple(body, &mut |stmt| {
            if let Stmt::Store { value, .. } | Stmt::StoreBytes { value, .. } = stmt {
                note(value, &mut below, &none);
            }
        });
        below
    }
}

impl Site {
    /// Every variable the call's statements hold the machine by.
    fn vars(&self) -> BTreeSet<Var> {
        let mut vars = self.pointers.clone();
        vars.insert(self.storage);
        vars
    }
}

/// Whether `e`, under any reading, is zero cells alone.
fn zeros(e: &Expr) -> bool {
    blank(e, &BTreeSet::new())
}

/// Calls `f` on each variable `e` names or takes the address of.
fn each_named(e: &Expr, f: &mut impl FnMut(Var)) {
    e.walk(&mut |node| {
        if let Expr::Var(var) | Expr::AddrOf { var, .. } = node {
            f(*var);
        }
    });
}

/// How often `stmt` names each variable of `vars`, its targets included.
fn named_in(stmt: &Stmt, vars: &BTreeSet<Var>, counts: &mut BTreeMap<Var, usize>) {
    for target in stmt.targets() {
        if vars.contains(target) {
            *counts.entry(*target).or_default() += 1;
        }
    }
    stmt.each_expr(&mut |top| {
        each_named(top, &mut |var| {
            if vars.contains(&var) {
                *counts.entry(var).or_default() += 1;
            }
        });
    });
}

/// Reads the set-up `run` makes a machine in `storage` with: the fields it copies a value into, in order, and the variables it gives the machine's address; `None` where it does more.
/// What a set-up copies into its machine's fields: each field with its value, in order, and each with the bytes copied.
type Copied = (Vec<(u32, Expr)>, BTreeMap<u32, u32>);

fn set_up(run: &[&Stmt], storage: Var) -> Option<(Copied, BTreeSet<Var>, Held)> {
    let reach = Reach {
        pointer: UNHELD,
        storage: Some(storage),
        state: None,
    };
    let mut held = Held::of(reach);
    let mut given: Vec<(u32, Expr)> = Vec::new();
    let mut widths: BTreeMap<u32, u32> = BTreeMap::new();
    let mut pointers: BTreeSet<Var> = BTreeSet::new();
    let (mut running, mut cleared) = (0u32, false);
    for stmt in run {
        let mut machine = pointers.clone();
        machine.insert(storage);
        let mentions = |e: &Expr| {
            let mut seen = false;
            each_named(e, &mut |var| seen |= machine.contains(&var));
            seen
        };
        match stmt {
            Stmt::Assign { target, value } if super::framed(*target) && *target != storage => {
                let root = rooted(value, &held)?;
                held.vars.insert(*target, root);
                pointers.insert(*target);
            }
            Stmt::ZeroBytes { addr, bytes } => {
                if place(addr, 0, &held)? != (Base::Machine, BUILDER) || *bytes != FIELDS - BUILDER
                {
                    return None;
                }
                cleared = true;
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                value,
            } => match place(addr, *offset, &held)? {
                (Base::Machine, BUILDER) if *bytes == FIELDS - BUILDER && zeros(value) => {
                    cleared = true;
                }
                (Base::Machine, at) if at >= FIELDS && !mentions(value) => {
                    if given.iter().any(|(had, _)| *had == at) {
                        return None;
                    }
                    given.push((at, value.clone()));
                    widths.insert(at, *bytes);
                }
                _ => return None,
            },
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } => match place(addr, *offset, &held)? {
                (Base::Machine, 0) => {
                    let runs = super::constant(value).is_some_and(|c| c.bits as i32 == RUNNING);
                    if *kind != StoreKind::I32 || !runs {
                        return None;
                    }
                    running += 1;
                }
                (Base::Machine, BUILDER | TASK) if kind.bytes() == 8 && zeros(value) => {
                    cleared = true;
                }
                (Base::Machine, at) if at >= FIELDS && !mentions(value) => {
                    if given.iter().any(|(had, _)| *had == at) {
                        return None;
                    }
                    given.push((at, value.clone()));
                    widths.insert(at, kind.bytes());
                }
                _ => return None,
            },
            _ => return None,
        }
    }
    (running == 1 && cleared).then_some(((given, widths), pointers, held))
}

/// The statements of `list` read as simple ones, where each is.
fn simples(list: &[tree::Stmt]) -> Vec<Option<&Stmt>> {
    list.iter().map(simple_of).collect()
}

/// What a call of an `async` method may call, and the step function each call is of.
struct Ways<'a> {
    program: u32,
    /// The step function each start function of the program only calls, by the start's offset.
    starts: &'a BTreeMap<u32, u32>,
    /// What every program agreed is written as a method, by what a call of it calls.
    agreed: &'a BTreeMap<FunctionKey, AsyncMethod>,
}

/// The call at `call` in `list` read as the call of an `async` method, with its set-up before it.
fn site_at(
    list: &[tree::Stmt],
    call: usize,
    ways: &Ways<'_>,
    unreached: Unreached,
) -> Option<Site> {
    let stmts = simples(list);
    let Some(Stmt::Eval(made)) = stmts.get(call).copied().flatten() else {
        return None;
    };
    let Expr::Call { callee, args, .. } = unwide(made) else {
        return None;
    };
    let (builder, handed) = match args.as_slice() {
        [handed] => (None, handed),
        [builder, handed] => (Some(builder), handed),
        _ => return None,
    };
    let (step, start) = match callee {
        Callee::Local { at, .. } => {
            let called = FunctionKey::new(ways.program, *at);
            match builder {
                None => (called, None),
                Some(_) => (
                    FunctionKey::new(ways.program, *ways.starts.get(at)?),
                    Some(called),
                ),
            }
        }
        Callee::Import { program, at, .. } if *program != ways.program => {
            let called = FunctionKey::new(*program, *at & FUNCTION_OFFSET);
            let start = builder.map(|_| called);
            match ways.agreed.get(&called) {
                // A step function is called with its machine alone; a start function with its builder too.
                Some(method) if builder.is_some() == (method.step != called) => {
                    (method.step, start)
                }
                Some(_) => return None,
                // What the programs show of a call no program agreed on yet: by what it calls.
                None => (called, start),
            }
        }
        _ => return None,
    };
    // The local the machine is made in: the one whose builder the earliest set-up clears.
    let first = call.saturating_sub(RUN);
    let mut why = "no statement before it clears a builder";
    for from in first..call {
        let Some(storage) = stmts[from].and_then(clears_builder) else {
            continue;
        };
        let run: Option<Vec<&Stmt>> = stmts[from..call].iter().copied().collect();
        let Some(run) = run else {
            why = "a statement between the clear and the call is no simple one";
            continue;
        };
        let Some(((given, widths), pointers, held)) = set_up(&run, storage) else {
            why = "the statements between the clear and the call are no set-up";
            continue;
        };
        let handed_machine = rooted(handed, &held) == Some((Base::Machine, 0));
        let builder_given =
            builder.is_none_or(|b| rooted(b, &held) == Some((Base::Machine, BUILDER)));
        if !handed_machine || !builder_given {
            why = "the call is handed another machine or builder than the set-up's";
            continue;
        }
        let mut run: Vec<Stmt> = run.into_iter().cloned().collect();
        run.push(stmts[call]?.clone());
        let mut site = Site {
            from,
            call,
            storage,
            step,
            start,
            callee: callee.clone(),
            given,
            widths,
            task: None,
            pointers,
            run,
            unreached,
            fresh: false,
        };
        if let Some(next) = list.get(call + 1) {
            let mut next = next.clone();
            site.task = replace_task(&mut next, &held, &site, Expr::GuidEmpty);
        }
        return Some(site);
    }
    if matches!(unwide(handed), Expr::AddrOf { .. }) {
        tracing::debug!(
            program = ways.program,
            step = step.at(),
            why,
            "a call of a step is not read as one made in line"
        );
    }
    None
}

/// The local whose builder `stmt` clears, where it clears one by the local's address.
fn clears_builder(stmt: &Stmt) -> Option<Var> {
    let (addr, at) = match stmt {
        Stmt::ZeroBytes { addr, .. } => (addr, 0),
        Stmt::StoreBytes { addr, offset, .. } | Stmt::Store { addr, offset, .. } => (addr, *offset),
        _ => return None,
    };
    let (var, cell, by) = match addr {
        Expr::AddrOf { var, cell } => (*var, *cell, 0u32),
        Expr::ByteOffset { addr, offset } => match (&**addr, super::constant(offset)) {
            (Expr::AddrOf { var, cell }, Some(by)) => (*var, *cell, u32::try_from(by.bits).ok()?),
            _ => return None,
        },
        _ => return None,
    };
    let at = cell.checked_mul(8)?.checked_add(by)?.checked_add(at)?;
    (matches!(var, Var::Local(_)) && (at == BUILDER || at == TASK)).then_some(var)
}

/// Whether `e` reads the builder's task of the machine `held` holds: its field, or a function of the scripts given the builder's address alone.
fn is_task(e: &Expr, held: &Held) -> bool {
    field_read(e, held) == Some(TASK) || asked_of_builder(e, held)
}

/// Whether evaluating `e` reads nothing the call of the step on the machine in `storage` may change: a parameter or a local no address the function takes reaches, below the machine.
// ⚠ The machine's own cells are reached by its address; so is a variable whose address the set-up
// hands the step, which `Unreached` counts.
fn steady(e: &Expr, unreached: Unreached, storage: Var) -> bool {
    let Var::Local(machine) = storage else {
        return false;
    };
    match unwide(e) {
        Expr::Var(Var::Param(n)) => *n < unreached.params,
        Expr::Var(Var::Local(n)) => *n < unreached.locals && *n < machine,
        _ => false,
    }
}

/// Puts `shown` in the place of the read of the builder's task `stmt` starts with, and gives back that read; `None` where `stmt` reads the task nowhere it is the first thing worked out.
// ⚠ What a call's arguments are is worked out where the set-up stood, before the call: written
// in the place of the task, they must be the first thing worked out there.
fn replace_task(stmt: &mut tree::Stmt, held: &Held, site: &Site, shown: Expr) -> Option<Expr> {
    let swap = |e: &mut Expr, shown: Expr| -> Option<Expr> {
        is_task(e, held).then(|| std::mem::replace(e, shown))
    };
    match stmt {
        tree::Stmt::Return(Some(e)) => swap(e, shown),
        tree::Stmt::Simple(simple) => match simple {
            Stmt::Assign { target, value } if !site.vars().contains(target) => {
                match swap(value, shown.clone()) {
                    Some(was) => Some(was),
                    None => in_args(value, held, site, shown),
                }
            }
            Stmt::Store { addr, value, .. } | Stmt::StoreBytes { addr, value, .. }
                if matches!(unwide(addr), Expr::Var(Var::Param(_))) =>
            {
                swap(value, shown)
            }
            Stmt::Eval(call) => in_args(call, held, site, shown),
            _ => None,
        },
        tree::Stmt::Sugar(sugar) => match &mut **sugar {
            Sugar::Await { before, ready, .. } => match before.as_mut_slice() {
                [] => {
                    let asked = awaiter(ready)?.clone();
                    if !is_task(&asked, held) {
                        return None;
                    }
                    let mut was = None;
                    let mut shown = Some(shown);
                    first_call_arg(ready, &mut |arg| {
                        if let Some(shown) = shown.take() {
                            was = Some(std::mem::replace(arg, shown));
                        }
                    });
                    was
                }
                [Stmt::Assign { target, value }] => {
                    let asked = awaiter(ready)?;
                    if *unwide(asked) != Expr::Var(*target) {
                        return None;
                    }
                    swap(value, shown)
                }
                _ => None,
            },
            // A store to a field of the receiver, as the fields pass groups one.
            Sugar::Group {
                kind: tree::Group::Field { .. },
                parts,
            } => match parts.as_mut_slice() {
                [Stmt::Store { addr, value, .. } | Stmt::StoreBytes { addr, value, .. }]
                    if matches!(unwide(addr), Expr::Var(Var::Param(_))) =>
                {
                    swap(value, shown)
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Calls `f` on the first argument of the call a test makes, under the readings and the test around it: the awaiter an await asks.
fn first_call_arg(e: &mut Expr, f: &mut impl FnMut(&mut Expr)) {
    match e {
        Expr::Cast { e: inner, .. }
        | Expr::Sugar { e: inner, .. }
        | Expr::Truth(inner)
        | Expr::Unary { e: inner, .. } => first_call_arg(inner, f),
        Expr::Binary {
            op: crate::gta6::script::ir::BinOp::Eq | crate::gta6::script::ir::BinOp::Ne,
            l,
            r,
            ..
        } if super::constant(r).is_some_and(|c| c.bits == 0) => first_call_arg(l, f),
        Expr::Call { args, .. } => {
            if let Some(first) = args.first_mut() {
                f(first);
            }
        }
        _ => {}
    }
}

/// Puts `shown` in the place of the task where a call is handed it after arguments that are each steady.
fn in_args(e: &mut Expr, held: &Held, site: &Site, shown: Expr) -> Option<Expr> {
    let Expr::Call { callee, args, .. } = unwide_mut(e) else {
        return None;
    };
    if matches!(callee, Callee::Intrinsic { .. }) {
        return None;
    }
    let at = args.iter().position(|arg| is_task(arg, held))?;
    if !args[..at]
        .iter()
        .all(|arg| steady(arg, site.unreached, site.storage))
    {
        return None;
    }
    Some(std::mem::replace(&mut args[at], shown))
}

fn unwide_mut(e: &mut Expr) -> &mut Expr {
    let mut e = e;
    loop {
        match e {
            Expr::Cast {
                to: crate::gta6::script::ir::Scalar::I64 | crate::gta6::script::ir::Scalar::U64,
                e: inner,
            }
            | Expr::Sugar { e: inner, .. } => e = &mut **inner,
            _ => return e,
        }
    }
}

/// The sites of one list, left to right, that do not overlap.
fn sites_of(list: &[tree::Stmt], ways: &Ways<'_>, unreached: Unreached) -> Vec<Site> {
    let mut found: Vec<Site> = Vec::new();
    for call in 0..list.len() {
        if found.last().is_some_and(|last| last.call >= call) {
            continue;
        }
        if let Some(site) = site_at(list, call, ways, unreached) {
            if found
                .last()
                .is_none_or(|last| last.call + usize::from(last.task.is_some()) < site.from)
            {
                found.push(site);
            }
        }
    }
    found
}

/// The lists of a body a call may stand in: none of what the compiler alone wrote.
fn shown_lists(stmt: &mut tree::Stmt) -> Vec<&mut Vec<tree::Stmt>> {
    match stmt {
        tree::Stmt::Sugar(sugar) => match &mut **sugar {
            Sugar::Hidden(_) | Sugar::Await { .. } | Sugar::Yield { .. } => Vec::new(),
            other => other.parts_mut().bodies,
        },
        other => tree::nested_mut(other),
    }
}

/// Whether `body` holds any visible `goto` or label outside compiler-hidden constructs.
fn has_jump(body: &[tree::Stmt]) -> bool {
    let mut work: Vec<&[tree::Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                tree::Stmt::Goto(_) | tree::Stmt::Label(_) => return true,
                tree::Stmt::If { then, els, .. } => {
                    work.push(then);
                    work.push(els);
                }
                tree::Stmt::While { body, .. }
                | tree::Stmt::DoWhile { body, .. }
                | tree::Stmt::For { body, .. } => work.push(body),
                tree::Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|c| c.body.as_slice()));
                }
                tree::Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Hidden(_) | Sugar::Await { .. } | Sugar::Yield { .. } => {}
                    other => work.extend(other.parts().bodies),
                },
                _ => {}
            }
        }
    }
    false
}

/// Every site of a body, in the order [`rewrite`] meets them.
fn all_sites(body: &[tree::Stmt], ways: &Ways<'_>) -> Vec<Site> {
    let unreached = Unreached::of(body);
    let jumped = has_jump(body);
    let mut body = body.to_vec();
    let mut found = Vec::new();
    let mut work: Vec<(&mut Vec<tree::Stmt>, bool)> = vec![(&mut body, false)];
    while let Some((list, in_loop)) = work.pop() {
        for mut site in sites_of(list, ways, unreached) {
            site.fresh = !jumped && !in_loop;
            found.push(site);
        }
        for stmt in list.iter_mut() {
            let repeats = in_loop
                || matches!(
                    stmt,
                    tree::Stmt::While { .. } | tree::Stmt::DoWhile { .. } | tree::Stmt::For { .. }
                )
                || matches!(
                    stmt,
                    tree::Stmt::Sugar(sugar)
                        if matches!(
                            **sugar,
                            Sugar::Foreach { .. }
                                | Sugar::InlinedForeach { .. }
                                | Sugar::Event { .. }
                                | Sugar::Inlined { .. }
                                | Sugar::Tail { .. }
                        )
                );
            work.extend(shown_lists(stmt).into_iter().map(|child| (child, repeats)));
        }
    }
    let mut uses: BTreeMap<Var, usize> = BTreeMap::new();
    for site in &found {
        *uses.entry(site.storage).or_default() += 1;
    }
    for site in &mut found {
        site.fresh &= uses.get(&site.storage) == Some(&1);
    }
    found
}

/// What the set-up of `site` leaves the variables it gives the machine's address holding.
fn held_of(site: &Site) -> Option<Held> {
    let (_, setup) = site.run.split_last()?;
    let setup: Vec<&Stmt> = setup.iter().collect();
    set_up(&setup, site.storage).map(|(_, _, held)| held)
}

/// How often `body` names each variable of `vars`, anywhere in it, assigned or read or by its address.
fn mentions(body: &[tree::Stmt], vars: &BTreeSet<Var>) -> BTreeMap<Var, usize> {
    let mut counts: BTreeMap<Var, usize> = BTreeMap::new();
    tree::each_simple(body, &mut |stmt| {
        for target in stmt.targets() {
            if vars.contains(target) {
                *counts.entry(*target).or_default() += 1;
            }
        }
    });
    tree::each_expr(body, &mut |top| {
        each_named(top, &mut |var| {
            if vars.contains(&var) {
                *counts.entry(var).or_default() += 1;
            }
        });
    });
    counts
}

/// Whether every mention in `body` of a variable a site holds its machine by is in one of `sites`: its statements, or its read of the task.
fn alone(body: &[tree::Stmt], sites: &[Site]) -> bool {
    let mut vars: BTreeSet<Var> = BTreeSet::new();
    for site in sites {
        vars.extend(site.vars());
    }
    let whole = mentions(body, &vars);
    let mut own: BTreeMap<Var, usize> = BTreeMap::new();
    for site in sites {
        for stmt in &site.run {
            named_in(stmt, &vars, &mut own);
        }
        if let Some(task) = &site.task {
            each_named(task, &mut |var| {
                if vars.contains(&var) {
                    *own.entry(var).or_default() += 1;
                }
            });
        }
    }
    whole == own
}

/// How a step function is written as the method it was compiled from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Own {
    /// The fields its calls copy a value into, by rising offset: its parameters, in their order.
    params: Vec<u32>,
    /// What a call of it is written as calling.
    callee: Callee,
    /// Whether a call reads the task it hands back: the method is of a task.
    reads: bool,
    /// How many bytes its calls copy into each field, where they say.
    widths: BTreeMap<u32, u32>,
    /// Whether a call is of the kick-off the step function is read into, which is the method: no copy of the step is written.
    kick: bool,
    /// Whether every call site of this step uses a fresh, non-reused machine local, so uncopied fields start zero.
    fresh: bool,
}

/// One call written as the call of its method, and what gives it back.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    /// The set-up out of sight, with the call where the statement after it reads the task.
    hidden: Vec<tree::Stmt>,
    /// The read of the task the call stands in, or the call itself where nothing reads the task.
    was: Shape,
    /// The call written, as the set-up says it: what is put back must be it.
    call: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    Task(Expr),
    Call(tree::Stmt),
}

/// A function with each call of an `async` method written as the call of the method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Called {
    pub whole: tree::Function,
    shown: Vec<Shown>,
}

/// The call `site` is written as.
fn call_of(site: &Site, own: &Own) -> Option<Expr> {
    let mut args = Vec::with_capacity(own.params.len());
    for at in &own.params {
        // What the method reads nowhere is handed zero: the call made in line handed nothing there.
        if *at == across::UNREAD {
            args.push(Expr::Const(crate::gta6::script::ir::Const {
                bits: 0,
                kind: crate::gta6::script::ir::Kind::Unknown,
            }));
            continue;
        }
        let (_, value) = site.given.iter().find(|(had, _)| had == at)?;
        args.push(value.clone());
    }
    Some(Expr::Call {
        callee: own.callee.clone(),
        args,
        returns: Some(u32::from(site.task.is_some())),
    })
}

/// Writes each call in `body` of a step function `own` names as the call of its method; the calls written, in the order met.
fn rewrite(
    body: &mut Vec<tree::Stmt>,
    ways: &Ways<'_>,
    own: &BTreeMap<FunctionKey, Own>,
) -> Option<Vec<Shown>> {
    let mut shown: Vec<Shown> = Vec::new();
    let unreached = Unreached::of(body);
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let sites: Vec<Site> = sites_of(list, ways, unreached)
            .into_iter()
            .filter(|site| own.contains_key(&site.step))
            .collect();
        if !sites.is_empty() {
            let old = std::mem::take(list);
            let mut next = 0usize;
            let mut out: Vec<tree::Stmt> = Vec::with_capacity(old.len());
            let mut old: Vec<Option<tree::Stmt>> = old.into_iter().map(Some).collect();
            for site in &sites {
                let made = own.get(&site.step)?;
                let call = call_of(site, made)?;
                for slot in old.iter_mut().take(site.from).skip(next) {
                    out.push(slot.take()?);
                }
                let (hidden, was) = match site.task.is_some() {
                    true => {
                        let mut hidden = Vec::new();
                        for slot in old.iter_mut().take(site.call + 1).skip(site.from) {
                            hidden.push(slot.take()?);
                        }
                        let mut after = old.get_mut(site.call + 1)?.take()?;
                        let held = held_of(site)?;
                        let task = replace_task(&mut after, &held, site, call)?;
                        out.push(tree::Stmt::Sugar(Box::new(Sugar::Hidden(hidden.clone()))));
                        out.push(after);
                        next = site.call + 2;
                        (hidden, Shape::Task(task))
                    }
                    false => {
                        let mut hidden = Vec::new();
                        for slot in old.iter_mut().take(site.call).skip(site.from) {
                            hidden.push(slot.take()?);
                        }
                        let original = old.get_mut(site.call)?.take()?;
                        out.push(tree::Stmt::Sugar(Box::new(Sugar::Hidden(hidden.clone()))));
                        out.push(tree::Stmt::Simple(Stmt::Eval(call)));
                        next = site.call + 1;
                        (hidden, Shape::Call(original))
                    }
                };
                shown.push(Shown {
                    hidden,
                    was,
                    call: call_of(site, made)?,
                });
            }
            for slot in old.iter_mut().skip(next) {
                out.push(slot.take()?);
            }
            *list = out;
        }
        for stmt in list.iter_mut() {
            work.extend(shown_lists(stmt));
        }
    }
    Some(shown)
}

/// The first `call` in `e`, put back as `was`.
fn put_back(e: &mut Expr, call: &Expr, was: &mut Option<Expr>) {
    e.walk_mut(&mut |node| {
        if *node == *call {
            if let Some(was) = was.take() {
                *node = was;
            }
        }
    });
}

impl Called {
    /// The function the copy `f` was made of, each call written back as the statements it stands for; `None` where `f` does not go back.
    pub fn back_of(&self, f: &tree::Function) -> Option<tree::Function> {
        let mut f = f.clone();
        let mut k = 0usize;
        let mut work: Vec<&mut Vec<tree::Stmt>> = vec![&mut f.body];
        while let Some(list) = work.pop() {
            let mut at = 0usize;
            while at < list.len() {
                let shown = self.shown.get(k);
                let here = match (&list[at], shown) {
                    (tree::Stmt::Sugar(sugar), Some(shown)) => {
                        matches!(&**sugar, Sugar::Hidden(run) if *run == shown.hidden)
                    }
                    _ => false,
                };
                if !here {
                    at += 1;
                    continue;
                }
                let shown = shown?;
                k += 1;
                let after = list.get_mut(at + 1)?;
                match &shown.was {
                    Shape::Call(original) => {
                        if *after != tree::Stmt::Simple(Stmt::Eval(shown.call.clone())) {
                            return None;
                        }
                        *after = original.clone();
                    }
                    Shape::Task(task) => {
                        let mut was = Some(task.clone());
                        tree::own_exprs_mut(after, &mut |e| put_back(e, &shown.call, &mut was));
                        if was.is_some() {
                            return None;
                        }
                    }
                }
                list.remove(at);
                for (n, stmt) in shown.hidden.iter().enumerate() {
                    list.insert(at + n, stmt.clone());
                }
                at += shown.hidden.len() + 1;
            }
            for stmt in list.iter_mut() {
                work.extend(shown_lists(stmt));
            }
        }
        (k == self.shown.len()).then_some(f)
    }
}

/// A method of a unit as it is written, and the steps that give back the function it was made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// What the unit holds of it, and was written from.
    pub original: tree::Function,
    pub whole: tree::Function,
    called: Option<Called>,
    hoisted: Option<Hoisted>,
    /// Whether the copy ends in a `return` of the task added out of sight, which a step function never had.
    handed: bool,
    /// How many `return`s of the method's result the copy writes in the place of handing it to the builder.
    returned: usize,
}

impl Written {
    /// An iterator written as its method: `whole`, made of the enumerator's `MoveNext` `original` by `hoisted`.
    pub(super) fn iterated(
        original: tree::Function,
        whole: tree::Function,
        hoisted: Hoisted,
    ) -> Written {
        Written {
            original,
            whole,
            called: None,
            hoisted: Some(hoisted),
            handed: false,
            returned: 0,
        }
    }

    /// The function written back from what is written: the fields of its machine as the machine's, each call as the statements it stands for.
    pub fn back(&self) -> Option<tree::Function> {
        let mut f = self.whole.clone();
        if unreturned(&mut f.body) != self.returned {
            return None;
        }
        if self.handed {
            let last = f.body.pop()?;
            if !matches!(&last, tree::Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_))) {
                return None;
            }
        }
        if let Some(hoisted) = &self.hoisted {
            f = hoisted.back_of(&f)?;
        }
        if let Some(called) = &self.called {
            f = called.back_of(&f)?;
        }
        Some(f)
    }
}

/// Writes each place in `body` where the method hands its builder its result, its end out of sight just before and a `return` just after, as the `return` of that result: the call and the `return` go out of sight; how many it wrote.
// `builder`: whether an address is the builder's, as the copy reaches it. The end of the body is
// a `return` too, where only the `return` of the task out of sight follows.
fn returned_in(body: &mut Vec<tree::Stmt>, builder: &dyn Fn(&Expr) -> bool) -> usize {
    let mut made = 0usize;
    let mut work: Vec<(&mut Vec<tree::Stmt>, bool)> = vec![(body, true)];
    while let Some((list, top)) = work.pop() {
        let mut at = 1usize;
        while at < list.len() {
            let ended = matches!(&list[at - 1], tree::Stmt::Sugar(sugar)
                if matches!(&**sugar, Sugar::Hidden(run) if super::ends::end_of(run) == Some(false)));
            let value = match &list[at] {
                tree::Stmt::Simple(Stmt::Eval(Expr::Call {
                    callee: Callee::Local { .. } | Callee::Import { .. },
                    args,
                    ..
                })) => match args.as_slice() {
                    [first, value] if builder(first) => Some(value.clone()),
                    _ => None,
                },
                _ => None,
            };
            let last = match list.get(at + 1..) {
                Some([tree::Stmt::Return(_), ..]) => Some(true),
                Some([]) => Some(false),
                Some([handed]) => {
                    (super::handed_back(std::slice::from_ref(handed)).is_some()).then_some(false)
                }
                _ => None,
            };
            let (Some(value), Some(returns), true) = (value, last, ended) else {
                at += 1;
                continue;
            };
            if !returns && !top {
                at += 1;
                continue;
            }
            let call = std::mem::replace(&mut list[at], tree::Stmt::Unreachable);
            let mut run = vec![call];
            if returns {
                run.push(list.remove(at + 1));
            }
            list[at] = tree::Stmt::Sugar(Box::new(Sugar::Hidden(run)));
            list.insert(at + 1, tree::Stmt::Return(Some(value)));
            made += 1;
            at += 2;
        }
        for stmt in list.iter_mut() {
            work.extend(shown_lists(stmt).into_iter().map(|list| (list, false)));
        }
    }
    made
}

/// Writes back each `return` of the result [`returned_in`] wrote as the call that hands it to the builder and the `return` it stood for; how many it wrote back, `usize::MAX` where one returns another value than its call hands.
fn unreturned(body: &mut Vec<tree::Stmt>) -> usize {
    let mut undone = 0usize;
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let mut at = 0usize;
        while at + 1 < list.len() {
            let handed = match &list[at] {
                tree::Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Hidden(run) => match run.as_slice() {
                        [tree::Stmt::Simple(Stmt::Eval(Expr::Call { args, .. }))]
                        | [tree::Stmt::Simple(Stmt::Eval(Expr::Call { args, .. })), tree::Stmt::Return(_)] => {
                            args.get(1).cloned()
                        }
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            };
            let Some(handed) = handed else {
                at += 1;
                continue;
            };
            if list[at + 1] != tree::Stmt::Return(Some(handed)) {
                at += 1;
                continue;
            }
            let tree::Stmt::Sugar(sugar) = list.remove(at) else {
                return usize::MAX;
            };
            let Sugar::Hidden(run) = *sugar else {
                return usize::MAX;
            };
            list.remove(at);
            let n = run.len();
            for (k, stmt) in run.into_iter().enumerate() {
                list.insert(at + k, stmt);
            }
            undone += 1;
            at += n;
        }
        for stmt in list.iter_mut() {
            work.extend(shown_lists(stmt));
        }
    }
    undone
}

/// The step function each start function of `unit` only calls, by the start's offset.
fn starts_of(unit: &Unit) -> BTreeMap<u32, u32> {
    let mut starts = BTreeMap::new();
    for method in every(unit) {
        if let Some(step) = started(&method.function) {
            starts.insert(method.function.head.at, step);
        }
    }
    starts
}

/// The lists of methods of `unit`, free and of every class at any depth, to rewrite.
pub(super) fn methods_mut(unit: &mut Unit) -> Vec<&mut Vec<Method>> {
    let mut lists: Vec<&mut Vec<Method>> = vec![&mut unit.functions];
    let mut open: Vec<&mut Class> = unit.classes.iter_mut().collect();
    while let Some(class) = open.pop() {
        let Class {
            methods, nested, ..
        } = class;
        lists.push(methods);
        open.extend(nested.iter_mut());
    }
    lists
}

/// Every method of `unit`, free or of a class at any depth.
pub(super) fn every(unit: &Unit) -> Vec<&Method> {
    let mut all: Vec<&Method> = unit.functions.iter().collect();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        all.extend(&class.methods);
        open.extend(&class.nested);
    }
    all
}

/// Whether a function of `unit` did not lift.
fn blind(unit: &Unit) -> bool {
    every(unit)
        .iter()
        .any(|method| method.function.head.incomplete.is_some())
}

/// The machine classes of `unit`, at any depth, with the offsets of their methods.
fn machines(unit: &Unit) -> Vec<&Class> {
    let mut found = Vec::new();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        if class.kind == ClassKind::StateMachine {
            found.push(class);
        }
        open.extend(&class.nested);
    }
    found
}

/// How often the written code of `unit` names each function of another program: a call or a reference, outside what goes out of sight.
fn named_elsewhere(unit: &Unit) -> BTreeMap<FunctionKey, u32> {
    let program = unit.program;
    let mut named: BTreeMap<FunctionKey, u32> = BTreeMap::new();
    for method in every(unit) {
        tree::each_expr(&kick::written(&method.function).body, &mut |top| {
            top.walk(&mut |e| {
                let key = match e {
                    Expr::Call {
                        callee:
                            Callee::Import {
                                program: of, at, ..
                            },
                        ..
                    }
                    | Expr::FunctionRef { program: of, at }
                        if *of != program =>
                    {
                        FunctionKey::new(*of, *at & FUNCTION_OFFSET)
                    }
                    _ => return,
                };
                *named.entry(key).or_default() += 1;
            });
        });
    }
    named
}

/// The sites of every method of `unit` whose machines nothing else names, by the step each calls, and how many call each function they call.
fn sites_in(
    unit: &Unit,
    ways: &Ways<'_>,
) -> (BTreeMap<FunctionKey, Vec<Site>>, BTreeMap<FunctionKey, u32>) {
    let mut calls: BTreeMap<FunctionKey, Vec<Site>> = BTreeMap::new();
    let mut found: BTreeMap<FunctionKey, u32> = BTreeMap::new();
    for method in every(unit) {
        let sites = all_sites(&method.function.body, ways);
        if sites.is_empty() || !alone(&method.function.body, &sites) {
            continue;
        }
        for site in sites {
            *found.entry(site.start.unwrap_or(site.step)).or_default() += 1;
            calls.entry(site.step).or_default().push(site);
        }
    }
    (calls, found)
}

/// How many bytes the sites copy into each field, where all copy each alike.
fn widths_of(sites: &[Site]) -> Option<BTreeMap<u32, u32>> {
    let mut widths: BTreeMap<u32, u32> = BTreeMap::new();
    for site in sites {
        for (at, bytes) in &site.widths {
            if *widths.entry(*at).or_insert(*bytes) != *bytes {
                return None;
            }
        }
    }
    Some(widths)
}

/// The fields every site copies a value into, by rising offset, where all copy the same ones and each in that order or with values worked out with no call.
fn agreed_fields(sites: &[Site]) -> Option<Vec<u32>> {
    let first = sites.first()?;
    let mut fields: Vec<u32> = first.given.iter().map(|(at, _)| *at).collect();
    fields.sort_unstable();
    sites
        .iter()
        .all(|site| {
            let mut had: Vec<u32> = site.given.iter().map(|(at, _)| *at).collect();
            let ordered = had == fields;
            had.sort_unstable();
            let quiet = site.given.iter().all(|(_, value)| super::quiet(value));
            had == fields && (ordered || quiet)
        })
        .then_some(fields)
}

/// The step functions whose every call `unit` makes is written as the call of their method, each with how: its own whose every way in is such a call, and those of other programs every program agreed on.
// ⚠ A step function read into its kick-off is that method already: it is not written again.
fn owned(
    unit: &Unit,
    cx: &Context<'_>,
    ways: &Ways<'_>,
    joined: &BTreeSet<u32>,
    apart: &[Method],
) -> BTreeMap<FunctionKey, Own> {
    let program = unit.program;
    let alone_program = print::unimported(program, cx.project);
    let reached = |at: u32| {
        !alone_program
            && cx
                .project
                .reached_from_outside(FunctionKey::new(program, at))
    };
    let (calls, found) = sites_in(unit, ways);
    let blind = blind(unit);
    // What the program's written code names of its functions, outside what goes out of sight.
    let mut named: BTreeMap<u32, u32> = BTreeMap::new();
    for method in every(unit) {
        if ways.starts.contains_key(&method.function.head.at) {
            continue;
        }
        kick::names_in(&kick::written(&method.function).body, program, &mut named);
    }
    let mut own = BTreeMap::new();
    let left = |at: u32, why: &str| {
        tracing::debug!(
            program,
            step = at,
            why,
            "a step is not written as its method"
        );
    };
    for class in machines(unit) {
        for method in &class.methods {
            let at = method.function.head.at;
            let step = FunctionKey::new(program, at);
            if !kick::awaits(&method.function.body) {
                continue;
            }
            // A step read into its kick-off whose every call the program makes in line copies what
            // the kick-off copies is called as the kick-off.
            if joined.contains(&at) {
                let sites = calls.get(&step).map(Vec::as_slice).unwrap_or_default();
                let begins: BTreeSet<u32> = (ways.starts.iter())
                    .filter(|(_, to)| **to == at)
                    .map(|(start, _)| *start)
                    .collect();
                let agreed = ways.agreed.get(&step);
                let every = std::iter::once(at).chain(begins.iter().copied()).all(|at| {
                    let sited = found.get(&FunctionKey::new(program, at)).copied();
                    named.get(&at).copied().unwrap_or_default() == sited.unwrap_or_default()
                        && (agreed.is_some_and(|m| m.kick.is_some()) || !reached(at))
                });
                let others = (class.methods.iter())
                    .filter(|other| other.function.head.at != at)
                    .all(|other| {
                        compilers_own(&other.function.body) && !reached(other.function.head.at)
                    });
                match every && others && !blind {
                    true => {
                        if let Some(made) = in_line_kick(unit, class, at, sites, apart) {
                            own.insert(step, made);
                        }
                    }
                    false if !sites.is_empty() => left(at, match every {
                        false => "read into its kick-off, a way to it is no call read so",
                        true => "read into its kick-off, another method of its machine is more than the compiler's",
                    }),
                    false => left(at, match (every, others) {
                        (false, _) => "read into its kick-off, called by no call read so, a way to it is none",
                        (true, false) => "read into its kick-off, called by no call read so, another method is more",
                        (true, true) => "read into its kick-off, called by no call read so, in a program a function of which did not lift",
                    }),
                }
                continue;
            }
            // ⚠ Another program may call it only where every program agreed it is written so; in a
            // program with a function that did not lift, only what the agreement read of that one's
            // instructions says.
            let agreed = ways.agreed.get(&step);
            if blind && agreed.is_none() {
                left(
                    at,
                    "a function of the program did not lift, and no program agreed on it",
                );
                continue;
            }
            let sites = calls.get(&step).map(Vec::as_slice).unwrap_or_default();
            if sites.is_empty() && agreed.is_none() {
                left(at, "no call is read so, and no program agreed on it");
                continue;
            }
            let begins: BTreeSet<u32> = (ways.starts.iter())
                .filter(|(_, to)| **to == at)
                .map(|(start, _)| *start)
                .collect();
            let count =
                |held: &BTreeMap<u32, u32>, at: u32| held.get(&at).copied().unwrap_or_default();
            let sited = |at: u32| {
                found
                    .get(&FunctionKey::new(program, at))
                    .copied()
                    .unwrap_or_default()
            };
            // Every call of the step function and of its start functions is one read so.
            let every = std::iter::once(at)
                .chain(begins.iter().copied())
                .all(|at| count(&named, at) == sited(at) && (agreed.is_some() || !reached(at)));
            let others = (class.methods.iter())
                .filter(|other| other.function.head.at != at)
                .all(|other| {
                    compilers_own(&other.function.body) && !reached(other.function.head.at)
                });
            if !every || !others {
                left(
                    at,
                    match every {
                        false => "a way to it is no call read so",
                        true => "another method of its machine is more than the compiler's",
                    },
                );
                continue;
            }
            let fields = match (agreed, agreed_fields(sites)) {
                (Some(method), Some(fields)) if fields != method.params => {
                    left(
                        at,
                        "its calls here copy other fields than every program agreed on",
                    );
                    continue;
                }
                (Some(_), None) if !sites.is_empty() => {
                    left(
                        at,
                        "its calls here copy fields apart, where every program agreed on it",
                    );
                    continue;
                }
                (Some(method), _) => method.params.clone(),
                (None, Some(fields)) => fields,
                (None, None) => {
                    left(at, "its calls copy fields apart");
                    continue;
                }
            };
            let callee = Callee::Local {
                at,
                name: method.function.head.name.clone(),
            };
            let reads =
                sites.iter().any(|site| site.task.is_some()) || agreed.is_some_and(|m| m.reads);
            let Some(mut widths) = widths_of(sites) else {
                left(at, "its calls copy a field by two widths");
                continue;
            };
            if let Some(method) = agreed {
                let mut more = method.widths.iter();
                if !more.all(|(at, bytes)| *widths.entry(*at).or_insert(*bytes) == *bytes) {
                    left(
                        at,
                        "its calls here copy a field by another width than every program agreed on",
                    );
                    continue;
                }
            }
            let fresh =
                agreed.is_none() && !sites.is_empty() && sites.iter().all(|site| site.fresh);
            own.insert(
                step,
                Own {
                    params: fields,
                    callee,
                    reads,
                    widths,
                    kick: false,
                    fresh,
                },
            );
        }
    }
    // A step function of another program, where every program agreed: every call of it here is one read so.
    let elsewhere = named_elsewhere(unit);
    for (step, sites) in &calls {
        if step.program() == program {
            continue;
        }
        let Some(method) = ways.agreed.get(step) else {
            continue;
        };
        let keys = (ways.agreed.iter())
            .filter(|(_, m)| m.step == *step)
            .map(|(key, _)| *key);
        let every = keys.clone().all(|key| {
            elsewhere.get(&key).copied().unwrap_or_default()
                == found.get(&key).copied().unwrap_or_default()
        });
        let fits = match method.kick {
            Some(_) => sites.iter().all(|site| {
                let seen = across::seen_of(site);
                seen.widths == method.widths
                    && across::fits_kick(&seen, &method.params, &method.constants)
            }),
            None => {
                let wide = |site: &Site| {
                    (site.widths.iter()).all(|(at, bytes)| method.widths.get(at) == Some(bytes))
                };
                agreed_fields(sites).is_some_and(|fields| fields == method.params)
                    && sites.iter().all(wide)
            }
        };
        if !every || !fits {
            tracing::warn!(program, step = ?step, "a call of a method every program agreed on is not read so");
            continue;
        }
        let Some(Callee::Import { module, .. }) = sites.first().map(|site| &site.callee) else {
            continue;
        };
        // A step read into its kick-off is called as the kick-off.
        let called = method.kick.unwrap_or(*step);
        let callee = Callee::Import {
            module: module.clone(),
            name: format!("func_{:06X}", called.at()),
            program: called.program(),
            at: called.at(),
        };
        own.insert(
            *step,
            Own {
                params: method.params.clone(),
                callee,
                reads: method.reads,
                widths: widths_of(sites).unwrap_or_default(),
                kick: method.kick.is_some(),
                fresh: false,
            },
        );
    }
    own
}

/// The call of the kick-off the step function `at` of `class` is read into, where each of `sites` copies what the kick-off copies, as many bytes, its constants among them: the one method of `unit` but the step whose awaits box the machine's type.
fn in_line_kick(
    unit: &Unit,
    class: &Class,
    at: u32,
    sites: &[Site],
    apart: &[Method],
) -> Option<Own> {
    if sites.is_empty() {
        return None;
    }
    let kicks: Vec<&Method> = (every(unit).into_iter())
        .filter(|m| m.function.head.at != at && kick::awaits(&m.function.body))
        .filter(|m| hoist::machine_type(&m.function.body, unit, apart) == Some(class.key))
        .collect();
    let [kick] = kicks.as_slice() else {
        tracing::debug!(
            step = at,
            kicks = kicks.len(),
            "a step read into its kick-off has no one kick-off"
        );
        return None;
    };
    let mut bare = kick.function.clone();
    kick::unfielded(&mut bare.body, &BTreeSet::from([class.key]));
    let Some((order, constants, widths)) = across::kicked_of(&bare) else {
        tracing::debug!(
            step = at,
            kick = kick.function.head.at,
            "a kick-off copies more than its parameters and constants"
        );
        return None;
    };
    // ⚠ A method's first parameter is its receiver, written before the dot: none stands for one unread.
    if !kick.is_static && order.first() == Some(&across::UNREAD) {
        return None;
    }
    let fit = sites.iter().all(|site| {
        let seen = across::seen_of(site);
        seen.widths == widths && across::fits_kick(&seen, &order, &constants)
    });
    if !fit {
        tracing::debug!(
            step = at,
            kick = kick.function.head.at,
            "a call made in line copies otherwise than the kick-off"
        );
    }
    fit.then(|| Own {
        params: order,
        callee: Callee::Local {
            at: kick.function.head.at,
            name: kick.function.head.name.clone(),
        },
        reads: sites.iter().any(|site| site.task.is_some()),
        widths,
        kick: true,
        fresh: false,
    })
}

/// Writes `f` with its calls of the step functions of `own` as calls of their methods; `None` where none is.
fn called(f: &tree::Function, ways: &Ways<'_>, own: &BTreeMap<FunctionKey, Own>) -> Option<Called> {
    let sites = all_sites(&f.body, ways);
    if !sites.iter().any(|site| own.contains_key(&site.step)) || !alone(&f.body, &sites) {
        return None;
    }
    let mut whole = f.clone();
    let shown = rewrite(&mut whole.body, ways, own)?;
    (!shown.is_empty()).then_some(Called { whole, shown })
}

/// The rounds [`write_unit`] takes to settle which step functions are written as their methods; past them none is.
const ROUNDS: usize = 8;

/// The copies of the step functions `own` names, each written as its method; the offsets of those that cannot be.
fn own_methods(
    steps: &BTreeMap<FunctionKey, (tree::Function, Vec<Field>, TypeKey)>,
    ways: &Ways<'_>,
    own: &BTreeMap<FunctionKey, Own>,
    filled: hoist::Filled<'_>,
) -> (BTreeMap<FunctionKey, Written>, Vec<FunctionKey>) {
    let mut made = BTreeMap::new();
    let mut refused = Vec::new();
    for (step, how) in own {
        if step.program() != ways.program || how.kick {
            continue;
        }
        let Some((f, fields, key)) = steps.get(step) else {
            refused.push(*step);
            continue;
        };
        // The readings of the machine's fields are taken off: the copy reads them as variables.
        let mut bare = f.clone();
        kick::unfielded(&mut bare.body, &BTreeSet::from([*key]));
        let first = called(&bare, ways, own);
        let base = first.as_ref().map_or(&bare, |c| &c.whole);
        // ⚠ A field no call copies holds what the machine held before: the step must write it first,
        // unless every call makes its machine in a fresh local where uncopied fields start zero.
        let mut hoisted = match hoist::hoisted(
            base,
            Machine::Param,
            fields,
            &[],
            &how.params,
            &how.widths,
            filled,
        ) {
            Some(hoisted) if hoisted.unset().is_empty() || how.fresh => hoisted,
            _ => {
                match ways.agreed.contains_key(step) {
                    true => {
                        tracing::warn!(step = ?step, "a step every program agreed on is not written as its method")
                    }
                    false => {
                        tracing::debug!(step = ?step, "a step is not written as its method: its fields do not read as variables, or one is read before it is written")
                    }
                }
                refused.push(*step);
                continue;
            }
        };
        hoisted.zero_unset();
        let mut whole = hoisted.whole.clone();
        // A method whose calls read its task hands that task back: a `return` of it out of sight
        // heads the method as one of a task.
        let handed = how.reads;
        if handed {
            let Some(stand) = hoisted.stand() else {
                refused.push(*step);
                continue;
            };
            let task = Expr::Load {
                ty: crate::gta6::script::ir::Scalar::U64,
                addr: Box::new(Expr::Var(stand)),
                offset: TASK,
            };
            let back = tree::Stmt::Return(Some(task));
            whole
                .body
                .push(tree::Stmt::Sugar(Box::new(Sugar::Hidden(vec![back]))));
        }
        // ⚠ After the `return` of the task: what a `return` of the result stands for ends before it.
        let returned = match hoisted.stand() {
            Some(stand) => returned_in(&mut whole.body, &|first| match unwide(first) {
                Expr::ByteOffset { addr, offset } => {
                    **addr == Expr::Var(stand)
                        && super::constant(offset).is_some_and(|c| c.bits == u64::from(BUILDER))
                }
                _ => false,
            }),
            None => 0,
        };
        made.insert(
            *step,
            Written {
                original: f.clone(),
                whole,
                called: first,
                hoisted: Some(hoisted),
                handed,
                returned,
            },
        );
    }
    (made, refused)
}

/// The types the written code of `unit` names outside the classes `apart` holds: in a method's text, or in a class's statement of itself.
pub(super) fn named_types(unit: &Unit, apart: &BTreeSet<TypeKey>) -> BTreeSet<TypeKey> {
    let mut found = BTreeSet::new();
    for method in &unit.functions {
        print::types_of(&kick::written(&method.function), false, &mut found);
    }
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        open.extend(&class.nested);
        if apart.contains(&class.key) {
            continue;
        }
        found.extend(class.base);
        found.extend(class.interfaces.iter().copied());
        for field in &class.fields {
            print::kind_types(&field.kind, &mut found);
        }
        for method in &class.methods {
            let receiver = !method.is_static;
            print::types_of(&kick::written(&method.function), receiver, &mut found);
        }
    }
    found
}

/// Writes the methods of `unit` as the `async` methods they were compiled from: each call of a method whose kick-off was written in line as the call of it, its step function as the method, and the fields of the machine a method holds in a local as variables; what was written, each with its way back.
// ⚠ A step function written as its method leaves its class, and a start function only its calls
// called leaves the program: nothing written names either any more. A class left with what the
// compiler alone wrote, and named by nothing written, is not written.
pub fn write_unit(unit: &mut Unit, steps: &BTreeSet<u32>, cx: &Context<'_>) -> Vec<Written> {
    let joined = steps;
    let iterated = match cx.options.on(Pass::Iterators) {
        true => super::iterated::written(unit, cx),
        false => Vec::new(),
    };
    let newer = cx.options.on(Pass::Await) && cx.options.on(Pass::AsyncLocals);
    super::hide_machines_in(unit, steps, cx.project, newer);
    if !newer {
        return iterated;
    }
    // A function only what goes out of sight calls is no more named, and nor is what only it names.
    let helpers = unwritten_helpers(unit, cx);
    if !helpers.is_empty() {
        super::hide_machines_in(unit, steps, cx.project, newer);
    }
    let program = unit.program;
    let starts = starts_of(unit);
    // ⚠ Every call of another program is read as [`across`] read it, so that what is written of a
    // function is what the programs agreed on: only the agreed ones are written as calls of methods.
    let ways = Ways {
        program,
        starts: &starts,
        agreed: &cx.project.outside.asyncs.methods,
    };
    let mut own = owned(unit, cx, &ways, steps, &helpers);
    let mut steps: BTreeMap<FunctionKey, (tree::Function, Vec<Field>, TypeKey)> = BTreeMap::new();
    for class in machines(unit) {
        for method in &class.methods {
            let key = FunctionKey::new(program, method.function.head.at);
            if own.contains_key(&key) {
                steps.insert(
                    key,
                    (method.function.clone(), class.fields.clone(), class.key),
                );
            }
        }
    }
    let mut made = BTreeMap::new();
    let mut settled = false;
    for _ in 0..ROUNDS {
        let (done, refused) = own_methods(&steps, &ways, &own, hoist::Filled::of(cx));
        made = done;
        if refused.is_empty() {
            settled = true;
            break;
        }
        for step in refused {
            own.remove(&step);
        }
    }
    if !settled {
        own.clear();
        made.clear();
    }
    let gone_starts: BTreeSet<u32> = starts
        .iter()
        .filter(|(_, step)| own.contains_key(&FunctionKey::new(program, **step)))
        .map(|(start, _)| *start)
        .collect();
    let mut written: Vec<Written> = made.values().cloned().collect();
    for method in every(unit) {
        let at = method.function.head.at;
        if own.contains_key(&FunctionKey::new(program, at)) || gone_starts.contains(&at) {
            continue;
        }
        let fielded = called(&method.function, &ways, &own);
        let base = fielded.as_ref().map_or(&method.function, |c| &c.whole);
        // ⚠ The copy reads the machine's fields as variables, out of sight too: its calls are written
        // from the function with those readings taken off, so the runs they hide are the copy's.
        let (first, hoisted) = match hoist::local_owners(base, unit, &helpers) {
            Some(owners) => {
                let mut bare = method.function.clone();
                kick::unfielded(&mut bare.body, &owners);
                let first = called(&bare, &ways, &own);
                let base = first.as_ref().map_or(&bare, |c| &c.whole);
                match hoist::hoisted_local(base, &owners, cx) {
                    Some(hoisted) => (first, Some(hoisted)),
                    None => (fielded, None),
                }
            }
            None => (fielded, None),
        };
        let mut whole = match (&hoisted, &first) {
            (Some(hoisted), _) => hoisted.whole.clone(),
            (None, Some(first)) => first.whole.clone(),
            (None, None) => continue,
        };
        let local = hoisted
            .as_ref()
            .and_then(|_| hoist::machine_local(&whole.body));
        let returned = match local {
            Some(local) => returned_in(&mut whole.body, &|first| {
                hoist::into_machine(first, Machine::Local(local)) == Some(BUILDER)
            }),
            None => 0,
        };
        written.push(Written {
            original: method.function.clone(),
            whole,
            called: first,
            hoisted,
            handed: false,
            returned,
        });
    }
    let twins = twin::twins(unit, &written, &own, joined, &starts, &helpers, cx);
    apply(unit, &written, &own, &gone_starts, &twins, cx);
    written.extend(iterated);
    written
}

/// Leaves out of what `unit` writes each free function that only what the compiler alone wrote calls, the runtime's code an await hands control back through; those it left out.
// ⚠ One no call names is the program's own code, and stays; so does one another program may reach.
fn unwritten_helpers(unit: &mut Unit, cx: &Context<'_>) -> Vec<Method> {
    let program = unit.program;
    let alone_program = print::unimported(program, cx.project);
    let mut shown: BTreeMap<u32, u32> = BTreeMap::new();
    let mut all: BTreeMap<u32, u32> = BTreeMap::new();
    for method in every(unit) {
        let at = method.function.head.at;
        let mut own_shown = BTreeMap::new();
        kick::names_in(
            &kick::written(&method.function).body,
            program,
            &mut own_shown,
        );
        let mut own_all = BTreeMap::new();
        kick::names_in(&method.function.body, program, &mut own_all);
        // A function's calls of itself are no way in to it.
        own_shown.remove(&at);
        own_all.remove(&at);
        for (to, n) in own_shown {
            *shown.entry(to).or_default() += n;
        }
        for (to, n) in own_all {
            *all.entry(to).or_default() += n;
        }
    }
    let goes = |method: &Method| {
        let at = method.function.head.at;
        let count = |held: &BTreeMap<u32, u32>| held.get(&at).copied().unwrap_or_default();
        kick::starter(method)
            && count(&shown) == 0
            && count(&all) > 0
            && !kick::awaits(&method.function.body)
            && (alone_program
                || !cx
                    .project
                    .reached_from_outside(FunctionKey::new(program, at)))
    };
    let (gone, kept): (Vec<Method>, Vec<Method>) = std::mem::take(&mut unit.functions)
        .into_iter()
        .partition(|m| goes(m));
    unit.functions = kept;
    gone
}

/// Whether what the source level writes of `unit` outside the class `key` names the class: a class's base, interfaces or fields, or the text of a method whose code names it.
pub(super) fn printed(unit: &Unit, key: TypeKey, cx: &Context<'_>) -> bool {
    let name = crate::gta6::script::project::types::display(cx.project, cx.names, key);
    let mut open: Vec<(&Class, bool)> = unit.classes.iter().map(|class| (class, false)).collect();
    let mut methods: Vec<&Method> = unit.functions.iter().collect();
    while let Some((class, inside)) = open.pop() {
        let inside = inside || class.key == key;
        if !inside {
            let mut found: BTreeSet<TypeKey> = class.base.into_iter().collect();
            found.extend(class.interfaces.iter().copied());
            for field in &class.fields {
                print::kind_types(&field.kind, &mut found);
            }
            if found.contains(&key) {
                return true;
            }
            methods.extend(&class.methods);
        }
        open.extend(class.nested.iter().map(|nested| (nested, inside)));
    }
    methods.into_iter().any(|method| {
        // ⚠ A head is written with the kinds the project proves of its function.
        let at = FunctionKey::new(method.function.head.program, method.function.head.at);
        let mut headed = BTreeSet::new();
        if let Some(signature) = cx.project.signatures.get(&at) {
            print::kind_types(&signature.result, &mut headed);
            for param in &signature.params {
                print::kind_types(&param.kind, &mut headed);
            }
        }
        if headed.contains(&key) {
            return true;
        }
        let mut found = BTreeSet::new();
        print::types_of(
            &kick::written(&method.function),
            !method.is_static,
            &mut found,
        );
        if !found.contains(&key) {
            return false;
        }
        let mut text = String::new();
        print::function_in(&mut text, &method.function, cx);
        text.contains(&name)
    })
}

/// Puts what [`write_unit`] wrote in `unit`: each method its copy, each step function written as its method among the program's functions, and no start function it leaves uncalled.
fn apply(
    unit: &mut Unit,
    written: &[Written],
    own: &BTreeMap<FunctionKey, Own>,
    gone_starts: &BTreeSet<u32>,
    twins: &BTreeSet<u32>,
    cx: &Context<'_>,
) {
    let program = unit.program;
    let copies: BTreeMap<u32, &Written> = written.iter().map(|w| (w.original.head.at, w)).collect();
    let mut emptied: BTreeSet<TypeKey> = BTreeSet::new();
    // The machine each step function written as its method leaves.
    let mut left: BTreeMap<u32, TypeKey> = BTreeMap::new();
    let mut moved: Vec<Method> = Vec::new();
    unit.functions
        .retain(|m| !gone_starts.contains(&m.function.head.at));
    let mut open: Vec<&mut Class> = unit.classes.iter_mut().collect();
    let mut lists: Vec<&mut Vec<Method>> = Vec::new();
    while let Some(class) = open.pop() {
        let key = class.key;
        let machine = class.kind == ClassKind::StateMachine;
        let Class {
            methods, nested, ..
        } = class;
        let before = methods.len();
        methods.retain(|m| {
            let at = m.function.head.at;
            let leaves = machine
                && (own.contains_key(&FunctionKey::new(program, at)) || twins.contains(&at));
            if leaves {
                left.insert(at, key);
                if let Some(copy) = copies.get(&at) {
                    moved.push(Method {
                        function: copy.whole.clone(),
                        role: Role::Method,
                        is_static: true,
                        is_async: true,
                        slot: None,
                        overrides: false,
                    });
                }
            }
            let start = gone_starts.contains(&at) && kick::starter(m);
            !leaves && !start
        });
        if machine && methods.len() < before {
            emptied.insert(key);
        }
        lists.push(methods);
        open.extend(nested.iter_mut());
    }
    for methods in lists {
        for method in methods.iter_mut() {
            if let Some(copy) = copies.get(&method.function.head.at) {
                method.function = copy.whole.clone();
            }
        }
    }
    for method in unit.functions.iter_mut() {
        if let Some(copy) = copies.get(&method.function.head.at) {
            method.function = copy.whole.clone();
        }
    }
    unit.functions.extend(moved);
    unit.functions.sort_by_key(|m| m.function.head.at);
    // A machine left with what the compiler alone wrote is not written, where nothing written names
    // it: in this program by its text, in any other by what the project or every program agreed.
    let alone_program = print::unimported(program, cx.project);
    let named = named_types(unit, &emptied);
    let agreed: BTreeSet<TypeKey> = (cx.project.outside.asyncs.methods.values())
        .filter(|method| method.unseen && method.step.program() == program)
        .filter_map(|method| left.get(&method.step.at()).copied())
        .collect();
    let goes = |class: &Class| {
        let unseen = alone_program
            || agreed.contains(&class.key)
            || !cx.project.outside.type_seen(class.key);
        let own = (class.methods.iter()).all(|m| compilers_own(&m.function.body));
        let left = emptied.contains(&class.key) && own && unseen;
        // ⚠ A variable of the type may be declared in no text: what is written is read for its name.
        let named = named.contains(&class.key) && (!left || printed(unit, class.key, cx));
        let fits = left && !named;
        if emptied.contains(&class.key) && !fits {
            tracing::debug!(
                program,
                class = %format!("{:016X}", class.key.0),
                own,
                named,
                unseen,
                "a machine left with no step is written"
            );
        }
        fits
    };
    let mut going: BTreeSet<TypeKey> = BTreeSet::new();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        if goes(class) {
            going.insert(class.key);
        }
        open.extend(&class.nested);
    }
    let mut work: Vec<&mut Vec<Class>> = vec![&mut unit.classes];
    while let Some(list) = work.pop() {
        // ⚠ A class nested in the machine holds code of the method, a lambda's: it stays written, where the machine stood.
        let mut kept: Vec<Class> = Vec::new();
        list.retain_mut(|class| match going.contains(&class.key) {
            true => {
                kept.append(&mut class.nested);
                false
            }
            false => true,
        });
        list.extend(kept);
        for class in list.iter_mut() {
            work.push(&mut class.nested);
        }
    }
}
