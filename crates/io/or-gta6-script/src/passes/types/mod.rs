//! Types: what each variable, constant and memory access is, from how the code uses it.
//!
//! Evidence is joined per variable to a fixed point; then each cast the kinds make redundant
//! goes, a constant takes the kind of what reads it and an access through an address is typed.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use super::values::effects::Facts as Frame;
use crate::cfg::{self, Terminator};
use crate::ir::{
    BinOp, Callee, Const, Expr, FunctionKey, Head, Kind, Returns, Scalar, Stmt, StoreKind, TypeKey,
    UnOp, Var, VarInfo, Width,
};
use crate::names::Names;
use crate::project::{signatures, Param, Signature};
use crate::{Context, Pass, Project, Stats};

mod kinds;
mod objects;

use kinds::Lat;

/// Expressions nested deeper than this leave their function as the pass found it.
const MAX_DEPTH: u32 = 192;
/// The rounds a fixed point may take before the function is left untyped.
const MAX_ROUNDS: usize = 24;
/// The rounds the layouts' evidence is given to agree with the kinds it leads to.
const FIELD_ROUNDS: usize = 4;
/// The loads an address may be under before the type of its object is given up on.
const MAX_OWNERS: u32 = 16;
/// The rounds a kind lost may cost the kinds of what is copied from it, before every unproved kind goes.
const LOOSE_ROUNDS: usize = 8;
/// The flags of a type whose values are held in place.
const VALUE: u32 = 0x1C;
/// The flag, among those, of a struct.
const STRUCT: u32 = 0x04;
/// The runtime's type every enum derives from.
const ENUM: TypeKey = TypeKey(0x8000_0029);

/// Infers the kind of every variable and constant, then drops each cast the kinds make redundant and types each access.
pub fn run(f: &mut cfg::Function, names: &Names, stats: &mut Stats) {
    run_in(f, &Context::baseline(names), stats);
}

/// [`run`] with the project as evidence where `kinds` is on, and each conflict of signs settled where `signs` is.
// `Stats` has no count of kinds or casts, so nothing is counted here.
pub fn run_in(f: &mut cfg::Function, cx: &Context<'_>, _stats: &mut Stats) {
    let around = Around::of(&f.head, cx);
    let Some(mut facts) = Facts::of(f, &around) else {
        return;
    };
    if narrowings(f) {
        match Facts::of(f, &around) {
            Some(again) => facts = again,
            None => return,
        }
    }
    let mut typing = Typing {
        around: &around,
        wide: wide_of(f, around.kinds),
        wide_cells: wide_cells_of(f),
        facts,
        known: HashMap::new(),
        normal: HashSet::new(),
        past: RefCell::new(HashSet::new()),
        loose: HashSet::new(),
        frame: around.kinds.then(|| Frame::of(f)),
        zero_upper: HashMap::new(),
    };
    let first = around.widened_ints.then(|| Consumed::of(&typing.facts));
    typing.infer(&f.cfg);
    if let Some(first) = first {
        typing.likely_ints(&f.cfg, &first);
    }
    typing.settle(&f.cfg);
    typing.find_zero_upper(&f.cfg);
    typing.loosen(&f.cfg);
    for block in &mut f.cfg.blocks {
        for stmt in &mut block.stmts {
            typing.stmt(stmt);
        }
        typing.term(&mut block.term);
    }
    typing.record(f);
}

/// What stands around a function: the user's names, the project's facts, and which of this pass's later rules are on.
struct Around<'a> {
    names: &'a Names,
    project: &'a Project,
    /// The hash of the function's program, which a call of one of its own functions is looked up by.
    program: u32,
    /// `kinds` is on: signatures, layouts and the kinds another pass wrote are evidence.
    kinds: bool,
    /// `signs` is on: a 32-bit integer read under both signs takes one of them.
    signs: bool,
    /// `interproc` is on: a call's cell is widened as the integer its callee's signature names.
    interproc: bool,
    /// `runtime` is on: a call of a runtime member every public overload of which answers `bool` is a truth.
    runtime: bool,
    /// What the function's own signature says the one cell it returns is.
    returned: Lat,
    /// The parameter cells every call of the function passes an `int` widened by its sign, where `interproc` is on.
    widened: Option<&'a BTreeSet<u32>>,
    /// The parameter cells the project types by every call of the function, where `interproc` is on: each widened as its signature's kind.
    handed: Option<(&'a BTreeSet<u32>, &'a Signature)>,
    /// Of those, the cells typed only on a natives list's word.
    stated: Option<&'a BTreeSet<u32>>,
    /// `native-types` is on: a handle a natives list states of one cell is an `int`.
    natives: bool,
    /// `widened-ints` and `interproc` are on: a parameter every call hands an `int` widened by its sign, which nothing in the function reads as another kind, is the `int` it most likely is.
    widened_ints: bool,
}

impl<'a> Around<'a> {
    fn of(head: &Head, cx: &Context<'a>) -> Around<'a> {
        let mut around = Around {
            names: cx.names,
            project: cx.project,
            program: head.program,
            kinds: cx.options.on(Pass::Kinds),
            signs: cx.options.on(Pass::Signs),
            interproc: cx.options.on(Pass::Interproc),
            runtime: cx.options.on(Pass::Runtime),
            returned: Lat::None,
            widened: None,
            handed: None,
            stated: None,
            natives: cx.options.on(Pass::NativeTypes),
            widened_ints: cx.options.on(Pass::WidenedInts) && cx.options.on(Pass::Interproc),
        };
        if around.interproc {
            let own = FunctionKey::new(head.program, head.at);
            around.widened = cx.project.widened.get(&own);
            let signature = cx.project.signatures.get(&own);
            if cx.options.on(Pass::CallKinds) {
                around.handed = cx.project.handed.get(&own).zip(signature);
            }
            around.stated = cx.project.stated.cells.get(&own);
        }
        let own = around.held(FunctionKey::new(head.program, head.at));
        if let Some(own) = own.filter(|own| own.returns == 1 && head.returns == Returns::Cell) {
            around.returned = kinds::stated(&own.result);
        }
        around
    }

    /// The plain kind the project proves every call widens parameter cell `cell` as, where it types the cell by the calls.
    // ⚠ An object the calls type a cell with says what it refers to, never how it is widened.
    fn handed(&self, cell: u32) -> Option<Kind> {
        let (cells, own) = self.handed?;
        let param = own.params.get(signatures::param_at(own, cell)?)?;
        // ⚠ A list's word on a native's result says nothing of the cell's upper half.
        let stated = self.stated.is_some_and(|stated| stated.contains(&cell));
        let plain = cells.contains(&cell) && !stated && param.cells == 1;
        (plain && kinds::narrow(&param.kind)).then(|| param.kind.clone())
    }

    /// The project's signature of a function, where `kinds` is on and the signature waits on nothing more.
    // ⚠ One that still waits holds what its function's own code says so far, which proves nothing.
    fn held(&self, key: FunctionKey) -> Option<&'a Signature> {
        let held = self.project.signatures.get(&key)?;
        (self.kinds && signatures::settled(held)).then_some(held)
    }

    /// The project's signature of the function a call names outright: one of this program, or of one it imports.
    // ⚠ Not a virtual call's: the slot's function is one of those the call may reach.
    fn signature(&self, callee: &Callee) -> Option<&'a Signature> {
        self.held(signatures::key_of(self.program, callee)?)
    }

    /// What a call yields in one cell: what it is, and the kind its cell is widened as.
    // ⚠ A signature's word on how the cell is widened is what `interproc` rests on, so it is
    // taken only where that name is on, and only for a truth or an integer: with it off the
    // result only types what it is assigned to and tested as.
    fn yields(&self, callee: &Callee, returns: Option<u32>) -> (Lat, Option<Kind>) {
        if let Some(slot) = self.slot_yields(callee, returns) {
            return slot;
        }
        let one = |own: &&Signature| own.returns == 1 && returns.is_none_or(|cells| cells == 1);
        match self.signature(callee).filter(one) {
            Some(own) => {
                // ⚠ A list's word on a native's result says nothing of the cell's upper half.
                let key = signatures::key_of(self.program, callee);
                let proved = key.is_none_or(|key| !self.project.stated.results.contains(&key));
                let widened = self.interproc
                    && proved
                    && kinds::narrow(&own.result)
                    && !own.result.is_float();
                let shape = match widened {
                    true => Some(own.result.clone()),
                    false if self.interproc && own.result == Kind::Unknown => key
                        .and_then(|key| self.project.result_widths.get(&key))
                        .filter(|w| kinds::narrow(w) && !w.is_float())
                        .cloned(),
                    false => None,
                };
                (kinds::stated(&own.result), shape)
            }
            None => yields(self.names, callee, returns, self.natives),
        }
    }

    /// What a call of the runtime's member yields where every public overload of it answers one kind, a truth, a number or a string, and `kinds` and `runtime` are on.
    // ⚠ The argument count picks the overloads, so this is asked at the call and not of `yields`.
    fn runtime_result(&self, callee: &Callee, args: &[Expr], returns: Option<u32>) -> Option<Lat> {
        let Callee::Builtin { path, .. } = callee else {
            return None;
        };
        if !(self.kinds && self.runtime && returns == Some(1)) {
            return None;
        }
        super::sugar_runtime::result(path, args.len()).map(Lat::Is)
    }

    /// Whether a call is `System.Delegate.Combine`/`Remove`/`RemoveAll` yielding one cell.
    fn delegate_yield(&self, callee: &Callee, returns: Option<u32>) -> bool {
        if !(self.kinds && returns == Some(1)) {
            return false;
        }
        let Callee::Builtin { path, ty, method } = callee else {
            return false;
        };
        let resolved = self.names.builtin(*ty, *method).unwrap_or(path.as_str());
        kinds::delegate_combine_or_remove(resolved)
    }

    /// How a call takes each of its arguments.
    fn arg_reads(
        &self,
        callee: &Callee,
        args: &[Expr],
        wide: &HashSet<Var>,
        wide_cells: &HashMap<Var, u32>,
    ) -> Vec<Read> {
        let params: Option<&[Param]> = self
            .signature(callee)
            .map(|own| own.params.as_slice())
            .or_else(|| {
                let Callee::Virtual { ty, slot, .. } = callee else {
                    return None;
                };
                self.kinds
                    .then(|| {
                        TypeKey::of_name(ty).and_then(|ty| self.project.slot_parameters(ty, *slot))
                    })
                    .flatten()
            });
        let Some(params) = params else {
            return arg_reads(self.names, callee, args, wide, self.natives);
        };
        // ⚠ A parameter of one cell must face an argument of one, and a wider one a wider
        // argument, or a kind would land on the cell beside its own.
        let faces = |cells: u32, arg: &Expr| (cells == 1) == one_cell(arg, wide);
        let fits = params.len() == args.len()
            && params
                .iter()
                .zip(args)
                .all(|(param, arg)| faces(param.cells, arg));
        if fits {
            return params
                .iter()
                .map(|param| match kinds::stated(&param.kind) {
                    lat if param.cells == 1 && lat != Lat::None => Read::Hint(lat),
                    _ => Read::Cell,
                })
                .collect();
        }
        // Align arguments against parameter cells by offset so an earlier multi-cell/unmerged
        // mismatch does not discard hints for later single-cell parameters.
        let Some(total_params) = params
            .iter()
            .try_fold(0u32, |sum, param| sum.checked_add(param.cells))
        else {
            return vec![Read::Cell; args.len()];
        };
        let counted: Vec<Option<u32>> = args
            .iter()
            .map(|arg| arg_cells_with(arg, wide, wide_cells))
            .collect();
        let unsaid = counted.iter().filter(|n| n.is_none()).count();
        let Some(known) = counted
            .iter()
            .flatten()
            .try_fold(0u32, |sum, n| sum.checked_add(*n))
        else {
            return vec![Read::Cell; args.len()];
        };
        let fill = match unsaid {
            0 if known == total_params => 0,
            1 => match total_params.checked_sub(known) {
                Some(left) if left >= 2 => left,
                _ => return vec![Read::Cell; args.len()],
            },
            _ => return vec![Read::Cell; args.len()],
        };
        let mut starts: BTreeMap<u32, &Param> = BTreeMap::new();
        let mut at = 0u32;
        for param in params {
            starts.insert(at, param);
            at = at.saturating_add(param.cells);
        }
        let mut reads = Vec::with_capacity(args.len());
        let mut cell = 0u32;
        for width in counted {
            let width = width.unwrap_or(fill);
            let read = match starts.get(&cell) {
                Some(param) if width == 1 && param.cells == 1 => match kinds::stated(&param.kind) {
                    lat if lat != Lat::None => Read::Hint(lat),
                    _ => Read::Cell,
                },
                _ => Read::Cell,
            };
            reads.push(read);
            cell = cell.saturating_add(width);
        }
        reads
    }

    /// What the project says the global cell at byte `offset` of a program holds.
    fn global(&self, program: u32, offset: u32, statics: bool) -> Lat {
        let cells = self
            .project
            .programs
            .get(&program)
            .map(|info| match statics {
                true => &info.statics,
                false => &info.globals,
            });
        match cells.and_then(|cells| cells.get(&offset)) {
            Some(kind) if self.kinds => kinds::stated(kind),
            _ => Lat::None,
        }
    }

    /// What two pieces of evidence say together.
    // Where `kinds` is on, two named references are the one the other derives from, else their
    // nearest common script base class, else some reference for good: `Lat::join` alone would let
    // a third type take the place of two.
    fn join(&self, a: &Lat, b: &Lat) -> Lat {
        match (a, b) {
            (Lat::Is(x), Lat::Is(y))
                if self.kinds && x != y && kinds::named(x) && kinds::named(y) =>
            {
                let key = |kind: &Kind| match kind {
                    Kind::Object(name) => TypeKey::of_name(name),
                    _ => None,
                };
                match (key(x), key(y)) {
                    (Some(from), Some(to)) if self.project.is_a(from, to) => Lat::Is(y.clone()),
                    (Some(to), Some(from)) if self.project.is_a(from, to) => Lat::Is(x.clone()),
                    (Some(from), Some(other)) => match self.common_script_base(from, other) {
                        Some(base) => Lat::Is(Kind::Object(base.to_string())),
                        None => Lat::Refs,
                    },
                    _ => Lat::Refs,
                }
            }
            _ => a.join(b),
        }
    }

    /// Whether script class `ty` derives from `ancestor` along the single-inheritance class chain.
    fn derives_class(&self, mut ty: TypeKey, ancestor: TypeKey) -> bool {
        for _ in 0..64 {
            if ty == ancestor {
                return true;
            }
            let Some(base) = self.project.types.get(&ty).and_then(|facts| facts.base) else {
                return false;
            };
            ty = base;
        }
        false
    }

    /// The nearest non-value script class that both `a` and `b` derive from, if any (never a builtin root).
    fn common_script_base(&self, a: TypeKey, b: TypeKey) -> Option<TypeKey> {
        let mut at = self.project.types.get(&a)?.base?;
        for _ in 0..64 {
            if at.builtin().is_some() {
                return None;
            }
            let facts = self.project.types.get(&at)?;
            if !facts.is_value() && self.derives_class(b, at) {
                return Some(at);
            }
            at = facts.base?;
        }
        None
    }
}

/// How the expression around one takes its value.
#[derive(Clone, Debug)]
enum Read {
    /// The whole cell.
    Cell,
    /// The whole cell, for whether it is zero and nothing else.
    Truth,
    /// The whole cell, by something a signature or a declared kind says is of this kind.
    Hint(Lat),
    /// As the address a load or a store goes through.
    Base,
    /// As an operand of an operator that works at `at`; `weak` when it reads either sign alike.
    Operand { weak: bool, at: Kind },
    /// The low bits alone, read as this type; `weak` as for an operand.
    As(Scalar, bool),
    /// The low bytes alone, of no stated type.
    Low(u32),
    /// By an operator that takes its type from the operand's own cast, which must stay.
    Keep,
}

/// What a `byte_offset` is taken from, where that can be told apart cheaply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Base {
    Var(Var),
    Addr(Var, u32),
}

/// Primitive element scalar evidence gathered from `array_get_<scalar>` and `array_set_<scalar>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrayElem {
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

/// How a function uses its variables, read before any kind is known.
#[derive(Default)]
struct Facts {
    /// What the reads of each variable say it is, joined.
    uses: HashMap<Var, Lat>,
    /// The most bytes any read of a variable takes.
    read: HashMap<Var, u32>,
    /// Variables whose address the function takes.
    addressed: HashSet<Var>,
    /// The lowest local whose address is taken: it and every local after it may be written through it.
    lowest_local: Option<u32>,
    /// The lowest local, and the lowest parameter, whose address is used other than to read or write that one cell.
    // ⚠ Such an address reaches its own cell and every cell after it, never one before.
    locals_escape: Option<u32>,
    params_escape: Option<u32>,
    /// Each `byte_offset(base, n)` taken as a value: an embedded struct, whose offset stays apart.
    apart: HashSet<(Base, u64)>,
    /// How often something that reads one sign alone reads each variable as an `int`, and as a `uint`.
    signs: HashMap<Var, (u32, u32)>,
    /// How often each variable is read by name, and how many of those reads take only whether it is zero.
    // ⚠ A read through the variable's own address is in neither count.
    tested: HashMap<Var, (u32, u32)>,
    /// The one named reference each variable is handed on as, a conflict where two calls take two.
    // ⚠ Kept from the joins: what is passed may derive from what is taken, so an assignment says more.
    wanted: HashMap<Var, Lat>,
    /// The one script type each variable a virtual call is made on is called as, a conflict where calls name two.
    received: HashMap<Var, Lat>,
    /// The variables a virtual call is made on, whatever the type of its slot: each holds a reference there.
    dereferenced: HashSet<Var>,
    /// Variables proved to hold a managed heap reference where `kinds` is on.
    managed: HashSet<Var>,
    /// Variables used as a memory access base (`Load`/`Store`/`ByteOffset`).
    raw_base: HashSet<Var>,
    /// Variables with definite raw pointer uses (`bytes_equal_*`, `cast_mode_*`, native pointer params).
    hard_raw: HashSet<Var>,
    /// Variables with `IEnumerator` calls (`MoveNext`, `get_Current`, or `System.Collections.IEnumerator` slots).
    enumerators: HashSet<Var>,
    /// Variables used as `invoke_delegate` targets or `System.Delegate.Combine`/`Remove` arguments.
    delegates: HashSet<Var>,
    /// Whether `Var::Param(0)` is an untouched reference-class receiver (`this`).
    managed_this: bool,
    /// The value type an untouched `Var::Param(0)` points at (e.g., an `async` state machine's `MoveNext`).
    value_receiver: Option<TypeKey>,
    /// Variables indexed as an array (`array_get_*`, `array_set_*`, `array_element_address`).
    array_indexed: HashSet<Var>,
    /// Primitive element scalar inferred for each variable used as the array of `array_get_<scalar>` / `array_set_<scalar>`.
    array_elems: HashMap<Var, ArrayElem>,
    /// An expression was nested too deep to read.
    deep: bool,
}

impl Facts {
    /// Reads a function; `None` where an expression is nested too deep to follow.
    fn of(f: &cfg::Function, around: &Around<'_>) -> Option<Facts> {
        let wide = wide_of(f, around.kinds);
        let wide_cells = wide_cells_of(f);
        let mut facts = Facts::default();
        let mut scan = Scan {
            around,
            head: &f.head,
            wide: &wide,
            wide_cells: &wide_cells,
            facts: &mut facts,
        };
        if around.kinds {
            scan.stated();
        }
        scan.function(&f.cfg);
        if around.kinds {
            if let Some(this) = objects::receiver(f, around.project) {
                scan.note(Var::Param(0), &Lat::Is(this));
                scan.facts.managed_this = true;
            } else {
                scan.facts.value_receiver = objects::value_receiver(f, around.project);
            }
        }
        (!facts.deep).then_some(facts)
    }
}

/// The variables no one-cell kind is inferred for: those declared as several cells and, where `by_kind`, those another pass gave a kind this lattice does not join.
fn wide_of(f: &cfg::Function, by_kind: bool) -> HashSet<Var> {
    let opaque = |kind: &Kind| *kind != Kind::Unknown && kinds::stated(kind) == Lat::None;
    let vars = f.head.vars.iter();
    let wide =
        vars.filter(|(_, info)| info.width == Width::Cells || (by_kind && opaque(&info.kind)));
    wide.map(|(var, _)| *var).collect()
}

/// The cell count of each multi-cell variable whose head states its size.
fn wide_cells_of(f: &cfg::Function) -> HashMap<Var, u32> {
    f.head
        .vars
        .iter()
        .filter_map(|(var, info)| {
            if info.width != Width::Cells {
                return None;
            }
            let cells = match &info.kind {
                Kind::Aggregate(cells) | Kind::Value { cells, .. } => Some(*cells),
                Kind::Vector | Kind::Handle => Some(2),
                _ => f
                    .head
                    .value_types
                    .get(var)
                    .and_then(|held| held.map(|(_, cells)| cells)),
            }?;
            (cells >= 2).then_some((*var, cells))
        })
        .collect()
}

/// Whether an expression is one cell wide by its form.
fn one_cell(e: &Expr, wide: &HashSet<Var>) -> bool {
    match e {
        Expr::Var(var) => !wide.contains(var),
        Expr::Call { returns, .. } => *returns == Some(1),
        Expr::Cells(_)
        | Expr::GuidEmpty
        | Expr::LoadBytes { .. }
        | Expr::ExtractBytes { .. }
        | Expr::ZeroSlots(_)
        | Expr::Vector3(_)
        | Expr::BuiltinGlobal(_) => false,
        _ => true,
    }
}

/// Variables joined into sets, each set under one of its members.
#[derive(Default)]
struct Groups {
    /// The member each variable stands under; one that is not here stands for its set.
    above: HashMap<Var, Var>,
}

impl Groups {
    /// The member the set of `var` goes by.
    fn find(&mut self, var: Var) -> Var {
        let mut top = var;
        while let Some(up) = self.above.get(&top) {
            top = *up;
        }
        let mut at = var;
        while at != top {
            at = self.above.insert(at, top).unwrap_or(top);
        }
        top
    }

    fn join(&mut self, a: Var, b: Var) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.above.insert(a, b);
        }
    }
}

/// What the variables of one set say of their sign together.
#[derive(Default)]
struct Signs {
    /// Reads of any of them as an `int`, and as a `uint`, by something that reads one sign alone.
    signed: u32,
    unsigned: u32,
    /// An assignment makes one of them an `int`, or a `uint`.
    int: bool,
    uint: bool,
    /// One of them is neither: the set has no one sign to take.
    other: bool,
}

/// How often a function mentions each variable, for [`narrowings`].
#[derive(Default)]
struct Census {
    /// Mentions of the variable as a value.
    reads: HashMap<Var, u32>,
    addresses: HashMap<Var, u32>,
    sets: HashMap<Var, u32>,
    /// The lowest local, and the lowest parameter, whose address is taken.
    lowest_local: Option<u32>,
    lowest_param: Option<u32>,
}

impl Census {
    fn of(cfg: &cfg::Cfg) -> Census {
        let mut census = Census::default();
        for block in &cfg.blocks {
            for stmt in &block.stmts {
                for var in stmt.targets() {
                    *census.sets.entry(*var).or_insert(0) += 1;
                }
                stmt.each_expr(&mut |top| census.expr(top));
            }
            if let Some(e) = block.term.expr() {
                census.expr(e);
            }
        }
        census
    }

    fn expr(&mut self, e: &Expr) {
        e.walk(&mut |node| match node {
            Expr::Var(var) => *self.reads.entry(*var).or_insert(0) += 1,
            Expr::AddrOf { var, .. } => {
                *self.addresses.entry(*var).or_insert(0) += 1;
                match var {
                    Var::Local(n) => {
                        self.lowest_local = Some(self.lowest_local.map_or(*n, |low| low.min(*n)));
                    }
                    Var::Param(n) => {
                        self.lowest_param = Some(self.lowest_param.map_or(*n, |low| low.min(*n)));
                    }
                    Var::Value { .. } | Var::Stack { .. } | Var::Global { .. } => {}
                }
            }
            _ => {}
        });
    }

    /// Whether only an assignment that names the variable can change it.
    fn fixed(&self, var: Var) -> bool {
        match var {
            Var::Local(n) => self.lowest_local.is_none_or(|lowest| n < lowest),
            Var::Param(n) => self.lowest_param.is_none_or(|lowest| n < lowest),
            Var::Value { .. } | Var::Stack { .. } => !self.addresses.contains_key(&var),
            Var::Global { .. } => false,
        }
    }
}

/// Whether `e` is `var[0]`.
fn is_cell(e: &Expr, var: Var) -> bool {
    matches!(e, Expr::Cell { base, index: 0 } if **base == Expr::Var(var))
}

fn cell_reads(e: &Expr, var: Var) -> u32 {
    let mut reads = 0;
    e.walk(&mut |node| reads += u32::from(is_cell(node, var)));
    reads
}

fn stmt_cell_reads(stmt: &Stmt, var: Var) -> u32 {
    let mut reads = 0;
    stmt.each_expr(&mut |top| reads += cell_reads(top, var));
    reads
}

fn replace_cells(e: &mut Expr, var: Var, with: &Expr) {
    e.walk_mut(&mut |node| {
        if is_cell(node, var) {
            *node = with.clone();
        }
    });
}

/// The temporary that `made` zeroes and `stored` fills, what its cell then holds, and whether that may be read later in its place.
fn narrowed(census: &Census, made: &Stmt, stored: &Stmt) -> Option<(Var, Expr, bool)> {
    let Stmt::Assign {
        target,
        value: Expr::ZeroSlots(1),
    } = made
    else {
        return None;
    };
    let Stmt::Store {
        kind,
        addr: Expr::AddrOf { var, cell: 0 },
        offset: 0,
        value,
    } = stored
    else {
        return None;
    };
    let once = |counts: &HashMap<Var, u32>| counts.get(target) == Some(&1);
    let temporary = matches!(target, Var::Value { .. });
    if var != target || !temporary || !once(&census.sets) || !once(&census.addresses) {
        return None;
    }
    // The store fills the low bytes of a cell of zeroes: the cell is the value with nothing above them.
    let cell = match kind {
        StoreKind::U8 => Expr::cast(Scalar::U8, value.clone()),
        StoreKind::U16 => Expr::cast(Scalar::U16, value.clone()),
        StoreKind::I32 => Expr::cast(Scalar::U32, value.clone()),
        StoreKind::U64 | StoreKind::Ref => value.clone(),
    };
    let stable = match value {
        Expr::Const(_) => true,
        Expr::Var(read) => census.fixed(*read),
        _ => false,
    };
    Some((*target, cell, stable))
}

/// Whether a statement names `var` at all: assigns it, reads it or takes its address.
fn mentions(stmt: &Stmt, var: Var) -> bool {
    let mut found = stmt.targets().contains(&var);
    stmt.each_expr(&mut |top| {
        top.walk(&mut |e| {
            found |=
                matches!(e, Expr::Var(named) | Expr::AddrOf { var: named, .. } if *named == var);
        });
    });
    found
}

/// The first statement after `made` that names the temporary `made` zeroes, where `made` makes one cell of zeroes.
fn filled(stmts: &[Stmt], made: usize) -> Option<usize> {
    let Stmt::Assign {
        target,
        value: Expr::ZeroSlots(1),
    } = stmts.get(made)?
    else {
        return None;
    };
    (made + 1..stmts.len()).find(|at| mentions(&stmts[*at], *target))
}

/// Rewrites `v = zero_slots(1); ..; store_T(&v, 0, x);` and the `v[0]` that follow: a value cut to its low bytes, not memory.
// The reads must follow the store in its own block and nothing else may mention `v`. A constant
// goes to every read, a variable that cannot change to its one read in the statement after the
// store; any other value stays in `v`, now one cell.
pub(super) fn narrowings(f: &mut cfg::Function) -> bool {
    let census = Census::of(&f.cfg);
    let mut changed = false;
    for block in &mut f.cfg.blocks {
        let mut i = 0;
        while i + 1 < block.stmts.len() {
            let found = filled(&block.stmts, i).and_then(|at| {
                narrowed(&census, &block.stmts[i], &block.stmts[at]).map(|found| (at, found))
            });
            let Some((at, (var, cell, stable))) = found else {
                i += 1;
                continue;
            };
            let tail = &block.stmts[at + 1..];
            let later: u32 = tail.iter().map(|stmt| stmt_cell_reads(stmt, var)).sum();
            let last = block.term.expr().map_or(0, |e| cell_reads(e, var));
            let next = tail.first().map_or(last, |stmt| stmt_cell_reads(stmt, var));
            let reads = later + last;
            if reads == 0 || census.reads.get(&var) != Some(&reads) {
                i += 1;
                continue;
            }
            let constant = match &cell {
                Expr::Cast { e, .. } => matches!(**e, Expr::Const(_)),
                other => matches!(other, Expr::Const(_)),
            };
            // With the two statements gone, what followed the store stands at `at - 1`.
            if constant {
                block.stmts.remove(at);
                block.stmts.remove(i);
                for stmt in &mut block.stmts[at - 1..] {
                    stmt.each_expr_mut(&mut |top| replace_cells(top, var, &cell));
                }
                if let Some(e) = block.term.expr_mut() {
                    replace_cells(e, var, &cell);
                }
                f.head.vars.remove(&var);
            } else if stable && reads == 1 && next == 1 {
                block.stmts.remove(at);
                block.stmts.remove(i);
                match block.stmts.get_mut(at - 1) {
                    Some(stmt) => stmt.each_expr_mut(&mut |top| replace_cells(top, var, &cell)),
                    None => {
                        if let Some(e) = block.term.expr_mut() {
                            replace_cells(e, var, &cell);
                        }
                    }
                }
                f.head.vars.remove(&var);
            } else {
                block.stmts[at] = Stmt::Assign {
                    target: var,
                    value: cell,
                };
                block.stmts.remove(i);
                let named = Expr::Var(var);
                for stmt in &mut block.stmts[at..] {
                    stmt.each_expr_mut(&mut |top| replace_cells(top, var, &named));
                }
                if let Some(e) = block.term.expr_mut() {
                    replace_cells(e, var, &named);
                }
                if let Some(info) = f.head.vars.get_mut(&var) {
                    info.width = Width::Cell;
                }
            }
            changed = true;
        }
    }
    changed
}

/// Whether an operator reads a signed and an unsigned operand alike.
fn either_sign(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or | BinOp::Xor
    )
}

/// How a binary operator that works at `at` takes its two operands.
fn operand_reads(op: BinOp, at: &Kind) -> (Read, Read) {
    if !(at.is_integer() || at.is_float()) {
        return (Read::Cell, Read::Cell);
    }
    let left = Read::Operand {
        weak: either_sign(op),
        at: at.clone(),
    };
    let right = match op {
        // A shift counts by an `int` whatever it shifts.
        BinOp::Shl | BinOp::Shr => Read::Operand {
            weak: false,
            at: Kind::I32,
        },
        _ => left.clone(),
    };
    (left, right)
}

/// How a cast to `to`, itself read as `read`, takes what it casts.
fn under_cast(to: Scalar, read: &Read) -> Read {
    match read {
        // A cast that a read no wider than it looks through says nothing: that read decides.
        Read::As(outer, weak) if outer.bytes() <= to.bytes() => Read::As(*outer, *weak),
        Read::Low(bytes) if *bytes <= to.bytes() => Read::Low(*bytes),
        Read::Operand { weak, at } if *at == to.kind() => Read::As(to, *weak),
        // 32 bits passed on as a cell with nothing above them: how a listing hands any 32-bit
        // value over, and no word on its sign.
        Read::Cell | Read::Hint(_) if to == Scalar::U32 => Read::As(to, true),
        _ => Read::As(to, false),
    }
}

/// How a cast to 64 bits, read as `read` by what names no number, takes what it casts: as the whole cell, or as the reference the hint names.
// ⚠ A cast to 64 bits leaves a cell as it is, so the width an instruction is written at says
// nothing of what the cell holds: a reference stored to a global goes through one.
fn whole(to: Scalar, read: &Read) -> Option<Read> {
    if !matches!(to, Scalar::I64 | Scalar::U64) {
        return None;
    }
    match read {
        Read::Cell | Read::Truth => Some(Read::Cell),
        Read::Hint(Lat::Is(kind)) if kinds::reference(kind) => Some(read.clone()),
        Read::Hint(_) => Some(Read::Cell),
        _ => None,
    }
}

/// How a store of this kind takes its value.
fn store_read(kind: StoreKind) -> Read {
    match kind {
        StoreKind::U8 | StoreKind::U16 | StoreKind::I32 => Read::Low(kind.bytes()),
        StoreKind::U64 => Read::Cell,
        StoreKind::Ref => Read::Hint(Lat::Is(Kind::Pointer)),
    }
}

/// How a terminator takes its expression; `returned` is what the function's own signature says it returns.
fn term_read(term: &Terminator, returned: &Lat) -> Read {
    match term {
        // A switch compares as an `int`, and equality reads either sign alike.
        Terminator::Switch { .. } => Read::As(Scalar::I32, true),
        Terminator::Branch { .. } => Read::Truth,
        Terminator::Return(_) if *returned != Lat::None => Read::Hint(returned.clone()),
        _ => Read::Cell,
    }
}

/// The address under the constant `byte_offset`s of `addr`, and `offset` counted from it.
fn based(mut addr: &Expr, mut offset: u32) -> Option<(&Expr, u32)> {
    for _ in 0..8 {
        let Expr::ByteOffset {
            addr: under,
            offset: by,
        } = addr
        else {
            return Some((addr, offset));
        };
        let Expr::Const(c) = &**by else {
            return None;
        };
        let add = u32::try_from(c.bits).ok()?;
        offset = offset.checked_add(add)?;
        addr = &**under;
    }
    None
}

/// How a call takes each of its arguments.
fn arg_reads(
    names: &Names,
    callee: &Callee,
    args: &[Expr],
    wide: &HashSet<Var>,
    natives: bool,
) -> Vec<Read> {
    let passed = args.len();
    match callee {
        Callee::Intrinsic { name, .. } => (0..passed)
            .map(|index| match kinds::intrinsic_reads(name, index) {
                Some(ty) => Read::As(ty, false),
                None => match kinds::intrinsic_takes(name, index) {
                    Lat::None => Read::Cell,
                    lat => Read::Hint(lat),
                },
            })
            .collect(),
        Callee::Native { hash, .. } => {
            let cells = |arg: &Expr| arg_cells(arg, wide);
            let listed = names
                .native_signature(*hash)
                .and_then(|sig| kinds::native_args(sig, args, cells, natives));
            match listed {
                Some(cells) => cells
                    .into_iter()
                    .map(|lat| match lat {
                        Lat::None => Read::Cell,
                        lat => Read::Hint(lat),
                    })
                    .collect(),
                None => vec![Read::Cell; passed],
            }
        }
        _ => vec![Read::Cell; passed],
    }
}

/// The cells an argument fills by its form: `None` for one of several its form does not count.
fn arg_cells(e: &Expr, wide: &HashSet<Var>) -> Option<u32> {
    if one_cell(e, wide) {
        return Some(1);
    }
    match e {
        Expr::Cells(items) => items.iter().map(|item| arg_cells(item, wide)).sum(),
        Expr::Call { returns, .. } => *returns,
        Expr::GuidEmpty | Expr::Vector3(_) => Some(2),
        Expr::ZeroSlots(cells) => Some(*cells),
        Expr::LoadBytes { bytes, .. } | Expr::ExtractBytes { bytes, .. } => Some(bytes.div_ceil(8)),
        _ => None,
    }
}

/// The cells an argument fills, also consulting `wide_cells` for multi-cell variables.
fn arg_cells_with(e: &Expr, wide: &HashSet<Var>, wide_cells: &HashMap<Var, u32>) -> Option<u32> {
    if one_cell(e, wide) {
        return Some(1);
    }
    match e {
        Expr::Sugar { e: inner, .. } => arg_cells_with(inner, wide, wide_cells),
        Expr::Var(var) => wide_cells.get(var).copied(),
        Expr::Cells(items) => items.iter().try_fold(0u32, |sum, item| {
            sum.checked_add(arg_cells_with(item, wide, wide_cells)?)
        }),
        Expr::Call { returns, .. } => *returns,
        Expr::GuidEmpty | Expr::Vector3(_) => Some(2),
        Expr::ZeroSlots(cells) => Some(*cells),
        Expr::LoadBytes { bytes, .. } | Expr::ExtractBytes { bytes, .. } => Some(bytes.div_ceil(8)),
        _ => None,
    }
}

/// What a call yields in one cell: what it is, and the kind its cell is widened as.
fn yields(
    names: &Names,
    callee: &Callee,
    returns: Option<u32>,
    natives: bool,
) -> (Lat, Option<Kind>) {
    if returns != Some(1) {
        return (Lat::None, None);
    }
    match callee {
        Callee::Intrinsic { name, .. } => kinds::intrinsic_yields(name),
        Callee::Native { hash, .. } => {
            let listed = names
                .native_signature(*hash)
                .and_then(|sig| sig.result.as_ref());
            let lat = listed.map_or(Lat::None, |ty| kinds::native_lat(ty, natives));
            (lat, None)
        }
        Callee::Builtin { path, .. }
            if path.contains(".op_Equality") || path.contains(".op_Inequality") =>
        {
            (Lat::Is(Kind::Bool), None)
        }
        _ => (Lat::None, None),
    }
}

/// The header's word on [`Pass::WidenedInts`].
pub(crate) const WIDENED_INTS: &str = "int p where every call hands p four bytes widened by \
    their sign, as an int's are, and nothing in the function reads p as another kind, is the int \
    those bytes most likely are: a reading of how the cell is filled and no proof, since a float's \
    four bytes are moved alike; off with --no widened-ints";

/// Whether a cell widened as a value of `from` reads as the same value through `to`.
pub(crate) fn widens(from: &Kind, to: &Kind) -> bool {
    kinds::widens(from, to)
}

/// The kind the one cell a call yields is widened as, where the runtime itself says: an intrinsic's, never a native's.
pub(crate) fn yielded_shape(names: &Names, callee: &Callee, returns: Option<u32>) -> Kind {
    yields(names, callee, returns, false)
        .1
        .unwrap_or(Kind::Unknown)
}

/// Whether the statement is `x++` or `x--` as a listing's reader writes it, which this pass leaves in that shape.
fn steps(target: Var, value: &Expr) -> bool {
    let Expr::Binary {
        op: BinOp::Add | BinOp::Sub,
        at: Kind::I32,
        l,
        r,
    } = value
    else {
        return false;
    };
    let Expr::Cast {
        to: Scalar::I32,
        e: stepped,
    } = &**l
    else {
        return false;
    };
    **stepped == Expr::Var(target) && matches!(&**r, Expr::Const(c) if c.bits == 1)
}

/// `e` without the casts a read of its low `bytes` bytes looks through.
fn peeled(mut e: &Expr, bytes: u32) -> &Expr {
    while let Expr::Cast { to, e: inner } = e {
        if to.bytes() < bytes {
            break;
        }
        e = &**inner;
    }
    e
}

/// Calls `f` on each variable a statement sets and the value it takes; a store through a variable's own address sets it.
fn each_def<'a>(cfg: &'a cfg::Cfg, f: &mut impl FnMut(Var, &'a Expr)) {
    for block in &cfg.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign { target, value } => f(*target, value),
                Stmt::AssignMany { targets, values } => {
                    for (target, value) in targets.iter().zip(values) {
                        f(*target, value);
                    }
                }
                Stmt::Store {
                    kind,
                    addr: Expr::AddrOf { var, cell: 0 },
                    offset: 0,
                    value,
                } => f(*var, peeled(value, kind.bytes())),
                _ => {}
            }
        }
    }
}

fn base_of(e: &Expr) -> Option<Base> {
    match e {
        Expr::Var(var) => Some(Base::Var(*var)),
        Expr::AddrOf { var, cell } => Some(Base::Addr(*var, *cell)),
        _ => None,
    }
}

/// Takes an expression out of its place, leaving a placeholder the caller overwrites or drops.
fn take(e: &mut Expr) -> Expr {
    std::mem::replace(e, Expr::GuidEmpty)
}

fn is_zero(e: &Expr) -> bool {
    matches!(e, Expr::Const(c) if c.bits == 0 && !c.kind.is_float())
}

/// The cell of a constant, or of a cast of one.
fn constant_cell(e: &Expr) -> Option<u64> {
    match e {
        Expr::Const(c) => Some(c.bits),
        Expr::Cast { to, e: inner } => match &**inner {
            Expr::Const(c) => Some(kinds::cast_bits(*to, c.bits)),
            _ => None,
        },
        _ => None,
    }
}

/// The cell a shift of two constants makes, and the type the shift is written at.
// How a compiler writes a constant of one bit: at 64 bits, whatever then reads it.
fn literal_shift(e: &Expr) -> Option<(u64, &Kind)> {
    let Expr::Binary {
        op: BinOp::Shl,
        at,
        l,
        r,
    } = e
    else {
        return None;
    };
    let bits = kinds::shifted(at, constant_cell(l)?, constant_cell(r)?)?;
    Some((bits, at))
}

/// Calls `f` with each shift of two constants a value may be: the value itself, or an arm of a choice.
fn each_literal<'a>(e: &'a Expr, depth: u32, f: &mut impl FnMut(u64, &'a Kind)) {
    if depth > MAX_DEPTH {
        return;
    }
    match e {
        Expr::Select { then, els, .. } => {
            each_literal(then, depth + 1, f);
            each_literal(els, depth + 1, f);
        }
        other => {
            if let Some((bits, at)) = literal_shift(other) {
                f(bits, at);
            }
        }
    }
}

/// The variable an expression is, bare or under one cast to an integer: what a test of the expression against zero reads.
fn tested_var(e: &Expr) -> Option<Var> {
    match e {
        Expr::Var(var) => Some(*var),
        Expr::Cast { to, e: inner } if !to.kind().is_float() => match &**inner {
            Expr::Var(var) => Some(*var),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a value is the constant 1, where it is the integer constant 0 or 1 or a truth written out.
fn zero_or_one(e: &Expr) -> Option<bool> {
    match e {
        Expr::Const(c) if c.bits <= 1 && (c.kind.is_integer() || c.kind == Kind::Bool) => {
            Some(c.bits == 1)
        }
        _ => None,
    }
}

/// `!e`, written as the opposite comparison where that is the same test.
fn negated(e: Expr) -> Expr {
    match e {
        Expr::Binary { op, at, l, r } if flips(op, &at) => Expr::Binary {
            op: flipped(op),
            at,
            l,
            r,
        },
        Expr::Unary {
            op: UnOp::Not,
            e: inner,
        } => *inner,
        Expr::Const(c) if c.kind == Kind::Bool => Expr::Const(Const::bool(c.bits == 0)),
        other => Expr::Unary {
            op: UnOp::Not,
            e: Box::new(other),
        },
    }
}

/// Whether `!(a op b)` is `a` under the opposite operator `b`.
// ⚠ Not for an ordering of floats: `!(a < b)` holds for a NaN and `a >= b` does not.
fn flips(op: BinOp, at: &Kind) -> bool {
    match op {
        BinOp::Eq | BinOp::Ne => true,
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => at.is_integer(),
        _ => false,
    }
}

fn flipped(op: BinOp) -> BinOp {
    match op {
        BinOp::Eq => BinOp::Ne,
        BinOp::Ne => BinOp::Eq,
        BinOp::Lt => BinOp::Ge,
        BinOp::Ge => BinOp::Lt,
        BinOp::Le => BinOp::Gt,
        BinOp::Gt => BinOp::Le,
        other => other,
    }
}

/// What an inference takes out of a function's [`Facts`], kept to infer again from.
struct Consumed {
    uses: HashMap<Var, Lat>,
    dereferenced: HashSet<Var>,
    wanted: HashMap<Var, Lat>,
    received: HashMap<Var, Lat>,
}

impl Consumed {
    fn of(facts: &Facts) -> Consumed {
        Consumed {
            uses: facts.uses.clone(),
            dereferenced: facts.dereferenced.clone(),
            wanted: facts.wanted.clone(),
            received: facts.received.clone(),
        }
    }
}

/// One reading of a function for [`Facts`].
struct Scan<'a> {
    around: &'a Around<'a>,
    head: &'a Head,
    wide: &'a HashSet<Var>,
    wide_cells: &'a HashMap<Var, u32>,
    facts: &'a mut Facts,
}

impl Scan<'_> {
    /// Notes what stands before the code is read: the kinds another pass wrote, and those the function's own signature gives its parameters.
    fn stated(&mut self) {
        let (head, around) = (self.head, self.around);
        for (var, info) in &head.vars {
            self.note(*var, &kinds::stated(&info.kind));
        }
        let Some(own) = around.held(FunctionKey::new(head.program, head.at)) else {
            return;
        };
        // ⚠ A signature of other cells than the function takes is another function's.
        let cells = own
            .params
            .iter()
            .try_fold(0u32, |sum, param| sum.checked_add(param.cells));
        if cells != Some(head.params) {
            return;
        }
        let mut cell = 0;
        for param in &own.params {
            if param.cells == 1 {
                self.note(Var::Param(cell), &kinds::stated(&param.kind));
            }
            cell += param.cells;
        }
    }

    fn function(&mut self, cfg: &cfg::Cfg) {
        let around = self.around;
        for block in &cfg.blocks {
            for stmt in &block.stmts {
                self.stmt(stmt);
            }
            if let Some(e) = block.term.expr() {
                self.expr(e, &term_read(&block.term, &around.returned), 0);
            }
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            // An increment is an `int`'s whatever the variable is, so it says only "32 bits".
            Stmt::Assign { target, value } if steps(*target, value) => {
                self.seen(*target, 4);
                self.note(*target, &Lat::Int32);
            }
            Stmt::Assign { value, .. } => self.expr(value, &Read::Cell, 0),
            Stmt::AssignMany { values, .. } => {
                for value in values {
                    self.expr(value, &Read::Cell, 0);
                }
            }
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } => {
                self.base(addr, *offset, kind.bytes(), false, 0);
                if self.around.kinds && *kind == StoreKind::Ref {
                    self.note_managed_expr(value, false, 0);
                }
                self.expr(value, &store_read(*kind), 0);
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                value,
            } => {
                self.base(addr, *offset, *bytes, false, 0);
                self.expr(value, &Read::Cell, 0);
            }
            Stmt::StoreF32Slots { addr, value, .. } => {
                self.base(addr, 0, u32::MAX, false, 0);
                self.expr(value, &Read::Cell, 0);
            }
            Stmt::ZeroBytes { addr, bytes } => self.base(addr, 0, *bytes, false, 0),
            Stmt::StepI32 { addr, offset, .. } => self.base(addr, *offset, 4, true, 0),
            Stmt::Eval(e) => self.expr(e, &Read::Cell, 0),
        }
    }

    /// The address an access of `bytes` bytes at `offset` goes through; `reads` when the access reads.
    fn base(&mut self, addr: &Expr, offset: u32, bytes: u32, reads: bool, depth: u32) {
        match addr {
            Expr::AddrOf { var, cell } => {
                let within = *cell == 0 && offset.checked_add(bytes).is_some_and(|end| end <= 8);
                self.address(*var, !within);
                if reads {
                    // A read from the cell's first byte takes its low bytes; any other is taken to see it all.
                    let taken = match within && offset == 0 {
                        true => bytes,
                        false => 8,
                    };
                    self.seen(*var, taken);
                }
            }
            // The base of an access and not a value: its offset may join the access's own.
            Expr::ByteOffset {
                addr: inner,
                offset: by,
            } => {
                self.expr(inner, &Read::Base, depth + 1);
                self.expr(by, &Read::Cell, depth + 1);
            }
            other => self.expr(other, &Read::Base, depth + 1),
        }
    }

    fn expr(&mut self, e: &Expr, read: &Read, depth: u32) {
        if depth > MAX_DEPTH {
            self.facts.deep = true;
            return;
        }
        let d = depth + 1;
        // ⚠ Counted here and once: the variable itself is then read as an operand or under a
        // cast, never as a truth again.
        match (e, read) {
            (
                Expr::Binary {
                    op: BinOp::Eq | BinOp::Ne,
                    at,
                    l,
                    r,
                },
                _,
            ) if !at.is_float() => match (is_zero(l), is_zero(r)) {
                (false, true) => self.test(l),
                (true, false) => self.test(r),
                _ => {}
            },
            (
                Expr::Binary {
                    op: BinOp::LogicalAnd | BinOp::LogicalOr,
                    l,
                    r,
                    ..
                },
                _,
            ) => {
                self.test(l);
                self.test(r);
            }
            (_, Read::Truth) => self.test(e),
            _ => {}
        }
        match e {
            Expr::Var(var) => self.var(*var, read),
            Expr::Sugar { e: inner, .. } => self.expr(inner, read, d),
            Expr::Cast { to, e: inner } => {
                let under = match (read, to) {
                    // Whether 32 bits are zero is the same under either sign.
                    (Read::Truth, Scalar::I32 | Scalar::U32) if self.around.signs => {
                        Read::As(*to, true)
                    }
                    _ => match whole(*to, read).filter(|_| self.around.kinds) {
                        Some(taken) => taken,
                        None => under_cast(*to, read),
                    },
                };
                self.expr(inner, &under, d);
            }
            Expr::Binary { op, at, l, r } => {
                let (left, right) = operand_reads(*op, at);
                self.expr(l, &left, d);
                self.expr(r, &right, d);
            }
            Expr::Unary {
                op: UnOp::Not,
                e: inner,
            }
            | Expr::Truth(inner) => self.expr(inner, &Read::Truth, d),
            Expr::Unary {
                op: UnOp::BitNot,
                e: inner,
            } if self.around.signs => match &**inner {
                // `~` flips each bit whatever the sign: the cast under it says 32 bits and no more.
                Expr::Cast {
                    to: to @ (Scalar::I32 | Scalar::U32),
                    e: under,
                } => self.expr(under, &Read::As(*to, true), d),
                other => self.expr(other, &Read::Keep, d),
            },
            Expr::Unary { e: inner, .. } => self.expr(inner, &Read::Keep, d),
            Expr::Select { cond, then, els } => {
                self.expr(cond, &Read::Truth, d);
                self.expr(then, read, d);
                self.expr(els, read, d);
            }
            Expr::Call { callee, args, .. } => {
                if let Some((var, kind)) = self.around.receiver_of(callee, args, self.wide) {
                    self.receive(var, kind);
                }
                // The slot is read from the receiver's own object.
                if let (true, Callee::Virtual { .. }, Some(first)) =
                    (self.around.kinds, callee, args.first())
                {
                    if let Expr::Var(var) = first {
                        if !self.untyped(*var) {
                            self.facts.dereferenced.insert(*var);
                        }
                    }
                    self.note_managed_expr(first, false, 0);
                }
                if self.around.kinds {
                    self.note_intrinsic(callee, args);
                    self.note_enumerator(callee, args);
                    self.note_delegate(callee, args);
                }
                let reads = self
                    .around
                    .arg_reads(callee, args, self.wide, self.wide_cells);
                if self.around.kinds && matches!(callee, Callee::Native { .. }) {
                    for (arg, read) in args.iter().zip(&reads) {
                        if matches!(read, Read::Hint(Lat::Is(Kind::Pointer))) {
                            if let Expr::Var(var) = peeled(arg, 8) {
                                if !self.untyped(*var) {
                                    self.facts.hard_raw.insert(*var);
                                }
                            }
                        }
                    }
                }
                for (arg, read) in args.iter().zip(&reads) {
                    self.expr(arg, read, d);
                }
            }
            Expr::Load { ty, addr, offset } => {
                self.base(addr, *offset, ty.bytes(), true, d);
                // A cast over a load of a variable's own cell reads the variable as the cast says.
                if let (Expr::AddrOf { var, cell: 0 }, 0, Read::As(outer, weak)) =
                    (&**addr, *offset, read)
                {
                    if outer.bytes() <= ty.bytes() {
                        self.reading(*var, *outer, *weak);
                    }
                }
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => self.base(addr, *offset, *bytes, true, d),
            Expr::ByteOffset { addr, offset } => {
                if let (Some(base), Expr::Const(c)) = (base_of(addr), &**offset) {
                    self.facts.apart.insert((base, c.bits));
                }
                self.expr(addr, &Read::Base, d);
                self.expr(offset, &Read::Cell, d);
            }
            Expr::AddrOf { var, .. } => self.address(*var, true),
            Expr::ExtractBytes { value: inner, .. } | Expr::Cell { base: inner, .. } => {
                self.expr(inner, &Read::Cell, d)
            }
            Expr::VirtualFunctionRef {
                receiver: inner, ..
            } => {
                if self.around.kinds {
                    self.note_managed_expr(inner, true, 0);
                }
                self.expr(inner, &Read::Cell, d);
            }
            Expr::NewArray { len, .. } => self.expr(len, &Read::Hint(Lat::Is(Kind::I32)), d),
            Expr::Cells(items) => {
                for item in items {
                    self.expr(item, &Read::Cell, d);
                }
            }
            Expr::Vector3(parts) => {
                for part in parts.iter() {
                    self.expr(part, &Read::Hint(Lat::Is(Kind::F32)), d);
                }
            }
            Expr::Const(_)
            | Expr::GuidEmpty
            | Expr::ZeroSlots(_)
            | Expr::NewObject(_)
            | Expr::FunctionRef { .. }
            | Expr::BuiltinFunctionRef { .. }
            | Expr::StringConstant { .. }
            | Expr::BuiltinGlobal(_) => {}
        }
    }

    /// Notes that `e` is read only for whether it is zero, where it is a variable bare or under a cast to an integer.
    fn test(&mut self, e: &Expr) {
        if let Some(var) = tested_var(e) {
            let count = self.facts.tested.entry(var).or_default();
            count.1 = count.1.saturating_add(1);
        }
    }

    fn var(&mut self, var: Var, read: &Read) {
        let count = self.facts.tested.entry(var).or_default();
        count.0 = count.0.saturating_add(1);
        let (lat, bytes) = match read {
            Read::Cell | Read::Truth | Read::Keep | Read::Operand { .. } => (Lat::None, 8),
            Read::Hint(lat) => (self.hinted(var, lat), 8),
            Read::Base => {
                if self.around.kinds && !self.untyped(var) {
                    self.facts.raw_base.insert(var);
                }
                (Lat::Is(Kind::Pointer), 8)
            }
            Read::As(to, weak) => {
                self.seen(var, to.bytes());
                return self.reading(var, *to, *weak);
            }
            Read::Low(bytes) => (Lat::None, *bytes),
        };
        self.seen(var, bytes);
        self.note(var, &lat);
    }

    /// What a hint says of `var` at once; a named reference is kept for the end, and says only "a reference" till then.
    fn hinted(&mut self, var: Var, lat: &Lat) -> Lat {
        match lat {
            Lat::Is(Kind::Object(_) | Kind::Array(_)) if !self.untyped(var) => {
                if self.around.kinds {
                    self.facts.managed.insert(var);
                }
                let wanted = self.facts.wanted.entry(var).or_default();
                *wanted = match &*wanted {
                    Lat::None => lat.clone(),
                    held if held == lat => lat.clone(),
                    _ => Lat::Conflict,
                };
                Lat::Is(Kind::Pointer)
            }
            other => other.clone(),
        }
    }

    /// Records managed-reference, raw-pointer and primitive-array facts from an intrinsic call.
    fn note_intrinsic(&mut self, callee: &Callee, args: &[Expr]) {
        let Callee::Intrinsic { name, .. } = callee else {
            return;
        };
        if let Some(first) = args.first() {
            if let Expr::Var(var) = peeled(first, 8) {
                if !self.untyped(*var) {
                    if let Some((scalar, is_set)) = kinds::array_scalar(name) {
                        self.facts.array_indexed.insert(*var);
                        let elem = match is_set
                            && matches!(scalar, Scalar::U8 | Scalar::U16 | Scalar::U32)
                        {
                            true => ArrayElem::Set(scalar),
                            false => ArrayElem::Read(scalar),
                        };
                        self.note_array_elem(*var, elem);
                    } else if name.starts_with("array_get_") || name.starts_with("array_set_") {
                        self.facts.array_indexed.insert(*var);
                        self.note_array_elem(*var, ArrayElem::Conflict);
                    } else if name == "array_element_address" {
                        self.facts.array_indexed.insert(*var);
                    }
                    if name.starts_with("cast_mode_") || name.starts_with("bytes_equal_") {
                        self.facts.hard_raw.insert(*var);
                    }
                }
            }
            if name.starts_with("try_cast<")
                || name.starts_with("cast<")
                || name == "is_instance"
                || name.starts_with("is_instance<")
                || name == "invoke_delegate"
                || name.starts_with("invoke_delegate<")
            {
                self.note_managed_expr(first, true, 0);
                if name == "invoke_delegate" || name.starts_with("invoke_delegate<") {
                    self.note_delegate_expr(first, 0);
                }
            }
        }
        if name.starts_with("bytes_equal_") {
            if let Some(Expr::Var(var)) = args.get(1).map(|arg| peeled(arg, 8)) {
                if !self.untyped(*var) {
                    self.facts.hard_raw.insert(*var);
                }
            }
        }
        if name == "array_set_ref" {
            if let Some(val) = args.get(2) {
                self.note_managed_expr(val, true, 0);
            }
        }
    }

    /// Notes when a call invokes `System.Collections.IEnumerator` (`MoveNext`, `get_Current`, `Reset`) on a variable.
    fn note_enumerator(&mut self, callee: &Callee, args: &[Expr]) {
        let Some(Expr::Var(var)) = args.first().map(|arg| peeled(arg, 8)) else {
            return;
        };
        if self.untyped(*var) {
            return;
        }
        let is_enum = match callee {
            Callee::Virtual {
                ty, method, slot, ..
            } => {
                let ty_name = self.around.names.listed_type(ty).unwrap_or(ty.as_str());
                if ty_name == kinds::IENUMERATOR {
                    true
                } else if args.len() == 1 {
                    let called = TypeKey::of_name(ty)
                        .and_then(|key| self.around.names.method(key, *slot))
                        .unwrap_or(method.as_str());
                    matches!(called, "MoveNext" | "get_Current")
                } else {
                    false
                }
            }
            Callee::Builtin { path, .. } => matches!(
                path.as_str(),
                "System.Collections.IEnumerator.MoveNext"
                    | "System.Collections.IEnumerator.get_Current"
                    | "System.Collections.IEnumerator.Reset"
            ),
            _ => false,
        };
        if is_enum {
            self.facts.enumerators.insert(*var);
            self.facts.managed.insert(*var);
            self.facts.dereferenced.insert(*var);
        }
    }

    /// Notes when a call passes arguments to `System.Delegate.Combine`/`Remove`/`RemoveAll`.
    fn note_delegate(&mut self, callee: &Callee, args: &[Expr]) {
        let Callee::Builtin { path, ty, method } = callee else {
            return;
        };
        let resolved = self
            .around
            .names
            .builtin(*ty, *method)
            .unwrap_or(path.as_str());
        if kinds::delegate_combine_or_remove(resolved) && args.len() == 2 {
            for arg in args {
                self.note_managed_expr(arg, true, 0);
                self.note_delegate_expr(arg, 0);
            }
        }
    }

    /// Marks any one-cell variable flowing into `e` (through 64-bit casts, sugar and `Select`) as a delegate reference.
    fn note_delegate_expr(&mut self, e: &Expr, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match peeled(e, 8) {
            Expr::Sugar { e: inner, .. } => self.note_delegate_expr(inner, depth + 1),
            Expr::Select { then, els, .. } => {
                self.note_delegate_expr(then, depth + 1);
                self.note_delegate_expr(els, depth + 1);
            }
            Expr::Var(var) if !self.untyped(*var) => {
                self.facts.delegates.insert(*var);
            }
            _ => {}
        }
    }

    fn note_array_elem(&mut self, var: Var, elem: ArrayElem) {
        self.facts
            .array_elems
            .entry(var)
            .and_modify(|held| *held = held.join(elem))
            .or_insert(elem);
    }

    /// Marks any one-cell variable flowing into `e` (through 64-bit casts, sugar and `Select`) as a managed reference.
    fn note_managed_expr(&mut self, e: &Expr, as_ref: bool, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        match peeled(e, 8) {
            Expr::Sugar { e: inner, .. } => self.note_managed_expr(inner, as_ref, depth + 1),
            Expr::Select { then, els, .. } => {
                self.note_managed_expr(then, as_ref, depth + 1);
                self.note_managed_expr(els, as_ref, depth + 1);
            }
            Expr::Var(var) if !self.untyped(*var) => {
                self.facts.managed.insert(*var);
                if as_ref {
                    self.note(*var, &Lat::Is(Kind::Pointer));
                }
            }
            _ => {}
        }
    }

    /// Records a read of `var` as `to`; `weak` where what reads it takes either sign alike.
    // Where `signs` is on, a read under one sign is counted and says "32 bits" alone, so that
    // reads under both are settled together and not a conflict.
    fn reading(&mut self, var: Var, to: Scalar, weak: bool) {
        let counted = !weak && self.around.signs && matches!(to, Scalar::I32 | Scalar::U32);
        if counted && !self.untyped(var) {
            let count = self.facts.signs.entry(var).or_default();
            match to {
                Scalar::I32 => count.0 = count.0.saturating_add(1),
                _ => count.1 = count.1.saturating_add(1),
            }
        }
        self.note(var, &kinds::cast_evidence(to, weak || counted));
    }

    /// Whether no one-cell kind is inferred for a variable.
    fn untyped(&self, var: Var) -> bool {
        matches!(var, Var::Global { .. }) || self.wide.contains(&var)
    }

    fn note(&mut self, var: Var, lat: &Lat) {
        if self.untyped(var) || *lat == Lat::None {
            return;
        }
        let around = self.around;
        let known = self.facts.uses.entry(var).or_default();
        *known = around.join(known, lat);
    }

    fn seen(&mut self, var: Var, bytes: u32) {
        let most = self.facts.read.entry(var).or_insert(0);
        *most = (*most).max(bytes);
    }

    /// Records that the address of `var` is taken; `escapes` unless only to read or write that one cell.
    fn address(&mut self, var: Var, escapes: bool) {
        self.facts.addressed.insert(var);
        match var {
            Var::Local(n) => {
                let lowest = self.facts.lowest_local.map_or(n, |lowest| lowest.min(n));
                self.facts.lowest_local = Some(lowest);
                if escapes {
                    let low = self.facts.locals_escape.map_or(n, |low| low.min(n));
                    self.facts.locals_escape = Some(low);
                }
            }
            Var::Param(n) => {
                if escapes {
                    let low = self.facts.params_escape.map_or(n, |low| low.min(n));
                    self.facts.params_escape = Some(low);
                }
            }
            Var::Value { .. } | Var::Stack { .. } | Var::Global { .. } => {}
        }
    }
}

/// The kinds of a function's variables, and the rewriting they allow.
struct Typing<'a> {
    around: &'a Around<'a>,
    /// Variables of several cells, which no one-cell kind is given.
    wide: HashSet<Var>,
    /// Cell counts of multi-cell variables whose head states their size.
    wide_cells: HashMap<Var, u32>,
    facts: Facts,
    /// What each one-cell variable is, as far as the evidence goes.
    known: HashMap<Var, Lat>,
    /// Variables whose cell always holds a value widened as their kind widens it.
    normal: HashSet<Var>,
    /// Variables some read takes more bytes of than their kind fills.
    past: RefCell<HashSet<Var>>,
    /// Variables [`Typing::loosen`] took the kind from.
    loose: HashSet<Var>,
    /// What the function's accesses and the locals proved one cell wide say each address reaches, where `kinds` is on.
    frame: Option<Rc<Frame>>,
    /// Single-cell locals whose upper bytes past the recorded width (`1` or `2`) are proved zero at every point.
    zero_upper: HashMap<Var, u32>,
}

impl Typing<'_> {
    fn typed(&self, var: Var) -> bool {
        !matches!(var, Var::Global { .. }) && !self.wide.contains(&var)
    }

    /// What a variable is: by the evidence for one this pass types, by the project for a global.
    fn lat(&self, var: Var) -> Lat {
        match var {
            var if self.wide.contains(&var) => Lat::None,
            Var::Global {
                program,
                offset,
                statics,
            } => self.around.global(program, offset, statics),
            var => self.known.get(&var).cloned().unwrap_or_default(),
        }
    }

    fn infer(&mut self, cfg: &cfg::Cfg) {
        self.known = std::mem::take(&mut self.facts.uses);
        if !(self.flow(cfg) && self.fill(cfg) && self.refine(cfg) && self.literals(cfg)) {
            self.known.clear();
        }
    }

    /// Gives each parameter every call hands an `int` widened by its sign, that only an assignment naming it writes and that nothing in the function reads as any kind, the `int` it most likely is, then infers again, from what the first inference took, with that added.
    // ⚠ A reading of how the cell is filled, no proof: a float's four bytes are moved as an
    // `int`'s are. Where the function reads the cell as a kind, that kind stands.
    fn likely_ints(&mut self, cfg: &cfg::Cfg, first: &Consumed) {
        let Some(cells) = self.around.widened else {
            return;
        };
        // ⚠ Nor one a reference is taken of: a call made on it, or a named type it is handed
        // on as, says what it refers to once the joins are done. One no read takes four bytes
        // of is a narrower number, which an `int` would only cast.
        let referred = |var: &Var| {
            first.wanted.contains_key(var)
                || first.received.contains_key(var)
                || first.dereferenced.contains(var)
                || self.facts.managed.contains(var)
                || self.facts.array_elems.contains_key(var)
        };
        let read = &self.facts.read;
        let wide = |var: &Var| read.get(var).is_none_or(|bytes| *bytes >= 4);
        let silent = |var: &Var| matches!(self.known.get(var), None | Some(Lat::None));
        let likely: Vec<Var> = (cells.iter().map(|cell| Var::Param(*cell)))
            .filter(|var| self.typed(*var) && self.sealed(*var) && silent(var))
            .filter(|var| !referred(var) && wide(var))
            .collect();
        if likely.is_empty() {
            return;
        }
        // ⚠ As 32 bits of either sign, which a sign the function's own code reads settles: a
        // likely reading gives way to what the code says, and where it would take a kind from
        // anything the code types, a reference the parameter is copied to above all, it goes.
        let before = self.known.clone();
        if self.infer_with(cfg, first, &likely, &before) {
            return;
        }
        // One at a time, then those that each change nothing, together.
        let alone: Vec<Var> = (likely.iter().copied())
            .filter(|var| self.infer_with(cfg, first, std::slice::from_ref(var), &before))
            .collect();
        if alone.is_empty() || !self.infer_with(cfg, first, &alone, &before) {
            self.known = before;
        }
    }

    /// Infers again from what the first inference took, with each of `likely` 32 bits of either sign; `true` where no variable `before` gives a kind has another, else what is known is left as this inference made it.
    fn infer_with(
        &mut self,
        cfg: &cfg::Cfg,
        first: &Consumed,
        likely: &[Var],
        before: &HashMap<Var, Lat>,
    ) -> bool {
        let mut uses = first.uses.clone();
        for var in likely {
            uses.insert(*var, Lat::Int32);
        }
        self.facts.uses = uses;
        self.facts.dereferenced = first.dereferenced.clone();
        self.facts.wanted = first.wanted.clone();
        self.facts.received = first.received.clone();
        self.infer(cfg);
        let kept = |(var, lat): (&Var, &Lat)| *lat == Lat::None || self.known.get(var) == Some(lat);
        before.iter().all(kept)
    }

    /// Gives each variable assigned a shift of two constants the type the shift is written at, unless the variable is already a number that constant is a value of; `false` when the joins that follow run out of rounds.
    // ⚠ Last, and never among the joins: the type a compiler writes a one-bit constant at says
    // nothing of what reads the constant, so it stands only where nothing else does.
    fn literals(&mut self, cfg: &cfg::Cfg) -> bool {
        let mut given: Vec<(Var, Kind)> = Vec::new();
        each_def(cfg, &mut |target, value| {
            each_literal(value, 0, &mut |bits, at| {
                if self.typed(target) && !kinds::holds(&self.lat(target), bits) {
                    given.push((target, at.clone()));
                }
            });
        });
        if given.is_empty() {
            return true;
        }
        for (var, at) in given {
            let joined = self.around.join(&self.lat(var), &Lat::Is(at));
            self.known.insert(var, joined);
        }
        self.flow(cfg) && self.fill(cfg)
    }

    /// Makes a truth of each variable given both 0 and 1 and nothing else, where every read of it takes only whether it is zero.
    // ⚠ Only one no write through an address can reach: its cell then holds 0 or 1, and each test
    // of it against zero is the variable itself. Given 0 alone it may be a reference never set.
    fn flags(&mut self, cfg: &cfg::Cfg) {
        // Whether each variable is given only such constants, and whether a 0 and a 1 are among them.
        let mut given: HashMap<Var, (bool, bool, bool)> = HashMap::new();
        for stmt in cfg.blocks.iter().flat_map(|block| &block.stmts) {
            let mut note = |target: Var, value: Option<&Expr>| {
                let held = given.entry(target).or_insert((true, false, false));
                match value.and_then(zero_or_one) {
                    Some(true) => held.2 = true,
                    Some(false) => held.1 = true,
                    None => held.0 = false,
                }
            };
            match stmt {
                Stmt::Assign { target, value } => note(*target, Some(value)),
                Stmt::AssignMany { targets, values } if targets.len() == values.len() => {
                    for (target, value) in targets.iter().zip(values) {
                        note(*target, Some(value));
                    }
                }
                // A value of several cells fills several targets: none of them is given a constant.
                Stmt::AssignMany { targets, .. } => {
                    for target in targets {
                        note(*target, None);
                    }
                }
                _ => {}
            }
        }
        for (var, (only, zero, one)) in given {
            let (reads, tests) = self.facts.tested.get(&var).copied().unwrap_or((0, 0));
            let tested = tests > 0 && tests == reads;
            // ⚠ A parameter holds what its caller passed before any assignment here.
            let own = !matches!(var, Var::Param(_));
            let free =
                own && self.typed(var) && self.sealed(var) && kinds::takes_truth(&self.lat(var));
            if only && zero && one && tested && free {
                self.known.insert(var, Lat::Is(Kind::Bool));
            }
        }
    }

    /// Joins what each assignment gives its target until nothing changes; `false` when the rounds run out.
    // ⚠ A join stopped early has not yet met its conflicts, so its kinds must not be used.
    fn flow(&mut self, cfg: &cfg::Cfg) -> bool {
        for _ in 0..MAX_ROUNDS {
            let mut changed = false;
            each_def(cfg, &mut |target, value| {
                if !self.typed(target) {
                    return;
                }
                let given = match steps(target, value) {
                    true => Lat::Int32,
                    false => self.given(value),
                };
                let known = self.lat(target);
                let joined = self.around.join(&known, &given);
                if joined != known {
                    self.known.insert(target, joined);
                    changed = true;
                }
            });
            if !changed {
                return true;
            }
        }
        false
    }

    /// What an assignment of `value` says of its target; where `kinds` is on, a global's whole cell loaded says what the project proves the global is.
    // ⚠ A global is loaded under a cast to the width its instruction is written at, which says
    // nothing of what the cell holds.
    fn given(&self, value: &Expr) -> Lat {
        match value {
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e,
            } if self.around.kinds => match &**e {
                Expr::Var(global @ Var::Global { .. }) => self.lat(*global),
                _ => self.evidence(value, 0),
            },
            _ => self.evidence(value, 0),
        }
    }

    /// Gives a variable nothing types the kind of what it is copied into, where that is one kind; `false` when the joins that follow run out of rounds.
    fn fill(&mut self, cfg: &cfg::Cfg) -> bool {
        for _ in 0..3 {
            let mut wanted: HashMap<Var, Lat> = HashMap::new();
            each_def(cfg, &mut |target, value| {
                let Expr::Var(from) = value else {
                    return;
                };
                if self.typed(*from) && self.lat(*from) == Lat::None {
                    let slot = wanted.entry(*from).or_default();
                    *slot = self.around.join(slot, &self.lat(target));
                }
            });
            wanted.retain(|_, lat| matches!(lat, Lat::Int32 | Lat::Is(_) | Lat::Refs));
            if wanted.is_empty() {
                return true;
            }
            self.known.extend(wanted);
            if !self.flow(cfg) {
                return false;
            }
        }
        true
    }

    /// The rules of `kinds` and of `signs`, each with the joins it feeds; `false` when a join runs out of rounds.
    fn refine(&mut self, cfg: &cfg::Cfg) -> bool {
        let around = self.around;
        if around.kinds {
            if self.handed_on() && !self.flow(cfg) {
                return false;
            }
            if self.receivers(cfg) && !self.flow(cfg) {
                return false;
            }
            if !around.project.fields.is_empty() && !self.fields(cfg) {
                return false;
            }
            if self.scalar_arrays() && !(self.flow(cfg) && self.fill(cfg)) {
                return false;
            }
            if self.int_elements(cfg) && !self.flow(cfg) {
                return false;
            }
            self.defaults(cfg);
            self.flags(cfg);
            if self.dereferenced() && !self.flow(cfg) {
                return false;
            }
        }
        if around.signs && self.signs(cfg) {
            return self.flow(cfg);
        }
        true
    }

    /// Gives each variable indexed only as a primitive scalar array (`array_get_<T>` / `array_set_<T>`)
    /// its `Kind::Array(T)`, where no more specific array or object type is already known and it is
    /// never used as a raw pointer base; `true` when any took one.
    fn scalar_arrays(&mut self) -> bool {
        let mut changed = false;
        for (&var, &elem) in &self.facts.array_elems {
            let Some(scalar) = elem.scalar() else {
                continue;
            };
            if self.typed(var)
                && self.open(var)
                && !self.facts.raw_base.contains(&var)
                && !self.facts.hard_raw.contains(&var)
            {
                self.known
                    .insert(var, Lat::Is(Kind::Array(Box::new(scalar.kind()))));
                changed = true;
            }
        }
        changed
    }

    /// Gives each variable nothing types past 32 bits of either sign, every value of which is four bytes read from an array held as an array of `int`, that `int`; `true` when any took it.
    // ⚠ Never over a kind the variable's own reads give it: a float's four bytes are read from
    // an array as an `int`'s are, and an array only read is held as one of `int`.
    fn int_elements(&mut self, cfg: &cfg::Cfg) -> bool {
        let mut read: HashMap<Var, bool> = HashMap::new();
        each_def(cfg, &mut |target, value| {
            let element =
                matches!(value, Expr::Call { callee, args, .. } if self.int_element(callee, args));
            *read.entry(target).or_insert(true) &= element;
        });
        let mut changed = false;
        for (var, _) in read.into_iter().filter(|(_, every)| *every) {
            // ⚠ Not a parameter: its caller gives it a value too.
            let own = self.typed(var) && !matches!(var, Var::Param(_));
            if own && matches!(self.lat(var), Lat::None | Lat::Int32) {
                self.known.insert(var, Lat::Is(Kind::I32));
                changed = true;
            }
        }
        changed
    }

    /// Makes "a reference" of each variable a virtual call is made on where nothing else says what it is; `true` when any took it.
    // ⚠ After every other rule: a reference and no more says less than any of them would.
    fn dereferenced(&mut self) -> bool {
        let mut changed = false;
        for var in std::mem::take(&mut self.facts.dereferenced) {
            if self.typed(var) && self.lat(var) == Lat::None {
                self.known.insert(var, Lat::Is(Kind::Pointer));
                changed = true;
            }
        }
        changed
    }

    /// Gives a variable that is some reference and no more the one type every signature takes it as; `true` when any took one.
    fn handed_on(&mut self) -> bool {
        let mut changed = false;
        for (var, lat) in std::mem::take(&mut self.facts.wanted) {
            let open = matches!(self.lat(var), Lat::None | Lat::Is(Kind::Pointer));
            if open && matches!(lat, Lat::Is(_)) {
                self.known.insert(var, lat);
                changed = true;
            }
        }
        changed
    }

    /// Joins in what the project's layouts say of each value loaded from, or stored to, a field of an object of known type.
    // ⚠ What a layout says rests on the kind of the base, which the joins may then change: the
    // kinds stand only when the evidence read off them is the evidence they were found with.
    fn fields(&mut self, cfg: &cfg::Cfg) -> bool {
        let before = self.known.clone();
        let mut held: Vec<(Var, Lat)> = Vec::new();
        for _ in 0..FIELD_ROUNDS {
            let found = self.field_evidence(cfg);
            if found == held {
                return true;
            }
            self.known = before.clone();
            for (var, lat) in &found {
                let joined = self.around.join(&self.lat(*var), lat);
                self.known.insert(*var, joined);
            }
            held = found;
            if !(self.flow(cfg) && self.fill(cfg)) {
                return false;
            }
        }
        self.known = before;
        true
    }

    /// What the layouts say of each variable given a field's bytes or stored into a field, by the kinds now held, in the order of the code.
    fn field_evidence(&self, cfg: &cfg::Cfg) -> Vec<(Var, Lat)> {
        let mut found = Vec::new();
        each_def(cfg, &mut |target, value| {
            if let Expr::Load { ty, addr, offset } = peeled(value, 8) {
                let lat = self.field(addr, *offset, ty.bytes(), 0);
                // ⚠ Four bytes loaded as an `int` are not a float until a read says so.
                let says = !matches!(lat, Lat::None | Lat::Is(Kind::F32));
                if says && self.typed(target) {
                    found.push((target, lat));
                }
            }
            if let Some(lat) = self.field_element(peeled(value, 8)) {
                if self.typed(target) {
                    found.push((target, lat));
                }
            }
        });
        for stmt in cfg.blocks.iter().flat_map(|block| &block.stmts) {
            let Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } = stmt
            else {
                continue;
            };
            let Expr::Var(var) = peeled(value, kind.bytes()) else {
                continue;
            };
            // A reference stored to a field may derive from what the field takes: only a number says what the variable is.
            let lat = match self.field(addr, *offset, kind.bytes(), 0) {
                Lat::Is(of) if kinds::reference(&of) => Lat::None,
                lat => lat,
            };
            if lat != Lat::None && self.typed(*var) {
                found.push((*var, lat));
            }
        }
        found
    }

    /// What the project's layout says the `bytes` bytes at `offset` from `addr` are; nothing where the type `addr` points at, or its field, is not known.
    fn field(&self, addr: &Expr, offset: u32, bytes: u32, depth: u32) -> Lat {
        let found = based(addr, offset).and_then(|(base, offset)| {
            let owner = self.owner(base, depth)?;
            self.around.project.field(owner, offset)
        });
        match found {
            Some(field) if field.bytes == bytes => kinds::field(&field.kind, bytes),
            _ => Lat::None,
        }
    }

    /// The type of the object `addr` points at, where a variable's kind or a field's says.
    fn owner(&self, addr: &Expr, depth: u32) -> Option<TypeKey> {
        if depth > MAX_OWNERS {
            return None;
        }
        let kind = match addr {
            Expr::Var(var) => match self.lat(*var).kind() {
                Kind::Object(name) => return TypeKey::of_name(&name),
                _ if *var == Var::Param(0) => return self.facts.value_receiver,
                _ => return None,
            },
            Expr::Cast {
                to: Scalar::I64 | Scalar::U64,
                e,
            } => return self.owner(e, depth + 1),
            Expr::Load {
                ty: Scalar::U64,
                addr: under,
                offset,
            } => self.field(under, *offset, 8, depth + 1).kind(),
            _ => return None,
        };
        match kind {
            Kind::Object(name) => TypeKey::of_name(&name),
            _ => None,
        }
    }

    /// Gives a variable nothing types the width of its widest read, where each value it is given is an integer constant that fits: a `byte`, a `ushort`, or 32 bits of either sign.
    // ⚠ Never one whose cell is read whole, which says more than its low bytes do, nor one whose
    // address is taken, which something else may then fill.
    fn defaults(&mut self, cfg: &cfg::Cfg) {
        // The bytes the constants each variable is given fill; 0 once it is given anything else.
        let mut given: HashMap<Var, u32> = HashMap::new();
        each_def(cfg, &mut |target, value| {
            let bytes = match value {
                Expr::Const(c) => kinds::integer_bytes(c),
                // A shift of two constants is the constant it makes.
                other => literal_shift(other).map_or(0, |(bits, at)| {
                    let kind = at.clone();
                    kinds::integer_bytes(&Const { bits, kind })
                }),
            };
            let held = given.entry(target).or_insert(bytes);
            *held = match bytes.min(*held) {
                0 => 0,
                _ => bytes.max(*held),
            };
        });
        for (var, bytes) in given {
            let read = self.facts.read.get(&var).copied().unwrap_or(0);
            let open = self.typed(var)
                && self.lat(var) == Lat::None
                && !self.facts.addressed.contains(&var);
            if bytes == 0 || !(1..=4).contains(&read) || !open {
                continue;
            }
            let lat = match bytes.max(read) {
                1 => Lat::Is(Kind::U8),
                2 => Lat::Is(Kind::U16),
                _ => Lat::Int32,
            };
            self.known.insert(var, lat);
        }
    }

    /// Settles the sign of each 32-bit integer read under one: the sign an assignment gives its set, else the one more reads take; `true` when any took one.
    // A variable goes with every variable it is copied to or from. Where a set cannot agree, one
    // whose own reads all take one sign keeps that sign, as it does with `signs` off.
    fn signs(&mut self, cfg: &cfg::Cfg) -> bool {
        if self.facts.signs.is_empty() {
            return false;
        }
        let mut groups = Groups::default();
        each_def(cfg, &mut |target, value| {
            if let Expr::Var(from) = value {
                if self.typed(target) && self.typed(*from) {
                    groups.join(target, *from);
                }
            }
        });
        let own = |var: &Var| self.facts.signs.get(var).copied().unwrap_or((0, 0));
        let mut sets: HashMap<Var, Signs> = HashMap::new();
        for (var, lat) in &self.known {
            let set = sets.entry(groups.find(*var)).or_default();
            match lat {
                Lat::None | Lat::Int32 => {}
                Lat::Is(Kind::I32) => set.int = true,
                Lat::Is(Kind::U32) => set.uint = true,
                _ => set.other = true,
            }
            let (signed, unsigned) = own(var);
            set.signed = set.signed.saturating_add(signed);
            set.unsigned = set.unsigned.saturating_add(unsigned);
        }
        let mut settled: Vec<(Var, Kind)> = Vec::new();
        for (var, lat) in &self.known {
            let Some(set) = sets.get(&groups.find(*var)) else {
                continue;
            };
            if *lat != Lat::Int32 {
                continue;
            }
            let (signed, unsigned) = own(var);
            let agreed = !set.other && !(set.int && set.uint);
            let kind = match agreed {
                true if set.int => Kind::I32,
                true if set.uint => Kind::U32,
                true if set.unsigned > set.signed => Kind::U32,
                true if set.signed > 0 => Kind::I32,
                false if unsigned > 0 && signed == 0 => Kind::U32,
                false if signed > 0 && unsigned == 0 => Kind::I32,
                _ => continue,
            };
            settled.push((*var, kind));
        }
        let changed = !settled.is_empty();
        for (var, kind) in settled {
            self.known.insert(var, Lat::Is(kind));
        }
        changed
    }

    /// Finds the variables every assignment leaves widened as their kind widens.
    fn settle(&mut self, cfg: &cfg::Cfg) {
        let normal: HashSet<Var> = self
            .known
            .iter()
            // ⚠ What the project proves of a parameter is an `int` widened by its sign, or the plain
            // kind every call widens it as, and a kind those widen into.
            .filter(|(var, lat)| {
                let kind = lat.kind();
                let int = match var {
                    Var::Param(n) => {
                        let widened = self.around.widened.is_some_and(|cells| cells.contains(n));
                        let handed = self.around.handed(*n);
                        let under = |from: &Kind| *from == kind || kinds::widens(from, &kind);
                        (widened && kind == Kind::I32) || handed.as_ref().is_some_and(under)
                    }
                    _ => true,
                };
                self.sealed(**var) && kinds::narrow(&kind) && int
            })
            .map(|(var, _)| *var)
            .collect();
        self.normal = normal;
        for _ in 0..MAX_ROUNDS {
            let mut failed = Vec::new();
            each_def(cfg, &mut |target, value| {
                if self.normal.contains(&target) && !self.norm(value, &self.lat(target).kind(), 0) {
                    failed.push(target);
                }
            });
            if failed.is_empty() {
                return;
            }
            for var in failed {
                self.normal.remove(&var);
            }
        }
        self.normal.clear();
    }

    /// Takes the kind from each number narrower than its cell that is read past its kind and not proved widened as it.
    // ⚠ Declared `int`, such a variable reads as 32 bits where the code takes the 64 its cell
    // holds. One that loses its kind is a whole cell to what it is copied into, hence the rounds.
    fn loosen(&mut self, cfg: &cfg::Cfg) {
        for round in 0..=LOOSE_ROUNDS {
            let unproved = |(var, lat): (&Var, &Lat)| {
                (kinds::number_bytes(&lat.kind()).is_some() && !self.normal.contains(var))
                    .then_some(*var)
            };
            let mut loose: Vec<Var> = self.known.iter().filter_map(unproved).collect();
            if loose.is_empty() {
                return;
            }
            if round < LOOSE_ROUNDS {
                self.past.borrow_mut().clear();
                // The reads are those the rewrite itself meets: it runs on a copy, for them alone.
                for block in &cfg.blocks {
                    for stmt in &block.stmts {
                        self.stmt(&mut stmt.clone());
                    }
                    self.term(&mut block.term.clone());
                }
                let past = self.past.borrow();
                loose.retain(|var| past.contains(var));
            }
            if loose.is_empty() {
                return;
            }
            for var in loose {
                self.known.insert(var, Lat::Conflict);
                self.loose.insert(var);
            }
        }
    }

    /// Notes a read of `var` that takes more of its cell than its kind fills.
    fn read(&self, var: Var, read: &Read) {
        let Some(own) = kinds::number_bytes(&self.lat(var).kind()) else {
            return;
        };
        let taken = match read {
            Read::As(to, _) => to.bytes(),
            Read::Low(bytes) => *bytes,
            // What takes the cell as a kind reads as much of it as that kind fills.
            Read::Hint(lat) => kinds::number_bytes(&lat.kind()).unwrap_or(8),
            Read::Operand { at, .. } => kinds::number_bytes(at).unwrap_or(8),
            Read::Cell | Read::Truth | Read::Base | Read::Keep => 8,
        };
        if taken > own {
            self.past.borrow_mut().insert(var);
        }
    }

    /// Whether only an assignment that names the variable writes it.
    fn sealed(&self, var: Var) -> bool {
        match var {
            // Where `kinds` is on, an address only ever used to read or write its own cell reaches
            // no other local: only one handed on or offset does, and that one stops before the next
            // local `values::widths` proved one cell wide.
            Var::Local(n) if self.around.kinds => {
                let reached = self.facts.locals_escape.is_some_and(|low| n >= low);
                let named = (self.frame.as_ref()).is_some_and(|frame| frame.named_only(var));
                (!reached || named) && !self.facts.addressed.contains(&var)
            }
            Var::Local(n) => self.facts.lowest_local.is_none_or(|lowest| n < lowest),
            Var::Value { .. } | Var::Stack { .. } => !self.facts.addressed.contains(&var),
            // A caller sets a parameter: only where the project proves every caller widens it, and
            // no address of it or of a parameter below it is handed on.
            Var::Param(n) => {
                let widened = self.around.widened.is_some_and(|cells| cells.contains(&n))
                    || self.around.handed(n).is_some();
                let reached = self.facts.params_escape.is_some_and(|low| n >= low);
                widened && !reached && !self.facts.addressed.contains(&var)
            }
            Var::Global { .. } => false,
        }
    }

    /// What an expression is, by its own form.
    fn evidence(&self, e: &Expr, depth: u32) -> Lat {
        if depth > MAX_DEPTH {
            return Lat::Conflict;
        }
        match e {
            // An integer literal is whatever reads it; a float literal a source could hold is a float.
            Expr::Const(c) => match c.kind {
                Kind::Bool => Lat::Is(Kind::Bool),
                Kind::F64 => Lat::Is(Kind::F64),
                Kind::F32 if kinds::plausible_float(c.bits as u32) => Lat::Is(Kind::F32),
                _ => Lat::None,
            },
            Expr::Var(var) => self.lat(*var),
            Expr::Cast { to, .. } => Lat::Is(to.kind()),
            Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => Lat::Is(Kind::Bool),
            Expr::Unary { op, e: inner } => {
                // Under an operator a shift of two constants is of the type it is written at: the operator works at it.
                let under = match literal_shift(inner) {
                    Some((_, at)) => Lat::Is(at.clone()),
                    None => self.evidence(inner, depth + 1),
                };
                match (op, under) {
                    (UnOp::Neg, Lat::Is(kind))
                        if matches!(kind, Kind::I32 | Kind::I64 | Kind::F32 | Kind::F64) =>
                    {
                        Lat::Is(kind)
                    }
                    (UnOp::BitNot, Lat::Is(kind))
                        if matches!(kind, Kind::I32 | Kind::U32 | Kind::I64 | Kind::U64) =>
                    {
                        Lat::Is(kind)
                    }
                    _ => Lat::None,
                }
            }
            Expr::Binary { op, .. } if op.is_logical() => Lat::Is(Kind::Bool),
            // A shift of two constants is the constant it makes: an integer literal, as above.
            Expr::Binary { .. } if literal_shift(e).is_some() => Lat::None,
            // A bit operation yields a 32-bit integer of either sign, whichever its casts name.
            Expr::Binary { op, at, .. }
                if either_sign(*op) && matches!(at, Kind::I32 | Kind::U32) =>
            {
                Lat::Int32
            }
            Expr::Binary { at, .. } => match at {
                Kind::Unknown => Lat::None,
                at => Lat::Is(at.clone()),
            },
            Expr::Select { then, els, .. } => {
                let (then, els) = (
                    self.evidence(then, depth + 1),
                    self.evidence(els, depth + 1),
                );
                self.around.join(&then, &els)
            }
            // Four bytes and eight are loaded as they lie; a narrower load names its type.
            Expr::Load { ty, .. } => match ty {
                Scalar::I32 | Scalar::U64 => Lat::None,
                ty => Lat::Is(ty.kind()),
            },
            Expr::Call {
                callee,
                args,
                returns,
            } => match self
                .element(callee, args)
                .or_else(|| self.around.cast_yields(callee))
                .or_else(|| self.around.runtime_result(callee, args, *returns))
            {
                Some(lat) => lat,
                None => match self.around.yields(callee, *returns).0 {
                    Lat::None
                        if self.around.kinds
                            && (kinds::managed_yield(callee, *returns)
                                || kinds::raw_ptr_yield(callee)
                                || self.around.delegate_yield(callee, *returns)) =>
                    {
                        Lat::Is(Kind::Pointer)
                    }
                    lat => lat,
                },
            },
            Expr::NewObject(ty) => Lat::Is(Kind::Object(ty.name.clone())),
            // An array is a reference to its elements: objects, or values held in place.
            Expr::NewArray { ty, .. } if self.around.kinds => {
                let element = match ty.flags & VALUE != 0 {
                    true => Kind::Value {
                        ty: ty.name.clone(),
                        cells: ty.byte_size.div_ceil(8).max(1),
                    },
                    false => Kind::Object(ty.name.clone()),
                };
                Lat::Is(Kind::Array(Box::new(element)))
            }
            Expr::NewArray { .. } | Expr::AddrOf { .. } | Expr::ByteOffset { .. } => {
                Lat::Is(Kind::Pointer)
            }
            Expr::StringConstant { .. } => Lat::Is(Kind::String),
            _ => Lat::None,
        }
    }

    /// Whether the cell of `e` is what a value of kind `k` widens to, so that reading it as `k` changes nothing.
    fn norm(&self, e: &Expr, k: &Kind, depth: u32) -> bool {
        if matches!(k, Kind::I64 | Kind::U64 | Kind::F64) {
            return true;
        }
        if depth > MAX_DEPTH {
            return false;
        }
        let fits = |shape: &Kind| shape == k || kinds::widens(shape, k);
        match e {
            Expr::Const(c) => kinds::normal(k, c.bits),
            Expr::Var(var) => self.normal.contains(var) && fits(&self.lat(*var).kind()),
            Expr::Cast { to, .. } => fits(&to.kind()),
            Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => fits(&Kind::Bool),
            Expr::Binary { op, .. } if op.is_logical() => fits(&Kind::Bool),
            Expr::Binary { at, .. } => match literal_shift(e) {
                Some((bits, _)) => kinds::normal(k, bits),
                None => fits(at),
            },
            Expr::Select { then, els, .. } => {
                self.norm(then, k, depth + 1) && self.norm(els, k, depth + 1)
            }
            Expr::Load { ty, .. } => fits(&ty.kind()),
            Expr::Call {
                callee, returns, ..
            } => {
                let shape = self.around.yields(callee, *returns).1;
                shape.is_some_and(|shape| fits(&shape))
            }
            _ => false,
        }
    }

    /// Whether an expression is a truth value and nothing more.
    fn truth(&self, e: &Expr) -> bool {
        match e {
            Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => true,
            Expr::Binary { op, .. } if op.is_logical() => true,
            other => self.evidence(other, 0) == Lat::Is(Kind::Bool),
        }
    }

    /// Finds single-cell locals whose upper bytes past `1` or `2` bytes are zero at every point, so narrow offset-0 stores into them equal assignments.
    fn find_zero_upper(&mut self, cfg: &cfg::Cfg) {
        if !self.around.kinds {
            return;
        }
        // `Some(w)` is the widest byte width (`0`, `1`, or `2`) any write touches; `None` disqualifies the local.
        let mut widths: HashMap<Var, Option<u32>> = HashMap::new();
        let mut note = |var: Var, w: Option<u32>| {
            let slot = widths.entry(var).or_insert(Some(0));
            *slot = match (*slot, w) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        };
        for block in &cfg.blocks {
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Store {
                        kind,
                        addr: Expr::AddrOf { var, cell: 0 },
                        offset: 0,
                        ..
                    } if matches!(var, Var::Local(_)) => {
                        let w = match kind {
                            StoreKind::U8 => Some(1),
                            StoreKind::U16 => Some(2),
                            _ => None,
                        };
                        note(*var, w);
                    }
                    Stmt::Store {
                        addr: Expr::AddrOf { var, .. },
                        ..
                    }
                    | Stmt::StoreBytes {
                        addr: Expr::AddrOf { var, .. },
                        ..
                    }
                    | Stmt::StoreF32Slots {
                        addr: Expr::AddrOf { var, .. },
                        ..
                    }
                    | Stmt::StepI32 {
                        addr: Expr::AddrOf { var, .. },
                        ..
                    } if matches!(var, Var::Local(_)) => note(*var, None),
                    Stmt::ZeroBytes {
                        addr: Expr::AddrOf { var, cell: 0 },
                        bytes,
                    } if matches!(var, Var::Local(_)) => {
                        note(*var, (*bytes <= 8).then_some(0));
                    }
                    Stmt::ZeroBytes {
                        addr: Expr::AddrOf { var, .. },
                        ..
                    } if matches!(var, Var::Local(_)) => note(*var, None),
                    Stmt::Assign { target, value } if matches!(target, Var::Local(_)) => {
                        let w = if is_zero(value) {
                            Some(0)
                        } else if self.norm(value, &Kind::U8, 0) {
                            Some(1)
                        } else if self.norm(value, &Kind::U16, 0) {
                            Some(2)
                        } else {
                            None
                        };
                        note(*target, w);
                    }
                    Stmt::AssignMany { targets, .. } => {
                        for target in targets {
                            if matches!(target, Var::Local(_)) {
                                note(*target, None);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for (var, width) in widths {
            if let Some(w) = width {
                if w <= 2 && self.plain(var) {
                    self.zero_upper.insert(var, w);
                }
            }
        }
    }

    /// Whether only accesses of its one cell go through an address that reaches the variable.
    fn plain(&self, var: Var) -> bool {
        let reached = match var {
            Var::Local(n) => {
                let escaped = self.facts.locals_escape.is_some_and(|low| n >= low);
                let direct = self.around.kinds
                    && (self.frame.as_ref()).is_some_and(|frame| frame.direct_only(var));
                escaped && !direct
            }
            Var::Param(n) => self.facts.params_escape.is_some_and(|low| n >= low),
            Var::Value { .. } | Var::Stack { .. } | Var::Global { .. } => true,
        };
        !reached && !self.wide.contains(&var)
    }

    /// The local or parameter whose own cell a load at `offset` through `addr` reads.
    fn own_read(&self, addr: &Expr, offset: u32) -> Option<Var> {
        match addr {
            Expr::AddrOf { var, cell: 0 } if offset == 0 && self.plain(*var) => Some(*var),
            _ => None,
        }
    }

    /// The local or parameter a write of `bytes` bytes through `addr` sets, where no read of it takes more.
    // ⚠ A narrower write leaves the rest of the cell as it was, which an assignment would not.
    fn own_cell(&self, addr: &Expr, offset: u32, bytes: u32) -> Option<Var> {
        let var = self.own_read(addr, offset)?;
        let read = self.facts.read.get(&var).copied().unwrap_or(0);
        (bytes <= 8 && read <= bytes).then_some(var)
    }

    fn stmt(&self, stmt: &mut Stmt) {
        let replaced = match stmt {
            Stmt::Assign { target, value } => {
                if !steps(*target, value) {
                    self.expr(value, &Read::Hint(self.lat(*target)), 0);
                }
                None
            }
            Stmt::AssignMany { targets, values } => {
                for (target, value) in targets.iter().zip(values.iter_mut()) {
                    self.expr(value, &Read::Hint(self.lat(*target)), 0);
                }
                None
            }
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } => {
                self.merge(addr, offset);
                self.expr(value, &store_read(*kind), 0);
                // A constant stored to a field is of the kind the project's layout gives the field.
                if self.around.kinds {
                    if let Expr::Const(c) = &mut *value {
                        kinds::retype(c, &self.field(addr, *offset, kind.bytes(), 0).kind());
                    }
                }
                match self.own_cell(addr, *offset, kind.bytes()) {
                    Some(var) => {
                        let mut value = take(value);
                        if let Expr::Const(c) = &mut value {
                            self.constant(c, &Read::Hint(self.lat(var)));
                        }
                        Some(Stmt::Assign { target: var, value })
                    }
                    None => {
                        let zero_up = matches!(kind, StoreKind::U8 | StoreKind::U16)
                            .then(|| self.own_read(addr, *offset))
                            .flatten()
                            .filter(|var| {
                                self.zero_upper.get(var).is_some_and(|w| *w <= kind.bytes())
                            });
                        match zero_up {
                            Some(var) => {
                                let to = match kind {
                                    StoreKind::U8 => Scalar::U8,
                                    _ => Scalar::U16,
                                };
                                let mut value = take(value);
                                match &mut value {
                                    Expr::Const(c) => {
                                        c.bits = kinds::cast_bits(to, c.bits);
                                        self.constant(c, &Read::Hint(self.lat(var)));
                                    }
                                    other if !self.norm(other, &to.kind(), 0) => {
                                        value = Expr::Cast {
                                            to,
                                            e: Box::new(value),
                                        };
                                    }
                                    _ => {}
                                }
                                Some(Stmt::Assign { target: var, value })
                            }
                            None => {
                                self.expr(addr, &Read::Base, 0);
                                None
                            }
                        }
                    }
                }
            }
            Stmt::StoreBytes {
                addr,
                offset,
                value,
                ..
            }
            | Stmt::StoreF32Slots {
                addr,
                offset,
                value,
            } => {
                self.merge(addr, offset);
                self.expr(addr, &Read::Base, 0);
                self.expr(value, &Read::Cell, 0);
                None
            }
            Stmt::ZeroBytes { addr, bytes } => {
                let assigned = self.own_cell(addr, 0, *bytes).or_else(|| {
                    (*bytes <= 8)
                        .then(|| self.own_read(addr, 0))
                        .flatten()
                        .filter(|var| self.zero_upper.get(var).is_some_and(|w| *w <= *bytes))
                });
                match assigned {
                    Some(var) => {
                        let mut zero = Const::i32(0);
                        self.constant(&mut zero, &Read::Hint(self.lat(var)));
                        Some(Stmt::Assign {
                            target: var,
                            value: Expr::Const(zero),
                        })
                    }
                    None => {
                        let narrow_wide = self.around.kinds
                            && match &*addr {
                                Expr::AddrOf { var, cell: 0 } if self.wide.contains(var) => self
                                    .wide_cells
                                    .get(var)
                                    .is_some_and(|cells| u64::from(*bytes) < u64::from(*cells) * 8),
                                _ => false,
                            };
                        let kind = match (&*addr, *bytes) {
                            // Through a variable's own address a clear stays one unless it clears
                            // a narrow prefix of a multi-cell variable: an assignment would say the
                            // whole cell.
                            (Expr::AddrOf { .. }, _) if !narrow_wide => None,
                            (_, 1) => Some(StoreKind::U8),
                            (_, 2) => Some(StoreKind::U16),
                            (_, 4) => Some(StoreKind::I32),
                            (_, 8) => Some(StoreKind::U64),
                            _ => None,
                        };
                        match kind {
                            Some(kind) => {
                                let (mut addr, mut offset) = (take(addr), 0);
                                self.merge(&mut addr, &mut offset);
                                self.expr(&mut addr, &Read::Base, 0);
                                Some(Stmt::Store {
                                    kind,
                                    addr,
                                    offset,
                                    value: Expr::Const(Const::i32(0)),
                                })
                            }
                            None => {
                                self.expr(addr, &Read::Base, 0);
                                None
                            }
                        }
                    }
                }
            }
            Stmt::StepI32 { addr, offset, .. } => {
                self.merge(addr, offset);
                self.expr(addr, &Read::Base, 0);
                None
            }
            Stmt::Eval(e) => {
                self.expr(e, &Read::Cell, 0);
                None
            }
        };
        if let Some(new) = replaced {
            *stmt = new;
        }
    }

    fn term(&self, term: &mut Terminator) {
        let read = term_read(term, &self.around.returned);
        if let Some(e) = term.expr_mut() {
            self.expr(e, &read, 0);
        }
    }

    fn expr(&self, e: &mut Expr, read: &Read, depth: u32) {
        if depth > MAX_DEPTH {
            return;
        }
        let d = depth + 1;
        let replaced = match e {
            Expr::Const(c) => {
                self.constant(c, read);
                None
            }
            Expr::Sugar { e: inner, .. } => {
                self.expr(inner, read, d);
                None
            }
            Expr::Cast { to, e: inner } => {
                self.expr(inner, &under_cast(*to, read), d);
                self.cast(*to, inner, read)
            }
            Expr::Binary { op, at, l, r } => {
                let (left, right) = operand_reads(*op, at);
                self.expr(l, &left, d);
                self.expr(r, &right, d);
                self.binary(*op, at, l, r, read)
            }
            Expr::Unary {
                op: UnOp::Not,
                e: inner,
            } => {
                self.expr(inner, &Read::Truth, d);
                Some(negated(take(inner)))
            }
            Expr::Unary { e: inner, .. } => {
                self.expr(inner, &Read::Keep, d);
                None
            }
            Expr::Truth(inner) => {
                self.expr(inner, &Read::Truth, d);
                let folded = match &**inner {
                    Expr::Const(c) => Some(Expr::Const(Const::bool(c.bits != 0))),
                    _ => None,
                };
                match folded {
                    None if self.stands_for_truth(inner, read) => Some(take(inner)),
                    folded => folded,
                }
            }
            Expr::Select { cond, then, els } => {
                self.expr(cond, &Read::Truth, d);
                self.expr(then, read, d);
                self.expr(els, read, d);
                None
            }
            Expr::Call { callee, args, .. } => {
                let reads = self
                    .around
                    .arg_reads(callee, args, &self.wide, &self.wide_cells);
                for (arg, read) in args.iter_mut().zip(&reads) {
                    self.expr(arg, read, d);
                }
                None
            }
            Expr::Load { ty, addr, offset } => {
                self.merge(addr, offset);
                match self.own_read(addr, *offset) {
                    Some(var) => {
                        match *ty {
                            Scalar::U64 => self.read(var, read),
                            ty => self.read(var, &Read::As(ty, false)),
                        }
                        Some(self.read_of(*ty, var, read))
                    }
                    None => {
                        self.expr(addr, &Read::Base, d);
                        None
                    }
                }
            }
            Expr::LoadBytes { addr, offset, .. } => {
                self.merge(addr, offset);
                self.expr(addr, &Read::Base, d);
                None
            }
            Expr::ByteOffset { addr, offset } => {
                self.expr(addr, &Read::Base, d);
                self.expr(offset, &Read::Cell, d);
                None
            }
            Expr::ExtractBytes { value: inner, .. }
            | Expr::Cell { base: inner, .. }
            | Expr::VirtualFunctionRef {
                receiver: inner, ..
            } => {
                self.expr(inner, &Read::Cell, d);
                None
            }
            Expr::NewArray { len, .. } => {
                self.expr(len, &Read::Hint(Lat::Is(Kind::I32)), d);
                None
            }
            Expr::Cells(items) => {
                for item in items {
                    self.expr(item, &Read::Cell, d);
                }
                None
            }
            Expr::Vector3(parts) => {
                for part in parts.iter_mut() {
                    self.expr(part, &Read::Hint(Lat::Is(Kind::F32)), d);
                }
                None
            }
            Expr::Var(var) => {
                self.read(*var, read);
                None
            }
            Expr::GuidEmpty
            | Expr::AddrOf { .. }
            | Expr::ZeroSlots(_)
            | Expr::NewObject(_)
            | Expr::FunctionRef { .. }
            | Expr::BuiltinFunctionRef { .. }
            | Expr::StringConstant { .. }
            | Expr::BuiltinGlobal(_) => None,
        };
        if let Some(new) = replaced {
            *e = new;
        }
    }

    /// Gives a constant the kind of what reads it; its bits stay.
    fn constant(&self, c: &mut Const, read: &Read) {
        let want = match read {
            Read::Hint(lat) => lat.kind(),
            Read::As(to, _) => to.kind(),
            Read::Cell | Read::Truth | Read::Low(_) | Read::Base => Kind::Unknown,
            // An operator converts a literal by the literal's own type, which must stay.
            Read::Operand { .. } | Read::Keep => return,
        };
        kinds::retype(c, &want);
    }

    /// What `as_to(inner)` becomes, `inner` already rewritten, where the cast goes.
    fn cast(&self, to: Scalar, inner: &mut Expr, read: &Read) -> Option<Expr> {
        if let Expr::Const(c) = inner {
            return Some(Expr::Const(Const {
                bits: kinds::cast_bits(to, c.bits),
                kind: to.kind(),
            }));
        }
        if matches!(read, Read::Keep) {
            return None;
        }
        // A load read at once as another type of its width is a load of that type.
        let retyped = match inner {
            Expr::Load { ty, .. } if *ty != to && ty.bytes() == to.bytes() && to != Scalar::I64 => {
                *ty = to;
                true
            }
            _ => false,
        };
        (retyped || self.drops(to, inner, read)).then(|| take(inner))
    }

    /// Whether `as_to(inner)`, read as `read`, says nothing that `inner` does not.
    fn drops(&self, to: Scalar, inner: &Expr, read: &Read) -> bool {
        let k = to.kind();
        let wide = matches!(to, Scalar::I64 | Scalar::U64 | Scalar::F64);
        // A cell already widened as the cast widens it: the cast is the identity, wherever it stands.
        let same = !wide && self.norm(inner, &k, 0);
        match read {
            Read::Keep => false,
            // A read of the low bytes looks through a cast that keeps as many.
            Read::Low(bytes) => to.bytes() >= *bytes || same,
            Read::As(outer, _) => outer.bytes() <= to.bytes() || same,
            Read::Operand { weak, at } => {
                if same {
                    return true;
                }
                // The operator's own type must say what the cast said, or the operand must.
                if k != *at {
                    return false;
                }
                let given = self.evidence(inner, 0);
                // With `signs` on a read under a sign no longer widens a narrower variable's
                // kind, and C# widens such an operand itself; never a `bool`, which it does not.
                let narrower = |from: &Kind| *from != Kind::Bool && kinds::widens(from, &k);
                let promoted =
                    self.around.signs && matches!(&given, Lat::Is(from) if narrower(from));
                if promoted || given == Lat::Is(k) {
                    return true;
                }
                *weak
                    && match to {
                        Scalar::I32 | Scalar::U32 => matches!(
                            given,
                            Lat::Int32 | Lat::Is(Kind::I32 | Kind::U32 | Kind::Bool | Kind::Hash)
                        ),
                        Scalar::I64 | Scalar::U64 => !kinds::thin(&given),
                        _ => false,
                    }
            }
            Read::Cell | Read::Truth | Read::Hint(_) | Read::Base => match to {
                Scalar::I64 | Scalar::U64 => true,
                Scalar::F64 => self.evidence(inner, 0) == Lat::Is(Kind::F64),
                _ => same,
            },
        }
    }

    /// A load of a variable's own cell through its address, as a read of the variable.
    fn read_of(&self, ty: Scalar, var: Var, read: &Read) -> Expr {
        let cell = Expr::Var(var);
        match ty == Scalar::U64 || self.drops(ty, &cell, read) {
            true => cell,
            false => Expr::cast(ty, cell),
        }
    }

    /// What a binary operator over operands already rewritten becomes, where it becomes another expression.
    fn binary(
        &self,
        op: BinOp,
        at: &Kind,
        l: &mut Expr,
        r: &mut Expr,
        read: &Read,
    ) -> Option<Expr> {
        if op == BinOp::Shl {
            if let (Expr::Const(value), Expr::Const(count)) = (&*l, &*r) {
                if let Some(bits) = kinds::shifted(at, value.bits, count.bits) {
                    // A constant like any written whole: it takes the kind of what reads it.
                    let mut folded = Const {
                        bits,
                        kind: at.clone(),
                    };
                    self.constant(&mut folded, read);
                    return Some(Expr::Const(folded));
                }
            }
        }
        if op == BinOp::And {
            // A mask that clears a bit or two reads as the bits it clears.
            for side in [&mut *l, &mut *r] {
                let mask = match side {
                    Expr::Const(c) => kinds::cleared(at, c.bits),
                    _ => None,
                };
                if let Some(bits) = mask {
                    *side = Expr::Unary {
                        op: UnOp::BitNot,
                        e: Box::new(Expr::Const(Const {
                            bits,
                            kind: at.clone(),
                        })),
                    };
                    return None;
                }
            }
        }
        if matches!(op, BinOp::Eq | BinOp::Ne) && !at.is_float() {
            let tested = if is_zero(r) {
                Some(l)
            } else if is_zero(l) {
                Some(r)
            } else {
                None
            };
            // `!x` is a truth value whatever `x` holds; `x` in place of `x != 0` must be one itself.
            let stands = |tested: &Expr| match op {
                BinOp::Eq => self.truth(tested),
                _ => self.stands_for_truth(tested, read),
            };
            if let Some(tested) = tested.filter(|tested| stands(tested)) {
                let tested = take(tested);
                return Some(match op {
                    BinOp::Eq => negated(tested),
                    _ => tested,
                });
            }
        }
        None
    }

    /// Whether `e` may stand where "`e` is not zero" stood, read as `read`.
    // ⚠ A variable or a call said to be a truth value may still hold more than 0 or 1: it stands
    // for its own test only where nothing but the test is taken.
    fn stands_for_truth(&self, e: &Expr, read: &Read) -> bool {
        match read {
            Read::Truth => self.truth(e),
            _ => self.truth(e) && self.norm(e, &Kind::Bool, 0),
        }
    }

    /// Adds a constant `byte_offset` under an access into the access's own offset, unless that address is also a value.
    fn merge(&self, addr: &mut Expr, offset: &mut u32) {
        for _ in 0..8 {
            let merged = match addr {
                Expr::ByteOffset {
                    addr: base,
                    offset: by,
                } => match (base_of(base), &**by) {
                    (Some(key), Expr::Const(c)) if !self.facts.apart.contains(&(key, c.bits)) => {
                        u32::try_from(c.bits)
                            .ok()
                            .and_then(|add| offset.checked_add(add))
                            .map(|sum| (sum, take(base)))
                    }
                    _ => None,
                },
                _ => None,
            };
            let Some((sum, base)) = merged else {
                return;
            };
            *offset = sum;
            *addr = base;
        }
    }

    /// Writes the kinds found into the head, where the printer and the names pass read them.
    fn record(&self, f: &mut cfg::Function) {
        // Only an assignment makes a whole value of several cells; a store fills a part of one.
        let mut wide: Vec<(Var, Kind)> = Vec::new();
        for stmt in f.cfg.blocks.iter().flat_map(|block| &block.stmts) {
            match stmt {
                Stmt::Assign { target, value } if self.wide.contains(target) => {
                    wide.push((*target, self.wide_kind(value)));
                }
                _ => {}
            }
        }
        let mut found: HashMap<Var, Kind> = HashMap::new();
        for (var, kind) in wide {
            let known = found.entry(var).or_insert_with(|| kind.clone());
            if *known != kind {
                *known = Kind::Unknown;
            }
        }
        // A value an instruction names the type of is a value of that type.
        let mut small_values: Vec<(Var, String)> = Vec::new();
        if self.around.kinds {
            let named = values(&f.cfg, &f.head, self.around.project);
            for (var, ty, stated) in named {
                if self.wide.contains(&var) {
                    let held = found
                        .get(&var)
                        .or_else(|| f.head.vars.get(&var).map(|info| &info.kind));
                    match held.cloned() {
                        Some(Kind::Aggregate(cells)) if stated.is_none_or(|n| n == cells) => {
                            found.insert(var, Kind::Value { ty, cells });
                        }
                        _ => {}
                    }
                } else if stated.is_none_or(|n| n == 1)
                    && matches!(self.lat(var), Lat::None | Lat::Conflict)
                    && small_value_struct(self.around.project, &ty)
                {
                    small_values.push((var, ty));
                }
            }
        }
        // ⚠ Not over a kind a list gives the value: a vector natives make and take is a vector.
        if self.around.kinds {
            for var in handles(&f.cfg, &self.wide) {
                let unsaid = matches!(found.get(&var), Some(Kind::Aggregate(2) | Kind::Unknown));
                if unsaid {
                    found.insert(var, Kind::Handle);
                }
            }
        }
        let (managed, raw, alloc_managed, delegates) = match self.around.kinds {
            true => self.resolve_managed(&f.cfg),
            false => (
                HashSet::new(),
                HashSet::new(),
                HashSet::new(),
                HashSet::new(),
            ),
        };
        for (var, lat) in &self.known {
            let mut kind = lat.kind();
            if self.around.kinds
                && kind == Kind::Pointer
                && managed.contains(var)
                && !raw.contains(var)
            {
                kind = if *lat == Lat::Is(Kind::Pointer)
                    && self.facts.enumerators.contains(var)
                    && !alloc_managed.contains(var)
                {
                    kinds::enumerator_kind()
                } else if *lat == Lat::Is(Kind::Pointer) && delegates.contains(var) {
                    kinds::delegate_kind()
                } else {
                    kinds::object_kind()
                };
            }
            found.insert(*var, kind);
        }
        for (var, ty) in small_values {
            found.insert(var, Kind::Value { ty, cells: 1 });
        }
        for (var, kind) in found {
            if kind != Kind::Unknown {
                let info = f.head.vars.entry(var);
                let info = info.or_insert_with(|| VarInfo::new(Width::Cell));
                // ⚠ A type another pass proved for a value of several cells says more than the
                // expression that fills it; the cells the values pass counted say less.
                let proved = !matches!(info.kind, Kind::Unknown | Kind::Aggregate(_));
                if !(proved && self.wide.contains(&var)) {
                    info.kind = kind;
                }
            } else if self.loose.contains(&var)
                || (self.around.kinds && self.lat(var) == Lat::Conflict)
            {
                // Evidence that disagrees with a kind another pass wrote leaves the variable none.
                if let Some(info) = f.head.vars.get_mut(&var) {
                    info.kind = Kind::Unknown;
                }
            }
        }
    }

    /// Separates managed heap references (promoted to `System.Object`, `System.Delegate`, or
    /// `IEnumerator` when no concrete class is known) from raw pointers (which must stay `Kind::Pointer`).
    fn resolve_managed(
        &self,
        cfg: &cfg::Cfg,
    ) -> (HashSet<Var>, HashSet<Var>, HashSet<Var>, HashSet<Var>) {
        let mut managed = self.facts.managed.clone();
        let mut delegates = self.facts.delegates.clone();
        // Variables directly holding a newly allocated managed object/array/string, managed `this`,
        // a concrete managed reference value, or a delegate. Soft `void*` field/global/return
        // boundaries and raw copy/compare propagation do not poison these into `void*`.
        let mut alloc_managed: HashSet<Var> = HashSet::new();
        if self.facts.managed_this && self.typed(Var::Param(0)) {
            managed.insert(Var::Param(0));
            alloc_managed.insert(Var::Param(0));
        }
        for &var in &delegates {
            managed.insert(var);
            alloc_managed.insert(var);
        }
        // True raw pointer sources (`AddrOf`, `ByteOffset`, `raw_ptr_yield`, `cast_mode_*`,
        // `bytes_equal_*`, native pointer params).
        let mut true_raw: HashSet<Var> = self.facts.hard_raw.clone();
        // Soft `Kind::Pointer` boundaries (fields, globals, call returns, function return).
        let mut boundary_raw: HashSet<Var> = HashSet::new();

        for (&var, lat) in &self.known {
            if matches!(lat, Lat::Refs) || matches!(lat, Lat::Is(k) if kinds::named(k)) {
                managed.insert(var);
            }
        }
        let mut copies: Vec<(Var, Var)> = Vec::new();
        let mut seed_expr = |target: Var, value: &Expr| {
            let mut stack = vec![value];
            let mut steps = 0u32;
            while let Some(e) = stack.pop() {
                if steps > MAX_DEPTH {
                    break;
                }
                steps += 1;
                match peeled(e, 8) {
                    Expr::Sugar { e: inner, .. } => stack.push(inner),
                    Expr::Select { then, els, .. } => {
                        stack.push(then);
                        stack.push(els);
                    }
                    Expr::Var(from) if self.typed(*from) => {
                        copies.push((target, *from));
                        if matches!(self.lat(*from), Lat::Is(ref k) if kinds::named(k)) {
                            managed.insert(target);
                            alloc_managed.insert(target);
                        }
                    }
                    Expr::Var(global @ Var::Global { .. }) => match self.lat(*global) {
                        Lat::Is(Kind::Pointer) => {
                            boundary_raw.insert(target);
                        }
                        Lat::Is(ref k) if kinds::named(k) => {
                            managed.insert(target);
                            alloc_managed.insert(target);
                        }
                        _ => {}
                    },
                    Expr::AddrOf { .. } | Expr::ByteOffset { .. } => {
                        true_raw.insert(target);
                    }
                    Expr::NewObject(_) | Expr::NewArray { .. } | Expr::StringConstant { .. } => {
                        managed.insert(target);
                        alloc_managed.insert(target);
                    }
                    Expr::Load { ty, addr, offset } => {
                        match self.field(addr, *offset, ty.bytes(), 0) {
                            Lat::Is(Kind::Pointer) => {
                                boundary_raw.insert(target);
                            }
                            Lat::Is(ref k) if kinds::named(k) => {
                                managed.insert(target);
                                alloc_managed.insert(target);
                            }
                            _ => {}
                        }
                    }
                    call @ Expr::Call {
                        callee, returns, ..
                    } => {
                        if kinds::raw_ptr_yield(callee) {
                            true_raw.insert(target);
                        } else if self.around.delegate_yield(callee, *returns) {
                            managed.insert(target);
                            alloc_managed.insert(target);
                            delegates.insert(target);
                        } else if matches!(self.evidence(call, 0), Lat::Is(ref k) if kinds::named(k))
                        {
                            managed.insert(target);
                            alloc_managed.insert(target);
                        } else if self.around.yields(callee, *returns).0 == Lat::Is(Kind::Pointer) {
                            boundary_raw.insert(target);
                        } else if kinds::managed_yield(callee, *returns) {
                            managed.insert(target);
                        }
                    }
                    _ => {}
                }
            }
        };
        each_def(cfg, &mut |target, value| {
            if self.typed(target) {
                seed_expr(target, value);
            }
        });
        let mut note_boundary_raw = |e: &Expr| {
            let mut stack = vec![e];
            let mut steps = 0u32;
            while let Some(node) = stack.pop() {
                if steps > MAX_DEPTH {
                    break;
                }
                steps += 1;
                match peeled(node, 8) {
                    Expr::Sugar { e: inner, .. } => stack.push(inner),
                    Expr::Select { then, els, .. } => {
                        stack.push(then);
                        stack.push(els);
                    }
                    Expr::Var(var) if self.typed(*var) => {
                        boundary_raw.insert(*var);
                    }
                    _ => {}
                }
            }
        };
        let mut compared: Vec<(Var, Var)> = Vec::new();
        let mut note_eq = |top: &Expr| {
            top.walk(&mut |e| {
                if let Expr::Binary {
                    op: BinOp::Eq | BinOp::Ne,
                    l,
                    r,
                    ..
                } = e
                {
                    if let (Expr::Var(a), Expr::Var(b)) = (peeled(l, 8), peeled(r, 8)) {
                        if self.typed(*a) && self.typed(*b) && a != b {
                            compared.push((*a, *b));
                        }
                    }
                }
            });
        };
        for block in &cfg.blocks {
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Store {
                        kind,
                        addr,
                        offset,
                        value,
                    } if self.field(addr, *offset, kind.bytes(), 0) == Lat::Is(Kind::Pointer) => {
                        note_boundary_raw(value);
                    }
                    Stmt::Assign {
                        target: target @ Var::Global { .. },
                        value,
                    } if self.lat(*target) == Lat::Is(Kind::Pointer) => {
                        note_boundary_raw(value);
                    }
                    _ => {}
                }
                stmt.each_expr(&mut note_eq);
            }
            if let Terminator::Return(Some(e)) = &block.term {
                if self.around.returned == Lat::Is(Kind::Pointer) {
                    note_boundary_raw(e);
                }
            }
            if let Some(e) = block.term.expr() {
                note_eq(e);
            }
        }
        // Propagate `alloc_managed` forward through copies that never hit a raw source or boundary.
        for _ in 0..MAX_ROUNDS {
            let before = alloc_managed.len();
            for &(target, from) in &copies {
                if alloc_managed.contains(&from)
                    && !true_raw.contains(&target)
                    && !boundary_raw.contains(&target)
                {
                    alloc_managed.insert(target);
                }
            }
            if alloc_managed.len() == before {
                break;
            }
        }
        // A field load on a concrete class or an element read on a typed array is not a raw pointer
        // dereference; neither is a field access or soft `void*` boundary on a newly allocated
        // managed object, managed `this`, or concrete object copy unless mixed with a true raw
        // pointer source.
        let untyped_ptr = |var: &&Var| !matches!(self.lat(**var), Lat::Is(k) if kinds::named(&k));
        let mut raw: HashSet<Var> = true_raw.iter().filter(untyped_ptr).copied().collect();
        raw.extend(
            boundary_raw
                .iter()
                .filter(|var| untyped_ptr(var) && !alloc_managed.contains(*var))
                .copied(),
        );
        raw.extend(
            self.facts
                .raw_base
                .iter()
                .filter(|var| untyped_ptr(var) && !alloc_managed.contains(*var))
                .copied(),
        );
        raw.extend(
            self.facts
                .array_indexed
                .iter()
                .filter(|var| untyped_ptr(var) && !alloc_managed.contains(*var))
                .copied(),
        );
        for _ in 0..MAX_ROUNDS {
            let before = (managed.len(), raw.len(), delegates.len());
            for &(target, from) in &copies {
                if raw.contains(&from) && !alloc_managed.contains(&target) && untyped_ptr(&&target)
                {
                    raw.insert(target);
                }
                if raw.contains(&target) && !alloc_managed.contains(&from) && untyped_ptr(&&from) {
                    raw.insert(from);
                }
                if managed.contains(&from) {
                    managed.insert(target);
                }
                if managed.contains(&target)
                    && matches!(self.lat(from), Lat::Is(Kind::Pointer) | Lat::Refs)
                {
                    managed.insert(from);
                }
                if delegates.contains(&from) && self.lat(target) == Lat::Is(Kind::Pointer) {
                    delegates.insert(target);
                }
                if delegates.contains(&target) && self.lat(from) == Lat::Is(Kind::Pointer) {
                    delegates.insert(from);
                }
            }
            for &(a, b) in &compared {
                if raw.contains(&a) && !alloc_managed.contains(&b) && untyped_ptr(&&b) {
                    raw.insert(b);
                }
                if raw.contains(&b) && !alloc_managed.contains(&a) && untyped_ptr(&&a) {
                    raw.insert(a);
                }
            }
            if (managed.len(), raw.len(), delegates.len()) == before {
                break;
            }
        }
        (managed, raw, alloc_managed, delegates)
    }

    /// What a value of several cells is, by the expression that makes it.
    fn wide_kind(&self, e: &Expr) -> Kind {
        match e {
            Expr::Vector3(_) => Kind::Vector,
            Expr::GuidEmpty => Kind::Handle,
            Expr::ZeroSlots(cells) => Kind::Aggregate(*cells),
            // ⚠ An item may itself be a value of several cells, and then the count of items is not the count of cells.
            Expr::Cells(items) if items.iter().all(|item| one_cell(item, &self.wide)) => {
                Kind::Aggregate(items.len() as u32)
            }
            Expr::LoadBytes { bytes, .. } | Expr::ExtractBytes { bytes, .. } => {
                Kind::Aggregate(bytes.div_ceil(8))
            }
            Expr::Call {
                callee,
                returns: Some(cells),
                ..
            } if *cells > 1 => {
                let named = match callee {
                    Callee::Native { hash, .. } if *cells == 2 => self
                        .around
                        .names
                        .native_signature(*hash)
                        .and_then(|sig| sig.result.as_ref())
                        .map_or(Kind::Unknown, kinds::native_wide),
                    Callee::Intrinsic { name, .. }
                        if *cells == 2 && name.starts_with("packed_vector_") =>
                    {
                        Kind::Vector
                    }
                    Callee::Local { .. } | Callee::Import { .. } if self.around.kinds => self
                        .around
                        .signature(callee)
                        .filter(|sig| sig.returns == *cells)
                        .map_or(Kind::Unknown, |sig| kinds::wide_named(&sig.result, *cells)),
                    Callee::Virtual { ty, slot, .. } if self.around.kinds => TypeKey::of_name(ty)
                        .and_then(|ty| self.around.project.slot_result(ty, *slot))
                        .map_or(Kind::Unknown, |kind| kinds::wide_named(kind, *cells)),
                    _ => Kind::Unknown,
                };
                match named {
                    Kind::Unknown => Kind::Aggregate(*cells),
                    named => named,
                }
            }
            _ => Kind::Unknown,
        }
    }
}

/// Whether `ty` names a non-enum script value struct that fits in one cell (1..=8 bytes).
fn small_value_struct(project: &Project, ty: &str) -> bool {
    let Some(key) = TypeKey::of_name(ty).filter(|key| key.builtin().is_none()) else {
        return false;
    };
    let Some(facts) = project.types.get(&key) else {
        return false;
    };
    facts.is_value()
        && facts.flags & STRUCT != 0
        && facts.constants.is_empty()
        && facts.base != Some(ENUM)
        && (1..=8).contains(&facts.byte_size)
}

/// The value type each variable is an instance of, by what names its type: an instruction that stores, makes or unboxes the whole value, a `box<T>` of the whole variable, a call of a method of a value type `T` handed the variable's address as its receiver, or a builtin's constructor so handed it, with the cells an instruction names; none where two types are named.
fn values(cfg: &cfg::Cfg, head: &Head, project: &Project) -> Vec<(Var, String, Option<u32>)> {
    let program = head.program;
    let mut named: HashMap<Var, Option<String>> = HashMap::new();
    let mut name = |var: Var, ty: String| {
        let held = named.entry(var).or_insert_with(|| Some(ty.clone()));
        if held.as_deref() != Some(ty.as_str()) {
            *held = None;
        }
    };
    // The type an instruction names for a whole value of the variable, with the cells it names.
    // ⚠ Not a builtin's: its constructor's path is the name a list gives, which its key is not.
    let mut stated: HashMap<Var, u32> = HashMap::new();
    for (var, held) in head
        .value_types
        .iter()
        .filter(|(var, _)| !matches!(var, Var::Global { .. }))
    {
        match held {
            Some((ty, cells)) if ty.builtin().is_none() => {
                name(*var, ty.to_string());
                stated.insert(*var, *cells);
            }
            Some(_) => {}
            // Two types named: no type.
            None => {
                name(*var, String::new());
                name(*var, "-".to_owned());
            }
        }
    }
    let member_of = |callee: &Callee| {
        let key = signatures::key_of(program, callee)?;
        let member = project
            .members
            .get(&key)
            .filter(|member| !member.is_static)?;
        let facts = project.types.get(&member.owner)?;
        facts.is_value().then(|| member.owner.to_string())
    };
    for block in &cfg.blocks {
        let mut note = |top: &Expr| {
            top.walk(&mut |e| {
                let Expr::Call { callee, args, .. } = e else {
                    return;
                };
                match (callee, args.as_slice()) {
                    (Callee::Intrinsic { name: boxed, .. }, [Expr::Var(var)])
                        if !matches!(var, Var::Global { .. }) =>
                    {
                        let ty = boxed
                            .strip_prefix("box<")
                            .and_then(|ty| ty.strip_suffix('>'));
                        if let Some(ty) = ty {
                            name(*var, ty.to_owned());
                        }
                    }
                    // A builtin value made in place: its constructor is handed its address.
                    (Callee::Builtin { path, .. }, [Expr::AddrOf { var, cell: 0 }, ..])
                        if !matches!(var, Var::Global { .. }) =>
                    {
                        if let Some(ty) = path.strip_suffix(".Ctor") {
                            name(*var, ty.to_owned());
                        }
                    }
                    (_, [Expr::AddrOf { var, cell: 0 }, ..])
                        if !matches!(var, Var::Global { .. }) =>
                    {
                        if let Some(ty) = member_of(callee) {
                            name(*var, ty);
                        }
                    }
                    _ => {}
                }
            });
        };
        for stmt in &block.stmts {
            stmt.each_expr(&mut note);
        }
        if let Some(e) = block.term.expr() {
            note(e);
        }
    }
    let mut values: Vec<(Var, String, Option<u32>)> = (named.into_iter())
        .filter_map(|(var, ty)| Some((var, ty?, stated.get(&var).copied())))
        .collect();
    values.sort();
    values
}

/// The values of two cells that only natives make, compare and take: each is assigned only what a native yields in two cells, no value or another such variable, and is read only whole, as an argument or as one side of a comparison of its sixteen bytes.
// ⚠ A value read a cell at a time is two things, or a struct whose fields are read: no handle.
fn handles(cfg: &cfg::Cfg, wide: &HashSet<Var>) -> HashSet<Var> {
    let mut made: HashMap<Var, bool> = HashMap::new();
    let mut copies: Vec<(Var, Var)> = Vec::new();
    let mut whole: HashMap<Var, (u32, u32)> = HashMap::new();
    let note = |top: &Expr, whole: &mut HashMap<Var, (u32, u32)>| {
        top.walk(&mut |e| match e {
            Expr::Var(var) | Expr::AddrOf { var, .. } => whole.entry(*var).or_default().0 += 1,
            Expr::Call { callee, args, .. } => {
                let compared =
                    matches!(callee, Callee::Intrinsic { name, .. } if name == "bytes_equal_16");
                for arg in args {
                    let taken = match (arg, callee, compared) {
                        (Expr::Var(var), Callee::Native { .. }, _) => Some(var),
                        (Expr::AddrOf { var, cell: 0 }, _, true) => Some(var),
                        _ => None,
                    };
                    if let Some(var) = taken {
                        whole.entry(*var).or_default().1 += 1;
                    }
                }
            }
            _ => {}
        });
    };
    for block in &cfg.blocks {
        for stmt in &block.stmts {
            if let Stmt::Assign { target, value } = stmt {
                if wide.contains(target) {
                    let native = matches!(
                        value,
                        Expr::Call {
                            callee: Callee::Native { .. },
                            returns: Some(2),
                            ..
                        }
                    );
                    let held = match value {
                        Expr::Var(from) if wide.contains(from) => {
                            copies.push((*target, *from));
                            whole.entry(*from).or_default().1 += 1;
                            true
                        }
                        _ => native || matches!(value, Expr::GuidEmpty),
                    };
                    *made.entry(*target).or_insert(true) &= held;
                }
            }
            stmt.each_expr(&mut |top| note(top, &mut whole));
            for target in stmt.targets() {
                made.entry(*target).or_insert(true);
            }
            if !matches!(stmt, Stmt::Assign { target, .. } if wide.contains(target)) {
                for target in stmt.targets() {
                    made.insert(*target, false);
                }
            }
        }
        if let Some(e) = block.term.expr() {
            note(e, &mut whole);
        }
    }
    let mut handles: HashSet<Var> = (made.into_iter())
        .filter(|(var, made)| {
            let (stands, taken) = whole.get(var).copied().unwrap_or_default();
            let own = matches!(var, Var::Local(_) | Var::Value { .. } | Var::Stack { .. });
            *made && own && stands == taken
        })
        .map(|(var, _)| var)
        .collect();
    // A copy holds a handle only where what it copies does.
    loop {
        let before = handles.len();
        for (to, from) in &copies {
            if !(handles.contains(to) && handles.contains(from)) {
                handles.remove(to);
                handles.remove(from);
            }
        }
        if handles.len() == before {
            return handles;
        }
    }
}

#[cfg(test)]
mod tests;
