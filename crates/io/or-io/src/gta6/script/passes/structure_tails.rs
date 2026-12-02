//! The `gotos` rules over the finished statements: a `goto` that says nothing goes, and a `goto`
//! to a short tail that leaves is that tail.
//!
//! ⚠ The second writes statements twice, which nothing else in the pass does: a tail of at most
//! [`TAIL`] simple statements and the statement that leaves, copied to each `goto` that names it.
//! Each path still runs one copy and then leaves as the tail did, so what runs is what ran.
//!
//! The pass `tails` adds [`landed`]: a `goto` to code that leaves after at most [`LANDED`] simple
//! statements with no call, followed through the ends of lists, `break`s of other constructs and
//! jumps, is that code.

use std::collections::HashMap;

use crate::gta6::script::ir::{self, Expr};
use crate::gta6::script::tree::{Label, Stmt};

use super::leaves;

/// The simple statements a tail may hold in front of its leaving statement to be copied.
const TAIL: usize = 2;

/// A tail to copy, and the constructs its last statement leaves where the tail stands.
struct Tail {
    stmts: Vec<Stmt>,
    /// The loop or switch a `break` leaves there and the loop a `continue` goes round, by [`each_list`]'s numbers.
    brk: u32,
    cont: u32,
}

impl Tail {
    /// Whether the tail's last statement, in a list with these numbers, leaves to where it leaves from its own.
    fn leaves_alike(&self, brk: u32, cont: u32) -> bool {
        match self.stmts.last() {
            Some(Stmt::Break) => self.brk == brk,
            Some(Stmt::Continue) => self.cont == cont,
            _ => true,
        }
    }
}

/// Calls `f` on every list of `body` with the number of the loop or switch a `break` in it leaves and of the loop a `continue` in it goes round; 0 is none.
// ⚠ A walk gives a construct the number the walk before gave it only while no loop and no switch
// was added, dropped or moved in between.
fn each_list(body: &mut Vec<Stmt>, mut f: impl FnMut(&mut Vec<Stmt>, u32, u32)) {
    let mut next = 1u32;
    let mut work: Vec<(&mut Vec<Stmt>, u32, u32)> = vec![(body, 0, 0)];
    while let Some((list, brk, cont)) = work.pop() {
        f(&mut *list, brk, cont);
        for stmt in list {
            match stmt {
                Stmt::If { then, els, .. } => {
                    work.push((then, brk, cont));
                    work.push((els, brk, cont));
                }
                Stmt::Switch { cases, .. } => {
                    let id = next;
                    next += 1;
                    work.extend(cases.iter_mut().map(|case| (&mut case.body, id, cont)));
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    let id = next;
                    next += 1;
                    work.push((body, id, id));
                }
                _ => {}
            }
        }
    }
}

/// Drops the entries of `list` that `gone` marks.
fn without(list: &mut Vec<Stmt>, gone: &[bool]) {
    let mut at = 0;
    list.retain(|_| {
        at += 1;
        !gone[at - 1]
    });
}

/// Drops each `goto` to the label that stands right after it, with only labels between; whether one went.
pub(super) fn next_gotos(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) -> bool {
    let mut changed = false;
    each_list(body, |list, _, _| {
        if !list.iter().any(|stmt| matches!(stmt, Stmt::Goto(_))) {
            return;
        }
        // From the end: the labels that stand where control is once `list[i]` has run on.
        let mut here: Vec<Label> = Vec::new();
        let mut gone = vec![false; list.len()];
        for (i, stmt) in list.iter().enumerate().rev() {
            match stmt {
                Stmt::Label(label) => here.push(*label),
                Stmt::Goto(label) if here.contains(label) => {
                    gone[i] = true;
                    if let Some(count) = named.get_mut(label) {
                        *count = count.saturating_sub(1);
                    }
                }
                _ => here.clear(),
            }
        }
        if gone.contains(&true) {
            without(list, &gone);
            changed = true;
        }
    });
    changed
}

/// Where the tail under the label `list[i]` starts and ends: past the labels there, simple statements and the statement that leaves.
fn tail_at(list: &[Stmt], i: usize) -> Option<(usize, usize)> {
    let labels = list[i..]
        .iter()
        .take_while(|stmt| matches!(stmt, Stmt::Label(_)))
        .count();
    let start = i + labels;
    let simples = list[start..]
        .iter()
        .take_while(|stmt| matches!(stmt, Stmt::Simple(_)))
        .take(TAIL + 1)
        .count();
    let end = start + simples;
    let leaving = matches!(
        list.get(end),
        Some(Stmt::Return(_) | Stmt::Unreachable | Stmt::Break | Stmt::Continue)
    );
    (simples <= TAIL && leaving).then_some((start, end + 1))
}

/// The tail that `stmt`, standing in a list with these numbers, is written as: it is a `goto` to one that leaves alike from there.
fn copy_for<'a>(
    tails: &'a HashMap<Label, Tail>,
    stmt: &Stmt,
    brk: u32,
    cont: u32,
) -> Option<(Label, &'a Tail)> {
    match stmt {
        Stmt::Goto(label) => tails
            .get(label)
            .filter(|tail| tail.leaves_alike(brk, cont))
            .map(|tail| (*label, tail)),
        _ => None,
    }
}

/// Writes each `goto` to a short tail that leaves as that tail, and drops the tail where nothing runs into it any more; whether one was written.
// A `return` leaves alike from anywhere; a `break` or a `continue` only from inside the construct
// it leaves where the tail stands.
pub(super) fn copied(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) -> bool {
    let mut tails: HashMap<Label, Tail> = HashMap::new();
    each_list(body, |list, brk, cont| {
        let list: &[Stmt] = &*list;
        for (i, stmt) in list.iter().enumerate() {
            if let Stmt::Label(label) = stmt {
                if let Some((start, end)) = tail_at(list, i) {
                    let stmts = list[start..end].to_vec();
                    tails.insert(*label, Tail { stmts, brk, cont });
                }
            }
        }
    });
    if tails.is_empty() {
        return false;
    }

    let mut changed = false;
    each_list(body, |list, brk, cont| {
        let copies = |stmt: &Stmt| copy_for(&tails, stmt, brk, cont).is_some();
        if !list.iter().any(copies) {
            return;
        }
        let mut out: Vec<Stmt> = Vec::with_capacity(list.len() + TAIL);
        for stmt in list.drain(..) {
            match copy_for(&tails, &stmt, brk, cont) {
                Some((label, tail)) => {
                    out.extend(tail.stmts.iter().cloned());
                    if let Some(count) = named.get_mut(&label) {
                        *count = count.saturating_sub(1);
                    }
                }
                None => out.push(stmt),
            }
        }
        *list = out;
        changed = true;
    });
    if !changed {
        return false;
    }

    // A tail no `goto` names any more, behind a statement that leaves, is reached by nothing:
    // every jump to it took its copy.
    each_list(body, |list, _, _| {
        let mut gone: Vec<bool> = Vec::new();
        let stmts: &[Stmt] = &*list;
        let mut i = 1;
        while i < stmts.len() {
            let dead = match &stmts[i] {
                Stmt::Label(label) if tails.contains_key(label) && leaves(&stmts[i - 1]) => {
                    tail_at(stmts, i).filter(|(start, _)| {
                        stmts[i..*start].iter().all(|stmt| match stmt {
                            Stmt::Label(label) => named.get(label).copied().unwrap_or(0) == 0,
                            _ => false,
                        })
                    })
                }
                _ => None,
            };
            match dead {
                Some((_, end)) => {
                    gone.resize(stmts.len(), false);
                    gone[i..end].fill(true);
                    i = end;
                }
                None => i += 1,
            }
        }
        if !gone.is_empty() {
            without(list, &gone);
        }
    });
    true
}

/// The simple statements with no call a `goto` may be written as under the pass `tails`, before the statement that leaves.
pub(crate) const LANDED: usize = 3;

/// What the header says of the copies the pass `tails` writes.
pub(crate) const LANDED_SAID: &str = "a jump to code of at most 3 statements with no call \
                                       that then leaves, or runs on to where the jump would, \
                                       is written as a copy of that code, ending as it ends, \
                                       where the jump stood";

/// The steps one copy may follow, through ends of lists and jumps, before it is given up.
const STEPS: usize = 64;

/// How a list of [`Lists`] is entered, and so where control goes once it runs off its end.
#[derive(Clone, Copy)]
enum Up {
    /// The function's body.
    Top,
    /// An arm of the `if` at `at` of list `parent`.
    Arm { parent: usize, at: usize },
    /// The body of the loop numbered `looped`.
    Body { looped: u32 },
    /// A body of the switch at `at` of list `parent`; `next` is the list of the body after it.
    Case {
        parent: usize,
        at: usize,
        next: Option<usize>,
    },
}

/// Every list of a body, numbered as they are pushed: the same tree numbers alike each time.
struct Lists<'a> {
    lists: Vec<(&'a [Stmt], Up, u32, u32)>,
    /// Where each loop and switch stands, by [`each_list`]'s numbers.
    constructs: HashMap<u32, (usize, usize)>,
    labels: HashMap<Label, (usize, usize)>,
}

impl<'a> Lists<'a> {
    fn of(body: &'a [Stmt]) -> Lists<'a> {
        let mut lists: Vec<(&'a [Stmt], Up, u32, u32)> = vec![(body, Up::Top, 0, 0)];
        let mut constructs = HashMap::new();
        let mut labels = HashMap::new();
        let mut next = 1u32;
        let mut work = vec![0usize];
        while let Some(id) = work.pop() {
            let (list, _, brk, cont) = lists[id];
            for (at, stmt) in list.iter().enumerate() {
                match stmt {
                    Stmt::Label(label) => {
                        labels.insert(*label, (id, at));
                    }
                    Stmt::If { then, els, .. } => {
                        for arm in [then, els] {
                            lists.push((arm, Up::Arm { parent: id, at }, brk, cont));
                            work.push(lists.len() - 1);
                        }
                    }
                    Stmt::Switch { cases, .. } => {
                        let switch = next;
                        next += 1;
                        constructs.insert(switch, (id, at));
                        let first = lists.len();
                        for (k, case) in cases.iter().enumerate() {
                            let next = (k + 1 < cases.len()).then_some(first + k + 1);
                            let up = Up::Case {
                                parent: id,
                                at,
                                next,
                            };
                            lists.push((&case.body, up, switch, cont));
                            work.push(lists.len() - 1);
                        }
                    }
                    Stmt::While { body, .. }
                    | Stmt::DoWhile { body, .. }
                    | Stmt::For { body, .. } => {
                        let looped = next;
                        next += 1;
                        constructs.insert(looped, (id, at));
                        lists.push((body, Up::Body { looped }, looped, looped));
                        work.push(lists.len() - 1);
                    }
                    _ => {}
                }
            }
        }
        Lists {
            lists,
            constructs,
            labels,
        }
    }

    /// Where control goes once it runs off `list` from `at`: the first statement it comes to, `None` where it goes round a loop or leaves the function.
    fn settled(&self, mut list: usize, mut at: usize) -> Option<(usize, usize)> {
        for _ in 0..STEPS {
            let (stmts, up, ..) = *self.lists.get(list)?;
            if at < stmts.len() {
                return Some((list, at));
            }
            (list, at) = match up {
                Up::Arm { parent, at: of } => (parent, of + 1),
                Up::Case {
                    next: Some(next), ..
                } => (next, 0),
                Up::Case { parent, at: of, .. } => (parent, of + 1),
                Up::Body { .. } | Up::Top => return None,
            };
        }
        None
    }

    /// What a `goto label` standing where a `break` leaves `brk` and a `continue` goes round `cont` is written as: the code at the label, through ends of lists and jumps, up to a statement that leaves alike from there, or up to `next`, where control goes from the `goto` once it runs on.
    fn copy(
        &self,
        label: Label,
        (brk, cont): (u32, u32),
        next: Option<(usize, usize)>,
        void: bool,
    ) -> Option<Vec<Stmt>> {
        let (mut list, mut at) = *self.labels.get(&label)?;
        let mut out: Vec<Stmt> = Vec::new();
        for _ in 0..STEPS {
            // The code comes to where the `goto` would run on to: the copy runs on there too.
            if next == Some((list, at)) {
                return Some(out);
            }
            let (stmts, up, here_brk, here_cont) = *self.lists.get(list)?;
            let Some(stmt) = stmts.get(at) else {
                // Run off the end of the list.
                match up {
                    Up::Top if void => out.push(Stmt::Return(None)),
                    Up::Top => return None,
                    Up::Arm { parent, at: of } => {
                        (list, at) = (parent, of + 1);
                        continue;
                    }
                    Up::Body { looped } if looped == cont => out.push(Stmt::Continue),
                    Up::Body { .. } => return None,
                    Up::Case {
                        next: Some(next), ..
                    } => {
                        (list, at) = (next, 0);
                        continue;
                    }
                    Up::Case { parent, at: of, .. } => {
                        (list, at) = (parent, of + 1);
                        continue;
                    }
                }
                return Some(out);
            };
            match stmt {
                Stmt::Label(_) => at += 1,
                Stmt::Simple(simple) if out.len() < LANDED && !calls(simple) => {
                    out.push(stmt.clone());
                    at += 1;
                }
                Stmt::Return(value) if value.as_ref().is_none_or(|v| !makes(v)) => {
                    out.push(stmt.clone());
                    return Some(out);
                }
                Stmt::Unreachable => {
                    out.push(Stmt::Unreachable);
                    return Some(out);
                }
                Stmt::Break if here_brk == brk => {
                    out.push(Stmt::Break);
                    return Some(out);
                }
                // A `break` that leaves another construct goes on past it.
                Stmt::Break => {
                    (list, at) = self.constructs.get(&here_brk).map(|(l, a)| (*l, a + 1))?
                }
                Stmt::Continue if here_cont == cont => {
                    out.push(Stmt::Continue);
                    return Some(out);
                }
                Stmt::Goto(next) => (list, at) = *self.labels.get(next)?,
                _ => return None,
            }
        }
        None
    }
}

/// Whether evaluating `e` calls or makes an object.
fn makes(e: &Expr) -> bool {
    let mut found = false;
    e.walk(&mut |node| {
        found |= matches!(
            node,
            Expr::Call { .. } | Expr::NewObject(_) | Expr::NewArray { .. }
        )
    });
    found
}

fn calls(stmt: &ir::Stmt) -> bool {
    let mut found = false;
    stmt.each_expr(&mut |e| found |= makes(e));
    found
}

/// Calls `f` on every list of `body` by the numbers [`Lists::of`] gives them.
fn each_numbered(body: &mut Vec<Stmt>, mut f: impl FnMut(usize, &mut Vec<Stmt>)) {
    let mut count = 1usize;
    let mut work: Vec<(usize, &mut Vec<Stmt>)> = vec![(0, body)];
    while let Some((id, list)) = work.pop() {
        f(id, &mut *list);
        for stmt in list {
            let lists: Vec<&mut Vec<Stmt>> = match stmt {
                Stmt::If { then, els, .. } => vec![then, els],
                Stmt::Switch { cases, .. } => cases.iter_mut().map(|case| &mut case.body).collect(),
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    vec![body]
                }
                _ => Vec::new(),
            };
            for list in lists {
                work.push((count, list));
                count += 1;
            }
        }
    }
}

/// Labels and `goto`s in `stmt`, counted by label.
fn jumps(stmt: &Stmt, gotos: &mut Vec<Label>) -> bool {
    let mut labelled = false;
    let mut work = vec![stmt];
    while let Some(stmt) = work.pop() {
        match stmt {
            Stmt::Label(_) => labelled = true,
            Stmt::Goto(label) => gotos.push(*label),
            Stmt::If { then, els, .. } => work.extend(then.iter().chain(els)),
            Stmt::Switch { cases, .. } => work.extend(cases.iter().flat_map(|case| &case.body)),
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                work.extend(body)
            }
            // What a construct holds is not looked into: it may hold a label.
            Stmt::Sugar(_) => labelled = true,
            _ => {}
        }
    }
    labelled
}

/// Drops what stands between a statement that leaves and the next label a `goto` names, where it holds no label; whether any went.
fn unreached(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) -> bool {
    let mut changed = false;
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let mut out: Vec<Stmt> = Vec::with_capacity(list.len());
        let mut dead = false;
        for stmt in list.drain(..) {
            if let Stmt::Label(label) = &stmt {
                dead &= named.get(label).copied().unwrap_or(0) == 0;
            }
            let mut gotos = Vec::new();
            let held = jumps(&stmt, &mut gotos);
            if dead && !matches!(stmt, Stmt::Label(_)) && !held {
                for label in gotos {
                    if let Some(count) = named.get_mut(&label) {
                        *count = count.saturating_sub(1);
                    }
                }
                changed = true;
                continue;
            }
            // A construct entered by a label inside it may run off into what follows.
            dead = match held && !matches!(stmt, Stmt::Label(_)) {
                true => leaves(&stmt),
                false => dead || leaves(&stmt),
            };
            out.push(stmt);
        }
        *list = out;
        for stmt in list.iter_mut() {
            work.extend(super::nested(stmt));
        }
    }
    changed
}

/// Writes each `goto` whose label leads, through at most [`LANDED`] simple statements with no call, to a statement that leaves alike from where the `goto` stands, or to where the `goto` would run on to, as a copy of that code; whether one was written.
// Every path still runs one copy of each statement and leaves as it did: a `break` or a
// `continue` only where it leaves the same construct from the `goto`, a `break` of another
// construct followed to what comes after it, and the end of a list to where its construct goes
// on. ⚠ The statements are written twice, which the header says; code no jump reaches any more
// is then dropped.
pub(super) fn landed(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>, void: bool) -> bool {
    let mut copies: HashMap<(usize, usize), Vec<Stmt>> = HashMap::new();
    {
        let lists = Lists::of(body);
        for (id, (list, _, brk, cont)) in lists.lists.iter().enumerate() {
            for (at, stmt) in list.iter().enumerate() {
                if let Stmt::Goto(label) = stmt {
                    let next = lists.settled(id, at + 1);
                    if let Some(copy) = lists.copy(*label, (*brk, *cont), next, void) {
                        copies.insert((id, at), copy);
                    }
                }
            }
        }
    }
    if copies.is_empty() {
        return false;
    }
    each_numbered(body, |id, list| {
        if !(0..list.len()).any(|at| copies.contains_key(&(id, at))) {
            return;
        }
        let mut out: Vec<Stmt> = Vec::with_capacity(list.len());
        for (at, stmt) in list.drain(..).enumerate() {
            match (copies.remove(&(id, at)), &stmt) {
                (Some(copy), Stmt::Goto(label)) => {
                    if let Some(count) = named.get_mut(label) {
                        *count = count.saturating_sub(1);
                    }
                    out.extend(copy);
                }
                _ => out.push(stmt),
            }
        }
        *list = out;
    });
    for _ in 0..STEPS {
        let mut changed = unreached(body, named);
        changed |= dropped_labels(body, named);
        if !changed {
            break;
        }
    }
    true
}

/// Drops each label no `goto` names; whether one went.
fn dropped_labels(body: &mut Vec<Stmt>, named: &HashMap<Label, u32>) -> bool {
    let mut changed = false;
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let before = list.len();
        list.retain(|stmt| match stmt {
            Stmt::Label(label) => named.get(label).copied().unwrap_or(0) > 0,
            _ => true,
        });
        changed |= list.len() != before;
        for stmt in list.iter_mut() {
            work.extend(super::nested(stmt));
        }
    }
    changed
}

#[cfg(test)]
#[path = "structure_tails_tests.rs"]
mod tests;
