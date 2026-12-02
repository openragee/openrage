//! Names across the functions of one program: what each function's parameters and result are named,
//! and what every call hands each parameter.

// ⚠ A name a caller agrees on counts every way in: only a function nothing outside its program
// reaches, that fills no slot and of which no delegate is made, takes its callers' names.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::class::{Class, Unit};
use crate::gta6::script::ir::{Callee, Expr, FunctionKey, Var, FUNCTION_OFFSET};
use crate::gta6::script::{print, tree, Context};

/// The names a variable is given by a kind alone, by the count of a loop, as an item or as a receiver: no role, so passed to no other function.
const NO_ROLE: [&str; 19] = [
    "flag", "num", "obj", "callback", "cell", "cells", "ptr", "handle", "vector", "array", "text",
    "hash", "data", "i", "j", "k", "item", "value", "this",
];

/// What every call in a program and every function's own names say of its parameters and results.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Across {
    /// The role each parameter cell of a function of the program is named by, by the function's offset, with the cells the parameter takes.
    pub params: BTreeMap<(u32, u32), (String, u32)>,
    /// The role every call of a function whose every way in is a call in sight hands a parameter cell.
    pub callers: BTreeMap<(u32, u32), String>,
    /// The role of what a function hands back, where every `return` agrees on one.
    pub results: BTreeMap<u32, String>,
}

/// What the functions of every program are named, by key: the names a call from another program takes from the function it calls.
// ⚠ Read from each program's own decompile, before any other program's names are known: one
// round, so that the names of a program never wait on another's and a run names the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roles {
    /// The role each parameter cell of a function is named by, with the cells the parameter takes.
    pub params: BTreeMap<(FunctionKey, u32), (String, u32)>,
    /// The role of what a function hands back, where every `return` agrees on one.
    pub results: BTreeMap<FunctionKey, String>,
}

impl Roles {
    /// What the functions and methods of `unit` are named, once the passes `cx` asks have run on it.
    pub fn of(unit: &Unit, cx: &Context<'_>) -> Roles {
        let mut roles = Roles::default();
        let none = Across::default();
        let mut methods: Vec<&crate::gta6::script::class::Method> = unit.functions.iter().collect();
        let mut open: Vec<&Class> = unit.classes.iter().collect();
        while let Some(class) = open.pop() {
            methods.extend(&class.methods);
            open.extend(&class.nested);
        }
        for method in methods {
            let f = &method.function;
            let key = FunctionKey::new(f.head.program, f.head.at);
            for (var, info) in &f.head.vars {
                let Var::Param(n) = var else {
                    continue;
                };
                // A receiver is written `this`, whatever it is named.
                let receiver = *n == 0 && !method.is_static;
                let role = info.name.as_deref().and_then(root).filter(|_| !receiver);
                if let (Some(role), Some(cells)) =
                    (role, print::cells_of(&Expr::Var(*var), &f.head))
                {
                    roles.params.insert((key, *n), (role.to_owned(), cells));
                }
            }
            if let Some(role) = returned(f, cx, &none) {
                roles.results.insert(key, role);
            }
        }
        roles
    }

    /// Adds what another program's functions are named.
    pub fn extend(&mut self, other: Roles) {
        self.params.extend(other.params);
        self.results.extend(other.results);
    }

    /// The role a call of a function of another program gives an argument of `cells` cells at cell `cell`, where it is the whole of the parameter there.
    pub fn param(&self, callee: &Callee, cell: u32, cells: u32) -> Option<&str> {
        let Callee::Import { program, at, .. } = callee else {
            return None;
        };
        let key = FunctionKey::new(*program, *at);
        let (role, whole) = self.params.get(&(key, cell))?;
        (*whole == cells).then_some(role.as_str())
    }

    /// The role of what a call of a function of another program hands back.
    pub fn result(&self, callee: &Callee) -> Option<&str> {
        let Callee::Import { program, at, .. } = callee else {
            return None;
        };
        self.results
            .get(&FunctionKey::new(*program, *at))
            .map(String::as_str)
    }
}

/// What the calls hand one parameter cell so far.
#[derive(Clone, PartialEq, Eq)]
enum Handed {
    One(String),
    Apart,
}

impl Across {
    /// The names `done`, the functions of one program, hold now.
    pub fn of(done: &[tree::Function], cx: &Context<'_>) -> Across {
        let mut across = Across::default();
        let Some(program) = done.first().map(|f| f.head.program) else {
            return across;
        };
        let receivers = receivers(done, cx);
        // The cells each parameter takes: an argument of other cells is part of one or several.
        let mut widths: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for f in done {
            for n in 0..f.head.params {
                let var = Var::Param(n);
                let Some(cells) = print::cells_of(&Expr::Var(var), &f.head) else {
                    continue;
                };
                widths.insert((f.head.at, n), cells);
                let receiver = n == 0 && receivers.contains(&f.head.at);
                let name = f.head.vars.get(&var).and_then(|info| info.name.as_deref());
                if let Some(role) = name.and_then(root).filter(|_| !receiver) {
                    across
                        .params
                        .insert((f.head.at, n), (role.to_owned(), cells));
                }
            }
        }
        for f in done {
            if let Some(role) = returned(f, cx, &across) {
                across.results.insert(f.head.at, role);
            }
        }
        let closed = closed(done, program, cx);
        let counts: BTreeMap<u32, u32> = done.iter().map(|g| (g.head.at, g.head.params)).collect();
        let mut handed: BTreeMap<(u32, u32), Handed> = BTreeMap::new();
        let mut called: BTreeSet<u32> = BTreeSet::new();
        for f in done {
            tree::each_expr(&f.body, &mut |top| {
                top.walk(&mut |e| {
                    let Expr::Call {
                        callee: Callee::Local { at, .. },
                        args,
                        ..
                    } = e
                    else {
                        return;
                    };
                    if !closed.contains(at) {
                        return;
                    }
                    called.insert(*at);
                    let mut cell = 0u32;
                    let params = counts.get(at).copied();
                    for arg in args {
                        let cells = print::cells_of(arg, &f.head);
                        // Only an argument that is the whole of its parameter names it.
                        let whole = cells.is_some() && cells == widths.get(&(*at, cell)).copied();
                        let role = argument(arg, f, cx, &across).filter(|_| whole);
                        // A function handing its own parameter on to itself hands what it was handed.
                        let own = f.head.at == *at && *arg == Expr::Var(Var::Param(cell));
                        if !own {
                            let way = role.map_or(Handed::Apart, Handed::One);
                            let held = handed.entry((*at, cell)).or_insert_with(|| way.clone());
                            if *held != way {
                                *held = Handed::Apart;
                            }
                        }
                        let Some(cells) = cells else {
                            // Past an argument of unknown cells no later one's cell is known.
                            for later in cell + 1..params.unwrap_or(cell + 1) {
                                handed.insert((*at, later), Handed::Apart);
                            }
                            break;
                        };
                        cell = cell.saturating_add(cells);
                    }
                })
            });
        }
        for ((at, cell), way) in handed {
            if let (Handed::One(role), true) = (way, called.contains(&at)) {
                let receiver = cell == 0 && receivers.contains(&at);
                if !receiver {
                    across.callers.insert((at, cell), role);
                }
            }
        }
        across
    }

    /// The role a call of `callee` gives an argument of `cells` cells at cell `cell`, where it is the whole of a parameter the program names.
    pub fn param(&self, callee: &Callee, cell: u32, cells: u32) -> Option<&str> {
        let Callee::Local { at, .. } = callee else {
            return None;
        };
        let (role, whole) = self.params.get(&(*at, cell))?;
        (*whole == cells).then_some(role.as_str())
    }

    /// The role of what a call of `callee` hands back.
    pub fn result(&self, callee: &Callee) -> Option<&str> {
        let Callee::Local { at, .. } = callee else {
            return None;
        };
        self.results.get(at).map(String::as_str)
    }
}

/// `name` as a role another function may take: without the `_2` that tells two of a function apart; `None` for a name of no role.
pub(super) fn root(name: &str) -> Option<&str> {
    let stem = match name.rsplit_once('_') {
        Some((stem, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => name,
    };
    let made = stem.is_empty() || stem.contains('_') || stem.starts_with('@');
    let slot = Var::from_name(name).is_some() || Var::from_name(stem).is_some();
    let role = !made && !slot && !NO_ROLE.contains(&stem);
    role.then_some(stem)
}

/// The offsets of the functions of `done` whose first parameter is their receiver: an instance method's.
fn receivers(done: &[tree::Function], cx: &Context<'_>) -> BTreeSet<u32> {
    let member =
        |f: &tree::Function| (cx.project.members).get(&FunctionKey::new(f.head.program, f.head.at));
    (done.iter())
        .filter(|f| member(f).is_some_and(|member| !member.is_static))
        .map(|f| f.head.at)
        .collect()
}

/// The offsets of the functions of `done` every way in to which is a call in sight: nothing outside the program reaches them, they fill no slot and no delegate is made of them.
fn closed(done: &[tree::Function], program: u32, cx: &Context<'_>) -> BTreeSet<u32> {
    let mut referred: BTreeSet<u32> = BTreeSet::new();
    // A function that did not lift makes calls no tree shows: the project's call graph says which.
    for f in done.iter().filter(|f| f.head.incomplete.is_some()) {
        let key = FunctionKey::new(program, f.head.at);
        let Some(callees) = cx.project.calls.get(&key) else {
            return BTreeSet::new();
        };
        referred.extend(
            callees
                .iter()
                .filter(|g| g.program() == program)
                .map(|g| g.at()),
        );
    }
    for f in done {
        tree::each_expr(&f.body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::FunctionRef { at, .. } = e {
                    referred.insert(at & FUNCTION_OFFSET);
                }
            })
        });
    }
    let slotted: BTreeSet<u32> = (cx.project.types.values())
        .flat_map(|facts| facts.slots.values())
        .filter(|key| key.program() == program)
        .map(|key| key.at())
        .collect();
    (done.iter())
        .map(|f| f.head.at)
        .filter(|at| {
            let key = FunctionKey::new(program, *at);
            let slot = cx
                .project
                .members
                .get(&key)
                .is_some_and(|m| m.slot.is_some());
            // The engine's entries are among what reaches a function from outside.
            !(cx.project.outside.function_reached(key)
                || referred.contains(at)
                || slotted.contains(at)
                || slot)
        })
        .collect()
}

/// The role an argument hands its parameter: a variable's role name, or the role a call's result has.
fn argument(arg: &Expr, f: &tree::Function, cx: &Context<'_>, across: &Across) -> Option<String> {
    match super::bare(arg) {
        Expr::Var(var) => {
            let name = f.head.vars.get(var)?.name.as_deref()?;
            root(name).map(str::to_owned)
        }
        call @ Expr::Call { callee, .. } => {
            let stated = cx.options.on(crate::gta6::script::Pass::StatedRoles);
            (super::result_role(call, cx.names))
                .or_else(|| {
                    stated
                        .then(|| super::stated::result_type(call, cx.names))
                        .flatten()
                })
                .or_else(|| across.result(callee).map(str::to_owned))
                .or_else(|| cx.names.roles.result(callee).map(str::to_owned))
        }
        _ => None,
    }
}

/// The role every `return` of `f` hands back agrees on, where each hands back a value of one.
fn returned(f: &tree::Function, cx: &Context<'_>, across: &Across) -> Option<String> {
    let mut found: Option<String> = None;
    let mut apart = false;
    let mut any = false;
    each_return(&f.body, &mut |value| {
        any = true;
        let role = argument(value, f, cx, across);
        match (&found, role) {
            (_, None) => apart = true,
            (None, Some(role)) => found = Some(role),
            (Some(held), Some(role)) => apart |= *held != role,
        }
    });
    found.filter(|_| any && !apart)
}

/// Calls `f` on what each `return` of `body` hands back; a `return` with no value is no way out of a function of a result.
fn each_return<'a>(body: &'a [tree::Stmt], f: &mut impl FnMut(&'a Expr)) {
    for stmt in body {
        match stmt {
            tree::Stmt::Return(Some(value)) => f(value),
            tree::Stmt::If { then, els, .. } => {
                each_return(then, f);
                each_return(els, f);
            }
            tree::Stmt::While { body, .. }
            | tree::Stmt::DoWhile { body, .. }
            | tree::Stmt::For { body, .. } => each_return(body, f),
            tree::Stmt::Switch { cases, .. } => {
                for case in cases {
                    each_return(&case.body, f);
                }
            }
            tree::Stmt::Sugar(sugar) => {
                for body in sugar.parts().bodies {
                    each_return(body, f);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "names_across_tests.rs"]
mod tests;
