//! The object type of a parameter cell, from what every call of its function hands it: each
//! argument read off the code by what makes it, and settled only once the whole project is.

// A cell is typed only where every way a value reaches it is a call some read code makes, and
// every such call hands it an object of a script type, or null: the cell is then of the nearest
// type every one of those objects is. An argument is of a type by what makes it, never by how
// its function reads it: an object made or cast, a receiver, a field or an element the layouts
// type read through an object of a known type, a result a signature types, or a parameter
// passed on as it came, which is what that parameter's own calls hand it.
//
// A function a virtual slot holds is typed with its whole line: the functions that fill that slot
// down a line of classes. A call through the slot of any of them may run any function of the
// line, so each cell of the line is the nearest type every call through the line's slot and
// every call naming a function of it hands; the receiver is its member's type already.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{key_of, param_at, resolved, settled, Body, Found, Open, ANY, MAX_DEPTH, ROUNDS};
use crate::gta6::script::cfg;
use crate::gta6::script::ir::{
    Callee, Expr, FunctionKey, Head, Kind, Scalar, Stmt, TypeKey, Var, Width,
};
use crate::gta6::script::print::cells_of;
use crate::gta6::script::program::{Program, SlotRow};
use crate::gta6::script::project::Project;

use super::shared::{self, Shared};
use super::sites::{self, Slot};

/// The sources one argument, or one variable, is taken to be made of at most: past them it may be anything.
const MAX_SOURCES: usize = 16;
/// The fields one chain of loads goes through at most.
const MAX_CHAIN: usize = 4;
/// The cells of one argument past which a call is taken to say nothing: more than any function's parameters.
const SEVERAL: u32 = 1024;
/// The rounds a field read through a parameter typed by the round before is given; what has not settled by then stays untyped.
// Each round types only cells the one before left untyped, and none another way, so the rounds
// end; a chain of fields through parameters deeper than this is left untyped.
pub(super) const FIELD_ROUNDS: usize = 8;
/// The stems of the two casts to a type that yield the object or null; a cast of another mode names it.
const CASTS: [&str; 2] = ["try_cast<", "cast<"];
/// The intrinsic that reads an element of eight bytes whole: a reference, where the array holds references.
const ELEMENT: &str = "array_get_u64";
/// The cell of a [`Sent`] that marks a call whose arguments do not all state their cells.
const UNSAID: u32 = u32::MAX;
/// The runtime's type every class's line runs up to.
const OBJECT: TypeKey = TypeKey(0x8000_0000);
/// The slots of the runtime's object type: a class that adds no virtual method has a table of these alone, each the runtime's own method.
// ⚠ The runtime may call any of them on any object, a function of a script that fills one too.
const OBJECT_SLOTS: u32 = 4;
/// The bases followed up from a type that holds a function of a line: no line is that long, and a ring of bases must end.
const MAX_BASES: usize = 64;

/// What a call goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum To {
    /// The function the call names.
    Function(FunctionKey),
    /// A slot of the type a virtual call goes through.
    Slot(Slot),
}

/// What an argument may be made of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Source {
    /// An object the code makes of this type.
    Made(TypeKey),
    /// The caller's own parameter cell, as its caller handed it.
    Param(u32),
    /// The one cell a call of this function hands back.
    Result(FunctionKey),
    /// The one cell a call through this slot of an object of this type hands back.
    Slot(TypeKey, u32),
    /// What a cast to this type yields: an object of it, or null.
    Cast(TypeKey),
    /// An element read whole from the array the source refers to.
    Element(Box<Source>),
    /// Eight bytes loaded at `offset` from the object `of` refers to.
    Field { of: Box<Source>, offset: u32 },
}

/// What the arguments one function hands one parameter cell of another may be made of; `spoiled` where one of them may be anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sent {
    pub(super) to: To,
    /// The cell of the callee's parameters; [`UNSAID`] where a call's arguments do not all state their cells.
    pub(super) cell: u32,
    pub(super) from: BTreeSet<Source>,
    pub(super) spoiled: bool,
}

/// What one function's calls hand the functions they call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Calls {
    pub(super) sent: Vec<Sent>,
    /// The fewest cells a call of each function, or through each slot, hands it.
    pub(super) cells: Vec<(To, u32)>,
    /// The slots the function takes a delegate of.
    pub(super) delegates: Vec<Slot>,
}

/// What every call hands one parameter cell that may be typed by them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Gathered {
    /// The cell's kind before the calls typed it.
    prior: Kind,
    /// Some call hands it what may be anything.
    spoiled: bool,
    /// What each call hands it, by the function that makes the call.
    from: Vec<(FunctionKey, Source)>,
}

/// What the calls of a project hand each parameter, from the first reading of each function until [`by_calls`] types the cells it may.
// ⚠ Held in memory only: a project file keeps what was typed, never what typed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// What each function read hands the functions it calls, until the signatures settle.
    read: BTreeMap<FunctionKey, Calls>,
    /// Once they have: what every call hands each cell that may be typed by the calls.
    cells: BTreeMap<(FunctionKey, u32), Gathered>,
    /// The functions some way into which is no call read code makes.
    blind: BTreeSet<FunctionKey>,
    /// The programs whose type tables were read, until the signatures settle.
    compiled: BTreeSet<u32>,
    /// The slots code no part read calls through or takes a delegate of, each with the type it names, until the signatures settle.
    unseen: BTreeSet<Slot>,
    /// The functions some type's table holds in a slot, of the table's own program, until the signatures settle.
    tabled: BTreeSet<FunctionKey>,
    /// The functions some type's table holds in a slot, of another program than the table's, with the type and the slot, until the signatures settle.
    foreign: BTreeSet<(TypeKey, u32, FunctionKey)>,
    /// The least function of the line each function of a line of slots stands in, where every way into the line but through the programs being read is a call read code makes.
    lines: BTreeMap<FunctionKey, FunctionKey>,
    /// Each such line, by its least function.
    members: BTreeMap<FunctionKey, Line>,
    /// What each parameter cell of a function of such a line was before the calls typed it.
    priors: BTreeMap<(FunctionKey, u32), Kind>,
    settled: bool,
    /// The rounds the last typing took.
    rounds: usize,
    /// How many functions each way no call shows reaches, for [`census`].
    #[cfg(test)]
    ways: BTreeMap<&'static str, usize>,
}

impl Arguments {
    /// The rounds [`by_calls`] last took to type the cells, as many as its bound where they had not settled by then; 0 where it has not run.
    pub fn rounds(&self) -> usize {
        self.rounds
    }
}

/// The functions of one line of slots every way into which is counted, and what must be read for that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Line {
    functions: Vec<FunctionKey>,
    /// The parameter cells each of them takes.
    cells: u32,
    /// The programs every way into which must have been read: those of the functions, and the homes of the types that hold them and of every type under those.
    homes: BTreeSet<u32>,
}

/// Notes what the calls of `f`, read as it is, hand the functions they call, and the slots `delegates` says its code as first read takes a delegate of.
pub(super) fn of_function(
    project: &mut Project,
    f: &cfg::Function,
    body: &Body,
    delegates: &[Slot],
) {
    let key = FunctionKey::new(f.head.program, f.head.at);
    let mut calls = Reading::of(f, body).calls(f);
    // A delegate a pass took off as dead was still taken by the code as it is.
    calls.delegates.extend(delegates.iter().copied());
    calls.delegates.sort_unstable();
    calls.delegates.dedup();
    project.arguments.read.insert(key, calls);
}

/// Notes the functions the type table of `program` holds in its slots, its own and other programs'.
// ⚠ A table holds another program's function where a type inherits it from a type of that
// program, or is an instance of a generic type of it: the project keeps no slot of the type for
// it, so a call through the type is seen to reach it only where a base holds it there.
pub(super) fn of_program(project: &mut Project, program: &Program) {
    let arguments = &mut project.arguments;
    arguments.compiled.insert(program.program);
    for row in &program.types {
        for (slot, held) in (0u32..).zip(&row.vtable) {
            let SlotRow::Function { import, at, .. } = held else {
                continue;
            };
            let Some(of) = program.imported(*import) else {
                continue;
            };
            let held = FunctionKey::new(of, *at);
            match of == program.program {
                true => arguments.tabled.insert(held),
                false => arguments.foreign.insert((TypeKey(row.name), slot, held)),
            };
        }
    }
}

/// Notes the slots code no part read calls through or takes a delegate of, each with the type it names.
pub(super) fn unseen_through(project: &mut Project, slots: BTreeSet<Slot>) {
    project.arguments.unseen.extend(slots);
}

/// The functions a compiled table holds in a slot, until the signatures settle: its own program's and others'.
pub(super) fn tabled(project: &Project) -> impl Iterator<Item = &FunctionKey> + '_ {
    let arguments = &project.arguments;
    let foreign = arguments.foreign.iter().map(|(_, _, key)| key);
    arguments.tabled.iter().chain(foreign)
}

/// Moves what `from` read of its functions' calls into `into`; a function both read keeps what `into` has.
pub(super) fn absorb(into: &mut Project, from: &mut Project) {
    for (key, calls) in std::mem::take(&mut from.arguments.read) {
        into.arguments.read.entry(key).or_insert(calls);
    }
    let (theirs, mine) = (&mut from.arguments, &mut into.arguments);
    mine.compiled.append(&mut theirs.compiled);
    mine.unseen.append(&mut theirs.unseen);
    mine.tabled.append(&mut theirs.tabled);
    mine.foreign.append(&mut theirs.foreign);
}

/// One reading of a function for what its arguments are made of.
struct Reading<'f> {
    head: &'f Head,
    /// The parameter cells that may no longer hold what the caller handed: assigned, or at or past one whose address is taken.
    changed: BTreeSet<u32>,
    /// What each variable only its assignments write is made of, over all of them; `None` where it may be anything.
    vars: HashMap<Var, Option<BTreeSet<Source>>>,
}

impl<'f> Reading<'f> {
    fn of(f: &'f cfg::Function, body: &Body) -> Reading<'f> {
        let head = &f.head;
        let mut changed = sites::changed(f);
        if let Some(low) = body.lowest_param {
            changed.extend(low..head.params.max(low));
        }
        let one = |var: &Var| {
            head.vars
                .get(var)
                .is_none_or(|info| info.width == Width::Cell)
        };
        // ⚠ Only a variable nothing but an assignment writes: a local at or past one whose
        // address is taken, or a temporary whose address is, may be written through it.
        let sealed = |var: &Var| {
            let alone = match var {
                Var::Local(n) => body.lowest_local.is_none_or(|low| *n < low),
                Var::Value { .. } | Var::Stack { .. } => !body.addressed.contains(var),
                Var::Param(_) | Var::Global { .. } => false,
            };
            alone && one(var)
        };
        let mut sets: Vec<(Var, Option<&Expr>)> = Vec::new();
        for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
            match stmt {
                Stmt::Assign { target, value } => sets.push((*target, Some(value))),
                // A value of several cells spread over the targets is no one value of each.
                Stmt::AssignMany { targets, values } => {
                    let paired = targets.len() == values.len();
                    for (n, target) in targets.iter().enumerate() {
                        sets.push((*target, values.get(n).filter(|_| paired)));
                    }
                }
                _ => {}
            }
        }
        let mut reading = Reading {
            head,
            changed,
            vars: HashMap::new(),
        };
        for (target, _) in &sets {
            let held = sealed(target).then(BTreeSet::new);
            reading.vars.insert(*target, held);
        }
        // Each round only adds to what a variable is made of, or makes it anything: the least
        // that every assignment keeps.
        let mut moving = true;
        for _ in 0..ROUNDS {
            moving = false;
            for (target, value) in &sets {
                let Some(Some(held)) = reading.vars.get(target) else {
                    continue;
                };
                let given = value.and_then(|value| reading.sources(value, 0));
                let joined = given.and_then(|given| union(held.clone(), given));
                if joined.as_ref() != Some(held) {
                    moving = true;
                    reading.vars.insert(*target, joined);
                }
            }
            if !moving {
                break;
            }
        }
        if moving {
            // A join stopped early has not met every assignment.
            reading.vars.values_mut().for_each(|held| *held = None);
        }
        reading
    }

    /// What `e` may be made of; `None` where it may be anything, empty where it is null alone.
    fn sources(&self, e: &Expr, depth: u32) -> Option<BTreeSet<Source>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        let one = |source: Source| Some(BTreeSet::from([source]));
        match e {
            Expr::Const(c) if c.bits == 0 => Some(BTreeSet::new()),
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => self.sources(inner, d),
            Expr::Select { then, els, .. } => union(self.sources(then, d)?, self.sources(els, d)?),
            Expr::NewObject(ty) => one(Source::Made(TypeKey::of(ty)?)),
            Expr::Var(var @ Var::Param(n)) => {
                let whole = self
                    .head
                    .vars
                    .get(var)
                    .is_none_or(|info| info.width == Width::Cell);
                (whole && !self.changed.contains(n)).then(|| BTreeSet::from([Source::Param(*n)]))
            }
            Expr::Var(var) => self.vars.get(var).cloned().flatten(),
            Expr::Call {
                callee,
                returns: None | Some(1),
                args,
            } => match (key_of(self.head.program, callee), callee) {
                (Some(key), _) => one(Source::Result(key)),
                (None, Callee::Virtual { ty, slot, .. }) => {
                    one(Source::Slot(TypeKey::of_name(ty)?, *slot))
                }
                // ⚠ Either cast yields the object it is given or null, or does not return.
                (None, Callee::Intrinsic { name, .. }) => match (cast_to(name), args.as_slice()) {
                    (Some(ty), _) => one(Source::Cast(ty)),
                    (None, [array, _]) if name == ELEMENT => {
                        let mut held = BTreeSet::new();
                        for of in self.sources(array, d)? {
                            if chain(&of) >= MAX_CHAIN {
                                return None;
                            }
                            held.insert(Source::Element(Box::new(of)));
                        }
                        Some(held)
                    }
                    _ => None,
                },
                _ => None,
            },
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr,
                offset,
            } => {
                let mut fields = BTreeSet::new();
                for of in self.sources(addr, d)? {
                    if chain(&of) >= MAX_CHAIN {
                        return None;
                    }
                    fields.insert(Source::Field {
                        of: Box::new(of),
                        offset: *offset,
                    });
                }
                Some(fields)
            }
            _ => None,
        }
    }

    /// What every call of a function of a program, or through a virtual slot, in `f` hands each parameter cell, the fewest cells each such call hands, and the slots `f` takes a delegate of.
    // ⚠ The same accounting as the calls' other readings: a value of several cells lands in each
    // of them as what may be anything, and where an argument's cells are not known no argument
    // says where it lands, so the call says nothing of its callee. A call through a slot hands
    // its receiver first, in the cells of the function it runs, as a call by name does.
    fn calls(&self, f: &cfg::Function) -> Calls {
        let mut sent: BTreeMap<(To, u32), (BTreeSet<Source>, bool)> = BTreeMap::new();
        let mut cells: BTreeMap<To, u32> = BTreeMap::new();
        let mut delegates: BTreeSet<Slot> = BTreeSet::new();
        let mut visit = |e: &Expr| {
            if let Expr::VirtualFunctionRef { ty, slot, .. } = e {
                delegates.insert((TypeKey::of(ty), *slot));
            }
            let Expr::Call { callee, args, .. } = e else {
                return;
            };
            let key = match (key_of(self.head.program, callee), callee) {
                (Some(key), _) => To::Function(key),
                (None, Callee::Virtual { ty, slot, .. }) => To::Slot((TypeKey::of_name(ty), *slot)),
                _ => return,
            };
            let mut at = Some(0u32);
            for arg in args {
                let Some(cell) = at else {
                    break;
                };
                let width = cells_of(arg, self.head);
                at = width.and_then(|width| cell.checked_add(width));
                match width {
                    Some(1) if !matches!(arg, Expr::Cells(_)) => {
                        let held = sent.entry((key, cell)).or_default();
                        match self
                            .sources(arg, 0)
                            .and_then(|from| union(held.0.clone(), from))
                        {
                            Some(from) => held.0 = from,
                            None => held.1 = true,
                        }
                    }
                    Some(width) if width <= SEVERAL => {
                        for taken in cell..cell.saturating_add(width) {
                            sent.entry((key, taken)).or_default().1 = true;
                        }
                    }
                    _ => at = None,
                }
            }
            match at {
                Some(total) => {
                    let fewest = cells.entry(key).or_insert(total);
                    *fewest = (*fewest).min(total);
                }
                None => {
                    sent.entry((key, UNSAID)).or_default().1 = true;
                }
            }
        };
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                stmt.each_expr(&mut |top| top.walk(&mut visit));
            }
            if let Some(e) = block.term.expr() {
                e.walk(&mut visit);
            }
        }
        let sent = sent.into_iter().map(|((to, cell), (from, spoiled))| Sent {
            to,
            cell,
            // What may be anything says nothing more.
            from: if spoiled { BTreeSet::new() } else { from },
            spoiled,
        });
        Calls {
            sent: sent.collect(),
            cells: cells.into_iter().collect(),
            delegates: delegates.into_iter().collect(),
        }
    }
}

/// The fields and the elements a source is read through.
fn chain(source: &Source) -> usize {
    let mut at = source;
    let mut reads = 0;
    while let Source::Field { of, .. } | Source::Element(of) = at {
        reads += 1;
        at = of;
    }
    reads
}

/// The script type a cast intrinsic of this name casts to, where it is one of the two that yield the object or null.
fn cast_to(name: &str) -> Option<TypeKey> {
    let ty = CASTS.iter().find_map(|stem| name.strip_prefix(stem))?;
    TypeKey::of_name(ty.strip_suffix('>')?)
}

/// Both sets of sources, where together they are few enough to say.
fn union(mut a: BTreeSet<Source>, b: BTreeSet<Source>) -> Option<BTreeSet<Source>> {
    a.extend(b);
    (a.len() <= MAX_SOURCES).then_some(a)
}

/// Whether the signature of `key` holds a parameter of one cell at `cell` that the calls may type: of no kind, or a reference of no type.
fn open_cell(project: &Project, key: &FunctionKey, cell: u32) -> Option<Kind> {
    let held = project.signatures.get(key).filter(|held| settled(held))?;
    let param = held.params.get(param_at(held, cell)?)?;
    let open = param.cells == 1 && matches!(param.kind, Kind::Unknown | Kind::Pointer);
    open.then(|| param.kind.clone())
}

/// Once the signatures are settled: keeps, of what the calls hand, what every call hands each cell some way into whose function is no call read code makes not, and that the calls may type.
// ⚠ Every way a value arrives counts. A function a slot holds, one a reference is taken to, one
// code no part read may call (the engine's entries among them) or a function of a program that
// code may call any of; a function some caller of which was not read, or a call of which states
// no cells for its arguments: each may be handed what no call read shows, so it takes nothing.
// A function a slot holds takes what its whole line is handed, where `open_lines` keeps the line.
pub(super) fn settle(project: &mut Project, open: &BTreeMap<FunctionKey, Open>, shared: &Shared) {
    let read = std::mem::take(&mut project.arguments.read);
    project.arguments.tabled.clear();
    let compiled = std::mem::take(&mut project.arguments.compiled);
    let unseen = std::mem::take(&mut project.arguments.unseen);
    let foreign = std::mem::take(&mut project.arguments.foreign);
    // The functions some way into which no call shows, whatever slot holds them: a function a
    // table holds that no line keeps among them, by `Shared`.
    let mut shut: BTreeSet<FunctionKey> = shared.opaque().clone();
    // ⚠ A program read from a listing states no type table: any function of it may fill a slot,
    // and a call through the slot hands it what no call that names it shows.
    let untabled = project
        .signatures
        .keys()
        .filter(|key| !compiled.contains(&key.program()));
    shut.extend(untabled);
    for waits in open.values() {
        let unsaid = waits.narrow.iter().filter(|(_, cell, _)| *cell == u32::MAX);
        shut.extend(unsaid.map(|(to, _, _)| *to));
    }
    for (caller, callees) in &project.calls {
        if !read.contains_key(caller) {
            shut.extend(callees.iter().copied());
        }
    }
    for calls in read.values() {
        for sent in calls.sent.iter().filter(|sent| sent.cell == UNSAID) {
            if let To::Function(to) = sent.to {
                shut.insert(to);
            }
        }
    }
    let mut blind = shared.blind().clone();
    blind.extend(shut.iter().copied());
    let children = shared::children(project);
    // What each slot a call goes through, or a delegate is taken of, may run, worked out once.
    let mut resolved: BTreeMap<Slot, Option<Vec<FunctionKey>>> = BTreeMap::new();
    for calls in read.values() {
        let called =
            (calls.sent.iter().map(|sent| sent.to)).chain(calls.cells.iter().map(|(to, _)| *to));
        let slots = called.filter_map(|to| match to {
            To::Slot(slot) => Some(slot),
            To::Function(_) => None,
        });
        for slot in slots.chain(calls.delegates.iter().copied()) {
            resolved
                .entry(slot)
                .or_insert_with(|| reached(project, shared, &children, slot));
        }
    }
    for slot in &unseen {
        resolved
            .entry(*slot)
            .or_insert_with(|| reached(project, shared, &children, *slot));
    }
    let calls = Ways {
        read: &read,
        resolved: &resolved,
        shut: &shut,
        foreign: &foreign,
        unseen: &unseen,
    };
    let Kept {
        lines,
        members,
        why: _why,
    } = open_lines(project, shared, &children, &calls);
    // What each cell of a function of a kept line was: a cell is open where every function of its line leaves it so.
    let mut priors: BTreeMap<(FunctionKey, u32), Kind> = BTreeMap::new();
    for line in members.values() {
        for function in &line.functions {
            for cell in 1..line.cells.min(SEVERAL) {
                if let Some(prior) = open_cell(project, function, cell) {
                    priors.insert((*function, cell), prior);
                }
            }
        }
    }
    #[cfg(test)]
    let ways = {
        let mut ways = ways(project, open, &read, &blind);
        ways.extend(_why);
        ways
    };
    let facts: &Project = project;
    // The cell of a kept line, by its least function, where every function of the line leaves it open; never the receiver.
    let line_cell = |root: &FunctionKey, cell: u32| -> Option<Kind> {
        let line = members.get(root)?;
        let open = cell > 0 && cell < line.cells;
        let all = (line.functions.iter()).all(|function| priors.contains_key(&(*function, cell)));
        (open && all).then(|| priors.get(&(*root, cell)).cloned())?
    };
    let mut cells: BTreeMap<(FunctionKey, u32), Gathered> = BTreeMap::new();
    let gather =
        |cells: &mut BTreeMap<(FunctionKey, u32), Gathered>, to: FunctionKey, cell: u32| {
            let prior = match members.contains_key(&to) {
                true => line_cell(&to, cell),
                false if blind.contains(&to) => None,
                false => open_cell(facts, &to, cell),
            };
            let Some(prior) = prior else {
                return false;
            };
            cells.entry((to, cell)).or_insert_with(|| Gathered {
                prior,
                ..Gathered::default()
            });
            true
        };
    // What a call goes to, by what its cells are gathered under: a function, or the least function of each kept line it may run.
    let targets = |to: To| -> Vec<FunctionKey> {
        match to {
            To::Function(key) => vec![lines.get(&key).copied().unwrap_or(key)],
            To::Slot(slot) => {
                let reached = resolved.get(&slot).cloned().flatten().unwrap_or_default();
                reached
                    .into_iter()
                    .filter(|root| members.contains_key(root))
                    .collect()
            }
        }
    };
    for (caller, calls) in read {
        for sent in calls.sent {
            for to in targets(sent.to) {
                if !gather(&mut cells, to, sent.cell) {
                    continue;
                }
                let Some(held) = cells.get_mut(&(to, sent.cell)) else {
                    continue;
                };
                held.spoiled |= sent.spoiled;
                held.from
                    .extend(sent.from.iter().cloned().map(|source| (caller, source)));
            }
        }
        // ⚠ The cells a call does not hand hold what the caller's own frame holds there.
        for (to, given) in calls.cells {
            for to in targets(to) {
                let all = match members.get(&to) {
                    Some(line) => Some(line.cells),
                    None => facts.signatures.get(&to).and_then(|held| {
                        (held.params.iter())
                            .try_fold(0u32, |sum, param| sum.checked_add(param.cells))
                    }),
                };
                for cell in given..all.unwrap_or(given).min(SEVERAL) {
                    if gather(&mut cells, to, cell) {
                        if let Some(held) = cells.get_mut(&(to, cell)) {
                            held.spoiled = true;
                        }
                    }
                }
            }
        }
    }
    for held in cells.values_mut() {
        if held.spoiled {
            held.from.clear();
        }
    }
    project.arguments = Arguments {
        read: BTreeMap::new(),
        cells,
        blind,
        compiled: BTreeSet::new(),
        unseen: BTreeSet::new(),
        tabled: BTreeSet::new(),
        foreign: BTreeSet::new(),
        lines,
        members,
        priors,
        settled: true,
        rounds: 0,
        #[cfg(test)]
        ways,
    };
}

/// What `open_lines` reads off the calls the code makes, besides the project.
struct Ways<'a> {
    read: &'a BTreeMap<FunctionKey, Calls>,
    resolved: &'a BTreeMap<Slot, Option<Vec<FunctionKey>>>,
    /// The functions some way into which no call shows, whatever slot holds them.
    shut: &'a BTreeSet<FunctionKey>,
    foreign: &'a BTreeSet<(TypeKey, u32, FunctionKey)>,
    /// The slots code no part read calls through, by the type it names.
    unseen: &'a BTreeSet<Slot>,
}

/// The least functions of the lines a call through `slot` may run a function of; `None` where that is not known.
// ⚠ A call through a class runs what the object's type holds in the slot: what the class or a
// base holds, or an override of it, all of one line, or where neither holds one, what a type
// under the class holds. A call through an interface runs what a type that lists it holds from
// the slot its base list states, which the interface's implemented slots name. A call through a
// type of the runtime runs a script's function only in a slot of the runtime's object type, in
// one of a builtin class a line runs up through, or in one an interface's slot names: no line
// `open_lines` keeps holds a function in any of those.
fn reached(
    project: &Project,
    shared: &Shared,
    children: &BTreeMap<TypeKey, Vec<TypeKey>>,
    (ty, slot): Slot,
) -> Option<Vec<FunctionKey>> {
    let ty = ty?;
    if ty.builtin().is_some() {
        return Some(Vec::new());
    }
    let facts = project.types.get(&ty)?;
    let held = project.slot(ty, slot);
    let implemented = (project.implemented.get(&ty)).and_then(|slots| slots.get(&slot));
    let under = match held {
        Some(_) => Vec::new(),
        None => shared::below(project, children, ty, slot),
    };
    let targets: Vec<FunctionKey> = (held.into_iter())
        .chain(implemented.into_iter().flatten().copied())
        .chain(under)
        .collect();
    // ⚠ A class no base of which, up to the runtime, holds the slot runs what a type under it
    // holds there or nothing. One with a base the project does not hold may inherit it from what
    // no table here says.
    if targets.is_empty() && facts.base.is_some() && !stated_up(project, ty) {
        return None;
    }
    let roots = shared.roots();
    let mut found: Vec<FunctionKey> = (targets.iter())
        .map(|target| roots.get(target).copied())
        .collect::<Option<_>>()?;
    found.sort_unstable();
    found.dedup();
    Some(found)
}

/// Whether the project holds every base of `ty` up to a type of the runtime.
fn stated_up(project: &Project, ty: TypeKey) -> bool {
    let mut at = ty;
    for _ in 0..MAX_BASES {
        if at.builtin().is_some() {
            return true;
        }
        match project.types.get(&at).map(|facts| facts.base) {
            Some(Some(base)) => at = base,
            Some(None) | None => return false,
        }
    }
    false
}

/// Whether `ty` is a script class whose bases are script classes up to the runtime's object type, which derives from nothing and implements nothing.
fn rooted(project: &Project, ty: TypeKey) -> bool {
    let mut at = ty;
    for _ in 0..MAX_BASES {
        let Some(facts) = project.types.get(&at).filter(|_| at.builtin().is_none()) else {
            return false;
        };
        match facts.base {
            _ if facts.is_value() => return false,
            Some(OBJECT) => return true,
            Some(base) => at = base,
            None => return false,
        }
    }
    false
}

/// The lines of slots every way into which is a call read code makes, or what a program being read does, by each function of them: the least function of its line; and each such line.
// ⚠ Each way into a function a slot holds, and how it is closed:
// - a call that names a function of the line, or goes through a slot that may run one, in code
//   read: each hands its arguments to the whole line, whichever function it runs;
// - a reference taken to a function of the line, or a delegate of a slot that may run one: the
//   line is left untyped, as is one a call whose cells are not said may run, or a function of
//   which a caller whose calls were not read calls;
// - code no part read, which may call what it names and through any slot it names: a line of a
//   function so named, or one a call through that slot of the type it names may run, is left
//   untyped, and where it names no type, every line with a function in a slot of that number;
// - a call through a slot no table resolves: every line with a function in a slot of its number
//   is left untyped;
// - the runtime, which knows no script type and calls a script's function through a slot only
//   through a type of its own: its object type's slots, any slot of a builtin class a line runs
//   up through, or a slot of its own interfaces. A line is kept only where every type that holds
//   a function of it is a script class whose bases are script classes up to the object type,
//   each in a slot past that type's, and no function of it fills a slot of an interface that is
//   the runtime's or one the project does not hold. A script's interface is called through by
//   script code alone, which `reached` resolves by the slots it implements;
// - a program read from a listing, which states no type table: none of its functions is typed;
// - a table that holds a function of the line where the project keeps no slot of the type for it
//   (an instance, in another program, of a generic type): the line is left untyped;
// - a program no part read, whose types may derive from those that hold the line's functions: the
//   line takes types only where every program its functions, those types and every type under
//   them are of was read whole, which `Round` asks of `Outside::closed`.
fn open_lines(
    project: &Project,
    shared: &Shared,
    children: &BTreeMap<TypeKey, Vec<TypeKey>>,
    ways: &Ways<'_>,
) -> Kept {
    let roots = shared.roots();
    // Why each line is left untyped, the first reason, and why each slot is not resolved: for a census.
    let mut why: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut tell = |what: &'static str| *why.entry(what).or_default() += 1;
    let mut holders: BTreeMap<FunctionKey, Vec<(TypeKey, u32)>> = BTreeMap::new();
    for (ty, facts) in &project.types {
        for (slot, function) in &facts.slots {
            holders.entry(*function).or_default().push((*ty, *slot));
        }
    }
    // ⚠ The runtime calls through its own interfaces only: one that is a script type is called
    // through by script code alone, which `reached` resolves by the slots it implements.
    let runtimes = (project.implemented.iter()).filter(|(interface, _)| {
        interface.builtin().is_some() || !project.types.contains_key(*interface)
    });
    let implementing: BTreeSet<FunctionKey> = runtimes
        .flat_map(|(_, slots)| slots.values().flatten())
        .copied()
        .collect();
    let mut lost: BTreeSet<FunctionKey> = BTreeSet::new();
    // ⚠ A slot number code no part read calls through is taken to be called through every type,
    // but where the type it names is known too: then it reaches what that slot of that type may run.
    let explained: BTreeSet<u32> = ways.unseen.iter().map(|(_, slot)| *slot).collect();
    let mut unresolved: BTreeSet<u32> = (project.unseen_slots.iter())
        .filter(|slot| **slot == ANY || !explained.contains(slot))
        .copied()
        .collect();
    for (ty, slot, function) in ways.foreign {
        if project.slot(*ty, *slot) != Some(*function) {
            lost.extend(roots.get(function));
        }
    }
    for calls in ways.read.values() {
        let unsaid = (calls.sent.iter()).filter(|sent| sent.cell == UNSAID);
        let unsaid = unsaid.filter_map(|sent| match sent.to {
            To::Slot(slot) => Some(slot),
            To::Function(_) => None,
        });
        for slot in unsaid.chain(calls.delegates.iter().copied()) {
            match ways.resolved.get(&slot) {
                Some(Some(reached)) => lost.extend(reached.iter().copied()),
                _ => {
                    unresolved.insert(slot.1);
                }
            }
        }
    }
    for slot in ways.unseen {
        match ways.resolved.get(slot) {
            Some(Some(reached)) => lost.extend(reached.iter().copied()),
            _ => {
                unresolved.insert(slot.1);
            }
        }
    }
    for (slot, reached) in ways.resolved {
        if reached.is_none() {
            unresolved.insert(slot.1);
            tell(match slot.0 {
                None => "slots unresolved: through no key",
                Some(ty) if !project.types.contains_key(&ty) => {
                    "slots unresolved: through a type the project lacks"
                }
                Some(_) => "slots unresolved: through a class whose objects run nothing held",
            });
        }
    }
    let every = unresolved.contains(&ANY);
    let mut by_root: BTreeMap<FunctionKey, Vec<FunctionKey>> = BTreeMap::new();
    for (member, root) in roots {
        by_root.entry(*root).or_default().push(*member);
    }
    // The homes of every type under each type, worked out once a type.
    let mut homes_under: BTreeMap<TypeKey, BTreeSet<u32>> = BTreeMap::new();
    let mut lines = BTreeMap::new();
    let mut kept = BTreeMap::new();
    for (root, functions) in by_root {
        if every || lost.contains(&root) {
            tell(match every {
                true => "lines: code no part read may call through any slot",
                false => "lines: a delegate, a call of unsaid cells or a foreign table reaches",
            });
            continue;
        }
        let mut line = Line {
            functions,
            ..Line::default()
        };
        let mut cells: Option<u32> = None;
        let mut whole = true;
        for function in &line.functions {
            let held = project
                .signatures
                .get(function)
                .filter(|held| settled(held));
            let own = held.and_then(|held| {
                (held.params.iter()).try_fold(0u32, |sum, param| sum.checked_add(param.cells))
            });
            let alike = cells.is_none_or(|cells| Some(cells) == own);
            let holds = holders.get(function).map(Vec::as_slice).unwrap_or_default();
            let shut = ways.shut.contains(function) || implementing.contains(function);
            if own.is_none() || !alike || holds.is_empty() || shut {
                tell(if own.is_none() || !alike {
                    "lines: cells unsettled or unlike"
                } else if holds.is_empty() {
                    "lines: a function no class table holds"
                } else if implementing.contains(function) {
                    "lines: a function fills a slot of an interface of the runtime"
                } else {
                    "lines: a function referred to, or named by code not read"
                });
                whole = false;
                break;
            }
            cells = own;
            line.homes.insert(function.program());
            for (ty, slot) in holds {
                let runtime = *slot < OBJECT_SLOTS || unresolved.contains(slot);
                if runtime || !rooted(project, *ty) {
                    tell(if *slot < OBJECT_SLOTS {
                        "lines: a slot of the runtime's object type"
                    } else if unresolved.contains(slot) {
                        "lines: a slot of a number some call or code not read leaves unresolved"
                    } else {
                        "lines: a class not under the runtime's object type alone"
                    });
                    whole = false;
                    break;
                }
                let homes = homes_under
                    .entry(*ty)
                    .or_insert_with(|| under(project, children, *ty));
                line.homes.extend(homes.iter().copied());
            }
            if !whole {
                break;
            }
        }
        let Some(cells) = cells.filter(|_| whole) else {
            continue;
        };
        line.cells = cells;
        for function in &line.functions {
            lines.insert(*function, root);
        }
        kept.insert(root, line);
    }
    Kept {
        lines,
        members: kept,
        why,
    }
}

/// The lines `open_lines` keeps, and why it leaves each other untyped.
struct Kept {
    lines: BTreeMap<FunctionKey, FunctionKey>,
    members: BTreeMap<FunctionKey, Line>,
    /// For a census.
    why: BTreeMap<&'static str, usize>,
}

/// The homes of `ty` and of every type under it.
// Each type is visited once, so a ring of bases ends.
fn under(
    project: &Project,
    children: &BTreeMap<TypeKey, Vec<TypeKey>>,
    ty: TypeKey,
) -> BTreeSet<u32> {
    let mut homes = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![ty];
    while let Some(at) = pending.pop() {
        if !seen.insert(at) {
            continue;
        }
        homes.extend(project.types.get(&at).map(|facts| facts.home));
        pending.extend(children.get(&at).into_iter().flatten().copied());
    }
    homes
}

/// How many functions with parameters each way no call shows reaches.
#[cfg(test)]
fn ways(
    project: &Project,
    open: &BTreeMap<FunctionKey, Open>,
    read: &BTreeMap<FunctionKey, Calls>,
    blind: &BTreeSet<FunctionKey>,
) -> BTreeMap<&'static str, usize> {
    use super::ANY;
    let with = |key: &FunctionKey| {
        project
            .signatures
            .get(key)
            .is_some_and(|held| !held.params.is_empty())
    };
    let mut slots: BTreeSet<FunctionKey> = BTreeSet::new();
    for facts in project.types.values() {
        slots.extend(facts.slots.values().copied());
    }
    for by in project.implemented.values() {
        slots.extend(by.values().flatten().copied());
    }
    let taken: BTreeSet<FunctionKey> = open
        .values()
        .flat_map(|waits| waits.taken.iter().copied())
        .collect();
    let anywhere: BTreeSet<u32> = (project.unseen.iter())
        .filter(|key| key.at() == ANY)
        .map(|key| key.program())
        .collect();
    let named: BTreeSet<FunctionKey> = project
        .unseen
        .iter()
        .filter(|key| key.at() != ANY)
        .copied()
        .collect();
    let unread: BTreeSet<FunctionKey> = (project.calls.iter())
        .filter(|(caller, _)| !read.contains_key(caller))
        .flat_map(|(_, callees)| callees.iter().copied())
        .collect();
    let mut ways = BTreeMap::new();
    let all = project.signatures.keys().filter(|key| with(key));
    ways.insert("functions with parameters", all.clone().count());
    ways.insert(
        "of them blind",
        all.clone().filter(|key| blind.contains(key)).count(),
    );
    ways.insert(
        "in a slot",
        all.clone().filter(|key| slots.contains(key)).count(),
    );
    ways.insert(
        "taken",
        all.clone().filter(|key| taken.contains(key)).count(),
    );
    ways.insert(
        "of a program code not read may call any of",
        all.clone()
            .filter(|key| anywhere.contains(&key.program()))
            .count(),
    );
    ways.insert(
        "named by code not read",
        all.clone().filter(|key| named.contains(key)).count(),
    );
    ways.insert(
        "called by a function not read",
        all.filter(|key| unread.contains(key)).count(),
    );
    ways.insert("programs code not read may call any of", anywhere.len());
    ways
}

/// What a source is, for the cell it is handed to.
enum Value {
    Known(Kind),
    /// What a parameter cell the calls may type is handed.
    Cell((FunctionKey, u32)),
    /// What may be anything.
    Vague,
}

/// The script types a project holds of objects not held in place, which a cell may be typed as.
fn object(project: &Project, ty: TypeKey) -> bool {
    let facts = project.types.get(&ty).filter(|_| ty.builtin().is_none());
    facts.is_some_and(|facts| !facts.is_value())
}

/// The script object type `kind` refers to, where it is one.
fn object_kind(project: &Project, kind: &Kind) -> Option<TypeKey> {
    match kind {
        Kind::Object(name) => TypeKey::of_name(name).filter(|ty| object(project, *ty)),
        _ => None,
    }
}

/// `kind` where it is an object of a script type, or an array of such.
fn referred(project: &Project, kind: &Kind) -> Option<Kind> {
    let held = match kind {
        Kind::Array(held) => held,
        kind => kind,
    };
    object_kind(project, held).map(|_| kind.clone())
}

/// One typing of the cells, with `typed` what the round before typed, which a field is read through.
struct Round<'a> {
    project: &'a Project,
    arguments: &'a Arguments,
    typed: &'a BTreeMap<(FunctionKey, u32), TypeKey>,
    /// Whether a field the layouts type says what it holds: not before the fields are settled for the last time.
    fields: bool,
    /// The kept lines, by their least function, every program of which was read whole.
    live: &'a BTreeSet<FunctionKey>,
}

/// The kept lines of `arguments`, by their least function, every program of which `project` says was read whole.
fn live(project: &Project, arguments: &Arguments) -> BTreeSet<FunctionKey> {
    let closed = |program: &u32| project.outside.closed.binary_search(program).is_ok();
    let members = arguments.members.iter();
    let whole = members.filter(|(_, line)| line.homes.iter().all(closed));
    whole.map(|(root, _)| *root).collect()
}

impl Round<'_> {
    /// The cell whose calls say what `cell` of `key` is handed, where the calls may type it: its own, or its line's under the line's least function.
    fn at(&self, key: &FunctionKey, cell: u32) -> Option<(FunctionKey, u32)> {
        if let Some(root) = self.arguments.lines.get(key) {
            let open =
                self.live.contains(root) && self.arguments.cells.contains_key(&(*root, cell));
            return open.then_some((*root, cell));
        }
        let open =
            !self.arguments.blind.contains(key) && open_cell(self.project, key, cell).is_some();
        open.then_some((*key, cell))
    }

    /// Whether the gathered cell `cell` is one a round types: not one of a line some program of which was not read whole.
    fn counts(&self, cell: &(FunctionKey, u32)) -> bool {
        !self.arguments.members.contains_key(&cell.0) || self.live.contains(&cell.0)
    }

    /// The type of the receiver `cell` of `key` is, where it is one: the first cell of an instance member of a script object type.
    // ⚠ A member is called on its owner's objects alone, through a slot or by name, and a `Param`
    // source is only ever a parameter its function leaves as it came.
    fn receiver(&self, key: &FunctionKey, cell: u32) -> Option<TypeKey> {
        let member = self
            .project
            .members
            .get(key)
            .filter(|member| !member.is_static)?;
        let params = self
            .project
            .signatures
            .get(key)
            .map(|held| held.params.len());
        let owner = Some(member.owner).filter(|owner| object(self.project, *owner))?;
        (cell == 0 && params.is_some_and(|n| n > 0)).then_some(owner)
    }

    /// What the parameter `cell` of `key` is by what else than the calls types it, where that is an object of a script type or an array of such: its receiver's type, or its signature's kind.
    fn stated(&self, key: &FunctionKey, cell: u32) -> Option<Kind> {
        if let Some(owner) = self.receiver(key, cell) {
            return Some(Kind::Object(owner.to_string()));
        }
        let held = self.project.signatures.get(key)?;
        let param = held.params.get(param_at(held, cell)?)?;
        (param.cells == 1).then(|| referred(self.project, &param.kind))?
    }

    /// What the objects `source`, handed by a call `caller` makes, are, where one script type is all of them: an object of it, or an array of such.
    fn kind_of(&self, caller: &FunctionKey, source: &Source) -> Option<Kind> {
        let project = self.project;
        let object = |ty: TypeKey| object(project, ty).then(|| Kind::Object(ty.to_string()));
        match source {
            Source::Made(ty) | Source::Cast(ty) => object(*ty),
            Source::Param(n) => match (self.receiver(caller, *n), self.at(caller, *n)) {
                (Some(owner), _) => object(owner),
                (None, Some(cell)) => object(*self.typed.get(&cell)?),
                (None, None) => self.stated(caller, *n),
            },
            Source::Result(key) => {
                let held = project.signatures.get(key);
                let held = held.filter(|held| settled(held) && held.returns == 1)?;
                referred(project, &held.result)
            }
            Source::Slot(ty, slot) => referred(project, project.slot_result(*ty, *slot)?),
            Source::Field { .. } | Source::Element(_) if !self.fields => None,
            Source::Field { of, offset } => {
                let ty = object_kind(project, &self.kind_of(caller, of)?)?;
                let field = project.field(ty, *offset)?;
                (field.bytes == 8).then(|| referred(project, &field.kind))?
            }
            Source::Element(of) => match self.kind_of(caller, of)? {
                Kind::Array(held) => referred(project, &held),
                _ => None,
            },
        }
    }

    fn value(&self, caller: &FunctionKey, source: &Source) -> Value {
        if let Source::Param(n) = source {
            if let (None, Some(cell)) = (self.receiver(caller, *n), self.at(caller, *n)) {
                return Value::Cell(cell);
            }
        }
        match self
            .kind_of(caller, source)
            .filter(|kind| matches!(kind, Kind::Object(_)))
        {
            Some(kind) => Value::Known(kind),
            None => Value::Vague,
        }
    }

    /// The type of each cell every call hands an object of a script type, or null; `None` where the calls along a chain of parameters passed on did not settle.
    fn run(&self) -> Option<BTreeMap<(FunctionKey, u32), TypeKey>> {
        let mut found: BTreeMap<(FunctionKey, u32), Found> = BTreeMap::new();
        let mut vague: BTreeSet<(FunctionKey, u32)> = BTreeSet::new();
        // The cells each cell is passed on to as it came.
        let mut onward: BTreeMap<(FunctionKey, u32), Vec<(FunctionKey, u32)>> = BTreeMap::new();
        let mut edges = 0usize;
        for (cell, held) in self
            .arguments
            .cells
            .iter()
            .filter(|(cell, _)| self.counts(cell))
        {
            let mine = found.entry(*cell).or_default();
            if held.spoiled {
                vague.insert(*cell);
            }
            for (caller, source) in &held.from {
                match self.value(caller, source) {
                    Value::Known(kind) => {
                        mine.join(&Found::of(kind));
                    }
                    Value::Cell(from) => {
                        onward.entry(from).or_default().push(*cell);
                        edges += 1;
                    }
                    Value::Vague => {
                        vague.insert(*cell);
                    }
                }
            }
        }
        // A cell passed on carries what it is handed, and that it may be anything, to the cell
        // it lands in, until nothing changes. A cell no call reaches is handed nothing.
        let bound = ROUNDS.saturating_mul(edges.saturating_add(found.len()));
        let mut queue: Vec<(FunctionKey, u32)> = onward.keys().copied().collect();
        let mut steps = 0usize;
        while let Some(from) = queue.pop() {
            steps += 1;
            if steps > bound {
                return None;
            }
            let theirs = found.get(&from).cloned().unwrap_or_default();
            let spoiled = vague.contains(&from);
            for to in onward.get(&from).into_iter().flatten() {
                let mut changed = found.entry(*to).or_default().join(&theirs);
                changed |= spoiled && vague.insert(*to);
                if changed {
                    queue.push(*to);
                }
            }
        }
        let mut typed = BTreeMap::new();
        for (cell, held) in found {
            if held.dead || vague.contains(&cell) {
                continue;
            }
            let kind = resolved(self.project, &held);
            if let Some(ty) = kind.and_then(|kind| object_kind(self.project, &kind)) {
                typed.insert(cell, ty);
            }
        }
        Some(typed)
    }
}

/// Types each parameter cell some read code's calls are every way into as the nearest script object type every argument they hand it is; again with what the project now holds where it has typed them before.
// Rounds: a field read through a parameter is of a type only once that parameter is, so each
// round reads fields through what the round before typed, until a round types no more. Each
// round's types rest on true ones, so a bound reached leaves cells untyped, never typed wrong.
pub fn by_calls(project: &mut Project) {
    typed_by_calls(project, true);
}

/// [`by_calls`] with no field read as what the layouts type it: what a read of the code with the project may rest on before the fields are settled again.
// ⚠ A cell so typed rests on no field, so the fields settled again type it the same, and what
// was read through it then stands.
pub fn by_calls_before_fields(project: &mut Project) {
    typed_by_calls(project, false);
}

fn typed_by_calls(project: &mut Project, fields: bool) {
    if !project.arguments.settled {
        return;
    }
    let arguments = std::mem::take(&mut project.arguments);
    for (key, cells) in std::mem::take(&mut project.handed) {
        for cell in cells {
            let prior = match arguments.lines.contains_key(&key) {
                true => arguments.priors.get(&(key, cell)),
                false => arguments.cells.get(&(key, cell)).map(|held| &held.prior),
            };
            let Some(prior) = prior else {
                continue;
            };
            let signature = project.signatures.get_mut(&key);
            let param = signature.and_then(|held| {
                let n = param_at(held, cell)?;
                held.params.get_mut(n)
            });
            if let Some(param) = param {
                param.kind = prior.clone();
            }
        }
    }
    let live = live(project, &arguments);
    let mut typed: BTreeMap<(FunctionKey, u32), TypeKey> = BTreeMap::new();
    let mut rounds = 0;
    for _ in 0..FIELD_ROUNDS {
        rounds += 1;
        let round = Round {
            project,
            arguments: &arguments,
            typed: &typed,
            fields,
            live: &live,
        };
        let Some(next) = round.run() else {
            break;
        };
        if next == typed {
            break;
        }
        typed = next;
    }
    for ((key, cell), ty) in typed {
        // A cell of a line is typed alike in every function of it.
        let functions = match arguments.members.get(&key) {
            Some(line) => line.functions.as_slice(),
            None => std::slice::from_ref(&key),
        };
        for function in functions {
            let signature = project.signatures.get_mut(function);
            let param = signature.and_then(|held| {
                let n = param_at(held, cell)?;
                held.params.get_mut(n)
            });
            if let Some(param) = param {
                param.kind = Kind::Object(ty.to_string());
                project.handed.entry(*function).or_default().insert(cell);
            }
        }
    }
    project.arguments = Arguments {
        rounds,
        ..arguments
    };
}

#[cfg(test)]
#[path = "signatures_arguments_tests.rs"]
mod tests;

/// Why each cell the calls may type is typed or not, counted: for reading a run over a corpus.
#[cfg(test)]
pub(crate) fn census(project: &Project) -> BTreeMap<String, u64> {
    let arguments = &project.arguments;
    let typed: BTreeMap<(FunctionKey, u32), TypeKey> = BTreeMap::new();
    let live = live(project, arguments);
    let round = Round {
        project,
        arguments,
        typed: &typed,
        fields: true,
        live: &live,
    };
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    counts.insert("lines kept".to_owned(), arguments.members.len() as u64);
    counts.insert(
        "lines kept, every program read whole".to_owned(),
        live.len() as u64,
    );
    let functions = (arguments.members.iter()).filter(|(root, _)| live.contains(*root));
    let functions = functions.map(|(_, line)| line.functions.len() as u64).sum();
    counts.insert(
        "functions of the lines kept, every program read whole".to_owned(),
        functions,
    );
    let typed_slots = (arguments.lines.keys()).filter(|key| project.handed.contains_key(*key));
    counts.insert(
        "functions of a line with a cell typed".to_owned(),
        typed_slots.count() as u64,
    );
    for (way, n) in &arguments.ways {
        counts.insert(format!("ways: {way}"), *n as u64);
    }
    let mut line_cells = 0u64;
    for (root, line) in &arguments.members {
        if live.contains(root) {
            line_cells += u64::from(line.cells.saturating_sub(1));
        }
    }
    counts.insert(
        "line cells past the receiver, every program read whole".to_owned(),
        line_cells,
    );
    let mut count = |what: String| *counts.entry(what).or_default() += 1;
    for ((key, cell), held) in &arguments.cells {
        // A cell of a line is told apart from a function's.
        let line = if arguments.members.contains_key(key) {
            "line "
        } else {
            ""
        };
        let mut count = |what: String| count(format!("{line}{what}"));
        let done = project
            .handed
            .get(key)
            .is_some_and(|cells| cells.contains(cell));
        if done {
            count("cells typed".to_owned());
            continue;
        }
        if held.spoiled {
            count("cells spoiled".to_owned());
            continue;
        }
        let mut why = BTreeSet::new();
        for (caller, source) in &held.from {
            let kind = match source {
                Source::Made(_) => "made",
                Source::Param(_) => "param",
                Source::Result(_) => "result",
                Source::Slot(..) => "slot",
                Source::Field { .. } => "field",
                Source::Cast(_) => "cast",
                Source::Element(_) => "element",
            };
            match round.value(caller, source) {
                Value::Vague => {
                    why.insert(format!("vague {kind}"));
                }
                Value::Cell(_) => {
                    why.insert("passed on".to_owned());
                }
                Value::Known(_) => {
                    why.insert(format!("known {kind}"));
                }
            }
        }
        let vague: Vec<&String> = why.iter().filter(|w| w.starts_with("vague")).collect();
        match vague.as_slice() {
            [] if why.is_empty() => count("cells handed only null or nothing".to_owned()),
            [] => count(format!("cells untyped, all known or passed on: {why:?}")),
            [one] => count(format!("cells untyped by one {one}")),
            _ => count("cells untyped by several vague".to_owned()),
        }
    }
    counts
}
