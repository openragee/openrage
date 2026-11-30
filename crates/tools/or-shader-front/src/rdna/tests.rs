//! Every input is assembled here from the encodings' field layouts; none comes from a game file.

use naga::valid::{Capabilities, ValidationFlags, Validator};
use or_io::gta5::shaders::xdat::{XdatProgram, XdatStage};

use super::*;

mod equal;
mod exact;
mod hand;
mod interp;
mod link;
mod pass_aa;
mod pass_ac;
mod pass_ad;
mod pass_rt;
mod pass_rt_body;
mod pass_rt_query;
mod pass_rt_walk;
mod pass_rt_wave;
mod pass_rt_wave_walk;
mod pass_w;
mod pass_y;

const S_ENDPGM: u32 = 0xBF81_0000;
const ONE: u32 = 0x3F80_0000;
/// Operand codes: VGPR `n` is 256 + n, and 255 says a literal word follows.
const V: u32 = 256;
const LITERAL: u32 = 255;
/// The inline constant 1.0.
const F_ONE: u32 = 242;

fn sopp(op: u32, imm: u16) -> u32 {
    0xBF80_0000 | op << 16 | u32::from(imm)
}

fn sop1(op: u32, dst: u32, src: u32) -> u32 {
    0xBE80_0000 | dst << 16 | op << 8 | src
}

fn sop2(op: u32, dst: u32, src0: u32, src1: u32) -> u32 {
    0x8000_0000 | op << 23 | dst << 16 | src1 << 8 | src0
}

fn sopk(op: u32, dst: u32, imm: u16) -> u32 {
    0xB000_0000 | op << 23 | dst << 16 | u32::from(imm)
}

fn vop1(op: u32, dst: u32, src: u32) -> u32 {
    0x7E00_0000 | dst << 17 | op << 9 | src
}

fn vop2(op: u32, dst: u32, src0: u32, src1: u32) -> u32 {
    op << 25 | dst << 17 | src1 << 9 | src0
}

fn vop3(op: u32, dst: u32, srcs: [u32; 3], abs: u32, neg: u32) -> [u32; 2] {
    [
        0xD400_0000 | op << 16 | abs << 8 | dst,
        srcs[0] | srcs[1] << 9 | srcs[2] << 18 | neg << 29,
    ]
}

fn vintrp(op: u32, dst: u32, attr: u32, chan: u32, src: u32) -> u32 {
    0xC800_0000 | dst << 18 | op << 16 | attr << 10 | chan << 8 | src
}

/// An export of four VGPRs to `target`, marked as the last.
fn exp(target: u32, srcs: [u8; 4]) -> [u32; 2] {
    [
        0xF800_0000 | 1 << 11 | target << 4 | 0xF,
        u32::from_le_bytes(srcs),
    ]
}

const V_MOV: u32 = 0x01;
const V_ADD_F32: u32 = 0x03;
const V_MAD_F32: u32 = 0x141;
const S_BRANCH: u32 = 2;
const S_CBRANCH_SCC1: u32 = 5;
const POS0: u32 = 12;

fn text(words: &[u32]) -> Vec<String> {
    (decode(words).unwrap().iter())
        .map(|(_, inst)| inst.to_string())
        .collect()
}

/// Validates `module`, then has every writer a device compiles a module with write it: one
/// that validates and that a backend cannot be given is no translation.
fn validate(module: &naga::Module) {
    use naga::back::{hlsl, msl, spv, wgsl};
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(module)
        .unwrap();
    let options = spv::Options {
        lang_version: (1, 3),
        capabilities: None,
        ..Default::default()
    };
    spv::write_vec(module, &info, &options, None).unwrap();
    wgsl::write_string(module, &info, wgsl::WriterFlags::empty()).unwrap();
    let options = msl::Options {
        lang_version: (3, 0),
        fake_missing_bindings: true,
        ..Default::default()
    };
    msl::write_string(module, &info, &options, &msl::PipelineOptions::default()).unwrap();
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V6_0,
        fake_missing_bindings: true,
        ..Default::default()
    };
    let mut text = String::new();
    hlsl::Writer::new(&mut text, &options, &hlsl::PipelineOptions::default())
        .write(module, &info, None)
        .unwrap();
}

#[test]
fn published_encodings_disassemble_to_their_assembly() {
    assert_eq!(
        text(&[0x7E00_0301, 0x0600_0501, 0xBE80_0301, 0xBE84_2104, S_ENDPGM]),
        [
            "v_mov_b32 v0, v1",
            "v_add_f32 v0, v1, v2",
            "s_mov_b32 s0, s1",
            "s_swappc_b64 s4, s4",
            "s_endpgm",
        ]
    );
}

#[test]
fn an_instruction_cut_short_or_of_no_family_is_said() {
    assert_eq!(
        decode_one(&[vop1(V_MOV, 0, LITERAL)], 0),
        Err(DecodeError::Truncated {
            pc: 0,
            family: Family::Vop1,
            need: 2
        })
    );
    assert_eq!(
        decode_one(&[], 0),
        Err(DecodeError::OutOfRange { pc: 0, len: 0 })
    );
    assert_eq!(text(&[0xC000_0000]), [".long 0xc0000000"]);
    // A number its family does not define keeps its family and number.
    assert_eq!(text(&[sopp(0x7F, 0)]), ["sopp_0x7f"]);
}

#[test]
fn a_graph_that_leaves_the_code_is_refused() {
    assert_eq!(
        Cfg::build(&[sopp(S_BRANCH, 5), S_ENDPGM]),
        Err(CfgError::Target {
            pc: 0,
            target: 6,
            len: 2
        })
    );
    assert_eq!(
        Cfg::build(&[sopp(S_BRANCH, 0xFFFE)]),
        Err(CfgError::Target {
            pc: 0,
            target: -1,
            len: 1
        })
    );
    assert_eq!(
        Cfg::build(&[vop1(V_MOV, 0, V + 1)]),
        Err(CfgError::RunsOff { pc: 1 })
    );
    assert_eq!(
        Cfg::build(&[0xC000_0000]),
        Err(CfgError::Undecoded {
            pc: 0,
            word: 0xC000_0000
        })
    );
    // The branch lands on the literal of the two-word instruction at word 1.
    assert_eq!(
        Cfg::build(&[
            sopp(S_CBRANCH_SCC1, 1),
            vop1(V_MOV, 0, LITERAL),
            S_ENDPGM,
            S_ENDPGM
        ]),
        Err(CfgError::Overlap { pc: 1, inside: 2 })
    );
}

fn program(kind: ShaderKind, words: Vec<u32>) -> Program {
    Program {
        kind,
        slot: 0,
        words,
        wave32: false,
        // Attribute `n` is the vertex stage's parameter `n + 1`.
        inputs: (1..4).map(|slot| PixelInput { slot, flags: 2 }).collect(),
        vertex_inputs: vec![VertexInput {
            register: 0,
            mask: 0b0111,
            component_type: 3,
        }],
        // A pixel program reads the position's x and y, then the facing.
        position_read: 0b0011,
        front_face: true,
        launch: None,
    }
}

fn sopc(op: u32, src0: u32, src1: u32) -> u32 {
    0xBF00_0000 | op << 16 | src1 << 8 | src0
}

fn vopc(op: u32, src0: u32, src1: u32) -> u32 {
    0x7C00_0000 | op << 17 | src1 << 9 | src0
}

/// A scalar memory instruction with an immediate offset and no offset register.
fn smem(op: u32, data: u32, base: u32, offset: u32) -> [u32; 2] {
    [
        0xF400_0000 | op << 18 | data << 6 | (base / 2),
        offset | 0x7D << 25,
    ]
}

const S_MOVK: u32 = 0x0;
const S_CMP_EQ_U32: u32 = 0x6;
const S_CBRANCH_SCC0: u32 = 4;
const S_LOAD_X4: u32 = 0x2;
const S_LOAD_X8: u32 = 0x3;
const V_CMPX_GT_F32: u32 = 0x14;
const F_HALF: u32 = 240;
/// The inline integers 0, 1 and -1.
const I_ZERO: u32 = 128;
const I_ONE: u32 = 129;
const I_MINUS_ONE: u32 = 193;

fn lowered(kind: ShaderKind, words: Vec<u32>) -> Lowered {
    let lowered = translate(&program(kind, words)).unwrap();
    validate(&lowered.module);
    lowered
}

fn refusal(kind: ShaderKind, words: Vec<u32>) -> RdnaError {
    translate(&program(kind, words)).unwrap_err()
}

/// Whether any statement of `block`, nested ones included, satisfies `wanted`.
fn holds(block: &naga::Block, wanted: &dyn Fn(&naga::Statement) -> bool) -> bool {
    use naga::Statement as S;
    block.iter().any(|statement| {
        wanted(statement)
            || match statement {
                S::Block(inner) => holds(inner, wanted),
                S::If { accept, reject, .. } => holds(accept, wanted) || holds(reject, wanted),
                S::Loop {
                    body, continuing, ..
                } => holds(body, wanted) || holds(continuing, wanted),
                _ => false,
            }
    })
}

/// The function the entry point calls, which holds the program's own statements.
fn body(module: &naga::Module) -> &naga::Function {
    module.functions.iter().next().unwrap().1
}

#[test]
fn a_vertex_program_of_arithmetic_and_exports_is_a_valid_module() {
    let mad = vop3(V_MAD_F32, 2, [V, V + 1, F_ONE], 0, 0b001);
    let position = exp(POS0, [0, 1, 2, 2]);
    let param = exp(32 + 3, [2, 2, 0, 1]);
    let words = vec![
        vop1(V_MOV, 0, LITERAL),
        ONE,
        vop2(V_ADD_F32, 1, F_ONE, 0),
        mad[0],
        mad[1],
        position[0],
        position[1],
        param[0],
        param[1],
        S_ENDPGM,
    ];
    let module = lowered(ShaderKind::Vertex, words).module;
    let entry = &module.entry_points[0];
    assert_eq!(entry.stage, naga::ShaderStage::Vertex);
    let result = entry.function.result.as_ref().unwrap();
    let naga::TypeInner::Struct { members, .. } = &module.types[result.ty].inner else {
        panic!("the result is not a struct");
    };
    let bindings: Vec<_> = members.iter().map(|m| m.binding.clone().unwrap()).collect();
    assert!(matches!(
        bindings.as_slice(),
        [
            naga::Binding::BuiltIn(naga::BuiltIn::Position { .. }),
            naga::Binding::Location { location: 3, .. }
        ]
    ));
}

/// An image instruction of dimension `dim` whose address and data start at `v0`; `flags` holds
/// the bits of 16-bit addresses (30) and data (31).
fn mimg(name: &str, dim: u32, dmask: u32, flags: u32) -> [u32; 2] {
    let number = op(opcodes::MIMG, name);
    [
        0xF000_0000 | (number & 0x7F) << 18 | number >> 7 | dmask << 8 | dim << 3,
        (8 / 4) << 16 | (16 / 4) << 21 | flags,
    ]
}

/// A shared-memory instruction at the address in `v0` plus `offset` bytes, with data and destination `v1`.
fn ds(name: &str, offset: u32) -> [u32; 2] {
    let number = op(opcodes::DS, name);
    [0xD800_0000 | number << 18 | offset, 1 << 8 | 1 << 24]
}

/// The number of a mnemonic in its family's table.
fn op(table: &[(u16, &str)], name: &str) -> u32 {
    u32::from(table.iter().find(|row| row.1 == name).unwrap().0)
}

/// The number of a mnemonic of the three-source family.
fn op3(name: &str) -> u32 {
    u32::from(opcodes::VOP3.iter().find(|row| row.1 == name).unwrap().0)
}

#[test]
fn a_back_face_reads_nought_in_the_facing_register_as_the_game_s_dword_test_expects() {
    // As a double-sided program flips its normal: vcc = v4 != 0; v0 = vcc ? 1.0 : 0; export v0.
    let colour = exp(0, [0, 0, 0, 0]);
    let words = vec![
        vopc(op(opcodes::VOPC, "v_cmp_lg_u32"), 128, 4),
        vop1(V_MOV, 1, F_ONE),
        vop2(op(opcodes::VOP2, "v_cndmask_b32"), 0, 128, 1),
        colour[0],
        colour[1],
        S_ENDPGM,
    ];
    let module = lowered(ShaderKind::Pixel, words).module;
    let all: Vec<_> = body(&module).expressions.iter().map(|(_, e)| e).collect();
    let literal = |e: naga::Handle<naga::Expression>| match body(&module).expressions[e] {
        naga::Expression::Literal(naga::Literal::U32(word)) => Some(word),
        _ => None,
    };
    let facing: Vec<_> = (all.iter())
        .filter_map(|e| match e {
            naga::Expression::Select { accept, reject, .. } => {
                Some((literal(*accept), literal(*reject)))
            }
            _ => None,
        })
        .filter(|(accept, _)| *accept == Some(ONE))
        .collect();
    // Minus one is a dword that is not nought: the dword test would take a back face for a front.
    assert!(facing.contains(&(Some(ONE), Some(0))), "{facing:?}");
    assert!(
        !facing.contains(&(Some(ONE), Some((-1f32).to_bits()))),
        "{facing:?}"
    );
}

#[test]
fn the_corrections_the_published_encodings_made_hold() {
    let len = |words: &[u32]| decode_one(words, 0).unwrap().1;
    // `v_fmaak_f32` carries its constant in a second word.
    assert_eq!(len(&[vop2(0x2D, 0, V, 1), ONE]), 2);
    // The `sdwa` code means nothing in a scalar field and takes no word.
    assert_eq!(len(&[sop1(3, 0, 249)]), 1);
    assert_eq!(text(&[sopp(0x28, 0)]), ["s_ttracedata_imm"]);
    // A buffer opcode's eighth bit is bit 25 of the first word.
    let (inst, _) = decode_one(&[0xE000_0000 | 1 << 25, 0], 0).unwrap();
    assert_eq!(inst.op().map(|op| op.number), Some(0x80));
    // A global offset is signed: twelve set bits are -1.
    let (inst, _) = decode_one(&[0xDC00_8FFF, 0], 0).unwrap();
    assert!(matches!(inst, Inst::Flat { offset: -1, .. }));
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// One block whose used slot is `slot` and whose code range is six descriptor words, `words`, then filler to whole 64-byte lines.
fn stage(slot: usize, stage_word: u32, words: &[u32]) -> XdatStage {
    const EMPTY: u64 = 0xDEAD_BEEF_DEAD_BEEF;
    const CODE_OFFSET: usize = 0x300;
    let mut code = vec![0xD580_0000, 0x03FE_0000, 0, 0xD580_0000, 0x03FF_0000, 0];
    code.extend_from_slice(words);
    code.push(S_CODE_END);
    while !code.len().is_multiple_of(16) {
        code.push(S_CODE_END);
    }
    let start = 0x10 + CODE_OFFSET;
    let mut m = vec![0u8; start + 4 * code.len() + 16];
    let len = m.len();
    m[..4].copy_from_slice(b"FSSM");
    put32(&mut m, 4, 0x101);
    put32(&mut m, 8, (len - 16) as u32);
    put32(&mut m, 0x10, 6);
    for s in 0..12 {
        put64(&mut m, 0x18 + 8 * s, if s == slot { 0xB0 } else { EMPTY });
    }
    put32(&mut m, 0x78, 0x3_0002);
    put64(&mut m, 0xC0, CODE_OFFSET as u64);
    put64(&mut m, 0xC8, 4 * code.len() as u64);
    put32(&mut m, 0xD8, 0xC);
    put64(&mut m, 0xE8, (CODE_OFFSET + 4 * code.len()) as u64);
    put32(&mut m, 0x100, stage_word);
    for (i, w) in code.iter().enumerate() {
        put32(&mut m, start + 4 * i, *w);
    }
    XdatStage {
        slot,
        stage_word,
        package: m,
        code: start..start + 4 * code.len(),
    }
}

/// A DXBC container whose one part is `dxil`.
fn container(dxil: &[u8]) -> Vec<u8> {
    let size = 36 + 8 + dxil.len();
    let mut out = b"DXBC".to_vec();
    out.extend_from_slice(&[0; 16]);
    for word in [1, size as u32, 1, 36] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(b"DXIL");
    out.extend_from_slice(&(dxil.len() as u32).to_le_bytes());
    out.extend_from_slice(dxil);
    out
}

#[test]
fn a_container_that_is_not_one_is_refused() {
    assert_eq!(unwrap(b"FSSM"), Err(ContainerError::NotDxbc));
    assert_eq!(
        unwrap(&container(&[])[..36]),
        Err(ContainerError::Truncated {
            what: "the size the header states",
            at: 36
        })
    );
    let xdat = XdatProgram {
        program_version: 0x66,
        digest: [0; 16],
        stages: vec![stage(5, 0x2_0105, &[S_ENDPGM])],
        stub_words: 0,
    };
    let mut bytes = container(&xdat.write().unwrap());
    // The second directory entry's tag, 0x0D, becomes one no rule allows.
    let tag = 36 + 8 + 24 + 12 + 12;
    assert_eq!(bytes[tag], 0x0D);
    bytes[tag] = 0x0E;
    assert!(matches!(unwrap(&bytes), Err(ContainerError::Xdat(_))));
}

#[test]
fn a_mode_write_leaves_the_user_registers_as_they_were() {
    let words = [
        sopk(op(opcodes::SOPK, "s_setreg_imm32_b32"), 0, 0xF814),
        0,
        S_ENDPGM,
    ];
    let cfg = Cfg::build(&words).unwrap();
    let mut state = sym::entry();
    for (pc, inst) in &cfg.blocks[&0].insts {
        sym::step_at(&mut state, *pc, inst, false);
    }
    assert_eq!(state[0], sym::Sym::User(0));
    // Nor does a wait for the stores under way write the register its word has room for.
    let wait = sopk(op(opcodes::SOPK, "s_waitcnt_vscnt"), 0, 0);
    let position = exp(POS0, [0, 0, 0, 0]);
    let words = vec![
        wait,
        vop1(V_MOV, 0, F_ONE),
        position[0],
        position[1],
        S_ENDPGM,
    ];
    let (inst, _) = decode_one(&words, 0).unwrap();
    sym::step_at(&mut state, 0, &inst, false);
    assert_eq!(state[0], sym::Sym::User(0));
    lowered(ShaderKind::Vertex, words);
}

/// How many statements of `block`, nested ones included, satisfy `wanted`.
fn count(block: &naga::Block, wanted: &dyn Fn(&naga::Statement) -> bool) -> usize {
    use naga::Statement as S;
    (block.iter())
        .map(|statement| {
            usize::from(wanted(statement))
                + match statement {
                    S::Block(inner) => count(inner, wanted),
                    S::If { accept, reject, .. } => count(accept, wanted) + count(reject, wanted),
                    S::Loop {
                        body, continuing, ..
                    } => count(body, wanted) + count(continuing, wanted),
                    _ => 0,
                }
        })
        .sum()
}

/// What `work` gives on a thread with the stack a process's first thread has where it is smallest.
fn on_a_small_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    (std::thread::Builder::new().stack_size(1 << 20))
        .spawn(work)
        .unwrap()
        .join()
        .unwrap()
}

/// `depth` compares, each of which leaves for the export or goes on to the next: `depth - 1` nested ifs.
fn nested_ifs(depth: u16) -> Vec<u32> {
    let mut words = vec![vop1(V_MOV, 0, F_ONE)];
    for i in 0..depth {
        words.push(sopc(S_CMP_EQ_U32, 0, I_ONE));
        words.push(sopp(S_CBRANCH_SCC1, 2 * (depth - i) - 2));
    }
    words.extend(exp(0, [0, 0, 0, 0]));
    words.push(S_ENDPGM);
    words
}

#[test]
fn a_program_longer_than_any_shipped_is_refused_before_it_is_lowered() {
    let mut words = vec![sopp(op(opcodes::SOPP, "s_nop"), 0); 1 << 18];
    words.push(S_ENDPGM);
    let RdnaError::NotTranslated(long) = refusal(ShaderKind::Pixel, words) else {
        panic!("not a refusal of the lowering");
    };
    assert_eq!(long.name(), "a program of more than 262,144 words");
}

/// How deep the ifs, loops and switches of `block` nest.
fn deepest(block: &naga::Block) -> usize {
    use naga::Statement as S;
    (block.iter())
        .map(|statement| match statement {
            S::Block(inner) => deepest(inner),
            S::If { accept, reject, .. } => 1 + deepest(accept).max(deepest(reject)),
            S::Loop { body, .. } => 1 + deepest(body),
            S::Switch { cases, .. } => {
                1 + cases
                    .iter()
                    .map(|case| deepest(&case.body))
                    .max()
                    .unwrap_or(0)
            }
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn ifs_nested_to_any_depth_translate_on_a_small_stack() {
    for depth in [8, 17, 18, 60, 90, 120, 4000] {
        let (notes, functions, nest) = on_a_small_stack(move || {
            let out = translate(&program(ShaderKind::Pixel, nested_ifs(depth))).unwrap();
            validate(&out.module);
            let nest = (out.module.functions.iter()).map(|(_, function)| deepest(&function.body));
            (
                out.approximations,
                out.module.functions.len(),
                nest.max().unwrap_or(0),
            )
        });
        // A deep nest is spread over functions, none of which nests deeper than a reader of
        // the module is sure to follow; past what the walk follows the blocks run in a
        // dispatch loop, whose statements nest no deeper either.
        let dispatched = notes.keys().any(|note| note.starts_with("a dispatch loop"));
        assert_eq!(dispatched, depth > 90, "{depth}");
        assert_eq!(functions > 1, (18..=90).contains(&depth), "{depth}");
        assert!(nest <= 16, "{depth} nests {nest} deep");
    }
}

/// `module` as the HLSL Direct3D 12 is given.
fn hlsl_of(module: &naga::Module) -> String {
    use naga::back::hlsl;
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(module)
        .unwrap();
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V6_0,
        fake_missing_bindings: true,
        ..Default::default()
    };
    let mut text = String::new();
    hlsl::Writer::new(&mut text, &options, &hlsl::PipelineOptions::default())
        .write(module, &info, None)
        .unwrap();
    text
}

#[test]
fn a_sample_at_the_first_level_is_written_as_direct3d_compiles_it() {
    // Direct3D has `SampleLevelZero` on no texture but as `SampleCmpLevelZero`.
    for (name, compared) in [("image_sample_lz", false), ("image_sample_c_lz", true)] {
        let (image, sampler) = (smem(S_LOAD_X8, 8, 2, 0x40), smem(S_LOAD_X4, 16, 2, 0x20));
        let (read, target) = (mimg(name, 1, 0b0001, 0), exp(0, [0, 0, 0, 0]));
        let mut words = vec![image[0], image[1], sampler[0], sampler[1]];
        words.extend((0..4).map(|v| vop1(V_MOV, v, F_ONE)));
        words.extend([read[0], read[1], target[0], target[1], S_ENDPGM]);
        let text = hlsl_of(&lowered(ShaderKind::Pixel, words).module);
        assert!(!text.contains(".SampleLevelZero("), "{name}");
        assert_eq!(text.contains("CmpLevelZero("), compared, "{name}");
    }
}
