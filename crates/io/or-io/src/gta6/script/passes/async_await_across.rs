//! The `async` methods of programs that call each other's: what each program shows of them, and
//! what the programs agree is written as a method.

// A program shows its step functions its own code lets be written as their methods, and every call
// its written code makes of a function of another program, each read as the call of a method where
// its set-up is one. [`agreed`] takes a step function to be written as its method where every call
// of it and of its start functions in every program is read so and all copy the same fields, and
// takes its machine to be written nowhere where no other program's text names the machine's type
// once those calls are out of sight.
//
// ⚠ Each program reads the table alike: the home writes the method only as agreed, a caller writes
// a call of it only where agreed, and what each showed is what it writes.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::gta6::script::class::Unit;
use crate::gta6::script::ir::{FunctionKey, TypeKey};
use crate::gta6::script::project::outside::AsyncMethod;
use crate::gta6::script::{Context, Pass, Project};

use super::{
    agreed_fields, called, compilers_own, every, kick, machines, named_elsewhere, named_types,
    sites_in, starts_of, unwritten_helpers, Own, Ways,
};
use crate::gta6::script::passes::async_await::hoist::{self, Machine};

/// What one program shows of the `async` methods its code holds and calls.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Across {
    pub program: u32,
    /// Its step functions its own code lets be written as their methods, by offset.
    pub steps: BTreeMap<u32, Candidate>,
    /// Its step functions read into their kick-offs, by offset, each with the kick-off a call made in line elsewhere is written as calling.
    pub kicks: BTreeMap<u32, Kicked>,
    /// Each function of another program its written code names, by what it is.
    pub named: BTreeMap<FunctionKey, Calls>,
    /// The types its written code names once every call read as the call of a method of another program is out of sight.
    pub types: BTreeSet<TypeKey>,
    /// Whether a function of it did not lift, and what its instructions name where they were read: a step or a start that one names is no method.
    #[serde(default)]
    pub blind: bool,
    #[serde(default)]
    pub unlifted: Option<BTreeSet<FunctionKey>>,
    /// The types the instructions of its functions that did not lift name.
    #[serde(default)]
    pub unlifted_types: BTreeSet<TypeKey>,
    /// Its step functions whose instructions a kick-off of it runs in line as they stand, by offset: [`twins_of`](super::twins_of).
    #[serde(default)]
    pub twins: BTreeSet<u32>,
    /// Its enumerators whose `MoveNext` reads as an iterator, each with the offsets of the class's methods.
    #[serde(default)]
    pub iterators: BTreeMap<TypeKey, BTreeSet<u32>>,
}

/// The step functions whose instructions a kick-off of their program runs in line, as every program of `shown` showed its own.
pub fn twins(shown: &[Across]) -> BTreeSet<FunctionKey> {
    (shown.iter())
        .flat_map(|facts| {
            facts
                .twins
                .iter()
                .map(|at| FunctionKey::new(facts.program, *at))
        })
        .collect()
}

/// What the functions of a program that did not lift name, read off their instructions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unlifted {
    /// The functions they call and refer to.
    pub functions: BTreeSet<FunctionKey>,
    /// The types they make, test, call through or work at.
    pub types: BTreeSet<TypeKey>,
}

/// What the functions of `unit` that did not lift name, read off their instructions in `program`; `None` where some instruction is not read.
pub fn unlifted_names(
    program: &crate::gta6::script::program::Program,
    project: &Project,
    unit: &Unit,
) -> Option<Unlifted> {
    use crate::gta6::script::ir::{Callee, Expr};
    use crate::gta6::script::opcode::Op;
    use crate::gta6::script::print::kind_types;
    use crate::gta6::script::project::signatures::key_of;
    let unlifted: BTreeSet<u32> = (every(unit).into_iter())
        .filter(|method| method.function.head.incomplete.is_some())
        .map(|method| method.function.head.at)
        .collect();
    let mut named = Unlifted::default();
    let callee_types = |callee: &Callee, types: &mut BTreeSet<TypeKey>| match callee {
        Callee::Virtual { ty, .. } => types.extend(TypeKey::of_name(ty)),
        Callee::Intrinsic { ty: Some(ty), .. } => types.extend(TypeKey::of(ty)),
        _ => {}
    };
    for row in program
        .functions
        .iter()
        .filter(|row| unlifted.contains(&row.at))
    {
        let insns = crate::gta6::script::decode::function_in(program, project, row).ok()?;
        for op in insns.iter().flat_map(|insn| &insn.ops) {
            match op {
                Op::Call { callee, .. } | Op::Unsized { callee, .. } => {
                    named.functions.extend(key_of(program.program, callee));
                    callee_types(callee, &mut named.types);
                }
                Op::Push { e, .. } => e.walk(&mut |e| match e {
                    Expr::FunctionRef { program, at } => {
                        named.functions.insert(FunctionKey::new(*program, *at));
                    }
                    Expr::NewObject(ty)
                    | Expr::NewArray { ty, .. }
                    | Expr::VirtualFunctionRef { ty, .. } => named.types.extend(TypeKey::of(ty)),
                    Expr::Const(c) => kind_types(&c.kind, &mut named.types),
                    Expr::Binary { at, .. } => kind_types(at, &mut named.types),
                    Expr::Call { callee, .. } => callee_types(callee, &mut named.types),
                    _ => {}
                }),
                Op::NewArray { ty, .. } | Op::VirtualFunctionRef { ty, .. } => {
                    named.types.extend(TypeKey::of(ty));
                }
                Op::Binary { at, .. } => kind_types(at, &mut named.types),
                _ => {}
            }
        }
    }
    Some(named)
}

/// A step function its program's own code lets be written as its method.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The fields its program's calls of it copy, by rising offset; `None` where none calls it.
    pub params: Option<Vec<u32>>,
    /// The fields of its machine a parameter may be: where each run of what its code reaches starts, and how many bytes it is.
    pub slots: Vec<(u32, u32)>,
    /// The fields its code may read before it writes them, each of which must be a parameter.
    pub unset: BTreeSet<u32>,
    /// How many bytes its program's calls copy into each field.
    pub widths: BTreeMap<u32, u32>,
    /// Its start functions, by offset.
    pub starts: BTreeSet<u32>,
    pub reads: bool,
    pub machine: TypeKey,
    /// The other methods of its machine, by offset.
    pub others: BTreeSet<u32>,
}

/// A step function read into its kick-off, which takes only what a call made in line copies.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kicked {
    pub kick: u32,
    /// The field the kick-off copies each of its parameters into, in their order.
    pub order: Vec<u32>,
    /// The fields it stores a constant into.
    pub constants: Vec<(u32, u64)>,
    /// How many bytes it copies into each field.
    pub widths: BTreeMap<u32, u32>,
    pub starts: BTreeSet<u32>,
    pub machine: TypeKey,
    pub others: BTreeSet<u32>,
}

/// What a program's written code does with one function of another program.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calls {
    /// How often it names the function.
    pub named: u32,
    /// Each of its calls read as the call of a method.
    pub sites: Vec<Seen>,
}

/// One call read as the call of a method, as its program shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The fields it copies by rising offset; `None` where their order counts and is another.
    pub fields: Option<Vec<u32>>,
    /// Whether it reads the task, and whether it is handed the builder too.
    pub reads: bool,
    pub handed: bool,
    /// The fields in the order it copies them, whether every value is worked out with no call, and the constants it copies.
    pub order: Vec<u32>,
    pub quiet: bool,
    pub constants: Vec<(u32, u64)>,
    /// How many bytes it copies into each field.
    pub widths: BTreeMap<u32, u32>,
}

/// The field of a kick-off's parameter it copies nowhere and reads nowhere: what a call of it is handed there is read by no one.
pub(super) const UNREAD: u32 = u32::MAX;

/// Whether a call that copies as `seen` does does what the kick-off `kicked` does: the same fields, the kick-off's constants, its parameters' values worked out in their order.
pub(super) fn fits_kick(seen: &Seen, order: &[u32], constants: &[(u32, u64)]) -> bool {
    let order: Vec<u32> = order.iter().copied().filter(|at| *at != UNREAD).collect();
    let order = order.as_slice();
    let had: BTreeSet<u32> = seen.order.iter().copied().collect();
    let wants: BTreeSet<u32> = (order.iter().copied())
        .chain(constants.iter().map(|(at, _)| *at))
        .collect();
    let stored = constants.iter().all(|kept| seen.constants.contains(kept));
    let params: Vec<u32> = (seen.order.iter().copied())
        .filter(|at| order.contains(at))
        .collect();
    had.len() == seen.order.len() && had == wants && stored && (seen.quiet || params == order)
}

/// What the kick-off `f`, holding its machine in a local, copies: the field each parameter goes into, in their order, and the constants; `None` where it copies anything else or a parameter twice, or one it reads elsewhere not at all.
// A parameter of several cells is copied whole, by as many bytes: the cells after its first are its own.
// A parameter of one cell it neither copies nor reads is [`UNREAD`].
#[allow(clippy::type_complexity)]
pub(super) fn kicked_of(
    f: &crate::gta6::script::tree::Function,
) -> Option<(Vec<u32>, Vec<(u32, u64)>, BTreeMap<u32, u32>)> {
    use crate::gta6::script::ir::{Expr, Stmt, Var};
    use crate::gta6::script::tree::{self, Sugar};
    let local = hoist::machine_local(&f.body)?;
    let mut copied: Vec<Option<(u32, u32)>> = vec![None; usize::try_from(f.head.params).ok()?];
    let mut constants = Vec::new();
    let mut widths = BTreeMap::new();
    for stmt in &f.body {
        let (offset, value, bytes) = match stmt {
            tree::Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_)) => continue,
            tree::Stmt::Simple(Stmt::Store {
                kind,
                addr: Expr::AddrOf { var, cell: 0 },
                offset,
                value,
            }) if *var == local && *offset >= super::super::FIELDS => {
                (*offset, value, kind.bytes())
            }
            tree::Stmt::Simple(Stmt::StoreBytes {
                addr: Expr::AddrOf { var, cell: 0 },
                offset,
                value,
                bytes,
            }) if *var == local && *offset >= super::super::FIELDS => (*offset, value, *bytes),
            _ => break,
        };
        match super::super::unwide(value) {
            Expr::Var(Var::Param(n)) => {
                let slot = copied.get_mut(usize::try_from(*n).ok()?)?;
                if slot.replace((offset, bytes.div_ceil(8).max(1))).is_some() {
                    return None;
                }
            }
            Expr::Const(c) => constants.push((offset, c.bits)),
            _ => break,
        }
        if widths.insert(offset, bytes).is_some() {
            return None;
        }
    }
    let mut read: BTreeSet<Var> = BTreeSet::new();
    tree::each_expr(&f.body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
                read.insert(*var);
            }
        })
    });
    tree::each_simple(&f.body, &mut |stmt| {
        read.extend(stmt.targets().iter().copied())
    });
    let mut order = Vec::new();
    let mut n = 0usize;
    while n < copied.len() {
        let Some((field, cells)) = copied[n] else {
            let unread = !read.contains(&Var::Param(u32::try_from(n).ok()?));
            // ⚠ The parameter after it is its own: one of several cells would have a copy of its first.
            if !unread {
                return None;
            }
            order.push(UNREAD);
            n += 1;
            continue;
        };
        order.push(field);
        let past = n.checked_add(usize::try_from(cells).ok()?)?;
        if copied
            .get(n + 1..past.min(copied.len()))?
            .iter()
            .any(Option::is_some)
        {
            return None;
        }
        n = past;
    }
    Some((order, constants, widths))
}

/// What `site` shows of itself to the programs that agree.
pub(super) fn seen_of(site: &super::Site) -> Seen {
    use crate::gta6::script::ir::Expr;
    Seen {
        fields: agreed_fields(std::slice::from_ref(site)),
        reads: site.task.is_some(),
        handed: site.start.is_some(),
        order: site.given.iter().map(|(at, _)| *at).collect(),
        quiet: site
            .given
            .iter()
            .all(|(_, value)| super::super::quiet(value)),
        constants: (site.given.iter())
            .filter_map(|(at, value)| match super::super::unwide(value) {
                Expr::Const(c) => Some((*at, c.bits)),
                _ => None,
            })
            .collect(),
        widths: site.widths.clone(),
    }
}

/// What `unit` shows of its `async` methods and of those of other programs it calls, as [`write_unit`](super::write_unit) reads the unit before it writes anything; `unlifted`, what its functions that did not lift name, [`unlifted_names`].
pub fn across(
    unit: &mut Unit,
    joined: &BTreeSet<u32>,
    unlifted: Option<Unlifted>,
    cx: &Context<'_>,
) -> Across {
    let program = unit.program;
    let mut facts = Across {
        program,
        ..Across::default()
    };
    let newer = cx.options.on(Pass::Await) && cx.options.on(Pass::AsyncLocals);
    // ⚠ Only a program that shows what its text names may show an enumerator no other names.
    if cx.options.on(Pass::Iterators) && newer {
        facts.iterators = super::super::iterated::shown(unit);
    }
    super::super::hide_machines_in(unit, joined, cx.project, newer);
    if !newer {
        return facts;
    }
    let helpers = unwritten_helpers(unit, cx);
    if !helpers.is_empty() {
        super::super::hide_machines_in(unit, joined, cx.project, newer);
    }
    // ⚠ A function that did not lift may call in line any step its instructions name: none of those is shown.
    facts.blind = super::blind(unit);
    let unlifted = unlifted.filter(|_| facts.blind);
    facts.unlifted_types = unlifted
        .as_ref()
        .map(|u| u.types.clone())
        .unwrap_or_default();
    facts.unlifted = unlifted.map(|u| u.functions);
    let starts = starts_of(unit);
    let unnamed = |at: u32| {
        !facts.blind
            || (facts.unlifted.as_ref())
                .is_some_and(|named| !named.contains(&FunctionKey::new(program, at)))
    };
    let none = BTreeMap::new();
    let ways = Ways {
        program,
        starts: &starts,
        agreed: &none,
    };
    let (calls, found) = sites_in(unit, &ways);
    let mut named: BTreeMap<u32, u32> = BTreeMap::new();
    for method in every(unit) {
        if starts.contains_key(&method.function.head.at) {
            continue;
        }
        kick::names_in(&kick::written(&method.function).body, program, &mut named);
    }
    let count = |held: &BTreeMap<u32, u32>, at: u32| held.get(&at).copied().unwrap_or_default();
    let sited = |at: u32| {
        found
            .get(&FunctionKey::new(program, at))
            .copied()
            .unwrap_or_default()
    };
    for class in machines(unit) {
        for method in &class.methods {
            let at = method.function.head.at;
            if !kick::awaits(&method.function.body) || joined.contains(&at) {
                continue;
            }
            let begins: BTreeSet<u32> = (starts.iter())
                .filter(|(_, to)| **to == at)
                .map(|(start, _)| *start)
                .collect();
            if !std::iter::once(at)
                .chain(begins.iter().copied())
                .all(unnamed)
            {
                continue;
            }
            let every_way = std::iter::once(at)
                .chain(begins.iter().copied())
                .all(|at| count(&named, at) == sited(at));
            let others = (class.methods.iter())
                .filter(|other| other.function.head.at != at)
                .all(|other| compilers_own(&other.function.body));
            if !every_way || !others {
                continue;
            }
            let sites = calls
                .get(&FunctionKey::new(program, at))
                .map(Vec::as_slice)
                .unwrap_or_default();
            let params = match sites.is_empty() {
                true => None,
                false => match agreed_fields(sites) {
                    Some(fields) => Some(fields),
                    None => continue,
                },
            };
            // What its code reaches of its machine says which fields a parameter may be, whatever they are.
            let mut bare = method.function.clone();
            kick::unfielded(&mut bare.body, &BTreeSet::from([class.key]));
            let widths = super::widths_of(sites).unwrap_or_default();
            let made = hoist::hoisted(
                &bare,
                Machine::Param,
                &class.fields,
                &[],
                &[],
                &widths,
                hoist::Filled::of(cx),
            );
            let Some(made) = made else {
                continue;
            };
            let reads = sites.iter().any(|site| site.task.is_some());
            let others = (class.methods.iter())
                .map(|other| other.function.head.at)
                .filter(|other| *other != at)
                .collect();
            facts.steps.insert(
                at,
                Candidate {
                    params,
                    slots: made.slot_spans(),
                    unset: made.unset().clone(),
                    widths,
                    starts: begins,
                    reads,
                    machine: class.key,
                    others,
                },
            );
        }
    }
    // A step read into its kick-off: what the kick-off copies, where a call made in line elsewhere can be its call.
    for class in machines(unit).into_iter().filter(|_| !facts.blind) {
        let Some(step) = (class.methods.iter())
            .map(|method| method.function.head.at)
            .find(|at| joined.contains(at))
        else {
            continue;
        };
        let typed = |method: &&crate::gta6::script::class::Method| {
            method.function.head.at != step
                && kick::awaits(&method.function.body)
                && hoist::machine_type(&method.function.body, unit, &helpers) == Some(class.key)
        };
        let kicks: Vec<_> = every(unit).into_iter().filter(typed).collect();
        let [kick] = kicks.as_slice() else {
            continue;
        };
        // The fields the kick-off stores are read through the machine's type, as a call's set-up stores them.
        let mut bare = kick.function.clone();
        kick::unfielded(&mut bare.body, &BTreeSet::from([class.key]));
        let Some((order, constants, widths)) = kicked_of(&bare) else {
            continue;
        };
        // ⚠ A method's first parameter is its receiver, written before the dot: none stands for one unread.
        if !kick.is_static && order.first() == Some(&UNREAD) {
            continue;
        }
        let begins: BTreeSet<u32> = (starts.iter())
            .filter(|(_, to)| **to == step)
            .map(|(start, _)| *start)
            .collect();
        let others = (class.methods.iter())
            .map(|other| other.function.head.at)
            .filter(|other| *other != step)
            .collect();
        facts.kicks.insert(
            step,
            Kicked {
                kick: kick.function.head.at,
                order,
                constants,
                widths,
                starts: begins,
                machine: class.key,
                others,
            },
        );
    }
    for (key, n) in named_elsewhere(unit) {
        facts.named.entry(key).or_default().named = n;
    }
    let mut foreign: BTreeMap<FunctionKey, Own> = BTreeMap::new();
    for (step, sites) in &calls {
        if step.program() == program {
            continue;
        }
        for site in sites {
            let key = site.start.unwrap_or(site.step);
            let fields = agreed_fields(std::slice::from_ref(site));
            facts
                .named
                .entry(key)
                .or_default()
                .sites
                .push(seen_of(site));
            if let Some(params) = fields {
                foreign.entry(*step).or_insert_with(|| Own {
                    params,
                    callee: site.callee.clone(),
                    reads: site.task.is_some(),
                    widths: site.widths.clone(),
                    kick: false,
                });
            }
        }
    }
    // What the program's text names with every call of another program's method out of sight.
    let mut shown = unit.clone();
    let mut copies: BTreeMap<u32, crate::gta6::script::tree::Function> = BTreeMap::new();
    for method in every(unit) {
        if let Some(copy) = called(&method.function, &ways, &foreign) {
            copies.insert(method.function.head.at, copy.whole);
        }
    }
    for methods in super::methods_mut(&mut shown) {
        for method in methods.iter_mut() {
            if let Some(copy) = copies.get(&method.function.head.at) {
                method.function = copy.clone();
            }
        }
    }
    facts.types = named_types(&shown, &BTreeSet::new());
    facts.types.extend(facts.unlifted_types.iter().copied());
    // ⚠ A head is written with the kinds the project proves of its function, which its body need not name.
    for method in every(&shown) {
        let at = FunctionKey::new(program, method.function.head.at);
        if let Some(signature) = cx.project.signatures.get(&at) {
            crate::gta6::script::print::kind_types(&signature.result, &mut facts.types);
            for param in &signature.params {
                crate::gta6::script::print::kind_types(&param.kind, &mut facts.types);
            }
        }
    }
    facts
}

/// What every program of `shown` agrees is written as an `async` method, by what a call of it calls; nothing where `unshown` programs showed nothing.
// ⚠ A program the project holds no proof of what reaches it may be called by any code no part
// read: nothing of it is agreed. A program that showed nothing, or not all its code, may call any
// method of what it imports: nothing of those is agreed either.
pub fn agreed(
    shown: &[Across],
    unshown: usize,
    project: &Project,
) -> BTreeMap<FunctionKey, AsyncMethod> {
    let mut out = BTreeMap::new();
    if unshown > 0 {
        tracing::warn!(
            unshown,
            "programs showed nothing of the async methods they call: none is agreed"
        );
        return out;
    }
    // What the functions that did not lift name; a program whose instructions were not read all names anything it imports.
    let mut barred: BTreeSet<u32> = BTreeSet::new();
    let mut named: BTreeSet<FunctionKey> = BTreeSet::new();
    for caller in shown.iter().filter(|caller| caller.blind) {
        match &caller.unlifted {
            Some(names) => named.extend(names.iter().copied()),
            None => {
                let Some(info) = project.programs.get(&caller.program) else {
                    return out;
                };
                barred.insert(caller.program);
                barred.extend(info.imports.iter().map(|import| import.program));
            }
        }
    }
    for home in shown {
        if project.outside.closed.binary_search(&home.program).is_err()
            || barred.contains(&home.program)
        {
            continue;
        }
        for (at, candidate) in &home.steps {
            let step = FunctionKey::new(home.program, *at);
            let begins = candidate
                .starts
                .iter()
                .map(|start| FunctionKey::new(home.program, *start));
            let keys: Vec<(FunctionKey, bool)> = std::iter::once((step, false))
                .chain(begins.map(|key| (key, true)))
                .collect();
            if keys.iter().any(|(key, _)| named.contains(key)) {
                continue;
            }
            let mut fields: BTreeSet<Vec<u32>> = candidate.params.iter().cloned().collect();
            let mut reads = candidate.reads;
            let mut every = true;
            let mut widths = candidate.widths.clone();
            for caller in shown.iter().filter(|caller| caller.program != home.program) {
                for (key, started) in &keys {
                    let Some(calls) = caller.named.get(key) else {
                        continue;
                    };
                    every &= usize::try_from(calls.named).is_ok_and(|n| n == calls.sites.len());
                    for seen in &calls.sites {
                        every &= seen.handed == *started;
                        every &= same_widths(&mut widths, &seen.widths);
                        match &seen.fields {
                            Some(copied) => {
                                fields.insert(copied.clone());
                            }
                            None => every = false,
                        }
                        reads |= seen.reads;
                    }
                }
            }
            let mut agreed = fields.into_iter();
            let (Some(params), None) = (agreed.next(), agreed.next()) else {
                continue;
            };
            // ⚠ Each parameter fills its field, and every field the step may read before it writes it is one.
            let filled = params.iter().all(|at| {
                let bytes = widths.get(at);
                (candidate.slots.iter()).any(|(offset, held)| offset == at && Some(held) == bytes)
            });
            if !every || !filled || !candidate.unset.iter().all(|at| params.contains(at)) {
                continue;
            }
            let unseen = unseen_in(shown, home.program, candidate.machine, &candidate.others);
            for (key, _) in keys {
                out.insert(
                    key,
                    AsyncMethod {
                        step,
                        params: params.clone(),
                        reads,
                        unseen,
                        kick: None,
                        constants: Vec::new(),
                        widths: widths.clone(),
                    },
                );
            }
        }
        // A step read into its kick-off: every call made in line elsewhere is the kick-off's call.
        for (at, kicked) in &home.kicks {
            let step = FunctionKey::new(home.program, *at);
            let begins = (kicked.starts.iter()).map(|start| FunctionKey::new(home.program, *start));
            let keys: Vec<(FunctionKey, bool)> = std::iter::once((step, false))
                .chain(begins.map(|key| (key, true)))
                .collect();
            if keys.iter().any(|(key, _)| named.contains(key)) {
                continue;
            }
            let (mut every, mut any, mut reads) = (true, false, false);
            for caller in shown.iter().filter(|caller| caller.program != home.program) {
                for (key, started) in &keys {
                    let Some(calls) = caller.named.get(key) else {
                        continue;
                    };
                    every &= usize::try_from(calls.named).is_ok_and(|n| n == calls.sites.len());
                    for seen in &calls.sites {
                        any = true;
                        // ⚠ A call copies each field as many bytes as the kick-off does, or the bytes past differ.
                        every &= seen.handed == *started
                            && seen.widths == kicked.widths
                            && fits_kick(seen, &kicked.order, &kicked.constants);
                        reads |= seen.reads;
                    }
                }
            }
            if !every || !any {
                continue;
            }
            let unseen = unseen_in(shown, home.program, kicked.machine, &kicked.others);
            for (key, _) in keys {
                out.insert(
                    key,
                    AsyncMethod {
                        step,
                        params: kicked.order.clone(),
                        reads,
                        unseen,
                        kick: Some(FunctionKey::new(home.program, kicked.kick)),
                        constants: kicked.constants.clone(),
                        widths: kicked.widths.clone(),
                    },
                );
            }
        }
    }
    out
}

/// Joins what one more call copies into each field to what the others copy; `false` where it copies a field another many bytes.
fn same_widths(held: &mut BTreeMap<u32, u32>, more: &BTreeMap<u32, u32>) -> bool {
    more.iter()
        .all(|(at, bytes)| *held.entry(*at).or_insert(*bytes) == *bytes)
}

/// The enumerators of every program of `shown`, each with its home, whose type no other program's text names nor any of whose methods its code names, by rising key; none where `unshown` programs showed nothing.
// ⚠ A program that showed nothing, or holds a function whose instructions were not read, may name
// anything of what it imports.
pub fn iterators_unseen(
    shown: &[Across],
    unshown: usize,
    project: &Project,
) -> Vec<(TypeKey, u32)> {
    if unshown > 0 {
        return Vec::new();
    }
    let mut barred: BTreeSet<u32> = BTreeSet::new();
    let mut named: BTreeSet<FunctionKey> = BTreeSet::new();
    for caller in shown.iter().filter(|caller| caller.blind) {
        match &caller.unlifted {
            Some(names) => named.extend(names.iter().copied()),
            None => {
                let Some(info) = project.programs.get(&caller.program) else {
                    return Vec::new();
                };
                barred.insert(caller.program);
                barred.extend(info.imports.iter().map(|import| import.program));
            }
        }
    }
    // ⚠ A head is written with the kinds the project proves of its function, which its body need not name.
    let headed = headed_types(project);
    let mut out = Vec::new();
    for home in shown.iter().filter(|home| !barred.contains(&home.program)) {
        for (key, methods) in &home.iterators {
            let keys: Vec<FunctionKey> = (methods.iter())
                .map(|at| FunctionKey::new(home.program, *at))
                .collect();
            let heads = (headed.get(key))
                .is_some_and(|programs| programs.iter().any(|at| *at != home.program));
            let unseen = !heads
                && !home.unlifted_types.contains(key)
                && !keys.iter().any(|key| named.contains(key))
                && (shown.iter())
                    .filter(|other| other.program != home.program)
                    .all(|other| {
                        !other.types.contains(key)
                            && !other.unlifted_types.contains(key)
                            && keys.iter().all(|at| !other.named.contains_key(at))
                    });
            if unseen {
                out.push((*key, home.program));
            }
        }
    }
    out.sort_unstable();
    out
}

/// Each type the project's signatures name, in a result or a parameter, with the programs whose functions they are.
pub(super) fn headed_types(project: &Project) -> BTreeMap<TypeKey, BTreeSet<u32>> {
    let mut headed: BTreeMap<TypeKey, BTreeSet<u32>> = BTreeMap::new();
    for (key, signature) in &project.signatures {
        let mut found = BTreeSet::new();
        crate::gta6::script::print::kind_types(&signature.result, &mut found);
        for param in &signature.params {
            crate::gta6::script::print::kind_types(&param.kind, &mut found);
        }
        for ty in found {
            headed.entry(ty).or_default().insert(key.program());
        }
    }
    headed
}

/// Whether no program but `home` names the type `machine` in its text, or one of the machine's methods `others`, once every call read as the call of a method is out of sight.
// ⚠ A method of the machine another program's text names would be written nowhere.
fn unseen_in(shown: &[Across], home: u32, machine: TypeKey, others: &BTreeSet<u32>) -> bool {
    let methods = others.iter().map(|at| FunctionKey::new(home, *at));
    (shown.iter())
        .filter(|other| other.program != home)
        .all(|other| {
            !other.types.contains(&machine)
                && methods.clone().all(|key| !other.named.contains_key(&key))
        })
}
