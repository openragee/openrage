//! The first pass over an install: each program read to a part of the project, the parts merged
//! in one order whatever order they came in, and the project kept in one file beside the output.
//!
//! A part is what one program states and what its code shows, so programs are read independently
//! of each other and a thread holds only the one it reads.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use super::{
    layouts, outside, reach, signatures, types, FieldFacts, ImportInfo, ProgramInfo, Project,
    ProjectError,
};
use crate::ir::{
    Callee, Expr, FunctionKey, Kind, Scalar, Stmt, StoreKind, TypeKey, Var, FUNCTION_OFFSET,
};
use crate::listing::Listing;
use crate::opcode::Op;
use crate::program::{FunctionRow, Program};
use crate::{cfg, decode, lift, par, passes, Context, Names, Options, Pass, Stats};

/// The version a project file states; a file of another version is refused.
const VERSION: u32 = 1;

/// The threads files are read on at most: each holds one file whole, and a listing reaches 200 MB.
const WORKERS: usize = 8;

/// The `byte_offset`s under one access of a global that are added into its offset.
const NESTED: usize = 8;
/// The kinds one cell is noted with at most.
// More than three are stated only of a cell accessed at two widths, which is no cell whatever its kinds.
const KINDS: usize = 8;
/// The types the objects of one cell are called as, past which the cell holds a reference and no more is said.
const RECEIVERS: usize = 32;

#[derive(Serialize)]
struct Written<'a> {
    version: u32,
    project: &'a Project,
}

#[derive(Deserialize)]
struct Read {
    version: u32,
    project: Project,
}

/// What a project file of any version states.
#[derive(Deserialize)]
struct Stated {
    version: u32,
}

/// The part of a project one lifted listing gives.
// The text is held whole, since its declarations end it, and one function of it at a time.
pub fn of_listing(text: &str) -> Result<Project, ProjectError> {
    let listing = Listing::open(text)?;
    let imports = listing.imports.iter().map(|import| ImportInfo {
        program: import.program,
        first: import.types.start,
        end: import.types.end,
    });
    let info = ProgramInfo {
        program: listing.program,
        imports: imports.collect(),
        ..ProgramInfo::default()
    };
    let mut project = Project::default();
    project.programs.insert(info.program, info);

    let names = Names::default();
    let cx = Context::baseline(&names);
    let mut stats = Stats::default();
    let imported: Vec<u32> = listing
        .imports
        .iter()
        .map(|import| import.program)
        .collect();
    outside::listed(&mut project, &imported);
    for read in listing.functions() {
        let read = read?;
        // The engine runs these by the header's word, with what it will.
        if matches!(read.head.name.as_str(), "main" | "initialize") {
            let engine = BTreeSet::from([FunctionKey::new(read.head.program, read.head.at)]);
            signatures::unseen(&mut project, listing.program, &[], Some(engine));
        }
        // A function the listing holds no body for shows nothing, and an empty body would be read as one that does nothing.
        // ⚠ Its code still runs and calls what it calls: nothing says which.
        if read.head.incomplete.is_some() {
            signatures::unseen(&mut project, listing.program, &imported, None);
            outside::unread(&mut project, listing.program, &imported);
            continue;
        }
        let function = read.head.name.clone();
        let lowered = cfg::lower(read);
        let mut f = lowered.map_err(|source| ProjectError::Lower { function, source })?;
        outside::of_listed(&mut project, &f);
        accessed(&mut project, &f);
        // ⚠ What a parameter's address reaches is read off the code as it is: a pass may leave out
        // a read no later code takes, which the code still makes.
        reach::of_function(&mut project, &f);
        let first = signatures::first_read(&f);
        // The facts are read off the code as the first two passes leave it: values whole, kinds known.
        passes::values::run_in(&mut f, &cx, &mut stats);
        passes::types::run_in(&mut f, &cx, &mut stats);
        gather(&mut project, &f, first);
    }
    Ok(project)
}

/// What the compiled programs of an install state of each other before any of their code is lifted.
// A function's code names the types and calls the functions of the programs it imports: its
// instructions decode only once those programs' tables are at hand.
#[derive(Clone, Debug, Default)]
pub struct Tables {
    /// The types and the function rows of every program, settled.
    project: Project,
    /// The offsets of each program's functions that another program calls or refers to.
    called: BTreeMap<u32, BTreeSet<u32>>,
    /// Whether a body that opens as a program does, with zero bytes, did not read as one.
    unread: bool,
}

impl Tables {
    /// The settled types and function rows across all programs.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Starts a function of `program` wherever another program calls one, as nothing of the program itself may show.
    fn start(&self, program: &mut Program) {
        for at in self.called.get(&program.program).into_iter().flatten() {
            // An offset that starts no instruction is a call into another build of the program: it states nothing of this one.
            let _ = program.add_function(*at);
        }
    }
}

/// The tables of the compiled programs among `bodies`; a body that is no program gives none.
pub fn tables<'a>(bodies: impl IntoIterator<Item = &'a [u8]> + Clone) -> Tables {
    let mut tables = Tables::default();
    let bodies: Vec<&[u8]> = bodies.into_iter().collect();
    let read = |bytes: &[u8]| Program::read(bytes).ok();
    let called = par::map(bodies.clone(), |bytes| {
        let shaped = bytes.starts_with(&[0; 8]);
        (shaped, read(bytes).map(|p| p.called_elsewhere()))
    });
    // ⚠ What such a body's code names is not known, of any program.
    tables.unread = called
        .iter()
        .any(|(shaped, read)| *shaped && read.is_none());
    let called = called.into_iter().filter_map(|(_, read)| read);
    for (to, at) in called.flatten() {
        tables.called.entry(to).or_default().insert(at);
    }
    // Each program is read again, so that the code of a thread's one is held at a time.
    let parts = par::map(bodies, |bytes| {
        let mut program = read(bytes)?;
        tables.start(&mut program);
        let mut part = Project::default();
        part.programs.insert(program.program, program.info());
        types::of_program(&mut part, &program);
        signatures::of_program(&mut part, &program);
        Some(part)
    });
    tables.project = merge(parts.into_iter().flatten().collect());
    tables
}

/// The times every program is read again with the settled project, each [`typed_part`] then [`refine`]: what one reading types is a base the next reads through.
pub const READINGS: usize = 2;

/// What one compiled program's code shows of the fields of the types a settled `project` proves its variables and receivers of: a part for [`refine`].
// ⚠ Read with the kinds the project gives: the first part of a program was read with none.
pub fn typed_part(
    bytes: &[u8],
    tables: &Tables,
    project: &Project,
) -> Result<Project, ProjectError> {
    typed_part_with(bytes, tables, project, project, &Names::default())
}

/// [`typed_part`], also recording stated-grade scalar, bool, hash and handle stores from `full` and `names` without polluting proved fields.
pub fn typed_part_with(
    bytes: &[u8],
    tables: &Tables,
    project: &Project,
    full: &Project,
    names: &Names,
) -> Result<Project, ProjectError> {
    typed_part_inner(bytes, tables, project, full, names, None)
}

/// [`typed_part_with`], reusing a precomputed [`lift::Index`] across programs.
pub fn typed_part_with_index(
    bytes: &[u8],
    tables: &Tables,
    project: &Project,
    full: &Project,
    names: &Names,
    index: &lift::Index,
) -> Result<Project, ProjectError> {
    typed_part_inner(bytes, tables, project, full, names, Some(index))
}

/// Whether `f` has an untyped 1-cell parameter in `full` and calls a named native or a callee
/// with stated-grade signature facts, so running `passes::types` with `names` + `Pass::NativeTypes`
/// can infer additional stated parameter kinds.
fn needs_stated_types(f: &cfg::Function, full: &Project, names: &Names) -> bool {
    if f.head.params == 0 {
        return false;
    }
    let own = FunctionKey::new(f.head.program, f.head.at);
    let has_open_param = full
        .signatures
        .get(&own)
        .filter(|sig| signatures::settled(sig))
        .is_some_and(|sig| {
            sig.params
                .iter()
                .any(|param| param.cells == 1 && param.kind == Kind::Unknown)
        });
    if !has_open_param {
        return false;
    }
    let program = f.head.program;
    let expr_needs = |top: &Expr| -> bool {
        let mut found = false;
        top.walk(&mut |e| {
            if found {
                return;
            }
            let Expr::Call { callee, .. } = e else {
                return;
            };
            match callee {
                Callee::Native { hash, rva, .. } => {
                    let h = match *hash {
                        0 => names.native_hashes.get(rva).copied().unwrap_or(0),
                        h => h,
                    };
                    if h != 0 && names.native_signature(h).is_some() {
                        found = true;
                    }
                }
                Callee::Local { .. } | Callee::Import { .. } => {
                    if let Some(key) = signatures::key_of(program, callee) {
                        if full.stated.cells.contains_key(&key)
                            || full.stated.results.contains(&key)
                        {
                            found = true;
                        }
                    }
                }
                Callee::Virtual { ty, slot, .. } => {
                    if let Some(key) = TypeKey::of_name(ty).and_then(|ty| full.slot(ty, *slot)) {
                        if full.stated.cells.contains_key(&key) || full.stated.slots.contains(&key)
                        {
                            found = true;
                        }
                    }
                }
                _ => {}
            }
        });
        found
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            let mut hit = false;
            stmt.each_expr(&mut |top| {
                if !hit && expr_needs(top) {
                    hit = true;
                }
            });
            if hit {
                return true;
            }
        }
        if let Some(e) = block.term.expr() {
            if expr_needs(e) {
                return true;
            }
        }
    }
    false
}

/// A list of `(cell, kind)` parameter hints inferred from one typed function.
type ParamHints = Vec<(u32, Kind)>;

/// Runs the `typed_part` passes on one lowered function, returning the proved typed function plus
/// newly inferred proved and stated 1-cell parameter hints.
fn type_function_for_part(
    mut f: cfg::Function,
    cx: &Context<'_>,
    stated_cx: Option<&Context<'_>>,
    project: &Project,
    full: &Project,
    names: &Names,
) -> (cfg::Function, ParamHints, ParamHints) {
    let mut stats = Stats::default();
    passes::values::run_in(&mut f, cx, &mut stats);
    let mut f_stated = stated_cx
        .filter(|_| needs_stated_types(&f, full, names))
        .map(|_| f.clone());
    passes::interproc::run(&mut f, cx, &mut stats);
    passes::types::run_in(&mut f, cx, &mut stats);
    let proved_hints = signatures::typed_param_hints(&f, project);
    let stated_hints = match (f_stated.as_mut(), stated_cx) {
        (Some(f_stated), Some(scx)) => {
            let mut stated_stats = Stats::default();
            passes::interproc::run(f_stated, scx, &mut stated_stats);
            passes::types::run_in(f_stated, scx, &mut stated_stats);
            signatures::typed_param_hints(f_stated, full)
        }
        _ => Vec::new(),
    };
    (f, proved_hints, stated_hints)
}

fn typed_part_inner(
    bytes: &[u8],
    tables: &Tables,
    project: &Project,
    full: &Project,
    names: &Names,
    index: Option<&lift::Index>,
) -> Result<Project, ProjectError> {
    let mut program = Program::read(bytes)?;
    tables.start(&mut program);
    let empty = Names::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Interproc)
        .with(Pass::CallKinds);
    let cx = Context::new(&empty, project, options);
    let has_stated = names.natives_typed() || !full.stated.is_empty();
    let stated_cx = has_stated.then(|| Context::new(names, full, options.with(Pass::NativeTypes)));
    let mut part = Project::default();
    // Lifted as the decompiler lifts the program: what one function settles of a slot sizes the rest.
    let lifted = match index {
        Some(index) => lift::program_in_with(&program, project, index),
        None => lift::program_in(&program, project),
    };
    // A function that faults to a handler is left out: no pass understands its way there.
    let mut whole = layouts::read_whole(&mut part, &program, project, lifted).into_iter();
    // A run of functions at a time: the passes of each on the caller's threads, the part told of
    // each in the order of the functions.
    loop {
        let run: Vec<lift::Lifted> = whole.by_ref().take(RUN).collect();
        if run.is_empty() {
            break;
        }
        let typed = crate::par::map(run, |lifted| {
            type_function_for_part(
                lifted.function,
                &cx,
                stated_cx.as_ref(),
                project,
                full,
                names,
            )
        });
        for (f, proved_hints, stated_hints) in typed {
            let key = FunctionKey::new(f.head.program, f.head.at);
            layouts::of_typed_function_stated(&mut part, &f, project, full, names);
            signatures::record_param_hints(&mut part, key, proved_hints, false);
            signatures::record_param_hints(&mut part, key, stated_hints, true);
        }
    }
    Ok(part)
}

/// Settles the fields of `project` again with what the parts [`typed_part`] read show.
pub fn refine(project: &mut Project, mut parts: Vec<Project>) {
    let (proved_hints, stated_hints) = signatures::take_param_hints(&mut parts);
    layouts::refine(project, parts);
    signatures::revert_param_hints(project);
    // ⚠ After the fields: a field read through an object of a known type is of the type they now say.
    signatures::by_calls(project);
    signatures::apply_param_hints(project, proved_hints, stated_hints);
    layouts::settle_again(project);
    layouts::apply_stated_fields(project);
    passes::classes::settle_again(project);
    // A field settled again, or a parameter typed, may hold a type another program now reads it as.
    outside::close(project);
}

/// The part of a project one compiled program gives, read alone: a function that names another program's type or function gives nothing.
pub fn of_program(bytes: &[u8]) -> Result<Project, ProjectError> {
    of_program_in(bytes, &Tables::default())
}

/// The part of a project one compiled program gives, with the tables of the programs it is installed with.
pub fn of_program_in(bytes: &[u8], tables: &Tables) -> Result<Project, ProjectError> {
    let mut program = Program::read(bytes)?;
    Ok(of_program_inner(&mut program, tables, None))
}

/// [`of_program_in`] on an already-parsed `program`, reusing a precomputed [`lift::Index`].
pub fn of_program_in_program(
    program: &mut Program,
    tables: &Tables,
    index: &lift::Index,
) -> Project {
    of_program_inner(program, tables, Some(index))
}

fn of_program_inner(
    program: &mut Program,
    tables: &Tables,
    index: Option<&lift::Index>,
) -> Project {
    tables.start(program);
    let mut project = Project::default();
    project.programs.insert(program.program, program.info());
    types::of_program(&mut project, program);
    layouts::of_program(&mut project, program);
    signatures::of_program(&mut project, program);
    passes::classes::of_program(&mut project, program);
    outside::of_program(&mut project, program, &tables.project, tables.unread);

    let names = Names::default();
    let cx = Context::baseline(&names);
    // Lifted as the decompiler lifts the program: what one function settles of a slot sizes the rest.
    let lifted = match index {
        Some(index) => lift::program_in_with(program, &tables.project, index),
        None => lift::program_in(program, &tables.project),
    };
    let mut functions = program.functions.iter().zip(lifted);
    let work = |lifted: Result<lift::Lifted, lift::LiftError>| {
        lifted.map(|lifted| {
            let mut f = lifted.function;
            // Read accesses and parameter reach off the lifted code before passes rewrite it, without cloning `f`.
            let rows = accesses_of(&f);
            let reached = reach::read_function(&f);
            let first = signatures::first_read(&f);
            // No pass understands a fault's way to its handler.
            if lifted.regions.is_empty() {
                let mut stats = Stats::default();
                passes::values::run_in(&mut f, &cx, &mut stats);
                passes::types::run_in(&mut f, &cx, &mut stats);
            }
            (rows, reached, f, first)
        })
    };
    // A run of functions at a time: the passes of each on the caller's threads while the project is
    // told of the run before, each in the order of the functions, as one after another would tell it.
    let mut read: Vec<(&FunctionRow, _)> = Vec::new();
    loop {
        let (rows, run): (Vec<&FunctionRow>, Vec<_>) = functions.by_ref().take(RUN).unzip();
        let last = run.is_empty();
        let ((), next) = crate::par::join(
            || {
                for (row, one) in std::mem::take(&mut read) {
                    told(&mut project, program, tables, row, one);
                }
            },
            || crate::par::map(run, work),
        );
        if last {
            break;
        }
        read = rows.into_iter().zip(next).collect();
    }
    project
}

/// The functions whose passes run at once before the project is told of them.
const RUN: usize = 512;

/// What one lifted function yields to [`told`]: pre-pass accesses and reach, post-pass function, and first signature read.
type ReadFunction = (
    Vec<(Place, u32, Kind)>,
    Option<(FunctionKey, BTreeMap<u32, reach::Reach>)>,
    cfg::Function,
    signatures::FirstRead,
);

/// Tells `project` what one function of `program` shows: the code as lifted and after the passes, and what was first read of it; or, where it did not lift, what the tables state of it.
fn told(
    project: &mut Project,
    program: &Program,
    tables: &Tables,
    row: &FunctionRow,
    read: Result<ReadFunction, lift::LiftError>,
) {
    // A function that does not lift shows nothing: what the tables state of it stands, and the rest of the program is read.
    let Ok((rows, reached, f, first)) = read else {
        let named = named_by(program, &tables.project, row);
        let imported: Vec<u32> = program
            .imports
            .iter()
            .map(|import| import.program)
            .collect();
        let (functions, calls, through) = match named {
            Some(named) => (
                Some(named.functions),
                Some((named.slots, named.natives)),
                named.through,
            ),
            None => (None, None, BTreeSet::new()),
        };
        layouts::unlifted_function(project, program, &tables.project, row);
        signatures::unseen(project, program.program, &imported, functions);
        signatures::unseen_calls(project, calls);
        signatures::unseen_through(project, through);
        outside::of_function(project, program, &tables.project, row, false);
        return;
    };
    outside::of_function(project, program, &tables.project, row, true);
    for (place, bytes, kind) in rows {
        project.cells.note(place, bytes, kind);
    }
    if let Some((key, cells)) = reached {
        project.reach.insert(key, cells);
    }
    gather(project, &f, first);
}

/// The part of a program whose own part is refused or faults: its code may call any function of it and of the programs it imports, through any slot, and any native; `None` where its bytes are no program.
pub fn unread_part(bytes: &[u8]) -> Option<Project> {
    let program = Program::read(bytes).ok()?;
    let mut project = Project::default();
    project.programs.insert(program.program, program.info());
    let imported: Vec<u32> = (program.imports.iter())
        .map(|import| import.program)
        .collect();
    signatures::unseen(&mut project, program.program, &imported, None);
    outside::unread(&mut project, program.program, &imported);
    layouts::unlifted_stores(&mut project, None);
    Some(project)
}

/// The part an entry of the install that did not read at all gives the project of `programs`: its code may call or name any function of each, through any slot, and any native, and store into any field.
// ⚠ Merged with the other parts, before anything settles: a typing by every call or every store
// counts this way in from the start.
pub fn unread_entry(programs: &[u32]) -> Project {
    let mut project = Project::default();
    for program in programs {
        signatures::unseen(&mut project, *program, &[], None);
        outside::unread(&mut project, *program, &[]);
    }
    layouts::unlifted_stores(&mut project, None);
    project
}

/// Notes in a settled project that some program of its install was not read at all, not even its tables: nothing is then proved unreached from outside or unnamed there.
// ⚠ Only of a project built with [`unread_entry`]'s part: what every call or store typed is not
// taken back here.
pub fn left_unread(project: &mut Project) {
    project.outside = outside::Outside::default();
    layouts::left_unread(project);
}

/// The project a reading ([`typed_part`]) reads the code with: `project` with every kind that rests on a natives list's word taken back.
// ⚠ What a reading settles of a field has no grade of its own, so it may rest on no list.
pub fn for_reading(project: &Project) -> std::borrow::Cow<'_, Project> {
    if project.stated.is_empty() {
        return std::borrow::Cow::Borrowed(project);
    }
    // Clone only the settled tables `typed_part` and `signatures::switched` read, leaving large scratch tables empty.
    let mut reading = Project {
        programs: project.programs.clone(),
        types: project.types.clone(),
        fields: project.fields.clone(),
        signatures: project.signatures.clone(),
        members: project.members.clone(),
        slot_results: project.slot_results.clone(),
        slot_widths: project.slot_widths.clone(),
        result_widths: project.result_widths.clone(),
        slot_params: project.slot_params.clone(),
        native_truths: project.native_truths.clone(),
        widened: project.widened.clone(),
        reach: project.reach.clone(),
        handed: project.handed.clone(),
        returned: project.returned.clone(),
        stated: project.stated.clone(),
        slots_typed: project.slots_typed.clone(),
        widened_by_calls: project.widened_by_calls.clone(),
        ..Project::default()
    };
    signatures::switched(&mut reading, &Options::default().without(Pass::NativeTypes));
    std::borrow::Cow::Owned(reading)
}

/// What the instructions of one function name: functions called or referred to, slots called through or taken, and natives called.
#[derive(Default)]
struct Named {
    functions: BTreeSet<FunctionKey>,
    slots: BTreeSet<u32>,
    /// The same slots, each with the type it is called through or taken of.
    through: BTreeSet<(Option<TypeKey>, u32)>,
    natives: BTreeSet<u64>,
}

/// What the instructions of one function name; `None` where they do not decode.
fn named_by(program: &Program, tables: &Project, row: &FunctionRow) -> Option<Named> {
    let insns = decode::function_in(program, tables, row).ok()?;
    let mut named = Named::default();
    let callee_of = |named: &mut Named, callee: &Callee| {
        named
            .functions
            .extend(signatures::key_of(program.program, callee));
        if let Callee::Virtual { ty, slot, .. } = callee {
            named.slots.insert(*slot);
            named.through.insert((TypeKey::of_name(ty), *slot));
        }
        named.natives.extend(signatures::native_key(callee));
    };
    for op in insns.iter().flat_map(|insn| &insn.ops) {
        match op {
            Op::Call { callee, .. } | Op::Unsized { callee, .. } => callee_of(&mut named, callee),
            Op::VirtualFunctionRef { ty, slot } => {
                named.slots.insert(*slot);
                named.through.insert((TypeKey::of(ty), *slot));
            }
            Op::Push { e, .. } => e.walk(&mut |e| match e {
                Expr::FunctionRef { program, at } => {
                    named
                        .functions
                        .insert(FunctionKey::new(*program, *at & FUNCTION_OFFSET));
                }
                Expr::VirtualFunctionRef { ty, slot, .. } => {
                    named.slots.insert(*slot);
                    named.through.insert((TypeKey::of(ty), *slot));
                }
                _ => {}
            }),
            _ => {}
        }
    }
    Some(named)
}

/// Adds what one function's code shows to each table; `first` is what [`signatures::first_read`] read of it before any pass.
fn gather(project: &mut Project, f: &cfg::Function, first: signatures::FirstRead) {
    types::of_function(project, f);
    layouts::of_function(project, f);
    signatures::of_function_read(project, f, first);
    passes::classes::of_function(project, f);
    called(project, f);
}

/// One project of the parts, the same whatever order they are given in.
pub fn merge(parts: Vec<Project>) -> Project {
    let mut parts = parts;
    // A part may state facts of the programs it imports, so every program it holds is its key,
    // and two parts of the same programs are told apart by their bytes: where two parts state
    // one fact differently, the first of this order is kept, never the first given.
    parts.sort_by(|a, b| {
        let by_programs = a.programs.keys().cmp(b.programs.keys());
        by_programs.then_with(|| save(a).ok().cmp(&save(b).ok()))
    });
    let mut project = Project::default();
    for mut part in parts {
        // A program's row is there before a topic moves its own tables into it.
        for (program, info) in &mut part.programs {
            let row = project.programs.entry(*program).or_default();
            row.program = *program;
            if row.imports.is_empty() {
                row.imports = std::mem::take(&mut info.imports);
            }
            keep(&mut row.strings, std::mem::take(&mut info.strings));
        }
        types::absorb(&mut project, &mut part);
        layouts::absorb(&mut project, &mut part);
        signatures::absorb(&mut project, &mut part);
        reach::absorb(&mut project, &mut part);
        passes::classes::absorb(&mut project, &mut part);
        absorb_cells(&mut project, &mut part);
        outside::absorb(&mut project, &mut part);
        // What a topic left in the part's rows is kept where the project's rows say nothing yet.
        for (program, info) in part.programs {
            let row = project.programs.entry(program).or_default();
            row.program = program;
            keep(&mut row.types, info.types);
            keep(&mut row.globals, info.globals);
            keep(&mut row.statics, info.statics);
        }
    }
    // Each table settles on those before it: types, then layouts, signatures and members.
    types::settle(&mut project);
    layouts::settle(&mut project);
    signatures::settle(&mut project);
    reach::settle(&mut project);
    types::settle_implemented(&mut project);
    passes::classes::settle(&mut project);
    settle_cells(&mut project);
    // ⚠ What reaches a type outside its home is read off every table as it is settled.
    outside::settle(&mut project);
    // Once the members are: a receiver is of its member's type. A read of the code with the
    // project then sees each cell so typed, and `refine` types the rest by the fields it settles.
    // After `outside`: a line of slots is typed only where every program of it was read whole.
    signatures::by_calls_before_fields(&mut project);
    passes::classes::settle_again(&mut project);
    // Last: a parameter typed may hold a type another program now reads it as.
    outside::close(&mut project);
    project
}

/// Adds the entries of `from` whose key `into` lacks.
fn keep<K: Ord, V>(into: &mut BTreeMap<K, V>, from: BTreeMap<K, V>) {
    for (key, value) in from {
        into.entry(key).or_insert(value);
    }
}

/// The part of each file named, in the order of `paths`, read on several threads.
pub fn parts(paths: &[PathBuf]) -> Vec<Result<Project, ProjectError>> {
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    read_on(workers.min(WORKERS), paths)
}

/// The bytes of a file that opens as a compiled program does, with a zero byte.
fn compiled(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut first = [0u8; 1];
    let mut file = std::fs::File::open(path).ok()?;
    file.read_exact(&mut first).ok()?;
    match first {
        [0] => std::fs::read(path).ok(),
        _ => None,
    }
}

/// [`parts`] on `workers` threads.
// The largest files are read first, so that none is left to run alone once the others are done.
fn read_on(workers: usize, paths: &[PathBuf]) -> Vec<Result<Project, ProjectError>> {
    // The compiled programs' tables first: every program's code is read against them.
    // ponytail: every compiled file is held at once meanwhile, 163 MB for one build's scripts; read
    // them one at a time, twice, when an install's scripts are too many to hold.
    let programs: Vec<Vec<u8>> = paths.iter().filter_map(|path| compiled(path)).collect();
    let tables = tables(programs.iter().map(Vec::as_slice));
    drop(programs);
    let tables = &tables;
    let mut order: Vec<(usize, &PathBuf)> = paths.iter().enumerate().collect();
    order.sort_by_cached_key(|(_, path)| {
        let size = std::fs::metadata(path).map_or(0, |file| file.len());
        Reverse(size)
    });
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        while let Some((n, path)) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            done.push((*n, of_file(path, tables)));
        }
        done
    };
    let mut done = match workers.min(paths.len()) {
        // No thread is started for one file, as where none can be.
        0 | 1 => work(),
        workers => std::thread::scope(|scope| {
            let started: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
            let joined = started.into_iter().flat_map(|worker| match worker.join() {
                Ok(done) => done,
                // A fault in a reader is the caller's to catch, as it is where no thread is started.
                Err(fault) => std::panic::resume_unwind(fault),
            });
            joined.collect()
        }),
    };
    done.sort_by_key(|(n, _)| *n);
    done.into_iter().map(|(_, part)| part).collect()
}

/// The part of one file: text is read as a lifted listing, any other file as a compiled program.
fn of_file(path: &Path, tables: &Tables) -> Result<Project, ProjectError> {
    let bytes = std::fs::read(path).map_err(|source| ProjectError::Io {
        path: path.display().to_string(),
        source,
    })?;
    match std::str::from_utf8(&bytes) {
        // A compiled program opens with zero bytes, which no listing does, and may be text by chance.
        Ok(text) if !text.starts_with('\0') => of_listing(text),
        _ => of_program_in(&bytes, tables),
    }
}

/// The project of the files named, each read as [`parts`] reads it; the first file refused ends it, named.
pub fn build(paths: &[PathBuf]) -> Result<Project, ProjectError> {
    let mut read = Vec::with_capacity(paths.len());
    for (path, part) in paths.iter().zip(parts(paths)) {
        read.push(part.map_err(|refused| match refused {
            ProjectError::Io { .. } => refused,
            // No other refusal says which file it is of.
            other => ProjectError::File {
                path: path.display().to_string(),
                source: Box::new(other),
            },
        })?);
    }
    let mut project = merge(read);
    // No program of a listing is read again: its fields stand as the merge settled them.
    signatures::by_calls(&mut project);
    outside::close(&mut project);
    Ok(project)
}

/// What of `project` one program's decompilation reads: the programs it imports, however far, with their types and functions.
// A type's facts lead on to the program they were read from and to those that fill its slots.
// ⚠ What a program left out says of one kept is gone with it, a caller or a derived type among
// them: only what is asked starting from the program's own ids, functions and types is answered
// as the whole project answers it.
pub fn view(project: &Project, program: u32) -> Project {
    let mut programs = BTreeSet::from([program]);
    let mut types = BTreeSet::new();
    let mut pending = vec![program];
    // A program is pending once and a type followed once, so this ends.
    while let Some(next) = pending.pop() {
        let Some(info) = project.programs.get(&next) else {
            continue;
        };
        let mut reached: Vec<u32> = info.imports.iter().map(|import| import.program).collect();
        let mut named: Vec<TypeKey> = info.types.values().copied().collect();
        while let Some(key) = named.pop() {
            // A builtin type is the runtime's: the program its facts were read from is not reached through it.
            if key.builtin().is_some() || !types.insert(key) {
                continue;
            }
            let Some(facts) = project.types.get(&key) else {
                continue;
            };
            reached.push(facts.home);
            reached.extend(facts.slots.values().map(|function| function.program()));
            named.extend(facts.base);
            named.extend(&facts.interfaces);
            if let Some((of, arguments)) = &facts.generic {
                named.push(*of);
                named.extend(arguments);
            }
        }
        pending.extend(reached.into_iter().filter(|to| programs.insert(*to)));
    }
    let reads = |function: &FunctionKey| programs.contains(&function.program());
    let holds = |key: &TypeKey| types.contains(key) || key.builtin().is_some();
    Project {
        programs: cut(&project.programs, |of| programs.contains(of)),
        types: cut(&project.types, holds),
        fields: cut(&project.fields, holds),
        signatures: cut(&project.signatures, reads),
        calls: cut(&project.calls, reads),
        members: cut(&project.members, reads),
        slot_results: cut(&project.slot_results, reads),
        slot_widths: cut(&project.slot_widths, reads),
        result_widths: cut(&project.result_widths, reads),
        interface_slots: cut(&project.interface_slots, holds),
        slot_params: cut(&project.slot_params, reads),
        reach: cut(&project.reach, reads),
        widened: cut(&project.widened, reads),
        native_truths: project.native_truths.clone(),
        native_uses: BTreeMap::new(),
        implemented: BTreeMap::new(),
        cells: Cells::default(),
        truths: BTreeMap::new(),
        rows: Default::default(),
        unseen: BTreeSet::new(),
        unseen_slots: BTreeSet::new(),
        blind_natives: false,
        outside: project.outside.cut(|of| programs.contains(&of)),
        naming: outside::Naming::default(),
        handed: cut(&project.handed, reads),
        returned: project.returned.iter().copied().filter(reads).collect(),
        arguments: signatures::Arguments::default(),
        stated: super::Stated {
            cells: cut(&project.stated.cells, reads),
            results: project
                .stated
                .results
                .iter()
                .copied()
                .filter(reads)
                .collect(),
            slots: project.stated.slots.iter().copied().filter(reads).collect(),
            fields: cut(&project.stated.fields, holds),
        },
        slots_typed: project.slots_typed.iter().copied().filter(reads).collect(),
        widened_by_calls: cut(&project.widened_by_calls, reads),
        likely: cut(&project.likely, reads),
        natives_stated: BTreeMap::new(),
        classes_state: None,
    }
}

/// The entries of `map` whose key `keep` takes.
fn cut<K: Ord + Copy, V: Clone>(map: &BTreeMap<K, V>, keep: impl Fn(&K) -> bool) -> BTreeMap<K, V> {
    let kept = map.iter().filter(|(key, _)| keep(*key));
    kept.map(|(key, value)| (*key, value.clone())).collect()
}

/// A global or a static: its program, whether it is a static, and its byte offset.
type Place = (u32, bool, u32);

/// What the accesses of one global or static show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Shown {
    /// Each width in bytes an access took.
    widths: BTreeSet<u32>,
    /// Each kind an access stated, once; none is `Unknown`, and none an object of a script type.
    kinds: Vec<Kind>,
    /// The script types the cell's object was called as.
    called: BTreeSet<TypeKey>,
}

impl Shown {
    fn note(&mut self, bytes: u32, kind: Kind) {
        self.widths.insert(bytes);
        let script = match &kind {
            Kind::Object(name) => TypeKey::of_name(name).filter(|key| key.builtin().is_none()),
            _ => None,
        };
        if let Some(key) = script {
            self.called.insert(key);
            return;
        }
        let new = kind != Kind::Unknown && !self.kinds.contains(&kind);
        if new && self.kinds.len() < KINDS {
            self.kinds.push(kind);
        }
    }
}

/// What the accesses of globals and statics show, until [`merge`] makes one cell an offset of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cells {
    shown: BTreeMap<Place, Shown>,
}

impl Cells {
    /// Notes an access of `bytes` bytes at `place` that states `kind` of them.
    fn note(&mut self, place: Place, bytes: u32, kind: Kind) {
        if bytes > 0 {
            self.shown.entry(place).or_default().note(bytes, kind);
        }
    }
}

/// The global or static a variable is.
fn global(var: Var) -> Option<Place> {
    match var {
        Var::Global {
            program,
            offset,
            statics,
        } => Some((program, statics, offset)),
        _ => None,
    }
}

/// Where an access at `offset` from `addr` starts, where `addr` is the address of a global or a static moved by constants.
fn place(addr: &Expr, offset: u32) -> Option<Place> {
    let (mut addr, mut offset) = (addr, offset);
    for _ in 0..NESTED {
        let Expr::ByteOffset {
            addr: inner,
            offset: by,
        } = addr
        else {
            break;
        };
        let Expr::Const(c) = &**by else {
            return None;
        };
        let by = u32::try_from(c.bits).ok()?;
        offset = offset.checked_add(by)?;
        addr = &**inner;
    }
    let Expr::AddrOf { var, cell } = addr else {
        return None;
    };
    let (program, statics, base) = global(*var)?;
    let within = cell.checked_mul(8)?.checked_add(offset)?;
    Some((program, statics, base.checked_add(within)?))
}

/// The kind a read under `as_T` or `load_T` states of what it reads.
// ⚠ Four bytes and eight are read as they lie: neither read says a sign.
fn read_as(ty: Scalar) -> Kind {
    match ty {
        Scalar::I32 | Scalar::U32 | Scalar::I64 | Scalar::U64 => Kind::Unknown,
        stated => stated.kind(),
    }
}

/// The kind several bytes read or written whole are: a value held in place where they are more than a cell.
fn whole(bytes: u32) -> Kind {
    match bytes > 8 {
        true => Kind::Aggregate(bytes.div_ceil(8)),
        false => Kind::Unknown,
    }
}

/// One reading of a function for the widths its accesses of globals and statics take.
#[derive(Default)]
struct Accesses<'a> {
    rows: Vec<(Place, u32, Kind)>,
    /// The read of a cell that the cast around it has stated the width of.
    cast: Option<&'a Expr>,
}

impl<'a> Accesses<'a> {
    /// Notes an access of `bytes` bytes at `offset` from `addr`, where that is a global's address or a static's.
    fn at(&mut self, addr: &Expr, offset: u32, bytes: u32, kind: Kind) {
        if let Some(place) = place(addr, offset) {
            self.rows.push((place, bytes, kind));
        }
    }

    /// Notes a store to `target` by name: of the bytes its value is cast to, and of a whole cell where it is cast to none.
    fn set(&mut self, target: Var, value: Option<&Expr>) {
        let Some(place) = global(target) else {
            return;
        };
        let bytes = match value {
            Some(Expr::Cast { to, .. }) => to.bytes(),
            _ => 8,
        };
        self.rows.push((place, bytes, Kind::Unknown));
    }

    fn stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Assign { target, value } => self.set(*target, Some(value)),
            Stmt::AssignMany { targets, values } => {
                // A value of several cells goes to its targets a whole cell each.
                let paired = targets.len() == values.len();
                for (n, target) in targets.iter().enumerate() {
                    self.set(*target, values.get(n).filter(|_| paired));
                }
            }
            Stmt::Store {
                kind, addr, offset, ..
            } => {
                let held = match kind {
                    StoreKind::Ref => Kind::Pointer,
                    _ => Kind::Unknown,
                };
                self.at(addr, *offset, kind.bytes(), held);
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                ..
            } => self.at(addr, *offset, *bytes, whole(*bytes)),
            Stmt::ZeroBytes { addr, bytes } => self.at(addr, 0, *bytes, whole(*bytes)),
            Stmt::StepI32 { addr, offset, .. } => self.at(addr, *offset, 4, Kind::Unknown),
            // Floats one after another, as many as the value has cells: no width is stated.
            Stmt::StoreF32Slots { .. } | Stmt::Eval(_) => {}
        }
        stmt.each_expr(&mut |top| self.expr(top));
    }

    fn expr(&mut self, top: &'a Expr) {
        top.walk(&mut |e| match e {
            Expr::Cast { to, e: inner } => {
                if let Expr::Var(var) = &**inner {
                    if let Some(place) = global(*var) {
                        self.rows.push((place, to.bytes(), read_as(*to)));
                        self.cast = Some(&**inner);
                    }
                }
            }
            // A cell read under no cast is read whole.
            Expr::Var(var) => {
                let stated = self.cast.take().is_some_and(|read| std::ptr::eq(read, e));
                if let (false, Some(place)) = (stated, global(*var)) {
                    self.rows.push((place, 8, Kind::Unknown));
                }
            }
            Expr::Load { ty, addr, offset } => self.at(addr, *offset, ty.bytes(), read_as(*ty)),
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => self.at(addr, *offset, *bytes, whole(*bytes)),
            _ => {}
        });
    }
}

/// Adds the width each access of a global or a static in one function takes, as the front end wrote the access.
// ⚠ Before any pass: an access is as wide as the cast it stands under, and a pass takes a cast
// off wherever what is around it says as much.
fn accesses_of(f: &cfg::Function) -> Vec<(Place, u32, Kind)> {
    let mut seen = Accesses::default();
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            seen.stmt(stmt);
        }
        if let Some(e) = block.term.expr() {
            seen.expr(e);
        }
    }
    seen.rows
}

fn accessed(project: &mut Project, f: &cfg::Function) {
    for (place, bytes, kind) in accesses_of(f) {
        project.cells.note(place, bytes, kind);
    }
}

/// Whether a call goes through its first argument as an object: a virtual call's receiver, an array, a delegate.
fn through_first(callee: &Callee) -> bool {
    match callee {
        Callee::Virtual { .. } => true,
        Callee::Intrinsic { name, .. } => {
            let stem = name.split('<').next().unwrap_or(name);
            stem.starts_with("array_") || stem == "invoke_delegate"
        }
        _ => false,
    }
}

/// The global or static `e` reads a whole cell of.
fn read_whole(e: &Expr) -> Option<Place> {
    match e {
        Expr::Var(var) => global(*var),
        Expr::Cast {
            to: Scalar::I64 | Scalar::U64,
            e: inner,
        } => match &**inner {
            Expr::Var(var) => global(*var),
            _ => None,
        },
        _ => None,
    }
}

/// Adds the globals and statics one function goes through as objects, once its values are whole: those it calls through, and those it stores a new object to.
// ⚠ The type a call goes through is the one the source gives the cell or a type above that one,
// never the type of the object itself: `settle_cells` keeps the most derived of those seen. What
// is made into a cell says only that it holds a reference, since its type may be a base's.
fn called(project: &mut Project, f: &cfg::Function) {
    let mut rows: Vec<(Place, Kind)> = Vec::new();
    for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
        if let Stmt::Assign {
            target,
            value: Expr::NewObject(_) | Expr::NewArray { .. },
        } = stmt
        {
            rows.extend(global(*target).map(|place| (place, Kind::Pointer)));
        }
    }
    let mut visit = |e: &Expr| {
        let Expr::Call { callee, args, .. } = e else {
            return;
        };
        let read = args.first().and_then(read_whole);
        let Some(place) = read.filter(|_| through_first(callee)) else {
            return;
        };
        rows.push((place, Kind::Pointer));
        if let Callee::Virtual { ty, .. } = callee {
            // A builtin's slot says nothing of a script type.
            let script = TypeKey::of_name(ty).filter(|key| key.builtin().is_none());
            rows.extend(script.map(|key| (place, Kind::Object(key.to_string()))));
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
    for (place, kind) in rows {
        project.cells.note(place, 8, kind);
    }
}

/// Moves what the accesses of globals and statics show from `from` into `into`: a cell both hold has what both show, each once.
fn absorb_cells(into: &mut Project, from: &mut Project) {
    for (place, shown) in std::mem::take(&mut from.cells.shown) {
        let held = into.cells.shown.entry(place).or_default();
        held.widths.extend(shown.widths);
        held.called.extend(shown.called);
        for kind in shown.kinds {
            if !held.kinds.contains(&kind) && held.kinds.len() < KINDS {
                held.kinds.push(kind);
            }
        }
    }
}

/// The bytes a cell of this kind takes, for the kinds that say.
fn width(kind: &Kind) -> Option<u32> {
    match kind {
        Kind::I8 | Kind::U8 => Some(1),
        Kind::I16 | Kind::U16 => Some(2),
        Kind::I32 | Kind::U32 | Kind::F32 | Kind::Hash => Some(4),
        Kind::I64 | Kind::U64 | Kind::F64 => Some(8),
        Kind::Pointer | Kind::Object(_) | Kind::String | Kind::Array(_) => Some(8),
        _ => None,
    }
}

/// What two kinds stated of one cell say together; `None` where they disagree.
fn both(a: Kind, b: &Kind) -> Option<Kind> {
    let named = |kind: &Kind| matches!(kind, Kind::Object(_) | Kind::String | Kind::Array(_));
    match (a, b) {
        (a, b) if a == *b => Some(a),
        (Kind::Unknown, b) => Some(b.clone()),
        (a, Kind::Unknown) => Some(a),
        // A reference, and what one statement says it refers to.
        (Kind::Pointer, b) if named(b) => Some(b.clone()),
        (a, Kind::Pointer) if named(&a) => Some(a),
        _ => None,
    }
}

/// The most derived of the types `called`: the one that each of the others is a base type or an interface of; `None` where no one of them is all of them.
fn narrowest(project: &Project, called: &BTreeSet<TypeKey>) -> Option<TypeKey> {
    if called.len() > RECEIVERS {
        return None;
    }
    let all = |ty: &TypeKey| called.iter().all(|other| project.is_a(*ty, *other));
    called.iter().copied().find(all)
}

/// The one cell the accesses of an offset make: none where they took two widths, and of no kind where two kinds were stated.
// A reference whose objects are called as script types is of the most derived of them, and
// where they are of no one line it is a reference and no more.
fn agreed(project: &Project, offset: u32, shown: &Shown) -> Option<FieldFacts> {
    let mut widths = shown.widths.iter();
    let (Some(bytes), None) = (widths.next(), widths.next()) else {
        return None;
    };
    let mut kind = Some(Kind::Unknown);
    for said in &shown.kinds {
        kind = kind.and_then(|known| both(known, said));
    }
    if !shown.called.is_empty() {
        kind = kind.and_then(|known| both(known, &Kind::Pointer));
    }
    let kind = match (kind, shown.called.is_empty()) {
        (Some(kind), true) => kind,
        (Some(Kind::Pointer), false) => match narrowest(project, &shown.called) {
            Some(key) => Kind::Object(key.to_string()),
            None => Kind::Pointer,
        },
        // A string or an array by one statement and an object of a script type by another.
        (Some(_), false) => Kind::Pointer,
        (None, _) => Kind::Unknown,
    };
    Some(FieldFacts {
        offset,
        bytes: *bytes,
        kind,
    })
}

/// Once every part is in and the types are settled: one cell an offset of each program's globals and of its statics, by rising offset.
// ⚠ An offset accessed at two widths has no cell: each access of it keeps the form it has.
// ⚠ `ProgramInfo::globals` and `statics` are what a pass reads as proved of every value a cell
// holds, so of a cell only that it holds a reference, or an object of the type its objects are
// called as, is stated there, and never over what a part stated of it otherwise.
fn settle_cells(project: &mut Project) {
    let mut areas: BTreeMap<(u32, bool), BTreeMap<u32, Shown>> = BTreeMap::new();
    for ((program, statics, offset), shown) in std::mem::take(&mut project.cells.shown) {
        let area = areas.entry((program, statics)).or_default();
        area.insert(offset, shown);
    }
    // What a part states of a cell outright, a container's map of its references among it, is one more access.
    for (program, info) in &project.programs {
        for (statics, stated) in [(false, &info.globals), (true, &info.statics)] {
            for (offset, kind) in stated {
                if let Some(bytes) = width(kind) {
                    let area = areas.entry((*program, statics)).or_default();
                    area.entry(*offset).or_default().note(bytes, kind.clone());
                }
            }
        }
    }
    let known: &Project = project;
    let mut settled = Vec::new();
    for ((program, statics), offsets) in &areas {
        // A program the project does not hold has no row to state its cells in.
        if !known.programs.contains_key(program) {
            continue;
        }
        let cells = offsets.iter();
        let cells: Vec<FieldFacts> = cells
            .filter_map(|(offset, shown)| agreed(known, *offset, shown))
            .collect();
        settled.push((*program, *statics, cells));
    }
    for (program, statics, cells) in settled {
        let Some(info) = project.programs.get_mut(&program) else {
            continue;
        };
        let (stated, held) = match statics {
            true => (&mut info.statics, &mut info.static_cells),
            false => (&mut info.globals, &mut info.global_cells),
        };
        for cell in &cells {
            let refers = matches!(cell.kind, Kind::Pointer | Kind::Object(_));
            let open = matches!(stated.get(&cell.offset), None | Some(Kind::Pointer));
            if refers && open {
                stated.insert(cell.offset, cell.kind.clone());
            }
        }
        *held = cells;
    }
}

/// The bytes of the file a project is kept in.
// ponytail: plain JSON, the whole project in memory twice while it is written; deflate it (`flate2`
// is here) or write table by table when an install's file is too large to keep or to load.
pub fn save(project: &Project) -> Result<Vec<u8>, ProjectError> {
    let written = Written {
        version: VERSION,
        project,
    };
    serde_json::to_vec(&written).map_err(|e| ProjectError::Sidecar(e.to_string()))
}

/// Reads a project back from the bytes [`save`] wrote.
pub fn load(bytes: &[u8]) -> Result<Project, ProjectError> {
    let other = |version: u32| {
        let why = format!("it is of version {version} and version {VERSION} is read");
        ProjectError::Sidecar(why)
    };
    match serde_json::from_slice::<Read>(bytes) {
        Ok(read) if read.version == VERSION => {
            let mut project = read.project;
            project.outside.tidy();
            Ok(project)
        }
        Ok(read) => Err(other(read.version)),
        // A file of another version is refused for its version, not for the shape of its tables.
        Err(unread) => Err(match serde_json::from_slice::<Stated>(bytes) {
            Ok(stated) if stated.version != VERSION => other(stated.version),
            _ => ProjectError::Sidecar(unread.to_string()),
        }),
    }
}

#[cfg(test)]
mod tests;
