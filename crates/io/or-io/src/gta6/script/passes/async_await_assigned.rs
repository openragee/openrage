//! Which variables a body may read before anything is assigned to them, on the ways the one body
//! the awaits are read as runs from its start.

// A variable is assigned at a point where every way there assigns all of it: what the compiler
// alone wrote is passed over, as the one body never runs it, a label is reached by its jumps as
// well as from the statement before it, and a loop is left with no more than it was entered with
// and each `break` leaves it with.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::ir::{Expr, Head, Stmt, Var};
use crate::gta6::script::passes::sugar_expressions::fills;
use crate::gta6::script::tree::{self, Label, Sugar};
use crate::gta6::script::Project;

/// The rounds given to what each label is reached with; past them every variable is taken as unset.
const ROUNDS: usize = 16;

/// The variables assigned on every way to a point; `None` where no way reaches it.
type Set = Option<BTreeSet<Var>>;

/// The variables of `vars` that `body` may read, or take the address of, before an assignment of the whole of each.
// ⚠ A variable whose address is only ever handed whole to a call, alone in it, that the call is
// proved to fill, as an `out` argument, is set by the call: what it held before is read by none.
// Under `likely`, any such call fills it: C# reads no `ref` argument before it is assigned, so one
// handed a field the compiler made of a variable no statement assigned first is an `out`.
pub(super) fn unset(
    body: &[tree::Stmt],
    vars: &BTreeSet<Var>,
    head: &Head,
    project: &Project,
    likely: bool,
) -> BTreeSet<Var> {
    let fills = |call: &Expr, index: usize| likely || fills(call, index, head, project);
    let outs = filled(body, vars, &fills);
    let mut labels: BTreeMap<Label, BTreeSet<Var>> = BTreeMap::new();
    for _ in 0..ROUNDS {
        let mut walk = Walk {
            vars,
            fills: &fills,
            outs: &outs,
            labels: &labels,
            jumps: BTreeMap::new(),
            breaks: Vec::new(),
            unset: BTreeSet::new(),
        };
        walk.list(body, Some(BTreeSet::new()));
        if walk.jumps == labels {
            return walk.unset;
        }
        labels = walk.jumps;
    }
    vars.clone()
}

/// Where two ways meet.
fn meet(a: Set, b: Set) -> Set {
    match (a, b) {
        (None, other) | (other, None) => other,
        (Some(a), Some(b)) => Some(a.intersection(&b).copied().collect()),
    }
}

/// Whether argument `index` of a call is the address of a variable the call fills.
type Fills<'a> = &'a dyn Fn(&Expr, usize) -> bool;

/// The variables of a call's statement whose whole address it is handed, alone, to fill: each named once in the statement and not its target.
fn handed(stmt: &Stmt, fills: Fills<'_>) -> Vec<Var> {
    let (Stmt::Eval(call) | Stmt::Assign { value: call, .. }) = stmt else {
        return Vec::new();
    };
    let mut inner = call;
    while let Expr::Cast { e, .. } | Expr::Sugar { e, .. } = inner {
        inner = &**e;
    }
    let Expr::Call { args, .. } = inner else {
        return Vec::new();
    };
    let mut named: BTreeMap<Var, usize> = BTreeMap::new();
    stmt.each_expr(&mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                *named.entry(*var).or_default() += 1;
            }
        })
    });
    (args.iter().enumerate())
        .filter_map(|(index, arg)| {
            let mut arg = arg;
            while let Expr::Cast { e, .. } | Expr::Sugar { e, .. } = arg {
                arg = &**e;
            }
            match arg {
                Expr::AddrOf { var, cell: 0 } if fills(inner, index) => Some(*var),
                _ => None,
            }
        })
        .filter(|var| named.get(var) == Some(&1) && !stmt.targets().contains(var))
        .collect()
}

/// The variables of `vars` whose address `body` takes only to hand it whole to a call.
fn filled(body: &[tree::Stmt], vars: &BTreeSet<Var>, fills: Fills<'_>) -> BTreeSet<Var> {
    let mut whole: BTreeMap<Var, usize> = BTreeMap::new();
    let mut taken: BTreeMap<Var, usize> = BTreeMap::new();
    tree::each_simple(body, &mut |stmt| {
        for var in handed(stmt, fills) {
            *whole.entry(var).or_default() += 1;
        }
    });
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::AddrOf { var, .. } = e {
                *taken.entry(*var).or_default() += 1;
            }
        })
    });
    (whole.into_iter())
        .filter(|(var, n)| vars.contains(var) && taken.get(var) == Some(n))
        .map(|(var, _)| var)
        .collect()
}

struct Walk<'a> {
    vars: &'a BTreeSet<Var>,
    fills: Fills<'a>,
    /// The variables an address handed to a call fills.
    outs: &'a BTreeSet<Var>,
    /// What each label is reached with by its jumps, as the round before found.
    labels: &'a BTreeMap<Label, BTreeSet<Var>>,
    /// What each label is reached with by the jumps of this round.
    jumps: BTreeMap<Label, BTreeSet<Var>>,
    /// What each `break` leaves the innermost loop or switch with.
    breaks: Vec<Set>,
    unset: BTreeSet<Var>,
}

impl Walk<'_> {
    fn read(&mut self, e: &Expr, set: &Set) {
        let Some(set) = set else {
            return;
        };
        e.walk(&mut |node| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = node {
                if self.vars.contains(var) && !set.contains(var) {
                    self.unset.insert(*var);
                }
            }
        });
    }

    fn simple(&mut self, stmt: &Stmt, set: Set) -> Set {
        let filled: Vec<Var> = (handed(stmt, self.fills).into_iter())
            .filter(|var| self.outs.contains(var))
            .collect();
        let set = match (set, filled.is_empty()) {
            (Some(mut held), false) => {
                // The address reads nothing of what it points at: what the call fills is set.
                held.extend(filled.iter().copied());
                stmt.each_expr(&mut |e| self.read(e, &Some(held.clone())));
                Some(held)
            }
            (set, _) => {
                stmt.each_expr(&mut |e| self.read(e, &set));
                set
            }
        };
        // ⚠ Only an assignment sets all of a variable: any other write of it may set a part.
        let mut set = set;
        if let (Stmt::Assign { target, .. }, Some(held)) = (stmt, set.as_mut()) {
            if self.vars.contains(target) {
                held.insert(*target);
            }
        }
        set
    }

    fn simples<'s>(&mut self, stmts: impl IntoIterator<Item = &'s Stmt>, mut set: Set) -> Set {
        for stmt in stmts {
            set = self.simple(stmt, set);
        }
        set
    }

    fn list(&mut self, list: &[tree::Stmt], mut set: Set) -> Set {
        for stmt in list {
            set = self.stmt(stmt, set);
        }
        set
    }

    /// A loop's body from `entered`; what the loop is left with by its test or a `break`, and what its test is reached with after a round.
    fn round(&mut self, body: &[tree::Stmt], entered: &Set) -> (Set, Set) {
        self.breaks.push(None);
        let after = self.list(body, entered.clone());
        let broken = self.breaks.pop().flatten();
        (meet(entered.clone(), broken), meet(entered.clone(), after))
    }

    fn stmt(&mut self, stmt: &tree::Stmt, set: Set) -> Set {
        match stmt {
            tree::Stmt::Simple(simple) => self.simple(simple, set),
            tree::Stmt::If { cond, then, els } => {
                self.read(cond, &set);
                let a = self.list(then, set.clone());
                let b = self.list(els, set);
                meet(a, b)
            }
            tree::Stmt::While { cond, body } => {
                self.read(cond, &set);
                let (left, again) = self.round(body, &set);
                self.read(cond, &again);
                left
            }
            tree::Stmt::DoWhile { body, cond } => {
                let (left, again) = self.round(body, &set);
                self.read(cond, &again);
                left
            }
            tree::Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                let mut set = set;
                if let Some(init) = init {
                    set = self.simple(init, set);
                }
                if let Some(cond) = cond {
                    self.read(cond, &set);
                }
                let (left, again) = self.round(body, &set);
                if let Some(step) = step {
                    self.simple(step, again.clone());
                }
                if let Some(cond) = cond {
                    self.read(cond, &again);
                }
                left
            }
            tree::Stmt::Switch { value, cases } => {
                self.read(value, &set);
                self.breaks.push(None);
                let mut fell: Set = None;
                let mut default = false;
                for case in cases {
                    default |= case.labels.contains(&None);
                    fell = self.list(&case.body, meet(set.clone(), fell));
                }
                let broken = self.breaks.pop().flatten();
                let unmatched = if default { None } else { set };
                meet(meet(fell, broken), unmatched)
            }
            tree::Stmt::Break => {
                if let Some(last) = self.breaks.last_mut() {
                    *last = meet(last.take(), set);
                }
                None
            }
            tree::Stmt::Continue | tree::Stmt::Unreachable => None,
            tree::Stmt::Return(value) => {
                if let Some(value) = value {
                    self.read(value, &set);
                }
                None
            }
            tree::Stmt::Goto(label) => {
                if let Some(held) = set {
                    let into = self.jumps.entry(*label).or_insert_with(|| held.clone());
                    *into = into.intersection(&held).copied().collect();
                }
                None
            }
            tree::Stmt::Label(label) => meet(set, self.labels.get(label).cloned()),
            tree::Stmt::Sugar(sugar) => self.sugar(sugar, set),
        }
    }

    fn sugar(&mut self, sugar: &Sugar, set: Set) -> Set {
        match sugar {
            Sugar::Hidden(_) => set,
            Sugar::Group { parts, .. } => self.simples(parts, set),
            Sugar::Await {
                before,
                ready,
                after,
                ..
            } => {
                let set = self.simples(before, set);
                self.read(ready, &set);
                self.simples(after, set)
            }
            Sugar::Yield { value, .. } => self.simples(value, set),
            Sugar::Foreach {
                setup,
                cond,
                item,
                body,
                step,
                after,
            } => {
                let set = self.simples(setup, set);
                self.read(cond, &set);
                let inner = self.simple(item, set.clone());
                self.breaks.push(None);
                let done = self.list(body, inner);
                let broken = self.breaks.pop().flatten();
                let again = meet(set.clone(), done);
                if let Some(step) = step {
                    self.simple(step, again.clone());
                }
                self.read(cond, &again);
                self.list(after, meet(set, broken))
            }
            Sugar::Guarded {
                enter, body, exit, ..
            } => {
                let set = self.simples(enter, set);
                let set = self.list(body, set);
                self.list(exit, set)
            }
            Sugar::Try {
                body,
                catches,
                finally,
            } => {
                let mut out = self.list(body, set.clone());
                for catch in catches {
                    out = meet(out, self.list(&catch.body, set.clone()));
                }
                // ⚠ A `finally` runs on a way out of the `try` from anywhere in it.
                self.list(finally, set.clone());
                self.list(finally, out)
            }
            Sugar::Throw(raise) => {
                self.simple(raise, set);
                None
            }
            Sugar::SwitchOn { arms, default } => {
                let mut out = self.list(default, set.clone());
                for arm in arms {
                    self.read(&arm.test, &set);
                    out = meet(out, self.list(&arm.body, set.clone()));
                }
                out
            }
            Sugar::Event { seed, round, again } => {
                let set = self.simple(seed, set);
                let set = self.simples(round, set);
                self.read(again, &set);
                set
            }
            Sugar::Cached {
                test, made, kept, ..
            } => {
                self.read(test, &set);
                let a = self.list(made, set.clone());
                let b = self.list(kept, set);
                meet(a, b)
            }
            Sugar::Inlined { .. } | Sugar::Tail { .. } | Sugar::InlinedForeach { .. } => {
                self.list(&sugar.clone().desugar(), set)
            }
        }
    }
}

#[cfg(test)]
#[path = "async_await_assigned_tests.rs"]
mod tests;
