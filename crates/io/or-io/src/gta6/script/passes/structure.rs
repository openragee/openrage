//! Structure: blocks back into ifs, loops and switches.

// `graph` rewrites the blocks where a compiler spread one construct over several, `layout` puts
// them in the order a source would state them, and `region` writes each jump as the construct
// that explains it or as a `goto`.
//
// ⚠ No block is copied and none that holds a statement is dropped, so every statement comes out
// once. `Stats::gotos_out` counts the jumps left as `goto`, on the finished tree.
//
// The pass `gotos` adds the rules that take out a `goto` the above leaves: a sparse switch whose
// halves each end in a `return` of their own in `graph`, four choices of region in `region`,
// and the rewrites of the finished statements in `cases`, `exits` and `tails`. ⚠ With it on, a tail of a
// few statements that leaves is written at each `goto` to it, so a statement may come out more
// than once, which `Stats::statements_out` then counts. So may a `switch` body of a few
// assignments and a statement that leaves, written again at the end of a body that runs into it,
// and one or two assignments with no call that an `if` runs on into, written at the end of each
// of its arms. ⚠ A loop's test with no effect may be evaluated once more after the loop, to
// tell a jump out of it from running out.
//
// With the pass `tails` on, a `goto` to code of a few simple statements with no call that then
// leaves alike from where the `goto` stands is written as a copy of that code: ⚠ those
// statements come out more than once, which the header says, and code no jump reaches any more
// is dropped.
//
// With the pass `for` on, a loop whose last `if` steps its counter in one arm and leaves in the
// other puts the arm that leaves first, so that the source level reads the loop as a `for`.
//
// The pass `conditions` writes an `if` whose two arms only give one variable a truth as that
// assignment (`x = a || b`, `x = c ? 1 : 0`), and an `if` that holds only an `if` as `a && b`.

#[path = "structure_cases.rs"]
mod cases;
#[path = "structure_cond.rs"]
mod cond;
#[path = "structure_exits.rs"]
mod exits;
#[path = "structure_graph.rs"]
mod graph;
#[path = "structure_inlined.rs"]
mod inlined;
#[path = "structure_layout.rs"]
mod layout;
#[path = "structure_region.rs"]
mod region;
#[path = "structure_tails.rs"]
mod tails;
pub(crate) use self::inlined::{
    broken, case_heads, entered, name as inlined_name, outlined, INLINED_SAID,
};
pub(crate) use self::tails::LANDED_SAID;

use std::collections::{HashMap, HashSet};

use crate::gta6::script::cfg;
use crate::gta6::script::ir::{Expr, Head, Returns, Var};
use crate::gta6::script::names::Names;
use crate::gta6::script::options::Pass;
use crate::gta6::script::tree::{self, Label, Stmt};
use crate::gta6::script::{Context, Stats};

/// The sweeps given to dropping what the sweep before left unreachable.
const SWEEPS: usize = 4;

/// The times the rules of `exits` go over a body: one rewrite may lay bare the next.
const ROUNDS: usize = 4;

/// Rebuilds `if`, `while`, `do`, `for` and `switch` from the blocks, with a `goto` only where no construct explains a jump.
pub fn run(f: cfg::Function, names: &Names, stats: &mut Stats) -> tree::Function {
    run_in(f, &Context::baseline(names), stats)
}

/// [`run`] as the pipeline calls it: the pass `gotos` of `cx` adds the rules that take out the jumps `run` leaves.
pub fn run_in(f: cfg::Function, cx: &Context<'_>, _stats: &mut Stats) -> tree::Function {
    let gotos = cx.options.on(Pass::Gotos);
    let alone = match gotos {
        true => exits::alone(&f),
        false => HashSet::new(),
    };
    let cfg::Function { head, cfg: flow } = f;
    let blocks = flow.blocks;
    if blocks.is_empty() {
        return tree::Function {
            head,
            body: Vec::new(),
        };
    }
    // A flag an arm sets after its statements is threaded into its test where that leaves no more
    // jumps: the test it is made for may be a loop's way out, which the arm cannot be.
    let (mut flagged, mut flagged_head) = (blocks.clone(), head.clone());
    if !graph::thread_joins(&mut flagged, &mut flagged_head, true) {
        return finished(flagged, flagged_head, cx, &alone);
    }
    let threaded = finished(flagged, flagged_head, cx, &alone);
    let (mut blocks, mut head) = (blocks, head);
    graph::thread_joins(&mut blocks, &mut head, false);
    let kept = finished(blocks, head, cx, &alone);
    match tree::counts(&threaded.body).gotos <= tree::counts(&kept.body).gotos {
        true => threaded,
        false => kept,
    }
}

/// The rest of [`run_in`] once the joins are threaded.
fn finished(
    mut blocks: Vec<cfg::Block>,
    head: Head,
    cx: &Context<'_>,
    alone: &HashSet<Var>,
) -> tree::Function {
    let gotos = cx.options.on(Pass::Gotos);
    graph::switch_trees(&mut blocks, gotos);
    graph::unbias_switches(&mut blocks);
    graph::merge_conditions(&mut blocks);
    let order = layout::order(&blocks);
    let blocks = graph::reordered(blocks, &order);
    let (mut body, mut named) = region::structured(blocks, gotos);
    tidy(&mut body, &mut named);
    // Only a function that still jumps has anything for the rules over statements.
    if gotos && named.values().any(|count| *count > 0) {
        if tails::next_gotos(&mut body, &mut named) {
            tidy(&mut body, &mut named);
        }
        if cases::lifted(&mut body, &mut named) {
            tidy(&mut body, &mut named);
        }
        if cx.options.on(Pass::CaseBodies) && cases::behind(&mut body, &mut named) {
            tidy(&mut body, &mut named);
        }
        if cx.options.on(Pass::CaseBodies) && cases::bodies(&mut body, &mut named) {
            tidy(&mut body, &mut named);
        }
        rounds(&head, &mut body, &mut named, alone, false);
        if tails::copied(&mut body, &mut named) {
            tidy(&mut body, &mut named);
        }
    }
    if cx.options.on(Pass::Tails) && named.values().any(|count| *count > 0) {
        let void = head.returns == Returns::Void;
        if tails::landed(&mut body, &mut named, void) {
            tidy(&mut body, &mut named);
        }
    }
    // A search loop takes in the code it runs out into only for a jump no copy took: a jump to a
    // `return`, or to what a state machine's end is, reads better as that than as a `break`.
    if gotos && named.values().any(|count| *count > 0) {
        rounds(&head, &mut body, &mut named, alone, true);
    }
    // A loop that returns at its top is the loop of the opposite test in a function with no jump too.
    if gotos {
        let private = exits::Private::of(&head, &body, alone);
        if exits::returned_everywhere(&mut body, &mut named, Some(&private)) {
            tidy(&mut body, &mut named);
        }
    }
    // A body that runs into the next is a `goto case` in C#, whether or not a label is named.
    if gotos {
        exits::fallen(&mut body);
    }
    if cx.options.on(Pass::Conditions) {
        let key = crate::gta6::script::ir::FunctionKey::new(head.program, head.at);
        let returns_truth = head.returns == Returns::Cell
            && cx.project.signatures.get(&key).is_none_or(|sig| {
                matches!(
                    sig.result,
                    crate::gta6::script::ir::Kind::Bool | crate::gta6::script::ir::Kind::Unknown
                )
            });
        cond::truths(&mut body, returns_truth);
    }
    // Only for the `for` it lets the source level read: the loop is no nearer the source without one.
    if cx.options.on(Pass::For) {
        exits::steps_last(&mut body);
    }
    plain_defaults(&mut body);
    // A void function returns by running off its end.
    if head.returns == Returns::Void && matches!(body.last(), Some(Stmt::Return(None))) {
        body.pop();
    }
    tree::Function { head, body }
}

/// The rounds of [`exits::rewritten`] over `body`, [`exits`]' search loop among them where `seek`.
fn rounds(
    head: &Head,
    body: &mut Vec<Stmt>,
    named: &mut HashMap<Label, u32>,
    alone: &HashSet<Var>,
    seek: bool,
) {
    for _ in 0..ROUNDS {
        let private = exits::Private::of(head, body, alone);
        if !exits::rewritten(body, named, Some(&private), seek) {
            break;
        }
        tidy(body, named);
    }
}

/// Whether a statement only leaves: nothing written after it in its list runs unless a label is there.
fn leaves(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::Return(_) | Stmt::Break | Stmt::Continue | Stmt::Goto(_) | Stmt::Unreachable
    )
}

/// Whether control never runs off the end of `stmt`: a `switch` with a `default` whose last body ends by leaving and that no `break` leaves, a switch over tests every arm and default of which end so, or a loop with no test that no `break` leaves.
// ⚠ A `break` in a source construct's statements, but a `foreach`'s, is taken to leave it.
pub(crate) fn never_runs_off(stmt: &Stmt) -> bool {
    let (lists, inside): (Vec<&Vec<Stmt>>, &[Stmt]) = match stmt {
        Stmt::Switch { cases, .. } => {
            let defaulted = cases.iter().any(|case| case.labels.contains(&None));
            match cases.last() {
                Some(last) if defaulted => {
                    (cases.iter().map(|case| &case.body).collect(), &last.body)
                }
                _ => return false,
            }
        }
        Stmt::While { cond, body } | Stmt::DoWhile { body, cond } if exits::forever(cond) => {
            (vec![body], &[])
        }
        Stmt::For {
            cond: None, body, ..
        } => (vec![body], &[]),
        // No arm of a switch over tests runs into the next, and none holds a `break`.
        Stmt::Sugar(sugar) => {
            let tree::Sugar::SwitchOn { arms, default } = &**sugar else {
                return false;
            };
            let ended = |body: &[Stmt]| ends(body) && !breaks_out(body);
            return !default.is_empty()
                && ended(default)
                && arms.iter().all(|arm| ended(&arm.body));
        }
        _ => return false,
    };
    let switch = matches!(stmt, Stmt::Switch { .. });
    !lists.iter().any(|list| breaks_out(list)) && (!switch || ends(inside))
}

/// Whether a `break` in `list` leaves the construct `list` is a body of: one in a source construct's statements is taken to.
fn breaks_out(list: &[Stmt]) -> bool {
    let mut work: Vec<&[Stmt]> = vec![list];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Break => return true,
                // A group is simple statements, and a `foreach` takes the `break`s in it.
                Stmt::Sugar(sugar) => match &**sugar {
                    tree::Sugar::Group { .. }
                    | tree::Sugar::Throw(_)
                    | tree::Sugar::Foreach { .. } => {}
                    other => work.extend(other.parts().bodies),
                },
                Stmt::If { then, els, .. } => {
                    work.push(then);
                    work.push(els);
                }
                _ => {}
            }
        }
    }
    false
}

/// Whether control never runs off the end of `list`: it ends in a statement that leaves, an `if` both of whose arms end so, or a construct of [`never_runs_off`].
fn ends(list: &[Stmt]) -> bool {
    let mut open = vec![list];
    while let Some(list) = open.pop() {
        match list.last() {
            Some(stmt) if leaves(stmt) => {}
            Some(Stmt::Sugar(sugar)) if matches!(**sugar, tree::Sugar::Throw(_)) => {}
            Some(Stmt::If { then, els, .. }) if !then.is_empty() && !els.is_empty() => {
                open.push(then);
                open.push(els);
            }
            Some(stmt) if never_runs_off(stmt) => {}
            _ => return false,
        }
    }
    true
}

/// The lists of statements nested in `stmt`.
fn nested(stmt: &mut Stmt) -> Vec<&mut Vec<Stmt>> {
    match stmt {
        Stmt::If { then, els, .. } => vec![then, els],
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            vec![body]
        }
        Stmt::Switch { cases, .. } => cases.iter_mut().map(|case| &mut case.body).collect(),
        _ => Vec::new(),
    }
}

/// Drops each label no `goto` names and each jump nothing reaches, and turns an `if` with an empty arm in front of a full one.
// A jump right after a statement that only leaves is reached by nothing: a label would stand
// between them otherwise. Dropping a `goto` may leave its label unnamed, hence the sweeps.
fn tidy(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) {
    for _ in 0..SWEEPS {
        let mut dropped = false;
        let mut work: Vec<&mut Vec<Stmt>> = vec![&mut *body];
        while let Some(list) = work.pop() {
            let mut kept: Vec<Stmt> = Vec::with_capacity(list.len());
            for stmt in list.drain(..) {
                if let Stmt::Label(label) = &stmt {
                    if named.get(label).copied().unwrap_or(0) == 0 {
                        continue;
                    }
                }
                if leaves(&stmt) && kept.last().is_some_and(leaves) {
                    if let Stmt::Goto(label) = &stmt {
                        if let Some(count) = named.get_mut(label) {
                            *count = count.saturating_sub(1);
                        }
                        dropped = true;
                    }
                    continue;
                }
                kept.push(stmt);
            }
            *list = kept;
            for stmt in list {
                if let Stmt::If { cond, then, els } = &mut *stmt {
                    if then.is_empty() && !els.is_empty() {
                        let test = std::mem::replace(cond, Expr::GuidEmpty);
                        *cond = cond::negate(test);
                        std::mem::swap(then, els);
                    }
                }
                work.extend(nested(stmt));
            }
        }
        if !dropped {
            break;
        }
    }
}

/// Drops a `default` that only leaves the switch: a value no case names leaves it anyway.
// Only where nothing runs into that case from the one before it.
fn plain_defaults(body: &mut Vec<Stmt>) {
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            if let Stmt::Switch { cases, .. } = &mut *stmt {
                let plain = cases.iter().position(|case| {
                    case.labels.contains(&None) && matches!(case.body.as_slice(), [Stmt::Break])
                });
                // The case before runs into this one unless it ends by leaving.
                let entered = match plain {
                    Some(at) if at > 0 => !cases[at - 1].body.last().is_some_and(leaves),
                    _ => false,
                };
                if let (Some(at), false) = (plain, entered) {
                    cases.remove(at);
                }
            }
            work.extend(nested(stmt));
        }
    }
}

#[cfg(test)]
#[path = "structure_tests.rs"]
mod tests;
