use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::ir::{BinOp, Const, Kind, Scalar, TypeKey, UnOp, Var, VmType};
use crate::gta6::script::program::{ImportRow, MethodRow, SlotRow, TypeRow};
use crate::gta6::script::project::{Param, ProgramInfo, Signature, TypeFacts};

const PROGRAM: u32 = 0xAABB_CCDD;
const OTHER: u32 = 0x11;
const OWN_TYPE: &str = "type_0123456789ABCDEF";

/// An instruction written by hand: the word of the opcode named, then each operand byte under the key of its place.
fn insn(name: &str, operands: &[u8]) -> Vec<u8> {
    let opcode = (0..512u16).find(|n| opcode::name(*n) == Some(name));
    let opcode = opcode.expect("an opcode of that name");
    let mut bytes = opcode.wrapping_mul(0x843D).to_le_bytes().to_vec();
    let stored = operands.iter().enumerate().map(|(place, plain)| {
        let key = 0x85 ^ 0x11u8.wrapping_mul(place as u8);
        plain.wrapping_mul(0x65) ^ key
    });
    bytes.extend(stored);
    bytes
}

fn code(insns: &[Vec<u8>]) -> Vec<u8> {
    insns.concat()
}

/// A program of one own type, one imported program with one type, and one function at 0x40.
// The type's slots: none, the function at 0x40, a builtin method of two cells in and one out, a
// function of the imported program. Its method records: one for slot 4, two for slot 5.
fn program(code: Vec<u8>) -> Program {
    let function = |import: u32, at: u32| SlotRow::Function {
        import,
        at,
        unboxes: false,
    };
    let builtin = SlotRow::Builtin {
        ty: 0,
        method: 5,
        unboxes: false,
    };
    let own = TypeRow {
        name: 0x0123_4567_89AB_CDEF,
        byte_size: 24,
        flags: 0x22,
        vtable: vec![
            SlotRow::Empty,
            function(0, 0x40),
            builtin,
            function(1, 0x20),
        ],
        methods: 0..3,
        ..TypeRow::default()
    };
    let record = |slot: u32, returns: u32| MethodRow {
        slot: Some(slot),
        returns,
        ..MethodRow::default()
    };
    let at_40 = FunctionRow {
        at: 0x40,
        end: 0x50,
        params: 3,
        locals: 4,
        returns: 2,
    };
    Program {
        program: PROGRAM,
        code,
        functions: vec![at_40],
        types: vec![own],
        imports: vec![ImportRow {
            program: OTHER,
            types: 1..2,
        }],
        methods: vec![record(4, 3), record(5, 1), record(5, 4)],
        ..Program::default()
    }
}

/// A project that holds the imported program's type and one of its functions.
fn project() -> Project {
    let key = TypeKey(0x1122_3344_5566_7788);
    let mut project = Project::default();
    let info = ProgramInfo {
        program: OTHER,
        types: BTreeMap::from([(0, key)]),
        ..ProgramInfo::default()
    };
    project.programs.insert(OTHER, info);
    let facts = TypeFacts {
        byte_size: 12,
        flags: 0x14,
        home: OTHER,
        ..TypeFacts::default()
    };
    project.types.insert(key, facts);
    let params = [2, 1].map(|cells| Param {
        kind: Kind::Unknown,
        cells,
    });
    let signature = Signature {
        params: params.to_vec(),
        returns: 1,
        result: Kind::Unknown,
    };
    let function = FunctionKey::new(OTHER, 0x20);
    project.signatures.insert(function, signature);
    project
}

fn steps_in(project: &Project, name: &str, operands: &[u8]) -> Result<Vec<Op>, DisasmError> {
    let program = program(insn(name, operands));
    decode_in(&program, project, 0).map(|insn| insn.ops)
}

fn steps(name: &str, operands: &[u8]) -> Vec<Op> {
    steps_in(Project::empty(), name, operands).expect("the instruction decodes")
}

fn refused(name: &str, operands: &[u8]) -> bool {
    let refusal = steps_in(Project::empty(), name, operands);
    matches!(refusal, Err(DisasmError::Malformed { at: 0, .. }))
}

fn int(value: i32) -> Op {
    let e = Expr::Const(Const::i32(value));
    Op::Push { e, cells: 1 }
}

fn var(var: Var) -> Op {
    let e = Expr::Var(var);
    Op::Push { e, cells: 1 }
}

fn operation(name: &str, args: u32, returns: u32) -> Op {
    let callee = Callee::Intrinsic {
        name: name.to_owned(),
        ty: None,
        wrapper: Some(name.to_owned()),
    };
    Op::Call {
        callee,
        args,
        returns,
    }
}

fn own_type() -> VmType {
    VmType {
        name: OWN_TYPE.to_owned(),
        byte_size: 24,
        id: 0,
        flags: 0x22,
    }
}

fn both(ty: Scalar) -> Vec<Op> {
    vec![Op::Swap, Op::Cast(ty), Op::Swap, Op::Cast(ty)]
}

#[test]
fn bytes_that_are_no_instruction_are_refused_with_their_offset() {
    let mut code = insn("nop", &[]);
    // The first number the interpreter does not dispatch on.
    let past = opcode::COUNT;
    code.extend(past.wrapping_mul(0x843D).to_le_bytes());
    assert_eq!(raw(&code, 0).map(|raw| raw.len), Ok(2));
    let refusal = DisasmError::Unknown {
        at: 2,
        opcode: past,
    };
    assert_eq!(raw(&code, 2), Err(refusal));
    let far = opcode::of_word(0xFFFF);
    let unknown = DisasmError::Unknown { at: 0, opcode: far };
    assert_eq!(raw(&[0xFF, 0xFF], 0), Err(unknown));

    let whole = insn("push_i32", &[1, 0, 0, 0]);
    assert!(raw(&whole, 0).is_ok());
    let cut = DisasmError::Truncated { at: 0 };
    assert_eq!(raw(&whole[..5], 0), Err(cut.clone()));
    assert_eq!(raw(&whole[..1], 0), Err(cut));
    assert_eq!(raw(&whole, 6), Err(DisasmError::Truncated { at: 6 }));
    assert_eq!(raw(&whole, 99), Err(DisasmError::Truncated { at: 99 }));
}

#[test]
fn a_function_is_walked_to_its_end_and_no_further() {
    let code = code(&[
        insn("enter", &[0x10]),
        insn("push_param_0", &[]),
        insn("return_1", &[]),
        insn("push_1", &[]),
    ]);
    let program = program(code);
    let mut row = FunctionRow {
        at: 0,
        end: 7,
        ..FunctionRow::default()
    };
    let insns = function(&program, &row).expect("the function decodes");
    let places: Vec<(u32, u32)> = insns.iter().map(|insn| (insn.at, insn.len)).collect();
    assert_eq!(places, [(0, 3), (3, 2), (5, 2)]);
    assert_eq!(insns[1].ops, [var(Var::Param(0))]);
    assert_eq!(insns[2].ops, [Op::Return { cells: 1 }]);
    // An end inside the last instruction is refused, not read past.
    row.end = 6;
    let refusal = function(&program, &row);
    assert!(matches!(refusal, Err(DisasmError::Malformed { at: 5, .. })));
}

#[test]
fn a_run_of_hostile_counts_is_held_to_a_bound() {
    let wide = insn("push_locals_w", &[0, 0, 0xFF, 0xFF]);
    let two = program(code(&[wide.clone(), wide.clone()]));
    let row = FunctionRow {
        at: 0,
        end: 12,
        ..FunctionRow::default()
    };
    let insns = function(&two, &row).expect("two pushes decode");
    assert_eq!(insns[1].ops.len(), 0xFFFF);
    assert_eq!(insns[1].ops.last(), Some(&var(Var::Local(0xFFFE))));
    let many = program(vec![wide; 17].concat());
    let row = FunctionRow {
        at: 0,
        end: 17 * 6,
        ..FunctionRow::default()
    };
    let refusal = function(&many, &row);
    assert!(matches!(refusal, Err(DisasmError::Malformed { .. })));

    // The cases of a switch count as steps do: 17 switches of 65,536 cases over one table.
    let cases = 1u32 << 16;
    let operands = [cases.to_le_bytes(), 0u32.to_le_bytes()].concat();
    let switches = |count: usize| {
        let mut program = program(vec![insn("switch", &operands); count].concat());
        program.strings = vec![0; 4 * cases as usize];
        let row = FunctionRow {
            at: 0,
            end: 10 * count as u32,
            ..FunctionRow::default()
        };
        function(&program, &row)
    };
    assert!(switches(2).is_ok());
    assert!(matches!(switches(17), Err(DisasmError::Malformed { .. })));
}

#[test]
fn frame_cells_are_pushed_lowest_first_and_stored_highest_first() {
    assert_eq!(steps("push_local_3", &[]), [var(Var::Local(3))]);
    assert_eq!(steps("push_param", &[9]), [var(Var::Param(9))]);
    assert_eq!(
        steps("push_params_short", &[2, 3]),
        [2, 3, 4].map(|n| var(Var::Param(n)))
    );
    assert_eq!(
        steps("store_locals", &[3, 2]),
        [Op::Set(Var::Local(4)), Op::Set(Var::Local(3))]
    );
    assert_eq!(
        steps("store_param2", &[5]),
        [Op::Set(Var::Param(6)), Op::Set(Var::Param(5))]
    );
    let copy = Op::Copy { depth: 0, cells: 1 };
    assert_eq!(steps("tee_local", &[7]), [copy, Op::Set(Var::Local(7))]);
    let address = Expr::AddrOf {
        var: Var::Local(0x0102),
        cell: 0,
    };
    let address = Op::Push {
        e: address,
        cells: 1,
    };
    assert_eq!(steps("local_address_w", &[0x02, 0x01]), [address]);
    let stepped = [
        var(Var::Local(2)),
        Op::Cast(Scalar::I32),
        int(1),
        Op::Binary {
            op: BinOp::Sub,
            at: Kind::I32,
        },
        Op::Set(Var::Local(2)),
    ];
    assert_eq!(steps("dec_local", &[2]), stepped);
    // The value left on the stack is the parameter before the step.
    let after = steps("postinc_param", &[1]);
    assert_eq!(after.len(), 6);
    assert_eq!(
        (&after[0], &after[5]),
        (&var(Var::Param(1)), &Op::Set(Var::Param(1)))
    );
}

#[test]
fn a_comparison_is_the_one_a_listing_prints_and_an_ordered_float_test_is_negated() {
    let binary = |op: BinOp, at: Kind| Op::Binary { op, at };
    let mut equal = both(Scalar::I64);
    equal.push(binary(BinOp::Eq, Kind::I64));
    assert_eq!(steps("ceq_i64", &[]), equal);
    // Greater, or unordered: not less or equal.
    let mut greater = both(Scalar::F32);
    greater.extend([binary(BinOp::Le, Kind::F32), Op::Unary(UnOp::Not)]);
    assert_eq!(steps("cgt_f32", &[]), greater);
    // An integer has no unordered case, and its test stands as it is.
    let mut whole = both(Scalar::U32);
    whole.push(binary(BinOp::Gt, Kind::U32));
    assert_eq!(steps("cgt_u32", &[]), whole);
    assert_eq!(
        steps("is_nonzero", &[]),
        [Op::Cast(Scalar::U32), int(0), binary(BinOp::Ne, Kind::U32)]
    );
    assert_eq!(
        steps("is_zero64", &[]),
        [Op::Cast(Scalar::U64), int(0), binary(BinOp::Eq, Kind::U64)]
    );
    // The value for yes is on top in the instruction and under the value for no in the step.
    assert_eq!(steps("select", &[]), [Op::Swap, Op::Select]);
    assert_eq!(steps("select_u8", &[1, 2]), [int(2), int(1), Op::Select]);
}

#[test]
fn a_jump_goes_where_its_distance_from_the_operand_says() {
    let binary = |op: BinOp, at: Kind| Op::Binary { op, at };
    let nop = insn("nop", &[]);
    // At 4: the operand is at 6, and six bytes back from it is the start.
    let back = program(code(&[
        nop.clone(),
        nop.clone(),
        insn("brz_short", &[0xFA]),
    ]));
    let zero = [
        Op::Cast(Scalar::U32),
        int(0),
        binary(BinOp::Eq, Kind::U32),
        Op::Branch { to: 0 },
    ];
    assert_eq!(decode(&back, 4).map(|insn| insn.ops), Ok(zero.to_vec()));
    let ahead = program(code(&[insn("jump", &[4, 0, 0, 0]), nop.clone()]));
    let jump = decode(&ahead, 0).map(|insn| insn.ops);
    assert_eq!(jump, Ok(vec![Op::Jump { to: 6 }]));
    // Two bytes further is the end of the code, where no instruction is.
    let out = program(code(&[insn("jump", &[6, 0, 0, 0]), nop.clone()]));
    assert!(matches!(
        decode(&out, 0),
        Err(DisasmError::Malformed { at: 0, .. })
    ));
    assert!(refused("jump_short", &[0xF0]));

    let wide = program(code(&[insn("brnz64", &[0, 0, 0, 0]), nop.clone()]));
    let set = [
        Op::Cast(Scalar::U64),
        int(0),
        binary(BinOp::Ne, Kind::U64),
        Op::Branch { to: 2 },
    ];
    assert_eq!(decode(&wide, 0).map(|insn| insn.ops), Ok(set.to_vec()));
    let branch = |name: &str| {
        let program = program(code(&[insn(name, &[0, 0, 0, 0]), nop.clone()]));
        decode(&program, 0).expect("a branch").ops
    };
    let mut greater = both(Scalar::F64);
    greater.extend([
        binary(BinOp::Le, Kind::F64),
        Op::Unary(UnOp::Not),
        Op::Branch { to: 2 },
    ]);
    assert_eq!(branch("bgt_f64"), greater);
    let mut signed = both(Scalar::I32);
    signed.extend([binary(BinOp::Gt, Kind::I32), Op::Branch { to: 2 }]);
    assert_eq!(branch("bgt_i32"), signed);
    // ⚠ The one branch whose place in its family says the opposite of what the interpreter
    // runs: it sits among the tests for equal and jumps where its operands differ.
    let mut differs = both(Scalar::F64);
    differs.extend([binary(BinOp::Ne, Kind::F64), Op::Branch { to: 2 }]);
    assert_eq!(branch("bne_f64_alt"), differs);
    assert_eq!(branch("bne_f64"), differs);
    assert_eq!(steps("return", &[]), [Op::Return { cells: 0 }]);
    assert_eq!(steps("return_n", &[5]), [Op::Return { cells: 5 }]);
}

#[test]
fn a_switch_reads_its_cases_from_the_program_data_or_is_refused() {
    let switch = |count: u32, table: u32, tail: usize, data: &[u8]| {
        let operands = [count.to_le_bytes(), table.to_le_bytes()].concat();
        let mut code = insn("switch", &operands);
        code.extend(vec![insn("nop", &[]); tail].concat());
        let mut program = program(code);
        program.strings = data.to_vec();
        decode(&program, 0).map(|insn| insn.ops)
    };
    let mut data = vec![0xEE; 4];
    data.extend([10i32, 12].map(i32::to_le_bytes).concat());
    // The cases count from the operand, at 2; a selector past them goes on after the instruction.
    let cases = vec![(0, 12), (1, 14)];
    let steps = vec![Op::Cast(Scalar::I32), Op::Switch { cases, default: 10 }];
    assert_eq!(switch(2, 4, 3, &data), Ok(steps));
    let refused = |steps: Result<Vec<Op>, DisasmError>| {
        matches!(steps, Err(DisasmError::Malformed { at: 0, .. }))
    };
    // A table that ends past the data, a count no data holds, and a case out of the code.
    assert!(refused(switch(2, 8, 3, &data)));
    assert!(refused(switch(u32::MAX, 4, 3, &data)));
    assert!(refused(switch(2, 4, 2, &data)));
    assert!(refused(switch(1, 0, 3, &[])));
    // ⚠ Every case is held as a target of its own: more than a decoder holds are refused.
    let most = 1u32 << 16;
    let table = vec![0u8; 4 * (most as usize + 1)];
    assert!(switch(most, 0, 3, &table).is_ok());
    assert!(refused(switch(most + 1, 0, 3, &table)));
}

#[test]
fn a_global_is_of_the_program_its_import_names() {
    let global = |program: u32, offset: u32, statics: bool| Var::Global {
        program,
        offset,
        statics,
    };
    assert_eq!(
        steps("load_global_u64", &[0, 0x10]),
        [var(global(PROGRAM, 0x10, false)), Op::Cast(Scalar::U64)]
    );
    assert_eq!(
        steps("load_static_i32", &[1, 0, 0x20, 0, 0]),
        [var(global(OTHER, 0x2000, true)), Op::Cast(Scalar::I32)]
    );
    assert_eq!(
        steps("store_global_u8", &[1, 4]),
        [Op::Cast(Scalar::U8), Op::Set(global(OTHER, 4, false))]
    );
    // The program imports one other: a second is past its table.
    assert!(refused("load_global_u64", &[2, 0x10]));
    let address = |var: Var| Op::Push {
        e: Expr::AddrOf { var, cell: 0 },
        cells: 1,
    };
    assert_eq!(
        steps("static_address", &[0, 8, 0, 0, 0]),
        [address(global(PROGRAM, 8, true))]
    );
    let loaded = Op::LoadBytes {
        offset: 0,
        bytes: 24,
    };
    assert_eq!(
        steps("load_global_bytes", &[0, 8, 24]),
        [address(global(PROGRAM, 8, false)), loaded]
    );
    // The address goes under the cells the instruction pops, where a store looks for it.
    let stored = Op::StoreBytes {
        offset: 0,
        bytes: 16,
        cells: 2,
    };
    assert_eq!(
        steps("store_global_bytes", &[0, 8, 16]),
        [
            address(global(PROGRAM, 8, false)),
            Op::Sink { depth: 3 },
            stored
        ]
    );
    let small = Op::StoreBytes {
        offset: 0,
        bytes: 5,
        cells: 1,
    };
    assert_eq!(
        steps("store_global_bytes", &[0, 8, 5]),
        [address(global(PROGRAM, 8, false)), Op::Swap, small]
    );
    let guid = Op::Push {
        e: Expr::GuidEmpty,
        cells: 2,
    };
    assert_eq!(steps("builtin_global", &[3]), [guid]);
    let cell = Expr::Cell {
        base: Box::new(Expr::BuiltinGlobal(4)),
        index: 0,
    };
    assert_eq!(
        steps("builtin_global", &[4]),
        [Op::Push { e: cell, cells: 1 }]
    );
    // No program was seen to read builtin global 2: its cells are not known.
    assert!(refused("builtin_global", &[2]));
}

#[test]
fn a_call_states_its_cells_where_a_table_holds_them_and_says_so_where_none_does() {
    let local = |at: u32| Callee::Local {
        at,
        name: format!("func_{at:06X}"),
    };
    let known = Op::Call {
        callee: local(0x40),
        args: 3,
        returns: 2,
    };
    assert_eq!(
        steps("call", &[0, 0x40, 0, 0, 0]),
        std::slice::from_ref(&known)
    );
    assert_eq!(steps("call_short", &[0, 0x40, 0]), [known]);
    // The program's function table holds no function at 0x41.
    let unknown = Op::Unsized {
        callee: local(0x41),
        args: None,
        returns: None,
    };
    assert_eq!(steps("call_short", &[0, 0x41, 0]), [unknown]);

    let import = Callee::Import {
        module: "program_00000011".to_owned(),
        name: "func_000020".to_owned(),
        program: OTHER,
        at: 0x20,
    };
    let alone = Op::Unsized {
        callee: import.clone(),
        args: None,
        returns: None,
    };
    assert_eq!(steps("call_short", &[1, 0x20, 0]), [alone]);
    let indexed = Op::Call {
        callee: import,
        args: 3,
        returns: 1,
    };
    let with = steps_in(&project(), "call_short", &[1, 0x20, 0]);
    assert_eq!(with, Ok(vec![indexed]));

    let native = Callee::Native {
        namespace: None,
        name: "rva_01020304".to_owned(),
        hash: 0,
        rva: 0x0102_0304,
    };
    let native = Op::Call {
        callee: native,
        args: 5,
        returns: 1,
    };
    assert_eq!(steps("call_native", &[4, 3, 2, 1, 5, 1]), [native]);
    assert_eq!(
        steps("call_delegate", &[3, 0, 1, 0]),
        [operation("invoke_delegate", 3, 1)]
    );
    let builtin = |method: u32| Callee::Builtin {
        path: format!("type_80000000.Method_{method}"),
        ty: 0,
        method,
    };
    let sized = Op::Call {
        callee: builtin(5),
        args: 2,
        returns: 1,
    };
    assert_eq!(steps("call_builtin", &[5, 0]), [sized]);
    let open = Op::Unsized {
        callee: builtin(1),
        args: None,
        returns: None,
    };
    assert_eq!(steps("call_builtin", &[1, 0]), [open]);
}

#[test]
fn a_type_of_another_program_is_named_by_the_project_or_refused() {
    let cast = |name: &str| Callee::Intrinsic {
        name: format!("try_cast<{name}>"),
        ty: None,
        wrapper: Some(format!("try_cast_{name}_")),
    };
    let own = Op::Call {
        callee: cast(OWN_TYPE),
        args: 1,
        returns: 1,
    };
    assert_eq!(steps("cast", &[0, 0, 0, 0, 0]), [own]);
    // Type 1 is the imported program's first: this program holds neither its name nor its size.
    assert!(refused("cast", &[1, 0, 0, 0, 0]));
    assert!(refused("box", &[1, 0, 0, 0]));
    let named = Op::Call {
        callee: cast("type_1122334455667788"),
        args: 1,
        returns: 1,
    };
    let with = steps_in(&project(), "cast", &[1, 0, 0, 0, 0]);
    assert_eq!(with, Ok(vec![named]));
    let unboxed = steps_in(&project(), "unbox", &[1, 0, 0, 0]);
    let twelve = Op::LoadBytes {
        offset: 8,
        bytes: 12,
    };
    assert_eq!(unboxed, Ok(vec![twelve]));
    // A type id past every import's range is no type of the program.
    assert!(steps_in(&project(), "cast", &[2, 0, 0, 0, 0]).is_err());
    let builtin = Op::Call {
        callee: cast("type_8000000B"),
        args: 1,
        returns: 1,
    };
    assert_eq!(steps("cast_builtin", &[11, 0]), [builtin]);
}

#[test]
fn a_new_object_goes_under_the_arguments_its_constructor_was_given() {
    let object = Op::Push {
        e: Expr::NewObject(own_type()),
        cells: 1,
    };
    let copy = Op::Copy { depth: 0, cells: 1 };
    assert_eq!(
        steps("new_object", &[0, 0, 0, 0, 1]),
        [object.clone(), copy.clone()]
    );
    let under = Op::Sink { depth: 4 };
    assert_eq!(
        steps("new_object", &[0, 0, 0, 0, 3]),
        [object.clone(), copy.clone(), under.clone(), under]
    );
    assert!(refused("new_object", &[0, 0, 0, 0, 0]));
    assert_eq!(steps("new_object_plain", &[0, 0, 0, 0]), [object]);
    let weak = VmType {
        name: "weak_reference".to_owned(),
        byte_size: 0,
        id: 0,
        flags: 0,
    };
    let weak = Op::Push {
        e: Expr::NewObject(weak),
        cells: 1,
    };
    assert_eq!(steps("new_weak_reference", &[]), [weak]);

    // Builtin type 20, method 0: a constructor of five cells, the object among them.
    let array = VmType {
        name: "type_80000014".to_owned(),
        byte_size: 40,
        id: 0x8000_0014,
        flags: 0x000D_2000,
    };
    let constructor = |ty: u32, method: u32, args: u32| Op::Call {
        callee: Callee::Builtin {
            path: format!("type_{:08X}.Method_{method}", 0x8000_0000 | ty),
            ty,
            method,
        },
        args,
        returns: 0,
    };
    let made = [
        Op::Push {
            e: Expr::NewObject(array.clone()),
            cells: 1,
        },
        copy,
        Op::Sink { depth: 6 },
        Op::Sink { depth: 6 },
        constructor(20, 0, 5),
    ];
    assert_eq!(steps("new_builtin", &[0, 20]), made);
    // A method the table does not hold, and one that returns a cell and so constructs nothing.
    assert!(refused("new_builtin", &[9, 20]));
    assert!(refused("new_builtin", &[3, 0]));

    // Builtin type 21 is sixteen bytes; its method 1 takes the value's address and two cells.
    let value = [
        Op::Push {
            e: Expr::ZeroSlots(2),
            cells: 2,
        },
        Op::AddrOfTop { cells: 2 },
        Op::Raise { depth: 5 },
        Op::Raise { depth: 5 },
        constructor(21, 1, 3),
    ];
    assert_eq!(steps("new_builtin_value", &[1, 21]), value);
    let alloc = [
        Op::Push {
            e: Expr::ZeroSlots(2),
            cells: 2,
        },
        Op::AddrOfTop { cells: 2 },
        Op::Raise { depth: 4 },
    ];
    assert_eq!(steps("alloc_value", &[2, 2]), alloc);
    assert_eq!(steps("alloc_value", &[2, 1]), alloc[..2]);
    assert!(refused("alloc_value", &[2, 0]));
    let elements = Op::NewArray {
        ty: array,
        wrapper: "NewArray_type_80000014".to_owned(),
    };
    assert_eq!(steps("new_array_builtin", &[20]), [elements]);
    let own = Op::NewArray {
        ty: own_type(),
        wrapper: format!("NewArray_{OWN_TYPE}"),
    };
    assert_eq!(steps("new_array", &[0, 0, 0, 0]), [own]);
}
