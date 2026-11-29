//! An oracle for the passes: a function's blocks are run on made-up inputs before and after a
//! pass, and what the two runs did is compared.
//!
//! A run records every call with the cells it is given, every write through a pointer and what
//! is returned. A call yields made-up cells, changes all memory a pointer reaches and every frame
//! cell from one whose address was handed out on, which is the most a pass may assume of it.
//! ⚠ A load is no event: two loads may change places, and one nothing reads may go.
//!
//! Two things the runtime does are no call. A delegate the function makes and binds (a builtin
//! object handed, fresh, with a target and a function reference to a builtin of its own type) is
//! an object that holds the two, and an array the function makes is an object whose elements
//! `array_set_*` writes one at a time, `array_get_*` reads, `array_element_address` points into
//! and `array_length` is the length it was made with. While no event has shown such an object it
//! is the function's own, like a frame cell: binding it or writing an element is no event and
//! changes no other memory, and what is observable of it is what it holds when an event first
//! shows it (a call or a store handed it, it was returned, or a callee could see it in the frame),
//! as one event before that one. From then on a write of an element of the array is a call again.
//! ⚠ An element is held at its index and the byte in it, never at the address the runtime would
//! give it: a read of the array's own memory at an offset sees none of its elements.
//!
//! A source construct is run as the statements `desugar` gives for it, and a reading of an
//! expression as the expression read. ⚠ So of what the passes make, the check does not see:
//! - which construct statements were made into, nor the role a part was given: it runs the
//!   parts in their order and nesting, and only the printer reads the roles;
//! - the handlers of a `try` and what a `throw` raises: no fault is raised, the handlers are
//!   dropped and a `throw` is its statement and an end;
//! - what a `Hidden` hides: its statements run, and the readable form writes none of them;
//! - an `await` or a `yield` as the source means it: the state machine's dispatch is put back
//!   and run as the jumps it is;
//! - a reading of an expression: a method on its receiver, a field or a property by name, an
//!   operator, a lambda, `??`, `?.`, a concatenation, a conversion, `typeof`, `out`, `ref`, a tuple;
//! - a kind, a name, a parameter's place in a signature or the class a function is put under,
//!   where it changes no operator's width and no count of cells;
//! - a function with exception regions, one a front end left incomplete, and one that holds
//!   what the oracle does not run;
//! - a block no input enters, and what follows the place a run was cut at;
//! - the text the printer writes, which `reparse.rs` holds against the tree.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use super::cfg::{self, BlockId, Terminator};
use super::ir::{
    BinOp, Callee, Expr, FunctionKey, Kind, Returns, Scalar, Stmt, TypeKey, UnOp, Var, VarInfo,
    Width,
};
use super::listing::Listing;
use super::passes;
use super::project::reach::UNBOUNDED;
use super::project::signatures::native_key;
use super::project::{Param, Signature};
use super::tree;
use super::{Context, Level, Names, Options, Pass, Project, Stats};

#[path = "exec_corpus_tests.rs"]
mod corpus;
#[path = "exec_inputs_tests.rs"]
mod inputs;
#[path = "exec_proofs_tests.rs"]
mod proofs;

use inputs::{Input, Origin, Side, Turn, Turned};

const LOCALS: u64 = 0xA1 << 56;
const PARAMS: u64 = 0xA2 << 56;
const TEMPS: u64 = 0xA3 << 56;
const GLOBALS: u64 = 0xA4 << 56;
const STATICS: u64 = 0xA5 << 56;
const HEAP: u64 = 0xA6 << 56;
/// The bits of a temporary's address that say which of its cells, and which byte of it.
const TEMP_CELLS: u64 = 0xF_FFFF;
/// The addresses a run that holds the project's reach to the code hands its parameter cells: the cell in bits 40 to 55, and each at [`MIDDLE`] of its own space.
const POINTED: u64 = 0xA7 << 56;
/// Where a parameter cell's own address stands in its space: bytes before it are reached as much as bytes after.
const MIDDLE: u64 = 1 << 39;
/// The base types a check of what an object may stand for follows before it cannot say.
const BASES: usize = 64;
/// The addresses of the elements of the arrays a run made: the array's number in bits 40 to 55, the index in bits 16 to 39 and the byte of the element below.
const ELEMENTS: u64 = 0xA8 << 56;
/// The bits of an element's address under the array's number.
const ELEMENT_BITS: u64 = (1 << 40) - 1;
/// The most arrays a run gives elements of their own; one made past them is held as any object.
const ARRAYS: usize = 1 << 16;
/// The flag of a type id that says the runtime defines the type.
const BUILTIN_TYPE: u32 = 0x8000_0000;

/// The kinds of project-wide proof a function's own code is held to, as the first word of the failure of each.
pub(crate) const PROOFS: [&str; 9] = [
    "signature",
    "native truth",
    "slot result",
    "reach",
    "bool field",
    "typed field",
    "typed parameter",
    "typed result",
    "member",
];

/// What a run makes up otherwise than its input says, to hold a proof of the project to the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proving {
    /// The cells the input makes up, and no others.
    Nothing,
    /// The result of a native the project proves only ever tested for zero is 2 wherever its low byte is not zero.
    Truths,
    /// Each parameter cell the project gives a bounded reach, and a method's receiver, holds an address of its own.
    Addresses,
}

/// The address a run that holds the reach to the code hands parameter cell `cell`.
fn pointer_of(cell: u32) -> u64 {
    POINTED | (u64::from(cell & 0xFFFF) << 40) | MIDDLE
}

/// The parameter cell an address of [`pointer_of`] is moved from, and by how many bytes, where it is one.
fn pointed(addr: u64) -> Option<(u32, i64)> {
    if addr >> 56 != POINTED >> 56 {
        return None;
    }
    let cell = ((addr >> 40) & 0xFFFF) as u32;
    let at = (addr & ((1 << 40) - 1)) as i64 - MIDDLE as i64;
    Some((cell, at))
}

/// What a run may take: statements and jumps, events, the seeds past the first [`SEEDS`] that are tried for blocks none has entered, and the inputs then tried that are chosen to turn a test towards such a block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub steps: usize,
    pub events: usize,
    pub more: u64,
    pub turns: u64,
}

impl Limits {
    /// What a test written by hand runs at.
    pub(crate) const DEFAULT: Limits = Limits {
        steps: 3000,
        events: 200,
        more: 0,
        turns: 0,
    };
    /// What the suite over a folder runs at: a function there may hold more statements than a test written by hand is given.
    pub(crate) const CORPUS: Limits = Limits {
        steps: 20_000,
        events: 2000,
        more: 60,
        turns: 200,
    };
}

/// The seeds in a row that enter no new block before no more are tried.
const STALE: u64 = 8;

/// The most cells one value is made of, and the most a frame holds.
// ⚠ A count is what the input states: past these a run is recorded as not made, never sized.
const CELLS: u32 = 4096;
const FRAME_CELLS: u32 = 1 << 16;

fn mix(x: u64) -> u64 {
    let x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn mix2(a: u64, b: u64) -> u64 {
    mix(mix(a) ^ b)
}

fn text_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Whether an address is one of the function's own cells: a local's, a parameter's or a temporary's.
fn framed(addr: u64) -> bool {
    matches!(addr >> 56, 0xA1..=0xA3)
}

/// A cell as something that works on its value alone sees it: an object by its type and not by which it is.
fn typed(cell: u64) -> u64 {
    match cell >> 56 {
        0xA6 => cell & !0xFFFF_0000,
        _ => cell,
    }
}

/// A cell that is no address this oracle hands out.
fn plain(value: u64) -> u64 {
    match value >> 56 {
        0xA0..=0xAF => value & 0x00FF_FFFF_FFFF_FFFF,
        _ => value,
    }
}

/// A made-up cell: often zero or one, so that a test of it goes both ways over a few seeds.
fn made(h: u64) -> u64 {
    let v = mix(h);
    plain(match h % 16 {
        0..=3 => 0,
        4..=6 => 1,
        7 => 2 + v % 14,
        8 => u64::MAX,
        9 => 0xFFFF_FFFF,
        10 => v & 0xFFFF_FFFF,
        11 => v as i32 as i64 as u64,
        _ => v,
    })
}

/// What a run did that anything outside the function can see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// A call, the cells passed, and a digest of the frame cells the callee can read.
    Call {
        callee: u64,
        args: Vec<u64>,
        seen: u64,
    },
    Store {
        addr: u64,
        bytes: u32,
        value: u64,
    },
    Return(Vec<u64>),
    Unreachable,
    /// A delegate the function made, as the event after this one first shows it: the object, the target it was bound to and the function.
    Bound {
        object: u64,
        target: u64,
        function: u64,
    },
    /// An array the function made, as the event after this one first shows it: the array, and each cell of its elements written, by where it is under the array.
    Filled {
        array: u64,
        elements: Vec<(u64, u64)>,
    },
}

/// An object the function made whose contents no event has shown.
enum Held {
    /// A delegate bound to a target and a function.
    Delegate { target: u64, function: u64 },
    /// An array, by its number among the arrays the run made.
    Array(u32),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Run {
    pub events: Vec<Event>,
    /// The run was stopped before the function left.
    pub cut: bool,
    /// What the oracle could not run, where it met such a thing.
    pub unsupported: Option<String>,
    /// The blocks the run entered, by `BlockId`.
    pub reached: Vec<bool>,
    /// The first cell handed to a parameter the project proves an `int` widened by its sign that is none: the function, the cell of its parameters and what was handed.
    pub unwidened: Option<(FunctionKey, u32, u64)>,
    /// The cells handed back by script functions whose result the project gives no kind.
    // Such a function may return constants alone, whose range no table keeps: a function that
    // hands its result on is then proved of a kind the made-up cell need not be.
    pub unstated: HashSet<u64>,
    /// The cells that would have turned a test of the run towards a block it was asked to note.
    pub turns: Vec<Turn>,
    /// The first proof of the project the run found the code to deny: its kind, of [`PROOFS`], and what was seen.
    pub proof: Option<(&'static str, String)>,
}

enum Val {
    One(u64),
    Many(Vec<u64>),
}

impl Val {
    fn one(&self) -> u64 {
        match self {
            Val::One(cell) => *cell,
            Val::Many(cells) => cells.first().copied().unwrap_or(0),
        }
    }

    fn push_to(self, out: &mut Vec<u64>) {
        match self {
            Val::One(cell) => out.push(cell),
            Val::Many(cells) => out.extend(cells),
        }
    }
}

/// What an intrinsic does, read off the runtime the listings come with.
enum Does {
    /// Works on its operands alone.
    Works,
    Reads,
    Allocates,
    Calls,
}

fn does(name: &str) -> Does {
    let base = name.split('<').next().unwrap_or(name);
    let converts = base.split_once("_to_").is_some_and(|(from, to)| {
        Scalar::from_name(from).is_some() && Scalar::from_name(to).is_some()
    });
    const WORKS: [&str; 8] = [
        "abs_",
        "min_",
        "max_",
        "clamp_",
        "sign_",
        "lerp_",
        "round_half_up_",
        "packed_vector_",
    ];
    const FLOATS: [&str; 11] = [
        "sqrtf", "sinf", "cosf", "tanf", "asinf", "acosf", "atanf", "atan2f", "powf", "floorf",
        "ceilf",
    ];
    if converts || WORKS.iter().any(|p| base.starts_with(p)) || FLOATS.contains(&base) {
        Does::Works
    } else if base.starts_with("array_get_")
        || base.starts_with("bytes_equal_")
        || matches!(base, "array_length" | "array_element_address" | "try_cast")
    {
        Does::Reads
    } else if matches!(base, "box" | "box_at" | "stack_alloc_zeroed") {
        Does::Allocates
    } else {
        Does::Calls
    }
}

/// The type the runtime reads cell `index` of an intrinsic's arguments as, where it reads less than the cell.
fn read_as(name: &str, index: usize) -> Option<Scalar> {
    const FLOATS: [&str; 11] = [
        "sqrtf", "sinf", "cosf", "tanf", "asinf", "acosf", "atanf", "atan2f", "powf", "floorf",
        "ceilf",
    ];
    const STEMS: [&str; 7] = [
        "abs",
        "min",
        "max",
        "clamp",
        "lerp",
        "sign",
        "round_half_up",
    ];
    let base = name.split('<').next().unwrap_or(name);
    if let Some((from, to)) = base.split_once("_to_") {
        if let (Some(from), Some(_)) = (Scalar::from_name(from), Scalar::from_name(to)) {
            return (index == 0).then_some(from);
        }
    }
    if FLOATS.contains(&base) {
        return Some(Scalar::F32);
    }
    if let Some((stem, ty)) = base.rsplit_once('_') {
        if let (true, Some(ty)) = (STEMS.contains(&stem), Scalar::from_name(ty)) {
            return Some(ty);
        }
    }
    match (base, index) {
        (array, 1) if array.starts_with("array_") => Some(Scalar::I32),
        ("packed_vector_from_xyz", 0..=2)
        | ("packed_vector_splat", 0)
        | ("packed_vector_scale", 2) => Some(Scalar::F32),
        _ => None,
    }
}

/// The type the runtime computes an intrinsic's one cell at, where it is narrower than the cell.
fn yields_as(name: &str) -> Option<Scalar> {
    const FLOATS: [&str; 11] = [
        "sqrtf", "sinf", "cosf", "tanf", "asinf", "acosf", "atanf", "atan2f", "powf", "floorf",
        "ceilf",
    ];
    const STEMS: [&str; 7] = [
        "abs",
        "min",
        "max",
        "clamp",
        "lerp",
        "sign",
        "round_half_up",
    ];
    let base = name.split('<').next().unwrap_or(name);
    if let Some((from, to)) = base.split_once("_to_") {
        if let (Some(_), Some(to)) = (Scalar::from_name(from), Scalar::from_name(to)) {
            return Some(to);
        }
    }
    if FLOATS.contains(&base) || base.starts_with("packed_vector_dot") {
        return Some(Scalar::F32);
    }
    if let Some((stem, ty)) = base.rsplit_once('_') {
        if let (true, Some(ty)) = (STEMS.contains(&stem), Scalar::from_name(ty)) {
            return Some(if stem == "sign" { Scalar::I32 } else { ty });
        }
    }
    if base == "array_length" {
        return Some(Scalar::I32);
    }
    base.strip_prefix("array_get_").and_then(Scalar::from_name)
}

fn callee_id(callee: &Callee) -> u64 {
    match callee {
        Callee::Local { at, .. } => mix2(1, u64::from(*at)),
        Callee::Import { program, at, .. } => mix2(mix2(2, u64::from(*program)), u64::from(*at)),
        Callee::Native { hash, .. } => mix2(3, *hash),
        Callee::Builtin { ty, method, .. } => mix2(mix2(4, u64::from(*ty)), u64::from(*method)),
        Callee::Virtual { ty, slot, .. } => mix2(mix2(5, text_hash(ty)), u64::from(*slot)),
        Callee::Intrinsic { name, ty, .. } => {
            let ty = ty.as_ref().map_or(0, |ty| text_hash(&ty.name));
            mix2(mix2(6, text_hash(name)), ty)
        }
    }
}

fn var_addr(var: Var) -> u64 {
    match var {
        Var::Local(n) => LOCALS + 8 * u64::from(n),
        Var::Param(n) => PARAMS + 8 * u64::from(n),
        Var::Value { at, index } => TEMPS | (u64::from(at) << 28) | (u64::from(index & 0x7F) << 20),
        Var::Stack { at, index } => {
            TEMPS | (1 << 55) | (u64::from(at) << 28) | (u64::from(index & 0x7F) << 20)
        }
        Var::Global {
            program,
            offset,
            statics,
        } => {
            let space = if statics { STATICS } else { GLOBALS };
            space | (u64::from(program) << 24) | u64::from(offset)
        }
    }
}

struct Machine<'f> {
    f: &'f cfg::Function,
    /// What states the cells a script function returns where a call of it does not.
    project: &'f Project,
    seed: u64,
    /// The cells written, by address; one never written reads as its default.
    cells: HashMap<u64, u64>,
    /// The cells each temporary of several cells was last given, by its address.
    widths: HashMap<u64, usize>,
    /// The calls made, which is also how often memory changed under the function.
    calls: u64,
    allocs: HashMap<u64, u64>,
    /// The objects an event has shown, numbered as they were first shown.
    // ⚠ Two allocations may change places, so an object is known by where it first went, not by when it was made.
    shown: HashMap<u64, u64>,
    /// The temporaries an event has shown, numbered as they were first shown.
    // ⚠ Two forms of one function name their temporaries apart (a listing numbers values the
    // lifter leaves unnamed), so a temporary's address is known by where it first went.
    temps: HashMap<u64, u64>,
    /// The locals whose address was handed out, the lowest such parameter, and the lowest cell of each temporary.
    out_locals: BTreeSet<u64>,
    /// The locals proved one cell wide on the form read: an address handed out stops before the next of them.
    // ⚠ The same set for the run before and the run after, as `passes::values::widths` declares it
    // on the form a front end made; empty, a handed-out local reaches every local after it.
    singles: &'f BTreeSet<u32>,
    low_param: Option<u64>,
    low_temps: BTreeMap<u64, u64>,
    run: Run,
    steps: usize,
    limits: Limits,
    /// The draws that are given a chosen cell in place of the one made up.
    forced: &'f HashMap<u64, u64>,
    /// The blocks a test is noted for, by `BlockId`: empty where the run notes none.
    wanted: &'f [bool],
    /// The draw the value last evaluated is, where it is one, and what was added to it.
    // ⚠ Kept only while the run notes tests: with none wanted it is whatever was last set.
    from: Cell<Option<Origin>>,
    /// The draw each frame cell holds, by the cell's address.
    origins: HashMap<u64, Origin>,
    /// The cells that would turn the test being evaluated, until the way it went is known.
    tests: Vec<(u64, u64, Turned)>,
    noting: bool,
    /// How often each block's test was noted in this run.
    noted: Vec<u8>,
    /// What the run makes up otherwise than the input says.
    proving: Proving,
    /// The type of each object the function made, by the object's address.
    objects: HashMap<u64, TypeKey>,
    /// The parameter cells that hold an address of their own, with the bytes the project says each reaches; `None` for the receiver, given one only to know what its fields are.
    pointers: BTreeMap<u32, Option<u32>>,
    /// The type of the receiver, where it holds an address of its own.
    receiver: Option<TypeKey>,
    /// The objects the function made of a type the runtime defines, by address, with the index of the type.
    builtins: HashMap<u64, u32>,
    /// The cells a function reference evaluated to.
    refs: HashSet<u64>,
    /// The objects the function made whose contents no event has shown, by address.
    held: HashMap<u64, Held>,
    /// The objects shown since the last event whose contents are still to be shown, by address.
    unveiling: Vec<u64>,
    /// The arrays the function made, by their number, and the number of each by its address.
    arrays: Vec<u64>,
    array_slots: HashMap<u64, u32>,
    /// The length each array was made with, by its number.
    lengths: Vec<u64>,
    /// The cells of elements written while no event had shown the array, by the array's number.
    written: HashMap<u32, BTreeSet<u64>>,
}

impl<'f> Machine<'f> {
    fn unsupported(&mut self, what: &str) {
        if self.run.unsupported.is_none() {
            self.run.unsupported = Some(what.to_owned());
        }
    }

    /// Notes that the code denies a proof of the project, where the run has noted none yet.
    fn disproved(&mut self, what: &'static str, why: String) {
        if self.run.proof.is_none() {
            self.run.proof = Some((what, why));
        }
    }

    /// Holds an access of `bytes` bytes at `addr` to the reach the project gives the parameter cell the address is moved from, where it is one.
    fn touched(&mut self, addr: u64, bytes: u32) {
        let Some((cell, at)) = pointed(addr) else {
            return;
        };
        let Some(Some(reach)) = self.pointers.get(&cell).copied() else {
            return;
        };
        let end = at + i64::from(bytes);
        if at < 0 || end > i64::from(reach) {
            let why = format!(
                "bytes {at} to {end} from the address in parameter cell {cell} are touched, where the project says {reach} are reached"
            );
            self.disproved("reach", why);
        }
    }

    /// Notes that `value` went `how`, where it is an address the project says reaches a bound: no such address leaves the function's reading.
    fn kept(&mut self, value: u64, how: &str) {
        let Some((cell, _)) = pointed(value) else {
            return;
        };
        if let Some(Some(reach)) = self.pointers.get(&cell).copied() {
            let why = format!(
                "the address in parameter cell {cell}, which the project says reaches {reach} bytes, is {how}"
            );
            self.disproved("reach", why);
        }
    }

    /// Holds the address an argument hands a script function on to what the project says that function reaches through the cell it lands in.
    fn handed_on(&mut self, value: u64, to: FunctionKey, cell: u32) {
        let Some((own, at)) = pointed(value) else {
            return;
        };
        let Some(Some(reach)) = self.pointers.get(&own).copied() else {
            return;
        };
        let theirs = self
            .project
            .reach(to, cell)
            .filter(|bytes| *bytes != UNBOUNDED);
        let within =
            theirs.is_some_and(|bytes| at >= 0 && at + i64::from(bytes) <= i64::from(reach));
        if !within {
            let why = format!(
                "the address in parameter cell {own}, which the project says reaches {reach} bytes, is handed {at} bytes on to cell {cell} of func_{:06X} of program {:08X}, which reaches {theirs:?}",
                to.at(),
                to.program()
            );
            self.disproved("reach", why);
        }
    }

    /// The type of the object `value` refers to, where the function made it.
    fn object_type(&self, value: u64) -> Option<TypeKey> {
        let whole = value >> 56 == HEAP >> 56 && value & 0xFFFF == 0;
        whole.then(|| self.objects.get(&value).copied()).flatten()
    }

    /// The type of the object `addr` is in and the byte of it, where the run knows the type: an object the function made, or the receiver given an address of its own.
    fn object_at(&self, addr: u64) -> Option<(TypeKey, u32)> {
        if let Some((cell, at)) = pointed(addr) {
            let ty = self.receiver.filter(|_| cell == 0)?;
            return Some((ty, u32::try_from(at).ok()?));
        }
        if addr >> 56 != HEAP >> 56 {
            return None;
        }
        let ty = self.objects.get(&(addr & !0xFFFF))?;
        Some((*ty, (addr & 0xFFFF) as u32))
    }

    /// Whether an object of type `made` may stand where `want` is declared: it is `want`, derives from it or implements it; `true` where the project cannot say.
    // ⚠ An interface is followed two deep, and a generic type or one the project holds no facts
    // of is never held against anything.
    fn fits(&self, made: TypeKey, want: TypeKey) -> bool {
        let types = &self.project.types;
        if types.get(&want).is_none_or(|facts| facts.generic.is_some()) {
            return true;
        }
        let mut ty = made;
        for _ in 0..BASES {
            if ty == want {
                return true;
            }
            let Some(facts) = types.get(&ty) else {
                return true;
            };
            let implements = facts.interfaces.iter().any(|iface| {
                *iface == want
                    || types.get(iface).is_none_or(|above| {
                        above.interfaces.contains(&want) || above.base == Some(want)
                    })
            });
            if facts.generic.is_some() || implements {
                return true;
            }
            match facts.base {
                Some(base) => ty = base,
                None => return false,
            }
        }
        true
    }

    /// Holds a write of the low `bytes` bytes of `value` at `addr` to the fields the project declares there: a `bool` holds 0 or 1, a reference an object of its type.
    // ⚠ Only where the run knows the object's type. A `bool` is not held where what is stored is
    // a variable or a load (`excused`): those hold bits the run made up, which the kinds the
    // project proves of them say nothing of here.
    fn fields_written(&mut self, addr: u64, value: u64, bytes: u32, excused: bool) {
        let Some((ty, at)) = self.object_at(addr) else {
            return;
        };
        let project = self.project;
        let bytes = bytes.min(8);
        for i in 0..bytes {
            let Some(offset) = at.checked_add(i) else {
                break;
            };
            let Some(field) = project.field(ty, offset) else {
                continue;
            };
            match &field.kind {
                // ⚠ A `bool` of more than one byte is held through the bytes this write covers:
                // the rest are another write's to say.
                Kind::Bool if (1..=8).contains(&field.bytes) && !excused => {
                    let covered = field.bytes.min(bytes - i);
                    let bits = (value >> (8 * i)) & (u64::MAX >> (64 - 8 * covered));
                    if bits > 1 {
                        let why =
                            format!("{bits:#X} is written to the bool at byte {offset:#X} of {ty}");
                        self.disproved("bool field", why);
                    }
                }
                Kind::Object(name) if i == 0 && bytes == 8 => {
                    let want = TypeKey::of_name(name);
                    if let (Some(made), Some(want)) = (self.object_type(value), want) {
                        if !self.fits(made, want) {
                            let why = format!(
                                "an object of {made} is written to the field at byte {offset:#X} of {ty}, which the project says holds a {want}"
                            );
                            self.disproved("typed field", why);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Holds the objects a call hands a script function to the types the project says its parameters are.
    fn typed_arguments(&mut self, signature: &Signature, cells: &[u64], to: &str) {
        self.typed_cells(&signature.params, cells, to);
    }

    /// Holds the objects a call hands to the types `params` says the cells they land in are.
    fn typed_cells(&mut self, params: &[Param], cells: &[u64], to: &str) {
        let mut at = 0usize;
        for param in params {
            if let (Kind::Object(name), Some(cell)) = (&param.kind, cells.get(at)) {
                let want = TypeKey::of_name(name);
                if let (Some(made), Some(want)) = (self.object_type(*cell), want) {
                    if !self.fits(made, want) {
                        let why = format!(
                            "an object of {made} is handed to cell {at} of {to}, which the project says takes a {want}"
                        );
                        self.disproved("typed parameter", why);
                    }
                }
            }
            at = at.saturating_add(param.cells as usize);
        }
    }

    /// Holds the receiver a call hands a function the project says is a member of a type to that type, where the receiver is an object the function made.
    fn received_by(&mut self, to: FunctionKey, cells: &[u64]) {
        let project = self.project;
        let Some(member) = project.members.get(&to).filter(|member| !member.is_static) else {
            return;
        };
        let Some(made) = cells.first().and_then(|cell| self.object_type(*cell)) else {
            return;
        };
        if !self.fits(made, member.owner) {
            let why = format!(
                "an object of {made} is handed as the receiver of func_{:06X} of program {:08X}, which the project says is a member of {}",
                to.at(),
                to.program(),
                member.owner
            );
            self.disproved("member", why);
        }
    }

    /// Holds the one cell the function returns to the type the project says it returns, where that is an object's.
    fn returned_object(&mut self, cell: u64) {
        let own = FunctionKey::new(self.f.head.program, self.f.head.at);
        let project = self.project;
        let Some(Kind::Object(name)) = project.signatures.get(&own).map(|held| &held.result) else {
            return;
        };
        if let (Some(made), Some(want)) = (self.object_type(cell), TypeKey::of_name(name)) {
            if !self.fits(made, want) {
                let why =
                    format!("an object of {made} is returned, where the project says a {want} is");
                self.disproved("typed result", why);
            }
        }
    }

    /// The cell made up for draw `h`: the one chosen for it, where one is.
    // ⚠ A chosen cell is as much an input as a made-up one: every form is run on the same.
    fn draw(&self, h: u64) -> u64 {
        self.from.set(Some((h, 0)));
        match self.forced.get(&h) {
            Some(cell) => *cell,
            None => made(h),
        }
    }

    /// Whether the run notes the cells that would turn its tests.
    fn tracks(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// Says that frame cell `addr` now holds `from`, or nothing a draw made.
    fn holds_draw(&mut self, addr: u64, from: Option<Origin>) {
        if !self.tracks() {
            return;
        }
        match from {
            Some(from) => self.origins.insert(addr, from),
            None => self.origins.remove(&addr),
        };
    }

    /// Whether a value of `cells` cells is made; one of more than [`CELLS`] is what the oracle does not run.
    fn sized(&mut self, cells: u32) -> bool {
        if cells > CELLS {
            self.unsupported("a value of more cells than the oracle makes");
        }
        cells <= CELLS
    }

    fn cell(&self, addr: u64) -> u64 {
        if let Some(cell) = self.cells.get(&addr) {
            return *cell;
        }
        match addr >> 56 {
            0xA1 | 0xA3 => 0,
            // ⚠ A parameter the project proves every caller hands an `int` widened by its sign is
            // one: each caller is held to that where its own run is checked.
            0xA2 => {
                let own = u32::try_from((addr - PARAMS) / 8).ok();
                let pointer = own.filter(|n| addr & 7 == 0 && self.pointers.contains_key(n));
                if let Some(n) = pointer {
                    return pointer_of(n);
                }
                let cell = self.draw(mix2(self.seed, addr));
                match self.widened_param(addr) {
                    true => cast(Scalar::I32, cell),
                    false => cell,
                }
            }
            // A new object is zeroes until a callee has had it.
            0xA6 => match self.shown.get(&(addr & !0xFFFF)) {
                Some(id) => self.draw(mix2(
                    mix2(self.seed, HEAP | (id << 16) | (addr & 0xFFFF)),
                    self.calls,
                )),
                None => 0,
            },
            // An element of an array is zero until a callee has had the array.
            0xA8 => {
                let array = self.arrays.get(((addr >> 40) & 0xFFFF) as usize);
                match array.and_then(|array| self.shown.get(array)) {
                    Some(id) => {
                        let at = ELEMENTS | ((id & 0xFFFF) << 40) | (addr & ELEMENT_BITS);
                        self.draw(mix2(mix2(self.seed, at), self.calls))
                    }
                    None => 0,
                }
            }
            _ => self.draw(mix2(mix2(self.seed, addr), self.calls)),
        }
    }

    /// The number of the array `addr` is an element of, where it is one no event has shown.
    fn held_element(&self, addr: u64) -> Option<u32> {
        if addr >> 56 != ELEMENTS >> 56 {
            return None;
        }
        let slot = ((addr >> 40) & 0xFFFF) as u32;
        let array = self.arrays.get(slot as usize)?;
        self.held.contains_key(array).then_some(slot)
    }

    /// The address of element `index` of the array numbered `slot`, where the index is one an element is held at.
    fn element(&self, slot: u32, index: u64) -> Option<u64> {
        let index = index as i64;
        let held = (0..1 << 24).contains(&index);
        held.then(|| ELEMENTS | (u64::from(slot) << 40) | ((index as u64) << 16))
    }

    /// Notes the cells a write of `bytes` bytes at `addr` touched in the array numbered `slot`.
    fn wrote(&mut self, slot: u32, addr: u64, bytes: u32) {
        let last = addr.wrapping_add(u64::from(bytes.max(1)) - 1);
        let cells = self.written.entry(slot).or_default();
        cells.insert(addr & !7);
        cells.insert(last & !7);
    }

    /// What an intrinsic does to an array the function made, where that is held otherwise than as a call: `None` where it is not.
    // ⚠ A write of an element is held only while no event has shown the array: once a callee may
    // hold it, another reference to it may be any cell, so the write is a call again.
    fn on_array(&mut self, name: &str, cells: &[u64], returns: Option<u32>) -> Option<Val> {
        let base = name.split('<').next().unwrap_or(name);
        let slot = *self.array_slots.get(cells.first()?)?;
        if base == "array_length" {
            let length = self.lengths.get(slot as usize).copied();
            return length
                .filter(|_| cells.len() == 1 && returns == Some(1))
                .map(Val::One);
        }
        let at = self.element(slot, *cells.get(1)?)?;
        if base == "array_element_address" {
            return (cells.len() == 2 && returns == Some(1)).then_some(Val::One(at));
        }
        if base == "array_get_value" {
            let n = returns.filter(|n| *n >= 1 && cells.len() == 2)?;
            let read = (0..u64::from(n)).map(|k| self.read(at.wrapping_add(8 * k), 8));
            return Some(Val::Many(read.collect()));
        }
        if let Some(ty) = base.strip_prefix("array_get_").and_then(Scalar::from_name) {
            let one = cells.len() == 2 && returns == Some(1);
            return one.then(|| Val::One(cast(ty, self.read(at, ty.bytes()))));
        }
        let kind = base.strip_prefix("array_set_")?;
        let values = cells.get(2..)?;
        let bytes = match (kind, values.len()) {
            ("u8", 1) => 1,
            ("u16", 1) => 2,
            ("u32", 1) => 4,
            ("u64" | "ref", 1) => 8,
            ("slots", n) if n >= 1 => 8,
            _ => return None,
        };
        // An address of the frame's, or one a proof follows, kept in the array would leave unseen.
        let addresses = values
            .iter()
            .any(|value| framed(*value) || pointed(*value).is_some());
        if returns != Some(0) || addresses || self.held_element(at).is_none() {
            return None;
        }
        for (k, value) in (0u64..).zip(values) {
            let addr = at.wrapping_add(8 * k);
            self.put(addr, *value, bytes);
            self.wrote(slot, addr, bytes);
        }
        Some(Val::Many(Vec::new()))
    }

    /// The delegate a call of a builtin binds and what it is bound to, where the call is the constructor of a delegate the function made and nothing has shown.
    // No name is asked: an object of a builtin type, handed fresh with a target and a function
    // reference to a builtin of that same type, is what only the runtime's delegate is made by.
    fn binds(&self, callee: &Callee, cells: &[u64]) -> Option<(u64, Held)> {
        let Callee::Builtin { ty, .. } = callee else {
            return None;
        };
        let [object, target, function] = cells else {
            return None;
        };
        let fresh = !self.shown.contains_key(object) && !self.held.contains_key(object);
        let own = self.builtins.get(object) == Some(ty);
        // A target that is an address of the frame's would reach a callee unseen.
        let target_kept = !framed(*target) && pointed(*target).is_none();
        let bound = fresh && own && target_kept && self.refs.contains(function);
        bound.then_some((
            *object,
            Held::Delegate {
                target: *target,
                function: *function,
            },
        ))
    }

    /// Whether `addr` is the cell of a parameter the project proves every caller hands an `int` widened by its sign.
    fn widened_param(&self, addr: u64) -> bool {
        let own = FunctionKey::new(self.f.head.program, self.f.head.at);
        let cell = u32::try_from((addr - PARAMS) / 8).ok();
        let widened = self.project.widened.get(&own);
        addr & 7 == 0 && cell.is_some_and(|cell| widened.is_some_and(|cells| cells.contains(&cell)))
    }

    /// A cell as an event states it: an object, an element of an array or a temporary's address, by the order it was first shown in; an object of the function's it first shows has what it holds shown as an event of its own.
    fn stated(&mut self, cell: u64) -> u64 {
        let stated = self.numbered(cell);
        self.unveil();
        stated
    }

    /// [`stated`](Self::stated), leaving the contents of what it first shows to [`unveil`](Self::unveil).
    fn numbered(&mut self, cell: u64) -> u64 {
        match cell >> 56 {
            0xA6 => {
                let base = cell & !0xFFFF;
                let next = self.shown.len() as u64 + 1;
                let fresh = !self.shown.contains_key(&base);
                let id = *self.shown.entry(base).or_insert(next);
                if fresh && self.held.contains_key(&base) {
                    self.unveiling.push(base);
                }
                HEAP | (id << 16) | (cell & 0xFFFF)
            }
            0xA3 => {
                let next = self.temps.len() as u64 + 1;
                let id = *self.temps.entry(cell & !TEMP_CELLS).or_insert(next);
                TEMPS | (id << 20) | (cell & TEMP_CELLS)
            }
            // An element's address shows the array it is in.
            0xA8 => match self.arrays.get(((cell >> 40) & 0xFFFF) as usize).copied() {
                Some(array) => {
                    let id = (self.numbered(array) >> 16) & 0xFFFF;
                    ELEMENTS | (id << 40) | (cell & ELEMENT_BITS)
                }
                None => cell,
            },
            _ => cell,
        }
    }

    /// Pushes, for each object of the function's that was just shown for the first time, what it holds, as an event before the one that shows it.
    fn unveil(&mut self) {
        // Each object leaves `held` as it is taken, and none goes back: the loop ends.
        while let Some(base) = self.unveiling.pop() {
            let Some(held) = self.held.remove(&base) else {
                continue;
            };
            let object = self.numbered(base);
            let event = match held {
                Held::Delegate { target, function } => Event::Bound {
                    object,
                    target: self.numbered(target),
                    function,
                },
                Held::Array(slot) => {
                    let written = self.written.remove(&slot).unwrap_or_default();
                    let mut elements = Vec::with_capacity(written.len());
                    for addr in written {
                        let cell = self.cell(addr);
                        elements.push((addr & ELEMENT_BITS, self.numbered(cell)));
                    }
                    Event::Filled {
                        array: object,
                        elements,
                    }
                }
            };
            self.run.events.push(event);
        }
    }

    /// A frame address as an event would state it, where one has shown it; else as it is.
    fn shown_at(&self, addr: u64) -> u64 {
        match (addr >> 56, self.temps.get(&(addr & !TEMP_CELLS))) {
            (0xA3, Some(id)) => TEMPS | (id << 20) | (addr & TEMP_CELLS),
            _ => addr,
        }
    }

    fn read(&self, addr: u64, bytes: u32) -> u64 {
        if addr & 7 == 0 && bytes == 8 {
            return self.cell(addr);
        }
        let mut bits = 0u64;
        for i in 0..u64::from(bytes.min(8)) {
            let at = addr.wrapping_add(i);
            let byte = (self.cell(at & !7) >> ((at & 7) * 8)) & 0xFF;
            bits |= byte << (i * 8);
        }
        // Bytes of two made-up cells must not come together as an address of the frame's.
        match framed(addr) {
            true => bits,
            false => plain(bits),
        }
    }

    /// Writes the low `bytes` bytes of `value`; a write outside the frame is an event.
    fn write(&mut self, addr: u64, value: u64, bytes: u32) {
        let bytes = bytes.min(8);
        // An element of an array no event has shown is the function's own, as a frame cell is,
        // until an address that must not leave unseen is written to it.
        if let Some(slot) = self.held_element(addr) {
            let address = framed(value) || pointed(value).is_some();
            if !(bytes == 8 && address) {
                self.put(addr, value, bytes);
                self.wrote(slot, addr, bytes);
                return;
            }
            if let Some(array) = self.arrays.get(slot as usize).copied() {
                self.stated(array);
            }
        }
        self.touched(addr, bytes);
        if !framed(addr) && bytes == 8 {
            self.kept(value, "stored");
        }
        if framed(addr) && self.tracks() {
            self.origins.remove(&(addr & !7));
            let last = addr.wrapping_add(u64::from(bytes.max(1)) - 1);
            self.origins.remove(&(last & !7));
        }
        if !framed(addr) {
            let value = match bytes {
                8 => value,
                n => value & ((1u64 << (n * 8)) - 1),
            };
            if framed(value) && bytes == 8 {
                self.escape(value);
            }
            let (addr, value) = (self.stated(addr), self.stated(value));
            self.run.events.push(Event::Store { addr, bytes, value });
        }
        self.put(addr, value, bytes);
    }

    /// Writes the low `bytes` bytes of `value` at `addr`, as no event.
    fn put(&mut self, addr: u64, value: u64, bytes: u32) {
        if addr & 7 == 0 && bytes == 8 {
            self.cells.insert(addr, value);
            return;
        }
        for i in 0..u64::from(bytes.min(8)) {
            let at = addr.wrapping_add(i);
            let shift = (at & 7) * 8;
            let old = self.cell(at & !7);
            let new = (old & !(0xFF << shift)) | (((value >> (i * 8)) & 0xFF) << shift);
            self.cells.insert(at & !7, new);
        }
    }

    /// Notes that an address of the frame's went where a callee may find it.
    fn escape(&mut self, addr: u64) {
        let lower = |low: &mut Option<u64>, n: u64| *low = Some(low.map_or(n, |old| old.min(n)));
        match addr >> 56 {
            0xA1 => {
                self.out_locals.insert((addr - LOCALS) / 8);
            }
            0xA2 => lower(&mut self.low_param, (addr - PARAMS) / 8),
            0xA3 => {
                let base = addr & !TEMP_CELLS;
                let cell = (addr & TEMP_CELLS) / 8;
                let low = self.low_temps.entry(base).or_insert(cell);
                *low = (*low).min(cell);
            }
            _ => {}
        }
    }

    /// The frame cells a callee can reach.
    fn exposed(&self) -> Vec<u64> {
        let mut cells = Vec::new();
        let frame = u64::from(self.f.head.locals);
        let mut reached = 0;
        for out in &self.out_locals {
            // A local proved one cell wide is reached alone; any other up to the next such local.
            let single = u32::try_from(*out).is_ok_and(|n| self.singles.contains(&n));
            let above = u32::try_from(*out + 1).ok();
            let next = above.and_then(|above| self.singles.range(above..).next().copied());
            let end = match (single, next) {
                (true, _) => *out + 1,
                (false, Some(next)) => u64::from(next).min(frame),
                (false, None) => frame,
            };
            cells.extend(((*out).max(reached)..end).map(|n| LOCALS + 8 * n));
            reached = reached.max(end);
        }
        if let Some(low) = self.low_param {
            cells.extend((low..u64::from(self.f.head.params)).map(|n| PARAMS + 8 * n));
        }
        for (base, low) in &self.low_temps {
            let width = self.widths.get(base).copied().unwrap_or(1) as u64;
            cells.extend((*low..width.max(*low + 1)).map(|n| base + 8 * n));
        }
        cells
    }

    fn width(&self, var: Var) -> Option<usize> {
        let info = self.f.head.vars.get(&var)?;
        let temporary = var.is_temporary();
        match (&info.kind, info.width) {
            (_, Width::Cells) if temporary => {
                Some(self.widths.get(&var_addr(var)).copied().unwrap_or(1))
            }
            (Kind::Aggregate(cells), _) => Some((*cells).min(CELLS) as usize),
            // A struct held in place, a parameter as much as a local.
            (Kind::Value { cells, .. }, Width::Cells) => Some((*cells).min(CELLS) as usize),
            (Kind::Vector | Kind::Handle, Width::Cells) => Some(2),
            _ => None,
        }
    }

    /// Gives `target` the value `value`, which is the draw `from` where it is one.
    fn assign(&mut self, target: Var, value: Val, from: Option<Origin>) {
        let addr = var_addr(target);
        if matches!(target, Var::Global { .. }) {
            self.write(addr, value.one(), 8);
            return;
        }
        if self.width(target).is_none() {
            self.cells.insert(addr, value.one());
            self.holds_draw(addr, from);
            return;
        }
        let cells = match value {
            Val::One(cell) => vec![cell],
            Val::Many(cells) => cells,
        };
        if target.is_temporary() {
            self.widths.insert(addr, cells.len());
        }
        for (n, cell) in cells.into_iter().enumerate() {
            self.cells.insert(addr + 8 * n as u64, cell);
            self.holds_draw(addr + 8 * n as u64, None);
        }
    }

    fn alloc(&mut self, what: u64) -> u64 {
        let count = self.allocs.entry(what).or_insert(0);
        *count += 1;
        HEAP | ((what & 0xFF_FFFF) << 32) | ((*count & 0xFFFF) << 16)
    }

    /// What the project states of the script function a call reaches.
    fn signature(&self, callee: &Callee) -> Option<&'f Signature> {
        let key = match callee {
            Callee::Local { at, .. } => FunctionKey::new(self.f.head.program, *at),
            Callee::Import { program, at, .. } => FunctionKey::new(*program, *at),
            _ => return None,
        };
        self.project.signatures.get(&key)
    }

    fn call(&mut self, callee: &Callee, args: &[Expr], returns: Option<u32>) -> Val {
        // ⚠ A call that states no cells yields those its callee's signature states: a pass that
        // writes them into the call must find the run it is held against made of the same cells.
        let stated = self.signature(callee);
        let returns = returns.or_else(|| stated.map(|held| held.returns));
        self.from.set(None);
        if returns.is_some_and(|cells| !self.sized(cells)) {
            return Val::One(0);
        }
        let mut cells = Vec::with_capacity(args.len());
        for arg in args {
            match (arg, self.eval(arg)) {
                // A call that states no count is passed where one cell goes.
                (Expr::Call { returns: None, .. }, value) => cells.push(value.one()),
                (_, value) => value.push_to(&mut cells),
            }
        }
        // What the call yields is its own draw, or none: never the last of its arguments'.
        self.from.set(None);
        let id = callee_id(callee);
        // What the project says of where each cell lands, held before the runtime reads any of them.
        let project = self.project;
        let script = match callee {
            Callee::Local { at, .. } => Some(FunctionKey::new(self.f.head.program, *at)),
            Callee::Import { program, at, .. } => Some(FunctionKey::new(*program, *at)),
            _ => None,
        };
        for (n, cell) in cells.iter().enumerate() {
            match (script, u32::try_from(n)) {
                (Some(to), Ok(n)) => self.handed_on(*cell, to, n),
                _ => self.kept(
                    *cell,
                    "handed to a callee the project follows no address into",
                ),
            }
        }
        // A call through a slot hands its cells to the function the slot holds on the type named, as a call by name does.
        let held = match callee {
            Callee::Virtual { ty, slot, .. } => {
                TypeKey::of_name(ty).and_then(|ty| project.slot(ty, *slot))
            }
            _ => script,
        };
        if let Some((to, signature)) = held.and_then(|to| Some((to, project.signatures.get(&to)?)))
        {
            let to = format!("func_{:06X} of program {:08X}", to.at(), to.program());
            self.typed_arguments(signature, &cells, &to);
        }
        // And to what every function of the slot's line states of the cells it passes.
        if let (Callee::Virtual { .. }, Some(to)) = (callee, held) {
            if let Some(params) = project.slot_params.get(&to) {
                let to = format!(
                    "the line of the slot func_{:06X} of program {:08X} fills",
                    to.at(),
                    to.program()
                );
                self.typed_cells(params, &cells, &to);
            }
        }
        // ⚠ A call by name only: a slot of an interface may hold the method of any type that
        // implements it, whatever type the project says the one it names is a member of.
        if let Some(to) = script {
            self.received_by(to, &cells);
        }
        if let Callee::Intrinsic { name, .. } = callee {
            // An intrinsic sees of each cell what the runtime reads of it, whatever it then does.
            for (n, cell) in cells.iter_mut().enumerate() {
                if let Some(ty) = read_as(name, n) {
                    *cell = cast(ty, *cell);
                }
            }
            if let Some(done) = self.on_array(name, &cells, returns) {
                return done;
            }
            // A conversion between integers is what the runtime computes of the cell, and nothing made up.
            if let Some(exact) = converted(name, cells.first().copied()) {
                return Val::One(exact);
            }
            let of_args = cells.iter().fold(id, |h, cell| mix2(h, typed(*cell)));
            // What the runtime computes comes out as the type it computed at.
            let shaped = |value: Val| match (yields_as(name), value) {
                (Some(ty), Val::One(cell)) => Val::One(cast(ty, cell)),
                (_, value) if name.starts_with("bytes_equal_") => Val::One(value.one() & 1),
                (_, value) => value,
            };
            match does(name) {
                Does::Works => return shaped(self.yielded(of_args, returns)),
                Does::Reads if name.starts_with("try_cast") => {
                    let given = cells.first().copied().unwrap_or(0);
                    // ⚠ The runtime yields the object only where it is of the type cast to: an
                    // object the run made is held to that, any other kept or not by the seed.
                    let to = name
                        .strip_prefix("try_cast<")
                        .and_then(|ty| ty.strip_suffix('>'));
                    let kept = match (self.object_type(given), to.and_then(TypeKey::of_name)) {
                        (Some(made), Some(to)) => self.fits(made, to),
                        _ => mix(of_args) & 1 == 1,
                    };
                    return Val::One(if kept { given } else { 0 });
                }
                Does::Reads => return shaped(self.yielded(mix2(of_args, self.calls), returns)),
                Does::Allocates => return Val::One(self.alloc(id)),
                Does::Calls => {}
            }
        }
        // A delegate bound is no call: what it holds is shown where it goes.
        if let Some((object, bound)) = self.binds(callee, &cells) {
            self.held.insert(object, bound);
            return self.yielded(mix2(mix2(self.seed, id), self.calls), returns);
        }
        for cell in &cells {
            if framed(*cell) {
                self.escape(*cell);
            }
        }
        let key = match callee {
            Callee::Local { at, .. } => Some(FunctionKey::new(self.f.head.program, *at)),
            Callee::Import { program, at, .. } => Some(FunctionKey::new(*program, *at)),
            _ => None,
        };
        if let Some((key, widened)) =
            key.and_then(|key| Some((key, self.project.widened.get(&key)?)))
        {
            let off = |cell: &&u32| {
                (cells.get(**cell as usize)).is_some_and(|v| cast(Scalar::I32, *v) != *v)
            };
            if let (None, Some(cell)) = (self.run.unwidened, widened.iter().find(off)) {
                let handed = cells.get(*cell as usize).copied().unwrap_or_default();
                self.run.unwidened = Some((key, *cell, handed));
            }
        }
        let cells: Vec<u64> = cells.into_iter().map(|cell| self.stated(cell)).collect();
        let mut exposed: Vec<(u64, u64)> = (self.exposed().into_iter())
            .map(|addr| (self.shown_at(addr), addr))
            .collect();
        // In the order of the addresses as stated: two forms hold their temporaries in other places.
        exposed.sort_unstable();
        let mut seen = 0;
        for (at, addr) in &exposed {
            let cell = self.cell(*addr);
            seen = mix2(mix2(seen, *at), self.stated(cell));
        }
        self.run.events.push(Event::Call {
            callee: id,
            args: cells,
            seen,
        });
        let n = self.calls;
        self.calls += 1;
        let (shown, held, arrays) = (&self.shown, &self.held, &self.arrays);
        // What the function made and no event has shown is out of every callee's reach.
        let own = |addr: u64| match addr >> 56 {
            0xA6 => !shown.contains_key(&(addr & !0xFFFF)),
            0xA8 => (arrays.get(((addr >> 40) & 0xFFFF) as usize))
                .is_some_and(|array| held.contains_key(array)),
            _ => false,
        };
        self.cells.retain(|addr, _| framed(*addr) || own(*addr));
        for (at, addr) in exposed {
            let h = mix2(mix2(self.seed ^ 0xC10B, at), n);
            let new = self.draw(h);
            self.cells.insert(addr, new);
            self.holds_draw(addr, Some((h, 0)));
        }
        // ⚠ A function whose own code proves what its one cell is returns a cell widened as
        // that: a pass may read `f() != 0` as `f()`, or `as_u32(f())` as `f()`, on that proof,
        // which a made-up cell of any bits would deny. `check_blocks` holds the proof to the code.
        // So does a virtual call where every function its slot may reach proves the same.
        let slot = match callee {
            Callee::Virtual { ty, slot, .. } => TypeKey::of_name(ty)
                .and_then(|ty| self.project.slot_result(ty, *slot))
                .cloned(),
            _ => None,
        };
        // ⚠ The result of a native proved only ever tested for zero is another nonzero cell where
        // a run holds that proof to the code: a function that reads more of it does otherwise.
        let truth = self.proving == Proving::Truths
            && native_key(callee).is_some_and(|key| self.project.native_truths.contains(&key));
        match (stated, self.yielded(mix2(mix2(self.seed, id), n), returns)) {
            (Some(stated), Val::One(cell)) if stated.result != Kind::Unknown => {
                Val::One(widened(&stated.result, cell))
            }
            (None, Val::One(cell)) if slot.is_some() => {
                Val::One(slot.map_or(cell, |kind| widened(&kind, cell)))
            }
            (_, Val::One(cell)) if truth && cell as u8 != 0 => Val::One(2),
            (_, Val::One(cell)) => {
                if matches!(callee, Callee::Local { .. } | Callee::Import { .. }) {
                    self.run.unstated.insert(cell);
                }
                Val::One(cell)
            }
            (_, made) => made,
        }
    }

    /// The cells something yields: as many as it states, four where it states none.
    fn yielded(&self, h: u64, returns: Option<u32>) -> Val {
        match returns {
            Some(1) => Val::One(self.draw(mix2(h, 0))),
            Some(cells) => Val::Many(
                (0..u64::from(cells))
                    .map(|k| self.draw(mix2(h, k)))
                    .collect(),
            ),
            None => Val::Many((0..4).map(|k| self.draw(mix2(h, k))).collect()),
        }
    }

    fn truth(&mut self, e: &Expr) -> bool {
        self.eval(e).one() != 0
    }

    /// The value of `e`; a run that notes tests is left knowing which draw the value is, where it is one.
    fn eval(&mut self, e: &Expr) -> Val {
        if !self.tracks() {
            return self.value(e);
        }
        let held = match e {
            Expr::Var(Var::Global { .. }) => None,
            Expr::Var(var) => self.origins.get(&var_addr(*var)).copied(),
            _ => None,
        };
        if matches!(e, Expr::Var(_)) {
            self.from.set(None);
        }
        let value = self.value(e);
        let from = match (e, &value) {
            (_, Val::Many(_)) => None,
            (Expr::Var(_), _) => held.or(self.from.get()),
            // A reading, a load, the one cell of a call and a sum over a draw hand the draw on.
            (
                Expr::Cast { .. }
                | Expr::Sugar { .. }
                | Expr::Load { .. }
                | Expr::Call { .. }
                | Expr::Binary { .. }
                | Expr::Select { .. },
                _,
            ) => self.from.get(),
            _ => None,
        };
        self.from.set(from);
        value
    }

    fn value(&mut self, e: &Expr) -> Val {
        Val::One(match e {
            Expr::Const(c) => c.bits,
            Expr::Var(var) => match (self.width(*var), var) {
                (_, Var::Global { .. }) => self.read(var_addr(*var), 8),
                (Some(width), _) => {
                    let addr = var_addr(*var);
                    return Val::Many((0..width as u64).map(|n| self.cell(addr + 8 * n)).collect());
                }
                (None, _) => self.cell(var_addr(*var)),
            },
            Expr::GuidEmpty => return Val::Many(vec![0, 0]),
            // A source reading changes nothing of what is evaluated.
            Expr::Sugar { e, .. } => return self.eval(e),
            Expr::Cell { base, index } => match self.eval(base) {
                Val::One(cell) if *index == 0 => cell,
                Val::One(_) => 0,
                Val::Many(cells) => cells.get(*index as usize).copied().unwrap_or(0),
            },
            Expr::Cells(items) => {
                let mut cells = Vec::with_capacity(items.len());
                for item in items {
                    self.eval(item).push_to(&mut cells);
                }
                return Val::Many(cells);
            }
            Expr::Cast { to, e } => cast(*to, self.eval(e).one()),
            Expr::Truth(e) => u64::from(self.truth(e)),
            Expr::Unary { op, e: inner } => {
                let kind = inner.listed_kind();
                let v = self.eval(inner).one();
                match (op, kind) {
                    (UnOp::Not, _) => u64::from(v == 0),
                    (UnOp::BitNot, Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 | Kind::I32) => {
                        !(v as i32) as i64 as u64
                    }
                    (UnOp::BitNot, Kind::U32) => u64::from(!(v as u32)),
                    (UnOp::BitNot, Kind::I64 | Kind::U64) => !v,
                    (UnOp::Neg, Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 | Kind::I32) => {
                        (v as i32).wrapping_neg() as i64 as u64
                    }
                    (UnOp::Neg, Kind::U32) => (-(i64::from(v as u32))) as u64,
                    (UnOp::Neg, Kind::I64) => (v as i64).wrapping_neg() as u64,
                    (UnOp::Neg, Kind::F32) => u64::from(v as u32 ^ (1 << 31)),
                    (UnOp::Neg, Kind::F64) => v ^ (1 << 63),
                    _ => {
                        self.unsupported("a unary operator over an untyped operand");
                        0
                    }
                }
            }
            Expr::Binary { op, at, l, r } => self.binary(*op, at, l, r),
            Expr::Select { cond, then, els } => {
                return match self.truth(cond) {
                    true => self.eval(then),
                    false => self.eval(els),
                }
            }
            Expr::Call {
                callee,
                args,
                returns,
            } => return self.call(callee, args, *returns),
            Expr::Load { ty, addr, offset } => {
                let addr = self.eval(addr).one().wrapping_add(u64::from(*offset));
                self.touched(addr, ty.bytes());
                // A load hands on the draw of the cell it reads from the cell's first byte, and no other.
                self.from.set(None);
                let raw = self.read(addr, ty.bytes());
                if addr & 7 != 0 {
                    self.from.set(None);
                } else if framed(addr) && self.from.get().is_none() {
                    self.from.set(self.origins.get(&addr).copied());
                }
                match ty {
                    Scalar::I8 => raw as i8 as i64 as u64,
                    Scalar::I16 => raw as i16 as i64 as u64,
                    Scalar::I32 => raw as i32 as i64 as u64,
                    _ => raw,
                }
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => {
                let addr = self.eval(addr).one().wrapping_add(u64::from(*offset));
                let cells = bytes.div_ceil(8);
                if !self.sized(cells) {
                    return Val::One(0);
                }
                self.touched(addr, *bytes);
                let load = |n: u32| {
                    self.read(addr.wrapping_add(8 * u64::from(n)), (*bytes - 8 * n).min(8))
                };
                return Val::Many((0..cells).map(load).collect());
            }
            Expr::ExtractBytes {
                value,
                offset,
                bytes,
            } => {
                if !self.sized(bytes.div_ceil(8)) {
                    return Val::One(0);
                }
                let mut cells = Vec::new();
                self.eval(value).push_to(&mut cells);
                let byte = |at: u32| -> u64 {
                    let cell = cells.get(at as usize / 8).copied().unwrap_or(0);
                    (cell >> ((at % 8) * 8)) & 0xFF
                };
                let out = (0..bytes.div_ceil(8)).map(|n| {
                    let take = (*bytes - 8 * n).min(8);
                    (0..take).fold(0, |bits, i| {
                        bits | (byte(offset.wrapping_add(8 * n + i)) << (i * 8))
                    })
                });
                return Val::Many(out.collect());
            }
            Expr::ByteOffset { addr, offset } => {
                let base = self.eval(addr).one();
                base.wrapping_add(self.eval(offset).one())
            }
            Expr::AddrOf { var, cell } => var_addr(*var).wrapping_add(8 * u64::from(*cell)),
            Expr::ZeroSlots(cells) => {
                return match self.sized(*cells) {
                    true => Val::Many(vec![0; *cells as usize]),
                    false => Val::One(0),
                }
            }
            Expr::Vector3(parts) => {
                let x = self.eval(&parts[0]).one() & 0xFFFF_FFFF;
                let y = self.eval(&parts[1]).one() & 0xFFFF_FFFF;
                let z = self.eval(&parts[2]).one() & 0xFFFF_FFFF;
                return Val::Many(vec![x | (y << 32), z]);
            }
            Expr::NewObject(ty) => {
                let object = self.alloc(text_hash(&ty.name));
                if let Some(key) = TypeKey::of(ty) {
                    self.objects.insert(object, key);
                }
                if ty.id & BUILTIN_TYPE != 0 {
                    self.builtins.insert(object, ty.id & !BUILTIN_TYPE);
                }
                object
            }
            Expr::NewArray { ty, len, .. } => {
                let length = cast(Scalar::I32, self.eval(len).one());
                let array = self.alloc(mix2(7, text_hash(&ty.name)));
                if self.arrays.len() < ARRAYS && !self.array_slots.contains_key(&array) {
                    let slot = self.arrays.len() as u32;
                    self.arrays.push(array);
                    self.array_slots.insert(array, slot);
                    self.lengths.push(length);
                    self.held.insert(array, Held::Array(slot));
                }
                array
            }
            Expr::FunctionRef { program, at } => {
                let function = plain(mix2(mix2(8, u64::from(*program)), u64::from(*at)));
                self.refs.insert(function);
                function
            }
            Expr::BuiltinFunctionRef { ty, method } => {
                let function = plain(mix2(mix2(9, u64::from(*ty)), u64::from(*method)));
                self.refs.insert(function);
                function
            }
            Expr::VirtualFunctionRef { receiver, ty, slot } => {
                let receiver = self.eval(receiver).one();
                let function = plain(mix2(
                    mix2(mix2(10, typed(receiver)), text_hash(&ty.name)),
                    u64::from(*slot),
                ));
                self.refs.insert(function);
                function
            }
            Expr::StringConstant { program, offset } => {
                plain(mix2(mix2(11, u64::from(*program)), u64::from(*offset)))
            }
            Expr::BuiltinGlobal(n) => {
                let h = mix2(12, u64::from(*n));
                return Val::Many(vec![plain(mix2(h, 0)), plain(mix2(h, 1))]);
            }
        })
    }

    fn binary(&mut self, op: BinOp, at: &Kind, l: &Expr, r: &Expr) -> u64 {
        match op {
            BinOp::LogicalAnd => {
                let both = self.truth(l) && self.truth(r);
                self.from.set(None);
                return u64::from(both);
            }
            BinOp::LogicalOr => {
                let either = self.truth(l) || self.truth(r);
                self.from.set(None);
                return u64::from(either);
            }
            _ => {}
        }
        let a = self.eval(l).one();
        let from_l = self.from.get();
        let b = self.eval(r).one();
        let from_r = self.from.get();
        let done = operated(op, at, a, b);
        // A sum of a draw and another cell is that draw with the cell added.
        let sums = done.is_some() && inputs::sums(at);
        self.from.set(match (op, from_l, from_r) {
            (BinOp::Add, Some((h, add)), _) if sums => Some((h, add.wrapping_add(b))),
            (BinOp::Sub, Some((h, add)), _) if sums => Some((h, add.wrapping_sub(b))),
            (BinOp::Add, None, Some((h, add))) if sums => Some((h, add.wrapping_add(a))),
            _ => None,
        });
        if self.noting && op.is_comparison() && self.tests.len() < inputs::NOTED {
            let left = Side {
                cell: a,
                from: from_l,
                constant: inputs::constant(l),
            };
            let right = Side {
                cell: b,
                from: from_r,
                constant: inputs::constant(r),
            };
            self.tests.extend(inputs::turning(op, at, left, right));
        }
        match done {
            Some(cell) => cell,
            None => {
                self.unsupported("an operator at a kind the oracle does not work at");
                0
            }
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Assign { target, value } => {
                let value = self.eval(value);
                let from = self.from.get();
                self.assign(*target, value, from);
            }
            Stmt::AssignMany { targets, values } => {
                let mut held = Vec::with_capacity(values.len());
                for value in values {
                    let value = self.eval(value);
                    held.push((value, self.from.get()));
                }
                for (target, (value, from)) in targets.iter().zip(held) {
                    self.assign(*target, value, from);
                }
            }
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } => {
                let addr = self.eval(addr).one().wrapping_add(u64::from(*offset));
                let excused = made_up(value);
                let value = self.eval(value).one();
                let from = self.from.get();
                self.fields_written(addr, value, kind.bytes(), excused);
                self.write(addr, value, kind.bytes());
                // A frame cell stored to from its first byte holds the draw stored.
                if framed(addr) && addr & 7 == 0 {
                    self.holds_draw(addr, from);
                }
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                value,
            } => {
                if !self.sized(bytes.div_ceil(8)) {
                    return;
                }
                let addr = self.eval(addr).one().wrapping_add(u64::from(*offset));
                let excused = made_up(value);
                let mut cells = Vec::new();
                self.eval(value).push_to(&mut cells);
                for n in 0..bytes.div_ceil(8) {
                    let cell = cells.get(n as usize).copied().unwrap_or(0);
                    let at = addr.wrapping_add(8 * u64::from(n));
                    self.fields_written(at, cell, (*bytes - 8 * n).min(8), excused);
                    self.write(
                        addr.wrapping_add(8 * u64::from(n)),
                        cell,
                        (*bytes - 8 * n).min(8),
                    );
                }
            }
            Stmt::StoreF32Slots {
                addr,
                offset,
                value,
            } => {
                let addr = self.eval(addr).one().wrapping_add(u64::from(*offset));
                let mut cells = Vec::new();
                self.eval(value).push_to(&mut cells);
                for (n, cell) in cells.into_iter().enumerate() {
                    self.write(addr.wrapping_add(4 * n as u64), cell, 4);
                }
            }
            Stmt::ZeroBytes { addr, bytes } => {
                if !self.sized(bytes.div_ceil(8)) {
                    return;
                }
                let addr = self.eval(addr).one();
                for n in 0..bytes.div_ceil(8) {
                    self.write(
                        addr.wrapping_add(8 * u64::from(n)),
                        0,
                        (*bytes - 8 * n).min(8),
                    );
                }
            }
            Stmt::StepI32 { addr, offset, down } => {
                let addr = self.eval(addr).one().wrapping_add(u64::from(*offset));
                let old = self.read(addr, 4) as i32;
                let new = if *down {
                    old.wrapping_sub(1)
                } else {
                    old.wrapping_add(1)
                };
                self.write(addr, new as u32 as u64, 4);
            }
            Stmt::Eval(e) => {
                self.eval(e);
            }
        }
    }

    /// Whether the test a block ends in holds; a run that notes tests is left with the cells that would turn this one.
    fn tested(&mut self, cond: &Expr) -> bool {
        self.tests.clear();
        if !self.tracks() {
            return self.truth(cond);
        }
        // The truth of a truth is that of what it tests, and the truth of a `!` its opposite.
        let (mut e, mut not) = (cond, false);
        loop {
            match e {
                Expr::Truth(inner) | Expr::Sugar { e: inner, .. } => e = &**inner,
                Expr::Unary {
                    op: UnOp::Not,
                    e: inner,
                } => {
                    not = !not;
                    e = &**inner;
                }
                _ => break,
            }
        }
        self.noting = true;
        let cell = self.eval(e).one();
        self.noting = false;
        // A draw tested as it is: zero turns it one way and one the other.
        if let Some((h, add)) = self.from.get() {
            let turned = u64::from(cell == 0);
            let chosen = plain(turned.wrapping_sub(add));
            self.tests.push((h, chosen, Turned::Zero));
        }
        (cell != 0) != not
    }

    /// Whether a turn towards `block` is one to note: a block that is wanted and that this run has not entered.
    fn open(&self, block: BlockId) -> bool {
        let wanted = self.wanted.get(block) == Some(&true);
        wanted && self.run.reached.get(block) == Some(&false)
    }

    /// Whether the test of block `b` may be noted once more in this run, which is then counted.
    fn notes(&mut self, b: BlockId) -> bool {
        match self.noted.get_mut(b) {
            Some(noted) if *noted < inputs::NOTES => {
                *noted += 1;
                true
            }
            _ => false,
        }
    }

    /// Keeps the cells noted for the test of block `b`, where the way it did not go is to a block wanted.
    fn turns_to(&mut self, b: BlockId, other: BlockId) {
        let tests = std::mem::take(&mut self.tests);
        if tests.is_empty() || !self.open(other) || !self.notes(b) {
            return;
        }
        for (draw, cell, by) in tests {
            if self.run.turns.len() < inputs::TURNS {
                self.run.turns.push(Turn {
                    to: other,
                    draw,
                    cell,
                    by,
                });
            }
        }
    }

    /// Notes, for a switch on the draw `from` that went to `to`, the cell that chooses each other case that is wanted.
    // ⚠ Every case is read each time: `notes` holds that to a few times a block a run.
    fn cases_to(
        &mut self,
        b: BlockId,
        from: Origin,
        cases: &[(i64, BlockId)],
        default: BlockId,
        to: BlockId,
    ) {
        if !self.notes(b) {
            return;
        }
        let (draw, add) = from;
        let mut last = to;
        for (value, block) in cases {
            if self.run.turns.len() >= inputs::TURNS {
                return;
            }
            // Cases side by side that go to one block are one turn.
            if *block != last && self.open(*block) {
                last = *block;
                self.run.turns.push(Turn {
                    to: *block,
                    draw,
                    cell: plain((*value as u64).wrapping_sub(add)),
                    by: Turned::Case,
                });
            }
        }
        // The default is chosen by a value past the greatest case.
        let past = cases.iter().map(|case| case.0).max();
        let past = past.map_or(0, |most| most.wrapping_add(1));
        let free = i64::from(past as i32) == past && cases.iter().all(|case| case.0 != past);
        if default != to && free && self.open(default) && self.run.turns.len() < inputs::TURNS {
            self.run.turns.push(Turn {
                to: default,
                draw,
                cell: plain((past as u64).wrapping_sub(add)),
                by: Turned::Case,
            });
        }
    }

    fn go(&mut self) {
        let blocks = &self.f.cfg.blocks;
        let mut b = cfg::ENTRY;
        loop {
            let Some(block) = blocks.get(b) else {
                self.unsupported("a jump to no block");
                return;
            };
            if let Some(entered) = self.run.reached.get_mut(b) {
                *entered = true;
            }
            for stmt in &block.stmts {
                self.stmt(stmt);
                self.steps += 1;
            }
            self.steps += 1;
            let limits = self.limits;
            let over = self.steps > limits.steps || self.run.events.len() > limits.events;
            if over || self.run.unsupported.is_some() {
                self.run.cut = true;
                return;
            }
            match &block.term {
                Terminator::Jump(to) => b = *to,
                Terminator::Branch { cond, then, els } => {
                    let (to, other) = match self.tested(cond) {
                        true => (*then, *els),
                        false => (*els, *then),
                    };
                    self.turns_to(b, other);
                    b = to;
                }
                Terminator::Switch {
                    value,
                    cases,
                    default,
                } => {
                    let value = self.eval(value).one();
                    let from = self.from.get().filter(|_| self.tracks());
                    let value = i64::from(value as i32);
                    let case = cases.iter().find(|case| case.0 == value);
                    let to = case.map_or(*default, |case| case.1);
                    if let Some(from) = from {
                        self.cases_to(b, from, cases, *default, to);
                    }
                    b = to;
                }
                Terminator::Return(value) => {
                    let mut cells = Vec::new();
                    if let Some(value) = value {
                        match (self.f.head.returns, self.eval(value)) {
                            (Returns::Cell, value) => cells.push(value.one()),
                            (_, value) => value.push_to(&mut cells),
                        }
                    }
                    for cell in &cells {
                        self.kept(*cell, "returned");
                    }
                    if let [cell] = cells.as_slice() {
                        self.returned_object(*cell);
                    }
                    let cells = cells.into_iter().map(|cell| self.stated(cell)).collect();
                    self.run.events.push(Event::Return(cells));
                    return;
                }
                Terminator::Unreachable => {
                    self.run.events.push(Event::Unreachable);
                    return;
                }
            }
        }
    }
}

/// Whether the bits of `e` are ones a run made up and no operator of the function computed: a variable, a piece of one, a load, a choice between such.
fn made_up(e: &Expr) -> bool {
    let mut e = e;
    loop {
        match e {
            Expr::Cast { e: inner, .. } | Expr::Sugar { e: inner, .. } => e = &**inner,
            Expr::Var(_)
            | Expr::Cell { .. }
            | Expr::Cells(_)
            | Expr::Load { .. }
            | Expr::LoadBytes { .. }
            | Expr::ExtractBytes { .. }
            | Expr::Select { .. } => return true,
            _ => return false,
        }
    }
}

/// What `op` at the kind `at` makes of two cells; `None` for an operator the oracle does not work at that kind.
fn operated(op: BinOp, at: &Kind, a: u64, b: u64) -> Option<u64> {
    let ordered = |o: Option<std::cmp::Ordering>| match (op, o) {
        (BinOp::Eq, o) => Some(o.is_some_and(std::cmp::Ordering::is_eq)),
        (BinOp::Ne, o) => Some(!o.is_some_and(std::cmp::Ordering::is_eq)),
        (BinOp::Lt, o) => Some(o.is_some_and(std::cmp::Ordering::is_lt)),
        (BinOp::Le, o) => Some(o.is_some_and(std::cmp::Ordering::is_le)),
        (BinOp::Gt, o) => Some(o.is_some_and(std::cmp::Ordering::is_gt)),
        (BinOp::Ge, o) => Some(o.is_some_and(std::cmp::Ordering::is_ge)),
        _ => None,
    };
    match at {
        Kind::Bool => {
            let (a, b) = (a != 0, b != 0);
            match op {
                BinOp::And => Some(u64::from(a & b)),
                BinOp::Or => Some(u64::from(a | b)),
                BinOp::Xor => Some(u64::from(a ^ b)),
                _ => ordered(Some(a.cmp(&b))).map(u64::from),
            }
        }
        Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 | Kind::I32 => {
            let (a, b) = (a as i32, b as i32);
            let value = match op {
                BinOp::Add => Some(a.wrapping_add(b)),
                BinOp::Sub => Some(a.wrapping_sub(b)),
                BinOp::Mul => Some(a.wrapping_mul(b)),
                BinOp::Div => Some(if b == 0 { 0 } else { a.wrapping_div(b) }),
                BinOp::Rem => Some(if b == 0 { 0 } else { a.wrapping_rem(b) }),
                BinOp::And => Some(a & b),
                BinOp::Or => Some(a | b),
                BinOp::Xor => Some(a ^ b),
                BinOp::Shl => Some(a.wrapping_shl(b as u32)),
                BinOp::Shr => Some(a.wrapping_shr(b as u32)),
                _ => None,
            };
            match value {
                Some(value) => Some(value as i64 as u64),
                None => ordered(Some(a.cmp(&b))).map(u64::from),
            }
        }
        Kind::U32 | Kind::Hash => {
            let (a, c) = (a as u32, b as u32);
            let value = match op {
                BinOp::Add => Some(a.wrapping_add(c)),
                BinOp::Sub => Some(a.wrapping_sub(c)),
                BinOp::Mul => Some(a.wrapping_mul(c)),
                BinOp::Div => Some(a.checked_div(c).unwrap_or(0)),
                BinOp::Rem => Some(a.checked_rem(c).unwrap_or(0)),
                BinOp::And => Some(a & c),
                BinOp::Or => Some(a | c),
                BinOp::Xor => Some(a ^ c),
                BinOp::Shl => Some(a.wrapping_shl(b as u32)),
                BinOp::Shr => Some(a.wrapping_shr(b as u32)),
                _ => None,
            };
            match value {
                Some(value) => Some(u64::from(value)),
                None => ordered(Some(a.cmp(&c))).map(u64::from),
            }
        }
        Kind::I64 => {
            let (a, c) = (a as i64, b as i64);
            let value = match op {
                BinOp::Add => Some(a.wrapping_add(c)),
                BinOp::Sub => Some(a.wrapping_sub(c)),
                BinOp::Mul => Some(a.wrapping_mul(c)),
                BinOp::Div => Some(if c == 0 { 0 } else { a.wrapping_div(c) }),
                BinOp::Rem => Some(if c == 0 { 0 } else { a.wrapping_rem(c) }),
                BinOp::And => Some(a & c),
                BinOp::Or => Some(a | c),
                BinOp::Xor => Some(a ^ c),
                BinOp::Shl => Some(a.wrapping_shl(b as u32)),
                BinOp::Shr => Some(a.wrapping_shr(b as u32)),
                _ => None,
            };
            match value {
                Some(value) => Some(value as u64),
                None => ordered(Some(a.cmp(&c))).map(u64::from),
            }
        }
        Kind::U64 => {
            let value = match op {
                BinOp::Add => Some(a.wrapping_add(b)),
                BinOp::Sub => Some(a.wrapping_sub(b)),
                BinOp::Mul => Some(a.wrapping_mul(b)),
                BinOp::Div => Some(a.checked_div(b).unwrap_or(0)),
                BinOp::Rem => Some(a.checked_rem(b).unwrap_or(0)),
                BinOp::And => Some(a & b),
                BinOp::Or => Some(a | b),
                BinOp::Xor => Some(a ^ b),
                BinOp::Shl => Some(a.wrapping_shl(b as u32)),
                BinOp::Shr => Some(a.wrapping_shr(b as u32)),
                _ => None,
            };
            value.or_else(|| ordered(Some(a.cmp(&b))).map(u64::from))
        }
        Kind::F32 => {
            let (a, b) = (f32::from_bits(a as u32), f32::from_bits(b as u32));
            let value = match op {
                BinOp::Add => Some(a + b),
                BinOp::Sub => Some(a - b),
                BinOp::Mul => Some(a * b),
                BinOp::Div => Some(a / b),
                BinOp::Rem => Some(a % b),
                _ => None,
            };
            match value {
                Some(value) => Some(u64::from(value.to_bits())),
                None => ordered(a.partial_cmp(&b)).map(u64::from),
            }
        }
        Kind::F64 => {
            let (a, b) = (f64::from_bits(a), f64::from_bits(b));
            let value = match op {
                BinOp::Add => Some(a + b),
                BinOp::Sub => Some(a - b),
                BinOp::Mul => Some(a * b),
                BinOp::Div => Some(a / b),
                BinOp::Rem => Some(a % b),
                _ => None,
            };
            match value {
                Some(value) => Some(value.to_bits()),
                None => ordered(a.partial_cmp(&b)).map(u64::from),
            }
        }
        // Whole cells, which only equality compares.
        _ => match op {
            BinOp::Eq => Some(u64::from(a == b)),
            BinOp::Ne => Some(u64::from(a != b)),
            _ => None,
        },
    }
}

fn cast(to: Scalar, bits: u64) -> u64 {
    match to {
        Scalar::I8 => bits as i8 as i64 as u64,
        Scalar::U8 => u64::from(bits as u8),
        Scalar::I16 => bits as i16 as i64 as u64,
        Scalar::U16 => u64::from(bits as u16),
        Scalar::I32 => bits as i32 as i64 as u64,
        Scalar::U32 | Scalar::F32 => u64::from(bits as u32),
        Scalar::I64 | Scalar::U64 | Scalar::F64 => bits,
    }
}

/// Runs a function's blocks on the inputs `seed` makes up.
pub(crate) fn run(f: &cfg::Function, seed: u64) -> Run {
    run_within(f, seed, Limits::DEFAULT)
}

/// [`run`], within `limits`.
pub(crate) fn run_within(f: &cfg::Function, seed: u64, limits: Limits) -> Run {
    run_in(f, seed, limits, Project::empty())
}

/// [`run_within`], with the signatures of `project` for the cells of a call that states none.
pub(crate) fn run_in(f: &cfg::Function, seed: u64, limits: Limits, project: &Project) -> Run {
    run_on(f, &Input::of(seed), &[], limits, project, &BTreeSet::new())
}

/// Runs a function's blocks on `input`, noting the cells that would turn a test towards a block `wanted` marks; `wanted` is empty, or as long as the blocks.
pub(crate) fn run_on(
    f: &cfg::Function,
    input: &Input,
    wanted: &[bool],
    limits: Limits,
    project: &Project,
    singles: &BTreeSet<u32>,
) -> Run {
    run_with(f, input, wanted, limits, project, singles, Proving::Nothing)
}

/// The parameter cells a run that holds the reach to the code gives addresses of their own, with the bytes the project says each reaches, and the receiver's type where the receiver is given one.
// ⚠ The receiver only where its type or a base declares a field the run holds: a `bool` or a reference.
fn pointers_of(
    f: &cfg::Function,
    project: &Project,
) -> (BTreeMap<u32, Option<u32>>, Option<TypeKey>) {
    let own = FunctionKey::new(f.head.program, f.head.at);
    let mut pointers = BTreeMap::new();
    for (cell, reach) in project.reach.get(&own).into_iter().flatten() {
        if reach.bytes != UNBOUNDED && *cell < f.head.params {
            pointers.insert(*cell, Some(reach.bytes));
        }
    }
    let held = |kind: &Kind| matches!(kind, Kind::Bool | Kind::Object(_));
    let declares = |owner: TypeKey| {
        let mut ty = Some(owner);
        for _ in 0..BASES {
            let Some(at) = ty else {
                return false;
            };
            let fields = project.fields.get(&at);
            if fields.is_some_and(|fields| fields.iter().any(|field| held(&field.kind))) {
                return true;
            }
            ty = project.types.get(&at).and_then(|facts| facts.base);
        }
        false
    };
    let receiver = (project.members.get(&own))
        .filter(|member| !member.is_static && f.head.params > 0)
        .map(|member| member.owner)
        .filter(|owner| declares(*owner));
    if receiver.is_some() {
        pointers.entry(0).or_insert(None);
    }
    (pointers, receiver)
}

/// Runs a function's blocks on `input` as [`run_on`] does, making up what `proving` asks otherwise than the input says.
fn run_with(
    f: &cfg::Function,
    input: &Input,
    wanted: &[bool],
    limits: Limits,
    project: &Project,
    singles: &BTreeSet<u32>,
    proving: Proving,
) -> Run {
    let (pointers, receiver) = match proving {
        Proving::Addresses => pointers_of(f, project),
        Proving::Nothing | Proving::Truths => (BTreeMap::new(), None),
    };
    let mut machine = Machine {
        f,
        project,
        seed: mix(input.seed),
        cells: HashMap::new(),
        widths: HashMap::new(),
        calls: 0,
        allocs: HashMap::new(),
        shown: HashMap::new(),
        temps: HashMap::new(),
        out_locals: BTreeSet::new(),
        singles,
        low_param: None,
        low_temps: BTreeMap::new(),
        run: Run {
            reached: vec![false; f.cfg.blocks.len()],
            ..Run::default()
        },
        steps: 0,
        limits,
        forced: &input.chosen,
        wanted,
        from: Cell::new(None),
        origins: HashMap::new(),
        tests: Vec::new(),
        noting: false,
        noted: vec![0; wanted.len()],
        proving,
        objects: HashMap::new(),
        pointers,
        receiver,
        builtins: HashMap::new(),
        refs: HashSet::new(),
        held: HashMap::new(),
        unveiling: Vec::new(),
        arrays: Vec::new(),
        array_slots: HashMap::new(),
        lengths: Vec::new(),
        written: HashMap::new(),
    };
    if f.head.locals > FRAME_CELLS || f.head.params > FRAME_CELLS {
        machine.unsupported("a frame of more cells than the oracle makes");
    } else if !f.cfg.blocks.is_empty() {
        machine.go();
    }
    machine.run
}

/// What the conversion `name` from one integer to another makes of a cell: the cell read as the one and widened as the other.
fn converted(name: &str, cell: Option<u64>) -> Option<u64> {
    let (from, to) = name.split_once("_to_")?;
    let (from, to) = (Scalar::from_name(from)?, Scalar::from_name(to)?);
    let integer = |ty: Scalar| !matches!(ty, Scalar::F32 | Scalar::F64);
    (integer(from) && integer(to)).then_some(cast(to, cast(from, cell?)))
}

/// A cell as a value of `kind` widens to it; any cell for a kind that fills one or says nothing of its bits.
fn widened(kind: &Kind, cell: u64) -> u64 {
    match kind {
        Kind::Bool => cell & 1,
        Kind::I8 => cast(Scalar::I8, cell),
        Kind::U8 => cast(Scalar::U8, cell),
        Kind::I16 => cast(Scalar::I16, cell),
        Kind::U16 => cast(Scalar::U16, cell),
        Kind::I32 => cast(Scalar::I32, cell),
        Kind::U32 | Kind::Hash | Kind::F32 => cast(Scalar::U32, cell),
        _ => cell,
    }
}

/// How two events differ, in words a tally can count.
fn differing(was: &Event, is: &Event) -> &'static str {
    let low = |a: &u64, b: &u64| *a as u32 == *b as u32;
    match (was, is) {
        (
            Event::Call {
                callee: a, args: x, ..
            },
            Event::Call {
                callee: b, args: y, ..
            },
        ) => match x.iter().zip(y).find(|(p, q)| p != q) {
            _ if a != b => "another callee",
            _ if x.len() != y.len() => "a call of other cells",
            Some((p, q)) if low(p, q) => "the upper half of an argument",
            Some(_) => "an argument",
            None => "what a callee can see of the frame",
        },
        (
            Event::Store {
                addr: a,
                bytes: m,
                value: v,
            },
            Event::Store {
                addr: b,
                bytes: n,
                value: w,
            },
        ) => match (a == b, m == n) {
            (false, _) => "a store elsewhere",
            (true, false) => "a store of other bytes",
            (true, true) if low(v, w) => "the upper half of a stored value",
            (true, true) => "a stored value",
        },
        (Event::Return(x), Event::Return(y)) if x.len() != y.len() => "a return of other cells",
        (Event::Return(x), Event::Return(y)) => match x.iter().zip(y).all(|(p, q)| low(p, q)) {
            true => "the upper half of a returned value",
            false => "a returned value",
        },
        (
            Event::Bound {
                object: a,
                target: x,
                ..
            },
            Event::Bound {
                object: b,
                target: y,
                ..
            },
        ) => match (a == b, x == y) {
            (false, _) => "another delegate shown",
            (true, false) => "a delegate bound to another target",
            (true, true) => "a delegate bound to another function",
        },
        (Event::Filled { array: a, .. }, Event::Filled { array: b, .. }) if a != b => {
            "another array shown"
        }
        (Event::Filled { .. }, Event::Filled { .. }) => "an array shown with other elements",
        _ => "another kind of event",
    }
}

/// Whether two runs did the same, as far as both went.
pub(crate) fn same(was: &Run, is: &Run) -> Result<(), String> {
    let shared = was.events.len().min(is.events.len());
    for n in 0..shared {
        if was.events[n] != is.events[n] {
            return Err(format!(
                "event {n}, {}: {:X?} became {:X?}",
                differing(&was.events[n], &is.events[n]),
                was.events[n],
                is.events[n]
            ));
        }
    }
    if !was.cut && !is.cut && was.events.len() != is.events.len() {
        return Err(format!(
            "{} event(s) became {}",
            was.events.len(),
            is.events.len()
        ));
    }
    Ok(())
}

/// The seeds each function is run on.
pub(crate) const SEEDS: u64 = 4;

/// What checking one function came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Checked {
    /// The function held something the oracle does not run: nothing was compared.
    pub skipped: bool,
    /// The inputs every form of the function was run on: the seeds, and those chosen to turn a test.
    pub seeds: u32,
    /// The blocks of the form read that an input entered, and the blocks it has.
    // ⚠ A statement no input reaches is compared by nothing.
    pub reached: u32,
    pub blocks: u32,
    /// The blocks entered first by an input of each kind, at the place of the kind in [`Turned::ALL`].
    pub entered: [u32; Turned::ALL.len()],
    /// The blocks no input entered, by what stands before each, at its place in [`inputs::LEFT`].
    pub left: [u32; inputs::LEFT.len()],
    /// The parameter cells the function's signature states 32 bits of that were held to their low halves.
    pub stated_low: u32,
    /// Whether turning the upper half of one of them over changed what the function does.
    // ⚠ Counted and failed by nothing: such a kind may be one every caller's code keeps, which no
    // run of this function says.
    pub read_high: bool,
}

/// Runs a function as it was read and after the passes, by the four first and then by every one; `Err` names the pass whose result does otherwise.
pub(crate) fn check(f: tree::Function, names: &Names) -> Result<Checked, String> {
    let done = check_in(f.clone(), &Context::baseline(names), Limits::DEFAULT)?;
    let every = Context::new(names, Project::empty(), Options::default());
    check_in(f, &every, Limits::DEFAULT)?;
    Ok(done)
}

/// [`check_blocks`] of a function in the structured form, as a listing reads.
pub(crate) fn check_in(
    f: tree::Function,
    cx: &Context<'_>,
    limits: Limits,
) -> Result<Checked, String> {
    if f.head.incomplete.is_some() {
        return Ok(Checked {
            skipped: true,
            ..Checked::default()
        });
    }
    let read = cfg::lower(f).map_err(|e| format!("does not lower: {e}"))?;
    check_blocks(&read, cx, limits)
}

/// `run` with the one cell it returns, where it returns one, as whether that is zero, and with no call's view of the frame: what is held of a result proved only ever tested.
// ⚠ A callee is taken to see every local from one whose address it was given up to the next one
// cell wide, which says nothing of whether it reads them: what it sees is left out.
fn tested(run: &Run) -> Run {
    let mut run = run.clone();
    for event in &mut run.events {
        match event {
            Event::Return(cells) => {
                if let [cell] = cells.as_mut_slice() {
                    *cell = u64::from(*cell != 0);
                }
            }
            Event::Call { seen, .. } => *seen = 0,
            Event::Store { .. }
            | Event::Unreachable
            | Event::Bound { .. }
            | Event::Filled { .. } => {}
        }
    }
    run
}

/// Whether `f` calls a native the project proves only ever tested for zero.
fn calls_a_truth(f: &cfg::Function, project: &Project) -> bool {
    if project.native_truths.is_empty() {
        return false;
    }
    let mut found = false;
    let mut look = |top: &Expr| {
        top.walk(&mut |e| {
            if let Expr::Call { callee, .. } = e {
                found |= native_key(callee).is_some_and(|key| project.native_truths.contains(&key));
            }
        });
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            stmt.each_expr(&mut look);
        }
        if let Some(e) = block.term.expr() {
            look(e);
        }
    }
    found
}

/// Holds what the project proves of `read`, and of what it calls and hands its cells to, to the runs `was` made of it and to runs that make up what each proof asks; `Some` names the kind of the first proof the code denies, of [`PROOFS`], and what was seen.
// ⚠ As far as the inputs go, and through the code of the function read alone: a proof is held
// in every function the suites read, each holding its own part. Not held: what a delegate's
// target is handed, and a `bool` field written with a variable or a load (`fields_written`).
fn proofs_held(
    read: &cfg::Function,
    was: &[(Input, Run)],
    limits: Limits,
    project: &Project,
    singles: &BTreeSet<u32>,
) -> Option<String> {
    // The objects the function made, and where each went: a field, a parameter, its result.
    for (input, run) in was {
        if let Some((what, why)) = &run.proof {
            return Some(format!("{what}, {input}: {why}"));
        }
    }
    // A call through a slot yields what every function of the slot's line is said to return.
    let own = FunctionKey::new(read.head.program, read.head.at);
    if let Some(kind) = project.slot_results.get(&own) {
        for (input, run) in was {
            let one = run.events.iter().find_map(|event| match event {
                Event::Return(cells) if cells.len() == 1 => cells.first().copied(),
                _ => None,
            });
            let off = |cell: &u64| widened(kind, *cell) != *cell && !run.unstated.contains(cell);
            if let Some(cell) = one.filter(off) {
                return Some(format!(
                    "slot result, {input}: {cell:X} is returned, where the project says every function of the slot's line returns a {kind:?}"
                ));
            }
        }
    }
    // ⚠ The result of such a native that the function returns is held as a truth: whether every
    // caller only tests the function's result is the project's, and no run of this function says it.
    if calls_a_truth(read, project) {
        for (input, run) in was {
            let is = run_with(read, input, &[], limits, project, singles, Proving::Truths);
            if is.unsupported.is_some() {
                continue;
            }
            if let Err(why) = same(&tested(run), &tested(&is)) {
                return Some(format!(
                    "native truth, {input}: a native the project proves only ever tested for zero is read for more: {why}"
                ));
            }
        }
    }
    if !pointers_of(read, project).0.is_empty() {
        for (input, _) in was {
            let run = run_with(
                read,
                input,
                &[],
                limits,
                project,
                singles,
                Proving::Addresses,
            );
            if run.unsupported.is_some() {
                continue;
            }
            if let Some((what, why)) = run.proof {
                return Some(format!("{what}, {input}: {why}"));
            }
        }
    }
    None
}

/// The parameter cells of `f` its signature states a 32-bit kind of and no caller is proved to widen: what the function does is held to their low halves alone.
fn stated_low(f: &cfg::Function, project: &Project) -> Vec<u32> {
    let own = FunctionKey::new(f.head.program, f.head.at);
    let Some(signature) = project.signatures.get(&own) else {
        return Vec::new();
    };
    let widened = project.widened.get(&own);
    let mut cells = Vec::new();
    let mut at = 0u32;
    for param in &signature.params {
        let narrow = matches!(param.kind, Kind::I32 | Kind::U32 | Kind::F32);
        let caller = widened.is_some_and(|widened| widened.contains(&at));
        if param.cells == 1 && narrow && !caller {
            cells.push(at);
        }
        at = at.saturating_add(param.cells);
    }
    // A signature of other cells than the function takes is another function's.
    match at == f.head.params {
        true => cells,
        false => Vec::new(),
    }
}

/// `input` with the upper half of each parameter cell of `cells` turned over.
fn upper_turned(input: &Input, cells: &[u32]) -> Input {
    let seed = mix(input.seed);
    let mut turned = input.clone();
    for cell in cells {
        let h = mix2(seed, PARAMS + 8 * u64::from(*cell));
        let was = input.chosen.get(&h).copied().unwrap_or_else(|| made(h));
        turned.chosen.insert(h, plain(was ^ 0x5A5A_5A5A_0000_0000));
    }
    turned
}

/// `run` with only the low half of each cell handed to a call.
// ⚠ A parameter of 32 bits handed on whole is read by the callee for what the callee reads: the
// low half here, and the callee's own check for the rest.
fn handed_low(run: &Run) -> Run {
    let mut run = run.clone();
    for event in &mut run.events {
        if let Event::Call { args, .. } = event {
            for arg in args.iter_mut() {
                *arg &= 0xFFFF_FFFF;
            }
        }
    }
    run
}

/// The first parameter cell `stated_low` gives of `read` whose upper half changes what the function does on an input of `was`, and how.
// ⚠ Every such cell is turned over at once, so a run that differs names the first of them and
// not the one that differs; a store or a return of the cell whole, a test of all its bits and
// its address handed out all differ.
fn read_high(
    read: &cfg::Function,
    was: &[(Input, Run)],
    limits: Limits,
    project: &Project,
    singles: &BTreeSet<u32>,
) -> Option<String> {
    let cells = stated_low(read, project);
    let first = cells.first()?;
    for (input, run) in was {
        let turned = upper_turned(input, &cells);
        let is = run_with(
            read,
            &turned,
            &[],
            limits,
            project,
            singles,
            Proving::Nothing,
        );
        if is.unsupported.is_some() || run.unsupported.is_some() {
            continue;
        }
        if let Err(why) = same(&handed_low(run), &handed_low(&is)) {
            return Some(format!(
                "parameter cell {first} or another the signature states 32 bits, {input}: {why}"
            ));
        }
    }
    None
}

/// Runs a function's blocks as a front end made them and after the passes `cx` asks; `Err` names the pass that makes the runs differ once it is switched on after those before it.
// ⚠ The way back from a source construct is `cfg::lower`, which writes each as the statements
// it holds: a construct made wrongly differs here like any other rewrite.
pub(crate) fn check_blocks(
    read: &cfg::Function,
    cx: &Context<'_>,
    limits: Limits,
) -> Result<Checked, String> {
    // The inputs are chosen on the form read, once: every other form is run on exactly those.
    // ⚠ The passes take an address handed out to stop before a local the form read proves one
    // cell wide (`escape`), so both runs are made on that reach: the passes are never narrower.
    let singles = match cx.options.on(Pass::Escape) && read.head.incomplete.is_none() {
        true => passes::values::single_locals(read),
        false => BTreeSet::new(),
    };
    let singles = &singles;
    let chosen = inputs::choose(&[read], limits, cx.project, singles, None)?;
    let Some(chosen) = chosen else {
        return Ok(Checked {
            skipped: true,
            ..Checked::default()
        });
    };
    let reached = chosen.reached.first().cloned().unwrap_or_default();
    let (entered, left) = (chosen.entered, inputs::left(read, &reached));
    let runs = chosen.kept.into_iter();
    let was: Vec<(Input, Run)> = runs
        .filter_map(|(input, mut runs)| Some((input, runs.pop()?)))
        .collect();
    let mut checked = Checked {
        skipped: was.iter().any(|(_, run)| run.unsupported.is_some()),
        seeds: was.len() as u32,
        reached: reached.iter().filter(|entered| **entered).count() as u32,
        blocks: reached.len() as u32,
        entered,
        left,
        ..Checked::default()
    };
    if checked.skipped {
        return Ok(checked);
    }
    // ⚠ A parameter the project proves an `int` is made up as one, so each call of such a
    // function is held to what its arguments are: a proof that is wrong is found here.
    let handed = |(input, run): &(Input, Run)| Some((input.clone(), run.unwidened?));
    if let Some((input, (key, cell, value))) = was.iter().find_map(handed) {
        return Err(format!(
            "signature, {input}: a parameter the project proves an int is handed another cell: cell {cell} of func_{:06X} of program {:08X} is handed {value:#X}",
            key.at(), key.program()
        ));
    }
    // ⚠ A callee's result is made up as its signature says it widens, so the signature of this
    // function is held to what its own code returned: a proof that is wrong is found here.
    let own = FunctionKey::new(read.head.program, read.head.at);
    if let Some(stated) = cx.project.signatures.get(&own) {
        for (input, run) in &was {
            let one = run.events.iter().find_map(|event| match event {
                Event::Return(cells) if cells.len() == 1 => cells.first().copied(),
                _ => None,
            });
            let told = |cell: &u64| widened(&stated.result, *cell) == *cell;
            if let Some(cell) = one.filter(|cell| !told(cell) && !run.unstated.contains(cell)) {
                let kind = &stated.result;
                return Err(format!(
                    "signature, {input}: {cell:X} is returned, and is no {kind:?}"
                ));
            }
        }
    }
    if let Some(why) = proofs_held(read, &was, limits, cx.project, singles) {
        return Err(why);
    }
    checked.stated_low = stated_low(read, cx.project).len() as u32;
    checked.read_high = read_high(read, &was, limits, cx.project, singles).is_some();
    // `Err` where a run differs, `Ok(false)` where the passes left what the oracle does not run.
    let holds = |options: Options| -> Result<bool, String> {
        let cx = Context::new(cx.names, cx.project, options);
        let mut done = super::blocks_in(read.clone(), &cx, &mut Stats::default());
        // A void function returns by running off its end, which the blocks must say.
        if done.head.returns == Returns::Void {
            done.body.push(tree::Stmt::Return(None));
        }
        let back = cfg::lower(done).map_err(|e| format!("does not lower: {e}"))?;
        for (input, was) in &was {
            let is = run_on(&back, input, &[], limits, cx.project, singles);
            // A chosen input enters what no seed did: where the oracle does not run what the
            // passes left there, the seeds still say what they said.
            if is.unsupported.is_some() && !input.chosen.is_empty() {
                continue;
            }
            if is.unsupported.is_some() {
                return Ok(false);
            }
            same(was, &is).map_err(|why| format!("{input}: {why}"))?;
        }
        Ok(true)
    };
    if let Ok(ran) = holds(cx.options) {
        checked.skipped = !ran;
        return Ok(checked);
    }
    // The passes switched on one after another, in their order: the first set that differs
    // ends in the pass to read. With none on, the blocks only go to labels and jumps and back.
    let mut some = Options {
        level: cx.options.level,
        ..Options::at(Level::Lifted)
    };
    holds(some).map_err(|why| format!("no pass, {why}"))?;
    for pass in cx.options.passes.iter() {
        some = some.with(pass);
        holds(some).map_err(|why| format!("{}, {why}", pass.name()))?;
    }
    Err("the passes do not give the same result twice".to_owned())
}

/// What holding two forms of one function against each other came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Agreed {
    /// Either form holds what the oracle does not run: nothing was compared.
    pub skipped: bool,
    /// Every block of both forms was entered by an input.
    // ⚠ Without it the two do the same only as far as the inputs went: a block none entered is compared by nothing.
    pub whole: bool,
}

/// Whether two forms of one function do the same on every input, with the signatures of `project`; more seeds are tried while one enters a block of either form that none had, and then inputs chosen to turn a test of either.
pub(crate) fn agree(
    a: &cfg::Function,
    b: &cfg::Function,
    limits: Limits,
    project: &Project,
) -> Result<Agreed, String> {
    let mut held = |input: &Input, runs: &[Run]| match runs {
        [was, is] => same(was, is).map_err(|why| format!("{input}: {why}")),
        _ => Ok(()),
    };
    let chosen = inputs::choose(&[a, b], limits, project, &BTreeSet::new(), Some(&mut held))?;
    Ok(match chosen {
        Some(chosen) => Agreed {
            skipped: false,
            whole: chosen.reached.iter().flatten().all(|entered| *entered),
        },
        None => Agreed {
            skipped: true,
            whole: false,
        },
    })
}

/// Checks every function of a listing written by hand.
fn checked(text: &str) -> Result<(), String> {
    let listing = Listing::open(text).map_err(|e| e.to_string())?;
    for f in listing.functions() {
        let f = f.map_err(|e| e.to_string())?;
        let name = f.head.name.clone();
        let done = check(f, &Names::default()).map_err(|why| format!("{name}: {why}"))?;
        if done.skipped {
            return Err(format!("{name}: the oracle does not run it"));
        }
    }
    Ok(())
}

/// A listing of one function of two parameters and eight locals, written by hand, with natives to call.
const FRAME: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000010)]
    public static VmValue func_000010(VmValue arg0, VmValue arg1) // 0x000010
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[8];
        VmValue v_000010_0 = default; VmValue v_000018_1 = default; VmValue v_000020_2 = default;
        VmValues v_000028_3 = null!; VmValues v_000030_4 = null!;
        VmValue stack_000040_0 = default; VmValue stack_000040_1 = default; VmValue stack_000050_0 = default;
        BODY
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Builtins
    {
        public static class System
        {
            public static class Delegate
            {
                public static void Ctor(VmValue p0, VmValue p1, VmValue p2) => Vm.Builtin(2, 0, 0, p0, p1, p2);
            }
            public static class Guid
            {
                public static VmValue op_Equality(VmValue p0, VmValue p1, VmValue p2, VmValue p3) => Vm.Builtin(3, 1, 1, p0, p1, p2, p3)[0];
            }
        }
    }
    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static VmValues PAIR() => Vm.Native(0x0000000000000002UL, 0x00000002U, 2);
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
            public static void USE2(VmValue p0, VmValue p1) => Vm.Native(0x0000000000000004UL, 0x00000004U, 0, p0, p1);
        }
    }
    public static class Operations
    {
        public static VmValue clamp_f32(VmValue p0, VmValue p1, VmValue p2) => Vm.Intrinsic("clamp_f32", 1, p0, p1, p2)[0];
        public static void array_set_u32(VmValue p0, VmValue p1, VmValue p2) => Vm.Intrinsic("array_set_u32", 0, p0, p1, p2);
        public static VmValue array_get_u32(VmValue p0, VmValue p1) => Vm.Intrinsic("array_get_u32", 1, p0, p1)[0];
        public static VmValue array_element_address(VmValue p0, VmValue p1) => Vm.Intrinsic("array_element_address", 1, p0, p1)[0];
        public static VmValue array_length(VmValue p0) => Vm.Intrinsic("array_length", 1, p0)[0];
        public static VmValue NewArray_type_00000000000000E2(VmValue p0) => Vm.NewArray(new VmType("type_00000000000000E2", 4, 0x00000045U, 0x00000000U), p0);
    }
}
"#;

/// The readable source of the function that holds `body`, which the passes must also keep the doings of.
fn source(body: &str) -> String {
    holds(body);
    let done = super::decompile(&FRAME.replace("BODY", body), &Names::default());
    done.expect("the listing decompiles").text
}

/// Asserts that the source of `body` holds each of `with` and none of `without`.
fn reads(body: &str, with: &[&str], without: &[&str]) {
    let text = source(body);
    for wanted in with {
        assert!(text.contains(wanted), "no `{wanted}` in:\n{text}");
    }
    for unwanted in without {
        assert!(!text.contains(unwanted), "`{unwanted}` in:\n{text}");
    }
}

fn holds(body: &str) {
    if let Err(why) = checked(&FRAME.replace("BODY", body)) {
        panic!("{why}\nin:\n{body}");
    }
}

fn function(body: &str) -> cfg::Function {
    let text = FRAME.replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let f = listing.functions().next().expect("a function");
    cfg::lower(f.expect("the function reads")).expect("the function lowers")
}

fn differ(was: &str, is: &str) -> bool {
    let (was, is) = (function(was), function(is));
    (0..SEEDS).any(|seed| same(&run(&was, seed), &run(&is, seed)).is_err())
}

#[test]
fn the_oracle_tells_two_orders_of_calls_apart() {
    assert!(differ(
        "v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE(p1); return v_000010_0;",
        "Native.DEMO.USE(p1); v_000010_0 = Native.DEMO.GET(p0); return v_000010_0;",
    ));
    assert!(!differ(
        "v_000010_0 = Native.DEMO.GET(p0); return v_000010_0;",
        "return Native.DEMO.GET(p0);",
    ));
}

#[test]
fn the_oracle_sees_a_load_moved_past_a_call_and_past_a_store() {
    assert!(differ(
        "v_000010_0 = load_u64(p0, 0x10); Native.DEMO.USE(p1); return v_000010_0;",
        "Native.DEMO.USE(p1); v_000010_0 = load_u64(p0, 0x10); return v_000010_0;",
    ));
    assert!(differ(
        "v_000010_0 = load_u64(p0, 0x10); store_u64(p0, 0x10, 5UL); return v_000010_0;",
        "store_u64(p0, 0x10, 5UL); v_000010_0 = load_u64(p0, 0x10); return v_000010_0;",
    ));
}

#[test]
fn the_oracle_lets_a_callee_read_and_write_a_local_whose_address_it_was_given() {
    // The callee reads the cell: assigning it after the call is another program.
    assert!(differ(
        "local_3 = 7; Native.DEMO.USE(Vm.Address(locals, 3)); return 0;",
        "Native.DEMO.USE(Vm.Address(locals, 3)); local_3 = 7; return 0;",
    ));
    // The callee writes the cell, and the one after it: a read before the call is not a read after it.
    assert!(differ(
        "local_4 = 7; Native.DEMO.USE(Vm.Address(locals, 3)); return local_4;",
        "local_4 = 7; v_000010_0 = local_4; Native.DEMO.USE(Vm.Address(locals, 3)); return v_000010_0;",
    ));
    // The cell before it is out of the callee's reach.
    assert!(!differ(
        "local_2 = 7; Native.DEMO.USE(Vm.Address(locals, 3)); return local_2;",
        "local_2 = 7; v_000010_0 = local_2; Native.DEMO.USE(Vm.Address(locals, 3)); return v_000010_0;",
    ));
}

#[test]
fn a_temporary_handed_out_is_known_by_where_it_went_and_not_by_its_name() {
    // Two forms of one function that name the temporary apart do the same.
    let named = |v: &str| {
        format!("{v} = zero_slots(2); Native.DEMO.USE(Vm.Address({v}, 0)); return {v}[0];")
    };
    assert!(!differ(&named("v_000028_3"), &named("v_000030_4")));
    // Two temporaries handed out in the other order are still told apart by what comes back.
    let both = |a: &str, b: &str| {
        format!("v_000028_3 = zero_slots(2); v_000030_4 = zero_slots(2); Native.DEMO.USE2(Vm.Address({a}, 0), Vm.Address({b}, 0)); return v_000028_3[0];")
    };
    assert!(differ(
        &both("v_000028_3", "v_000030_4"),
        &both("v_000030_4", "v_000028_3")
    ));
}

#[test]
fn the_oracle_tells_a_narrow_store_from_a_whole_one() {
    assert!(differ(
        "local_1 = p0; store_i32(Vm.Address(locals, 1), 0x0, 5); return local_1;",
        "local_1 = p0; local_1 = 5; return local_1;",
    ));
}

#[test]
fn the_passes_keep_what_these_functions_do() {
    // Temporaries, a join, a loop with a step, a switch, a value of two cells and an out buffer.
    for body in [
        "v_000010_0 = Native.DEMO.GET(p0); v_000018_1 = load_i32(p1, 0x10); Native.DEMO.USE2(v_000018_1, v_000010_0); return v_000010_0;",
        "if (((as_u32(p0) == 0))) { stack_000040_0 = Native.DEMO.GET(p1); } else { stack_000040_0 = 7; } local_2 = stack_000040_0; Native.DEMO.USE(local_2); return local_2;",
        "local_1 = 0; while (Truth(true)) { if (((as_i32(local_1) >= as_i32(p0)))) { break; } else { } Native.DEMO.USE(local_1); local_1++; } return local_1;",
        "switch (as_i32(((as_i32(p0) - 3)))) { case 0: Native.DEMO.USE(1); break; case 1: Native.DEMO.USE(2); break; case 2: return 5; default: break; } return p1;",
        "v_000028_3 = Native.DEMO.PAIR(); local_4 = v_000028_3[0]; local_5 = v_000028_3[1]; Native.DEMO.USE2(local_4, local_5); return local_5;",
        "v_000028_3 = zero_slots(2); Native.DEMO.USE(Vm.Address(v_000028_3, 0)); local_1 = v_000028_3[1]; Native.DEMO.USE(local_1); return v_000028_3[0];",
        "v_000028_3 = zero_slots(1); store_i32(Vm.Address(v_000028_3, 0), 0x0, p0); Native.DEMO.USE(v_000028_3[0]); return 0;",
        "local_3 = load_u64(p0, 0x8); store_i32(local_3, 0x10, ((as_i32(load_i32(local_3, 0x10)) + as_i32(1)))); Native.DEMO.USE(Vm.Address(locals, 3)); return local_3;",
    ] {
        holds(body);
    }
}

#[test]
fn a_local_given_a_temporarys_reads_is_not_then_counted_by_its_old_reads() {
    // `local_0` takes the value and the read of the temporary; counted by the reads it had
    // before, it would look read in this block alone and be renamed away under the `return`.
    holds(
        "v_000010_0 = Native.DEMO.GET(p0); local_0 = v_000010_0; local_1 = v_000010_0;          if (((as_i32(local_0) == as_i32(3)))) { local_1 = 1; } else { }          Native.DEMO.USE(local_1); return local_0;",
    );
}

#[test]
fn a_local_only_ever_cleared_is_zero_where_it_is_read() {
    reads(
        "zero_bytes(Vm.Address(locals, 1), 4); Native.DEMO.USE(local_1); return 0;",
        &["    DEMO.USE(0);"],
        &["zero_bytes", "local_1"],
    );
    // Assigned something else on one path, it is a variable.
    reads(
        "zero_bytes(Vm.Address(locals, 1), 4); if (((as_u32(p0) != 0))) { local_1 = p1; } else { } Native.DEMO.USE(local_1); return 0;",
        &["DEMO.USE(local_1);"],
        &[],
    );
    // Its address handed to a call, the callee may have written it.
    reads(
        "zero_bytes(Vm.Address(locals, 1), 4); Native.DEMO.USE(Vm.Address(locals, 1)); Native.DEMO.USE(local_1); return 0;",
        &["DEMO.USE(&local_1);", "DEMO.USE(local_1);"],
        &[],
    );
}

#[test]
fn a_test_of_constants_goes_one_way() {
    reads(
        "local_1 = 1; if (((as_u32(local_1) == 0))) { Native.DEMO.USE(1); } else { Native.DEMO.USE(2); } return 0;",
        &["    DEMO.USE(2);"],
        &["DEMO.USE(1)", "if ("],
    );
    reads(
        "if (((as_u32(p0) == 0))) { Native.DEMO.USE(1); } else { Native.DEMO.USE(2); } return 0;",
        &["if (", "DEMO.USE(1);", "DEMO.USE(2);"],
        &[],
    );
}

#[test]
fn a_clear_of_whole_cells_makes_one_value_of_the_locals_it_clears() {
    reads(
        "zero_bytes(Vm.Address(locals, 2), 16); store_i32(Vm.Address(locals, 2), 0x8, p0); Native.DEMO.USE(Vm.Address(locals, 2)); return 0;",
        &["var[2] local_2", "local_2 = default;", "local_2.f_8 = ", "DEMO.USE(&local_2);"],
        &["zero_bytes"],
    );
    // One of the locals named apart, the clear stays the clear of cells it is.
    reads(
        "zero_bytes(Vm.Address(locals, 2), 16); local_3 = p0; Native.DEMO.USE2(local_2, local_3); return 0;",
        &["zero_bytes(&local_2, 16);"],
        &["var[2]"],
    );
}

#[test]
fn an_address_a_local_only_loads_and_stores_through_reaches_nothing_else() {
    // `local_1` holds the address of `local_0` and is only stored through: the store is one of
    // `local_0`, and `local_4` is out of every pointer's reach.
    reads(
        "local_1 = Vm.Address(locals, 0); store_i32(local_1, 0x0, p0); local_4 = Native.DEMO.GET(p1); Native.DEMO.USE2(local_4, local_0); return 0;",
        &["DEMO.USE2(DEMO.GET(p1), local_0);"],
        &["local_1", "local_4"],
    );
    // Handed to a call, the address reaches every local from `local_0` on.
    reads(
        "local_1 = Vm.Address(locals, 0); Native.DEMO.USE(local_1); local_4 = Native.DEMO.GET(p1); Native.DEMO.USE2(local_4, local_0); return 0;",
        &["var get = DEMO.GET(p1);", "DEMO.USE2(get, local_0);"],
        &[],
    );
    // A holder above an address that escapes can be read by the callee, and what it holds
    // escapes with it: a call may write `local_3`, so the read of it stays before the call.
    reads(
        "local_5 = Vm.Address(locals, 3); local_3 = 7; Native.DEMO.USE(Vm.Address(locals, 4)); v_000010_0 = ((as_i32(local_3) + as_i32(1))); Native.DEMO.USE(p0); Native.DEMO.USE(v_000010_0); return 0;",
        &["local_3 + 1;\n    DEMO.USE(p0);"],
        &[],
    );
    // A store through the holder writes the local it holds the address of: a read of that local
    // does not move past it.
    holds(
        "local_1 = Vm.Address(locals, 0); local_0 = 5; v_000010_0 = ((as_i32(local_0) + as_i32(1))); store_i32(local_1, 0x0, p0); store_i32(local_1, 0x4, p1); Native.DEMO.USE(v_000010_0); return local_0;",
    );
}

#[test]
fn an_object_made_and_constructed_side_by_side_is_one_construction() {
    let made =
        "v_000010_0 = Vm.NewObject(new VmType(\"System.Delegate\", 48, 0x80000002U, 0x000C2000U));";
    let ctor = "Builtins.System.Delegate.Ctor(v_000010_0, p0, Vm.Function(0x00000001U, 0x000010));";
    reads(
        &format!("{made} {ctor} Native.DEMO.USE2(v_000010_0, v_000010_0); return 0;"),
        &[" = new System.Delegate(p0, &func_000010);"],
        &["Delegate.Ctor("],
    );
    // With a call between the two, the object is in a callee's hands before it is constructed.
    reads(
        &format!(
            "{made} Native.DEMO.USE(v_000010_0); {ctor} Native.DEMO.USE(v_000010_0); return 0;"
        ),
        &[" = new System.Delegate();", "System.Delegate.Ctor("],
        &[],
    );
}

#[test]
fn the_equality_of_two_values_of_several_cells_is_written_with_its_sign() {
    let pairs = "v_000028_3 = Native.DEMO.PAIR(); local_1 = v_000028_3[0]; local_2 = v_000028_3[1]; v_000030_4 = Native.DEMO.PAIR(); local_3 = v_000030_4[0]; local_4 = v_000030_4[1];";
    let equal = "Builtins.System.Guid.op_Equality(local_1, local_2, local_3, local_4)";
    reads(
        &format!(
            "{pairs} if (((as_u32({equal}) == 0))) {{ Native.DEMO.USE(1); }} else {{ }} return 0;"
        ),
        &["if (DEMO.PAIR() != DEMO.PAIR())"],
        &["op_Equality"],
    );
    // Four cells that are no two values stay the call they are.
    reads(
        "if (((as_u32(Builtins.System.Guid.op_Equality(p0, p1, p0, p1)) != 0))) { Native.DEMO.USE(1); } else { } return 0;",
        &["System.Guid.op_Equality(p0, p1, p0, p1)"],
        &[],
    );
}

#[test]
fn a_cell_that_is_a_negative_int_widened_reads_as_that_int() {
    reads(
        "Native.DEMO.USE(0xFFFFFFFF8E7B3F2C); Native.DEMO.USE(0xFFFFFFFFFFFFFFFE); Native.DEMO.USE(0x1FFFFFFFF); return 0;",
        &["DEMO.USE((int)0x8E7B3F2C);", "DEMO.USE(0x1FFFFFFFF);"],
        &["0xFFFFFFFF8E7B3F2C"],
    );
}

#[test]
fn a_float_an_intrinsic_yields_is_stored_and_read_with_no_cast() {
    reads(
        "store_i32(p0, 0x10, Operations.clamp_f32(load_i32(p0, 0x14), 0, 1.0f)); return 0;",
        &["p0->f_10 = clamp_f32("],
        &["(int)clamp_f32", "(float)clamp_f32"],
    );
}

#[test]
fn a_long_chain_of_tests_is_written_one_test_a_line() {
    let test = |n: u32| format!("((as_i32(load_i32(p0, 0x10)) == as_i32({n})))");
    let chain: Vec<String> = (1..=7).map(test).collect();
    reads(
        &format!(
            "if ({}) {{ Native.DEMO.USE(1); }} else {{ }} return 0;",
            chain.join(" || ")
        ),
        &[
            "    if ((int)p0->f_10 == 1\n        || (int)p0->f_10 == 2\n",
            "        || (int)p0->f_10 == 7)\n",
        ],
        &[],
    );
    // A short one stays on its line.
    reads(
        "if (((as_i32(p0) == as_i32(1))) || ((as_i32(p0) == as_i32(2)))) { Native.DEMO.USE(1); } else { } return 0;",
        &["    if (p0 == 1 || p0 == 2)\n"],
        &[],
    );
}

#[test]
fn tests_of_different_bits_of_one_variable_are_no_one_switch() {
    let arm = |test: &str, n: u32, rest: &str| {
        format!("if ((({test} == as_i32({n})))) {{ Native.DEMO.USE({n}); }} else {{ {rest} }}")
    };
    // One of the four reads a byte of the variable: a switch on the variable would test it wrong.
    let mixed = arm(
        "as_i32(p0)",
        1,
        &arm(
            "as_i32(as_u8(p0))",
            2,
            &arm("as_i32(p0)", 3, &arm("as_i32(p0)", 4, "")),
        ),
    );
    reads(&format!("{mixed} return 0;"), &["p0 == 2"], &["switch"]);
    let same = arm(
        "as_i32(p0)",
        1,
        &arm(
            "as_i32(p0)",
            2,
            &arm("as_i32(p0)", 3, &arm("as_i32(p0)", 4, "")),
        ),
    );
    reads(
        &format!("{same} return 0;"),
        &["switch (p0)", "case 4:"],
        &[],
    );
}

#[test]
fn a_switch_on_a_cut_difference_keeps_its_difference() {
    // `(byte)(p0 - 3)` is no `p0` with three added to each case: the cut comes after the difference.
    reads(
        "switch (as_i32(as_u8(((as_i32(p0) - as_i32(3)))))) { case 0: Native.DEMO.USE(1); break; case 1: Native.DEMO.USE(2); break; case 2: Native.DEMO.USE(3); break; default: break; } return 0;",
        &["- 3", "case 0:"],
        &["case 5:"],
    );
    reads(
        "switch (as_i32(((as_i32(p0) - as_i32(3))))) { case 0: Native.DEMO.USE(1); break; case 1: Native.DEMO.USE(2); break; case 2: Native.DEMO.USE(3); break; default: break; } return 0;",
        &["switch (p0)", "case 5:"],
        &["- 3"],
    );
}

#[test]
fn a_group_that_holds_a_whole_value_is_not_said_to_be_as_wide_as_its_items() {
    // Two items, three cells: the count of items is no width.
    reads(
        "v_000028_3 = Native.DEMO.PAIR(); v_000030_4 = new VmValues(v_000028_3[0], v_000028_3[1], p0); Native.DEMO.USE(Vm.Address(v_000030_4, 0)); return 0;",
        &["var[] v_000030_4 = "],
        &["var[2] v_000030_4"],
    );
}

#[test]
fn whole_cells_loaded_and_stored_are_a_field_as_wide() {
    reads(
        "v_000028_3 = load_bytes(p0, 0x20, 16); store_bytes(p1, 0x8, 16, new VmValues(v_000028_3[0], v_000028_3[1])); return 0;",
        &["    p1->f_8 = (var[2])p0->f_20;"],
        &["load_bytes", "store_bytes"],
    );
    // Twelve bytes are no whole cells: the store says how many it writes.
    reads(
        "store_bytes(p1, 0x8, 12, new VmValues(p0, p1)); return 0;",
        &["store_bytes(p1, 0x8, 12, { p0, p1 });"],
        &[],
    );
}

#[test]
fn a_copy_of_a_whole_value_reads_as_the_value_it_copies() {
    reads(
        "v_000028_3 = Native.DEMO.PAIR(); local_4 = v_000028_3[0]; local_5 = v_000028_3[1]; local_6 = local_4; local_7 = local_5; Native.DEMO.USE2(local_6, local_7); Native.DEMO.USE2(local_4, local_5); return 0;",
        &["var[2] pair = DEMO.PAIR();", "DEMO.USE2(pair);\n    DEMO.USE2(pair);"],
        &["local_6"],
    );
}

#[test]
fn a_value_of_a_billion_cells_is_not_made() {
    // The count is the listing's word: the oracle records that it did not run, and sizes nothing.
    let f = function("v_000028_3 = zero_slots(4000000000); return 0;");
    assert!(run(&f, 0).unsupported.is_some());
    let small = function("v_000028_3 = zero_slots(2); return 0;");
    assert!(run(&small, 0).unsupported.is_none());
}

#[test]
fn a_run_marks_the_blocks_it_enters() {
    let f = function(
        "if (((as_u32(p0) == 0))) { Native.DEMO.USE(1); } else { Native.DEMO.USE(2); } return 0;",
    );
    // One arm of the two is left out by any one run, and so by what that run compares.
    let entered = |seed| run(&f, seed).reached.iter().filter(|e| **e).count();
    assert_eq!(entered(0) + 1, f.cfg.blocks.len());
    let checked = check_blocks(&f, &Context::baseline(&Names::default()), Limits::DEFAULT);
    let checked = checked.expect("the passes keep it");
    assert_eq!(checked.blocks as usize, f.cfg.blocks.len());
    assert!(checked.reached >= entered(0) as u32 && checked.reached <= checked.blocks);
    assert_eq!(u64::from(checked.seeds), SEEDS);
}

#[test]
fn a_parameter_that_is_one_value_of_two_cells_is_passed_whole() {
    let mut f = function("Native.DEMO.USE(p0); return 0;");
    let passed = |f: &cfg::Function| match run(f, 0).events.first() {
        Some(Event::Call { args, .. }) => args.len(),
        other => panic!("no call: {other:?}"),
    };
    assert_eq!(passed(&f), 1);
    let mut pair = VarInfo::new(Width::Cells);
    pair.kind = Kind::Value {
        ty: "type_0000000000000001".to_owned(),
        cells: 2,
    };
    f.head.vars.insert(Var::Param(0), pair);
    assert_eq!(passed(&f), 2);
}

#[test]
fn two_forms_that_differ_do_not_agree() {
    let was = function("v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE(p1); return v_000010_0;");
    let is = function("Native.DEMO.USE(p1); v_000010_0 = Native.DEMO.GET(p0); return v_000010_0;");
    let none = Project::empty();
    let all = Agreed {
        skipped: false,
        whole: true,
    };
    assert_eq!(agree(&was, &was.clone(), Limits::DEFAULT, none), Ok(all));
    assert!(agree(&was, &is, Limits::DEFAULT, none).is_err());
}

#[test]
fn a_field_of_an_object_read_as_a_local_differs_where_the_field_outlives_the_call_or_the_step() {
    // A state machine's field the next step reads: the store to it is no local's assignment.
    assert!(differ(
        "store_u64(p0, 0x18, 5UL); return 0;",
        "local_3 = 5; return 0;",
    ));
    // A callee handed the object may write the field: a read after the call is no read before it.
    assert!(differ(
        "local_3 = load_u64(p0, 0x18); Native.DEMO.USE(p0); v_000010_0 = load_u64(p0, 0x18); return v_000010_0;",
        "local_3 = load_u64(p0, 0x18); Native.DEMO.USE(p0); return local_3;",
    ));
    // Within one step and with no call between, the field stored is the field read.
    assert!(!differ(
        "store_u64(p0, 0x18, 5UL); v_000010_0 = load_u64(p0, 0x18); return v_000010_0;",
        "store_u64(p0, 0x18, 5UL); return 5;",
    ));
}

#[test]
fn a_capture_a_closure_reads_when_it_runs_keeps_every_store_in_its_place() {
    // The closure object is handed on with its field: a later store is what a later call sees.
    assert!(differ(
        "store_u64(p1, 0x10, 1UL); Native.DEMO.USE(p1); store_u64(p1, 0x10, 2UL); Native.DEMO.USE(p1); return 0;",
        "store_u64(p1, 0x10, 1UL); Native.DEMO.USE(p1); Native.DEMO.USE(p1); return 0;",
    ));
    // Nor is the last store the value the object had when it was bound.
    assert!(differ(
        "store_u64(p1, 0x10, 1UL); Native.DEMO.USE(p1); store_u64(p1, 0x10, 2UL); return 0;",
        "store_u64(p1, 0x10, 2UL); Native.DEMO.USE(p1); return 0;",
    ));
}

#[test]
fn a_slot_split_by_live_range_differs_only_where_its_address_was_handed_out() {
    // Two values one slot holds in turn are two variables where nothing but the code reaches it.
    assert!(!differ(
        "local_1 = p0; Native.DEMO.USE(local_1); local_1 = 7; Native.DEMO.USE(p1); return local_1;",
        "local_1 = p0; Native.DEMO.USE(local_1); local_0 = 7; Native.DEMO.USE(p1); return local_0;",
    ));
    // A callee given the slot's address may reach it at a later call: the later value is the slot's.
    assert!(differ(
        "Native.DEMO.USE(Vm.Address(locals, 1)); local_1 = 7; Native.DEMO.USE(p1); return local_1;",
        "Native.DEMO.USE(Vm.Address(locals, 1)); local_0 = 7; Native.DEMO.USE(p1); return local_0;",
    ));
}

#[test]
fn a_call_of_the_runtime_written_on_its_receiver_keeps_its_operands_in_order() {
    // `a.M(b)` is `M(a, b)`: a spelling that took `b` for the receiver calls it otherwise.
    assert!(differ(
        "v_000010_0 = Builtins.System.Guid.op_Equality(p0, p1, p1, p0); return v_000010_0;",
        "v_000010_0 = Builtins.System.Guid.op_Equality(p1, p0, p0, p1); return v_000010_0;",
    ));
}

/// The blocks as a body of labels and jumps, one label a block, for reading them.
/// A delegate made in `v_000010_0`, and its binding to `target` and the function at `at` of the program.
fn delegate_bound(target: &str, at: &str) -> String {
    let made =
        "v_000010_0 = Vm.NewObject(new VmType(\"System.Delegate\", 48, 0x80000002U, 0x000C2000U));";
    format!("{made} Builtins.System.Delegate.Ctor(v_000010_0, {target}, Vm.Function(0x00000001U, 0x{at}));")
}

#[test]
fn a_delegate_made_and_bound_is_seen_by_what_it_holds_where_it_first_goes() {
    let bound = delegate_bound("p0", "000010");
    // Moved past a call that cannot reach it, it is the same delegate.
    assert!(!differ(
        &format!("{bound} Native.DEMO.USE(p1); Native.DEMO.USE(v_000010_0); return 0;"),
        &format!("Native.DEMO.USE(p1); {bound} Native.DEMO.USE(v_000010_0); return 0;"),
    ));
    // Binding it writes no memory a load reads.
    assert!(!differ(
        &format!("v_000018_1 = load_u64(p1, 0x10); {bound} Native.DEMO.USE2(v_000018_1, v_000010_0); return 0;"),
        &format!("{bound} v_000018_1 = load_u64(p1, 0x10); Native.DEMO.USE2(v_000018_1, v_000010_0); return 0;"),
    ));
    // A target read past a call that may change it is another target.
    let late = delegate_bound("v_000018_1", "000010");
    assert!(differ(
        &format!("v_000018_1 = load_u64(p1, 0x10); Native.DEMO.USE(p0); {late} Native.DEMO.USE(v_000010_0); return 0;"),
        &format!("Native.DEMO.USE(p0); v_000018_1 = load_u64(p1, 0x10); {late} Native.DEMO.USE(v_000010_0); return 0;"),
    ));
    // Another target or another function is another delegate, wherever it goes.
    let to = |target: &str, at: &str| {
        format!(
            "{} store_u64(p1, 0x8, v_000010_0); return 0;",
            delegate_bound(target, at)
        )
    };
    assert!(differ(&to("5", "000010"), &to("7", "000010")));
    assert!(differ(&to("5", "000010"), &to("5", "000020")));
    holds(&format!(
        "{bound} Native.DEMO.USE(p1); Native.DEMO.USE(v_000010_0); return 0;"
    ));
}

#[test]
fn an_array_the_function_made_is_its_own_until_it_goes_and_is_then_seen_with_its_elements() {
    let new = "v_000010_0 = Operations.NewArray_type_00000000000000E2(2);";
    let set =
        |index: u32, value: u32| format!("Operations.array_set_u32(v_000010_0, {index}, {value});");
    let (five, seven) = (set(0, 5), set(1, 7));
    let load = "v_000018_1 = load_u64(p1, 0x10);";
    // A write of an element changes no memory a load reads.
    assert!(!differ(
        &format!("{new} {five} {load} Native.DEMO.USE2(v_000010_0, v_000018_1); return 0;"),
        &format!("{load} {new} {five} Native.DEMO.USE2(v_000010_0, v_000018_1); return 0;"),
    ));
    // Two elements written in the other order are one array where it goes.
    assert!(!differ(
        &format!("{new} {five} {seven} Native.DEMO.USE(v_000010_0); return 0;"),
        &format!("{new} {seven} {five} Native.DEMO.USE(v_000010_0); return 0;"),
    ));
    // Another value written is another array.
    assert!(differ(
        &format!("{new} {five} Native.DEMO.USE(v_000010_0); return 0;"),
        &format!("{new} {} Native.DEMO.USE(v_000010_0); return 0;", set(0, 7)),
    ));
    // An element read before it is written reads what the array was made with.
    let get = "v_000018_1 = Operations.array_get_u32(v_000010_0, 0);";
    assert!(differ(
        &format!("{new} {five} {get} return v_000018_1;"),
        &format!("{new} {get} {five} return v_000018_1;"),
    ));
    // And so does a load through the element's address.
    let at = "local_1 = Operations.array_element_address(v_000010_0, 0);";
    let through = "v_000018_1 = load_i32(local_1, 0x0);";
    assert!(differ(
        &format!("{new} {at} {five} {through} return v_000018_1;"),
        &format!("{new} {at} {through} {five} return v_000018_1;"),
    ));
    // Once a callee may hold the array, a write of it is a call.
    assert!(differ(
        &format!("{new} Native.DEMO.USE(v_000010_0); {five} {load} return v_000018_1;"),
        &format!("{new} Native.DEMO.USE(v_000010_0); {load} {five} return v_000018_1;"),
    ));
    // Its length is the one it was made with, whatever runs between.
    let length = "v_000018_1 = Operations.array_length(v_000010_0);";
    assert!(!differ(
        &format!("{new} Native.DEMO.USE(p0); {length} return v_000018_1;"),
        &format!("{new} {length} Native.DEMO.USE(p0); return v_000018_1;"),
    ));
    holds(&format!(
        "{new} {} {} Native.DEMO.USE(v_000010_0); return 0;",
        "Operations.array_set_u32(v_000010_0, 0, p0);",
        "Operations.array_set_u32(v_000010_0, 1, p1);"
    ));
}

fn flat(f: &cfg::Function) -> tree::Function {
    let label = |b: cfg::BlockId| tree::Label::Block(b as u32);
    let go = |b: cfg::BlockId| vec![tree::Stmt::Goto(label(b))];
    let mut body = Vec::new();
    for (b, block) in f.cfg.blocks.iter().enumerate() {
        body.push(tree::Stmt::Label(label(b)));
        body.extend(block.stmts.iter().cloned().map(tree::Stmt::Simple));
        body.push(match &block.term {
            Terminator::Jump(to) => tree::Stmt::Goto(label(*to)),
            Terminator::Branch { cond, then, els } => tree::Stmt::If {
                cond: cond.clone(),
                then: go(*then),
                els: go(*els),
            },
            Terminator::Switch {
                value,
                cases,
                default,
            } => {
                let case = |at: Option<i64>, to: cfg::BlockId| tree::Case {
                    labels: vec![at],
                    body: go(to),
                };
                let mut all: Vec<tree::Case> =
                    cases.iter().map(|(at, to)| case(Some(*at), *to)).collect();
                all.push(case(None, *default));
                tree::Stmt::Switch {
                    value: value.clone(),
                    cases: all,
                }
            }
            Terminator::Return(value) => tree::Stmt::Return(value.clone()),
            Terminator::Unreachable => tree::Stmt::Unreachable,
        });
    }
    tree::Function {
        head: f.head.clone(),
        body,
    }
}

#[test]
#[ignore = "prints the blocks of the function OPENRAGE_LIFTED_SHOW names as `listing path|function`; run by name"]
fn shows_the_blocks_of_one_function_after_each_pass() {
    let named = std::env::var("OPENRAGE_LIFTED_SHOW").expect("the function is named");
    let (path, wanted) = named.split_once('|').expect("`path|function`");
    let text = std::fs::read_to_string(path).expect("the listing is text");
    let listing = Listing::open(&text).expect("the listing opens");
    let names = Names::default();
    for f in listing.functions() {
        let f = f.expect("the function reads");
        if f.head.name != wanted {
            continue;
        }
        let shown = |f: &cfg::Function| {
            let mut writer = super::print::ListingWriter::new(f.head.program, &[]);
            writer.function(&flat(f));
            let text = writer.finish();
            let body: Vec<&str> = text
                .lines()
                .filter(|line| !line.contains("ref VmValue ") && !line.contains(" = default;"))
                .filter(|line| !line.contains(" = null!;"))
                .skip(3)
                .take_while(|line| !line.contains("    public static class "))
                .collect();
            body.join("\n")
        };
        let show =
            |stage: &str, f: &cfg::Function| eprintln!("======== {stage} ========\n{}", shown(f));
        let mut stats = Stats::default();
        let mut f = cfg::lower(f).expect("the function lowers");
        let read = f.clone();
        show("read", &f);
        passes::values::run(&mut f, &names, &mut stats);
        show("values", &f);
        let valued = f.clone();
        passes::types::run(&mut f, &names, &mut stats);
        show("types", &f);
        // The events of the first seed two stages part on, up to where they part.
        for (stage, is) in [("values", &valued), ("types", &f)] {
            for seed in 0..SEEDS {
                let (was, now) = (run(&read, seed), run(is, seed));
                if same(&was, &now).is_err() {
                    let shared = was.events.iter().zip(&now.events);
                    let parted = shared.take_while(|(a, b)| a == b).count();
                    eprintln!("======== {stage}, seed {seed}: parts at event {parted} ========");
                    for n in parted.saturating_sub(6)..=parted {
                        eprintln!(
                            "{n}: {:X?}
   {:X?}",
                            was.events.get(n),
                            now.events.get(n)
                        );
                    }
                    break;
                }
            }
        }
        // Every pass switched on after those before it, as `check_blocks` does, with the project
        // the corpus suites are given: the blocks each leaves where it changes them, and the
        // event its result first parts from the function read at.
        let whole = corpus::whole_project();
        let project = whole.as_ref().unwrap_or(Project::empty());
        let mut some = Options {
            level: Level::Source,
            ..Options::at(Level::Lifted)
        };
        let mut last = String::new();
        let mut before = read.clone();
        for pass in Options::default().passes.iter() {
            some = some.with(pass);
            let cx = Context::new(&names, project, some);
            let mut done = super::blocks_in(read.clone(), &cx, &mut Stats::default());
            if done.head.returns == Returns::Void {
                done.body.push(tree::Stmt::Return(None));
            }
            let back = cfg::lower(done).expect("the function lowers back");
            let text = shown(&back);
            if text != last {
                eprintln!("======== with {} ========\n{text}", pass.name());
                last = text;
            }
            // What the listing's syntax does not write: the statements whose debug form the pass changed.
            let stmts = |f: &cfg::Function| -> Vec<String> {
                let all = f.cfg.blocks.iter().flat_map(|block| {
                    let term = format!("{:?}", block.term);
                    (block.stmts.iter().map(|stmt| format!("{stmt:?}"))).chain([term])
                });
                all.collect()
            };
            let (old, new) = (stmts(&before), stmts(&back));
            if old.len() == new.len() {
                let changed = old.iter().zip(&new).filter(|(a, b)| a != b);
                for (a, b) in changed.take(12) {
                    let (a, b): (String, String) =
                        (a.chars().take(900).collect(), b.chars().take(900).collect());
                    eprintln!(
                        "---- {}: a statement was\n{a}\n---- and is\n{b}",
                        pass.name()
                    );
                }
            }
            before = back.clone();
            // Every seed the corpus suites may run a function on.
            for seed in 0..SEEDS + Limits::CORPUS.more {
                let was = run_in(&read, seed, Limits::CORPUS, project);
                let now = run_in(&back, seed, Limits::CORPUS, project);
                if same(&was, &now).is_err() {
                    let shared = was.events.iter().zip(&now.events);
                    let parted = shared.take_while(|(a, b)| a == b).count();
                    eprintln!(
                        "======== with {}, seed {seed}: parts at event {parted} ========",
                        pass.name()
                    );
                    for n in parted.saturating_sub(3)..=parted {
                        let (a, b) = (was.events.get(n), now.events.get(n));
                        eprintln!("{n}: {a:X?}\n   {b:X?}");
                    }
                    break;
                }
            }
        }
    }
}
