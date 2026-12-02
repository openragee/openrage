//! A `foreach` over a list whose enumerator the compiler inlined, read back.

// A list's enumerator is a value of three cells: the list, an index, the list's version when it
// was made, and the item last read. `GetEnumerator` makes it, and `MoveNext`, copied into the
// loop, asks the list at the top of each round whether its version is still the one taken and the
// index still short of its count, then reads the item at the index and steps the index; where
// either test fails it puts the index past the count, clears the item and leaves:
//
// ```text
// e = default; l = list; e.f_0 = l; e.f_8 = 0; e.f_C = l.f_14; e.f_10 = default;
// while (true) { k = e[0]; if (e.f_C != k.f_14 || e.f_8 >= k.f_10) { reset; break; }
//                e.f_10 = k.f_8[e.f_8]; e.f_8++; x = e.f_10; body }
// ```
//
// ⚠ What proves it is that whole shape and the count of every use of the enumerator and of the
// variables of the shape: the body names none of them but in its first statement, which takes the
// item into the variable the `foreach` declares. The reset may stand after the loop where the body
// holds no `break` of it: the construct puts it back in the arm that leaves, where it runs on the
// same ways out.

use std::collections::BTreeMap;

use crate::gta6::script::ir::{self, BinOp, Callee, Expr, Kind, Var, VarInfo, Width};
use crate::gta6::script::tree::{self, Stmt, Sugar};

use super::Scope;

/// The byte offsets of the parts of a list's enumerator and of a list.
const LIST: u32 = 0;
const INDEX: u32 = 8;
const VERSION: u32 = 0xC;
const CURRENT: u32 = 0x10;
const ITEMS: u32 = 8;
const COUNT: u32 = 0x10;
const LIST_VERSION: u32 = 0x14;

/// `e` with every cast and source reading taken off.
fn bare(e: &Expr) -> &Expr {
    match e {
        Expr::Cast { e, .. } | Expr::Sugar { e, .. } => bare(e),
        other => other,
    }
}

/// The variable and the byte `e` reads at, where it reads one part of a variable's own cells.
fn part(e: &Expr) -> Option<(Var, u32)> {
    match bare(e) {
        Expr::Load {
            addr, offset: at, ..
        }
        | Expr::LoadBytes {
            addr, offset: at, ..
        } => match bare(addr) {
            Expr::AddrOf { var, cell } => Some((*var, cell * 8 + at)),
            _ => None,
        },
        Expr::ExtractBytes { value, offset, .. } => match bare(value) {
            Expr::Var(var) => Some((*var, *offset)),
            _ => None,
        },
        Expr::Cell { base, index } => match bare(base) {
            Expr::Var(var) => Some((*var, index * 8)),
            _ => None,
        },
        _ => None,
    }
}

/// The variable and the byte `e` reads at through the reference that variable holds: `k.f_14`.
fn through(e: &Expr) -> Option<(Var, u32)> {
    match bare(e) {
        Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. } => {
            match bare(addr) {
                Expr::Var(var) => Some((*var, *offset)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The variable and the byte `stmt` stores at, and the value, where it stores into one part of a variable's own cells.
fn stored(stmt: &Stmt) -> Option<(Var, u32, &Expr)> {
    let Stmt::Simple(simple) = stmt else {
        return None;
    };
    match simple {
        ir::Stmt::Store {
            addr,
            offset,
            value,
            ..
        }
        | ir::Stmt::StoreBytes {
            addr,
            offset,
            value,
            ..
        } => match bare(addr) {
            Expr::AddrOf { var, cell } => Some((*var, cell * 8 + offset, value)),
            _ => None,
        },
        _ => None,
    }
}

/// The value `stmt` stores into the part of `var` at `byte`.
fn part_of(stmt: &Stmt, var: Var, byte: u32) -> Option<&Expr> {
    stored(stmt)
        .filter(|(held, at, _)| *held == var && *at == byte)
        .map(|(.., value)| value)
}

/// The target and the value of `stmt` where it is one assignment.
fn assigned(stmt: &Stmt) -> Option<(Var, &Expr)> {
    match stmt {
        Stmt::Simple(ir::Stmt::Assign { target, value }) => Some((*target, value)),
        _ => None,
    }
}

/// Whether `e` is nothing: zero cells, or a constant of no bit set.
fn zero(e: &Expr) -> bool {
    match bare(e) {
        Expr::Const(c) => c.bits == 0,
        Expr::ZeroSlots(_) | Expr::GuidEmpty => true,
        Expr::Cells(cells) => cells.iter().all(zero),
        _ => false,
    }
}

/// Whether `e` is `l.f_10 + 1` for the list `e[0]` refers to: the index put past the count.
fn past_count(e: &Expr, held: Var) -> bool {
    let Expr::Binary {
        op: BinOp::Add,
        l,
        r,
        ..
    } = bare(e)
    else {
        return false;
    };
    let one = matches!(bare(r), Expr::Const(c) if c.bits == 1);
    let count = match bare(l) {
        Expr::Load { addr, offset, .. } => *offset == COUNT && part(addr) == Some((held, LIST)),
        _ => false,
    };
    one && count
}

/// Whether `stmt` clears the item of the value `var`: a store of nothing there, or its bytes made zero.
fn clears(stmt: &Stmt, var: Var) -> bool {
    if let Some((held, at, value)) = stored(stmt) {
        return held == var && at == CURRENT && zero(value);
    }
    match stmt {
        Stmt::Simple(ir::Stmt::ZeroBytes { addr, .. }) => {
            let at = match bare(addr) {
                Expr::AddrOf { var: held, cell } => Some((*held, cell * 8)),
                Expr::ByteOffset { addr, offset } => match (bare(addr), bare(offset)) {
                    (Expr::AddrOf { var: held, cell }, Expr::Const(c)) => {
                        u32::try_from(c.bits).ok().map(|k| (*held, cell * 8 + k))
                    }
                    _ => None,
                },
                _ => None,
            };
            at == Some((var, CURRENT))
        }
        _ => false,
    }
}

/// Whether `stmts` are the reset of the enumerator `held`: the index past the count, then the item cleared.
fn reset(stmts: &[Stmt], held: Var) -> bool {
    match stmts {
        [index, item] => {
            let index = stored(index).is_some_and(|(var, at, value)| {
                var == held && at == INDEX && past_count(value, held)
            });
            index && clears(item, held)
        }
        _ => false,
    }
}

/// Whether `test` is `e.f_C != k.f_14 || e.f_8 >= k.f_10`, unsigned, for the enumerator `held` and the list `k`.
fn exhausted(test: &Expr, held: Var, list: Var) -> bool {
    let Expr::Binary {
        op: BinOp::LogicalOr,
        l,
        r,
        ..
    } = bare(test)
    else {
        return false;
    };
    let pair = |e: &Expr, want: BinOp, unsigned: bool| match bare(e) {
        Expr::Binary { op, at, l, r } if *op == want => {
            let signed = !matches!(at, Kind::U32 | Kind::U64);
            (!(unsigned && signed))
                .then(|| Some((part(l)?, through(r)?)))
                .flatten()
        }
        _ => None,
    };
    let version = pair(l, BinOp::Ne, false) == Some(((held, VERSION), (list, LIST_VERSION)));
    let count = pair(r, BinOp::Ge, true) == Some(((held, INDEX), (list, COUNT)));
    version && count
}

/// Whether `e` is the element of the list's items at the enumerator's index: `k.f_8[e.f_8]`.
fn element(e: &Expr, held: Var, list: Var) -> bool {
    match bare(e) {
        Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            args,
            ..
        } if name.starts_with("array_get_") => matches!(
            args.as_slice(),
            [items, index] if through(items) == Some((list, ITEMS)) && part(index) == Some((held, INDEX))
        ),
        _ => false,
    }
}

/// The list a `foreach` whose enumerator the compiler inlined goes through: what the setup takes into the variable it stores as the enumerator's list, else that variable.
pub fn listed(setup: &[ir::Stmt]) -> Option<&Expr> {
    match setup {
        [_, ir::Stmt::Assign { value, .. }, ir::Stmt::Store { .. }, ..] if setup.len() == 7 => {
            Some(value)
        }
        [_, ir::Stmt::Store { value, .. }, ..] if setup.len() == 6 => Some(value),
        _ => None,
    }
}

/// The parts of one loop found in a list.
pub(super) struct Found {
    /// Where the setup starts in the list, and where the loop stands.
    pub start: usize,
    pub at: usize,
    /// Whether the reset stands after the loop, as the two statements that follow it.
    pub after: bool,
    /// Where the body reads the item in place, that read: a variable is made for it.
    pub made: Option<Expr>,
}

/// The parts of the loop at `list[at]` and of the statements around it, by their shape alone.
struct Shaped<'a> {
    start: usize,
    end: usize,
    after: bool,
    /// The enumerator, the list fetched each round, the value the enumerator is made in.
    held: Var,
    list: Var,
    made: Var,
    /// The variable the list is taken into, where the setup takes it into one of its own.
    taken: Option<Var>,
    body: &'a [Stmt],
    /// What the arm that leaves runs after the reset: a search's value where it finds nothing.
    defaults: usize,
}

impl Shaped<'_> {
    /// The variables only the shape names.
    fn vars(&self) -> Vec<Var> {
        let mut vars = vec![self.held, self.list, self.made];
        vars.extend(self.taken);
        vars
    }
}

/// The loop at `list[at]` and the statements around it, where they have the shape of a list's enumerator copied into the loop.
fn shaped(list: &[Stmt], at: usize) -> Option<Shaped<'_>> {
    let Stmt::While { cond, body } = &list[at] else {
        return None;
    };
    if !matches!(bare(cond), Expr::Const(c) if c.bits != 0) || body.len() < 5 {
        return None;
    }
    // The round: the list fetched, the test, the item read, the index stepped.
    let (list_var, fetched) = assigned(&body[0])?;
    let held = match bare(fetched) {
        Expr::Cell { base, index: 0 } => match bare(base) {
            Expr::Var(var) => *var,
            _ => return None,
        },
        _ => return None,
    };
    let Stmt::If {
        cond: test,
        then: arm,
        els,
    } = &body[1]
    else {
        return None;
    };
    if !els.is_empty() || !exhausted(test, held, list_var) {
        return None;
    }
    let (after, defaults) = match arm.as_slice() {
        [Stmt::Break] => (true, 0),
        [_, _, rest @ .., Stmt::Break] if reset(&arm[..2], held) => (false, rest.len()),
        _ => return None,
    };
    let read = stored(&body[2])?;
    if read.0 != held || read.1 != CURRENT || !element(read.2, held, list_var) {
        return None;
    }
    let stepped = match &body[3] {
        Stmt::Simple(ir::Stmt::StepI32 { addr, offset, down }) => {
            !down
                && *offset == INDEX
                && matches!(bare(addr), Expr::AddrOf { var, cell: 0 } if *var == held)
        }
        _ => false,
    };
    if !stepped {
        return None;
    }
    // The setup: the value made, the list, the four parts stored, the value copied.
    let start = at.checked_sub(6)?;
    let (copied, from) = assigned(&list[at - 1])?;
    let made = match bare(from) {
        Expr::Var(var) => *var,
        _ => return None,
    };
    if copied != held {
        return None;
    }
    let cleared = clears(&list[at - 2], made);
    let version = part_of(&list[at - 3], made, VERSION).and_then(through);
    let index = part_of(&list[at - 4], made, INDEX).is_some_and(zero);
    let source = part_of(&list[at - 5], made, LIST).map(bare);
    let Some(Expr::Var(source)) = source else {
        return None;
    };
    if !cleared || !index || version != Some((*source, LIST_VERSION)) {
        return None;
    }
    // The list may be taken into a variable of its own first.
    let (start, taken) = match assigned(&list[at - 6]) {
        Some((var, value)) if var == made && zero(value) => (start, None),
        Some((var, _)) if var == *source => match at.checked_sub(7).map(|n| assigned(&list[n])) {
            Some(Some((var, value))) if var == made && zero(value) => (at - 7, Some(*source)),
            _ => return None,
        },
        _ => return None,
    };
    if list[start..at]
        .iter()
        .any(|s| !matches!(s, Stmt::Simple(_)))
    {
        return None;
    }
    if after && (list.len() < at + 3 || !reset(&list[at + 1..at + 3], held)) {
        return None;
    }
    let end = if after { at + 3 } else { at + 1 };
    Some(Shaped {
        start,
        end,
        after,
        held,
        list: list_var,
        made,
        taken,
        body,
        defaults,
    })
}

/// How often each variable only such shapes name is named in all of them in `body`.
pub(super) fn shaped_occurrences(body: &[Stmt]) -> BTreeMap<Var, usize> {
    let mut seen: BTreeMap<Var, usize> = BTreeMap::new();
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for at in 0..list.len() {
            if let Some(shape) = shaped(list, at) {
                let held = occurrences(&list[shape.start..shape.end]);
                for var in shape.vars() {
                    *seen.entry(var).or_default() += held.get(&var).copied().unwrap_or(0);
                }
            }
            work.extend(super::nested(&list[at]));
        }
    }
    seen
}

/// The loop at `list[at]` and the statements before it, where they are a `foreach` over a list whose enumerator the compiler inlined and the variables of the shape are named nowhere else in the function.
pub(super) fn found(list: &[Stmt], at: usize, scope: &Scope<'_>) -> Option<Found> {
    let shape = shaped(list, at)?;
    let (start, end, held, body) = (shape.start, shape.end, shape.held, shape.body);
    let construct = occurrences(&list[start..end]);
    let whole = &scope.occurs;
    // The item taken into a variable by the first statement of the body, which is the
    // `foreach`'s own: set there alone, and named nowhere past the loop; else one made for it.
    let taken = assigned(&body[4]).filter(|(item, taken)| {
        let uses = construct.get(item).copied().unwrap_or(0);
        let rest = &body[5..];
        part(taken) == Some((held, CURRENT))
            && !assigns(rest, *item)
            && !addressed(rest, *item)
            && whole.get(item).copied().unwrap_or(0) == uses
            && !scope.wider(*item)
    });
    let (made, rest) = match taken {
        Some(_) => (None, &body[5..]),
        None => (Some(current(&body[4..], held)?), &body[4..]),
    };
    if shape.after && breaks(rest) {
        return None;
    }
    let arm = match &body[1] {
        Stmt::If { then, .. } => then.as_slice(),
        _ => return None,
    };
    let given = arm.get(2..arm.len().saturating_sub(1)).unwrap_or(&[]);
    // What else the setup and the round name, the arm that gives the value aside: the value moved
    // in front of them is named by none.
    let mut around = occurrences(&list[start..at]);
    for (n, stmt) in body[..body.len() - rest.len()].iter().enumerate() {
        if n != 1 {
            around.extend(occurrences(std::slice::from_ref(stmt)));
        }
    }
    let moved = |s: &Stmt| {
        assigned(s).is_some_and(|(var, _)| {
            let alone = !scope.wider(var) && !scope.wide.contains(&var);
            !scope.exposed(var) && alone && !around.contains_key(&var)
        }) && defaulted(s, rest)
    };
    if given.len() != shape.defaults || !given.iter().all(moved) {
        return None;
    }
    // Every naming of the variables of the shape is in such shapes, where each sets them before
    // it reads them, and none in the body but the reads of the item.
    let inner = occurrences(rest);
    let own = |var: &Var| {
        let read = match made {
            Some(_) if *var == held => inner.get(var).copied(),
            _ => None,
        };
        let shaped = scope.shaped.get(var).copied().unwrap_or(0);
        !scope.wider(*var)
            && whole.get(var).copied().unwrap_or(0) == shaped
            && inner.get(var).copied() == read
    };
    if !shape.vars().iter().all(own) {
        return None;
    }
    Some(Found {
        start,
        at,
        after: shape.after,
        made,
    })
}

/// The read of the enumerator's item every naming of the enumerator in `body` is, all alike: `e.f_10`, or its bytes.
fn current(body: &[Stmt], held: Var) -> Option<Expr> {
    let mut read: Option<&Expr> = None;
    let mut reads = 0usize;
    let mut other = false;
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            let at = match e {
                Expr::Load { addr, offset, .. } | Expr::LoadBytes { addr, offset, .. } => {
                    *offset == CURRENT
                        && matches!(**addr, Expr::AddrOf { var, cell: 0 } if var == held)
                }
                _ => false,
            };
            if at {
                reads += 1;
                other |= read.is_some_and(|read| read != e);
                read = Some(e);
            }
        });
    });
    let named = occurrences(body).get(&held).copied().unwrap_or(0);
    let alike = reads > 0 && reads == named && !other;
    alike.then(|| read.cloned()).flatten()
}

/// Whether `stmt` gives a variable a constant that `body`, a loop's body, reads nowhere and gives another value only in the run of statements before a `break` of the loop, which every `break` of it has, and that no jump leaves.
// ⚠ Moved in front of the loop, the value is seen on every way out that does not give another:
// a `break` with no value of its own, or a jump out, would see it where the old one was seen.
fn defaulted(stmt: &Stmt, body: &[Stmt]) -> bool {
    let Some((var, value)) = assigned(stmt) else {
        return false;
    };
    if !matches!(bare(value), Expr::Const(_)) {
        return false;
    }
    let mut read = false;
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            read |= matches!(e, Expr::Var(v) | Expr::AddrOf { var: v, .. } if *v == var)
        });
    });
    if read {
        return false;
    }
    // A jump to a label outside the body leaves the loop.
    let mut labels: Vec<tree::Label> = Vec::new();
    let mut jumps: Vec<tree::Label> = Vec::new();
    let mut lists = vec![body];
    while let Some(list) = lists.pop() {
        for stmt in list {
            match stmt {
                Stmt::Label(label) => labels.push(*label),
                Stmt::Goto(label) => jumps.push(*label),
                _ => {}
            }
            lists.extend(super::nested(stmt));
        }
    }
    if jumps.iter().any(|label| !labels.contains(label)) {
        return false;
    }
    // The simple statements that run right before the statement at `n` of `list`.
    let run = |list: &[Stmt], n: usize| {
        let simple = list[..n]
            .iter()
            .rev()
            .take_while(|s| matches!(s, Stmt::Simple(_)))
            .count();
        n - simple..n
    };
    let gives = |list: &[Stmt], n: usize| {
        list[run(list, n)]
            .iter()
            .any(|s| matches!(s, Stmt::Simple(s) if s.targets().contains(&var)))
    };
    // Each list of the body, with whether a `break` in it leaves the loop.
    let mut work: Vec<(&[Stmt], bool)> = vec![(body, true)];
    while let Some((list, own)) = work.pop() {
        for (n, stmt) in list.iter().enumerate() {
            match stmt {
                Stmt::Break if own && !gives(list, n) => return false,
                Stmt::Simple(s) if s.targets().contains(&var) => {
                    let before_break = (n + 1..list.len())
                        .find(|k| !matches!(list[*k], Stmt::Simple(_)))
                        .is_some_and(|k| matches!(list[k], Stmt::Break));
                    if !(own && before_break) {
                        return false;
                    }
                }
                Stmt::If { then, els, .. } => {
                    work.extend([(then.as_slice(), own), (els.as_slice(), own)])
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push((body, false));
                }
                Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|c| (c.body.as_slice(), false)))
                }
                Stmt::Sugar(_) => {
                    // What a construct assigns is no assignment right before a `break` of the loop,
                    // and a `break` of the loop in it has none.
                    let mut gives = false;
                    tree::each_simple(std::slice::from_ref(stmt), &mut |s| {
                        gives |= s.targets().contains(&var)
                    });
                    if gives || (own && breaks(std::slice::from_ref(stmt))) {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    true
}

/// Whether a `break` in `body` leaves the loop `body` is the body of.
fn breaks(body: &[Stmt]) -> bool {
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Break => return true,
                Stmt::If { then, els, .. } => work.extend([then.as_slice(), els.as_slice()]),
                Stmt::Sugar(sugar) => match &**sugar {
                    Sugar::Foreach { after, .. } => work.push(after),
                    Sugar::InlinedForeach { .. } => {}
                    other => work.extend(other.parts().bodies),
                },
                _ => {}
            }
        }
    }
    false
}

/// Whether `body` assigns `var` anywhere.
fn assigns(body: &[Stmt], var: Var) -> bool {
    let mut found = false;
    tree::each_simple(body, &mut |s| found |= s.targets().contains(&var));
    found
}

/// Whether `body` takes the address of `var` anywhere.
fn addressed(body: &[Stmt], var: Var) -> bool {
    let mut found = false;
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| found |= matches!(e, Expr::AddrOf { var: v, .. } if *v == var));
    });
    found
}

/// How often each variable is named in `body`: assigned, read, or its address taken.
pub(super) fn occurrences(body: &[Stmt]) -> BTreeMap<Var, usize> {
    let mut seen: BTreeMap<Var, usize> = BTreeMap::new();
    tree::each_simple(body, &mut |s| {
        for target in s.targets() {
            *seen.entry(*target).or_default() += 1;
        }
    });
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                *seen.entry(*var).or_default() += 1;
            }
        });
    });
    seen
}

/// Turns the loop `found` names and its setup into one construct, with `item` taking the item where the body read it in place, and returns where it stands; `None`, with nothing changed, where they are not of the shape `found` took.
pub(super) fn fold(list: &mut Vec<Stmt>, found: &Found, item: Option<Var>) -> Option<usize> {
    let end = if found.after {
        found.at + 3
    } else {
        found.at + 1
    };
    let Stmt::While { body, .. } = list.get(found.at)? else {
        return None;
    };
    let (
        fetch,
        Stmt::If {
            cond: test, then, ..
        },
        read,
        step,
    ) = (body.first()?, body.get(1)?, body.get(2)?, body.get(3)?)
    else {
        return None;
    };
    let reset = match found.after {
        true => simples(list.get(found.at + 1..end)?)?,
        false => simples(then.get(..2)?)?,
    };
    let (taken, rest) = match (&found.made, item) {
        (Some(at), Some(item)) => {
            let mut rest = body.get(4..)?.to_vec();
            in_place(&mut rest, at, item);
            let value = at.clone();
            (
                ir::Stmt::Assign {
                    target: item,
                    value,
                },
                rest,
            )
        }
        (None, _) => (simple(body.get(4)?)?.clone(), body.get(5..)?.to_vec()),
        (Some(_), None) => return None,
    };
    let sugar = Sugar::InlinedForeach {
        setup: simples(&list[found.start..found.at])?,
        fetch: Box::new(simple(fetch)?.clone()),
        test: test.clone(),
        reset,
        advance: vec![simple(read)?.clone(), simple(step)?.clone()],
        item: Box::new(taken),
        body: rest,
    };
    // A search's value where it finds nothing is given before the loop: the body gives it only on
    // a way out of the loop, and reads it nowhere.
    let given: Vec<Stmt> = match found.after {
        true => Vec::new(),
        false => then.get(2..then.len() - 1)?.to_vec(),
    };
    let at = found.start + given.len();
    let mut made: Vec<Stmt> = given;
    made.push(Stmt::Sugar(Box::new(sugar)));
    list.splice(found.start..end, made);
    Some(at)
}

/// Every `read` in `body` as the variable `item`.
fn in_place(body: &mut Vec<Stmt>, read: &Expr, item: Var) {
    let mut work: Vec<&mut Vec<Stmt>> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            tree::own_exprs_mut(stmt, &mut |top| {
                top.walk_mut(&mut |e| {
                    if e == read {
                        *e = Expr::Var(item);
                    }
                });
            });
            work.extend(tree::nested_mut(stmt));
        }
    }
}

/// What is known of a variable made for an item read as `read`: a number of the width read, or as many cells as the bytes read take.
pub(super) fn item_info(read: &Expr, name: String) -> VarInfo {
    let (width, kind) = match read {
        Expr::LoadBytes { bytes, .. } if *bytes > 8 => {
            (Width::Cells, Kind::Aggregate(bytes.div_ceil(8)))
        }
        Expr::Load { ty, .. } if ty.bytes() < 8 => (Width::Cell, ty.kind()),
        _ => (Width::Cell, Kind::default()),
    };
    VarInfo {
        width,
        kind,
        name: Some(name),
        single: false,
    }
}

fn simple(stmt: &Stmt) -> Option<&ir::Stmt> {
    match stmt {
        Stmt::Simple(s) => Some(s),
        _ => None,
    }
}

fn simples(stmts: &[Stmt]) -> Option<Vec<ir::Stmt>> {
    stmts.iter().map(|s| simple(s).cloned()).collect()
}

#[cfg(test)]
#[path = "sugar_statements_lists_tests.rs"]
mod tests;
