//! The pass `inlined`: the jumps a call the compiler inlined left, written back as a call.

// A `goto` the structure rules leave is most likely, in compiled C#, a `return` of a method the
// compiler copied into its caller (a likely reading, which the header says): the copy runs from the head of the outermost construct the jump leaves
// to the label, and each `return` of it became a jump to the label. Where those statements leave
// in no other way, they are written as a local function whose `return` is that jump
// ([`tree::Sugar::Inlined`]): `inlined_1();`, or `if (!inlined_1()) { .. }` where statements
// stand between the copy and the label and run only where the copy runs off its end.
//
// ⚠ The local function is the decompiler's: its name is no name of the source, and where the
// copy began in the caller is not known, so it starts at the outermost construct the jump leaves.
// It holds no `return` of its function, no `break` or `continue` of a loop around it, no jump
// elsewhere out of it, no label a jump from outside enters, and no `await` or `yield`: in a local
// function each would mean another thing.

use std::collections::{HashMap, HashSet};

use crate::gta6::script::ir::{self, Expr};
use crate::gta6::script::tree::{self, Label, Stmt, Sugar};

/// What the header says where `inlined` is on.
pub(crate) const INLINED_SAID: &str =
    "a local function `inlined_N` is a likely reading of code every jump out of which goes to \
     one place, most likely a call the compiler copied in: a `return` of it was a jump out of \
     the copy (`true` where the call says it left early), and a `return inlined_N()` a jump to code that leaves the \
     function; its name is the decompiler's, and where the copy began is not known; a jump to the \
     start of another case of the switch it stands in is written as the jump C# writes to a case; \
     where jumps went to one assignment with no call that ends an `if` or a `switch` they stand \
     in, that assignment is written at each of them, then the local function's `return`";

/// The name of the local function the inlined call numbered `number` is written as.
pub(crate) fn name(number: u32) -> String {
    format!("inlined_{number}")
}

/// Writes each run of statements of `body` that jumps out to one label and leaves in no other way as an inlined call, and returns how many it wrote.
pub(crate) fn outlined(body: &mut Vec<Stmt>) -> usize {
    let named = named(body);
    let mut made = 0usize;
    // ⚠ A label is written for once: the lists of a call made for it are gone into after it, and
    // there its jumps would be taken again.
    let mut done: HashSet<Label> = HashSet::new();
    let mut stops = Stops::of(body);
    let mut waits = false;
    tree::each_sugar(body, &mut |sugar| {
        waits |= matches!(sugar, Sugar::Await { .. } | Sugar::Yield { .. });
    });
    // ⚠ The calls that are an `if`'s test first, at every depth: a call made first for a label
    // further out would hold the `if` and the label it runs on to apart.
    for tests_only in [true, false] {
        made += sweep(body, &named, &mut done, &mut stops, tests_only, waits);
    }
    made += valued(body, &named, &mut done, &mut stops);
    made += tails(body, &named, &done);
    if made > 0 {
        hidden(body);
        numbered(body);
    }
    made
}

/// One sweep of [`outlined`] over every list of `body`, the calls that run on to a label left out where `tests_only`; `waits` where the function awaits.
fn sweep(
    body: &mut Vec<Stmt>,
    named: &HashMap<Label, usize>,
    done: &mut HashSet<Label>,
    stops: &mut Stops,
    tests_only: bool,
    waits: bool,
) -> usize {
    let mut made = 0usize;
    // Each list, whether it is the body of a loop, and the label it runs on to where one stands there.
    let mut work: Vec<(&mut Vec<Stmt>, bool, Option<Label>)> = vec![(body, false, None)];
    while let Some((list, looped, runs_on)) = work.pop() {
        let mut j = 0;
        while j < list.len() {
            match &list[j] {
                Stmt::Label(label) if !tests_only && !done.contains(label) => {
                    let label = *label;
                    // A label that ends a loop's body is where a `continue` of the loop goes too.
                    let way = Way {
                        end: label,
                        named,
                        continues: looped && j + 1 == list.len(),
                        returns: !waits && !tailed(list, label, named),
                    };
                    // What a rewrite takes in stands in front of the label: the label stays where it is.
                    let written = tail(list, j, &way, false);
                    if written > 0 {
                        done.insert(label);
                    }
                    made += written;
                    j = list
                        .iter()
                        .position(|s| *s == Stmt::Label(label))
                        .unwrap_or(j);
                }
                Stmt::If { then, els, .. } => {
                    let first = |arm: &[Stmt]| match arm.first() {
                        Some(Stmt::Label(label)) => Some(*label),
                        _ => None,
                    };
                    let entered = first(then)
                        .map(|l| (l, true))
                        .or(first(els).map(|l| (l, false)));
                    // A label further into the only arm, which the copy and what runs before it there both run on into.
                    let further = match els.is_empty() {
                        true => then.iter().skip(1).find_map(|s| match s {
                            Stmt::Label(label) => Some(*label),
                            _ => None,
                        }),
                        false => None,
                    };
                    let way = |label| Way {
                        end: label,
                        named,
                        continues: false,
                        returns: false,
                    };
                    if let Some((label, then)) = entered.filter(|(label, _)| !done.contains(label))
                    {
                        if let Some(at) = ored(list, j, &way(label), then) {
                            done.insert(label);
                            made += 1;
                            j = at;
                        }
                    } else if let Some(label) = further.filter(|label| !done.contains(label)) {
                        // What the `if` runs on to: the label after it, or the one its list runs on to.
                        let after = match list.get(j + 1) {
                            Some(Stmt::Label(next)) => Some(*next),
                            Some(_) => None,
                            None => runs_on,
                        };
                        if let Some(at) = into(list, j, &way(label), after, stops) {
                            done.insert(label);
                            made += 1;
                            j = at;
                        }
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let length = list.len();
        let next_labels: Vec<Option<Label>> = (0..length)
            .map(|at| match list.get(at + 1) {
                Some(Stmt::Label(label)) => Some(*label),
                _ => None,
            })
            .collect();
        for (at, stmt) in list.iter_mut().enumerate() {
            // An arm of an `if` runs on to what follows the `if`: a label there, or what its list runs on to.
            let next = match next_labels.get(at) {
                Some(next) => *next,
                None => None,
            };
            let arms = match (next, at + 1 == length) {
                (Some(label), _) => Some(label),
                (None, true) => runs_on,
                (None, false) => None,
            };
            let is_if = matches!(stmt, Stmt::If { .. });
            let looping = matches!(
                stmt,
                Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. }
            ) || matches!(stmt, Stmt::Sugar(sugar) if matches!(**sugar, Sugar::InlinedForeach { .. }));
            let foreach =
                matches!(stmt, Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Foreach { .. }));
            for (n, nested) in tree::nested_mut(stmt).into_iter().enumerate() {
                // A `foreach`'s first list is its body, the second what follows the loop.
                let runs = if is_if { arms } else { None };
                work.push((nested, looping || (foreach && n == 0), runs));
            }
        }
    }
    made
}

/// Writes the code at each label that leaves the function on every way and that only jumps from before it in its list reach, from where a `return` is the function's, as a local function whose call each jump returns; how many it wrote.
// ⚠ Not in a function that awaits, whose `return` hands back a task; not where a jump stands in
// a local function already made, or in a `try`, `using` or `lock`, which the call would run
// inside of before what they do on the way out.
fn tails(body: &mut Vec<Stmt>, named: &HashMap<Label, usize>, done: &HashSet<Label>) -> usize {
    let mut waits = false;
    tree::each_sugar(body, &mut |sugar| {
        waits |= matches!(sugar, Sugar::Await { .. } | Sugar::Yield { .. });
    });
    if waits {
        return 0;
    }
    let mut made = 0usize;
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let at = list.iter().position(|s| match s {
            Stmt::Label(label) => !done.contains(label) && tailed(list, *label, named),
            _ => false,
        });
        if let Some(at) = at {
            let Some(Stmt::Label(end)) = list.get(at).cloned() else {
                continue;
            };
            let tail = list.split_off(at + 1);
            list.pop();
            let fallen = !super::ends(list);
            list.push(Stmt::Sugar(Box::new(Sugar::Tail {
                tail,
                end,
                number: 0,
                fallen,
            })));
            made += 1;
        }
        for stmt in list.iter_mut() {
            match stmt {
                // A `return` in what these hold is not the function's.
                Stmt::Sugar(sugar) => match &mut **sugar {
                    Sugar::Inlined { .. } | Sugar::Try { .. } | Sugar::Guarded { .. } => {}
                    other => work.extend(other.parts_mut().bodies),
                },
                other => work.extend(tree::nested_mut(other)),
            }
        }
    }
    made
}

/// Whether the code at the label `end` in `list` leaves the function on every way and in no other way, and every jump to the label stands before it in the list, outside a local function, a `try`, a `using` and a `lock`.
fn tailed(list: &[Stmt], end: Label, named: &HashMap<Label, usize>) -> bool {
    let Some(at) = list.iter().position(|s| *s == Stmt::Label(end)) else {
        return false;
    };
    let (before, tail) = (&list[..at], &list[at + 1..]);
    let jumps = named.get(&end).copied().unwrap_or(0);
    if jumps == 0 || tree::jumps_to(before, end) != jumps || !super::ends(tail) || tail.is_empty() {
        return false;
    }
    // The jumps stand where a `return` is the function's.
    let mut work = vec![before];
    while let Some(stmts) = work.pop() {
        for stmt in stmts {
            match stmt {
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Inlined { .. } | Sugar::Try { .. } | Sugar::Guarded { .. } => {
                        if tree::jumps_to(std::slice::from_ref(stmt), end) > 0 {
                            return false;
                        }
                    }
                    other => work.extend(other.parts().bodies),
                },
                other => work.extend(lists(other)),
            }
        }
    }
    // The code leaves only by returning: no `break` or `continue` of a construct around it, no
    // jump out of it, no label a jump from outside enters, nothing the compiler hid.
    let way = Way {
        end,
        named,
        continues: false,
        returns: false,
    };
    left_by_returning(tail, &way)
}

/// The `goto`s to each label of `body`.
fn named(body: &[Stmt]) -> HashMap<Label, usize> {
    let mut named: HashMap<Label, usize> = HashMap::new();
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            if let Stmt::Goto(label) = stmt {
                *named.entry(*label).or_default() += 1;
            }
            work.extend(lists(stmt));
        }
    }
    named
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

/// The label the ways out of a copy go to, the jumps to each label of the function, and whether a `continue` of the loop around goes there too.
struct Way<'a> {
    end: Label,
    named: &'a HashMap<Label, usize>,
    continues: bool,
    /// Whether a copy may also return from its function: not where it awaits, whose `return` hands back a task, nor where the code at the label is a local function the jumps return the call of.
    returns: bool,
}

/// The labels made for the copies that run on into an `if`, none a label of the function.
struct Stops {
    next: u32,
}

impl Stops {
    /// The first label past every `block_N` of `body` from where these are numbered.
    fn of(body: &[Stmt]) -> Stops {
        let mut next = FIRST_STOP;
        let mut work = vec![body];
        while let Some(list) = work.pop() {
            for stmt in list {
                if let Stmt::Label(Label::Block(n)) | Stmt::Goto(Label::Block(n)) = stmt {
                    next = next.max(n.saturating_add(1));
                }
                if let Stmt::Sugar(sugar) = stmt {
                    if let Sugar::Inlined {
                        stop: Some(Label::Block(n)),
                        ..
                    } = &**sugar
                    {
                        next = next.max(n.saturating_add(1));
                    }
                }
                work.extend(lists(stmt));
            }
        }
        Stops { next }
    }

    fn take(&mut self) -> Label {
        let label = Label::Block(self.next);
        self.next = self.next.saturating_add(1);
        label
    }
}

/// Where the labels [`Stops`] makes are numbered from: past those the front ends and the passes make.
const FIRST_STOP: u32 = 0x5000_0000;

/// Writes the statements of `list` in front of the `if` at `list[at]`, which jump to the label further into its only arm, and what that arm runs before the label as one inlined call that is the `if`'s test: `if (inlined_1()) { what follows the label }`; `None`, with nothing changed, where they leave in another way.
// The copy runs on into `if (test) { before; label: after }`: the call says true where it jumps
// to the label or runs `before` into it, and false where the test fails or `before` jumps to
// `after`, the label the `if` runs on to, which a label of the construct's own then stands for.
fn into(
    list: &mut Vec<Stmt>,
    at: usize,
    way: &Way<'_>,
    after: Option<Label>,
    stops: &mut Stops,
) -> Option<usize> {
    let jumps = |stmt: &Stmt| tree::jumps_to(std::slice::from_ref(stmt), way.end) > 0;
    let first = list[..at].iter().position(jumps)?;
    let Stmt::If { then, .. } = &list[at] else {
        return None;
    };
    let split = then.iter().position(|s| *s == Stmt::Label(way.end))?;
    // Every jump to the label is the copy's or comes from before it in the arm: nothing else reaches it.
    let all = tree::jumps_to(&list[first..at], way.end) + tree::jumps_to(&then[..split], way.end);
    if all != way.named.get(&way.end).copied().unwrap_or(0) || !left_by(&list[first..at], way) {
        return None;
    }
    let before = Way {
        end: way.end,
        named: way.named,
        continues: false,
        returns: false,
    };
    if !left_by_either(&then[..split], &before, after) {
        return None;
    }
    let stop = stops.take();
    let mut taken: Vec<Stmt> = list.drain(first..=at).collect();
    let Some(Stmt::If { cond, mut then, .. }) = taken.pop() else {
        return None;
    };
    if let Some(after) = after {
        retargeted(&mut then[..split], after, stop);
    }
    list.insert(
        first,
        Stmt::Sugar(Box::new(Sugar::Inlined {
            test: Some(cond),
            helper: taken,
            rest: then,
            end: way.end,
            number: 0,
            stop: Some(stop),
            returns: Vec::new(),
        })),
    );
    Some(first)
}

/// Each jump to `from` in `stmts` as a jump to `to`.
fn retargeted(stmts: &mut [Stmt], from: Label, to: Label) {
    let mut work: Vec<&mut Stmt> = stmts.iter_mut().collect();
    while let Some(stmt) = work.pop() {
        if let Stmt::Goto(label) = stmt {
            if *label == from {
                *label = to;
            }
            continue;
        }
        for list in tree::nested_mut(stmt) {
            work.extend(list.iter_mut());
        }
    }
}

/// Writes the statements of `list` in front of the `if` at `list[at]` as an inlined call that jumps into the start of one of its arms, the `then` arm where `then`: `if (inlined_1() || b)`, or `if (!inlined_1() && b)` for the other; returns where it stands, `None` with nothing changed where they leave in another way or the arm the call does not enter writes nothing.
fn ored(list: &mut Vec<Stmt>, at: usize, way: &Way<'_>, then: bool) -> Option<usize> {
    let jumps = |stmt: &Stmt| tree::jumps_to(std::slice::from_ref(stmt), way.end) > 0;
    let first = list[..at].iter().position(jumps)?;
    if !left_by(&list[first..at], way) {
        return None;
    }
    let Stmt::If {
        then: yes, els: no, ..
    } = &list[at]
    else {
        return None;
    };
    // Both arms write something: the entered one past its label, the other whole.
    let (entered, other) = if then { (yes, no) } else { (no, yes) };
    let written = |arm: &[Stmt]| {
        let hidden =
            |s: &Stmt| matches!(s, Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_)));
        arm.iter()
            .any(|s| !matches!(s, Stmt::Label(_)) && !hidden(s))
    };
    if !written(&entered[1..]) || (!then && !written(other)) {
        return None;
    }
    let mut taken: Vec<Stmt> = list.drain(first..=at).collect();
    let rest = taken.split_off(at - first);
    list.insert(first, inlined(None, taken, rest, way.end));
    Some(first)
}

/// Writes the jumps to `end` that stand in `list[..upto]`, a run that then goes on to the label `end`, as inlined calls, and returns how many it wrote.
// From the first statement that jumps, or from the first statement where `whole` (an arm of an
// `if`, whose test is where the copy began): all of the run where it leaves in no other way,
// else the longest part of it that does and ends in a jump, the call then saying whether it
// left early; the rest is such a run in its turn. Where even the first such statement leaves
// another way and is the run's last, an `if`, its arms are such runs.
fn tail(list: &mut Vec<Stmt>, upto: usize, way: &Way<'_>, whole: bool) -> usize {
    let end = way.end;
    let jumps = |stmt: &Stmt| {
        tree::jumps_to(std::slice::from_ref(stmt), end) > 0
            || (way.continues && continues(std::slice::from_ref(stmt)))
    };
    let Some(jumped) = list[..upto].iter().position(jumps) else {
        return 0;
    };
    let first = if whole { 0 } else { jumped };
    if left_by(&list[first..upto], way) {
        let mut helper: Vec<Stmt> = list.drain(first..upto).collect();
        continued(&mut helper, way);
        list.insert(first, inlined(None, helper, Vec::new(), end));
        return 1;
    }
    // The longest part from `first` that leaves in no other way, then its last statement that jumps.
    let clean = (first..upto)
        .take_while(|n| left_by(&list[first..=*n], way))
        .last();
    let last = clean.and_then(|clean| (first..=clean).rev().find(|n| jumps(&list[*n])));
    if let Some(last) = last {
        let mut taken: Vec<Stmt> = list.drain(first..upto).collect();
        let mut rest = taken.split_off(last + 1 - first);
        continued(&mut taken, way);
        let length = rest.len();
        let more = tail(&mut rest, length, way, false);
        list.insert(first, inlined(None, taken, rest, end));
        return 1 + more;
    }
    // The first statement that jumps leaves another way: an `if` the run ends in is looked into,
    // arm by arm; where that leaves a jump, a run that also returns from its function, every
    // `return` alike, is one call that says it returned.
    let returned = returning(&list[first..upto], way);
    if jumped + 1 == upto && matches!(list[jumped], Stmt::If { .. }) {
        let saved = list[jumped].clone();
        let made = arms(list, jumped, way);
        if returned.is_none() || plain_jumps(&list[first..upto], way) == 0 {
            return made;
        }
        list[jumped] = saved;
    }
    let Some(returned) = returned else {
        return 0;
    };
    let mut helper: Vec<Stmt> = list.drain(first..upto).collect();
    continued(&mut helper, way);
    let mut call = inlined(None, helper, Vec::new(), end);
    if let Stmt::Sugar(sugar) = &mut call {
        if let Sugar::Inlined { returns, .. } = &mut **sugar {
            returns.push(returned);
        }
    }
    list.insert(first, call);
    1
}

/// [`tail`] over each arm of the `if` at `list[at]`, each from its first statement; a copy that is all of the only arm is then called under the test, `if (a && !inlined_1())`; how many it wrote.
fn arms(list: &mut [Stmt], at: usize, way: &Way<'_>) -> usize {
    let Stmt::If { then, els, .. } = &mut list[at] else {
        return 0;
    };
    let (arm, other) = (then.len(), els.len());
    let made = tail(then, arm, way, true) + tail(els, other, way, true);
    if let Stmt::If { cond, then, els } = &mut list[at] {
        let alone = matches!(then.as_slice(), [Stmt::Sugar(sugar)] if matches!(**sugar, Sugar::Inlined { test: None, .. }));
        if alone && els.is_empty() {
            if let Some(Stmt::Sugar(mut sugar)) = then.pop() {
                if let Sugar::Inlined { test, .. } = &mut *sugar {
                    *test = Some(std::mem::replace(cond, Expr::GuidEmpty));
                }
                list[at] = Stmt::Sugar(sugar);
            }
        }
    }
    made
}

/// The jumps to the label of `way` in `stmts` that are no way out of a call made, and where `way` says a `continue` of the loop around goes there, those `continue`s.
fn plain_jumps(stmts: &[Stmt], way: &Way<'_>) -> usize {
    let mut found = 0;
    let mut work = vec![stmts];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(label) => found += usize::from(*label == way.end),
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Inlined { rest, stop, .. } => {
                        if stop.is_none() {
                            work.push(rest);
                        }
                    }
                    other => work.extend(other.parts().bodies),
                },
                other => work.extend(lists(other)),
            }
        }
    }
    if way.continues && continues(stmts) {
        found += 1;
    }
    found
}

/// Writes each `if` or `switch` at whose end jumps from inside it land on one assignment of a value with no call, which runs off its end, as an inlined call: each jump that assignment then a way out of the call, the label gone; how many it wrote.
// ⚠ The assignment is written at each jump, a copy: nothing runs between the jump and the label,
// so the value is the one the label's assignment gives. Only where the call takes every such way
// out; else nothing changes.
fn valued(
    body: &mut Vec<Stmt>,
    named: &HashMap<Label, usize>,
    done: &mut HashSet<Label>,
    stops: &mut Stops,
) -> usize {
    let mut made = 0usize;
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        let mut j = 0;
        while j < list.len() {
            let jumps = |label: &Label| named.get(label).copied().unwrap_or(0);
            let found = landing(&list[j]).filter(|(label, _)| {
                !done.contains(label)
                    && jumps(label) > 0
                    && plain_jumps_to(std::slice::from_ref(&list[j]), *label) == jumps(label)
            });
            if let Some((label, given)) = found {
                let end = stops.take();
                let mut tried: Vec<Stmt> = list[j..].to_vec();
                let copies = copied_to(&mut tried[0], label, &given, end);
                tried.insert(1, Stmt::Label(end));
                let mut counts = named.clone();
                counts.insert(end, copies);
                counts.insert(label, 0);
                let way = Way {
                    end,
                    named: &counts,
                    continues: false,
                    returns: false,
                };
                let taken = tail(&mut tried, 1, &way, false);
                if taken > 0 && plain_jumps(&tried[..1], &way) == 0 {
                    list.truncate(j);
                    list.extend(tried);
                    done.insert(label);
                    done.insert(end);
                    made += taken;
                }
            }
            j += 1;
        }
        for stmt in list.iter_mut() {
            work.extend(tree::nested_mut(stmt));
        }
    }
    made
}

/// The label in front of the one assignment `stmt` runs off its end through, and that assignment, where it has no call: `if (a) {..} else { L: x = 0; }`, or `default: L: x = 0; break;` of a switch.
fn landing(stmt: &Stmt) -> Option<(Label, Stmt)> {
    let at_end = |list: &[Stmt]| match list {
        [.., Stmt::Label(label), given @ Stmt::Simple(ir::Stmt::Assign { value, .. })]
            if !called(value) =>
        {
            Some((*label, given.clone()))
        }
        _ => None,
    };
    let arm = |list: &[Stmt]| match list.last() {
        Some(last @ (Stmt::If { .. } | Stmt::Switch { .. })) => landing(last),
        _ => at_end(list),
    };
    match stmt {
        Stmt::If { then, els, .. } => arm(els).or_else(|| arm(then)),
        Stmt::Switch { cases, .. } => cases.iter().find_map(|case| match case.body.as_slice() {
            [rest @ .., Stmt::Break] => at_end(rest),
            _ => None,
        }),
        _ => None,
    }
}

/// Whether `e` calls anything.
fn called(e: &Expr) -> bool {
    let mut found = false;
    e.walk(&mut |e| found |= matches!(e, Expr::Call { .. }));
    found
}

/// The jumps to `label` in `stmts` that no construct holds.
fn plain_jumps_to(stmts: &[Stmt], label: Label) -> usize {
    let mut found = 0;
    let mut work = vec![stmts];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(to) => found += usize::from(*to == label),
                Stmt::Sugar(_) => {}
                other => work.extend(lists(other)),
            }
        }
    }
    found
}

/// Each `goto label` in what `stmt` holds as `given` and then a jump to `end`, the label taken out; how many it wrote.
fn copied_to(stmt: &mut Stmt, label: Label, given: &Stmt, end: Label) -> usize {
    let mut copies = 0usize;
    let mut work: Vec<&mut Vec<Stmt>> = tree::nested_mut(stmt);
    while let Some(list) = work.pop() {
        let mut at = 0;
        while at < list.len() {
            match &list[at] {
                Stmt::Goto(to) if *to == label => {
                    list[at] = Stmt::Goto(end);
                    list.insert(at, given.clone());
                    copies += 1;
                    at += 2;
                }
                Stmt::Label(held) if *held == label => {
                    list.remove(at);
                }
                _ => at += 1,
            }
        }
        for stmt in list.iter_mut() {
            work.extend(tree::nested_mut(stmt));
        }
    }
    copies
}

/// Whether a `continue` in `stmts` goes round a loop around them.
fn continues(stmts: &[Stmt]) -> bool {
    let mut work: Vec<(&[Stmt], bool)> = vec![(stmts, false)];
    while let Some((list, inner)) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Continue if !inner => return true,
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push((body, true));
                }
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Foreach { body, after, .. } => {
                        work.extend([(body.as_slice(), true), (after.as_slice(), inner)])
                    }
                    Sugar::InlinedForeach { body, .. } => work.push((body, true)),
                    other => work.extend(other.parts().bodies.into_iter().map(|b| (b, inner))),
                },
                other => work.extend(lists(other).into_iter().map(|b| (b, inner))),
            }
        }
    }
    false
}

/// Each `continue` of the loop around `helper` as the jump to the label that ends the loop's body, where `way` says one goes there: the same place.
fn continued(helper: &mut Vec<Stmt>, way: &Way<'_>) {
    if !way.continues {
        return;
    }
    let mut work: Vec<&mut Vec<Stmt>> = vec![helper];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            match stmt {
                Stmt::Continue => *stmt = Stmt::Goto(way.end),
                // A loop inside takes the `continue`s in it.
                Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => {}
                Stmt::Sugar(sugar) => match &mut **sugar {
                    Sugar::Foreach { after, .. } => work.push(after),
                    Sugar::InlinedForeach { .. } => {}
                    other => work.extend(other.parts_mut().bodies),
                },
                other => work.extend(tree::nested_mut(other)),
            }
        }
    }
}

fn inlined(test: Option<Expr>, helper: Vec<Stmt>, rest: Vec<Stmt>, end: Label) -> Stmt {
    Stmt::Sugar(Box::new(Sugar::Inlined {
        test,
        helper,
        rest,
        end,
        number: 0,
        stop: None,
        returns: Vec::new(),
    }))
}

/// The `return` every one of which in `stmts`, a run that goes on to the label `end` and leaves otherwise only by a jump there, is alike: one that hands back nothing or a constant, outside a local function made already.
// ⚠ The caller runs the `return` after the call says so, after what a `finally`, a `using` or a
// `lock` in the copy runs on the way out: only a constant reads the same there as at its place.
fn returning(stmts: &[Stmt], way: &Way<'_>) -> Option<Stmt> {
    if !way.returns || !left_by_with(stmts, way, None, true) {
        return None;
    }
    // ⚠ A switch in it is most likely the caller's own dispatch, not a method copied in.
    let mut switched = false;
    tree::each_sugar(stmts, &mut |sugar| {
        switched |= matches!(sugar, Sugar::SwitchOn { .. })
    });
    let mut found: Option<&Stmt> = None;
    let mut alike = true;
    let mut work = vec![stmts];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Switch { .. } => return None,
                Stmt::Return(value) => {
                    let constant = value.as_ref().is_none_or(constant);
                    alike &= constant && found.is_none_or(|held| held == stmt);
                    found = Some(stmt);
                }
                // A `return` in a local function made already is its own.
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Inlined { helper, rest, .. } => {
                        if returns_in(helper) {
                            return None;
                        }
                        work.push(rest);
                    }
                    Sugar::Tail { .. } => return None,
                    other => work.extend(other.parts().bodies),
                },
                other => work.extend(lists(other)),
            }
        }
    }
    found.filter(|_| alike && !switched).cloned()
}

/// Whether `e` is a constant, under casts and readings.
fn constant(e: &Expr) -> bool {
    match e {
        Expr::Const(_) => true,
        Expr::Cast { e, .. } | Expr::Sugar { e, .. } => constant(e),
        _ => false,
    }
}

/// Whether `stmts` hold a `return`, in what a construct holds too.
fn returns_in(stmts: &[Stmt]) -> bool {
    let mut work = vec![stmts];
    while let Some(list) = work.pop() {
        for stmt in list {
            if matches!(stmt, Stmt::Return(_)) {
                return true;
            }
            work.extend(lists(stmt));
        }
    }
    false
}

/// Hides each label every jump to which is now a way out of an inlined call: no source writes it.
fn hidden(body: &mut Vec<Stmt>) {
    // Each jump, and whether an inlined call it leaves stands around it.
    let mut plain: HashMap<Label, usize> = HashMap::new();
    let mut work: Vec<(&[Stmt], Vec<Label>)> = vec![(body.as_slice(), Vec::new())];
    while let Some((list, around)) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(label) if !around.contains(label) => {
                    *plain.entry(*label).or_default() += 1;
                }
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Inlined {
                        helper,
                        rest,
                        end,
                        stop,
                        ..
                    } => {
                        let mut inside = around.clone();
                        inside.push(*end);
                        // A copy that runs on into its `if` writes what stands before the label there in its local function.
                        let outside = match stop {
                            Some(_) => inside.clone(),
                            None => around.clone(),
                        };
                        work.push((helper.as_slice(), inside));
                        work.push((rest.as_slice(), outside));
                    }
                    other => work.extend(
                        other
                            .parts()
                            .bodies
                            .into_iter()
                            .map(|b| (b, around.clone())),
                    ),
                },
                other => work.extend(lists(other).into_iter().map(|b| (b, around.clone()))),
            }
        }
    }
    let mut lists: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = lists.pop() {
        for stmt in list.iter_mut() {
            if let Stmt::Label(label) = stmt {
                if !plain.contains_key(label) {
                    let label = *label;
                    *stmt = Stmt::Sugar(Box::new(Sugar::Hidden(vec![Stmt::Label(label)])));
                    continue;
                }
            }
            lists.extend(tree::nested_mut(stmt));
        }
    }
}

/// Whether `stmts`, a local function's body, leave only by running off their end or by a jump to `end`: no `return`, no `break` or `continue` of a construct around them, no jump to a label outside them, no label a jump from outside enters, no `await`, `yield` or what the compiler added.
fn left_by(stmts: &[Stmt], way: &Way<'_>) -> bool {
    left_by_either(stmts, way, None)
}

/// Whether `stmts`, a local function's body, leave only by a `return` of theirs: [`left_by`] with a `return` allowed and no jump to `end`.
fn left_by_returning(stmts: &[Stmt], way: &Way<'_>) -> bool {
    tree::jumps_to(stmts, way.end) == 0 && left_by_with(stmts, way, None, true)
}

/// [`left_by`], a jump to `also` a way out too.
fn left_by_either(stmts: &[Stmt], way: &Way<'_>, also: Option<Label>) -> bool {
    left_by_with(stmts, way, also, false)
}

/// [`left_by_either`], a `return` a way out too where `returns`.
fn left_by_with(stmts: &[Stmt], way: &Way<'_>, also: Option<Label>, returns: bool) -> bool {
    let (end, named) = (way.end, way.named);
    let mut stops: Vec<Label> = Vec::new();
    // Each list with how many loops and switches around it inside `stmts` a `break` may leave, and loops a `continue` may.
    let mut work: Vec<(&[Stmt], u32, u32)> = vec![(stmts, 0, 0)];
    let mut inside: Vec<Label> = Vec::new();
    let mut gone: Vec<Label> = Vec::new();
    while let Some((list, breaks, loops)) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Return(_) if !returns => return false,
                Stmt::Break if breaks == 0 => return false,
                Stmt::Continue if loops == 0 && !way.continues => return false,
                Stmt::Goto(label) if *label != end && Some(*label) != also => gone.push(*label),
                Stmt::Label(label) => inside.push(*label),
                Stmt::If { then, els, .. } => {
                    work.push((then, breaks, loops));
                    work.push((els, breaks, loops));
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push((body, breaks + 1, loops + 1));
                }
                Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|c| (c.body.as_slice(), breaks + 1, loops)));
                }
                Stmt::Sugar(sugar) => match &**sugar {
                    // A label an earlier call left behind, hidden.
                    Sugar::Hidden(held) if held.iter().all(|s| matches!(s, Stmt::Label(_))) => {
                        inside.extend(held.iter().filter_map(|s| match s {
                            Stmt::Label(label) => Some(*label),
                            _ => None,
                        }));
                    }
                    Sugar::Hidden(_) | Sugar::Await { .. } | Sugar::Yield { .. } => return false,
                    // A label made for a copy: every jump to it stands in the copy.
                    Sugar::Inlined {
                        stop: Some(stop), ..
                    } => {
                        stops.push(*stop);
                        work.extend(sugar.parts().bodies.into_iter().map(|b| (b, breaks, loops)));
                    }
                    Sugar::Foreach { body, after, .. } => {
                        work.push((body, breaks + 1, loops + 1));
                        work.push((after, breaks, loops));
                    }
                    // A `break` in an arm of a switch over tests leaves a loop around it.
                    other => {
                        work.extend(other.parts().bodies.into_iter().map(|b| (b, breaks, loops)))
                    }
                },
                Stmt::Simple(_)
                | Stmt::Return(_)
                | Stmt::Break
                | Stmt::Continue
                | Stmt::Goto(_)
                | Stmt::Unreachable => {}
            }
        }
    }
    gone.iter()
        .all(|label| inside.contains(label) || stops.contains(label))
        && inside
            .iter()
            .all(|label| tree::jumps_to(stmts, *label) == named.get(label).copied().unwrap_or(0))
}

/// Which arm of the one `if` of `rest` the copy jumps into the start of: `Some(true)` the first, `Some(false)` the other.
pub(crate) fn entered(rest: &[Stmt], end: Label) -> Option<bool> {
    let [Stmt::If { then, els, .. }] = rest else {
        return None;
    };
    let starts = |arm: &[Stmt]| match arm.first() {
        Some(Stmt::Label(label)) => *label == end,
        Some(Stmt::Sugar(sugar)) => {
            matches!(&**sugar, Sugar::Hidden(held) if held.as_slice() == [Stmt::Label(end)])
        }
        _ => false,
    };
    match (starts(then), starts(els)) {
        (true, _) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// The labels that head the body of a case and that only jumps from the bodies of that case's switch reach, none from a switch inside them or a local function: each with the switch and the case's first value, `None` for `default` alone. A jump to one is `goto case`.
pub(crate) fn case_heads(body: &[Stmt]) -> Vec<(Label, &Stmt, Option<i64>)> {
    let named = named(body);
    let mut found = Vec::new();
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            if let Stmt::Switch { cases, .. } = stmt {
                for case in cases {
                    let Some(Stmt::Label(label)) = case.body.first() else {
                        continue;
                    };
                    if case.body.len() < 2 || case.labels.is_empty() {
                        continue;
                    }
                    let value = case.labels.iter().flatten().next().copied();
                    let direct = direct_jumps(cases, *label);
                    if direct > 0 && direct == named.get(label).copied().unwrap_or(0) {
                        found.push((*label, stmt, value));
                    }
                }
            }
            work.extend(lists(stmt));
        }
    }
    found
}

/// The jumps to `label` in the bodies of `cases`, outside a switch inside them and a local function.
fn direct_jumps(cases: &[tree::Case], label: Label) -> usize {
    let mut found = 0;
    let mut work: Vec<&[Stmt]> = cases.iter().map(|c| c.body.as_slice()).collect();
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(to) => found += usize::from(*to == label),
                Stmt::Switch { .. } => {}
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::SwitchOn { .. } | Sugar::Inlined { .. } | Sugar::Tail { .. } => {}
                    other => work.extend(other.parts().bodies),
                },
                other => work.extend(lists(other)),
            }
        }
    }
    found
}

/// The arms and the default of the switch over tests an inlined call is, where every way out of it leaves that switch from no loop or switch inside it: a `break` of the switch where its arms are the cases of one value.
pub(crate) fn broken(helper: &[Stmt], end: Label) -> Option<(&[tree::Arm], &[Stmt])> {
    let [Stmt::Sugar(sugar)] = helper else {
        return None;
    };
    let Sugar::SwitchOn { arms, default } = &**sugar else {
        return None;
    };
    // Each list of the arms with whether a loop or a switch inside the arms holds it.
    let mut work: Vec<(&[Stmt], bool)> = arms.iter().map(|a| (a.body.as_slice(), false)).collect();
    work.push((default, false));
    while let Some((list, deep)) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(label) if *label == end && deep => return None,
                Stmt::If { then, els, .. } => {
                    work.extend([(then.as_slice(), deep), (els.as_slice(), deep)])
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push((body, true));
                }
                Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|c| (c.body.as_slice(), true)))
                }
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Foreach { body, after, .. } => {
                        work.extend([(body.as_slice(), true), (after.as_slice(), deep)])
                    }
                    Sugar::InlinedForeach { body, .. } => work.push((body, true)),
                    Sugar::SwitchOn { .. } => {
                        work.extend(sugar.parts().bodies.into_iter().map(|b| (b, true)))
                    }
                    other => work.extend(other.parts().bodies.into_iter().map(|b| (b, deep))),
                },
                _ => {}
            }
        }
    }
    Some((arms, default))
}

/// Numbers the inlined calls of `body` from 1 in the order the text writes them.
fn numbered(body: &mut [Stmt]) {
    let mut next = 0u32;
    let mut work: Vec<&mut [Stmt]> = vec![body];
    // Pushed last to first, so that a list is numbered before the lists after it.
    while let Some(list) = work.pop() {
        let Some((first, rest)) = list.split_first_mut() else {
            continue;
        };
        work.push(rest);
        if let Stmt::Sugar(sugar) = first {
            if let Sugar::Inlined { number, .. } | Sugar::Tail { number, .. } = &mut **sugar {
                next += 1;
                *number = next;
            }
        }
        let mut inner = tree::nested_mut(first);
        inner.reverse();
        work.extend(inner.into_iter().map(|list| list.as_mut_slice()));
    }
}

#[cfg(test)]
#[path = "structure_inlined_tests.rs"]
mod tests;
