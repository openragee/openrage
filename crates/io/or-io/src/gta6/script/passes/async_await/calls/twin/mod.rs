//! A step function whose code a kick-off runs in line on its first call, word for word: the method
//! is that kick-off, and the step function, which only the runtime calls on a resumed await, is not
//! written again.

// The compiler writes a kick-off that runs the step's body itself, on the machine in its own
// frame, and suspends by boxing that machine: each resumed await then runs the step function.
// Where the step function's instructions are those the kick-off runs from some instruction on,
// one for one but for its machine and the names of variables and jumps (read where the program's
// bytes are, and held in the project), or where its copy (its fields read as variables) prints as
// the kick-off's copy does, the one text says what both run.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::class::{Class, Method, Unit};
use crate::gta6::script::decode::{self, Insn};
use crate::gta6::script::ir::{Expr, FunctionKey, TypeKey, Var};
use crate::gta6::script::opcode::Op;
use crate::gta6::script::print;
use crate::gta6::script::program::Program;
use crate::gta6::script::tree;
use crate::gta6::script::{Context, Pass, Project};

use super::hoist::{self, Machine};
use super::{compilers_own, every, kick, machines, Own, Written};

/// The kick-off of each machine class of `unit` and the step function of it the kick-off may run in line: the one method but the step that awaits and boxes the machine's type, by the step's offset.
fn pairs<'u>(unit: &'u Unit, apart: &[Method]) -> Vec<(&'u Class, &'u Method, &'u Method)> {
    let mut kicks: BTreeMap<TypeKey, Vec<&Method>> = BTreeMap::new();
    for method in every(unit) {
        if !kick::awaits(&method.function.body) {
            continue;
        }
        if let Some(key) = hoist::machine_type(&method.function.body, unit, apart) {
            kicks.entry(key).or_default().push(method);
        }
    }
    let mut found = Vec::new();
    for class in machines(unit) {
        let ats: BTreeSet<u32> = class.methods.iter().map(|m| m.function.head.at).collect();
        let outside: Vec<&Method> = (kicks.get(&class.key).into_iter().flatten())
            .filter(|kick| !ats.contains(&kick.function.head.at))
            .copied()
            .collect();
        let [kick] = outside.as_slice() else {
            continue;
        };
        for step in class
            .methods
            .iter()
            .filter(|m| kick::awaits(&m.function.body))
        {
            found.push((class, *kick, step));
        }
    }
    found
}

/// The step functions of `unit`, by offset, that a kick-off of it runs in line word for word, named by no code written and reached from no other program, the other methods of their machines the compiler's own: as the project's twins say, or as the two copies print.
pub(super) fn twins(
    unit: &Unit,
    written: &[Written],
    own: &BTreeMap<FunctionKey, Own>,
    joined: &BTreeSet<u32>,
    starts: &BTreeMap<u32, u32>,
    apart: &[Method],
    cx: &Context<'_>,
) -> BTreeSet<u32> {
    let program = unit.program;
    let alone = print::unimported(program, cx.project);
    let reached = |at: u32| {
        !alone
            && cx
                .project
                .reached_from_outside(FunctionKey::new(program, at))
    };
    let mut named: BTreeMap<u32, u32> = BTreeMap::new();
    for method in every(unit) {
        kick::names_in(&kick::written(&method.function).body, program, &mut named);
    }
    let copies: BTreeMap<u32, &Written> = written.iter().map(|w| (w.original.head.at, w)).collect();
    let mut found = BTreeSet::new();
    for (class, kick, method) in pairs(unit, apart) {
        let at = method.function.head.at;
        let key = FunctionKey::new(program, at);
        let free = !own.contains_key(&key)
            && !joined.contains(&at)
            && named.get(&at).copied().unwrap_or_default() == 0
            && !starts.values().any(|to| *to == at)
            && !reached(at);
        let others = (class.methods.iter())
            .filter(|other| other.function.head.at != at)
            .all(|other| compilers_own(&other.function.body) && !reached(other.function.head.at));
        if !free || !others {
            continue;
        }
        // ⚠ What the instructions show, read where the program was: the passes may read the one
        // code otherwise on a machine in a frame than through a parameter.
        if cx.project.outside.asyncs.twins.contains(&key) {
            found.insert(at);
            continue;
        }
        let Some(copy) = copies.get(&kick.function.head.at) else {
            continue;
        };
        let mut bare = method.function.clone();
        kick::unfielded(&mut bare.body, &BTreeSet::from([class.key]));
        let none = BTreeMap::new();
        let Some(step) = hoist::hoisted(
            &bare,
            Machine::Param,
            &class.fields,
            &[],
            &[],
            &none,
            hoist::Filled::of(cx),
        ) else {
            continue;
        };
        if alike(&copy.whole, &step.whole, cx) {
            found.insert(at);
        } else {
            tracing::debug!(
                program,
                step = at,
                kick = kick.function.head.at,
                "a step is not the code its kick-off runs in line"
            );
        }
    }
    found
}

/// The step functions of `unit`, by offset, whose instructions in `program` a kick-off of it runs in line as they stand: the same steps, its machine in a local where the step has it in its parameter, its variables and the places it jumps to renamed one for one, and each `return` a jump to where the kick-off hands back its task.
pub fn twins_of(program: &Program, project: &Project, unit: &Unit) -> BTreeSet<u32> {
    let row = |at: u32| program.functions.iter().find(|row| row.at == at);
    let mut found = BTreeSet::new();
    for (_, kick, step) in pairs(unit, &[]) {
        let Some(machine) = hoist::machine_local(&kick.function.body) else {
            continue;
        };
        let (Some(k), Some(s)) = (row(kick.function.head.at), row(step.function.head.at)) else {
            continue;
        };
        let (Ok(k), Ok(s)) = (
            decode::function_in(program, project, k),
            decode::function_in(program, project, s),
        ) else {
            continue;
        };
        if same_code(&s, &k, machine) {
            found.insert(step.function.head.at);
        }
    }
    found
}

/// A variable no function has: the machine, where the step reads it through its parameter and the kick-off through its local.
const HELD: Var = Var::Value {
    at: u32::MAX - 2,
    index: 0,
};
/// A variable no function has: what a skeleton holds in the place of each variable.
const PLACE: Var = Var::Value {
    at: u32::MAX - 3,
    index: 0,
};

/// Whether the instructions `step` are those `kick` runs from some instruction on, as [`twins_of`] reads them.
// Read as one run of steps each, past what changes nothing: the compiler may join two steps into
// one instruction in one function and not in the other.
fn same_code(step: &[Insn], kick: &[Insn], machine: Var) -> bool {
    // ⚠ The step's parameter is the machine only where nothing sets it.
    let set_param =
        (step.iter().flat_map(|insn| &insn.ops)).any(|op| op == &Op::Set(Var::Param(0)));
    let s = flat(step);
    let k = flat(kick);
    if set_param || s.is_empty() {
        return false;
    }
    (0..k.len()).filter(|at| k[*at].2).any(|at| {
        matched(&s, &k[at..], machine)
            .is_some_and(|holder| holder.is_none_or(|holder| holds(&k, at, holder, machine)))
    })
}

/// Whether the kick-off's variable `holder` holds the machine's address wherever its steps from `from` on read it: set once, before them, to that address.
// The steps before `from` are followed as the stack they work: a value it cannot follow proves nothing.
fn holds(kick: &[(u32, &Op, bool)], from: usize, holder: Var, machine: Var) -> bool {
    let sets = (kick.iter())
        .filter(|(_, op, _)| **op == Op::Set(holder))
        .count();
    if sets != 1 {
        return false;
    }
    let mut stack: Vec<Option<Expr>> = Vec::new();
    for (_, op, _) in &kick[..from] {
        match op {
            Op::Push { e, cells: 1 } => stack.push(Some(e.clone())),
            Op::Push { cells, .. } => stack.extend((0..*cells).map(|_| None)),
            Op::Set(var) => {
                let value = stack.pop().flatten();
                if *var == holder {
                    return value
                        == Some(Expr::AddrOf {
                            var: machine,
                            cell: 0,
                        });
                }
            }
            Op::Copy { depth: 0, cells: 1 } => {
                let top = stack.last().cloned().flatten();
                stack.push(top);
            }
            Op::Unsized { .. } | Op::Jump { .. } | Op::Branch { .. } | Op::Switch { .. } => {
                return false;
            }
            other => {
                let (pops, pushes) = other.stack();
                for _ in 0..pops {
                    stack.pop();
                }
                stack.extend((0..pushes).map(|_| None));
            }
        }
    }
    false
}

/// Each step of `code` that changes something, with the offset of its instruction and whether it is the instruction's first.
fn flat(code: &[Insn]) -> Vec<(u32, &Op, bool)> {
    let mut steps = Vec::new();
    for insn in code {
        let mut first = true;
        for op in insn.ops.iter().filter(|op| **op != Op::Nop) {
            steps.push((insn.at, op, first));
            first = false;
        }
    }
    steps
}

/// Whether `step` is `kick` from its first step on, as [`same_code`] reads them, and the variable of the kick-off that holds the machine where one does; `None` where it is not.
fn matched(
    step: &[(u32, &Op, bool)],
    kick: &[(u32, &Op, bool)],
    machine: Var,
) -> Option<Option<Var>> {
    let mut vars = Pairs::default();
    // Where each instruction of the step starts in the kick-off: `None` where it starts inside one.
    let mut places: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    let mut jumps: Vec<(u32, u32)> = Vec::new();
    let mut exits: BTreeSet<u32> = BTreeSet::new();
    let mut last = 0u32;
    let in_step = |e: &Expr| held(e, &|var| var == Var::Param(0), None);
    let in_kick = |e: &Expr| held(e, &|_| false, Some(machine));
    for (i, (at, a, starts)) in step.iter().enumerate() {
        // The step's last `return` is where the kick-off goes on, to hand back its task.
        if **a == (Op::Return { cells: 0 })
            && i + 1 == step.len()
            && !matches!(kick.get(i), Some((_, Op::Jump { .. }, _)))
        {
            let Some((to, _, true)) = kick.get(i) else {
                return None;
            };
            if *starts {
                places.insert(*at, None);
            }
            exits.insert(*to);
            break;
        }
        let (to, b, first) = kick.get(i)?;
        if *starts {
            places.insert(*at, first.then_some(*to));
        }
        last = *to;
        let fits = match (*a, *b) {
            (Op::Push { e: x, cells: n }, Op::Push { e: y, cells: m }) => {
                n == m && vars.same(&in_step(x), &in_kick(y))
            }
            (Op::Set(x), Op::Set(y)) => vars.bind(*x, *y),
            (Op::Jump { to: x }, Op::Jump { to: y })
            | (Op::Branch { to: x }, Op::Branch { to: y }) => {
                jumps.push((*x, *y));
                true
            }
            (
                Op::Switch {
                    cases: x,
                    default: dx,
                },
                Op::Switch {
                    cases: y,
                    default: dy,
                },
            ) => {
                jumps.push((*dx, *dy));
                let same = x.len() == y.len() && x.iter().zip(y).all(|((a, _), (b, _))| a == b);
                jumps.extend(x.iter().zip(y).map(|((_, t), (_, u))| (*t, *u)));
                same
            }
            // A `return` of the step is the kick-off's jump to where it hands back its task.
            (Op::Return { cells: 0 }, Op::Jump { to }) => {
                exits.insert(*to);
                true
            }
            (x, y) => x == y,
        };
        if !fits {
            return None;
        }
    }
    let jumped = (jumps.iter()).all(|(x, y)| places.get(x) == Some(&Some(*y)));
    (jumped && exits.len() == 1 && exits.iter().all(|to| *to > last)).then_some(vars.holder)
}

/// `e` with the machine's address written as one variable where the step reads it through its parameter, or the kick-off by the address of its local.
fn held(e: &Expr, holds: &dyn Fn(Var) -> bool, machine: Option<Var>) -> Expr {
    let mut e = e.clone();
    e.walk_mut(&mut |node| {
        let machine_here = match &*node {
            Expr::Var(var) => holds(*var),
            Expr::AddrOf { var, cell: 0 } => Some(*var) == machine,
            _ => false,
        };
        if machine_here {
            *node = Expr::Var(HELD);
        }
    });
    e
}

/// The variables of the two codes, matched: the step's locals the kick-off's shifted by one count, and the machine the variable of the kick-off that holds its address, or that address.
#[derive(Default)]
struct Pairs {
    shift: Option<i64>,
    holder: Option<Var>,
    there: BTreeMap<Var, Var>,
    back: BTreeMap<Var, Var>,
}

impl Pairs {
    fn bind(&mut self, a: Var, b: Var) -> bool {
        if a == HELD {
            if b == HELD {
                return true;
            }
            return *self.holder.get_or_insert(b) == b && !self.back.contains_key(&b);
        }
        if b == HELD || Some(b) == self.holder {
            return false;
        }
        if let (Var::Local(n), Var::Local(m)) = (a, b) {
            let by = i64::from(m) - i64::from(n);
            if *self.shift.get_or_insert(by) != by {
                return false;
            }
        }
        let there = *self.there.entry(a).or_insert(b);
        let back = *self.back.entry(b).or_insert(a);
        there == b && back == a
    }

    /// Whether `a` and `b` are one expression but for variables matched.
    fn same(&mut self, a: &Expr, b: &Expr) -> bool {
        let (sa, va) = skeleton(a);
        let (sb, vb) = skeleton(b);
        sa == sb && va.len() == vb.len() && va.into_iter().zip(vb).all(|(x, y)| self.bind(x, y))
    }
}

/// `e` with each variable it names written as one placeholder, and the variables in the order met.
fn skeleton(e: &Expr) -> (Expr, Vec<Var>) {
    let mut vars = Vec::new();
    let mut e = e.clone();
    e.walk_mut(&mut |node| {
        if let Expr::Var(var) | Expr::AddrOf { var, .. } = node {
            vars.push(*var);
            *var = PLACE;
        }
    });
    (e, vars)
}

/// Whether two functions print alike but for their heads, the variables they declare first, and the names of their variables and labels.
fn alike(a: &tree::Function, b: &tree::Function, cx: &Context<'_>) -> bool {
    // Declared with no value, the leading declarations are what `canonical` leaves out;
    // clear inferred var kinds so type-only casts or `addr(ref ...)` do not hide a twin.
    let cx = &Context::new(cx.names, cx.project, cx.options.without(Pass::ZeroInit));
    let shown = |f: &tree::Function| {
        let mut f = f.clone();
        for info in f.head.vars.values_mut() {
            info.kind = crate::gta6::script::ir::Kind::Unknown;
        }
        let mut text = String::new();
        print::function_in(&mut text, &f, cx);
        canonical(&text)
    };
    let (a, b) = (shown(a), shown(b));
    !a.is_empty() && a == b
}

/// The statements of a printed function, its leading declarations and its last bare `return;` left out, each variable and label named by where it is first met.
fn canonical(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(open) = lines.iter().position(|line| line.trim() == "{") else {
        return Vec::new();
    };
    let Some(close) = lines.iter().rposition(|line| line.trim() == "}") else {
        return Vec::new();
    };
    let Some(body) = lines.get(open + 1..close) else {
        return Vec::new();
    };
    // The declarations of the variables a body starts with: a list of names, no value.
    let declares = |line: &str| {
        let line = line.trim();
        line.ends_with([';', ','])
            && !line.contains(['=', '(', '{'])
            && !line.starts_with("return")
            && !line.starts_with("goto")
            && !line.starts_with("break")
            && !line.starts_with("continue")
    };
    let first = body
        .iter()
        .position(|line| !declares(line))
        .unwrap_or(body.len());
    let mut kept: Vec<&str> = body[first..].to_vec();
    if kept.last().is_some_and(|line| line.trim() == "return;") {
        kept.pop();
    }
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    kept.iter().map(|line| renamed(line, &mut names)).collect()
}

/// `line` with each name of a variable or label it holds written as the place it was first met.
fn renamed(line: &str, names: &mut BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() {
        let word = bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_';
        if !word {
            out.push(char::from(bytes[at]));
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
            at += 1;
        }
        let token = &line[start..at];
        let slot = |prefix: &str| {
            token.strip_prefix(prefix).is_some_and(|rest| {
                !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_')
            })
        };
        let variable = slot("local_")
            || slot("v_")
            || slot("stack_")
            || slot("label_")
            || slot("block_")
            || (token.len() > 1
                && token.starts_with('p')
                && token[1..].bytes().all(|b| b.is_ascii_digit()));
        match variable {
            true => {
                let next = format!("#{}", names.len());
                out.push_str(names.entry(token.to_owned()).or_insert(next));
            }
            false => out.push_str(token),
        }
    }
    out
}

#[cfg(test)]
mod tests;
