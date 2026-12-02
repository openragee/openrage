//! A pixel or vertex program as a naga module: one lane, every register a 32-bit local, the graph
//! structured into ifs and loops, tables followed to the resources they name, and everything this
//! front end does not model refused by name.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroU32;

use naga::{
    BinaryOperator as Bo, Block, Expression as E, Handle, Literal, MathFunction as Mf, Scalar,
    ScalarKind, Span, Statement, TypeInner, VectorSize,
};

use super::decode::{Inst, Operand};
use super::sym::{self, Index, IndexSource, Loc, State, Sym, EXEC, VCC};
use super::Program;

mod approx;
mod buffers;
mod builder;
mod driver;
mod ends;
mod flow;
mod geometry;
mod halves;
mod isa;
mod mesh;
mod nan;
mod trace;
mod uniform;
mod wave;

pub use approx::{refused_for_drawing, NOT_DRAWN, TEXEL_UNLOCKED, UNORDERED};
use builder::Builder;
pub use driver::{lower, lower_with};
pub use ends::{LOOP_NOT_SHOWN, LOOP_OTHER_LANES, LOOP_UNCHANGING};
pub use geometry::{emitted, Emitted, Pair};
pub use trace::{arena_layout, intersections, Intersection, Region, Registers};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotTranslated {
    #[error("{name} at word {pc} is not translated")]
    Opcode { pc: u32, name: String },
    #[error("{name} at word {pc} is not translated with {what}")]
    Form {
        pc: u32,
        name: String,
        what: &'static str,
    },
    #[error("{register} is read at word {pc} before the program writes it: a system value or a user datum this front end does not model")]
    LiveIn { pc: u32, register: String },
    #[error("the operand {operand} at word {pc} is not translated")]
    Operand { pc: u32, operand: String },
    #[error("the instruction at word {pc} reads {what}")]
    Descriptor { pc: u32, what: &'static str },
    #[error("the control flow is not structured: {0}")]
    Structure(String),
    #[error("the jump through a register at word {pc} is not followed")]
    Indirect { pc: u32 },
    #[error("the {0} stage is not translated")]
    Stage(String),
    #[error("a vertex program that exports no position")]
    NoPosition,
    #[error("{0}")]
    Pipeline(&'static str),
}

/// Why a geometry program is not translated, and why the vertex half of its pair is not.
const GEOMETRY: &str = "a geometry program: it reads its primitive's vertices from memory the \
    vertex half of its pair wrote, and leaves the vertices it emits there for code the \
    pipeline holds to export, in a stage wgpu does not have";
/// Why a pixel program that waits its turn at a pixel is not translated: the wait is a
/// rasterizer-ordered view in Direct3D, a fragment shader interlock in Vulkan and a raster
/// order group in Metal, and neither naga's statements nor wgpu's features name any of them.
const ORDERED: &str = "a pixel program shaded in primitive order: it holds every later \
    primitive's pixel at its place until it has read and written its targets. No statement \
    of a naga module and no feature of wgpu asks a device for that wait, and without it two \
    primitives at one pixel read and write the target in either order";
/// Why a program that intersects rays itself is not translated: the structure it reads is
/// the console driver's own, and what wgpu has is a ray query over a structure it builds.
const RAY_TRACING: &str = "a program that traces rays: it loads the nodes of an acceleration \
    structure from memory by address, tests each with image_bvh_intersect_ray and chooses \
    itself where to go next. A device builds its own structure, whose memory no program \
    reads, and gives it to a ray query that walks all of it: neither the nodes nor the test \
    of one node has a counterpart, and a ray query in the walk's place would be another program";
/// The approximation a load of a texture of no stated kind is counted as.
const LOADED_AS_FLOATS: &str = "an image loaded as floats";
/// Why `image_atomic_cmpswap` of a 64-bit texel is not translated.
pub(super) const TEXEL_SWAP: &str =
    "a texel compared and swapped: naga's update of a texel is a sum, a \
    mask, a least or a greatest value and gives back no old value, so no exchange, and no loop \
    that retries one, can be built on a texture";
/// Why a mesh program's shared memory is not translated.
pub(super) const MESH_SHARED: &str =
    "the memory a group's threads share, in a program run a thread at a \
    time: a thread reads what other threads of its group stored before a barrier, so run alone \
    it would first have to run every thread of its group to that barrier, into a copy of a \
    memory whose size the package does not state";
const VERTEX_HALF: &str = "the vertex half of a geometry pair: it leaves its vertex in memory \
    its group shares and returns to the pipeline's own code, with no position exported";

impl NotTranslated {
    /// The short stable word a census counts a refusal by: the opcode or the construct, without its place.
    pub fn name(&self) -> String {
        match self {
            Self::Opcode { name, .. } => name.clone(),
            Self::Form { name, what, .. } => format!("{name}: {what}"),
            Self::LiveIn { register, .. } => {
                let class: String = register
                    .chars()
                    .take_while(|c| !c.is_ascii_digit())
                    .collect();
                format!("live-in {class}")
            }
            Self::Operand { operand, .. } => format!("operand {operand}"),
            Self::Descriptor { what, .. } => (*what).to_owned(),
            Self::Structure(_) => "control flow".to_owned(),
            Self::Indirect { .. } => "indirect jump".to_owned(),
            Self::Stage(stage) => format!("{stage} stage"),
            Self::NoPosition => "no position".to_owned(),
            Self::Pipeline(why) => (why.split(':').next().unwrap_or(why)).to_owned(),
        }
    }
}

/// What a resource of a translated module is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKind {
    /// The 32 dwords the pipeline loads into `s0`..`s31`, as eight rows of four.
    UserData,
    /// `rows` rows of four dwords.
    ConstantBuffer {
        rows: u32,
    },
    /// `dim` is the instruction's dimension field: 0 one-dimensional, 1 two-dimensional, 2
    /// three-dimensional, 3 a cube, 5 a two-dimensional array.
    Texture {
        dim: u8,
        compared: bool,
    },
    Sampler {
        comparison: bool,
    },
    /// Dwords read by address. With no `stride` the first dword is the element size an indexed read
    /// multiplies by and the elements start at the fifth; with one, the code stated it and they start at the first.
    Buffer {
        stride: Option<u32>,
    },
    /// The dwords of a table itself, as rows of four: what a program reads of a descriptor as a
    /// number, such as an image's size or a buffer's length.
    TableWords,
    /// A texture the program stores texels to or updates them in one step, declared in
    /// `format`: an update states its own, a store takes [`Options::storage_formats`]'s or
    /// 16-bit floats. `dim` is as a [`ResourceKind::Texture`]'s.
    StorageTexture {
        dim: u8,
        format: naga::StorageFormat,
    },
    /// The structures a program that traces rays walks, as one buffer of dwords it only reads:
    /// an address the program forms is a byte offset into it ([`Options::arena`]).
    Arena,
    /// The registers of a walk lowered alone ([`Options::region`]), a row of dwords an
    /// invocation: those it is given, or with [`Resource::written`] those it leaves.
    Registers,
    /// The device's own top-level structure of the arena's triangles, which its ray query walks ([`Options::query`]).
    DeviceStructure,
}

/// One binding of a translated module and the table word its descriptor starts at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub kind: ResourceKind,
    /// `None` for the user data, which no table holds, and for a descriptor the code wrote itself. A
    /// buffer with a stride is the memory the user registers `root` and `root + 1` point at.
    pub at: Option<Loc>,
    /// The four words of a sampler the code builds from constants.
    pub words: Option<[u32; 4]>,
    pub group: u32,
    pub binding: u32,
    /// `Some(n)`: a binding array of the first `n` entries of the table `at` names, which the
    /// program indexes by a place it computes (32 bytes an entry, 16 for a sampler). The
    /// buffers of a table, and its constant buffers, are one buffer of dwords instead, since
    /// no array of them binds on Direct3D: its first `n` dwords are the dword each entry's
    /// buffer starts at, and the buffers follow.
    pub count: Option<u32>,
    /// Whether the program stores to it: a buffer bound to be written as well as read.
    pub written: bool,
}

/// A program translated: the module, what it binds, and each way it departs from the hardware, counted.
#[derive(Debug, Clone)]
pub struct Lowered {
    pub module: naga::Module,
    pub resources: Vec<Resource>,
    pub approximations: BTreeMap<&'static str, u32>,
    /// The parameter slots a pixel module reads as 16-bit halves: the stage before it has to export those as halves.
    pub half_slots: BTreeSet<u8>,
    /// Whether the module holds subgroup operations, which a device has to allow: a wave of the
    /// program is the subgroup the device runs an invocation in.
    pub subgroups: bool,
    /// The instructions that test a ray against a node, in the code's order, each with where
    /// its call is in the module.
    pub intersections: Vec<Intersection>,
    /// The registers of a walk lowered alone, by their slots in its two buffers.
    pub region: Option<Registers>,
}

impl Lowered {
    /// The loops of the program a device may never leave, as far as the lowered code shows: those whose every exit is a vote over lanes the module does not run ([`LOOP_OTHER_LANES`]) and those no turn changes an exit of ([`LOOP_UNCHANGING`]). A module that holds one is not to be run.
    pub fn loops_not_shown_to_end(&self) -> u32 {
        let counted = |name| self.approximations.get(name).copied().unwrap_or(0);
        counted(LOOP_OTHER_LANES) + counted(LOOP_UNCHANGING)
    }

    /// [`bound_entries_checked`] of the module.
    pub fn bound_entries_checked(&self) -> bool {
        bound_entries_checked(&self.module)
    }

    /// The textures the module loads texels of, by the place of each one's descriptor: each is declared with the kind [`Options::image_kinds`] states of it, and as floats where it states none.
    pub fn image_loads(&self) -> BTreeSet<Loc> {
        let functions = (self.module.functions.iter().map(|(_, function)| function))
            .chain(self.module.entry_points.iter().map(|entry| &entry.function));
        let mut loaded = BTreeSet::new();
        for function in functions {
            for (_, expression) in function.expressions.iter() {
                let E::ImageLoad { mut image, .. } = *expression else {
                    continue;
                };
                // An entry of a table bound whole is reached through the table.
                while let E::Access { base, .. } | E::AccessIndex { base, .. } =
                    function.expressions[image]
                {
                    image = base;
                }
                let E::GlobalVariable(global) = function.expressions[image] else {
                    continue;
                };
                let binding = self.module.global_variables[global].binding.as_ref();
                let resource = binding.and_then(|at| {
                    (self.resources.iter()).find(|r| r.group == at.group && r.binding == at.binding)
                });
                if let Some(Resource {
                    kind: ResourceKind::Texture { .. },
                    at: Some(at),
                    ..
                }) = resource
                {
                    loaded.insert(at.clone());
                }
            }
        }
        loaded
    }
}

/// Whether every entry `module` takes of a bound array is one the array holds: a stated entry within its length, or a computed one held to it by a `min` with a stated entry. No device checks such an entry.
pub fn bound_entries_checked(module: &naga::Module) -> bool {
    let length = |global: Handle<naga::GlobalVariable>| match module.types
        [module.global_variables[global].ty]
        .inner
    {
        TypeInner::BindingArray { size, .. } => Some(match size {
            naga::ArraySize::Constant(length) => length.get(),
            _ => 0,
        }),
        _ => None,
    };
    let functions = (module.functions.iter().map(|(_, function)| function))
        .chain(module.entry_points.iter().map(|entry| &entry.function));
    functions.into_iter().all(|function| {
        let array = |base: Handle<E>| match function.expressions[base] {
            E::GlobalVariable(global) => length(global),
            _ => None,
        };
        let held = |index: Handle<E>, length: u32| match function.expressions[index] {
            E::Math {
                fun: Mf::Min,
                arg1: Some(last),
                ..
            } => {
                matches!(function.expressions[last], E::Literal(Literal::U32(last)) if last < length)
            }
            _ => false,
        };
        (function.expressions.iter()).all(|(_, expression)| match *expression {
            E::Access { base, index } => array(base).is_none_or(|length| held(index, length)),
            E::AccessIndex { base, index } => array(base).is_none_or(|length| index < length),
            _ => true,
        })
    })
}

/// What a lowering is told of the program's neighbours.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The parameter slots the pixel stage reads as 16-bit halves ([`Lowered::half_slots`]).
    pub half_slots: BTreeSet<u8>,
    /// The format of each texture the program stores to, by the place of its descriptor
    /// ([`Resource::at`]): a module declares a stored texture's format, which only the texture bound states.
    pub storage_formats: BTreeMap<Loc, naga::StorageFormat>,
    /// The kind of each texture the program loads texels of, by the place of its descriptor
    /// (those of [`Lowered::image_loads`]): floats for a float or a normalised format, signed or
    /// unsigned integers for an integer one. The hardware loads what the texture's own
    /// format holds, which only the texture bound states; one not stated here is declared
    /// as floats, and counted.
    pub image_kinds: BTreeMap<Loc, ScalarKind>,
    /// Whether a wave is the subgroup its device runs the invocation in, which the device has
    /// to allow ([`Lowered::subgroups`]) and which is the program's wave only on a device as
    /// wide, filled in thread order. Otherwise a pixel is a wave of one lane: a fold over the
    /// wave is the pixel's own value. And a compute group that is one wave keeps it in memory
    /// the group shares, the same on every device, and the full waves of a group of several
    /// take turns there; only a group whose last wave is not full has the subgroup alone.
    pub wave: bool,
    /// The other half of a geometry pair: the geometry program a vertex half runs before, or the
    /// vertex half a geometry program runs after. With it either half lowers to the pair's one module.
    pub pair: Option<std::sync::Arc<Pair>>,
    /// Whether a program that traces rays is lowered as its code states it, with the structures
    /// it walks as memory: one buffer of dwords ([`ResourceKind::Arena`]) that every address
    /// the program forms from a structure's descriptor is a byte offset into, and one function
    /// of the module for the instruction that tests a ray against a node. Without it such a
    /// program is refused.
    pub arena: bool,
    /// One walk of a program that traces rays, lowered alone as a compute module: the loop
    /// entered at a word of the program, with the registers it reads before it writes them
    /// given in one buffer and the registers named left in another where it ends.
    pub region: Option<Region>,
    /// Whether [`crate::rdna_cache::Cache::get_or_translate`] keeps the module as lowered, not as the optimiser leaves it.
    pub unoptimised: bool,
    /// With [`Options::arena`]: the test of a node answered from the device's own ray query ([`ResourceKind::DeviceStructure`]).
    pub query: bool,
}

/// The first export target of each kind: the colour targets start at 0.
const MRT_COUNT: u8 = 8;
const MRTZ: u8 = 8;
const NULL_TARGET: u8 = 9;
const POS0: u8 = 12;
const PARAM0: u8 = 32;
/// The user registers the pipeline loads, and the rows of four they make.
const USER_REGISTERS: u8 = 32;
/// The rows a constant buffer read at a computed offset is declared with: 64 KiB, the most a uniform block is sure to hold.
const DYNAMIC_ROWS: u32 = 4096;
/// The entries a table bound whole is declared with.
// ponytail: the furthest constant slot seen was under 200; a table longer than this needs its own count from the binder.
const TABLE_SLOTS: u32 = 256;
/// The dwords of a table entry: an image's or a buffer's descriptor, and a sampler's.
const SLOT_DWORDS: u32 = 8;
const SAMPLER_DWORDS: u32 = 4;
/// The fetch routine leaves component `c` of the input in register `r` here.
const FETCH_BASE: u32 = 4;
/// The location of a parameter's high halves, past every parameter's own.
// ponytail: a device that links fewer than 64 locations refuses the pipeline; pack the halves densely if one matters.
const HIGH_HALVES: u32 = 32;
/// The export target of a mesh program's primitive: three vertex numbers and a cull bit.
const PRIM: u8 = 20;
/// The threads of a mesh program's group, each of which may place one vertex and one
/// primitive, where its package states none ([`super::Launch`]).
const MESH_THREADS: u32 = 128;
/// The lanes of the wave a mesh program was compiled for.
const WAVE: u32 = 64;
/// The registers an array kept in registers is taken to fill at most.
const REGISTER_ARRAY: u8 = 64;
/// The first vector register that holds a pixel program's system values, after the barycentric pair.
const SYSTEM_BASE: u8 = 2;
/// The vector register a vertex program finds its instance's number in.
const INSTANCE: u8 = 3;
/// The export target of the first four clip distances.
const POS1: u8 = 13;
const TAU: f32 = std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Reg {
    V(u8),
    S(u8),
    Scc,
    /// The condition block `0` ends on.
    Cond(u32),
    /// The block a dispatch loop runs next.
    Next,
    /// One lane of a vector register the program keeps a scalar register in.
    Spill(u8, u8),
    /// The place in its table, in dwords, of the table word a scalar register holds.
    Place(u8),
    /// What the structured form keeps of a branch on its way: one of the four below.
    Way(u8),
}

/// The merge block control is on its way to, plus one; nothing while it is on its way nowhere.
const LEAVING: Reg = Reg::Way(0);
/// The loops still to leave.
const LOOPS_LEFT: Reg = Reg::Way(1);
/// Whether the loop reached by leaving is to run again.
const AGAIN: Reg = Reg::Way(2);
/// How a function statements were moved to ended: by falling off its end, or one of the three below.
const ENDED: Reg = Reg::Way(3);
const ENDED_BREAK: u32 = 1;
const ENDED_CONTINUE: u32 = 2;
const ENDED_RETURN: u32 = 3;

impl Reg {
    fn name(self) -> String {
        match self {
            Self::V(n) => format!("v{n}"),
            Self::S(n) => match n {
                106 => "vcc_lo".to_owned(),
                107 => "vcc_hi".to_owned(),
                108..=123 => format!("ttmp{}", n - 108),
                124 => "m0".to_owned(),
                126 => "exec_lo".to_owned(),
                127 => "exec_hi".to_owned(),
                _ => format!("s{n}"),
            },
            Self::Scc => "scc".to_owned(),
            Self::Cond(block) => format!("cond{block}"),
            Self::Next => "next".to_owned(),
            Self::Spill(n, lane) => format!("v{n}_lane{lane}"),
            Self::Place(n) => format!("s{n}_place"),
            Self::Way(0) => "leaving".to_owned(),
            Self::Way(1) => "loops_left".to_owned(),
            Self::Way(2) => "again".to_owned(),
            Self::Way(_) => "ended".to_owned(),
        }
    }
}

fn refused(pc: u32, inst: &Inst) -> NotTranslated {
    NotTranslated::Opcode {
        pc,
        name: inst.op_word(),
    }
}

fn form(pc: u32, inst: &Inst, what: &'static str) -> NotTranslated {
    NotTranslated::Form {
        pc,
        name: inst.op_word(),
        what,
    }
}

/// Whether a 16-bit mnemonic is a function the hardware rounds to the nearest whatever its
/// float mode says, where a sum or a product follows the mode.
fn half_function(name: &str) -> bool {
    let kind = name.trim_start_matches("v_pk_").trim_start_matches("v_");
    let kind = kind.split('_').next().unwrap_or(kind);
    matches!(kind, "rcp" | "rsq" | "sqrt" | "exp" | "log" | "sin" | "cos")
}

/// Whether an instruction writes the float mode register.
fn writes_float_mode(inst: &Inst) -> bool {
    matches!(inst, Inst::Sopk { imm, imm32: Some(_), .. } if *imm & 0x3F == 1)
        && inst.name() == "s_setreg_imm32_b32"
}

/// Whether a mnemonic computes over 16-bit floats as its 32-bit form does over whole ones.
fn is_half(name: &str) -> bool {
    name.ends_with("_f16") && !name.starts_with("v_cvt_")
}

/// The pattern, in the low half of a dword, of the 16-bit float an inline float constant is.
fn half_word(word: u32) -> u32 {
    u32::from(half_bits(f32::from_bits(word)))
}

/// A float as the nearest 16-bit float's pattern, a tie to the even one.
pub(super) fn half_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127;
    let mantissa = bits & 0x7F_FFFF;
    if exponent == 128 {
        // An infinity, or a NaN kept quiet.
        return sign | 0x7C00 | if mantissa == 0 { 0 } else { 0x200 };
    }
    if exponent > 15 {
        return sign | 0x7C00;
    }
    if exponent < -25 {
        return sign;
    }
    // A normal half keeps ten bits of the mantissa; a denormal one fewer for each step below.
    let (kept, shift) = match exponent >= -14 {
        true => ((((exponent + 15) as u32) << 10) | (mantissa >> 13), 13),
        false => {
            let shift = (-1 - exponent) as u32;
            ((mantissa | 0x80_0000) >> shift, shift)
        }
    };
    let whole = match exponent >= -14 {
        true => mantissa,
        false => mantissa | 0x80_0000,
    };
    let (dropped, tie) = (whole & ((1 << shift) - 1), 1 << (shift - 1));
    // A carry out of the mantissa rolls into the exponent, up to infinity.
    let up = dropped > tie || (dropped == tie && kept & 1 != 0);
    sign | (kept + u32::from(up)) as u16
}

/// What a fold over a wave's lanes computes, by the mnemonic of its steps: the operation, how
/// its operands are read, and whether they are 16-bit floats.
fn fold_of(name: &str) -> Option<(naga::SubgroupOperation, ScalarKind, bool)> {
    use naga::SubgroupOperation as Op;
    Some(match name {
        "v_or_b32" => (Op::Or, ScalarKind::Uint, false),
        "v_xor_b32" => (Op::Xor, ScalarKind::Uint, false),
        "v_and_b32" => (Op::And, ScalarKind::Uint, false),
        "v_add_u32" => (Op::Add, ScalarKind::Uint, false),
        "v_min_u32" => (Op::Min, ScalarKind::Uint, false),
        "v_max_u32" => (Op::Max, ScalarKind::Uint, false),
        "v_min_i32" => (Op::Min, ScalarKind::Sint, false),
        "v_max_i32" => (Op::Max, ScalarKind::Sint, false),
        "v_add_f32" => (Op::Add, ScalarKind::Float, false),
        "v_min_f32" => (Op::Min, ScalarKind::Float, false),
        "v_max_f32" => (Op::Max, ScalarKind::Float, false),
        "v_add_f16" => (Op::Add, ScalarKind::Float, true),
        _ => return None,
    })
}

/// The lane selectors of the step a fold over the wave opens with: each lane reads its pair's other.
const PAIR_SWAP: u32 = 0o6745_2301;
/// The control of the step a running sum opens with: each lane reads the one before it in its row.
const ROW_SHR_1: u32 = 0x111;

/// What a register holds of a fold over the wave, within a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waved {
    /// The fold's result, the same in every lane a fold of the whole wave reaches.
    Folded,
    /// Another lane's partial result of the fold in this register, which only a step of the fold reads.
    Foreign(Reg),
}

fn insert(module: &mut naga::Module, inner: TypeInner) -> Handle<naga::Type> {
    module
        .types
        .insert(naga::Type { name: None, inner }, Span::UNDEFINED)
}

fn vector(module: &mut naga::Module, size: VectorSize, scalar: Scalar) -> Handle<naga::Type> {
    insert(module, TypeInner::Vector { size, scalar })
}

fn size_of(count: usize) -> VectorSize {
    match count {
        2 => VectorSize::Bi,
        3 => VectorSize::Tri,
        _ => VectorSize::Quad,
    }
}

/// What a mesh program run as a vertex program keeps between the two runs of its body: the thread
/// it stands for, its group, and what that thread exported.
#[derive(Debug, Clone, Copy)]
struct Mesh {
    thread: Handle<naga::GlobalVariable>,
    group: Handle<naga::GlobalVariable>,
    prim: Handle<naga::GlobalVariable>,
    prim_set: Handle<naga::GlobalVariable>,
    pos_set: Handle<naga::GlobalVariable>,
}

/// The lanes of a quad a permutation reads, one selector a lane.
type Quad = [u8; 4];

/// A register that holds another's value as a neighbouring lane computed it.
#[derive(Debug, Clone, Copy)]
struct Permuted {
    source: u8,
    /// How many times the source had been written in this block when it was read.
    version: u32,
    quad: Quad,
}

/// What lowering one block left: its statements, what it reads before writing, and what it writes.
struct Lowering {
    block: Block,
    used: BTreeMap<Reg, u32>,
    defined: BTreeSet<Reg>,
    maybe: BTreeSet<Reg>,
}

/// Per-block register, version, SSA, and lowering state.
struct BlockState {
    /// Whether any instruction changes the lane mask: then every vector write is kept to an active lane.
    masked: bool,
    /// The words of the instructions that take killed lanes out of a pixel program's live ones.
    kills: BTreeSet<u32>,
    locals: HashMap<Reg, Handle<E>>,
    /// Whether the program's statements are spread over several functions: then a register is
    /// a private variable of the module, which every function of it reads and writes.
    spread: bool,
    registers: HashMap<Reg, Handle<naga::GlobalVariable>>,
    /// The block being lowered: its index, where each scalar register's value came from, and its sets.
    index: u32,
    state: State,
    used: BTreeMap<Reg, u32>,
    defined: BTreeSet<Reg>,
    /// The registers the block writes on some of its runs only: an array's, by a computed index.
    maybe: BTreeSet<Reg>,
    versions: HashMap<u8, u32>,
    permuted: HashMap<u8, Permuted>,
    /// The registers that held a neighbouring lane's value where a block ended, with the block.
    rebuilt: Vec<(u32, u8)>,
    carry: Option<Handle<E>>,
    /// Whether 16-bit results round toward zero, where the program writes its float mode.
    half_mode: Option<Handle<naga::GlobalVariable>>,
    /// Whether every table load also reads its words as numbers into its registers: the
    /// lowering of a program that computes with a register only some paths gave a table's word.
    eager: bool,
    /// The words after the program's last instruction as a private array, once the code reads
    /// them; `data_start` is the number of the first, and `reads_code` whether the program
    /// takes its own address at all.
    code: Option<Handle<naga::GlobalVariable>>,
    data_start: u32,
    reads_code: bool,
    /// The lanes of vector registers the program writes scalar registers into.
    spills: BTreeSet<Reg>,
}

/// Shader stage identity, I/O globals, geometry/mesh pairing, and compute workgroup state.
struct StageIo<'a> {
    fragment: bool,
    /// A program of the vertex stage itself, which no mesh, geometry or compute program is.
    vertex: bool,
    mesh: Option<Mesh>,
    /// A mesh group's memory, and whether the program stores where another invocation reads.
    leftovers: mesh::Leftovers,
    /// The joined halves of a geometry pair, where the program is one.
    pair: Option<geometry::Pairing>,
    half_slots: &'a BTreeSet<u8>,
    /// A pixel input by its parameter slot: the private variable, and whether anything interpolates it.
    attributes: BTreeMap<u8, (Handle<naga::GlobalVariable>, bool)>,
    /// A pixel input read as 16-bit halves, by its parameter slot and whether the halves are the high ones.
    halves: BTreeMap<(u8, bool), Handle<naga::GlobalVariable>>,
    /// The pixel's position and whether its triangle faces front, where the program reads them.
    frag_coord: Option<Handle<naga::GlobalVariable>>,
    front_face: Option<Handle<naga::GlobalVariable>>,
    /// The pixel's weights of its triangle's vertices, where the program computes with the
    /// pair it interpolates by.
    barycentric: Option<Handle<naga::GlobalVariable>>,
    /// A vertex input by its register, with the scalar the signature gives it.
    fetched: BTreeMap<u32, (Handle<naga::GlobalVariable>, Scalar)>,
    vertex_index: Option<Handle<naga::GlobalVariable>>,
    instance_index: Option<Handle<naga::GlobalVariable>>,
    /// An export target's private `vec4`, and the depth.
    exports: BTreeMap<u8, Handle<naga::GlobalVariable>>,
    depth: Option<Handle<naga::GlobalVariable>>,
    user_data: Option<Handle<naga::GlobalVariable>>,
    /// A compute program's launch, the private vectors of its thread's and its group's numbers,
    /// and the memory its group shares.
    launch: Option<super::Launch>,
    ids: Option<[Handle<naga::GlobalVariable>; 2]>,
    shared: Option<Handle<naga::GlobalVariable>>,
    /// Whether the program updates its shared memory in one step.
    shared_atomic: bool,
}

/// Descriptor bindings, samplers, buffers, textures, storage images, and binder-stated formats.
struct ResourceBindings<'a> {
    /// A constant buffer by its descriptor's place, with the rows it is read to.
    buffers: BTreeMap<Loc, (Handle<naga::GlobalVariable>, u32)>,
    textures: BTreeMap<(Loc, u8, bool, ScalarKind), Handle<naga::GlobalVariable>>,
    /// The kinds the binder states of the textures the program loads.
    kinds: &'a BTreeMap<Loc, ScalarKind>,
    /// A sampler by its descriptor's place or its constant words, and whether it compares.
    samplers: BTreeMap<SamplerKey, Handle<naga::GlobalVariable>>,
    /// A buffer read by address, by its descriptor's place and the stride the code states.
    storage: BTreeMap<(Loc, Option<u32>), Handle<naga::GlobalVariable>>,
    /// The constant buffers of a table bound whole, by the table.
    blocks: BTreeMap<Loc, Handle<naga::GlobalVariable>>,
    /// A table's own dwords, by the table.
    tables: BTreeMap<Loc, Handle<naga::GlobalVariable>>,
    /// A texture the program stores to, by its descriptor's place and dimension: its global, its
    /// format, and whether it is updated in one step.
    targets: BTreeMap<(Loc, u8), (Handle<naga::GlobalVariable>, naga::StorageFormat, bool)>,
    /// The single images this lowering stored to, those an earlier one found, and the formats
    /// the binder states.
    images_stored: StoredImages,
    /// The images stored to whole before an update in one step stated their format: the next
    /// lowering binds them for updates from their first use.
    restated: StoredImages,
    told: &'a StoredImages,
    formats: &'a BTreeMap<Loc, naga::StorageFormat>,
    /// The buffers the program updates in one step.
    atomics: BTreeSet<Handle<naga::GlobalVariable>>,
    /// The buffers the program stores to.
    stored: BTreeSet<Handle<naga::GlobalVariable>>,
    resources: Vec<Resource>,
    /// The single textures the program samples, and those it loads with no kind stated, a
    /// place a load: one it samples too holds floats, since no integer texture is sampled.
    sampled: BTreeSet<Loc>,
    loads_unstated: Vec<Loc>,
}

/// Subgroup/wave shared-memory emulation, lane/mask tracking, and ray-tracing state.
struct WaveState {
    /// Whether a wave is the subgroup the device runs the invocation in: a pixel or a compute
    /// program, whose folds, votes and lane reads are subgroup operations. Elsewhere one
    /// invocation is the whole wave.
    subgroups: bool,
    /// Whether the module holds a subgroup operation.
    wave_ops: bool,
    /// The registers that hold a fold over the wave in this block, and the carry a 64-bit sum's
    /// low half hands its high half.
    waved: HashMap<Reg, Waved>,
    /// The two constants a choice by a lane mask left in a vector register, within a block,
    /// with the count of writes the register stood at after it.
    chosen: HashMap<u8, (u32, [u32; 2])>,
    /// This lane's number in its subgroup, where the program reads it.
    lane: Option<Handle<naga::GlobalVariable>>,
    /// The wave of a compute group kept in the memory the group shares.
    shared_wave: wave::Shared,
    /// Whether an invocation is one lane with nothing of the others ([`wave::NOT_PRIVATE`]).
    private_lanes: bool,
    /// Whether the wave is kept whole: an invocation is one lane, as a wave in shared memory
    /// has it, and every scalar register holds in every lane what the wave's one register
    /// holds. A lane mask is then the wave's own number, gathered through a meeting of the
    /// group wherever the lanes make one; a branch is the wave's with no vote; and a vector
    /// register is read and written at a lane's number through the group's memory. The
    /// lowering of a program that tests nodes and is not a lane an invocation: such a program
    /// counts masks, ands them with a lane's bit and keeps them in tables.
    exact: bool,
    /// The structures a program walks as memory, and its tests of a ray against a node.
    trace: trace::Trace,
    /// The `v_readfirstlane_b32` that read what this lane holds too, by their words, and
    /// whether a compute program holds one of the others: the wave's own first lane is then
    /// read, in the memory the group shares.
    first_exact: BTreeSet<u32>,
    wants_wave: bool,
    /// The `v_readfirstlane_b32` at the entry that read a register the launch gave, where
    /// the first lane is the first thread of the wave.
    first_entry: BTreeMap<u32, u8>,
}

struct Cx<'a> {
    program: &'a Program,
    module: naga::Module,
    b: Builder,
    blk: BlockState,
    io: StageIo<'a>,
    res: ResourceBindings<'a>,
    wave: WaveState,
    notes: BTreeMap<&'static str, u32>,
}

/// Where an image instruction's next address operand is: the register, and with 16-bit
/// addresses whether its high half is next.
struct Cursor {
    next: usize,
    high: bool,
    packed: bool,
}

/// A sampler's descriptor place or its constant words, and whether it compares.
type SamplerKey = (Option<Loc>, Option<[u32; 4]>, bool);

/// The images a program stores to, by their descriptors' places, each with the format an
/// update in one step states of it.
type StoredImages = BTreeMap<Loc, Option<naga::StorageFormat>>;

/// What one lowering came to: the module, or the images it loaded before it found that the
/// program stores to them, which the next lowering reads through their stored bindings.
enum Pass {
    /// The module, and whether a compute program asks for its wave in shared memory though
    /// it holds no subgroup operation.
    Done(Box<Lowered>, bool),
    Again(StoredImages),
}

/// The whole table a computed place is in: what a binding array is keyed and listed by.
fn whole(at: &Loc) -> Loc {
    Loc {
        root: at.root,
        path: at.path.clone(),
        offset: 0,
        index: Some(Index {
            source: IndexSource::Runtime { site: 0 },
            shift: 0,
        }),
    }
}
/// A pixel lane's neighbour read through the device's fine derivatives of its 16-bit halves: the
/// neighbour's dword whole wherever a fine derivative is the difference of the quad's two lanes
/// along its axis, where the read stands, and a quad starts at an even pixel.
const REBUILT: &str = "a neighbouring lane's value read through the device's fine derivatives";
/// What the blocks of one function are lowered in: its builder, and where its registers are.
type Part = (Builder, HashMap<Reg, Handle<E>>);

/// Where statements are written: how many loops of their function enclose them, and whether
/// the function is one statements were moved to.
#[derive(Debug, Clone, Copy, Default)]
struct Place {
    loops: usize,
    moved: bool,
}

type Done = Result<(), NotTranslated>;
/// One of the samplers a read may go through, and the condition a run takes it on.
type Chosen = (Handle<E>, Option<Handle<E>>);
type Value = Result<Handle<E>, NotTranslated>;

const MAX_NESTING: usize = 16;

/// How deep a function nests where a program's statements are spread over several: what is
/// left of [`MAX_NESTING`] is for the statements a block itself holds.
const SPREAD_NESTING: usize = 12;

/// How a block hands control on, by block number.
#[derive(Debug, Clone, Copy)]
enum End {
    Return,
    Jump(u32),
    Branch { then: u32, otherwise: u32 },
}

/// What stops a lowering that reads a table's words only where a descriptor is used: a
/// register that holds a table's word on some paths, computed with as a number.
const MIXED_NUMBER: &str = "a table's word as a number";

impl<'a> Cx<'a> {
    fn note(&mut self, what: &'static str) {
        *self.notes.entry(what).or_default() += 1;
    }

    fn ty(&mut self, inner: TypeInner) -> Handle<naga::Type> {
        insert(&mut self.module, inner)
    }

    fn private(&mut self, name: String, ty: Handle<naga::Type>) -> Handle<naga::GlobalVariable> {
        let global = naga::GlobalVariable {
            name: Some(name),
            space: naga::AddressSpace::Private,
            binding: None,
            ty,
            init: None,
            memory_decorations: naga::MemoryDecorations::empty(),
        };
        self.module.global_variables.append(global, Span::UNDEFINED)
    }

    /// A bound global at the next binding of group 0, listed among the resources.
    fn bound(
        &mut self,
        name: String,
        inner: TypeInner,
        space: naga::AddressSpace,
        kind: ResourceKind,
        at: Option<Loc>,
    ) -> Handle<naga::GlobalVariable> {
        let ty = self.ty(inner);
        let binding = self.res.resources.len() as u32;
        self.res.resources.push(Resource {
            kind,
            at,
            words: None,
            group: 0,
            binding,
            count: None,
            written: false,
        });
        let global = naga::GlobalVariable {
            name: Some(name),
            space,
            binding: Some(naga::ResourceBinding { group: 0, binding }),
            ty,
            init: None,
            memory_decorations: naga::MemoryDecorations::empty(),
        };
        self.module.global_variables.append(global, Span::UNDEFINED)
    }

    /// A bound table: every entry of it as one binding array of `inner`.
    fn bound_table(
        &mut self,
        name: String,
        inner: TypeInner,
        space: naga::AddressSpace,
        kind: ResourceKind,
        at: Loc,
    ) -> Handle<naga::GlobalVariable> {
        let base = self.ty(inner);
        let array = TypeInner::BindingArray {
            base,
            size: naga::ArraySize::Constant(
                NonZeroU32::new(TABLE_SLOTS).unwrap_or(NonZeroU32::MIN),
            ),
        };
        let global = self.bound(name, array, space, kind, Some(at));
        if let Some(resource) = self.res.resources.last_mut() {
            resource.count = Some(TABLE_SLOTS);
        }
        global
    }

    /// The entry of its table a descriptor is, where a run computed its place: the register holds
    /// the place in dwords, and an entry is `dwords` long.
    fn entry(&mut self, pc: u32, first: u8, at: &Loc, dwords: u32) -> Option<Handle<E>> {
        if !sym::computed(at) {
            return None;
        }
        let place = self.get(pc, Reg::Place(first));
        let by = self.b.u32(dwords);
        let entry = self.b.bin(Bo::Divide, place, by);
        // No device checks an entry of a bound array, so the last entry stands for any past it
        // ([`bound_entries_checked`] reads this shape).
        let last = self.b.u32(TABLE_SLOTS - 1);
        Some(self.b.math(Mf::Min, &[entry, last]))
    }

    fn rows(&mut self, rows: u32) -> TypeInner {
        let base = vector(&mut self.module, VectorSize::Quad, Scalar::U32);
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(NonZeroU32::new(rows).unwrap_or(NonZeroU32::MIN)),
            stride: 16,
        }
    }

    fn global(&mut self, global: Handle<naga::GlobalVariable>) -> Handle<E> {
        self.b.emit(E::GlobalVariable(global))
    }

    /// The pointer to a register's local, made on its first use.
    fn local(&mut self, reg: Reg) -> Handle<E> {
        if let Some(&pointer) = self.blk.locals.get(&reg) {
            return pointer;
        }
        let scalar = match reg {
            Reg::Cond(_) => Scalar::BOOL,
            _ => Scalar::U32,
        };
        let ty = self.ty(TypeInner::Scalar(scalar));
        let pointer = match (self.blk.spread, self.blk.registers.get(&reg).copied()) {
            (true, Some(global)) => self.b.emit(E::GlobalVariable(global)),
            (true, None) => {
                let global = self.private(reg.name(), ty);
                self.blk.registers.insert(reg, global);
                self.b.emit(E::GlobalVariable(global))
            }
            (false, _) => {
                let variable = naga::LocalVariable {
                    name: Some(reg.name()),
                    ty,
                    init: None,
                };
                let variable = (self.b.fun.local_variables).append(variable, Span::UNDEFINED);
                self.b.emit(E::LocalVariable(variable))
            }
        };
        self.blk.locals.insert(reg, pointer);
        pointer
    }

    /// A register's value, with no word on whether the program wrote it.
    fn raw(&mut self, reg: Reg) -> Handle<E> {
        let pointer = self.local(reg);
        self.b.load(pointer)
    }

    fn get(&mut self, pc: u32, reg: Reg) -> Handle<E> {
        if !self.blk.defined.contains(&reg) {
            self.blk.used.entry(reg).or_insert(pc);
        }
        self.wave.shared_wave.read(reg);
        // A neighbour's value read for itself: the difference of two is a derivative, which
        // reads neither register.
        if matches!(reg, Reg::V(n) if self.io.fragment && self.blk.permuted.contains_key(&n)) {
            self.note(REBUILT);
        }
        self.raw(reg)
    }

    /// Whether `value` holds no bit outside `lanes`, by how it is made of numbers, of the mask
    /// of running lanes and of logic over those, to `depth` operators.
    fn within(&self, value: Handle<E>, lanes: u32, depth: u8) -> bool {
        let both = |a, b| {
            depth > 0 && self.within(a, lanes, depth - 1) && self.within(b, lanes, depth - 1)
        };
        let half = |half: u8| self.blk.locals.get(&Reg::S(EXEC + half)).copied();
        match self.b.fun.expressions[value] {
            E::Literal(Literal::U32(word)) => word & !lanes == 0,
            E::Load { pointer } if self.program.wave32 => Some(pointer) == half(0) && lanes == 1,
            E::Load { pointer } => {
                Some(pointer) == half(1) || (Some(pointer) == half(0) && lanes == 1)
            }
            E::Binary {
                op: Bo::And,
                left,
                right,
            } => {
                depth > 0
                    && (self.within(left, lanes, depth - 1) || self.within(right, lanes, depth - 1))
            }
            E::Binary {
                op: Bo::InclusiveOr | Bo::ExclusiveOr,
                left,
                right,
            } => both(left, right),
            E::Select { accept, reject, .. } => both(accept, reject),
            _ => false,
        }
    }

    /// What a store to `reg` stores of `value`. A module runs one lane of its wave, so the mask
    /// of running lanes holds that lane's bit and no other, whatever a program stores there:
    /// a vote over it is this lane's, and a loop that takes the wave's lanes in turns while
    /// any is left takes this lane's turn and ends. A lane's own bit goes through the logic of
    /// masks as it does in the wave; a count over the mask is this lane's alone.
    // ⚠ With the other lanes left set, nothing a module runs ever takes them out again, and a
    // loop that goes round while the mask holds a lane never ends on any device.
    fn own_lane(&mut self, reg: Reg, value: Handle<E>) -> Handle<E> {
        if self.wave.exact {
            return self.thread_lanes(reg, value);
        }
        match reg {
            Reg::S(EXEC) => match self.b.fun.expressions[value] {
                _ if self.within(value, 1, 4) => value,
                E::Literal(Literal::U32(word)) => self.b.u32(word & 1),
                _ => {
                    let one = self.b.u32(1);
                    self.b.bin(Bo::And, value, one)
                }
            },
            Reg::S(r) if r == EXEC + 1 && !self.program.wave32 && !self.within(value, 0, 4) => {
                self.b.u32(0)
            }
            _ => value,
        }
    }

    fn put(&mut self, reg: Reg, value: Handle<E>) {
        let pointer = self.local(reg);
        let value = self.own_lane(reg, value);
        // Where a group's waves take turns, a thread of a wave whose turn it is not walks
        // the block for its barriers alone, and keeps what its registers held.
        let value = match self.turn() {
            Some(here) => {
                let old = self.b.load(pointer);
                self.b.select(here, value, old)
            }
            None => value,
        };
        self.b.push(Statement::Store { pointer, value });
        self.blk.defined.insert(reg);
        self.wave.shared_wave.wrote(reg);
        self.wave.waved.remove(&reg);
    }

    fn vreg(&mut self, pc: u32, n: u8) -> Value {
        if let Some(Waved::Foreign(_)) = self.wave.waved.get(&Reg::V(n)) {
            return Err(NotTranslated::Descriptor {
                pc,
                what: "another lane's value read outside a fold over the wave",
            });
        }
        Ok(self.get(pc, Reg::V(n)))
    }

    /// The fold `name`'s steps make of `bits` over the lanes of the wave that run: the whole
    /// fold, or the running one up to this lane. Where an invocation is the whole wave it is
    /// this lane's own value.
    fn collective(
        &mut self,
        name: &str,
        how: naga::CollectiveOperation,
        bits: Handle<E>,
    ) -> Option<Handle<E>> {
        let (op, kind, half) = fold_of(name)?;
        if how != naga::CollectiveOperation::Reduce && op != naga::SubgroupOperation::Add {
            return None;
        }
        if !self.wave.subgroups {
            self.note("a fold over the wave's lanes read as this lane's");
            let zero = self.b.u32(0);
            return Some(match how {
                naga::CollectiveOperation::ExclusiveScan => zero,
                _ => bits,
            });
        }
        if self.wave.shared_wave.threads.is_some() {
            return self.shared_fold(name, how, bits);
        }
        let argument = match (kind, half) {
            (ScalarKind::Float, true) => self.half(bits, false),
            (ScalarKind::Float, false) => self.b.float(bits),
            (ScalarKind::Sint, _) => self.b.sint(bits),
            _ => bits,
        };
        let ty = self.ty(TypeInner::Scalar(Scalar { kind, width: 4 }));
        let result = self.b.result(E::SubgroupOperationResult { ty });
        self.b.push(Statement::SubgroupCollectiveOperation {
            op,
            collective_op: how,
            argument,
            result,
        });
        self.wave.wave_ops = true;
        Some(match (kind, half) {
            (ScalarKind::Uint, _) => result,
            (_, true) => {
                let wide = self.b.bits(result);
                self.narrow(wide)
            }
            _ => self.b.bits(result),
        })
    }

    /// A lane mask as the wave holds it: each lane's own bit of `low`, in the two dwords of a
    /// mask of 64 lanes.
    fn ballot(&mut self, low: Handle<E>) -> [Handle<E>; 2] {
        let one = self.b.u32(1);
        let bit = self.b.bin(Bo::And, low, one);
        if self.wave.shared_wave.threads.is_some() {
            if let Some(words) = self.shared_ballot(bit) {
                return words;
            }
        }
        let predicate = self.b.ne0(bit);
        let result = self.b.result(E::SubgroupBallotResult);
        self.b.push(Statement::SubgroupBallot {
            result,
            predicate: Some(predicate),
        });
        self.wave.wave_ops = true;
        [self.b.index(result, 0), self.b.index(result, 1)]
    }

    /// `bits` as the lane numbered `index` of this lane's subgroup holds it.
    fn gather(&mut self, bits: Handle<E>, index: Handle<E>) -> Handle<E> {
        if self.wave.shared_wave.threads.is_some() {
            return self.shared_gather(bits, index);
        }
        let ty = self.ty(TypeInner::Scalar(Scalar::U32));
        let result = self.b.result(E::SubgroupOperationResult { ty });
        self.b.push(Statement::SubgroupGather {
            mode: naga::GatherMode::Shuffle(index),
            argument: bits,
            result,
        });
        self.wave.wave_ops = true;
        result
    }

    /// This lane's number in its subgroup.
    fn lane_number(&mut self) -> Handle<E> {
        if self.wave.shared_wave.threads.is_some() || self.wave.private_lanes {
            return self.wave_lane();
        }
        let global = match self.wave.lane {
            Some(global) => global,
            None => {
                let ty = self.ty(TypeInner::Scalar(Scalar::U32));
                let global = self.private("lane".to_owned(), ty);
                self.wave.lane = Some(global);
                global
            }
        };
        let pointer = self.global(global);
        self.b.load(pointer)
    }

    /// The pixel's position, as the stage gives it.
    fn position(&mut self) -> Handle<E> {
        let global = match self.io.frag_coord {
            Some(global) => global,
            None => {
                let ty = vector(&mut self.module, VectorSize::Quad, Scalar::F32);
                let global = self.private("frag_coord".to_owned(), ty);
                self.io.frag_coord = Some(global);
                global
            }
        };
        let pointer = self.global(global);
        self.b.load(pointer)
    }

    fn sreg(&mut self, pc: u32, r: u8) -> Value {
        match self.blk.state.get(usize::from(r)).cloned() {
            Some(Sym::Word(at)) => self.table_word(pc, r, &at),
            // Only some paths gave the register a table's word: a number where every table
            // load read its words as numbers, which the next lowering does.
            Some(Sym::Mixed) if !self.blk.eager => Err(NotTranslated::Descriptor {
                pc,
                what: MIXED_NUMBER,
            }),
            _ => Ok(self.get(pc, Reg::S(r))),
        }
    }

    /// A table's word read as a number: the dword of the table's own memory, where a descriptor
    /// states an image's size or a buffer's length.
    fn table_word(&mut self, pc: u32, r: u8, at: &Loc) -> Value {
        if let Some(stated) = self.pair_word(at) {
            return Ok(stated);
        }
        let key = Loc {
            root: at.root,
            path: at.path.clone(),
            offset: 0,
            index: None,
        };
        let global = match self.res.tables.get(&key) {
            Some(&global) => global,
            None => {
                let inner = self.rows(TABLE_SLOTS * SLOT_DWORDS / 4);
                let global = self.bound(
                    format!("table{}", self.res.tables.len()),
                    inner,
                    naga::AddressSpace::Uniform,
                    ResourceKind::TableWords,
                    Some(key.clone()),
                );
                self.res.tables.insert(key, global);
                global
            }
        };
        let pointer = self.global(global);
        let cell = match at.index {
            None => {
                let word = at.offset / 4;
                if word >= TABLE_SLOTS * SLOT_DWORDS {
                    return Err(NotTranslated::Descriptor {
                        pc,
                        what: "a table's word past the entries a table is bound with",
                    });
                }
                let row = self.b.index(pointer, word / 4);
                self.b.index(row, word % 4)
            }
            // An indexed load left the word's place in its table beside the register.
            Some(_) => {
                let place = self.get(pc, Reg::Place(r));
                let (two, three) = (self.b.u32(2), self.b.u32(3));
                let (row, column) = (
                    self.b.bin(Bo::ShiftRight, place, two),
                    self.b.bin(Bo::And, place, three),
                );
                let row = self.b.emit(E::Access {
                    base: pointer,
                    index: row,
                });
                self.b.emit(E::Access {
                    base: row,
                    index: column,
                })
            }
        };
        Ok(self.b.load(cell))
    }

    /// Whether this lane runs: its bit of the lane mask, in a wave whose turn it is. The bit is
    /// bit 0 where an invocation holds its own lane's bit alone, and the one at the lane's
    /// number in a wave kept whole.
    fn active(&mut self) -> Handle<E> {
        let exec = self.raw(Reg::S(EXEC));
        if self.wave.exact {
            let high = (!self.program.wave32).then(|| self.raw(Reg::S(EXEC + 1)));
            return self.lane_bit(exec, high);
        }
        let one = self.b.u32(1);
        let bit = self.b.bin(Bo::And, exec, one);
        let runs = self.b.ne0(bit);
        match self.turn() {
            Some(here) => self.b.bin(Bo::LogicalAnd, runs, here),
            None => runs,
        }
    }

    /// Writes a vector register, in an active lane only where the program masks lanes.
    fn vput(&mut self, n: u8, value: Handle<E>) {
        let value = match self.blk.masked {
            true => {
                let (active, old) = (self.active(), self.raw(Reg::V(n)));
                self.b.select(active, value, old)
            }
            false => value,
        };
        self.put(Reg::V(n), value);
        *self.blk.versions.entry(n).or_default() += 1;
        self.blk.permuted.remove(&n);
    }

    /// A scalar source's dword.
    fn sv(&mut self, pc: u32, operand: Operand) -> Value {
        if let Some(r) = sym::register(operand) {
            return self.sreg(pc, r);
        }
        Ok(match operand {
            Operand::Null => self.b.u32(0),
            Operand::Int(n) => self.b.u32(n as u32),
            Operand::Float(word) | Operand::Literal(word) => self.b.u32(word),
            Operand::Scc => self.get(pc, Reg::Scc),
            Operand::Vccz | Operand::Execz => {
                let base = if operand == Operand::Vccz { VCC } else { EXEC };
                let any = self.mask_any(pc, base)?;
                let none = self.b.lnot(any);
                self.b.flag(none)
            }
            Operand::Vgpr(n) => self.vreg(pc, n)?,
            // ⚠ The wave that last left the ordered section, which the wait for a turn
            // compares with a word of its own: run in no order no wave is tracked, and a wait
            // the program enters on this nought is a loop no turn ends, which the lowering's
            // count of loops not shown to end names.
            Operand::PopsExitingWaveId if self.io.leftovers.ordered => {
                self.note(UNORDERED);
                self.b.u32(0)
            }
            _ => {
                return Err(NotTranslated::Operand {
                    pc,
                    operand: operand.to_string(),
                })
            }
        })
    }

    /// A 64-bit scalar source as its two dwords: a register pair, or a constant extended.
    fn sv64(&mut self, pc: u32, operand: Operand) -> Result<[Handle<E>; 2], NotTranslated> {
        if let Some(r) = sym::register(operand) {
            return Ok([self.sreg(pc, r)?, self.sreg(pc, r + 1)?]);
        }
        Ok(match operand {
            Operand::Null => [self.b.u32(0), self.b.u32(0)],
            Operand::Int(n) => [self.b.u32(n as u32), self.b.u32((n >> 31) as u32)],
            Operand::Literal(word) => [self.b.u32(word), self.b.u32(0)],
            _ => {
                return Err(NotTranslated::Operand {
                    pc,
                    operand: operand.to_string(),
                })
            }
        })
    }

    fn sput(&mut self, pc: u32, dst: Operand, value: Handle<E>) -> Done {
        match (sym::register(dst), dst) {
            (Some(r), _) => self.put(Reg::S(r), value),
            (None, Operand::Null) => {}
            (None, _) => {
                return Err(NotTranslated::Operand {
                    pc,
                    operand: dst.to_string(),
                })
            }
        }
        Ok(())
    }

    fn sput64(&mut self, pc: u32, dst: Operand, value: [Handle<E>; 2]) -> Done {
        match (sym::register(dst), dst) {
            (Some(r), _) => {
                self.put(Reg::S(r), value[0]);
                self.put(Reg::S(r + 1), value[1]);
            }
            (None, Operand::Null) => {}
            (None, _) => {
                return Err(NotTranslated::Operand {
                    pc,
                    operand: dst.to_string(),
                })
            }
        }
        Ok(())
    }

    fn scc(&mut self, condition: Handle<E>) {
        let flag = self.b.flag(condition);
        self.put(Reg::Scc, flag);
    }

    fn scc_set(&mut self, pc: u32) -> Handle<E> {
        let scc = self.get(pc, Reg::Scc);
        self.b.ne0(scc)
    }

    /// Whether a lane mask has any lane set: both halves of a 64-lane mask, the low one of a 32-lane.
    // ponytail: where an invocation holds its own lane's bit alone it stands for the wave, and
    // a vote over the wave is that bit; a wave kept whole holds the whole mask and votes as the
    // wave does.
    fn mask_any(&mut self, pc: u32, base: u8) -> Value {
        let mut bits = self.sreg(pc, base)?;
        if !self.program.wave32 {
            let high = self.sreg(pc, base + 1)?;
            bits = self.b.bin(Bo::InclusiveOr, bits, high);
        }
        Ok(self.b.ne0(bits))
    }

    /// This lane's bit of the mask in register `base`.
    fn mask_bit(&mut self, pc: u32, base: u8) -> Value {
        let mask = self.sreg(pc, base)?;
        if self.wave.exact {
            let high = match self.program.wave32 {
                true => None,
                false => Some(self.sreg(pc, base + 1)?),
            };
            return Ok(self.lane_bit(mask, high));
        }
        let one = self.b.u32(1);
        let bit = self.b.bin(Bo::And, mask, one);
        Ok(self.b.ne0(bit))
    }

    /// Writes a comparison's result as a lane mask: this lane's bit where it is active and
    /// nothing of the other lanes, or in a wave kept whole the bit of every lane, gathered.
    fn put_mask(&mut self, base: u8, condition: Handle<E>) {
        let active = self.active();
        let bit = self.b.bin(Bo::LogicalAnd, condition, active);
        let low = self.b.flag(bit);
        if self.wave.exact {
            // The wave's own mask: every lane's bit, gathered.
            let [low, high] = self.wave_ballot(low);
            self.put(Reg::S(base), low);
            if !self.program.wave32 {
                self.put(Reg::S(base + 1), high);
            }
        } else {
            self.put(Reg::S(base), low);
            if !self.program.wave32 {
                let zero = self.b.u32(0);
                self.put(Reg::S(base + 1), zero);
            }
        }
        self.wave.shared_wave.masks.insert(base);
    }

    /// Clears this lane's bit of the lane mask where `condition` fails.
    fn narrow_exec(&mut self, condition: Handle<E>) {
        if self.wave.exact {
            // The lanes that run and pass: no other lane's bit is in the mask they leave.
            return self.put_mask(EXEC, condition);
        }
        let exec = self.raw(Reg::S(EXEC));
        let (all, others) = (self.b.u32(u32::MAX), self.b.u32(!1));
        let keep = self.b.select(condition, all, others);
        let value = self.b.bin(Bo::And, exec, keep);
        self.put(Reg::S(EXEC), value);
    }

    /// Whether a mask a scalar instruction wrote holds a lane, as the wave sees it. A pixel
    /// program takes the lanes it kills out of its live mask and leaves if no lane of the wave
    /// is left; a lane killed whose neighbours live runs on as their helper, so here the wave
    /// always holds one, and the lane is discarded where the program ends. Any other mask is
    /// this lane's own bit.
    fn lanes_left(&mut self, pc: u32, [dst, a, b]: [Operand; 3], value: Handle<E>) -> Handle<E> {
        let kill = self.blk.kills.contains(&pc)
            && sym::register(dst).is_some_and(|r| r != EXEC && r != VCC)
            && sym::register(dst) == sym::register(a)
            && sym::register(b) == Some(EXEC);
        match kill {
            true => self.b.emit(E::Literal(Literal::Bool(true))),
            false => self.b.ne0(value),
        }
    }

    /// A lane mask in whole-quad mode, as this lane holds it: its own bit, set too where a
    /// lane of its quad is in the mask. A pixel program asks for it to keep the lanes it killed
    /// running as helpers, and here such a lane runs on whether or not its quad holds a live
    /// one: where it holds none, nothing reads what the lane computes. Elsewhere the mask is
    /// the wave's at entry, with this lane in it.
    fn whole_quad(&mut self, low: Handle<E>) -> Handle<E> {
        if !self.io.fragment {
            return low;
        }
        let one = self.b.u32(1);
        self.b.bin(Bo::InclusiveOr, low, one)
    }

    /// A mesh thread's number in its group, and its group's number.
    fn mesh_ids(&mut self, mesh: Mesh) -> (Handle<E>, Handle<E>) {
        let pointer = self.global(mesh.thread);
        let thread = self.b.load(pointer);
        let pointer = self.global(mesh.group);
        (thread, self.b.load(pointer))
    }

    fn export_global(&mut self, target: u8) -> Handle<naga::GlobalVariable> {
        if let Some(&global) = self.io.exports.get(&target) {
            return global;
        }
        let ty = vector(&mut self.module, VectorSize::Quad, Scalar::F32);
        let global = self.private(format!("out{target}"), ty);
        self.io.exports.insert(target, global);
        global
    }

    /// `if condition { inside }`, the statements `inside` writes.
    fn when(&mut self, condition: Handle<E>, inside: impl FnOnce(&mut Self) -> Done) -> Done {
        self.b.open();
        let written = inside(self);
        let accept = self.b.close();
        self.b.push(Statement::If {
            condition,
            accept,
            reject: Block::new(),
        });
        written
    }

    /// One axis of a compute thread's number (`which` 0) or of its group's (1).
    fn launch_number(&mut self, which: usize, axis: u32) -> Handle<E> {
        let Some(ids) = self.io.ids else {
            return self.b.u32(0);
        };
        let pointer = self.global(ids[which]);
        let cell = self.b.index(pointer, axis);
        self.b.load(cell)
    }

    /// Runs what `inside` writes in an active lane only, where the program masks lanes.
    fn when_active(&mut self, inside: impl FnOnce(&mut Self) -> Done) -> Done {
        let active = self.blk.masked.then(|| self.active());
        if active.is_some() {
            self.b.open();
        }
        let done = inside(self);
        if let Some(condition) = active {
            let accept = self.b.close();
            self.b.push(Statement::If {
                condition,
                accept,
                reject: Block::new(),
            });
        }
        done
    }

    /// Stores each value through its pointer, in an active lane only where the program masks lanes.
    fn guarded(&mut self, stores: Vec<(Handle<E>, Handle<E>)>) {
        let active = self.blk.masked.then(|| self.active());
        if active.is_some() {
            self.b.open();
        }
        for (pointer, value) in stores {
            self.b.push(Statement::Store { pointer, value });
        }
        if let Some(condition) = active {
            let accept = self.b.close();
            self.b.push(Statement::If {
                condition,
                accept,
                reject: Block::new(),
            });
        }
    }
}
