//! The `gotos` rule that reads a body other bodies of its switch jump into as the code after the
//! switch: `case 3: if (p) goto L; return; case 2:

// L: S; return;` is `case 3: if (p) break; return; case 2: break;` and `S; return;` after the
// switch.
//
//
// It holds only of a switch [`super::never_runs_off`]: nothing runs where it ends, so the code
// put there is reached by the `break`s alone. The body moved must end by leaving and hold no
// `break` of the switch, and keeps its labels, so a jump to them from anywhere else still lands.
//
// [`behind`] reads the code a body holds past a statement that leaves, which one other body's
// only statement jumps to, as that body: `case 3: x = 1; return; L: x = 0; break; default: goto
// L;` is `case 3: x = 1; return; default: x = 0; break;`.
//
// [`bodies`] reads code anywhere in the function that only jumps reach, past a statement that
// leaves, and that ends by leaving, as the body of the case whose only statement is the first of
// those jumps, where every jump to it is such a body of one switch: `switch (x) { case 2: goto L;
// .. } ..; return; L: S; return;` is `switch (x) { case 2: S; return; .. }`.

use std::collections::HashMap;

use crate::gta6::script::tree::{Label, Stmt};

use super::{breaks_out, ends, never_runs_off};

/// Replaces each `goto` to one of `labels` in `list`, outside a loop or a switch it holds, with a `break`, counting what went by label.
fn broken(list: &mut [Stmt], labels: &[Label], went: &mut HashMap<Label, u32>) {
    let mut work: Vec<&mut [Stmt]> = vec![list];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            match stmt {
                Stmt::Goto(label) if labels.contains(label) => {
                    *went.entry(*label).or_insert(0) += 1;
                    *stmt = Stmt::Break;
                }
                Stmt::If { then, els, .. } => {
                    work.push(then);
                    work.push(els);
                }
                _ => {}
            }
        }
    }
}

/// Where a body of `cases` that the others jump into starts past its labels: the body whose labels a `goto` in another names, whose rest ends by leaving and holds no `break` of the switch.
fn entered(
    cases: &[crate::gta6::script::tree::Case],
    named: &HashMap<Label, u32>,
) -> Option<usize> {
    cases.iter().position(|case| {
        let labels = case
            .body
            .iter()
            .take_while(|stmt| matches!(stmt, Stmt::Label(_)))
            .count();
        let rest = &case.body[labels..];
        let jumped = case.body[..labels].iter().any(|stmt| match stmt {
            Stmt::Label(label) => named.get(label).copied().unwrap_or(0) > 0,
            _ => false,
        });
        jumped && !rest.is_empty() && ends(rest) && !breaks_out(rest)
    })
}

/// Moves the body of each switch that never runs off which its other bodies jump into to after the switch, the jumps then `break`s; whether one moved.
pub(super) fn lifted(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) -> bool {
    let mut changed = false;
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let mut at = 0;
        while at < list.len() {
            let moved = match &mut list[at] {
                stmt @ Stmt::Switch { .. } if never_runs_off(stmt) => match stmt {
                    Stmt::Switch { cases, .. } => lift_one(cases, named),
                    _ => None,
                },
                _ => None,
            };
            if let Some(rest) = moved {
                let after = at + 1;
                list.splice(after..after, rest);
                changed = true;
            }
            at += 1;
        }
        for stmt in list.iter_mut() {
            work.extend(super::nested(stmt));
        }
    }
    changed
}

/// The body [`entered`] finds in `cases`, taken out with the jumps to it made `break`s and a `break` left in its place; `None` where no jump went.
fn lift_one(
    cases: &mut [crate::gta6::script::tree::Case],
    named: &mut HashMap<Label, u32>,
) -> Option<Vec<Stmt>> {
    let k = entered(cases, named)?;
    let labels: Vec<Label> = (cases[k].body.iter())
        .map_while(|stmt| match stmt {
            Stmt::Label(label) => Some(*label),
            _ => None,
        })
        .collect();
    // Only the other bodies' jumps: one in the body moved stays a jump to where it now stands.
    let mut went: HashMap<Label, u32> = HashMap::new();
    for (i, case) in cases.iter_mut().enumerate() {
        if i != k {
            broken(&mut case.body, &labels, &mut went);
        }
    }
    if went.is_empty() {
        return None;
    }
    for (label, gone) in went {
        if let Some(count) = named.get_mut(&label) {
            *count = count.saturating_sub(gone);
        }
    }
    Some(std::mem::replace(&mut cases[k].body, vec![Stmt::Break]))
}

/// Moves the code past a statement that leaves in a body of a switch, which the one jump to its label, another body's only statement, alone reaches, into that body; whether one moved.
// ⚠ The code must end by leaving: in its own place it ran into nothing, and in the other body it
// runs into nothing either. Labels it holds go with it, so a jump to one still lands.
pub(super) fn behind(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) -> bool {
    let mut changed = false;
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            if let Stmt::Switch { cases, .. } = stmt {
                while let Some((from, at, to)) = jumped_behind(cases, named) {
                    let mut moved = cases[from].body.split_off(at);
                    if let Some(Stmt::Label(label)) = moved.first() {
                        named.remove(label);
                    }
                    moved.remove(0);
                    cases[to].body = moved;
                    changed = true;
                }
            }
        }
        for stmt in list.iter_mut() {
            work.extend(super::nested(stmt));
        }
    }
    changed
}

/// The body, the place in it of a label past a statement that leaves, and the other body whose only statement is the one jump to that label, where the code from the label ends by leaving.
fn jumped_behind(
    cases: &[crate::gta6::script::tree::Case],
    named: &HashMap<Label, u32>,
) -> Option<(usize, usize, usize)> {
    for (from, case) in cases.iter().enumerate() {
        for at in 1..case.body.len() {
            let Stmt::Label(label) = case.body[at] else {
                continue;
            };
            let behind = super::leaves(&case.body[at - 1]);
            let once = named.get(&label).copied() == Some(1);
            if !behind || !once || !ends(&case.body[at + 1..]) {
                continue;
            }
            let to = cases
                .iter()
                .position(|other| other.body.as_slice() == [Stmt::Goto(label)]);
            if let Some(to) = to.filter(|to| *to != from) {
                return Some((from, at, to));
            }
        }
    }
    None
}

/// Moves the code at each label that only the bodies of cases of one switch jump to, each the jump alone, into the first of those bodies, where it stands past a statement that leaves and ends by leaving or runs into the next such code of the same switch; whether one moved.
// ⚠ Only jumps reach the code, so its place holds no meaning; the label goes with it, so the
// other bodies still land there, and code that ran into the next label jumps there from its
// body, the jump to the head of another case of its switch. A `break` or `continue` in it would
// leave another construct in the case, so the code holds none of its own.
pub(super) fn bodies(body: &mut Vec<Stmt>, named: &mut HashMap<Label, u32>) -> bool {
    let mut changed = false;
    // The jumps this rule put at the end of a body it filled, to the code that body ran into.
    let mut ran: HashMap<Label, u32> = HashMap::new();
    // Each move takes a label's every jump in; bounded by the labels of the function.
    for _ in 0..named.len() {
        let only = case_only(body);
        // The switch, by the order met, whose bodies are every jump to the label.
        let switch_of = |label: &Label| {
            let jumps = named.get(label).copied().unwrap_or(0);
            let (switch, count) = only.get(label).copied()?;
            let ran = ran.get(label).copied().unwrap_or(0);
            (count > 0 && count.saturating_add(ran) == jumps).then_some(switch)
        };
        let Some((label, code, into)) = taken(body, &switch_of) else {
            break;
        };
        // The one switch whose bodies jump to the label: the first such body takes the code.
        let mut code = Some(code);
        let mut work: Vec<&mut Vec<Stmt>> = vec![&mut *body];
        while let Some(list) = work.pop() {
            for stmt in list.iter_mut() {
                if let Stmt::Switch { cases, .. } = stmt {
                    let first = cases
                        .iter_mut()
                        .find(|case| case.body.as_slice() == [Stmt::Goto(label)]);
                    // ⚠ The code is taken only by the body found: another switch leaves it.
                    if let Some(case) = first {
                        if let Some(moved) = code.take() {
                            case.body = moved;
                        }
                    }
                }
            }
            if code.is_none() {
                break;
            }
            for stmt in list.iter_mut() {
                work.extend(super::nested(stmt));
            }
        }
        if code.is_some() {
            // No switch took it: nothing found it a place, which `case_only` rules out.
            break;
        }
        if let Some(count) = named.get_mut(&label) {
            *count = count.saturating_sub(1);
        }
        if let Some(next) = into {
            *named.entry(next).or_insert(0) += 1;
            *ran.entry(next).or_insert(0) += 1;
        }
        changed = true;
    }
    changed
}

/// The switch, by the order met, whose bodies of cases, each a jump alone, jump to each label, and how many; none for a label the bodies of two switches jump to.
// ⚠ Only the lists [`super::nested`] reaches, which a move searches: a switch a construct holds
// counts no jump, so a label one of its bodies jumps to is never taken.
fn case_only(body: &[Stmt]) -> HashMap<Label, (usize, u32)> {
    let mut found: HashMap<Label, (usize, u32)> = HashMap::new();
    let mut switches = 0usize;
    let mut work: Vec<&[Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            if let Stmt::Switch { cases, .. } = stmt {
                switches += 1;
                for case in cases {
                    if let [Stmt::Goto(label)] = case.body.as_slice() {
                        let (switch, count) = found.entry(*label).or_insert((switches, 0));
                        *count = match *switch == switches {
                            true => count.saturating_add(1),
                            false => 0,
                        };
                    }
                }
            }
            work.extend(plain(stmt));
        }
    }
    found
}

/// Takes out of `body` the code at the first label `switch_of` gives a switch for, which stands past a statement that leaves, holds no `break` or `continue` of a construct around it, and ends by leaving or runs into the next label of its list that `switch_of` gives the same switch for; the label, the code with the label first and a jump to the next label where it ran into it, and that label.
fn taken(
    body: &mut Vec<Stmt>,
    switch_of: &impl Fn(&Label) -> Option<usize>,
) -> Option<(Label, Vec<Stmt>, Option<Label>)> {
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let found = (1..list.len()).find_map(|at| {
            let Stmt::Label(label) = &list[at] else {
                return None;
            };
            let behind = super::leaves(&list[at - 1]) || never_runs_off(&list[at - 1]);
            let switch = switch_of(label).filter(|_| behind)?;
            let next = (at + 1..list.len())
                .find(|k| matches!(list[*k], Stmt::Label(_)))
                .unwrap_or(list.len());
            let code = &list[at + 1..next];
            if code.is_empty() || left(code) || holds_switch(code, *label) {
                return None;
            }
            let into = match (ends(code), list.get(next)) {
                (true, _) => None,
                (false, Some(Stmt::Label(into))) if switch_of(into) == Some(switch) => Some(*into),
                (false, _) => return None,
            };
            Some((at, next, *label, into))
        });
        if let Some((at, next, label, into)) = found {
            let mut code: Vec<Stmt> = list.drain(at..next).collect();
            code.extend(into.map(Stmt::Goto));
            return Some((label, code, into));
        }
        for stmt in list.iter_mut() {
            work.extend(super::nested(stmt));
        }
    }
    None
}

/// Whether `code` holds a `break` of no loop or switch inside it, or a `continue` of no loop inside it.
fn left(code: &[Stmt]) -> bool {
    let mut work: Vec<(&[Stmt], bool, bool)> = vec![(code, true, true)];
    while let Some((list, breaks, continues)) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Break if breaks => return true,
                Stmt::Continue if continues => return true,
                Stmt::If { then, els, .. } => {
                    work.push((then, breaks, continues));
                    work.push((els, breaks, continues));
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push((body, false, false));
                }
                Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|c| (c.body.as_slice(), false, continues)));
                }
                Stmt::Sugar(sugar) => {
                    work.extend(
                        sugar
                            .parts()
                            .bodies
                            .into_iter()
                            .map(|b| (b, breaks, continues)),
                    );
                }
                _ => {}
            }
        }
    }
    false
}

/// Whether `code` holds a switch a body of which is a jump alone to `label`: the code cannot go into itself.
fn holds_switch(code: &[Stmt], label: Label) -> bool {
    let mut work: Vec<&[Stmt]> = vec![code];
    while let Some(list) = work.pop() {
        for stmt in list {
            if let Stmt::Switch { cases, .. } = stmt {
                if cases
                    .iter()
                    .any(|c| c.body.as_slice() == [Stmt::Goto(label)])
                {
                    return true;
                }
            }
            work.extend(lists(stmt));
        }
    }
    false
}

/// The statement lists `stmt` holds itself.
fn lists(stmt: &Stmt) -> Vec<&[Stmt]> {
    match stmt {
        Stmt::If { then, els, .. } => vec![then, els],
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            vec![body]
        }
        Stmt::Switch { cases, .. } => cases.iter().map(|c| c.body.as_slice()).collect(),
        Stmt::Sugar(sugar) => sugar.parts().bodies,
        _ => Vec::new(),
    }
}

/// The statement lists `stmt` holds that are no construct's: those [`super::nested`] reaches.
fn plain(stmt: &Stmt) -> Vec<&[Stmt]> {
    match stmt {
        Stmt::Sugar(_) => Vec::new(),
        other => lists(other),
    }
}
