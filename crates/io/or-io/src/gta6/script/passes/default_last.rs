//! `default-last`: a switch's `default` section written after its cases, where it stands before
//! some, as a source most often writes it; the code's order of the sections says nothing of the
//! source's.

// ⚠ A section that does not leave runs into the next one, so a section moves only where no
// section runs into another other than it did: the `default` section leaves, the one before it
// leaves, and the last one, which ran out of the switch, leaves by a `break` it is given.

use crate::gta6::script::print::falls;
use crate::gta6::script::tree::{self, Case, Stmt};

/// Moves the `default` section of each switch of `body` to the end where that changes no way through it.
pub fn run(body: &mut [Stmt]) {
    let mut open: Vec<&mut [Stmt]> = vec![body];
    while let Some(list) = open.pop() {
        for stmt in list.iter_mut() {
            if let Stmt::Switch { cases, .. } = stmt {
                moved(cases);
            }
            open.extend(tree::nested_mut(stmt).into_iter().map(Vec::as_mut_slice));
        }
    }
}

/// `cases` with the section `default` labels moved to the end, where it may move.
fn moved(cases: &mut Vec<Case>) {
    let Some(at) = cases.iter().position(|case| case.labels.contains(&None)) else {
        return;
    };
    let leaves = |case: &Case| !case.body.is_empty() && !falls(&case.body);
    if at + 1 == cases.len() || !leaves(&cases[at]) {
        return;
    }
    if at > 0 && !leaves(&cases[at - 1]) {
        return;
    }
    if let Some(last) = cases.last_mut() {
        // Out of the last section the switch ended; before `default` it leaves by a `break`.
        if last.body.is_empty() || falls(&last.body) {
            last.body.push(Stmt::Break);
        }
    }
    let default = cases.remove(at);
    cases.push(default);
}

#[cfg(test)]
#[path = "default_last_tests.rs"]
mod tests;
