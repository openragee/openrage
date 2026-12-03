//! The temporaries no rewrite took out, named as the locals a source holds them in.

// What is left of a `v_` or `stack_` variable once every fold has run is a place C# needs a
// variable for: its address is taken, it holds several cells, it is read twice, it is assigned
// in two places, or it holds a value across statements the order of evaluation keeps between.
// Each such one takes a name of its kind, `flag`, `num`, `obj`, `cell`, as a decompiler names a
// local no list names; so does a value read once by the statement after, which the fold did not
// move there because that statement evaluates first what the value's evaluation may change: C#
// evaluates in order, so a source held it in a variable too. ⚠ One is left its slot name: an
// object, an array or a delegate made, read once by the statement straight after, no address
// taken and one cell wide, which a source writes where it is read.
//
// A name is a label and changes no code.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::class::{Class, ClassKind, Method, Role, Unit};
use crate::gta6::script::ir::{self, Expr, Kind, Var, Width, FUNCTION_OFFSET};
use crate::gta6::script::names::Names;
use crate::gta6::script::print::{made_in_place, Tally};
use crate::gta6::script::tree::{self, Group, Stmt};

/// What a header says of the names [`named`] gives, where `locals` is on.
pub(crate) const KINDS_SAID: &str = "a variable named by a word of its kind alone (flag, num, \
                                     obj, callback, cell, cells, ptr, handle, vector, array, \
                                     text, hash, data, then _2 and on) holds a value the code \
                                     keeps where C# needs a variable, read twice, read past \
                                     other statements or after what is evaluated first where \
                                     it is read, its address taken or several cells wide; no \
                                     list names it, and the source may have held the value in \
                                     no variable";

/// How often a body assigns, reads and takes the address of each temporary.
#[derive(Clone, Copy, Default)]
struct Uses {
    defs: u32,
    reads: u32,
    addrs: u32,
}

/// The temporaries of `body` with what each does.
fn uses(body: &[Stmt]) -> BTreeMap<Var, Uses> {
    let mut found: BTreeMap<Var, Uses> = BTreeMap::new();
    tree::each_simple(body, &mut |s| {
        for target in s.targets().iter().filter(|v| v.is_temporary()) {
            found.entry(*target).or_default().defs += 1;
        }
    });
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Var(var) if var.is_temporary() => found.entry(*var).or_default().reads += 1,
            Expr::AddrOf { var, .. } if var.is_temporary() => {
                found.entry(*var).or_default().addrs += 1
            }
            _ => {}
        });
    });
    // A group is written as the one statement that makes what it names: its own parts' reads of it are not written.
    tree::each_sugar(body, &mut |sugar| match sugar {
        tree::Sugar::Group { parts, .. } => {
            let made: Vec<Var> = parts.iter().flat_map(|s| s.targets().to_vec()).collect();
            for part in parts {
                part.each_expr(&mut |top| {
                    top.walk(&mut |e| match e {
                        Expr::Var(var) if made.contains(var) => {
                            if let Some(used) = found.get_mut(var) {
                                used.reads = used.reads.saturating_sub(1);
                            }
                        }
                        Expr::AddrOf { var, .. } if made.contains(var) => {
                            if let Some(used) = found.get_mut(var) {
                                used.addrs = used.addrs.saturating_sub(1);
                            }
                        }
                        _ => {}
                    });
                });
            }
        }
        tree::Sugar::Try { catches, .. } => {
            for catch in catches {
                if let Some(var) = catch.var.filter(|v| v.is_temporary()) {
                    found.entry(var).or_default().defs += 1;
                }
            }
        }
        _ => {}
    });
    found
}

/// `e` under any source-reading sugar around it.
fn bare(mut e: &Expr) -> &Expr {
    while let Expr::Sugar { e: inner, .. } = e {
        e = inner;
    }
    e
}

/// `e` under any 64-bit casts around it.
fn bits(mut e: &Expr) -> &Expr {
    while let Expr::Cast {
        to: ir::Scalar::I64 | ir::Scalar::U64,
        e: inner,
    } = e
    {
        e = inner;
    }
    e
}

/// Whether `made` has the shape the printer actually collapses into one expression when inlined.
fn form_inlines(made: &Stmt) -> bool {
    match made {
        Stmt::Simple(_) => true,
        Stmt::Sugar(sugar) => match &**sugar {
            tree::Sugar::Group {
                kind: Group::Delegate,
                parts,
            } => match parts.as_slice() {
                [ir::Stmt::Assign { target, value }, ir::Stmt::Eval(call)] => {
                    matches!(bare(value), Expr::NewObject(_))
                        && matches!(
                            bare(call),
                            Expr::Call { args, .. }
                                if args.len() == 3 && *bare(bits(&args[0])) == Expr::Var(*target)
                        )
                }
                _ => false,
            },
            tree::Sugar::Group {
                kind: Group::Collection,
                parts,
            } => match parts.split_first() {
                Some((ir::Stmt::Assign { value, .. }, sets)) => {
                    !sets.is_empty()
                        && sets.len() <= 4096
                        && matches!(
                            bare(value),
                            Expr::NewArray { len, .. }
                                if matches!(bits(len), Expr::Const(c) if c.bits == sets.len() as u64)
                        )
                }
                _ => false,
            },
            tree::Sugar::Group {
                kind: Group::Construct,
                parts,
            } => {
                parts.len() >= 2
                    && matches!(
                        parts.first(),
                        Some(ir::Stmt::Assign { value, .. }) if matches!(bare(value), Expr::NewObject(_))
                    )
            }
            _ => false,
        },
        _ => false,
    }
}

/// The temporaries an object, an array or a delegate is made in that [`made_in_place`] will fold directly into the next statement.
fn read_next(body: &[Stmt], head: &ir::Head) -> BTreeSet<Var> {
    let tally = Tally::of(body);
    let mut found = BTreeSet::new();
    let mut work: Vec<&[Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        let mut i = 0;
        while i + 1 < list.len() {
            if form_inlines(&list[i]) {
                if let Some(var) = made_in_place(&list[i], &list[i + 1], &tally, head) {
                    if var.is_temporary() {
                        found.insert(var);
                    }
                    // The printer consumes both statements when folding a pair, so `list[i + 1]`
                    // will not be folded into `list[i + 2]`.
                    i += 2;
                    continue;
                }
            }
            i += 1;
        }
        for stmt in list {
            match stmt {
                Stmt::If { then, els, .. } => work.extend([then.as_slice(), els.as_slice()]),
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push(body)
                }
                Stmt::Switch { cases, .. } => work.extend(cases.iter().map(|c| c.body.as_slice())),
                Stmt::Sugar(sugar) => work.extend(sugar.parts().bodies),
                _ => {}
            }
        }
    }
    found
}

/// The word a local of this kind is named by, the type of an object as the user's lists name it.
fn word(kind: &Kind, width: Width, names: &Names) -> &'static str {
    let listed = |name: &str| {
        names
            .listed_type(name)
            .unwrap_or(name)
            .ends_with("Delegate")
    };
    match kind {
        Kind::Bool => "flag",
        Kind::Hash => "hash",
        Kind::F32 | Kind::F64 => "num",
        kind if kind.is_integer() => "num",
        Kind::Pointer => "ptr",
        Kind::Object(name) if listed(name) => "callback",
        Kind::Object(_) => "obj",
        Kind::String => "text",
        Kind::Vector => "vector",
        Kind::Handle => "handle",
        Kind::Array(_) => "array",
        Kind::Aggregate(_) => "cells",
        Kind::Unknown if width == Width::Cells => "cells",
        Kind::Unknown => "cell",
        _ => "data",
    }
}

/// The temporaries of `body` in the order the text first names them.
fn in_order(body: &[Stmt]) -> Vec<Var> {
    let mut found: Vec<Var> = Vec::new();
    let mut seen: BTreeSet<Var> = BTreeSet::new();
    let mut note = |var: Var| {
        if var.is_temporary() && seen.insert(var) {
            found.push(var);
        }
    };
    let mut work: Vec<&Stmt> = body.iter().rev().collect();
    while let Some(stmt) = work.pop() {
        let mut nested: Vec<&Stmt> = Vec::new();
        let mut exprs: Vec<&Expr> = Vec::new();
        match stmt {
            Stmt::Simple(s) => {
                s.each_expr(&mut |top| exprs.push(top));
                s.targets().iter().for_each(|var| note(*var));
            }
            Stmt::If { cond, then, els } => {
                exprs.push(cond);
                nested.extend(then.iter().chain(els));
            }
            Stmt::While { cond, body } | Stmt::DoWhile { body, cond } => {
                exprs.push(cond);
                nested.extend(body);
            }
            Stmt::Switch { value, cases } => {
                exprs.push(value);
                nested.extend(cases.iter().flat_map(|case| &case.body));
            }
            Stmt::Return(Some(value)) => exprs.push(value),
            // What else nests is named in the order its parts are walked: a name only labels.
            other => {
                tree::each_expr(std::slice::from_ref(other), &mut |top| exprs.push(top));
                tree::each_simple(std::slice::from_ref(other), &mut |s| {
                    s.targets().iter().for_each(|var| note(*var));
                });
            }
        }
        for top in exprs {
            top.walk(&mut |e| match e {
                Expr::Var(var) | Expr::AddrOf { var, .. } => note(*var),
                _ => {}
            });
        }
        work.extend(nested.into_iter().rev());
    }
    found
}

/// Names each temporary of `f` no rewrite took out by its kind, but an object, an array or a delegate made that the statement after its one assignment reads once.
pub fn named(f: &mut tree::Function, names: &Names) {
    if f.head.incomplete.is_some() {
        return;
    }
    let uses = uses(&f.body);
    if uses.is_empty() {
        return;
    }
    let next = read_next(&f.body, &f.head);
    let mut taken = names_of(f);
    let mut order = in_order(&f.body);
    let ordered: BTreeSet<Var> = order.iter().copied().collect();
    order.extend(uses.keys().filter(|var| !ordered.contains(var)).copied());
    for var in &order {
        let Some(used) = uses.get(var) else {
            continue;
        };
        let info = f.head.vars.get(var);
        if info.is_some_and(|info| info.name.is_some()) {
            continue;
        }
        let width = info.map_or(Width::Cell, |info| info.width);
        let kind = info.map(|info| info.kind.clone()).unwrap_or_default();
        let wide = width == Width::Cells || matches!(kind, Kind::Handle | Kind::Vector);
        let passed = used.defs == 1 && used.reads == 1 && used.addrs == 0 && !wide;
        if passed && next.contains(var) {
            continue;
        }
        let name = unique(word(&kind, width, names), &mut taken);
        let info = f.head.vars.entry(*var);
        info.or_insert_with(|| crate::gta6::script::ir::VarInfo::new(width))
            .name = Some(name);
    }
}

/// The names a function's text declares or reads by: its own, and each variable's.
fn names_of(f: &tree::Function) -> BTreeSet<String> {
    let mut taken: BTreeSet<String> = BTreeSet::new();
    taken.insert(f.head.name.clone());
    for (var, info) in &f.head.vars {
        taken.insert(info.name.clone().unwrap_or_else(|| var.to_string()));
    }
    taken
}

/// Gives each temporary of a lambda that goes by a name a function binding the lambda holds the next name of its word that neither holds, so that the lambda written in place hides nothing of its binder's.
// ⚠ [`named`] names each function alone, and a lambda's body may be written inside its binder's.
pub(crate) fn apart_in_place(unit: &mut Unit) {
    // Async step inlining (`joined_steps`) clears variable names copied from step functions, and
    // state-machine hoisting can expose unnamed temporaries after per-function `named` already ran.
    let empty_names = Names::default();
    for method in &mut unit.functions {
        named(&mut method.function, &empty_names);
    }
    let mut open_mut: Vec<&mut Class> = unit.classes.iter_mut().collect();
    while let Some(class) = open_mut.pop() {
        for method in &mut class.methods {
            named(&mut method.function, &empty_names);
        }
        open_mut.extend(class.nested.iter_mut());
    }
    let program = unit.program;
    let mut binders: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    let mut all: Vec<&Method> = unit.functions.iter().collect();
    while let Some(class) = open.pop() {
        all.extend(&class.methods);
        open.extend(&class.nested);
    }
    for method in all {
        let f = &method.function;
        let mut bound: BTreeSet<u32> = BTreeSet::new();
        tree::each_expr(&f.body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::FunctionRef { program: of, at } = e {
                    if *of == program {
                        bound.insert(*at & FUNCTION_OFFSET);
                    }
                }
            });
        });
        for at in bound.into_iter().filter(|at| *at != f.head.at) {
            binders.entry(at).or_default().extend(names_of(f));
        }
    }
    if binders.is_empty() {
        return;
    }
    let mut open: Vec<&mut Class> = unit.classes.iter_mut().collect();
    while let Some(class) = open.pop() {
        if class.kind == ClassKind::Closure {
            let lambdas = class.methods.iter_mut();
            for method in lambdas.filter(|method| method.role == Role::Lambda) {
                let Some(outer) = binders.get(&method.function.head.at) else {
                    continue;
                };
                let mut taken = outer.clone();
                taken.extend(names_of(&method.function));
                for (var, info) in method.function.head.vars.iter_mut() {
                    let clashes = info.name.as_ref().is_some_and(|name| outer.contains(name));
                    if !var.is_temporary() || !clashes {
                        continue;
                    }
                    let name = info.name.clone().unwrap_or_default();
                    let word = match name.rsplit_once('_') {
                        Some((word, n)) if n.parse::<u32>().is_ok() => word.to_owned(),
                        _ => name,
                    };
                    info.name = Some(unique(&word, &mut taken));
                }
            }
        }
        open.extend(class.nested.iter_mut());
    }
}

fn unique(word: &str, taken: &mut BTreeSet<String>) -> String {
    let mut name = word.to_owned();
    let mut n = 1;
    while taken.contains(&name) {
        n += 1;
        name = format!("{word}_{n}");
    }
    taken.insert(name.clone());
    name
}

#[cfg(test)]
mod tests;
