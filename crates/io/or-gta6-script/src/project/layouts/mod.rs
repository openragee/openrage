//! Field layouts: the fields of each type, from a program's member tables where it has them and
//! from every load and store through a base of known type.

// A base is of known type where it only ever holds an object the function itself makes of one
// type, or is the receiver of a function one type's virtual slots are the first to hold; once
// every program is in, also a variable the kinds pass types and a member's receiver, which for a
// value type points at the value's first byte, and the address of an element of an array the
// kinds pass types as one of values of a script value type, for a part of the element. A
// type's rows are evidence, one for each width and kind seen at an offset, until [`settle`]
// makes one field of the rows that agree, under the base type that holds it. A field's kind is
// the one every access of it in every program agrees on, and none where two disagree. One byte
// whose every store is a truth and whose every load is only tested for zero or kept in a `bool`
// is a `bool`. A reference field is of the most derived type every call on it is made as, where
// every object a store seen puts in it derives from that type; a class's field no call names a
// type of is of what every way into it puts, where the second reading sees them all (`flows`),
// since a store through a base of no known type may write it. Read again with a settled project,
// an access through a field the project types as an object is that type's, for as long as the
// field, settled again with it, still refers to that type. A field of a generic instance that
// code reaches through past the bytes of that type is of the one argument of the instance that
// holds every byte reached, and the access is that argument's.

use std::collections::{BTreeMap, BTreeSet};

use super::{reach, signatures, FieldFacts, Param, Project, TypeFacts, MAX_BASES};
use crate::ir::{
    BinOp, Callee, Expr, FunctionKey, Head, Kind, Scalar, Stmt, StoreKind, TypeKey, UnOp, Var,
};
use crate::opcode::Op;
use crate::print::cells_of;
use crate::program::{FunctionRow, Program, TypeRow};
use crate::{cfg, decode, lift};

mod flows;
pub use flows::{Does, Flow, Origin};

/// Primitive element scalar evidence gathered from `array_get_<scalar>` and `array_set_<scalar>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrayElem {
    /// Only an unsigned store opcode (`array_set_u8`/`u16`/`u32`), which writes signed or unsigned elements of that width.
    Set(Scalar),
    /// A read (`array_get_<scalar>`) or a signed/float store naming a concrete element scalar.
    Read(Scalar),
    /// Conflicting element scalars or a non-scalar array access (`u64`, `ref`, `value`, `slots`).
    Conflict,
}

impl ArrayElem {
    fn join(self, other: ArrayElem) -> ArrayElem {
        let compat = |read: Scalar, set: Scalar| {
            read == set
                || matches!(
                    (read, set),
                    (Scalar::I8, Scalar::U8)
                        | (Scalar::I16, Scalar::U16)
                        | (Scalar::I32 | Scalar::F32, Scalar::U32)
                )
        };
        match (self, other) {
            (ArrayElem::Conflict, _) | (_, ArrayElem::Conflict) => ArrayElem::Conflict,
            (ArrayElem::Read(a), ArrayElem::Read(b)) if a == b => ArrayElem::Read(a),
            (ArrayElem::Set(a), ArrayElem::Set(b)) if a == b => ArrayElem::Set(a),
            (ArrayElem::Read(r), ArrayElem::Set(s)) | (ArrayElem::Set(s), ArrayElem::Read(r))
                if compat(r, s) =>
            {
                ArrayElem::Read(r)
            }
            _ => ArrayElem::Conflict,
        }
    }

    fn scalar(self) -> Option<Scalar> {
        match self {
            ArrayElem::Read(s) | ArrayElem::Set(s) => Some(s),
            ArrayElem::Conflict => None,
        }
    }
}

/// The rows of each type's fields, the truths of its bytes and the objects stored in its references, before they are settled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub fields: BTreeMap<TypeKey, Vec<FieldFacts>>,
    pub truths: BTreeMap<(TypeKey, u32), bool>,
    /// The script types of the objects stored at each offset, by the type the store went through.
    // ⚠ Kept apart from the rows: a type a call is made as lies above the field's type, and the
    // type of an object stored lies below it.
    pub made: BTreeMap<(TypeKey, u32), BTreeSet<TypeKey>>,
    /// Types every object a store at each offset puts is of, by the type the store went through: a type above the object's own, which the settling does not read as `made`.
    pub held: BTreeMap<(TypeKey, u32), BTreeSet<TypeKey>>,
    /// The member-table fields of a type another program defines, until every program is in.
    pub stated: Vec<Stated>,
    /// What the accesses read through a field the settled project types showed, kept apart from the rows.
    // ⚠ Each holds only while every field it went through refers to the type it did: [`refine`]
    // settles them in and checks that again.
    pub chained: Vec<Chained>,
    /// Every way into a reference field the second reading saw, for [`flows::solve`].
    pub flows: Vec<Flow>,
    /// The offsets code no reading lifts may write a reference at, `u32::MAX` for any.
    pub unread: BTreeSet<u32>,
    /// What is reached through parameters, and the fields and parameters calls hand them, as the second reading sees them.
    pub calls: Calls,
    /// Scalar, bool, hash and handle kinds stored from stated-grade sources, by `(base_type, offset)`; `None` on conflict.
    pub stated_signs: BTreeMap<(TypeKey, u32), Option<Kind>>,
    /// 1-byte fields with positive non-bool numeric evidence (signed `i8` load, store of constant > 1 or arithmetic, or load used in arithmetic, ordering, shift, switch, or comparison/bitop with constant > 1), by `(base_type, offset)`.
    pub non_bool: BTreeSet<(TypeKey, u32)>,
    /// Concrete `Kind::Array(...)` evidence from `NewArray` stores and array-typed variables, by `(base_type, offset)`; `None` on conflict or non-array store.
    pub arrays: BTreeMap<(TypeKey, u32), Option<Kind>>,
    /// Primitive scalar array element evidence from `array_get_<scalar>` / `array_set_<scalar>` on field loads, by `(base_type, offset)`.
    pub array_elems: BTreeMap<(TypeKey, u32), ArrayElem>,
    /// 8-byte fields with positive managed heap reference evidence (`StoreKind::Ref` of non-raw values, managed casts, `System.Object` uses), by `(base_type, offset)`.
    pub managed_refs: BTreeSet<(TypeKey, u32)>,
    /// 8-byte fields whose loaded values are raw-dereferenced (`Load`/`Store`/`ByteOffset`/array/raw-ptr intrinsics) or that interact with `void*` (`Kind::Pointer`), by `(base_type, offset)`.
    pub raw_derefed: BTreeSet<(TypeKey, u32)>,
}

/// What code reaches through the parameters a function leaves as they were handed, and what calls hand those parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Calls {
    /// The bytes from what each parameter cell refers to that its function reaches through it.
    pub reach: BTreeMap<(FunctionKey, u32), u64>,
    /// The reference fields of no proved type each parameter cell is handed, by the type the field was loaded through and its offset.
    pub fields: BTreeMap<(FunctionKey, u32), BTreeSet<(TypeKey, u32)>>,
    /// Each parameter cell handed on whole to a parameter cell of another call.
    pub passes: BTreeSet<((FunctionKey, u32), (FunctionKey, u32))>,
    /// The script value types some call hands each parameter cell the address of a local value of.
    pub places: BTreeMap<(FunctionKey, u32), BTreeSet<TypeKey>>,
}

impl Calls {
    fn absorb(&mut self, from: Calls) {
        for (cell, end) in from.reach {
            let held = self.reach.entry(cell).or_default();
            *held = (*held).max(end);
        }
        for (cell, fields) in from.fields {
            self.fields.entry(cell).or_default().extend(fields);
        }
        self.passes.extend(from.passes);
        for (cell, types) in from.places {
            self.places.entry(cell).or_default().extend(types);
        }
    }

    /// The bytes reached through each reference field of no proved type that is handed to a parameter, the parameters it is handed on to included.
    // The parameter's declared type lies above the field's, the call casting nothing: what the
    // function reaches through it, the field's declared type holds.
    fn reached(&self, project: &Project) -> BTreeMap<(TypeKey, u32), u64> {
        let mut reach = self.reach.clone();
        for _ in 0..PASSINGS {
            let mut moved = false;
            for (from, to) in &self.passes {
                let Some(end) = reach.get(to).copied() else {
                    continue;
                };
                let held = reach.entry(*from).or_default();
                if end > *held {
                    *held = end;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        let mut reached: BTreeMap<(TypeKey, u32), u64> = BTreeMap::new();
        for (cell, fields) in &self.fields {
            let Some(end) = reach.get(cell) else {
                continue;
            };
            for (key, offset) in fields {
                let row = FieldFacts {
                    offset: *offset,
                    bytes: 8,
                    kind: Kind::Pointer,
                };
                if let Some(owner) = declarer(&project.types, *key, &row) {
                    let held = reached.entry((owner, *offset)).or_default();
                    *held = (*held).max(*end);
                }
            }
        }
        reached
    }
}

/// The rounds a parameter's reach is handed back along the calls that pass it on, at most.
const PASSINGS: usize = 64;

/// A member table's field whose type is another program's, by the id the stating program gives that type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stated {
    pub owner: TypeKey,
    pub offset: u32,
    pub bytes: u32,
    pub program: u32,
    pub id: u32,
}

/// One field a chain of loads went through: the type it is a field of, its offset, and the type the settled project gave what it refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    pub ty: TypeKey,
    pub offset: u32,
    pub refers: TypeKey,
}

/// What one access shows of a field: a row, whether a byte is a truth, the type of an object stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    Row(TypeKey, FieldFacts),
    Truth((TypeKey, u32), bool),
    Made((TypeKey, u32), TypeKey),
    Held((TypeKey, u32), TypeKey),
}

/// What an access through fields the settled project types showed, with the fields it went through from the base out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chained {
    pub links: Vec<Link>,
    pub fact: Fact,
}

/// The bytes of an object's header: its fields start after them.
const HEADER: u32 = 8;
/// The bit a builtin type's id carries: no program states such a type.
const BUILTIN: u32 = 0x8000_0000;
/// The fields an address may be loaded through, one after another, below a base of known type.
const CHAIN: usize = 8;
/// The times [`refine`] settles what was read through fields before it settles without it.
const ROUNDS: usize = 4;
/// The flags of a type whose values are held in place and never made as objects.
const VALUE: u32 = 0x1C;
/// The `byte_offset`s under one access that are added into its offset.
const NESTED: usize = 8;
/// The types the objects of one field are called as, past which the field holds a reference and no more is said.
const RECEIVERS: usize = 32;

/// The key the receiver's type of the function at `at` waits under, from [`of_program`] until [`of_function`] reads that function.
// ⚠ No type has such a key: a script type's is a 64-bit hash and a builtin's has bit 31 set.
// `of_function` takes the row of the function it reads; `absorb` and `settle` drop any other.
fn waiting(at: u32) -> Option<TypeKey> {
    (at >> 31 == 0).then_some(TypeKey(u64::from(at)))
}

/// Whether `key` is one [`waiting`] makes, and so no type's.
fn waits(key: TypeKey) -> bool {
    key.0 >> 31 == 0
}

/// Adds one row to a type's fields, which are kept by rising offset, unless the type has the row.
fn note(project: &mut Project, key: TypeKey, row: FieldFacts) {
    let rows = project.fields.entry(key).or_default();
    let at = rows.partition_point(|held| held.offset < row.offset);
    let mut here = rows[at..]
        .iter()
        .take_while(|held| held.offset == row.offset);
    let known = here.any(|held| *held == row);
    if !known {
        rows.insert(at, row);
    }
}

/// What a member table's field of the type `of` holds in `bytes` bytes: the value in place, or a reference to an object.
fn declared(of: &TypeRow, bytes: u32) -> Kind {
    let ty = TypeKey(of.name).to_string();
    match (of.flags & VALUE != 0, bytes) {
        (true, _) => Kind::Value {
            ty,
            cells: bytes.div_ceil(8),
        },
        (false, 8) => Kind::Object(ty),
        (false, _) => Kind::Unknown,
    }
}

/// Whether a base type of `row`, among the program's own, holds the function at `at` in a slot: the function is then the base's.
// ponytail: each base type's slots are searched in a row; index them by function if a program's tables make this slow.
fn inherited(program: &Program, row: &TypeRow, at: u32) -> bool {
    let mut base = row.base;
    for _ in 0..MAX_BASES {
        let Some(above) = base.and_then(|id| program.types.get(id as usize)) else {
            return false;
        };
        if above.slots.contains(&Some(at)) {
            return true;
        }
        base = above.base;
    }
    false
}

/// Adds the fields a compiled program's member tables state, its global cells that hold a reference, and the receiver's type of each function one type's virtual slots are the first to hold.
// A type is keyed by its name's hash, as the types a function's code names are. A field's own
// type is kept where it is one of the program's: what another program's type is, a value or an
// object, this program does not say, and [`settle`] looks it up once every program is in.
pub fn of_program(project: &mut Project, program: &Program) {
    // The container's map has a bit a cell, the program's own cells first; a global is named by its byte offset.
    let mapped = program.global_references.len().saturating_mul(8);
    let cells = (program.globals.cells).min(u32::try_from(mapped).unwrap_or(u32::MAX));
    if let Some(info) = project.programs.get_mut(&program.program) {
        for cell in (0..cells).filter(|cell| program.global_is_reference(*cell)) {
            info.globals.insert(cell.saturating_mul(8), Kind::Pointer);
        }
    }

    // A name's hash has an upper half: a row without one is no type the registry keeps.
    let named = |row: &&TypeRow| row.name >> 32 != 0;
    for row in program.types.iter().filter(named) {
        for field in row.fields.iter().filter(|field| field.bytes > 0) {
            let of = field.ty.and_then(|id| program.types.get(id as usize));
            if let (Some(id), None) = (field.ty, of) {
                if id & BUILTIN == 0 {
                    project.rows.stated.push(Stated {
                        owner: TypeKey(row.name),
                        offset: field.offset,
                        bytes: field.bytes,
                        program: program.program,
                        id,
                    });
                }
            }
            let of = of.filter(named);
            let facts = FieldFacts {
                offset: field.offset,
                bytes: field.bytes,
                kind: of.map_or(Kind::Unknown, |of| declared(of, field.bytes)),
            };
            note(project, TypeKey(row.name), facts);
        }
    }

    // The one type that holds each function in a slot none of its base types holds it in; `None` once two types do.
    let mut first: BTreeMap<u32, Option<usize>> = BTreeMap::new();
    for (id, row) in program.types.iter().enumerate() {
        for at in row.slots.iter().flatten() {
            if !inherited(program, row, *at) {
                let held = first.entry(*at).or_insert(Some(id));
                if *held != Some(id) {
                    *held = None;
                }
            }
        }
    }
    for (at, held) in first {
        let row = held.and_then(|id| program.types.get(id)).filter(named);
        let (Some(row), Some(key)) = (row, waiting(at)) else {
            continue;
        };
        // ⚠ A value type's method takes a pointer to the value, whose fields do not lie where an object's do.
        if row.flags & VALUE == 0 && program.function(at).is_some() {
            let receiver = FieldFacts {
                offset: 0,
                bytes: 0,
                kind: Kind::Object(TypeKey(row.name).to_string()),
            };
            project.fields.insert(key, vec![receiver]);
        }
    }
}

/// How a function sets its variables and what the addresses it takes may reach.
#[derive(Default)]
struct Sets {
    /// Each variable assigned by name: the one type of the objects made into it, `None` where it is given anything else.
    made: BTreeMap<Var, Option<TypeKey>>,
    frame: Frame,
}

impl Sets {
    // ⚠ An address the function only loads or stores its own cell through reaches no other
    // variable: such a store is an assignment of the variable, and no address taken.
    fn of(f: &cfg::Function, project: Option<&Project>) -> Sets {
        let mut sets = Sets::default();
        let mut reached = Reached::default();
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Assign {
                        target,
                        value: Expr::NewObject(ty),
                    } => sets.give(*target, TypeKey::of(ty).filter(|key| !waits(*key))),
                    other => {
                        for target in other.targets() {
                            sets.give(*target, None);
                        }
                    }
                }
                if let Some(var) = own_cell_store(stmt) {
                    sets.give(var, None);
                }
                reached.stmt(stmt, &f.head, project);
            }
            if let Some(e) = block.term.expr() {
                reached.expr(e, &f.head, project);
            }
        }
        sets.frame = reached.finish();
        sets
    }

    fn give(&mut self, var: Var, ty: Option<TypeKey>) {
        let held = self.made.entry(var).or_insert(ty);
        if *held != ty {
            *held = None;
        }
    }

    /// The variables that hold an object of one known type wherever they are read.
    // ⚠ A variable an address the function takes may reach may be written through that address:
    // what is assigned to it by name then proves nothing.
    fn bases(&self, receiver: Option<TypeKey>) -> BTreeMap<Var, TypeKey> {
        let mut bases = BTreeMap::new();
        for (var, ty) in &self.made {
            let reached = match var {
                Var::Local(_) | Var::Value { .. } | Var::Stack { .. } => self.frame.reaches(*var),
                // A caller sets a parameter, and any code a global.
                Var::Param(_) | Var::Global { .. } => true,
            };
            if let (false, Some(ty)) = (reached, ty) {
                bases.insert(*var, *ty);
            }
        }
        // The receiver is its type's object only while the function leaves it as it was passed.
        let receiver = receiver.filter(|_| {
            let this = Var::Param(0);
            !self.made.contains_key(&this) && !self.frame.reaches(this)
        });
        if let Some(owner) = receiver {
            bases.insert(Var::Param(0), owner);
        }
        bases
    }
}

/// The addresses one function takes, as they are read: each variable's, and how far each may reach.
#[derive(Default)]
pub(crate) struct Reached {
    /// Each variable whose address is taken: how often, and how often only to reach its own cell or to be handed to a function whose reach the project bounds.
    taken: BTreeMap<Var, (u32, u32)>,
    /// Each address handed to such a function: the variable, the cell of it the address is of, and the cells from there the function may touch.
    spans: Vec<(Var, u32, u32)>,
    /// Whether an address handed whole to a native reaches nothing: so where only what holds a reference is asked of, since a native writes the engine's values and never a script's reference.
    natives: bool,
}

impl Reached {
    /// Notes the addresses a statement takes, and a store through a variable's own address.
    pub(crate) fn stmt(&mut self, s: &Stmt, head: &Head, project: Option<&Project>) {
        self.own_store(s);
        s.each_expr(&mut |top| self.expr(top, head, project));
    }

    /// Notes a store, a clear or a step that reaches a variable's own cell through its address, and no other.
    pub(crate) fn own_store(&mut self, s: &Stmt) {
        if let Some(var) = own_cell_store(s) {
            self.taken.entry(var).or_default().1 += 1;
        }
    }

    /// Notes the addresses `top` takes; `project` is a settled project, whose reach table bounds an address handed whole to a function, or `None`, where any address handed on may reach anything.
    pub(crate) fn expr(&mut self, top: &Expr, head: &Head, project: Option<&Project>) {
        let Reached {
            taken,
            spans,
            natives,
        } = self;
        let mut handed: BTreeMap<*const Expr, u32> = BTreeMap::new();
        let mut native: BTreeSet<*const Expr> = BTreeSet::new();
        top.walk(&mut |e| match e {
            Expr::Call { callee, args, .. } => {
                if let (true, Callee::Native { .. }) = (*natives, callee) {
                    native.extend(args.iter().map(std::ptr::from_ref));
                }
                if let Some(project) = project {
                    handed.extend(handed_on(project, head, callee, args));
                }
            }
            Expr::AddrOf { var, cell } => {
                let held = taken.entry(*var).or_default();
                held.0 += 1;
                if native.contains(&std::ptr::from_ref(e)) {
                    held.1 += 1;
                } else if let Some(bytes) = handed.get(&std::ptr::from_ref(e)) {
                    held.1 += 1;
                    spans.push((*var, *cell, bytes.div_ceil(8)));
                }
            }
            Expr::Load { ty, addr, offset } => {
                if let Some(var) = own_cell(addr, *offset, ty.bytes()) {
                    taken.entry(var).or_default().1 += 1;
                }
            }
            _ => {}
        });
    }

    /// What the addresses noted may reach.
    pub(crate) fn finish(self) -> Frame {
        let mut frame = Frame::default();
        let low = |held: Option<u32>, n: u32| Some(held.map_or(n, |low| low.min(n)));
        for (var, (all, accounted)) in &self.taken {
            if all <= accounted {
                continue;
            }
            match *var {
                Var::Local(n) => frame.locals = low(frame.locals, n),
                Var::Param(n) => frame.params = low(frame.params, n),
                Var::Value { .. } | Var::Stack { .. } => {
                    frame.others.insert(*var);
                }
                Var::Global { .. } => {}
            }
        }
        let (mut locals, mut params) = (Vec::new(), Vec::new());
        for (var, cell, cells) in self.spans {
            let span = |n: u32| {
                let first = u64::from(n) + u64::from(cell);
                (first, first + u64::from(cells))
            };
            match var {
                _ if cells == 0 => {}
                Var::Local(n) => locals.push(span(n)),
                Var::Param(n) => params.push(span(n)),
                Var::Value { .. } | Var::Stack { .. } => {
                    frame.others.insert(var);
                }
                Var::Global { .. } => {}
            }
        }
        frame.local_spans = merged(locals);
        frame.param_spans = merged(params);
        frame
    }
}

/// The cells of a function's frame its addresses may reach.
#[derive(Default)]
pub(crate) struct Frame {
    /// The lowest local, and the lowest parameter, an address that may reach anything from it is taken of.
    locals: Option<u32>,
    params: Option<u32>,
    /// The temporaries an address of which is taken other than to reach their own cell.
    others: BTreeSet<Var>,
    /// The cells, first and past the last, a bounded address may touch, apart and by rising cell.
    local_spans: Vec<(u64, u64)>,
    param_spans: Vec<(u64, u64)>,
}

impl Frame {
    /// Whether an address the function takes may reach `var`, so that it may change otherwise than by its name.
    pub(crate) fn reaches(&self, var: Var) -> bool {
        match var {
            Var::Local(n) => {
                self.locals.is_some_and(|low| n >= low) || within(&self.local_spans, n)
            }
            Var::Param(n) => {
                self.params.is_some_and(|low| n >= low) || within(&self.param_spans, n)
            }
            Var::Value { .. } | Var::Stack { .. } => self.others.contains(&var),
            Var::Global { .. } => true,
        }
    }
}

/// `spans` by rising first cell, each overlapping or touching run made one.
fn merged(mut spans: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    spans.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(spans.len());
    for (first, end) in spans {
        match out.last_mut() {
            Some(last) if first <= last.1 => last.1 = last.1.max(end),
            _ => out.push((first, end)),
        }
    }
    out
}

/// Whether cell `n` lies in one of `spans`, which are apart and by rising first cell.
fn within(spans: &[(u64, u64)], n: u32) -> bool {
    let n = u64::from(n);
    let at = spans.partition_point(|(first, _)| *first <= n);
    (at.checked_sub(1).and_then(|at| spans.get(at))).is_some_and(|(_, end)| *end > n)
}

/// Each argument of a call that is an address handed whole to a function of a program, with the bytes from it the function may touch, where the project bounds them.
// ⚠ An argument is placed at its cell of the callee's parameters only while every argument before
// it states its cells; past one that does not, no address is bounded.
fn handed_on(
    project: &Project,
    head: &Head,
    callee: &Callee,
    args: &[Expr],
) -> Vec<(*const Expr, u32)> {
    let Some(to) = signatures::key_of(head.program, callee) else {
        return Vec::new();
    };
    let mut handed = Vec::new();
    let mut at = Some(0u32);
    for arg in args {
        let Some(cell) = at else {
            break;
        };
        // ⚠ Only an address nothing keeps past the call: one kept may be written through later.
        if let Expr::AddrOf { .. } = arg {
            let bytes = project
                .reach(to, cell)
                .filter(|bytes| *bytes != reach::UNBOUNDED);
            let dies = project.address_dies(to, cell) == Some(true);
            if let (Some(bytes), true) = (bytes, dies) {
                handed.push((std::ptr::from_ref(arg), bytes));
            }
        }
        at = cells_of(arg, head).and_then(|cells| cell.checked_add(cells));
    }
    handed
}

/// The calls, casts and fields one origin is read through at most.
const MAX_ORIGIN_DEPTH: u32 = 16;

/// `addr` under every move of it.
fn unmoved(addr: &Expr) -> &Expr {
    let mut at = addr;
    while let Expr::ByteOffset { addr, .. } = at {
        at = &**addr;
    }
    at
}

/// The intrinsic that gives the address of an array's element from the array and the index.
const ELEMENT: &str = "array_element_address";

/// The script value type whose values an array of kind `kind` holds in place, where the project holds that type.
pub(crate) fn element_of(project: &Project, kind: &Kind) -> Option<TypeKey> {
    let Kind::Array(of) = kind else {
        return None;
    };
    let Kind::Value { ty, .. } = &**of else {
        return None;
    };
    let key = TypeKey::of_name(ty).filter(|key| key.builtin().is_none() && !waits(*key))?;
    let facts = project.types.get(&key)?;
    facts.is_value().then_some(key)
}

/// The variable `addr` is the address of an element of, where `addr` is `array_element_address(array, index)` of a variable.
pub(crate) fn element_array(addr: &Expr) -> Option<Var> {
    let Expr::Call {
        callee: Callee::Intrinsic { name, .. },
        args,
        ..
    } = addr
    else {
        return None;
    };
    match args.as_slice() {
        [Expr::Var(array), _] if name == ELEMENT => Some(*array),
        _ => None,
    }
}

/// Whether `bytes` bytes at `offset` of a value of the type `ty` lie in it and are fewer than all of it.
// ⚠ All of an element is the element itself, never a field of it: the value of an enum is one.
pub(crate) fn within_element(project: &Project, ty: TypeKey, offset: u32, bytes: u32) -> bool {
    let Some(facts) = project.types.get(&ty) else {
        return false;
    };
    let end = u64::from(offset) + u64::from(bytes);
    bytes > 0 && bytes < facts.byte_size && end <= u64::from(facts.byte_size)
}

/// The script type `kind` refers to an object of, where the project holds that type and it is no value type.
pub(crate) fn object_of(project: &Project, kind: &Kind) -> Option<TypeKey> {
    let Kind::Object(name) = kind else {
        return None;
    };
    let key = TypeKey::of_name(name).filter(|key| key.builtin().is_none() && !waits(*key))?;
    let facts = project.types.get(&key)?;
    (!facts.is_value()).then_some(key)
}

/// The variable whose own cell an access of `bytes` bytes at `offset` through `addr` reaches, where `addr` is its address and the access stays in that cell.
pub(crate) fn own_cell(addr: &Expr, offset: u32, bytes: u32) -> Option<Var> {
    let Expr::AddrOf { var, cell: 0 } = addr else {
        return None;
    };
    (u64::from(offset) + u64::from(bytes) <= 8).then_some(*var)
}

/// The variable whose own cell a store, a clear or a step reaches through its address, and no other.
pub(crate) fn own_cell_store(s: &Stmt) -> Option<Var> {
    match s {
        Stmt::Store {
            kind, addr, offset, ..
        } => own_cell(addr, *offset, kind.bytes()),
        Stmt::ZeroBytes { addr, bytes } => own_cell(addr, 0, *bytes),
        Stmt::StepI32 { addr, offset, .. } => own_cell(addr, *offset, 4),
        _ => None,
    }
}

/// The kind several bytes read or written whole are: a value held in place where they are more than a cell.
fn whole(bytes: u32) -> Kind {
    match bytes > 8 {
        true => Kind::Aggregate(bytes.div_ceil(8)),
        false => Kind::Unknown,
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

/// Whether `e` is the constant zero.
fn is_zero(e: &Expr) -> bool {
    matches!(e, Expr::Const(c) if c.bits == 0)
}

/// The sign a conversion of 32 bits to a wider integer or to a float reads them under: each sign has an instruction of its own.
fn converted(name: &str) -> Option<Kind> {
    match name {
        "i32_to_i64" | "i32_to_f32" | "i32_to_f64" => Some(Kind::I32),
        "u32_to_u64" | "u32_to_f32" | "u32_to_f64" => Some(Kind::U32),
        _ => None,
    }
}

/// The script type of object a settled `project` gives the reference at `offset` of a `ty`, its own field or a base type's.
fn refers(project: &Project, ty: TypeKey, offset: u32) -> Option<TypeKey> {
    let field = project.field(ty, offset).filter(|field| field.bytes == 8)?;
    object_of(project, &field.kind)
}

/// A class every object `origin` is made of is of, in `function`, as a settled `project` proves it: an object made or a variable typed, a call's result, a parameter, a field of an object of a known type.
fn held_type(project: &Project, function: &FunctionKey, origin: &Origin) -> Option<TypeKey> {
    let class = |kind: &Kind| object_of(project, kind).filter(|key| !waits(*key));
    match origin {
        Origin::Typed(key) => class(&Kind::Object(key.to_string())),
        Origin::Result(key) => {
            let held = project.signatures.get(key);
            let held = held.filter(|held| signatures::settled(held) && held.returns == 1)?;
            class(&held.result)
        }
        Origin::Param(cell) => {
            let member = project.members.get(function).filter(|m| !m.is_static);
            if let (0, Some(member)) = (*cell, member) {
                return class(&Kind::Object(member.owner.to_string()));
            }
            let held = project.signatures.get(function)?;
            let param = held.params.get(signatures::param_at(held, *cell)?)?;
            (param.cells == 1).then(|| class(&param.kind)).flatten()
        }
        Origin::Field(of, offset) => {
            let Origin::Typed(base) = &**of else {
                return None;
            };
            let field = project
                .field(*base, *offset)
                .filter(|field| field.bytes == 8)?;
            class(&field.kind)
        }
        _ => None,
    }
}

/// The type a fact read through a reference field of no proved type is kept under: no type has this key, and no function's receiver waits under it.
const UNTYPED: TypeKey = TypeKey(0x7FFF_FFFF);

/// Whether the field at `offset` of `ty` is, in a settled `project`, a reference of no proved type.
fn untyped_reference(project: &Project, ty: TypeKey, offset: u32) -> bool {
    let field = project.field(ty, offset);
    field.is_some_and(|field| field.bytes == 8 && field.kind == Kind::Pointer)
}

/// Whether the field a chain went through refers, in a settled `project`, to the type it did when the chain was read, or to one derived from it.
fn holds(project: &Project, link: &Link) -> bool {
    refers(project, link.ty, link.offset).is_some_and(|now| project.is_a(now, link.refers))
}

/// Which of `chained` every field it went through still holds for in a settled `project`.
fn holding(project: &Project, chained: &[Chained]) -> Vec<bool> {
    // Many accesses go through one field: each is looked up once.
    let mut known: BTreeMap<Link, bool> = BTreeMap::new();
    let mut held = Vec::with_capacity(chained.len());
    for seen in chained {
        let mut all = true;
        for link in &seen.links {
            let ok = *known.entry(*link).or_insert_with(|| holds(project, link));
            if !ok {
                all = false;
                break;
            }
        }
        held.push(all);
    }
    held
}

/// `e` under the casts around it.
fn uncast(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Cast { e: inner, .. } = e {
        e = &**inner;
    }
    e
}

/// Whether `e` (under casts) is a constant other than 0 or 1, or is a float.
fn is_non_bool_const(e: &Expr) -> bool {
    matches!(uncast(e), Expr::Const(c) if c.bits > 1 || c.kind.is_float())
}

/// Whether `e` (under casts) carries positive non-bool numeric evidence when stored into a byte.
fn is_non_bool_expr(e: &Expr) -> bool {
    match uncast(e) {
        Expr::Const(c) => c.bits > 1 || c.kind.is_float(),
        Expr::Binary { op, .. } => matches!(
            op,
            BinOp::Add
                | BinOp::Sub
                | BinOp::Mul
                | BinOp::Div
                | BinOp::Rem
                | BinOp::Shl
                | BinOp::Shr
        ),
        Expr::Unary {
            op: UnOp::Neg | UnOp::BitNot,
            ..
        } => true,
        _ => false,
    }
}

/// The parameters a call passes, where the settled project states them: by the callee's settled signature, or for a slot's call by what its whole line agrees on.
fn parameters_of<'p>(program: u32, callee: &Callee, project: &'p Project) -> Option<&'p [Param]> {
    if let Callee::Virtual { ty, slot, .. } = callee {
        return project.slot_parameters(TypeKey::of_name(ty)?, *slot);
    }
    let held = project
        .signatures
        .get(&signatures::key_of(program, callee)?)?;
    signatures::settled(held).then_some(held.params.as_slice())
}

/// The parameter in `params` that starts at parameter cell `cell`.
fn param_at_slice(params: &[Param], cell: u32) -> Option<&Param> {
    let mut at = 0u32;
    for param in params {
        if at == cell && param.cells > 0 {
            return Some(param);
        }
        at = at.checked_add(param.cells)?;
        if at > cell {
            return None;
        }
    }
    None
}

/// Collects the load pointer of `e` (under casts), recursing into `Select` arms.
fn collect_tested(e: &Expr, depth: u32, marks: &mut Vec<*const Expr>) {
    if depth > MAX_ORIGIN_DEPTH {
        return;
    }
    match uncast(e) {
        e @ Expr::Load { .. } => marks.push(std::ptr::from_ref(e)),
        Expr::Select { then, els, .. } => {
            collect_tested(then, depth + 1, marks);
            collect_tested(els, depth + 1, marks);
        }
        _ => {}
    }
}

/// The .NET delegate base type name.
const DELEGATE: &str = "System.Delegate";
/// The .NET root reference type name.
const OBJECT: &str = "System.Object";

/// Whether `name` (resolved through `names` when available) names `System.Delegate` or `System.MulticastDelegate`.
fn is_delegate_type_name(name: &str, names: Option<&crate::Names>) -> bool {
    let resolved = names.and_then(|n| n.listed_type(name)).unwrap_or(name);
    matches!(resolved, "System.Delegate" | "System.MulticastDelegate")
}

/// How a builtin method on `System.Delegate` types its arguments and return value.
enum DelegateBuiltin {
    /// `Combine` / `Remove` / `RemoveAll`: returns delegate; with 2 args, both args are delegates.
    CombineOrRemove,
    /// `CreateDelegate`: returns delegate.
    ReturnsDelegate,
    /// `Ctor` / `Invoke` / `DynamicInvoke` / `GetInvocationList` / `Clone` / getters: arg 0 is delegate.
    FirstArg,
    /// `op_Equality` / `op_Inequality`: with 2 args, both args are delegates.
    BothArgs,
}

/// Recognizes builtin method paths on `System.Delegate` / `System.MulticastDelegate`.
fn delegate_builtin(path: &str) -> Option<DelegateBuiltin> {
    let mut parts = path.rsplit('.');
    let method = parts.next()?;
    let ty = parts.next()?;
    if !matches!(ty, "Delegate" | "MulticastDelegate") {
        return None;
    }
    match method {
        "Combine" | "Remove" | "RemoveAll" => Some(DelegateBuiltin::CombineOrRemove),
        "CreateDelegate" => Some(DelegateBuiltin::ReturnsDelegate),
        "Ctor"
        | "Invoke"
        | "DynamicInvoke"
        | "GetInvocationList"
        | "Clone"
        | "get_HasSingleTarget"
        | "get_Target"
        | "get_Method" => Some(DelegateBuiltin::FirstArg),
        "op_Equality" | "op_Inequality" => Some(DelegateBuiltin::BothArgs),
        _ => None,
    }
}

/// The primitive element scalar an array intrinsic reads or writes, excluding 64-bit integer
/// accesses (`i64` / `u64`) which also serve reference arrays. Returns `(scalar, is_set)`.
fn array_scalar(name: &str) -> Option<(Scalar, bool)> {
    let (rest, is_set) = match name.strip_prefix("array_get_") {
        Some(rest) => (rest, false),
        None => (name.strip_prefix("array_set_")?, true),
    };
    let scalar = Scalar::from_name(rest)?;
    match scalar {
        Scalar::I8
        | Scalar::U8
        | Scalar::I16
        | Scalar::U16
        | Scalar::I32
        | Scalar::U32
        | Scalar::F32
        | Scalar::F64 => Some((scalar, is_set)),
        Scalar::I64 | Scalar::U64 => None,
    }
}

/// The concrete `Kind::Array(...)` created by `Expr::NewArray { ty, .. }`, matching `passes::types`.
fn new_array_kind(ty: &crate::ir::VmType, project: Option<&Project>) -> Option<Kind> {
    if ty.name.is_empty() {
        return None;
    }
    if let Some(key) = TypeKey::of(ty) {
        if waits(key) {
            return None;
        }
        if project.is_some_and(|p| p.types.get(&key).is_some_and(|f| f.parameters > 0)) {
            return None;
        }
    }
    let element = match ty.flags & VALUE != 0 {
        true => Kind::Value {
            ty: ty.name.clone(),
            cells: ty.byte_size.div_ceil(8).max(1),
        },
        false => Kind::Object(ty.name.clone()),
    };
    Some(Kind::Array(Box::new(element)))
}

/// Merges one concrete array observation for a field; conflicting kinds or `None` poison to `None`.
fn note_array(
    map: &mut BTreeMap<(TypeKey, u32), Option<Kind>>,
    place: (TypeKey, u32),
    kind: Option<Kind>,
) {
    match map.get_mut(&place) {
        None => {
            map.insert(place, kind);
        }
        Some(slot @ Some(_)) if *slot != kind => *slot = None,
        Some(_) => {}
    }
}

/// Merges one primitive array element observation for a field.
fn note_array_elem(
    map: &mut BTreeMap<(TypeKey, u32), ArrayElem>,
    place: (TypeKey, u32),
    elem: ArrayElem,
) {
    map.entry(place)
        .and_modify(|held| *held = held.join(elem))
        .or_insert(elem);
}

/// Peels 64-bit casts and source sugar off `e`.
fn peel_ref(mut e: &Expr) -> &Expr {
    for _ in 0..MAX_ORIGIN_DEPTH {
        match e {
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => e = inner,
            _ => break,
        }
    }
    e
}

/// One reading of a function for the fields its accesses show.
struct Seen<'a> {
    bases: &'a BTreeMap<Var, TypeKey>,
    /// The variables that hold a script value type in place on the stack (reached via `AddrOf`), in a second reading; their types are among `values`.
    value_locals: &'a BTreeMap<Var, TypeKey>,
    /// The variables that hold an array of values of a script value type, in a second reading, with that type; its type is among `values`.
    elements: &'a BTreeMap<Var, TypeKey>,
    /// The settled project of a second reading, whose fields of object types a base's loads go through; `None` in the first.
    project: Option<&'a Project>,
    /// Optional names table for resolving builtin delegate/native names.
    names: Option<&'a crate::Names>,
    /// The types among the bases' that are held in place: a base of one points at the value's first byte, where its first field lies.
    values: &'a BTreeSet<TypeKey>,
    head: &'a Head,
    rows: Vec<(TypeKey, FieldFacts)>,
    /// Each byte accessed through a base, and whether every such access was of a truth.
    truths: Vec<((TypeKey, u32), bool)>,
    /// The loads that stand where only whether they are zero is read, or that a `bool` keeps.
    tested: BTreeSet<*const Expr>,
    /// 1-byte fields with positive non-bool numeric evidence.
    non_bool: Vec<(TypeKey, u32)>,
    /// Each reference field stored an object of a script type through a base: the base's type, the offset, the object's type.
    made: Vec<(TypeKey, u32, TypeKey)>,
    /// What the stores seen put, where a type every object put is of is proved: a part's `Rows::held`.
    held: Vec<(TypeKey, u32, TypeKey)>,
    /// What the accesses through fields the settled project types showed.
    chained: Vec<Chained>,
    /// Each way into a reference field, in a second reading.
    flows: Vec<Flow>,
    /// The parameters the function leaves as they were handed, in a second reading.
    unchanged: BTreeSet<u32>,
    /// What each variable only its assignments write is made of, in a second reading; `None` where it may be anything.
    vars: BTreeMap<Var, Option<Vec<Origin>>>,
    /// The variables the kinds pass types as an array of a script type, which no address of the frame reaches, in a second reading.
    arrays: BTreeMap<Var, Origin>,
    /// The variables the kinds pass types as an object that only addresses handed to natives reach, in a second reading.
    objects: BTreeMap<Var, TypeKey>,
    /// Each variable assigned once, a load of eight bytes through a base of known type: the base and the offset, in a second reading.
    copies: BTreeMap<Var, (Var, u32)>,
    /// What the function reaches through and hands on of its parameters, in a second reading.
    calls: Calls,
    /// Builtin type ids structurally proved to be `System.Delegate` in this function.
    delegate_builtins: BTreeSet<u32>,
    /// Variables proved to hold a `System.Delegate` (or null) in this function.
    delegates: BTreeSet<Var>,
    /// Variables holding a single concrete `Kind::Array(...)` (or null) in this function.
    made_arrays: BTreeMap<Var, Kind>,
    /// Single-assignment variables assigned an 8-byte load of `(base_ty, offset)`.
    single_field_loads: BTreeMap<Var, (TypeKey, u32)>,
    /// All 8-byte `(base_ty, offset)` field loads flowing into each variable (for `raw_derefed`).
    field_loads: BTreeMap<Var, Vec<(TypeKey, u32)>>,
    /// Concrete `Kind::Array(...)` observations for fields; `None` poisons the field.
    field_arrays: Vec<((TypeKey, u32), Option<Kind>)>,
    /// Primitive scalar array element observations for fields.
    field_array_elems: Vec<((TypeKey, u32), ArrayElem)>,
    /// 8-byte fields with positive managed heap reference evidence.
    managed_refs: Vec<(TypeKey, u32)>,
    /// 8-byte fields raw-dereferenced or interacting with `Kind::Pointer`.
    raw_derefed: Vec<(TypeKey, u32)>,
}

impl Seen<'_> {
    /// What `e` is made of, as far as a reference: `None` where it may be anything, empty where it is null alone.
    fn origins(&self, e: &Expr, depth: u32) -> Option<Vec<Origin>> {
        if depth > MAX_ORIGIN_DEPTH {
            return None;
        }
        let d = depth + 1;
        let script = |key: Option<TypeKey>| {
            let key = key.filter(|key| key.builtin().is_none() && !waits(*key))?;
            Some(vec![Origin::Typed(key)])
        };
        match e {
            Expr::Const(c) if c.bits == 0 => Some(Vec::new()),
            Expr::Sugar { e: inner, .. }
            | Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e: inner,
            } => self.origins(inner, d),
            Expr::NewObject(ty) => script(TypeKey::of(ty)),
            Expr::NewArray { ty, .. } => {
                let key = TypeKey::of(ty).filter(|key| key.builtin().is_none() && !waits(*key))?;
                let cells = match ty.flags & VALUE != 0 {
                    true => ty.byte_size.div_ceil(8).max(1),
                    false => 0,
                };
                Some(vec![Origin::Array(key, cells)])
            }
            Expr::Var(var) => {
                if let Some(key) = self.bases.get(var) {
                    return script(Some(*key));
                }
                if let Some(key) = self.objects.get(var) {
                    return script(Some(*key));
                }
                if let Some(array) = self.arrays.get(var) {
                    return Some(vec![array.clone()]);
                }
                match var {
                    Var::Param(n) if self.unchanged.contains(n) => Some(vec![Origin::Param(*n)]),
                    _ => self.vars.get(var).cloned().flatten(),
                }
            }
            Expr::Select { then, els, .. } => {
                let mut both = self.origins(then, d)?;
                for origin in self.origins(els, d)? {
                    if !both.contains(&origin) {
                        both.push(origin);
                    }
                }
                (both.len() <= flows::UNION).then_some(both)
            }
            Expr::Call {
                callee,
                returns: None | Some(1),
                args,
            } => match (signatures::key_of(self.head.program, callee), callee) {
                (Some(key), _) => Some(vec![Origin::Result(key)]),
                (None, Callee::Virtual { ty, slot, .. }) => {
                    let project = self.project?;
                    let kind = project.slot_result(TypeKey::of_name(ty)?, *slot)?;
                    script(object_of(project, kind))
                }
                (None, Callee::Intrinsic { name, .. }) if name == "array_get_u64" => {
                    let [array, _] = args.as_slice() else {
                        return None;
                    };
                    let mut held = Vec::new();
                    for of in self.origins(array, d)? {
                        if of.depth() >= flows::CHAIN {
                            return None;
                        }
                        held.push(Origin::Element(Box::new(of)));
                    }
                    Some(held)
                }
                (None, Callee::Intrinsic { name, .. }) => {
                    let ty = ["try_cast<", "cast<"]
                        .iter()
                        .find_map(|stem| name.strip_prefix(stem))
                        .and_then(|ty| ty.strip_suffix('>'));
                    script(ty.and_then(TypeKey::of_name))
                }
                _ => None,
            },
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr,
                offset,
            } => {
                if in_place(addr) {
                    return None;
                }
                let at = folded(addr, *offset);
                if at == u32::MAX {
                    return None;
                }
                let mut fields = Vec::new();
                for of in self.origins(unmoved(addr), d)? {
                    if of.depth() >= flows::CHAIN {
                        return None;
                    }
                    fields.push(Origin::Field(Box::new(of), at));
                }
                Some(fields)
            }
            _ => None,
        }
    }

    /// Notes a way into the field at `offset` from `addr`, in a second reading: one for each thing the base may be made of.
    // ⚠ An address of a variable or of an element is a place a value lies in, which no object does.
    fn flow(&mut self, addr: &Expr, offset: u32, does: Does) {
        if self.project.is_none() || in_place(addr) {
            return;
        }
        let function = FunctionKey::new(self.head.program, self.head.at);
        let offset = folded(addr, offset);
        let bases = self
            .origins(unmoved(addr), 0)
            .unwrap_or_else(|| vec![Origin::Any]);
        for base in bases {
            self.flows.push(Flow {
                function,
                base,
                offset,
                does: does.clone(),
            });
        }
    }

    /// Notes each address moved from a base that `stmt`, where given, and `tops` do more with than load or store through: what is handed on may be written through.
    fn lends(&mut self, stmt: Option<&Stmt>, tops: &[&Expr]) {
        if self.project.is_none() {
            return;
        }
        for e in lent(stmt, tops) {
            self.flow(e, 0, Does::Lend);
        }
    }

    /// Notes a reference store at `offset` from `addr` in a second reading, with what the value is made of.
    fn reference_store(&mut self, addr: &Expr, offset: u32, value: &Expr) {
        if self.project.is_some() {
            let put = self.origins(value, 0);
            if let Some((key, at)) = self.value_local_place(addr, offset, 8) {
                let function = FunctionKey::new(self.head.program, self.head.at);
                self.flows.push(Flow {
                    function,
                    base: Origin::Typed(key),
                    offset: at,
                    does: Does::Store(put),
                });
            } else {
                self.flow(addr, offset, Does::Store(put));
            }
        }
    }

    /// Notes a store of `bytes` bytes at `offset` from `addr` that is no reference store and may lie over a reference.
    fn covering_store(&mut self, addr: &Expr, offset: u32, bytes: u32) {
        if bytes > 0 {
            self.flow(addr, offset, Does::Cover(bytes));
        }
    }

    /// The script value type and byte offset reached directly through `AddrOf` of a stack value local (under constant `ByteOffset`s), where the access lies within that value's bytes and is not a whole-value copy.
    fn value_local_place(&self, addr: &Expr, offset: u32, bytes: u32) -> Option<(TypeKey, u32)> {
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
        let key = *self.value_locals.get(var)?;
        let at = cell.checked_mul(8)?.checked_add(offset)?;
        let facts = self.project?.types.get(&key)?;
        let end = u64::from(at) + u64::from(bytes);
        let fits = bytes > 0
            && end <= u64::from(facts.byte_size)
            && (bytes < facts.byte_size || (bytes == 8 && at == 0));
        fits.then_some((key, at))
    }

    /// The type and the offset in it that an access of `bytes` bytes at `offset` from `addr` reaches, the fields loaded on the way, and whether it is a part of an array's element or a stack value local, where `addr` is a base of known type moved by constants, a reference loaded through fields the settled project types, or the address of such an element or value local.
    fn place(
        &self,
        addr: &Expr,
        offset: u32,
        bytes: u32,
    ) -> Option<(TypeKey, u32, Vec<Link>, bool)> {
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
        if let Some(array) = element_array(addr) {
            let key = *self.elements.get(&array)?;
            let part = within_element(self.project?, key, offset, bytes);
            return part.then_some((key, offset, Vec::new(), true));
        }
        // The offsets `addr` is loaded through, the last load first.
        let mut through: Vec<u32> = Vec::new();
        let mut key = loop {
            match addr {
                Expr::Var(var) => {
                    // ⚠ A copy of a field read through a base of known type, assigned once, is that field.
                    break match (self.bases.get(var), self.copies.get(var)) {
                        (Some(key), _) => *key,
                        (None, Some((base, at))) if through.len() < CHAIN => {
                            through.push(*at);
                            *self.bases.get(base)?
                        }
                        _ => return None,
                    };
                }
                Expr::AddrOf { var, cell } => {
                    let key = *self.value_locals.get(var)?;
                    let facts = self.project?.types.get(&key)?;
                    if through.is_empty() {
                        let at = cell.checked_mul(8)?.checked_add(offset)?;
                        let end = u64::from(at) + u64::from(bytes);
                        let fits = bytes > 0
                            && end <= u64::from(facts.byte_size)
                            && (bytes < facts.byte_size || (bytes == 8 && at == 0));
                        return fits.then_some((key, at, Vec::new(), true));
                    }
                    let first = through.last_mut()?;
                    *first = cell.checked_mul(8)?.checked_add(*first)?;
                    if u64::from(*first) + 8 > u64::from(facts.byte_size) {
                        return None;
                    }
                    break key;
                }
                Expr::Load {
                    ty: Scalar::U64 | Scalar::I64,
                    addr: under,
                    offset: at,
                } if self.project.is_some() && through.len() < CHAIN => {
                    through.push(*at);
                    addr = &**under;
                }
                _ => return None,
            }
        };
        let mut links = Vec::with_capacity(through.len());
        for (n, at) in through.iter().rev().enumerate() {
            let project = self.project?;
            let last = n + 1 == through.len();
            // ⚠ The last field loaded may be a reference of no proved type: what is reached
            // through it is kept under no type until the field is typed.
            let to = match refers(project, key, *at) {
                Some(to) => to,
                None if last && untyped_reference(project, key, *at) => UNTYPED,
                None => return None,
            };
            links.push(Link {
                ty: key,
                offset: *at,
                refers: to,
            });
            key = to;
        }
        Some((key, offset, links, false))
    }

    /// Keeps what one access showed: with the rows where it went through no field, apart where it did.
    fn keep(&mut self, links: Vec<Link>, fact: Fact) {
        if !links.is_empty() {
            self.chained.push(Chained { links, fact });
            return;
        }
        match fact {
            Fact::Row(key, row) => self.rows.push((key, row)),
            Fact::Truth(place, truth) => self.truths.push((place, truth)),
            Fact::Made((key, offset), ty) => self.made.push((key, offset, ty)),
            Fact::Held((key, offset), ty) => self.held.push((key, offset, ty)),
        }
    }

    /// The offset the fields of a base of type `key` start at: an object's after its header, a value's at its first byte.
    fn start(&self, key: TypeKey) -> u32 {
        match self.values.contains(&key) {
            true => 0,
            false => HEADER,
        }
    }

    /// Notes whether an access of the one byte at `offset` from `addr` is of a truth, where that is a field of a base of known type.
    fn truth(&mut self, addr: &Expr, offset: u32, truth: bool) {
        if let Some((key, offset, links, _)) = self.place(addr, offset, 1) {
            if offset >= self.start(key) {
                self.keep(links, Fact::Truth((key, offset), truth));
            }
        }
    }

    /// Marks `e` (under casts) as tested when it is a load (or a `Select` whose arms are loads).
    fn mark_tested(&mut self, e: &Expr) {
        let mut marks = Vec::new();
        collect_tested(e, 0, &mut marks);
        self.tested.extend(marks);
    }

    /// Marks the `bool`-field loads that feed a proved truth expression so storing it does not poison those source fields.
    fn mark_truth_loads(&mut self, value: &Expr, depth: u32) {
        if depth > MAX_ORIGIN_DEPTH {
            return;
        }
        let d = depth + 1;
        match uncast(value) {
            e @ Expr::Load { ty: Scalar::U8, .. } => {
                self.tested.insert(std::ptr::from_ref(e));
            }
            Expr::Select { then, els, .. } => {
                self.mark_truth_loads(then, d);
                self.mark_truth_loads(els, d);
            }
            Expr::Binary {
                op: BinOp::And | BinOp::Or | BinOp::Xor,
                l,
                r,
                ..
            } => {
                self.mark_truth_loads(l, d);
                self.mark_truth_loads(r, d);
            }
            _ => {}
        }
    }

    /// Notes positive non-bool numeric evidence for the 1-byte field at `offset` from `addr`.
    fn mark_non_bool(&mut self, addr: &Expr, offset: u32) {
        if let Some((key, at, _, _)) = self.place(addr, offset, 1) {
            if key != UNTYPED && at >= self.start(key) {
                self.non_bool.push((key, at));
            }
        }
    }

    /// Notes positive non-bool numeric evidence when `e` (under casts) is a 1-byte field load.
    fn non_bool_load(&mut self, e: &Expr) {
        if let Expr::Load { ty, addr, offset } = uncast(e) {
            if ty.bytes() == 1 {
                self.mark_non_bool(addr, *offset);
            }
        }
    }

    /// Whether a single-cell call to `callee` with `argc` arguments is proved to yield `bool`.
    fn call_is_truth(&self, callee: &Callee, argc: usize) -> bool {
        match callee {
            Callee::Builtin { path, .. }
                if path.contains(".op_Equality")
                    || path.contains(".op_Inequality")
                    || crate::passes::sugar_runtime::result(path, argc) == Some(Kind::Bool) =>
            {
                return true;
            }
            Callee::Intrinsic { name, .. } if name.starts_with("bytes_equal_") => return true,
            _ => {}
        }
        let Some(project) = self.project else {
            return false;
        };
        match callee {
            Callee::Local { .. } | Callee::Import { .. } => {
                signatures::key_of(self.head.program, callee).is_some_and(|key| {
                    project.signatures.get(&key).is_some_and(|sig| {
                        signatures::settled(sig) && sig.returns == 1 && sig.result == Kind::Bool
                    })
                })
            }
            Callee::Virtual { ty, slot, .. } => {
                TypeKey::of_name(ty).and_then(|key| project.slot_result(key, *slot))
                    == Some(&Kind::Bool)
            }
            Callee::Native { .. } => signatures::native_key(callee)
                .is_some_and(|key| project.native_truths.contains(&key)),
            _ => false,
        }
    }

    /// Whether a 1-byte unsigned load at `offset` from `addr` reads a field the settled project already types as `bool`.
    fn load_is_truth(&self, addr: &Expr, offset: u32) -> bool {
        let Some(project) = self.project else {
            return false;
        };
        let Some((key, at, _, _)) = self.place(addr, offset, 1) else {
            return false;
        };
        key != UNTYPED
            && at >= self.start(key)
            && project
                .field(key, at)
                .is_some_and(|field| field.bytes == 1 && field.kind == Kind::Bool)
    }

    /// Whether `value`, stored in one byte, is a truth by its own form or settled project facts.
    fn is_truth(&self, value: &Expr) -> bool {
        self.is_truth_at(value, 0)
    }

    fn is_truth_at(&self, value: &Expr, depth: u32) -> bool {
        if depth > MAX_ORIGIN_DEPTH {
            return false;
        }
        let d = depth + 1;
        match uncast(value) {
            Expr::Const(c) => c.bits <= 1 && !c.kind.is_float(),
            Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => true,
            Expr::Binary { op, l, r, .. } => {
                op.is_comparison()
                    || op.is_logical()
                    || (matches!(op, BinOp::And | BinOp::Or | BinOp::Xor)
                        && self.is_truth_at(l, d)
                        && self.is_truth_at(r, d))
            }
            Expr::Select { then, els, .. } => self.is_truth_at(then, d) && self.is_truth_at(els, d),
            Expr::Var(var) => (self.head.vars.get(var)).is_some_and(|info| info.kind == Kind::Bool),
            Expr::Call {
                callee,
                args,
                returns: None | Some(1),
            } => self.call_is_truth(callee, args.len()),
            Expr::Load {
                ty: Scalar::U8,
                addr,
                offset,
            } => self.load_is_truth(addr, *offset),
            _ => false,
        }
    }

    /// Notes each load under `top` that stands where only whether it is zero is read: tested, negated, selected on, compared with a truth, joined by `&&` or `||`, or handed to a `bool` parameter.
    fn tests(&mut self, top: &Expr) {
        let mut marks: Vec<*const Expr> = Vec::new();
        let mut mark = |e: &Expr| {
            collect_tested(e, 0, &mut marks);
        };
        top.walk(&mut |e| match e {
            Expr::Truth(inner)
            | Expr::Unary {
                op: UnOp::Not,
                e: inner,
            }
            | Expr::Select { cond: inner, .. } => mark(inner),
            Expr::Binary {
                op: BinOp::Eq | BinOp::Ne,
                l,
                r,
                ..
            } => {
                let l_truth = self.is_truth(l);
                let r_truth = self.is_truth(r);
                if r_truth || (l_truth && matches!(uncast(r), Expr::Load { ty: Scalar::U8, .. })) {
                    mark(l);
                }
                if l_truth || (r_truth && matches!(uncast(l), Expr::Load { ty: Scalar::U8, .. })) {
                    mark(r);
                }
            }
            Expr::Binary {
                op: BinOp::LogicalAnd | BinOp::LogicalOr,
                l,
                r,
                ..
            } => {
                mark(l);
                mark(r);
            }
            Expr::Binary {
                op: BinOp::And | BinOp::Or | BinOp::Xor,
                l,
                r,
                ..
            } if self.is_truth(l) && self.is_truth(r) => {
                mark(l);
                mark(r);
            }
            Expr::Call { callee, args, .. } => {
                let Some(params) = self
                    .project
                    .and_then(|p| parameters_of(self.head.program, callee, p))
                else {
                    return;
                };
                let mut at = Some(0u32);
                for arg in args {
                    let Some(cell) = at else {
                        break;
                    };
                    if param_at_slice(params, cell)
                        .is_some_and(|param| param.cells == 1 && param.kind == Kind::Bool)
                    {
                        mark(arg);
                    }
                    at = cells_of(arg, self.head).and_then(|cells| cell.checked_add(cells));
                }
            }
            _ => {}
        });
        self.tested.extend(marks);
    }

    /// Notes `bytes` bytes of kind `kind` at `offset` from `addr`, where that is a field of a base of known type.
    // ⚠ Eight bytes and more of an element may be a copy of its cells, made across several of its
    // fields: only a reference, or a double its instruction reads, says it is one field of eight.
    fn row(&mut self, addr: &Expr, offset: u32, bytes: u32, kind: Kind) {
        if let Some((key, offset, links, element)) = self.place(addr, offset, bytes) {
            let one = bytes < 8 || matches!(kind, Kind::Pointer | Kind::Object(_) | Kind::F64);
            if offset >= self.start(key) && bytes > 0 && (one || !element) {
                let facts = FieldFacts {
                    offset,
                    bytes,
                    kind,
                };
                self.keep(links, Fact::Row(key, facts));
            }
        }
    }

    /// Notes an access of `bytes` bytes at `offset` from `addr`, of what `kind` says the bytes are.
    fn field(&mut self, addr: &Expr, offset: u32, bytes: u32, kind: Kind) {
        // What is loaded from a field and gone through at an object's own offsets is a reference.
        if offset >= HEADER {
            self.reference(addr);
        }
        self.through_param(addr, offset, bytes);
        self.row(addr, offset, bytes, kind);
    }

    /// Notes the bytes an access of `bytes` bytes at `offset` from `addr` reaches through a parameter the function leaves as it was handed and types nothing, in a second reading.
    fn through_param(&mut self, addr: &Expr, offset: u32, bytes: u32) {
        let at = folded(addr, offset);
        let Expr::Var(var @ Var::Param(n)) = unmoved(addr) else {
            return;
        };
        let untyped = !self.bases.contains_key(var) && self.unchanged.contains(n);
        if self.project.is_some() && untyped && at != u32::MAX {
            let function = FunctionKey::new(self.head.program, self.head.at);
            let end = u64::from(at) + u64::from(bytes);
            let held = self.calls.reach.entry((function, *n)).or_default();
            *held = (*held).max(end);
        }
    }

    /// Notes each reference field of no proved type and each untyped parameter `top` hands whole to a call of a script's function, in a second reading.
    fn handed(&mut self, top: &Expr) {
        let Some(project) = self.project else {
            return;
        };
        let function = FunctionKey::new(self.head.program, self.head.at);
        let mut calls = Calls::default();
        top.walk(&mut |e| {
            let Expr::Call { callee, args, .. } = e else {
                return;
            };
            let Some(to) = signatures::key_of(self.head.program, callee) else {
                return;
            };
            let mut at = Some(0u32);
            for arg in args {
                let Some(cell) = at else {
                    break;
                };
                if let Expr::AddrOf { var, cell: 0 } = uncast(arg) {
                    if let Some(key) = self.value_locals.get(var) {
                        calls.places.entry((to, cell)).or_default().insert(*key);
                    }
                }
                let field = match uncast(arg) {
                    Expr::Var(var @ Var::Param(n))
                        if self.unchanged.contains(n) && !self.bases.contains_key(var) =>
                    {
                        calls.passes.insert(((function, *n), (to, cell)));
                        None
                    }
                    Expr::Var(var) if !self.bases.contains_key(var) => (self.copies.get(var))
                        .and_then(|(base, at)| Some((*self.bases.get(base)?, *at))),
                    Expr::Load {
                        ty: Scalar::U64 | Scalar::I64,
                        addr,
                        offset,
                    } => match self.place(addr, *offset, 8) {
                        Some((key, offset, links, false)) if links.is_empty() => {
                            Some((key, offset))
                        }
                        _ => None,
                    },
                    _ => None,
                };
                if let Some((key, offset)) =
                    field.filter(|(key, offset)| untyped_reference(project, *key, *offset))
                {
                    calls
                        .fields
                        .entry((to, cell))
                        .or_default()
                        .insert((key, offset));
                }
                at = cells_of(arg, self.head).and_then(|cells| cell.checked_add(cells));
            }
        });
        self.calls.absorb(calls);
    }

    /// Notes that the field `e` loads whole, where it loads one, holds a reference.
    fn reference(&mut self, e: &Expr) {
        if let Expr::Load {
            ty: Scalar::U64 | Scalar::I64,
            addr,
            offset,
        } = e
        {
            self.row(addr, *offset, 8, Kind::Pointer);
        }
    }

    /// Notes that the field `e` loads whole, where it loads one, holds an object of the type named `ty`, whose slot a call takes on it.
    // ⚠ The type a call goes through is the one the source gives its receiver or a type above
    // that one, never the type of the object itself: [`settle`] keeps the most derived of those
    // seen. A builtin's slot says nothing a layout can use.
    fn receiver(&mut self, e: &Expr, ty: &str) {
        let script = TypeKey::of_name(ty).filter(|key| key.builtin().is_none() && !waits(*key));
        if let (
            Some(key),
            Expr::Load {
                ty: Scalar::U64,
                addr,
                offset,
            },
        ) = (script, e)
        {
            self.row(addr, *offset, 8, Kind::Object(key.to_string()));
        }
    }

    /// Notes the sign an operator that works at `at` reads a field's four bytes under, where `read` loads them under that sign; `test` is a comparison with zero for being equal.
    // ⚠ Only a division, a remainder, a right shift, an ordering and a conversion to a wider
    // number have an instruction for each sign. Any other operator is listed at one sign whatever
    // its operands hold: arithmetic and equality signed, a bit operator unsigned. So a field's
    // sign is the one every operator on it is listed at, and a field worked on at both has none.
    // A test of 32 bits against zero is listed unsigned whatever they are, and says nothing.
    fn operand(&mut self, at: &Kind, read: &Expr, test: bool) {
        let Expr::Load { ty, addr, offset } = read else {
            return;
        };
        let sign = match (ty, at) {
            (Scalar::I32, Kind::I32) => Kind::I32,
            (Scalar::U32, Kind::U32) if !test => Kind::U32,
            _ => return,
        };
        self.row(addr, *offset, 4, sign);
    }

    /// The script type of the object a reference stored is made as, or that the variable it comes from holds.
    // ⚠ Evidence against a type only: a store through a base of no proved type is never seen, so
    // what the stores seen hold names no type the field is, nor an array or a string it holds.
    fn stored(&self, value: &Expr) -> Option<TypeKey> {
        let script = match value {
            Expr::NewObject(ty) => TypeKey::of(ty),
            Expr::Var(var) => self.bases.get(var).copied(),
            _ => None,
        };
        script.filter(|key| key.builtin().is_none() && !waits(*key))
    }

    /// The sign a value stored in four bytes says the field's are: that of an integer variable the kinds pass gives one.
    // ⚠ Never that of an expression: a cast to the other sign stores the same bits, and the stored
    // value's outer cast may be gone. A variable's own kind is what it is read as everywhere.
    fn sign(&self, value: &Expr) -> Kind {
        let Expr::Var(var) = value else {
            return Kind::Unknown;
        };
        match self.head.vars.get(var).map(|info| &info.kind) {
            Some(Kind::I32) => Kind::I32,
            Some(Kind::U32) => Kind::U32,
            Some(Kind::Hash) => Kind::Hash,
            _ => Kind::Unknown,
        }
    }

    /// Notes the types every object `value` may be is of, as stored at `offset` from `addr`, where that is a field of a base of known type, in a second reading.
    fn held_as(&mut self, addr: &Expr, offset: u32, value: &Expr) {
        let Some(project) = self.project else {
            return;
        };
        let Some(origins) = self.origins(value, 0) else {
            return;
        };
        let function = FunctionKey::new(self.head.program, self.head.at);
        let types: Vec<TypeKey> = (origins.iter())
            .filter_map(|origin| held_type(project, &function, origin))
            .collect();
        if types.is_empty() {
            return;
        }
        if let Some((key, offset, links, _)) = self.place(addr, offset, 8) {
            if offset >= self.start(key) {
                for ty in types {
                    self.keep(links.clone(), Fact::Held((key, offset), ty));
                }
            }
        }
    }

    /// Notes that a reference field at `offset` from `addr` is stored an object of the script type `ty`, where that is a field of a base of known type.
    fn made_as(&mut self, addr: &Expr, offset: u32, ty: TypeKey) {
        if let Some((key, offset, links, _)) = self.place(addr, offset, 8) {
            if offset >= self.start(key) {
                self.keep(links, Fact::Made((key, offset), ty));
            }
        }
    }

    /// Notes a load a variable the kinds pass gives a `bool` keeps whole as one read only for whether it is zero.
    fn kept(&mut self, stmt: &Stmt) {
        let Stmt::Assign { target, value } = stmt else {
            return;
        };
        let truth = (self.head.vars.get(target)).is_some_and(|info| info.kind == Kind::Bool);
        if truth {
            self.mark_tested(value);
        }
    }

    /// Whether a value stored in four bytes is a float by its own form.
    fn is_float(&self, e: &Expr) -> bool {
        match e {
            Expr::Const(c) => c.kind == Kind::F32,
            Expr::Cast { to, .. } | Expr::Load { ty: to, .. } => *to == Scalar::F32,
            Expr::Binary { at, .. } => *at == Kind::F32,
            Expr::Var(var) => (self.head.vars.get(var)).is_some_and(|info| info.kind == Kind::F32),
            _ => false,
        }
    }

    /// Effective path of a builtin call, resolving through `self.names` when available.
    fn builtin_path<'b>(&'b self, path: &'b str, ty: u32, method: u32) -> &'b str {
        self.names
            .and_then(|n| n.builtin(ty, method))
            .unwrap_or(path)
    }

    /// Whether `ty` is `System.Delegate` (by name, `self.names`, or structural delegate ctor proof).
    fn is_delegate_vmtype(&self, ty: &crate::ir::VmType) -> bool {
        if is_delegate_type_name(&ty.name, self.names) {
            return true;
        }
        ty.id & BUILTIN != 0 && self.delegate_builtins.contains(&(ty.id & !BUILTIN))
    }

    /// Whether `e` evaluates to a `System.Delegate` (or conditional delegate / null).
    fn is_delegate_expr(&self, e: &Expr) -> bool {
        self.is_delegate_at(e, 0)
    }

    fn is_delegate_at(&self, e: &Expr, depth: u32) -> bool {
        if depth > MAX_ORIGIN_DEPTH {
            return false;
        }
        let d = depth + 1;
        match peel_ref(e) {
            Expr::NewObject(ty) => self.is_delegate_vmtype(ty),
            Expr::Var(var) => self.delegates.contains(var),
            Expr::Call {
                callee: Callee::Builtin { path, ty, method },
                returns: None | Some(1),
                ..
            } => matches!(
                delegate_builtin(self.builtin_path(path, *ty, *method)),
                Some(DelegateBuiltin::CombineOrRemove | DelegateBuiltin::ReturnsDelegate)
            ),
            Expr::Select { then, els, .. } => {
                let a = self.is_delegate_at(then, d);
                let b = self.is_delegate_at(els, d);
                (a && (b || is_zero(peel_ref(els)))) || (b && is_zero(peel_ref(then)))
            }
            _ => false,
        }
    }

    /// The concrete `Kind::Array(...)` of `value`, if `value` is a `NewArray` or array-typed variable.
    fn stored_array(&self, value: &Expr) -> Option<Kind> {
        self.stored_array_at(value, 0)
    }

    fn stored_array_at(&self, value: &Expr, depth: u32) -> Option<Kind> {
        if depth > MAX_ORIGIN_DEPTH {
            return None;
        }
        let d = depth + 1;
        match peel_ref(value) {
            Expr::NewArray { ty, .. } => new_array_kind(ty, self.project),
            Expr::Var(var) => self.made_arrays.get(var).cloned(),
            Expr::Select { then, els, .. } => {
                let a = self.stored_array_at(then, d);
                let b = self.stored_array_at(els, d);
                match (a, b) {
                    (Some(a), Some(b)) if a == b => Some(a),
                    (Some(a), None) if is_zero(peel_ref(els)) => Some(a),
                    (None, Some(b)) if is_zero(peel_ref(then)) => Some(b),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether `value` is a non-array concrete managed object/string/box that must poison array typing.
    fn is_non_array_concrete(&self, value: &Expr) -> bool {
        match peel_ref(value) {
            Expr::NewObject(_) | Expr::StringConstant { .. } => true,
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                returns: Some(1),
                ..
            } => {
                name.starts_with("box<")
                    || name == "box_at"
                    || name.starts_with("box_at<")
                    || name == "weak_reference"
                    || name.starts_with("try_cast<")
                    || name.starts_with("cast<")
            }
            Expr::Var(var) => self
                .head
                .vars
                .get(var)
                .is_some_and(|info| matches!(info.kind, Kind::Object(_) | Kind::String)),
            _ => false,
        }
    }

    /// Whether `value` carries raw-pointer evidence (`AddrOf`, `ByteOffset`, raw-ptr intrinsics, or `Kind::Pointer` param/result/var).
    fn is_raw_ptr_expr(&self, value: &Expr) -> bool {
        self.is_raw_ptr_at(value, 0)
    }

    fn is_raw_ptr_at(&self, value: &Expr, depth: u32) -> bool {
        if depth > MAX_ORIGIN_DEPTH {
            return false;
        }
        let d = depth + 1;
        match peel_ref(value) {
            Expr::AddrOf { .. } | Expr::ByteOffset { .. } => true,
            Expr::Select { then, els, .. } => {
                self.is_raw_ptr_at(then, d) || self.is_raw_ptr_at(els, d)
            }
            Expr::Call { callee, .. } => match callee {
                Callee::Intrinsic { name, .. } => matches!(
                    name.as_str(),
                    "stack_alloc_zeroed"
                        | "stack_address"
                        | "array_element_address"
                        | "byte_offset"
                ),
                Callee::Local { .. } | Callee::Import { .. } => {
                    self.project.is_some_and(|project| {
                        signatures::key_of(self.head.program, callee).is_some_and(|key| {
                            project.signatures.get(&key).is_some_and(|sig| {
                                signatures::settled(sig)
                                    && sig.returns == 1
                                    && sig.result == Kind::Pointer
                            })
                        })
                    })
                }
                Callee::Virtual { ty, slot, .. } => self.project.is_some_and(|project| {
                    TypeKey::of_name(ty).and_then(|key| project.slot_result(key, *slot))
                        == Some(&Kind::Pointer)
                }),
                Callee::Native { hash, rva, .. } => self.names.is_some_and(|names| {
                    let hash = match *hash {
                        0 => names.native_hashes.get(rva).copied().unwrap_or(0),
                        h => h,
                    };
                    names
                        .native_signature(hash)
                        .and_then(|s| s.result.as_ref())
                        .is_some_and(|r| r.cells == 1 && r.kind == Kind::Pointer)
                }),
                _ => false,
            },
            Expr::Var(var) => {
                if let Var::Param(cell) = var {
                    let own = FunctionKey::new(self.head.program, self.head.at);
                    if self.project.is_some_and(|project| {
                        project.signatures.get(&own).is_some_and(|sig| {
                            signatures::settled(sig)
                                && signatures::param_at(sig, *cell)
                                    .and_then(|n| sig.params.get(n))
                                    .is_some_and(|p| p.cells == 1 && p.kind == Kind::Pointer)
                        })
                    }) {
                        return true;
                    }
                }
                self.project.is_some()
                    && self
                        .head
                        .vars
                        .get(var)
                        .is_some_and(|info| info.kind == Kind::Pointer)
            }
            _ => false,
        }
    }

    /// Direct or single-assignment 8-byte field place loaded by `e`.
    fn single_field_place(&self, e: &Expr) -> Option<(TypeKey, u32)> {
        match peel_ref(e) {
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr,
                offset,
            } => {
                let (key, at, links, false) = self.place(addr, *offset, 8)? else {
                    return None;
                };
                (links.is_empty() && key != UNTYPED && at >= self.start(key)).then_some((key, at))
            }
            Expr::Var(var) => self.single_field_loads.get(var).copied(),
            _ => None,
        }
    }

    /// All 8-byte field places `(base_ty, offset)` that may flow into `e` (including multi-assigned locals).
    fn field_places(&self, e: &Expr) -> Vec<(TypeKey, u32)> {
        let mut out = Vec::new();
        self.collect_field_places(e, 0, &mut out);
        out
    }

    fn collect_field_places(&self, e: &Expr, depth: u32, out: &mut Vec<(TypeKey, u32)>) {
        if depth > MAX_ORIGIN_DEPTH {
            return;
        }
        let d = depth + 1;
        match peel_ref(e) {
            Expr::Load {
                ty: Scalar::U64 | Scalar::I64,
                addr,
                offset,
            } => {
                if let Some((key, at, links, false)) = self.place(addr, *offset, 8) {
                    if links.is_empty() && key != UNTYPED && at >= self.start(key) {
                        out.push((key, at));
                    }
                }
            }
            Expr::Var(var) => {
                if let Some(places) = self.field_loads.get(var) {
                    out.extend(places.iter().copied());
                }
            }
            Expr::Select { then, els, .. } => {
                self.collect_field_places(then, d, out);
                self.collect_field_places(els, d, out);
            }
            _ => {}
        }
    }

    /// Marks all 8-byte fields flowing into `e` as raw-dereferenced (ineligible for `System.Object`).
    fn mark_raw_deref(&mut self, e: &Expr) {
        let places = self.field_places(e);
        self.raw_derefed.extend(places);
    }

    /// Marks all 8-byte fields flowing into `e` as having positive managed-reference evidence.
    fn mark_managed_ref(&mut self, e: &Expr) {
        let places = self.field_places(e);
        self.managed_refs.extend(places);
    }

    /// Records `System.Delegate` on the 8-byte field directly (or via single-assignment copy) read by `e`.
    fn note_delegate_field(&mut self, e: &Expr) {
        if let Some((key, offset)) = self.single_field_place(e) {
            self.rows.push((
                key,
                FieldFacts {
                    offset,
                    bytes: 8,
                    kind: Kind::Object(DELEGATE.to_owned()),
                },
            ));
            self.field_arrays.push(((key, offset), None));
        }
    }

    /// Whether an 8-byte store at `offset` from `addr` targets a value-type field (stack value local,
    /// value receiver, or value-array element).
    fn is_value_store(&self, addr: &Expr, offset: u32) -> bool {
        self.value_local_place(addr, offset, 8).is_some()
            || self
                .place(addr, offset, 8)
                .is_some_and(|(key, at, links, _)| {
                    links.is_empty()
                        && key != UNTYPED
                        && self.values.contains(&key)
                        && at >= self.start(key)
                })
    }

    /// Classifies a non-zero `StoreKind::U64` RHS written into a value-type field:
    /// `Some(true)` when proved to be a class/array reference, `Some(false)` when it may flow one,
    /// and `None` when it is not a reference flow.
    fn value_u64_ref(&self, value: &Expr) -> Option<bool> {
        let project = self.project?;
        let origins = self.origins(value, 0)?;
        if origins.is_empty() {
            return None;
        }
        let numeric = |kind: &Kind| matches!(kind, Kind::I64 | Kind::U64 | Kind::F64);
        let var_numeric = match peel_ref(value) {
            Expr::Var(var) => self
                .head
                .vars
                .get(var)
                .is_some_and(|info| numeric(&info.kind)),
            _ => false,
        };
        if var_numeric {
            return None;
        }
        let function = FunctionKey::new(self.head.program, self.head.at);
        let mut proved = false;
        let mut possible = false;
        for origin in &origins {
            if held_type(project, &function, origin).is_some() {
                proved = true;
                possible = true;
                continue;
            }
            match origin {
                Origin::Array(..) => {
                    proved = true;
                    possible = true;
                }
                Origin::Param(cell) => {
                    let is_num = project.signatures.get(&function).is_some_and(|sig| {
                        signatures::param_at(sig, *cell)
                            .and_then(|n| sig.params.get(n))
                            .is_some_and(|p| p.cells == 1 && numeric(&p.kind))
                    });
                    if !is_num {
                        possible = true;
                    }
                }
                Origin::Result(key) => {
                    let is_num = project.signatures.get(key).is_some_and(|sig| {
                        signatures::settled(sig) && sig.returns == 1 && numeric(&sig.result)
                    });
                    if !is_num {
                        possible = true;
                    }
                }
                Origin::Field(of, at) => {
                    let is_num = match &**of {
                        Origin::Typed(base) => project
                            .field(*base, *at)
                            .is_some_and(|f| f.bytes == 8 && numeric(&f.kind)),
                        _ => false,
                    };
                    if !is_num {
                        possible = true;
                    }
                }
                Origin::Typed(ty) => {
                    if !project.types.get(ty).is_some_and(TypeFacts::is_value) {
                        possible = true;
                    }
                }
                Origin::Element(_) => {
                    possible = true;
                }
                Origin::Null | Origin::Any => {}
            }
        }
        possible.then_some(proved)
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } => {
                self.mark_raw_deref(addr);
                let zero = matches!(value, Expr::Const(c) if c.bits == 0);
                if *kind == StoreKind::U8 {
                    let truth = self.is_truth(value);
                    if truth {
                        self.mark_truth_loads(value, 0);
                    } else if is_non_bool_expr(value) {
                        self.mark_non_bool(addr, *offset);
                    }
                    self.truth(addr, *offset, truth);
                }
                let value_ref = if matches!(kind, StoreKind::U64)
                    && !zero
                    && self.is_value_store(addr, *offset)
                {
                    self.value_u64_ref(value)
                } else {
                    None
                };
                if matches!(kind, StoreKind::U64) && !zero && value_ref.is_none() {
                    self.covering_store(addr, *offset, 8);
                    if let Some((key, at, links, false)) = self.place(addr, *offset, 8) {
                        if links.is_empty() && key != UNTYPED && at >= self.start(key) {
                            self.raw_derefed.push((key, at));
                        }
                    }
                }
                let held = match kind {
                    StoreKind::Ref => {
                        match self.stored(value) {
                            Some(ty) => self.made_as(addr, *offset, ty),
                            None => self.held_as(addr, *offset, value),
                        }
                        self.reference_store(addr, *offset, value);
                        let is_del = self.is_delegate_expr(value);
                        if let Some((key, at, links, false)) = self.place(addr, *offset, 8) {
                            if links.is_empty() && key != UNTYPED && at >= self.start(key) {
                                if self.is_raw_ptr_expr(value) {
                                    self.raw_derefed.push((key, at));
                                } else {
                                    self.managed_refs.push((key, at));
                                }
                                if is_del {
                                    self.field_arrays.push(((key, at), None));
                                } else if let Some(arr_kind) = self.stored_array(value) {
                                    self.field_arrays.push(((key, at), Some(arr_kind)));
                                } else if !zero && self.is_non_array_concrete(value) {
                                    self.field_arrays.push(((key, at), None));
                                }
                            }
                        }
                        match is_del {
                            true => Kind::Object(DELEGATE.to_owned()),
                            false => Kind::Pointer,
                        }
                    }
                    // Stack-struct reference stores have no GC write barrier and compile to `StoreKind::U64`.
                    StoreKind::U64 if value_ref.is_some() => {
                        self.held_as(addr, *offset, value);
                        self.reference_store(addr, *offset, value);
                        match value_ref == Some(true) {
                            true => Kind::Pointer,
                            false => Kind::Unknown,
                        }
                    }
                    // Eight zero bytes clear a reference as well as a number.
                    StoreKind::U64 if !zero => Kind::U64,
                    StoreKind::I32 if self.is_float(value) => Kind::F32,
                    StoreKind::I32 => self.sign(value),
                    _ => Kind::Unknown,
                };
                self.field(addr, *offset, kind.bytes(), held);
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                ..
            } => {
                self.mark_raw_deref(addr);
                if *bytes == 1 {
                    self.truth(addr, *offset, false);
                }
                self.covering_store(addr, *offset, *bytes);
                self.field(addr, *offset, *bytes, whole(*bytes));
            }
            Stmt::ZeroBytes { addr, bytes } => {
                self.mark_raw_deref(addr);
                self.field(addr, 0, *bytes, whole(*bytes));
            }
            // One up or down is arithmetic, which is listed signed.
            Stmt::StepI32 { addr, offset, .. } => {
                self.mark_raw_deref(addr);
                self.field(addr, *offset, 4, Kind::I32);
            }
            Stmt::Assign { .. } => self.kept(stmt),
            // Floats one after another, as many as the value has cells: no width is stated.
            Stmt::StoreF32Slots { addr, .. } => self.mark_raw_deref(addr),
            Stmt::AssignMany { .. } | Stmt::Eval(_) => {}
        }
        self.lends(Some(stmt), &tops_of(stmt));
        stmt.each_expr(&mut |top| self.expr(top));
    }

    fn expr(&mut self, top: &Expr) {
        self.tests(top);
        self.handed(top);
        top.walk(&mut |e| match e {
            Expr::Load { ty, addr, offset } => {
                self.mark_raw_deref(addr);
                if ty.bytes() == 1 {
                    let tested = self.tested.contains(&std::ptr::from_ref(e));
                    self.truth(addr, *offset, tested);
                    if *ty == Scalar::I8 {
                        self.mark_non_bool(addr, *offset);
                    }
                }
                let held = match ty {
                    // ⚠ Four bytes and eight are loaded as they lie, and a listing hands any
                    // 32 bits on as `as_u32`: neither load says a sign.
                    Scalar::I32 | Scalar::U32 | Scalar::I64 | Scalar::U64 => Kind::Unknown,
                    stated => stated.kind(),
                };
                self.field(addr, *offset, ty.bytes(), held);
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => {
                self.mark_raw_deref(addr);
                self.field(addr, *offset, *bytes, whole(*bytes));
            }
            Expr::ByteOffset { addr, .. } => self.mark_raw_deref(addr),
            Expr::Unary {
                op: UnOp::Neg | UnOp::BitNot,
                e,
            } => self.non_bool_load(e),
            Expr::Binary { op, at, l, r } => {
                let equality = matches!(op, BinOp::Eq | BinOp::Ne);
                self.operand(at, l, equality && is_zero(r));
                // What a shift moves by is a count, read as its own instruction reads it.
                if !matches!(op, BinOp::Shl | BinOp::Shr) {
                    self.operand(at, r, equality && is_zero(l));
                }
                match op {
                    BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Rem
                    | BinOp::Shl
                    | BinOp::Shr
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge => {
                        self.non_bool_load(l);
                        self.non_bool_load(r);
                    }
                    BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or | BinOp::Xor => {
                        if is_non_bool_const(r) {
                            self.non_bool_load(l);
                        }
                        if is_non_bool_const(l) {
                            self.non_bool_load(r);
                        }
                    }
                    BinOp::LogicalAnd | BinOp::LogicalOr => {}
                }
            }
            Expr::Call { callee, args, .. } => {
                if through_first(callee) {
                    if let Some(first) = args.first() {
                        self.reference(first);
                        if let Callee::Virtual { ty, .. } = callee {
                            self.receiver(first, ty);
                        }
                    }
                }
                match callee {
                    Callee::Intrinsic { name, .. } => {
                        if let (Some(sign), [read]) = (converted(name), args.as_slice()) {
                            self.operand(&sign, read, false);
                        }
                        if let Some(first) = args.first() {
                            if name == "invoke_delegate" || name.starts_with("invoke_delegate<") {
                                self.note_delegate_field(first);
                                self.mark_managed_ref(first);
                            } else if let Some((scalar, is_set)) = array_scalar(name) {
                                self.mark_raw_deref(first);
                                if let Some(place) = self.single_field_place(first) {
                                    let elem = match is_set
                                        && matches!(scalar, Scalar::U8 | Scalar::U16 | Scalar::U32)
                                    {
                                        true => ArrayElem::Set(scalar),
                                        false => ArrayElem::Read(scalar),
                                    };
                                    self.field_array_elems.push((place, elem));
                                }
                            } else if name.starts_with("array_") {
                                self.mark_raw_deref(first);
                                if name.starts_with("array_get_") || name.starts_with("array_set_")
                                {
                                    if let Some(place) = self.single_field_place(first) {
                                        self.field_array_elems.push((place, ArrayElem::Conflict));
                                    }
                                }
                            }
                            if name.starts_with("cast_mode_")
                                || name.starts_with("bytes_equal_")
                                || name == "box_at"
                                || name.starts_with("box_at<")
                            {
                                self.mark_raw_deref(first);
                            }
                            if name.starts_with("try_cast<")
                                || name.starts_with("cast<")
                                || name == "is_instance"
                                || name.starts_with("is_instance<")
                            {
                                self.mark_managed_ref(first);
                            }
                        }
                        if name.starts_with("bytes_equal_") {
                            if let Some(second) = args.get(1) {
                                self.mark_raw_deref(second);
                            }
                        }
                        if name == "array_set_ref" {
                            if let Some(val) = args.get(2) {
                                self.mark_managed_ref(val);
                            }
                        }
                    }
                    Callee::Builtin { path, ty, method } => {
                        let effective = self.builtin_path(path, *ty, *method).to_owned();
                        match delegate_builtin(&effective) {
                            Some(DelegateBuiltin::CombineOrRemove | DelegateBuiltin::BothArgs)
                                if args.len() == 2 =>
                            {
                                self.note_delegate_field(&args[0]);
                                self.note_delegate_field(&args[1]);
                            }
                            Some(DelegateBuiltin::FirstArg) => {
                                if let Some(first) = args.first() {
                                    self.note_delegate_field(first);
                                }
                            }
                            _ => {}
                        }
                        if effective.ends_with(".CompareExchange")
                            && args.len() == 3
                            && self.is_delegate_expr(&args[1])
                        {
                            self.row(&args[0], 0, 8, Kind::Object(DELEGATE.to_owned()));
                            if let Some((key, at, links, false)) = self.place(&args[0], 0, 8) {
                                if links.is_empty() && key != UNTYPED && at >= self.start(key) {
                                    self.field_arrays.push(((key, at), None));
                                }
                            }
                        }
                        if matches!(
                            effective.as_str(),
                            "System.Object.Equals"
                                | "System.Object.ToString"
                                | "System.Object.GetHashCode"
                                | "System.Object.GetType"
                        ) {
                            if let Some(first) = args.first() {
                                self.mark_managed_ref(first);
                            }
                            if effective == "System.Object.Equals" {
                                if let Some(second) = args.get(1) {
                                    self.mark_managed_ref(second);
                                }
                            }
                        }
                    }
                    Callee::Virtual { ty, .. } => {
                        if let Some(first) = args.first() {
                            let is_root = ty == OBJECT || ty == "type_80000000";
                            let is_script = TypeKey::of_name(ty)
                                .is_some_and(|k| k.builtin().is_none() && !waits(k));
                            if !is_root && !is_script {
                                self.mark_raw_deref(first);
                            }
                        }
                    }
                    Callee::Native { hash, rva, .. } => {
                        if let Some(names) = self.names {
                            let hash = match *hash {
                                0 => names.native_hashes.get(rva).copied().unwrap_or(0),
                                h => h,
                            };
                            if let Some(params) =
                                names.native_signature(hash).and_then(|s| s.params.as_ref())
                            {
                                if params.len() == args.len() {
                                    for (arg, param) in args.iter().zip(params) {
                                        if param.ty.cells == 1 && param.ty.kind == Kind::Pointer {
                                            self.mark_raw_deref(arg);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(project) = self.project {
                    if let Some(params) = parameters_of(self.head.program, callee, project) {
                        let mut at = Some(0u32);
                        for arg in args {
                            let Some(cell) = at else {
                                break;
                            };
                            if let Some(param) =
                                param_at_slice(params, cell).filter(|p| p.cells == 1)
                            {
                                if param.kind == Kind::Pointer {
                                    self.mark_raw_deref(arg);
                                } else if matches!(&param.kind, Kind::Object(n) if n == OBJECT) {
                                    self.mark_managed_ref(arg);
                                }
                            }
                            at = cells_of(arg, self.head).and_then(|cells| cell.checked_add(cells));
                        }
                    }
                }
            }
            _ => {}
        });
    }
}

/// Adds the fields one function's loads and stores show, each under the type of the base it goes through.
pub fn of_function(project: &mut Project, f: &cfg::Function) {
    let waited = waiting(f.head.at).and_then(|key| project.fields.remove(&key));
    let receiver = match waited.as_deref() {
        Some(
            [FieldFacts {
                kind: Kind::Object(name),
                ..
            }],
        ) if f.head.params > 0 => TypeKey::of_name(name),
        _ => None,
    };
    let sets = Sets::of(f, None);
    let bases = sets.bases(receiver);
    seen_through(
        project,
        f,
        &bases,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeSet::new(),
        &sets.frame,
        None,
        None,
    );
}

/// Adds the fields one function's loads and stores show through what a settled project proves of it: the variables the kinds pass types as an object of a script type, and the receiver of a member, an object or a value.
// ⚠ Read after every program is in, with the kinds the project gives: a part for [`refine`].
pub fn of_typed_function(part: &mut Project, f: &cfg::Function, project: &Project) {
    of_typed_function_with(part, f, project, None);
}

fn of_typed_function_with(
    part: &mut Project,
    f: &cfg::Function,
    project: &Project,
    names: Option<&crate::Names>,
) {
    let own = FunctionKey::new(f.head.program, f.head.at);
    let object = |key: TypeKey| project.types.get(&key).is_some_and(|ty| !ty.is_value());
    let receiver = (project.members.get(&own))
        .filter(|member| !member.is_static && f.head.params > 0)
        .map(|member| member.owner)
        .filter(|owner| project.types.contains_key(owner));
    // ⚠ A value type's method is handed a pointer to the value: its fields lie from the pointer's
    // first byte, at the offsets the value type's member table states them at.
    let mut values: BTreeSet<TypeKey> = receiver
        .filter(|owner| !object(*owner))
        .into_iter()
        .collect();
    let sets = Sets::of(f, Some(project));
    let mut bases = sets.bases(receiver);
    for (var, info) in &f.head.vars {
        let Kind::Object(name) = &info.kind else {
            continue;
        };
        let typed = TypeKey::of_name(name).filter(|key| key.builtin().is_none() && object(*key));
        if let (Some(key), false) = (typed, sets.frame.reaches(*var)) {
            bases.entry(*var).or_insert(key);
        }
    }
    // Stack locals (and value parameters) the kinds pass types as a script value type in place:
    // their fields lie from byte 0 via `AddrOf`; their address is taken to initialize or pass them,
    // so `sets.frame.reaches` is not checked.
    let mut value_locals = BTreeMap::new();
    for (var, info) in &f.head.vars {
        let Kind::Value { ty, .. } = &info.kind else {
            continue;
        };
        let Some(key) = TypeKey::of_name(ty).filter(|key| key.builtin().is_none() && !waits(*key))
        else {
            continue;
        };
        if project.types.get(&key).is_some_and(TypeFacts::is_value) {
            value_locals.insert(*var, key);
            values.insert(key);
        }
    }
    // An array the kinds pass types as one of values of a script value type: each element's
    // fields lie from its first byte.
    let mut elements = BTreeMap::new();
    for (var, info) in &f.head.vars {
        if let (Some(key), false) = (element_of(project, &info.kind), sets.frame.reaches(*var)) {
            elements.insert(*var, key);
            values.insert(key);
        }
    }
    seen_through(
        part,
        f,
        &bases,
        &value_locals,
        &elements,
        &values,
        &sets.frame,
        Some(project),
        names,
    );
}

/// [`of_typed_function`], also recording stated-grade stores into fields from `full` and `names` in `part.rows.stated_signs`.
pub fn of_typed_function_stated(
    part: &mut Project,
    f: &cfg::Function,
    project: &Project,
    full: &Project,
    names: &crate::Names,
) {
    of_typed_function_with(part, f, project, Some(names));
    if full.stated.is_empty() && !names.natives_typed() {
        return;
    }
    let own = FunctionKey::new(f.head.program, f.head.at);
    let object = |key: TypeKey| project.types.get(&key).is_some_and(|ty| !ty.is_value());
    let receiver = (project.members.get(&own))
        .filter(|member| !member.is_static && f.head.params > 0)
        .map(|member| member.owner)
        .filter(|owner| project.types.contains_key(owner));
    let sets = Sets::of(f, Some(project));
    let mut bases = sets.bases(receiver);
    for (var, info) in &f.head.vars {
        let Kind::Object(name) = &info.kind else {
            continue;
        };
        let typed = TypeKey::of_name(name).filter(|key| key.builtin().is_none() && object(*key));
        if let (Some(key), false) = (typed, sets.frame.reaches(*var)) {
            bases.entry(*var).or_insert(key);
        }
    }
    if bases.is_empty() {
        return;
    }
    // Seed stated kinds from parameters graded stated in `full` and direct native/stated-result assignments.
    let mut stated_vars: BTreeMap<Var, Option<Kind>> = BTreeMap::new();
    if let (Some(cells), Some(sig)) = (full.stated.cells.get(&own), full.signatures.get(&own)) {
        for cell in cells {
            if let Some(n) = signatures::param_at(sig, *cell) {
                if let Some(param) = sig.params.get(n) {
                    if stated_field_bytes(&param.kind).is_some() {
                        stated_vars.insert(Var::Param(*cell), Some(param.kind.clone()));
                    }
                }
            }
        }
    }
    let expr_stated = |e: &Expr, vars: &BTreeMap<Var, Option<Kind>>| -> Option<Kind> {
        match uncast(e) {
            Expr::Var(var) => vars.get(var).and_then(Clone::clone),
            Expr::Call {
                callee: Callee::Native { hash, rva, .. },
                returns: Some(cells),
                ..
            } => {
                let hash = match *hash {
                    0 => names.native_hashes.get(rva).copied().unwrap_or(0),
                    h => h,
                };
                let result = names.native_signature(hash)?.result.as_ref()?;
                (result.cells == *cells && stated_field_bytes(&result.kind).is_some())
                    .then(|| result.kind.clone())
            }
            Expr::Call {
                callee: callee @ (Callee::Local { .. } | Callee::Import { .. }),
                returns: Some(1),
                ..
            } => {
                let key = signatures::key_of(f.head.program, callee)?;
                full.stated.results.contains(&key).then_some(())?;
                let kind = &full.signatures.get(&key)?.result;
                stated_field_bytes(kind).map(|_| kind.clone())
            }
            Expr::Call {
                callee: Callee::Virtual { ty, slot, .. },
                returns: Some(1),
                ..
            } => {
                let held = full.slot(TypeKey::of_name(ty)?, *slot)?;
                full.stated.slots.contains(&held).then_some(())?;
                let kind = full.slot_results.get(&held)?;
                stated_field_bytes(kind).map(|_| kind.clone())
            }
            _ => None,
        }
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign { target, value }
                    if matches!(target, Var::Local(_) | Var::Value { .. }) =>
                {
                    let got = expr_stated(value, &stated_vars);
                    match (stated_vars.get_mut(target), got) {
                        (None, Some(k)) => {
                            stated_vars.insert(*target, Some(k));
                        }
                        (None, None) => {
                            stated_vars.insert(*target, None);
                        }
                        (Some(slot @ Some(_)), Some(k)) if slot.as_ref() != Some(&k) => {
                            *slot = None;
                        }
                        (Some(slot @ Some(_)), None) => {
                            *slot = None;
                        }
                        _ => {}
                    }
                }
                other => {
                    for target in other.targets() {
                        stated_vars.insert(*target, None);
                    }
                }
            }
        }
    }
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            let (addr, offset, bytes, value) = match stmt {
                Stmt::Store {
                    kind,
                    addr,
                    offset,
                    value,
                } => (addr, *offset, kind.bytes(), value),
                Stmt::StoreBytes {
                    addr,
                    offset,
                    bytes,
                    value,
                } => (addr, *offset, *bytes, value),
                _ => continue,
            };
            let Expr::Var(base_var) = uncast(addr) else {
                continue;
            };
            let Some(&base_ty) = bases.get(base_var) else {
                continue;
            };
            let Some(kind) = expr_stated(value, &stated_vars) else {
                continue;
            };
            if stated_field_bytes(&kind) == Some(bytes) {
                note_stated_sign(&mut part.rows.stated_signs, (base_ty, offset), Some(kind));
            }
        }
    }
    // Also note field loads passed directly as single-cell arguments to a typed native.
    if names.natives_typed() {
        let mut visit_native = |e: &Expr| {
            let Expr::Call {
                callee: Callee::Native { hash, rva, .. },
                args,
                ..
            } = e
            else {
                return;
            };
            let hash = match *hash {
                0 => names.native_hashes.get(rva).copied().unwrap_or(0),
                h => h,
            };
            let Some(params) = names.native_signature(hash).and_then(|s| s.params.as_ref()) else {
                return;
            };
            if params.len() != args.len() {
                return;
            }
            for (arg, param) in args.iter().zip(params) {
                if param.ty.cells != 1 {
                    continue;
                }
                let Some(wanted) = stated_field_bytes(&param.ty.kind) else {
                    continue;
                };
                let Expr::Load { ty, addr, offset } = uncast(arg) else {
                    continue;
                };
                if ty.bytes() != wanted {
                    continue;
                }
                let Expr::Var(base_var) = uncast(addr) else {
                    continue;
                };
                let Some(&base_ty) = bases.get(base_var) else {
                    continue;
                };
                note_stated_sign(
                    &mut part.rows.stated_signs,
                    (base_ty, *offset),
                    Some(param.ty.kind.clone()),
                );
            }
        };
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                stmt.each_expr(&mut |top| top.walk(&mut visit_native));
            }
            if let Some(e) = block.term.expr() {
                e.walk(&mut visit_native);
            }
        }
    }
}

/// The exact field width a stated-grade kind may type on a `Kind::Unknown` field.
fn stated_field_bytes(kind: &Kind) -> Option<u32> {
    match kind {
        Kind::Bool => Some(1),
        Kind::I32 | Kind::U32 | Kind::F32 | Kind::Hash => Some(4),
        Kind::Vector | Kind::Handle => Some(16),
        _ => None,
    }
}

/// Merges one stated-grade field kind observation; conflicting kinds poison to `None`.
fn note_stated_sign(
    map: &mut BTreeMap<(TypeKey, u32), Option<Kind>>,
    place: (TypeKey, u32),
    kind: Option<Kind>,
) {
    match map.get_mut(&place) {
        None => {
            map.insert(place, kind);
        }
        Some(slot @ Some(_)) if *slot != kind => *slot = None,
        Some(_) => {}
    }
}

/// Applies unanimous stated-grade field kinds onto `Kind::Unknown` fields (and `Kind::U8` 1-byte fields with no non-bool numeric evidence for `Kind::Bool`) after proved settling, grading each in `project.stated.fields`, and promotes non-raw-dereferenced managed reference fields to `System.Object`.
pub fn apply_stated_fields(project: &mut Project) {
    project.stated.fields.clear();
    if !project.rows.stated_signs.is_empty() {
        let mut non_bool: BTreeSet<(TypeKey, u32)> = BTreeSet::new();
        for (ty, offset) in &project.rows.non_bool {
            let row = FieldFacts {
                offset: *offset,
                bytes: 1,
                kind: Kind::Unknown,
            };
            if let Some(owner) = declarer(&project.types, *ty, &row) {
                non_bool.insert((owner, *offset));
            }
        }
        for (ty, rows) in &project.rows.fields {
            if waits(*ty) {
                continue;
            }
            for row in rows {
                if row.bytes == 1 && row.kind == Kind::I8 {
                    if let Some(owner) = declarer(&project.types, *ty, row) {
                        non_bool.insert((owner, row.offset));
                    }
                }
            }
        }
        let mut by_owner: BTreeMap<(TypeKey, u32), Option<Kind>> = BTreeMap::new();
        for ((ty, offset), kind) in &project.rows.stated_signs {
            let Some(kind) = kind else {
                let row = FieldFacts {
                    offset: *offset,
                    bytes: 1,
                    kind: Kind::Unknown,
                };
                if let Some(owner) = declarer(&project.types, *ty, &row) {
                    note_stated_sign(&mut by_owner, (owner, *offset), None);
                }
                continue;
            };
            let Some(bytes) = stated_field_bytes(kind) else {
                continue;
            };
            let row = FieldFacts {
                offset: *offset,
                bytes,
                kind: Kind::Unknown,
            };
            if let Some(owner) = declarer(&project.types, *ty, &row) {
                note_stated_sign(&mut by_owner, (owner, *offset), Some(kind.clone()));
            }
        }
        for ((owner, offset), kind) in by_owner {
            let Some(kind) = kind else {
                continue;
            };
            let Some(bytes) = stated_field_bytes(&kind) else {
                continue;
            };
            let is_bool = kind == Kind::Bool;
            if is_bool && non_bool.contains(&(owner, offset)) {
                continue;
            }
            if let Some(fields) = project.fields.get_mut(&owner) {
                if let Some(field) = fields.iter_mut().find(|f| {
                    f.offset == offset
                        && f.bytes == bytes
                        && (f.kind == Kind::Unknown || (is_bool && f.kind == Kind::U8))
                }) {
                    field.kind = kind;
                    project
                        .stated
                        .fields
                        .entry(owner)
                        .or_default()
                        .insert(offset);
                }
            }
        }
    }
    promote_managed_fields(project);
}

/// Promotes 8-byte `Kind::Pointer` fields with managed reference evidence and no raw pointer
/// dereference or `void*` interaction anywhere in the project to `Kind::Object("System.Object")`.
pub fn promote_managed_fields(project: &mut Project) {
    let mut managed: BTreeSet<(TypeKey, u32)> = BTreeSet::new();
    let row8 = |offset: u32| FieldFacts {
        offset,
        bytes: 8,
        kind: Kind::Pointer,
    };
    for &(ty, offset) in &project.rows.managed_refs {
        if let Some(owner) = declarer(&project.types, ty, &row8(offset)) {
            managed.insert((owner, offset));
        }
    }
    for &(ty, offset) in project.rows.made.keys().chain(project.rows.held.keys()) {
        if let Some(owner) = declarer(&project.types, ty, &row8(offset)) {
            managed.insert((owner, offset));
        }
    }
    if managed.is_empty() {
        return;
    }
    let mut raw: BTreeSet<(TypeKey, u32)> = BTreeSet::new();
    for &(ty, offset) in &project.rows.raw_derefed {
        if let Some(owner) = declarer(&project.types, ty, &row8(offset)) {
            raw.insert((owner, offset));
        }
    }
    for (place, end) in project.rows.calls.reached(project) {
        if end > 0 {
            raw.insert(place);
        }
    }
    for seen in &project.rows.chained {
        if seen.links.last().is_some_and(|link| link.refers == UNTYPED) {
            if let Some((place, _)) = through_field(project, seen) {
                raw.insert(place);
            }
        }
    }
    for (owner, fields) in &mut project.fields {
        for field in fields.iter_mut() {
            if field.bytes == 8 && field.kind == Kind::Pointer {
                let place = (*owner, field.offset);
                if managed.contains(&place) && !raw.contains(&place) {
                    field.kind = Kind::Object(OBJECT.to_owned());
                }
            }
        }
    }
}

/// The parameters `f` leaves as they were handed, and what each variable only its assignments write is made of, as `seen` reads values: `None` where it may be anything.
// ⚠ A variable an address the function takes may reach may be written through it, and one of
// several cells holds no one reference.
fn assigned(f: &cfg::Function, seen: &mut Seen<'_>, project: &Project) {
    let mut reached = Reached {
        natives: true,
        ..Reached::default()
    };
    let mut targets: BTreeSet<Var> = BTreeSet::new();
    let mut sets: Vec<(Var, Option<&Expr>)> = Vec::new();
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign { target, value } => sets.push((*target, Some(value))),
                other => sets.extend(other.targets().iter().map(|target| (*target, None))),
            }
            targets.extend(stmt.targets().iter().copied());
            if let Some(var) = own_cell_store(stmt) {
                targets.insert(var);
                sets.push((var, None));
            }
            reached.stmt(stmt, &f.head, Some(project));
        }
        if let Some(e) = block.term.expr() {
            reached.expr(e, &f.head, Some(project));
        }
    }
    let frame = reached.finish();
    let one =
        |var: &Var| (f.head.vars.get(var)).is_none_or(|info| info.width == crate::ir::Width::Cell);
    seen.unchanged = (0..f.head.params)
        .filter(|n| {
            let var = Var::Param(*n);
            !targets.contains(&var) && !frame.reaches(var) && one(&var)
        })
        .collect();
    let sealed = |var: &Var| match var {
        Var::Local(_) | Var::Value { .. } | Var::Stack { .. } => !frame.reaches(*var) && one(var),
        Var::Param(_) | Var::Global { .. } => false,
    };
    for (target, _) in &sets {
        let held = sealed(target).then(Vec::new);
        seen.vars.insert(*target, held);
    }
    // A variable assigned once, a load of eight bytes through a base of known type, holds what
    // that field held at the load wherever the function reads it.
    let mut times: BTreeMap<Var, usize> = BTreeMap::new();
    for (target, _) in &sets {
        *times.entry(*target).or_default() += 1;
    }
    for (target, value) in &sets {
        let (Some(1), Some(value), true) = (times.get(target), value, sealed(target)) else {
            continue;
        };
        let Expr::Load {
            ty: Scalar::U64,
            addr,
            offset,
        } = uncast(value)
        else {
            continue;
        };
        let at = folded(addr, *offset);
        if let (Expr::Var(base), true) = (unmoved(addr), at != u32::MAX) {
            if seen.bases.contains_key(base) && !seen.bases.contains_key(target) {
                seen.copies.insert(*target, (*base, at));
            }
        }
    }
    // A variable the kinds pass types as an object that only an address handed to a native reaches.
    for (var, info) in &f.head.vars {
        let typed = object_of(project, &info.kind);
        if let (Some(key), true, false) = (typed, sealed(var), seen.bases.contains_key(var)) {
            seen.objects.insert(*var, key);
        }
    }
    for (var, info) in &f.head.vars {
        let Kind::Array(held) = &info.kind else {
            continue;
        };
        let (name, cells) = match &**held {
            Kind::Object(name) => (name, 0),
            Kind::Value { ty, cells } => (ty, *cells),
            _ => continue,
        };
        let key = TypeKey::of_name(name).filter(|key| key.builtin().is_none() && !waits(*key));
        if let (Some(key), true) = (key, sealed(var)) {
            seen.arrays.insert(*var, Origin::Array(key, cells));
        }
    }
    // Each round only adds to what a variable is made of, or makes it anything.
    let mut moving = true;
    for _ in 0..ROUNDS * 2 {
        moving = false;
        for (target, value) in &sets {
            let Some(Some(held)) = seen.vars.get(target).cloned() else {
                continue;
            };
            let mut joined = held.clone();
            let given = value.and_then(|value| seen.origins(value, 0));
            let next = match given {
                None => None,
                Some(given) => {
                    for origin in given {
                        if !joined.contains(&origin) {
                            joined.push(origin);
                        }
                    }
                    (joined.len() <= flows::UNION).then_some(joined)
                }
            };
            if next.as_ref() != Some(&held) {
                moving = true;
                seen.vars.insert(*target, next);
            }
        }
        if !moving {
            break;
        }
    }
    if moving {
        seen.vars.values_mut().for_each(|held| *held = None);
    }
}

/// Pre-scans `f` to populate `seen.delegate_builtins`, `seen.delegates`, `seen.made_arrays`,
/// `seen.single_field_loads`, and `seen.field_loads`.
fn prescan_vars(f: &cfg::Function, seen: &mut Seen<'_>, frame: &Frame) {
    let one = |var: Var| {
        f.head
            .vars
            .get(&var)
            .is_none_or(|info| info.width == crate::ir::Width::Cell)
    };
    let sealed = |var: Var| match var {
        Var::Local(_) | Var::Value { .. } | Var::Stack { .. } => !frame.reaches(var) && one(var),
        Var::Param(_) | Var::Global { .. } => false,
    };
    let mut sets: Vec<(Var, Option<&Expr>)> = Vec::new();
    let mut times: BTreeMap<Var, usize> = BTreeMap::new();
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign { target, value } => {
                    sets.push((*target, Some(value)));
                    *times.entry(*target).or_default() += 1;
                }
                other => {
                    for target in other.targets() {
                        sets.push((*target, None));
                        *times.entry(*target).or_default() += 1;
                    }
                }
            }
            if let Some(var) = own_cell_store(stmt) {
                sets.push((var, None));
                *times.entry(var).or_default() += 1;
            }
        }
    }
    // 1. Structurally identify builtin delegate types via `v = new builtin_T(); builtin_T.Ctor(v, target, fn_ref)`.
    let mut builtin_new: BTreeMap<Var, Option<u32>> = BTreeMap::new();
    for &(target, value) in &sets {
        let id = value.and_then(|v| match peel_ref(v) {
            Expr::NewObject(ty) if ty.id & BUILTIN != 0 => Some(ty.id & !BUILTIN),
            _ => None,
        });
        match builtin_new.get_mut(&target) {
            None => {
                builtin_new.insert(target, id);
            }
            Some(slot) if *slot != id => *slot = None,
            Some(_) => {}
        }
    }
    let mut check_delegate_ctor = |e: &Expr| {
        let Expr::Call {
            callee: Callee::Builtin { ty: builtin_ty, .. },
            args,
            ..
        } = e
        else {
            return;
        };
        let [obj, _target, fn_ref] = args.as_slice() else {
            return;
        };
        let is_fn_ref = matches!(
            peel_ref(fn_ref),
            Expr::FunctionRef { .. }
                | Expr::BuiltinFunctionRef { .. }
                | Expr::VirtualFunctionRef { .. }
        );
        if !is_fn_ref {
            return;
        }
        if let Expr::Var(v) = peel_ref(obj) {
            if builtin_new.get(v).copied().flatten() == Some(*builtin_ty) {
                seen.delegate_builtins.insert(*builtin_ty);
            }
        }
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            stmt.each_expr(&mut |top| top.walk(&mut check_delegate_ctor));
        }
        if let Some(e) = block.term.expr() {
            e.walk(&mut check_delegate_ctor);
        }
    }
    // 2. Seed `delegates` and `made_arrays` from `head.vars` (typed pass results).
    for (&var, info) in &f.head.vars {
        if frame.reaches(var) {
            continue;
        }
        match &info.kind {
            Kind::Object(name)
                if is_delegate_type_name(name, seen.names)
                    || TypeKey::of_name(name)
                        .and_then(TypeKey::builtin)
                        .is_some_and(|id| seen.delegate_builtins.contains(&(id & !BUILTIN))) =>
            {
                seen.delegates.insert(var);
            }
            Kind::Array(_) => {
                seen.made_arrays.insert(var, info.kind.clone());
            }
            _ => {}
        }
    }
    // Group assignments per sealed variable for delegate & array propagation.
    let mut by_var: BTreeMap<Var, Vec<Option<&Expr>>> = BTreeMap::new();
    for &(target, value) in &sets {
        if sealed(target) {
            by_var.entry(target).or_default().push(value);
        }
    }
    for _ in 0..8 {
        let before = (seen.delegates.len(), seen.made_arrays.len());
        for (&var, vals) in &by_var {
            if !seen.delegates.contains(&var) {
                let mut any_del = false;
                let mut all_ok = true;
                for val in vals {
                    match val {
                        Some(v) if seen.is_delegate_expr(v) => any_del = true,
                        Some(v) if is_zero(peel_ref(v)) => {}
                        _ => {
                            all_ok = false;
                            break;
                        }
                    }
                }
                if any_del && all_ok {
                    seen.delegates.insert(var);
                }
            }
            if !seen.made_arrays.contains_key(&var) {
                let mut found: Option<Kind> = None;
                let mut all_ok = true;
                for val in vals {
                    match val {
                        Some(v) => {
                            if let Some(arr) = seen.stored_array(v) {
                                if found.as_ref().is_some_and(|prev| *prev != arr) {
                                    all_ok = false;
                                    break;
                                }
                                found = Some(arr);
                            } else if !is_zero(peel_ref(v)) {
                                all_ok = false;
                                break;
                            }
                        }
                        None => {
                            all_ok = false;
                            break;
                        }
                    }
                }
                if all_ok {
                    if let Some(arr) = found {
                        seen.made_arrays.insert(var, arr);
                    }
                }
            }
        }
        if (seen.delegates.len(), seen.made_arrays.len()) == before {
            break;
        }
    }
    // 3. Collect direct 8-byte field loads into variables (`single_field_loads` and `field_loads`).
    for &(target, value) in &sets {
        let Some(value) = value else {
            continue;
        };
        if let Expr::Load {
            ty: Scalar::U64 | Scalar::I64,
            addr,
            offset,
        } = peel_ref(value)
        {
            if let Some((key, at, links, false)) = seen.place(addr, *offset, 8) {
                if links.is_empty() && key != UNTYPED && at >= seen.start(key) {
                    let entry = seen.field_loads.entry(target).or_default();
                    if !entry.contains(&(key, at)) && entry.len() < 16 {
                        entry.push((key, at));
                    }
                    if times.get(&target) == Some(&1) && sealed(target) {
                        seen.single_field_loads.insert(target, (key, at));
                    }
                }
            }
        }
    }
    // Propagate field loads across copies and `Select` so raw derefs on copies mark the source field.
    for _ in 0..4 {
        let mut changed = false;
        for &(target, value) in &sets {
            let Some(value) = value else {
                continue;
            };
            let places = seen.field_places(value);
            if !places.is_empty() {
                let entry = seen.field_loads.entry(target).or_default();
                for place in places {
                    if !entry.contains(&place) && entry.len() < 16 {
                        entry.push(place);
                        changed = true;
                    }
                }
            }
            if times.get(&target) == Some(&1)
                && sealed(target)
                && !seen.single_field_loads.contains_key(&target)
            {
                if let Expr::Var(src) = peel_ref(value) {
                    if let Some(&place) = seen.single_field_loads.get(src) {
                        seen.single_field_loads.insert(target, place);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Adds the rows, the truths and the objects stored the accesses of `f` through `bases`, stack `value_locals` and the elements of the arrays `elements` holds show; a base of a type in `values` points at a value held in place, and `settled`, where given, types the fields loaded below a base.
#[allow(clippy::too_many_arguments)]
fn seen_through(
    project: &mut Project,
    f: &cfg::Function,
    bases: &BTreeMap<Var, TypeKey>,
    value_locals: &BTreeMap<Var, TypeKey>,
    elements: &BTreeMap<Var, TypeKey>,
    values: &BTreeSet<TypeKey>,
    frame: &Frame,
    settled: Option<&Project>,
    names: Option<&crate::Names>,
) {
    // ⚠ A second reading notes every reference store, through a base of no known type too.
    if bases.is_empty() && value_locals.is_empty() && elements.is_empty() && settled.is_none() {
        return;
    }
    let mut seen = Seen {
        bases,
        value_locals,
        elements,
        project: settled,
        names,
        values,
        head: &f.head,
        rows: Vec::new(),
        truths: Vec::new(),
        tested: BTreeSet::new(),
        non_bool: Vec::new(),
        made: Vec::new(),
        held: Vec::new(),
        chained: Vec::new(),
        flows: Vec::new(),
        unchanged: BTreeSet::new(),
        vars: BTreeMap::new(),
        arrays: BTreeMap::new(),
        objects: BTreeMap::new(),
        copies: BTreeMap::new(),
        calls: Calls::default(),
        delegate_builtins: BTreeSet::new(),
        delegates: BTreeSet::new(),
        made_arrays: BTreeMap::new(),
        single_field_loads: BTreeMap::new(),
        field_loads: BTreeMap::new(),
        field_arrays: Vec::new(),
        field_array_elems: Vec::new(),
        managed_refs: Vec::new(),
        raw_derefed: Vec::new(),
    };
    if let Some(settled) = settled {
        assigned(f, &mut seen, settled);
    }
    prescan_vars(f, &mut seen, frame);
    let own = FunctionKey::new(f.head.program, f.head.at);
    let own_result = settled.and_then(|p| {
        p.signatures
            .get(&own)
            .filter(|sig| signatures::settled(sig) && sig.returns == 1)
            .map(|sig| &sig.result)
            .or_else(|| p.slot_results.get(&own))
    });
    let returns_bool = own_result == Some(&Kind::Bool);
    let returns_ptr = own_result == Some(&Kind::Pointer);
    let returns_obj = matches!(own_result, Some(Kind::Object(name)) if name == OBJECT);
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            seen.stmt(stmt);
        }
        match &block.term {
            cfg::Terminator::Branch { cond, .. } => seen.mark_tested(cond),
            cfg::Terminator::Return(Some(val)) => {
                if returns_bool {
                    seen.mark_tested(val);
                }
                if returns_ptr {
                    seen.mark_raw_deref(val);
                } else if returns_obj {
                    seen.mark_managed_ref(val);
                }
            }
            _ => {}
        }
        if let Some(e) = block.term.expr() {
            // ⚠ An address handed on in a test, a switch's value or a returned value is lent
            // as one in a statement is.
            seen.lends(None, &[e]);
            seen.expr(e);
        }
        // A switch reads what it is given as an `int`.
        if let cfg::Terminator::Switch { value, .. } = &block.term {
            seen.operand(&Kind::I32, value, false);
            seen.non_bool_load(value);
        }
    }
    for (key, row) in seen.rows {
        note(project, key, row);
    }
    for (place, truth) in seen.truths {
        *project.truths.entry(place).or_insert(true) &= truth;
    }
    project.rows.non_bool.extend(seen.non_bool);
    for (place, kind) in seen.field_arrays {
        note_array(&mut project.rows.arrays, place, kind);
    }
    for (place, elem) in seen.field_array_elems {
        note_array_elem(&mut project.rows.array_elems, place, elem);
    }
    project.rows.managed_refs.extend(seen.managed_refs);
    project.rows.raw_derefed.extend(seen.raw_derefed);
    for (key, offset, ty) in seen.made {
        project
            .rows
            .made
            .entry((key, offset))
            .or_default()
            .insert(ty);
    }
    for (key, offset, ty) in seen.held {
        let held = project.rows.held.entry((key, offset)).or_default();
        held.insert(ty);
    }
    project.rows.chained.extend(seen.chained);
    project.rows.flows.extend(seen.flows);
    project.rows.calls.absorb(seen.calls);
}

/// Notes every reference store of a function a second reading leaves out, and every address it hands on, as one through a base of no known type.
pub fn unread_stores(part: &mut Project, f: &cfg::Function) {
    let function = FunctionKey::new(f.head.program, f.head.at);
    let mut flow = |addr: &Expr, offset: u32, does: Does| {
        if !in_place(addr) {
            part.rows.flows.push(Flow {
                function,
                base: Origin::Any,
                offset: folded(addr, offset),
                does,
            });
        }
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Store {
                    kind: StoreKind::Ref,
                    addr,
                    offset,
                    ..
                } => flow(addr, *offset, Does::Store(None)),
                Stmt::Store {
                    kind: StoreKind::U64,
                    addr,
                    offset,
                    ..
                } => flow(addr, *offset, Does::Cover(8)),
                Stmt::StoreBytes {
                    addr,
                    offset,
                    bytes,
                    ..
                } => flow(addr, *offset, Does::Cover(*bytes)),
                _ => {}
            }
            for e in lent(Some(stmt), &tops_of(stmt)) {
                flow(e, 0, Does::Lend);
            }
        }
        if let Some(e) = block.term.expr() {
            for e in lent(None, &[e]) {
                flow(e, 0, Does::Lend);
            }
        }
    }
}

/// The functions of `program` a second reading reads whole, of those `lifted` gives: what a function left out for its fault handler or one that does not lift may store or hand on is noted in `part`.
pub fn read_whole(
    part: &mut Project,
    program: &Program,
    project: &Project,
    lifted: Vec<Result<lift::Lifted, lift::LiftError>>,
) -> Vec<lift::Lifted> {
    let mut whole = Vec::with_capacity(lifted.len());
    for (one, row) in lifted.into_iter().zip(&program.functions) {
        match one {
            Ok(one) if one.regions.is_empty() => whole.push(one),
            Ok(one) => {
                unread_stores(part, &one.function);
                unread_truths(part, &one.function, project);
            }
            Err(_) => unlifted_function(part, program, project, row),
        }
    }
    whole
}

/// Notes the 1-byte truth and non-bool numeric evidence of a function left out of the typed reading for its fault handler, without adding its rows or flows.
fn unread_truths(part: &mut Project, f: &cfg::Function, project: &Project) {
    let own = FunctionKey::new(f.head.program, f.head.at);
    let object = |key: TypeKey| project.types.get(&key).is_some_and(|ty| !ty.is_value());
    let receiver = (project.members.get(&own))
        .filter(|member| !member.is_static && f.head.params > 0)
        .map(|member| member.owner)
        .filter(|owner| project.types.contains_key(owner));
    let values: BTreeSet<TypeKey> = receiver
        .filter(|owner| !object(*owner))
        .into_iter()
        .collect();
    let sets = Sets::of(f, Some(project));
    let bases = sets.bases(receiver);
    if bases.is_empty() {
        return;
    }
    let mut tmp = Project::default();
    seen_through(
        &mut tmp,
        f,
        &bases,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &values,
        &sets.frame,
        Some(project),
        None,
    );
    for (place, truth) in tmp.truths {
        *part.truths.entry(place).or_insert(true) &= truth;
    }
    part.rows.chained.extend(
        tmp.rows
            .chained
            .into_iter()
            .filter(|seen| matches!(seen.fact, Fact::Truth(_, _))),
    );
    part.rows.non_bool.extend(tmp.rows.non_bool);
    part.rows.raw_derefed.extend(tmp.rows.raw_derefed);
}

/// Notes what the function of `program` at `row`, which does not lift, may store, by its instructions where they decode.
pub fn unlifted_function(
    part: &mut Project,
    program: &Program,
    project: &Project,
    row: &FunctionRow,
) {
    let insns = decode::function_in(program, project, row).ok();
    let ops: Option<Vec<Op>> =
        insns.map(|insns| insns.into_iter().flat_map(|insn| insn.ops).collect());
    unlifted_stores(part, ops.as_deref());
}

/// The times [`settle_again`] settles the fields at most.
const SETTLINGS: usize = 4;

/// Settles the fields of a refined `project` again, and the parameters the calls type, until the fields no longer change: a parameter so typed is a base more stores go through.
pub fn settle_again(project: &mut Project) {
    for _ in 0..SETTLINGS {
        let before = project.fields.clone();
        refine(project, Vec::new());
        signatures::by_calls(project);
        if project.fields == before {
            break;
        }
    }
}

/// Notes in a settled project that code no reading saw may store into any field; whether the project holds the ways into its fields, and so must be settled again.
pub fn left_unread(project: &mut Project) -> bool {
    unlifted_stores(project, None);
    !project.rows.flows.is_empty()
}

/// Notes the reference stores of a function that does not lift, by its instructions where they decode: each at its offset where no address is moved, and anywhere where one is, since a moved address may also be handed on.
pub fn unlifted_stores(project: &mut Project, ops: Option<&[Op]>) {
    let unread = &mut project.rows.unread;
    let Some(ops) = ops else {
        unread.insert(u32::MAX);
        return;
    };
    if ops.iter().any(|op| matches!(op, Op::ByteOffset)) {
        unread.insert(u32::MAX);
        return;
    }
    for op in ops {
        let (offset, bytes) = match op {
            Op::Store {
                kind: StoreKind::Ref | StoreKind::U64,
                offset,
            } => (*offset, 8),
            Op::StoreBytes { offset, bytes, .. } => (*offset, *bytes),
            _ => continue,
        };
        flows::cover(unread, offset, bytes);
    }
}

/// The addresses moved from a base that `stmt`, where given, and the expressions `tops` do more with than load or store through or hand to a native.
// ⚠ A native is handed an address to read or write the engine's values there: it is declared with
// no parameter of a script's class, so it writes no such reference.
fn lent<'e>(stmt: Option<&'e Stmt>, tops: &[&'e Expr]) -> Vec<&'e Expr> {
    let mut used: BTreeSet<*const Expr> = BTreeSet::new();
    let chain = |addr: &Expr, used: &mut BTreeSet<*const Expr>| {
        let mut at = addr;
        for _ in 0..NESTED {
            used.insert(std::ptr::from_ref(at));
            match at {
                Expr::ByteOffset { addr, .. } => at = &**addr,
                _ => break,
            }
        }
    };
    if let Some(
        Stmt::Store { addr, .. }
        | Stmt::StoreBytes { addr, .. }
        | Stmt::StoreF32Slots { addr, .. }
        | Stmt::ZeroBytes { addr, .. }
        | Stmt::StepI32 { addr, .. },
    ) = stmt
    {
        chain(addr, &mut used);
    }
    for top in tops {
        top.walk(&mut |e| match e {
            Expr::Load { addr, .. } | Expr::LoadBytes { addr, .. } => chain(addr, &mut used),
            Expr::Call {
                callee: Callee::Native { .. },
                args,
                ..
            } => {
                for arg in args {
                    chain(arg, &mut used);
                }
            }
            _ => {}
        });
    }
    let mut lent = Vec::new();
    for top in tops {
        top.walk(&mut |e| {
            if let Expr::ByteOffset { .. } = e {
                if !used.contains(&std::ptr::from_ref(e)) {
                    chain(e, &mut used);
                    lent.push(e);
                }
            }
        });
    }
    lent
}

/// Every expression `stmt` holds at its top.
fn tops_of(stmt: &Stmt) -> Vec<&Expr> {
    let mut tops = Vec::new();
    stmt.each_expr(&mut |top| tops.push(top));
    tops
}

/// Whether `addr`, under its constant moves, is the address of a variable or of an array's element: a place a value lies in and no object.
fn in_place(addr: &Expr) -> bool {
    let mut at = addr;
    while let Expr::ByteOffset { addr, .. } = at {
        at = &**addr;
    }
    let element =
        matches!(at, Expr::Call { callee: Callee::Intrinsic { name, .. }, .. } if name == ELEMENT);
    element || matches!(at, Expr::AddrOf { .. })
}

/// The offset an access at `offset` from `addr` lands at from the base under the constant moves of `addr`; `u32::MAX` where a move is no constant.
fn folded(addr: &Expr, offset: u32) -> u32 {
    let (mut addr, mut at) = (addr, Some(offset));
    while let Expr::ByteOffset {
        addr: inner,
        offset: by,
    } = addr
    {
        let by = match &**by {
            Expr::Const(c) => u32::try_from(c.bits).ok(),
            _ => None,
        };
        at = at.zip(by).and_then(|(at, by)| at.checked_add(by));
        addr = &**inner;
    }
    at.unwrap_or(u32::MAX)
}

/// Moves the fields of `from` into `into`: a type both hold has the rows of both, each once.
pub fn absorb(into: &mut Project, from: &mut Project) {
    for (key, rows) in std::mem::take(&mut from.fields) {
        if waits(key) {
            continue;
        }
        for row in rows {
            note(into, key, row);
        }
    }
    for (place, truth) in std::mem::take(&mut from.truths) {
        *into.truths.entry(place).or_insert(true) &= truth;
    }
    for (place, types) in std::mem::take(&mut from.rows.held) {
        into.rows.held.entry(place).or_default().extend(types);
    }
    for (place, types) in std::mem::take(&mut from.rows.made) {
        into.rows.made.entry(place).or_default().extend(types);
    }
    into.rows.stated.append(&mut from.rows.stated);
    into.rows.chained.append(&mut from.rows.chained);
    into.rows.flows.append(&mut from.rows.flows);
    into.rows.calls.absorb(std::mem::take(&mut from.rows.calls));
    into.rows.unread.append(&mut from.rows.unread);
    for (place, kind) in std::mem::take(&mut from.rows.stated_signs) {
        note_stated_sign(&mut into.rows.stated_signs, place, kind);
    }
    into.rows.non_bool.append(&mut from.rows.non_bool);
    for (place, kind) in std::mem::take(&mut from.rows.arrays) {
        note_array(&mut into.rows.arrays, place, kind);
    }
    for (place, elem) in std::mem::take(&mut from.rows.array_elems) {
        note_array_elem(&mut into.rows.array_elems, place, elem);
    }
    into.rows.managed_refs.append(&mut from.rows.managed_refs);
    into.rows.raw_derefed.append(&mut from.rows.raw_derefed);
}

/// What a member table's field of another program's type holds, where a settled project knows that type: the value in place, or a reference to an object.
fn stated_kind(project: &Project, stated: &Stated) -> Option<Kind> {
    let key = project.type_key(stated.program, stated.id)?;
    if key.builtin().is_some() || waits(key) {
        return None;
    }
    let facts = project.types.get(&key)?;
    match (facts.is_value(), stated.bytes) {
        (true, bytes) => Some(Kind::Value {
            ty: key.to_string(),
            cells: bytes.div_ceil(8),
        }),
        (false, 8) => Some(Kind::Object(key.to_string())),
        (false, _) => None,
    }
}

/// The type that declares the field a row was seen as on `key`: the furthest base type the field still lies in; `None` for a row `key` itself does not hold.
// A type's fields lie after its base type's, so what ends within the base is the base's. A value
// held in place has no header: its bytes are its fields'.
pub(crate) fn declarer(
    types: &BTreeMap<TypeKey, TypeFacts>,
    key: TypeKey,
    row: &FieldFacts,
) -> Option<TypeKey> {
    let end = u64::from(row.offset) + u64::from(row.bytes);
    let holds = |ty: &TypeFacts| {
        let header = if ty.is_value() { 0 } else { HEADER };
        end <= u64::from(header) + u64::from(ty.byte_size)
    };
    let mut owner = key;
    let mut facts = types.get(&key);
    if facts.is_some_and(|ty| !holds(ty)) {
        return None;
    }
    // ⚠ The builtin a value type derives from holds none of its bytes.
    if facts.is_some_and(TypeFacts::is_value) {
        return Some(owner);
    }
    for _ in 0..MAX_BASES {
        let Some(base) = facts.and_then(|ty| ty.base) else {
            break;
        };
        let above = types.get(&base);
        if !above.is_some_and(holds) {
            break;
        }
        (owner, facts) = (base, above);
    }
    Some(owner)
}

/// What two kinds seen of one field say together; `None` where they disagree.
fn both(a: Kind, b: &Kind) -> Option<Kind> {
    let named = |kind: &Kind| matches!(kind, Kind::Object(_) | Kind::String | Kind::Array(_));
    match (a, b) {
        (a, b) if a == *b => Some(a),
        (Kind::Unknown, b) => Some(b.clone()),
        (a, Kind::Unknown) => Some(a),
        // A reference, and what one store says it refers to.
        (Kind::Pointer, b) if named(b) => Some(b.clone()),
        (a, Kind::Pointer) if named(&a) => Some(a),
        // Two references that say other things of what they refer to are a reference and no more.
        (a, b) if named(&a) && named(b) => Some(Kind::Pointer),
        // Cells held in place, and the type a member table gives them.
        (Kind::Aggregate(n), Kind::Value { cells, .. }) if n == *cells => Some(b.clone()),
        (Kind::Value { ty, cells }, Kind::Aggregate(n)) if cells == *n => {
            Some(Kind::Value { ty, cells })
        }
        _ => None,
    }
}

/// The most derived of the types `called` that is each of them and that each of the types `made` is; `None` where none is.
// A call is made as the field's type or one above it, and an object stored is of the field's type
// or one below it. ⚠ Only a call names the type: a store through a base of no proved type is never
// seen, so the objects stored that are seen can only rule a type out.
fn narrowest(
    project: &Project,
    called: &BTreeSet<TypeKey>,
    made: &BTreeSet<TypeKey>,
) -> Option<TypeKey> {
    if called.len().saturating_add(made.len()) > RECEIVERS {
        return None;
    }
    let fits = |ty: TypeKey| {
        called.iter().all(|other| project.is_a(ty, *other))
            && made.iter().all(|object| project.is_a(*object, ty))
    };
    called.iter().copied().find(|ty| fits(*ty))
}

/// The one field the rows seen at an offset make: none where two widths were seen, and of no kind where two kinds were.
// A reference is of the most derived type the calls on it are made as, where every object stored
// in it is one; where there is none it is a reference and no more.
fn agreed(project: &Project, rows: &[FieldFacts], made: &BTreeSet<TypeKey>) -> Option<FieldFacts> {
    let first = rows.first()?;
    if rows.iter().any(|row| row.bytes != first.bytes) {
        return None;
    }
    let mut called: BTreeSet<TypeKey> = BTreeSet::new();
    let mut kind = Some(Kind::Unknown);
    for row in rows {
        let script = match &row.kind {
            Kind::Object(name) => TypeKey::of_name(name),
            _ => None,
        };
        if let Some(key) = script {
            called.insert(key);
        }
        kind = kind.and_then(|known| match script {
            Some(_) => both(known, &Kind::Pointer),
            None => both(known, &row.kind),
        });
    }
    // ⚠ Only a reference of eight bytes is stored an object.
    let empty = BTreeSet::new();
    let made = if first.bytes == 8 { made } else { &empty };
    let kind = match (kind, called.is_empty() && made.is_empty()) {
        (Some(kind), true) => kind,
        (Some(Kind::Pointer), false) => match narrowest(project, &called, made) {
            Some(key) => Kind::Object(key.to_string()),
            None => Kind::Pointer,
        },
        // A string or an array by one row and an object of a script type by another.
        (Some(_), false) => Kind::Pointer,
        (None, _) => Kind::Unknown,
    };
    Some(FieldFacts {
        offset: first.offset,
        bytes: first.bytes,
        kind,
    })
}

/// Once every part is in: one field an offset, by rising offset, with the kind every access agrees on, under the type that declares it.
// ⚠ An offset seen at two widths has no field: each access of it keeps the form it has.
pub fn settle(project: &mut Project) {
    settle_argued(project, &Through::default());
}

/// What code reaches through reference fields, by the declaring type and the offset of each field: worked out by [`refine`] from what was read through fields.
#[derive(Default)]
struct Through {
    /// The argument of a generic instance each of its fields holds, where code reaches past the type the calls name.
    argued: BTreeMap<(TypeKey, u32), TypeKey>,
    /// The bytes from the start of what a reference field of no proved type refers to that code reaches through it.
    reached: BTreeMap<(TypeKey, u32), u64>,
}

/// [`settle`], with what code reaches through the fields: each field of a generic instance `through` argues holds the instance's argument, as long as every call and every object stored agrees, and a field no call or way in types that code reaches through holds a type that holds what it reaches.
fn settle_argued(project: &mut Project, through: &Through) {
    let flows = std::mem::take(&mut project.rows.flows);
    let unread = std::mem::take(&mut project.rows.unread);
    let arrays = std::mem::take(&mut project.rows.arrays);
    let array_elems = std::mem::take(&mut project.rows.array_elems);
    settle_core(
        project,
        through,
        &flows,
        &unread,
        &arrays,
        &array_elems,
        true,
    );
    project.rows.flows = flows;
    project.rows.unread = unread;
    project.rows.arrays = arrays;
    project.rows.array_elems = array_elems;
}

/// Core layout settling against `flows`, `unread`, and array evidence; when `keep_rows` is false, scratch rows are not copied back into `project.rows`.
fn settle_core(
    project: &mut Project,
    through: &Through,
    flows: &[Flow],
    unread: &BTreeSet<u32>,
    arrays: &BTreeMap<(TypeKey, u32), Option<Kind>>,
    array_elems: &BTreeMap<(TypeKey, u32), ArrayElem>,
    keep_rows: bool,
) {
    let argued = &through.argued;
    // A member table's field of another program's type, now that the type is known.
    for stated in std::mem::take(&mut project.rows.stated) {
        if let Some(kind) = stated_kind(project, &stated) {
            let row = FieldFacts {
                offset: stated.offset,
                bytes: stated.bytes,
                kind,
            };
            note(project, stated.owner, row);
        }
    }
    // Kept, so that [`refine`] settles them again with more.
    let stored = std::mem::take(&mut project.rows.made);
    let proved = std::mem::take(&mut project.rows.held);
    let chained = std::mem::take(&mut project.rows.chained);
    if keep_rows {
        project.rows = Rows {
            fields: project.fields.clone(),
            truths: project.truths.clone(),
            made: stored.clone(),
            held: proved.clone(),
            stated: Vec::new(),
            chained,
            flows: Vec::new(),
            unread: BTreeSet::new(),
            calls: std::mem::take(&mut project.rows.calls),
            stated_signs: std::mem::take(&mut project.rows.stated_signs),
            non_bool: std::mem::take(&mut project.rows.non_bool),
            arrays: BTreeMap::new(),
            array_elems: BTreeMap::new(),
            managed_refs: std::mem::take(&mut project.rows.managed_refs),
            raw_derefed: std::mem::take(&mut project.rows.raw_derefed),
        };
    }
    // The objects stored in each field, under the type that declares it.
    let mut made: BTreeMap<(TypeKey, u32), BTreeSet<TypeKey>> = BTreeMap::new();
    for ((key, offset), types) in stored {
        let row = FieldFacts {
            offset,
            bytes: 8,
            kind: Kind::Pointer,
        };
        if let Some(owner) = declarer(&project.types, key, &row) {
            made.entry((owner, offset)).or_default().extend(types);
        }
    }
    // With them, the types every object stored is of, for a field that code reaches through.
    let mut held = made.clone();
    for ((key, offset), types) in proved {
        let row = FieldFacts {
            offset,
            bytes: 8,
            kind: Kind::Pointer,
        };
        if let Some(owner) = declarer(&project.types, key, &row) {
            held.entry((owner, offset)).or_default().extend(types);
        }
    }
    let mut seen: BTreeMap<TypeKey, BTreeMap<u32, Vec<FieldFacts>>> = BTreeMap::new();
    for (key, rows) in std::mem::take(&mut project.fields) {
        if waits(key) {
            continue;
        }
        for row in rows {
            if let Some(owner) = declarer(&project.types, key, &row) {
                let at = seen.entry(owner).or_default().entry(row.offset);
                let held = at.or_default();
                if !held.contains(&row) {
                    held.push(row);
                }
            }
        }
    }
    // A byte every access of which, in every program, is of a truth.
    let mut truths: BTreeMap<(TypeKey, u32), bool> = BTreeMap::new();
    for ((key, offset), truth) in std::mem::take(&mut project.truths) {
        let row = FieldFacts {
            offset,
            bytes: 1,
            kind: Kind::Unknown,
        };
        if let Some(owner) = declarer(&project.types, key, &row) {
            *truths.entry((owner, offset)).or_insert(true) &= truth;
        }
    }
    let known: &Project = project;
    let none = BTreeSet::new();
    let mut settled = BTreeMap::new();
    // The reference fields of a class no call names a type of, which the stores may type, and
    // the fields the calls type, whatever is stored.
    let mut open: BTreeSet<(TypeKey, u32)> = BTreeSet::new();
    let mut called: BTreeMap<(TypeKey, u32), TypeKey> = BTreeMap::new();
    for (owner, offsets) in seen {
        let mut fields: Vec<FieldFacts> = offsets
            .into_iter()
            .filter_map(|(offset, rows)| {
                let stored = made.get(&(owner, offset)).unwrap_or(&none);
                let callless = !rows.iter().any(|row| matches!(row.kind, Kind::Object(_)));
                let mut field = agreed(known, &rows, stored)?;
                if let (Some(held), Kind::Object(name)) =
                    (argued.get(&(owner, offset)), &field.kind)
                {
                    let called = TypeKey::of_name(name);
                    let fits = called.is_some_and(|ty| known.is_a(*held, ty))
                        && stored.iter().all(|object| known.is_a(*object, *held));
                    if fits {
                        field.kind = Kind::Object(held.to_string());
                    }
                }
                match (&field.kind, field.bytes) {
                    (Kind::Pointer, 8) if callless => {
                        open.insert((owner, offset));
                    }
                    (Kind::Object(name), 8) => {
                        if let Some(key) = TypeKey::of_name(name) {
                            called.insert((owner, offset), key);
                        }
                    }
                    _ => {}
                }
                Some(field)
            })
            .collect();
        // ⚠ Not a signed byte: its loads widen it by its sign, which a truth has no use for.
        for field in &mut fields {
            let unsigned = matches!(field.kind, Kind::U8 | Kind::Unknown);
            let truth = truths.get(&(owner, field.offset)) == Some(&true);
            if field.bytes == 1 && unsigned && truth {
                field.kind = Kind::Bool;
            }
        }
        if !fields.is_empty() {
            settled.insert(owner, fields);
        }
    }
    // Aggregate array evidence by declaring owner type.
    let mut arrays_by_owner: BTreeMap<(TypeKey, u32), Option<Kind>> = BTreeMap::new();
    for ((key, offset), kind) in arrays {
        let row = FieldFacts {
            offset: *offset,
            bytes: 8,
            kind: Kind::Pointer,
        };
        if let Some(owner) = declarer(&known.types, *key, &row) {
            note_array(&mut arrays_by_owner, (owner, *offset), kind.clone());
        }
    }
    let mut elems_by_owner: BTreeMap<(TypeKey, u32), ArrayElem> = BTreeMap::new();
    for ((key, offset), elem) in array_elems {
        let row = FieldFacts {
            offset: *offset,
            bytes: 8,
            kind: Kind::Pointer,
        };
        if let Some(owner) = declarer(&known.types, *key, &row) {
            note_array_elem(&mut elems_by_owner, (owner, *offset), *elem);
        }
    }
    let (solved, flow_held) = flows::solve(
        known,
        flows,
        unread,
        &called,
        &open,
        &through.reached,
        &held,
    );
    for (place, types) in flow_held {
        held.entry(place).or_default().extend(types);
    }
    for (owner, fields) in &mut settled {
        for field in fields.iter_mut() {
            let place = (*owner, field.offset);
            if let Some(kind) = solved.get(&place) {
                field.kind = kind.clone();
            }
            let reached = through.reached.get(&place);
            if let (Kind::Pointer, true, Some(end)) = (&field.kind, open.contains(&place), reached)
            {
                let stored = held.get(&place).unwrap_or(&none);
                if let Some(held) = holder(known, stored, *end) {
                    field.kind = Kind::Object(held.to_string());
                }
            }
            if field.bytes == 8
                && field.kind == Kind::Pointer
                && made.get(&place).is_none_or(BTreeSet::is_empty)
                && !called.contains_key(&place)
            {
                if let Some(Some(arr_kind)) = arrays_by_owner.get(&place) {
                    field.kind = arr_kind.clone();
                } else if let Some(scalar) = elems_by_owner.get(&place).and_then(|e| e.scalar()) {
                    field.kind = Kind::Array(Box::new(scalar.kind()));
                }
            }
        }
    }
    project.fields = settled;
}

/// The type a reference field holds that the objects `stored` in it are put and that code reaches `end` bytes into through it: the least derived type above an object stored that holds those bytes.
// The code casts where its source does, so the field's declared type holds every byte reached
// through it, and is above every object stored: a class with bytes, on the line of bases of any
// object stored, so at or below the least derived type there that holds them.
fn holder(project: &Project, stored: &BTreeSet<TypeKey>, end: u64) -> Option<TypeKey> {
    let first = *stored.first()?;
    if end <= u64::from(HEADER) || !holds_bytes(project, first, end) {
        return None;
    }
    let mut held = first;
    for _ in 0..MAX_BASES {
        let base = project.types.get(&held).and_then(|facts| facts.base);
        match base {
            Some(base) if holds_bytes(project, base, end) => held = base,
            _ => break,
        }
    }
    let open = project.types.get(&held).is_some_and(|f| f.parameters > 0);
    let named = held.builtin().is_none() && !waits(held) && !open;
    let all = stored.iter().all(|object| project.is_a(*object, held));
    (named && all).then_some(held)
}

/// Adds the rows, the truths and the objects stored of `parts`, each read by [`of_typed_function`], to those the fields of `project` were settled from, and settles them again.
// ⚠ What was read through a field holds only while that field refers to the type it did then,
// and settling it in may change the field: it is settled in until what holds is what was
// settled, and left out where that takes more than a few rounds.
pub fn refine(project: &mut Project, parts: Vec<Project>) {
    let Rows {
        fields,
        truths,
        made,
        held,
        stated,
        mut chained,
        flows,
        unread,
        calls,
        stated_signs,
        non_bool,
        arrays,
        array_elems,
        managed_refs,
        raw_derefed,
    } = std::mem::take(&mut project.rows);
    project.rows.unread = unread;
    project.rows.calls = calls;
    project.rows.stated_signs = stated_signs;
    project.rows.non_bool = non_bool;
    project.rows.arrays = arrays;
    project.rows.array_elems = array_elems;
    project.rows.managed_refs = managed_refs;
    project.rows.raw_derefed = raw_derefed;
    // ⚠ The parts are a whole reading: what an earlier one saw of the ways into the fields and of
    // whether a byte is a truth, through bases and kinds it typed less, is read again.
    if parts.is_empty() {
        project.rows.flows = flows;
        project.truths = truths;
    } else {
        project.truths.clear();
        chained.retain(|seen| !matches!(seen.fact, Fact::Truth(_, _)));
    }
    project.fields = fields;
    project.rows.made = made;
    project.rows.held = held;
    project.rows.stated = stated;
    project.rows.chained = chained;
    for mut part in parts {
        absorb(project, &mut part);
    }
    let chained = std::mem::take(&mut project.rows.chained);
    let mut through = Through {
        argued: argued(project, &chained),
        reached: reached(project, &chained),
    };
    for (field, end) in project.rows.calls.reached(project) {
        let held = through.reached.entry(field).or_default();
        *held = (*held).max(end);
    }
    settle_argued(project, &through);
    // ⚠ The facts as read are kept: what is argued is worked out again from them each time.
    let reached = past(project, &chained, &through.argued);
    let plain = std::mem::take(&mut project.rows);
    let mut applied = vec![false; reached.len()];
    let mut agrees = false;
    for _ in 0..ROUNDS {
        let held = holding(project, &reached);
        if held == applied {
            agrees = true;
            break;
        }
        applied = held;
        let facts = reached
            .iter()
            .zip(&applied)
            .filter_map(|(seen, on)| on.then_some(&seen.fact));
        settle_with(project, &plain, facts, &through);
    }
    if !agrees {
        settle_with(project, &plain, std::iter::empty::<&Fact>(), &through);
    }
    project.rows = Rows { chained, ..plain };
}

/// Settles the fields of `project` from `plain`, the rows they were settled from, and `facts` besides, with the fields `argued` names.
fn settle_with<'a>(
    project: &mut Project,
    plain: &Rows,
    facts: impl Iterator<Item = &'a Fact>,
    through: &Through,
) {
    project.fields = plain.fields.clone();
    project.truths = plain.truths.clone();
    project.rows.made = plain.made.clone();
    project.rows.held = plain.held.clone();
    // The ways in are read with the values each parameter is handed the address of.
    project.rows.calls.places = plain.calls.places.clone();
    for fact in facts {
        match fact {
            Fact::Row(key, row) => note(project, *key, row.clone()),
            Fact::Truth(place, truth) => {
                *project.truths.entry(*place).or_insert(true) &= *truth;
            }
            Fact::Made(place, ty) => {
                project.rows.made.entry(*place).or_default().insert(*ty);
            }
            Fact::Held(place, ty) => {
                project.rows.held.entry(*place).or_default().insert(*ty);
            }
        }
    }
    settle_core(
        project,
        through,
        &plain.flows,
        &plain.unread,
        &plain.arrays,
        &plain.array_elems,
        false,
    );
}

/// The field each fact read through a field last went through, as the declaring type and the offset, and the bytes the fact reaches past the start of what that field refers to.
fn through_field(project: &Project, seen: &Chained) -> Option<((TypeKey, u32), u64)> {
    let link = seen.links.last()?;
    let row = FieldFacts {
        offset: link.offset,
        bytes: 8,
        kind: Kind::Pointer,
    };
    let owner = declarer(&project.types, link.ty, &row)?;
    let end = match &seen.fact {
        Fact::Row(_, row) => u64::from(row.offset) + u64::from(row.bytes),
        Fact::Truth((_, offset), _) => u64::from(*offset) + 1,
        Fact::Made((_, offset), _) | Fact::Held((_, offset), _) => u64::from(*offset) + 8,
    };
    Some(((owner, link.offset), end))
}

/// Whether an object of `ty` holds `end` bytes from its start.
fn holds_bytes(project: &Project, ty: TypeKey, end: u64) -> bool {
    let facts = project.types.get(&ty);
    facts.is_some_and(|facts| {
        !facts.is_value() && end <= u64::from(HEADER) + u64::from(facts.byte_size)
    })
}

/// The argument each reference field of a generic instance holds, where code reaches through the field past the bytes of the type it was read as, and of the instance's arguments exactly one is that type and holds every byte reached.
// The compiled code casts where its source does, so bytes reached through a field with no cast are
// a member of the type the source declares the field: one the type the calls name lacks is one
// the generic's type parameter, which the instance names, has.
fn argued(project: &Project, chained: &[Chained]) -> BTreeMap<(TypeKey, u32), TypeKey> {
    // The types each field was read as, the bytes reached, and whether a reading reached past
    // the type it read the field as.
    let mut reach: BTreeMap<(TypeKey, u32), (BTreeSet<TypeKey>, u64, bool)> = BTreeMap::new();
    for seen in chained {
        let (Some((field, end)), Some(link)) = (through_field(project, seen), seen.links.last())
        else {
            continue;
        };
        if link.refers == UNTYPED {
            continue;
        }
        let held = reach.entry(field).or_default();
        held.0.insert(link.refers);
        held.1 = held.1.max(end);
        held.2 |= !holds_bytes(project, link.refers, end);
    }
    let mut argued = BTreeMap::new();
    for ((owner, offset), (refers, end, past)) in reach {
        let generic = project
            .types
            .get(&owner)
            .and_then(|facts| facts.generic.as_ref());
        let Some((_, arguments)) = generic else {
            continue;
        };
        // ⚠ A reading made once the field holds the argument reaches within it: the readings
        // before, kept, still say what the type the calls name lacks.
        if !past {
            continue;
        }
        let open = |ty: TypeKey| project.types.get(&ty).is_some_and(|f| f.parameters > 0);
        let fits: BTreeSet<TypeKey> = (arguments.iter().copied())
            .filter(|arg| holds_bytes(project, *arg, end) && !open(*arg))
            .filter(|arg| refers.iter().all(|ty| project.is_a(*arg, *ty)))
            .collect();
        let Some(arg) = fits.first().filter(|_| fits.len() == 1) else {
            continue;
        };
        // ⚠ A type the argument derives from may hold every byte reached too, and be what the
        // generic declares the field: the least derived such type is above both.
        let mut held = *arg;
        for _ in 0..MAX_BASES {
            let base = project.types.get(&held).and_then(|facts| facts.base);
            match base {
                Some(base) if holds_bytes(project, base, end) => held = base,
                _ => break,
            }
        }
        if refers.iter().all(|ty| project.is_a(held, *ty)) {
            argued.insert((owner, offset), held);
        }
    }
    argued
}

/// The bytes reached through each reference field of no proved type, as far as the facts read through it go.
fn reached(project: &Project, chained: &[Chained]) -> BTreeMap<(TypeKey, u32), u64> {
    let mut reached: BTreeMap<(TypeKey, u32), u64> = BTreeMap::new();
    for seen in chained {
        let untyped = seen.links.last().is_some_and(|link| link.refers == UNTYPED);
        if let (true, Some((field, end))) = (untyped, through_field(project, seen)) {
            let held = reached.entry(field).or_default();
            *held = (*held).max(end);
        }
    }
    reached
}

/// `chained` with each fact read past the bytes of the type a field was read as moved to the argument `argued` gives that field, and the last link of it to that argument.
fn past(
    project: &Project,
    chained: &[Chained],
    argued: &BTreeMap<(TypeKey, u32), TypeKey>,
) -> Vec<Chained> {
    let mut reached = chained.to_vec();
    for seen in &mut reached {
        let Some((field, end)) = through_field(project, seen) else {
            continue;
        };
        let Some(link) = seen.links.last_mut() else {
            continue;
        };
        // What was reached through a field of no proved type is of the type the field now holds.
        let now = match link.refers {
            UNTYPED => refers(project, link.ty, link.offset),
            _ => argued.get(&field).copied(),
        };
        let Some(arg) = now.filter(|_| !holds_bytes(project, link.refers, end)) else {
            continue;
        };
        if !holds_bytes(project, arg, end) {
            continue;
        }
        link.refers = arg;
        match &mut seen.fact {
            Fact::Row(key, _)
            | Fact::Truth((key, _), _)
            | Fact::Made((key, _), _)
            | Fact::Held((key, _), _) => *key = arg,
        }
    }
    reached
}

#[cfg(test)]
mod tests;
