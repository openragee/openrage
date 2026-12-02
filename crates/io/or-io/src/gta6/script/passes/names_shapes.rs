//! Roles the shape of the code proves: a flag a loop sets just before it stops, the count a loop runs to, and the value a swap holds.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::ir::{BinOp, Expr, Stmt, Var};
use crate::gta6::script::tree;

/// How often each variable of `body` is set to one just before a `break` leaves a loop, where no constant it is given anywhere is other than nought or one.
// ⚠ A `break` in a `switch` leaves the switch, not a search: only a loop's own body counts, and a
// switch inside the loop is not that body. A state of hashes or codes set before a `break` is
// no flag: only a truth is.
pub(super) fn found(body: &[tree::Stmt]) -> BTreeMap<Var, u32> {
    let mut found = set_before_breaks(body);
    tree::each_simple(body, &mut |s| {
        if let Stmt::Assign { target, value } = s {
            if matches!(super::bare(value), Expr::Const(c) if c.bits > 1) {
                found.remove(target);
            }
        }
    });
    found
}

/// How often each variable of `body` is set to one just before a `break` leaves a loop.
fn set_before_breaks(body: &[tree::Stmt]) -> BTreeMap<Var, u32> {
    let mut found: BTreeMap<Var, u32> = BTreeMap::new();
    // Each body with whether a `break` in it leaves a loop.
    let mut work: Vec<(&[tree::Stmt], bool)> = vec![(body, false)];
    while let Some((stmts, looped)) = work.pop() {
        if looped {
            for pair in stmts.windows(2) {
                let [tree::Stmt::Simple(Stmt::Assign { target, value }), tree::Stmt::Break] = pair
                else {
                    continue;
                };
                if matches!(super::bare(value), Expr::Const(c) if c.bits == 1) {
                    *found.entry(*target).or_default() += 1;
                }
            }
        }
        for stmt in stmts {
            match stmt {
                tree::Stmt::If { then, els, .. } => {
                    work.push((then.as_slice(), looped));
                    work.push((els.as_slice(), looped));
                }
                tree::Stmt::While { body, .. }
                | tree::Stmt::DoWhile { body, .. }
                | tree::Stmt::For { body, .. } => work.push((body.as_slice(), true)),
                tree::Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|case| (case.body.as_slice(), false)));
                }
                tree::Stmt::Sugar(sugar) => {
                    // A foreach's body is a loop's, a switch on a text's cases are a switch's.
                    let looped = match **sugar {
                        tree::Sugar::Foreach { .. } => true,
                        tree::Sugar::SwitchOn { .. } => false,
                        _ => looped,
                    };
                    let bodies = sugar.parts().bodies.into_iter();
                    work.extend(bodies.map(|body| (body, looped)));
                }
                _ => {}
            }
        }
    }
    found
}

/// The variable a loop counting with `index` from nought up by one stops before: `n` in `for (i = 0; i < n; i++)`.
pub(super) fn bound(init: &Stmt, cond: &Expr, step: &Stmt, index: Var) -> Option<Var> {
    let Stmt::Assign { value: start, .. } = init else {
        return None;
    };
    let Stmt::Assign { value: stepped, .. } = step else {
        return None;
    };
    let from_zero = matches!(super::bare(start), Expr::Const(c) if c.bits == 0);
    let by_one = matches!(
        super::bare(stepped),
        Expr::Binary { op: BinOp::Add, l, r, .. }
            if *super::bare(l) == Expr::Var(index)
                && matches!(super::bare(r), Expr::Const(c) if c.bits == 1)
    );
    let Expr::Binary {
        op: BinOp::Lt,
        l,
        r,
        ..
    } = super::bare(cond)
    else {
        return None;
    };
    let Expr::Var(bound) = super::bare(r) else {
        return None;
    };
    let tested = *super::bare(l) == Expr::Var(index) && *bound != index;
    (from_zero && by_one && tested).then_some(*bound)
}

/// Whether a statement of `body` writes `var`.
pub(super) fn writes(body: &[tree::Stmt], var: Var) -> bool {
    let mut written = false;
    tree::each_simple(body, &mut |s| written |= s.targets().contains(&var));
    written
}

/// Each variable of `body` that holds what a place held while the place is written, then is written to another place: `t = a[i]; a[i] = a[j]; a[j] = t;`.
// ⚠ The three statements in a row, the place read and the place written first the same array at
// the same index or the same address at the same offset, and the variable the whole of the value
// the last writes. Whether it is read or written elsewhere is the caller's to ask.
pub(super) fn swaps(body: &[tree::Stmt]) -> BTreeSet<Var> {
    let mut held = BTreeSet::new();
    let mut work: Vec<&[tree::Stmt]> = vec![body];
    while let Some(stmts) = work.pop() {
        for three in stmts.windows(3) {
            let [tree::Stmt::Simple(first), tree::Stmt::Simple(second), tree::Stmt::Simple(third)] =
                three
            else {
                continue;
            };
            let Stmt::Assign { target, value } = first else {
                continue;
            };
            let Some(read) = place_read(value) else {
                continue;
            };
            let overwritten = place_written(second).is_some_and(|(place, _)| place == read);
            let kept = place_written(third)
                .is_some_and(|(_, value)| *super::bare(value) == Expr::Var(*target));
            if overwritten && kept {
                held.insert(*target);
            }
        }
        for stmt in stmts {
            work.extend(nested(stmt));
        }
    }
    held
}

/// A place a value is read from or written to: an array's element, or the bytes at an offset from an address.
#[derive(PartialEq, Eq)]
enum Place<'e> {
    Element(&'e Expr, &'e Expr),
    At(&'e Expr, u32),
}

/// The place `value` reads whole.
fn place_read(value: &Expr) -> Option<Place<'_>> {
    match super::bare(value) {
        Expr::Call {
            callee: crate::gta6::script::ir::Callee::Intrinsic { name, .. },
            args,
            ..
        } if name.starts_with("array_get_") => match args.as_slice() {
            [array, index] => Some(Place::Element(array, index)),
            _ => None,
        },
        Expr::Load { addr, offset, .. } => Some(Place::At(addr, *offset)),
        _ => None,
    }
}

/// The place a statement writes, with the value it writes there.
fn place_written(s: &Stmt) -> Option<(Place<'_>, &Expr)> {
    match s {
        Stmt::Eval(Expr::Call {
            callee: crate::gta6::script::ir::Callee::Intrinsic { name, .. },
            args,
            ..
        }) if name.starts_with("array_set_") => match args.as_slice() {
            [array, index, value] => Some((Place::Element(array, index), value)),
            _ => None,
        },
        Stmt::Store {
            addr,
            offset,
            value,
            ..
        } => Some((Place::At(addr, *offset), value)),
        _ => None,
    }
}

/// The bodies a statement holds.
fn nested(stmt: &tree::Stmt) -> Vec<&[tree::Stmt]> {
    match stmt {
        tree::Stmt::If { then, els, .. } => vec![then.as_slice(), els.as_slice()],
        tree::Stmt::While { body, .. }
        | tree::Stmt::DoWhile { body, .. }
        | tree::Stmt::For { body, .. } => vec![body.as_slice()],
        tree::Stmt::Switch { cases, .. } => cases.iter().map(|case| case.body.as_slice()).collect(),
        tree::Stmt::Sugar(sugar) => sugar.parts().bodies,
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[path = "names_shapes_tests.rs"]
mod tests;
