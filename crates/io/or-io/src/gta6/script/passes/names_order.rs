//! The numbers of one role's names in the order a reader meets the variables: `vehicle` before
//! `vehicle_2`.

// ⚠ Only the names a role already gives are dealt again among the same variables, so no name
// is new to the function and none can meet another variable's.

use std::collections::BTreeMap;

use crate::gta6::script::ir::{Expr, Stmt, Var};
use crate::gta6::script::tree;

/// Deals the names of each role among the variables of `f` that hold them, the bare name to the first a reader meets, its parameters before its body; returns how many changed.
pub(super) fn renumber(f: &mut tree::Function) -> usize {
    let mut rank: BTreeMap<Var, usize> = BTreeMap::new();
    for n in 0..f.head.params {
        rank.insert(Var::Param(n), rank.len());
    }
    mentions(&f.body, &mut |var| {
        let next = rank.len();
        rank.entry(var).or_insert(next);
    });
    let mut roles: BTreeMap<&str, Vec<(usize, Var, u32)>> = BTreeMap::new();
    for (var, info) in &f.head.vars {
        let Some(name) = info.name.as_deref() else {
            continue;
        };
        let Some(root) = super::across::root(name) else {
            continue;
        };
        let Some(number) = number(name, root) else {
            continue;
        };
        let at = rank.get(var).copied().unwrap_or(usize::MAX);
        roles.entry(root).or_default().push((at, *var, number));
    }
    let mut dealt: Vec<(Var, String)> = Vec::new();
    for (root, mut held) in roles {
        let mut numbers: Vec<u32> = held.iter().map(|(_, _, n)| *n).collect();
        numbers.sort_unstable();
        // A name two variables share is a counter's or a scope's: it stays where it is.
        if held.len() < 2 || numbers.windows(2).any(|two| two[0] == two[1]) {
            continue;
        }
        held.sort_by_key(|(at, var, _)| (*at, *var));
        for ((_, var, was), n) in held.iter().zip(numbers) {
            if *was != n {
                let name = match n {
                    1 => root.to_owned(),
                    n => format!("{root}_{n}"),
                };
                dealt.push((*var, name));
            }
        }
    }
    let changed = dealt.len();
    for (var, name) in dealt {
        if let Some(info) = f.head.vars.get_mut(&var) {
            info.name = Some(name);
        }
    }
    changed
}

/// The number `name` holds after `root`: one for the bare root, `n` for `root_n`.
fn number(name: &str, root: &str) -> Option<u32> {
    if name == root {
        return Some(1);
    }
    let n: u32 = name.strip_prefix(root)?.strip_prefix('_')?.parse().ok()?;
    (n >= 2).then_some(n)
}

/// Calls `f` on each variable `body` mentions, in the order the text shows them: a statement's targets before its values.
fn mentions(body: &[tree::Stmt], f: &mut dyn FnMut(Var)) {
    for stmt in body {
        match stmt {
            tree::Stmt::Simple(s) => simple(s, f),
            tree::Stmt::If { cond, then, els } => {
                expr(cond, f);
                mentions(then, f);
                mentions(els, f);
            }
            tree::Stmt::While { cond, body } => {
                expr(cond, f);
                mentions(body, f);
            }
            tree::Stmt::DoWhile { body, cond } => {
                mentions(body, f);
                expr(cond, f);
            }
            tree::Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                if let Some(s) = init.as_deref() {
                    simple(s, f);
                }
                if let Some(cond) = cond {
                    expr(cond, f);
                }
                if let Some(s) = step.as_deref() {
                    simple(s, f);
                }
                mentions(body, f);
            }
            tree::Stmt::Switch { value, cases } => {
                expr(value, f);
                for case in cases {
                    mentions(&case.body, f);
                }
            }
            tree::Stmt::Return(Some(e)) => expr(e, f),
            tree::Stmt::Sugar(sugar) => {
                let parts = sugar.parts();
                for s in parts.simples {
                    simple(s, f);
                }
                for e in parts.exprs {
                    expr(e, f);
                }
                for body in parts.bodies {
                    mentions(body, f);
                }
            }
            tree::Stmt::Return(None)
            | tree::Stmt::Break
            | tree::Stmt::Continue
            | tree::Stmt::Goto(_)
            | tree::Stmt::Label(_)
            | tree::Stmt::Unreachable => {}
        }
    }
}

/// Calls `f` on each variable `e` mentions.
fn expr(e: &Expr, f: &mut dyn FnMut(Var)) {
    e.walk(&mut |e| match e {
        Expr::Var(var) | Expr::AddrOf { var, .. } => f(*var),
        _ => {}
    });
}

/// Calls `f` on the targets of `s`, then on each variable its values mention.
fn simple(s: &Stmt, f: &mut dyn FnMut(Var)) {
    for var in s.targets() {
        f(*var);
    }
    s.each_expr(&mut |e| expr(e, f));
}

#[cfg(test)]
#[path = "names_order_tests.rs"]
mod tests;
