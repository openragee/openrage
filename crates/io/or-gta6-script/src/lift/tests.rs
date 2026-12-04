use super::super::ir::{BinOp, Const, Scalar, TypeKey};
use super::super::project::TypeFacts;
use super::*;

/// Where the functions of these tests start; an instruction is two bytes.
const AT: u32 = 0x100;

/// The offset of instruction `n`.
fn at(n: u32) -> u32 {
    AT + 2 * n
}

fn code(steps: Vec<Vec<Op>>) -> Vec<Insn> {
    let insns = steps.into_iter().zip(0u32..).map(|(ops, n)| Insn {
        at: at(n),
        len: 2,
        opcode: 0,
        ops,
    });
    insns.collect()
}

fn lifted(steps: Vec<Vec<Op>>) -> Result<cfg::Function, LiftError> {
    lifted_in(steps, Project::empty())
}

/// The function of `steps` lifted with what `project` states of the types its calls name.
fn lifted_in(steps: Vec<Vec<Op>>, project: &Project) -> Result<cfg::Function, LiftError> {
    let insns = code(steps);
    let row = FunctionRow {
        at: AT,
        end: at(insns.len() as u32),
        params: 2,
        locals: 0,
        returns: 1,
    };
    super::steps(0x1122_3344, &row, &insns, &Slots::new(project))
}

/// The block that starts at instruction `n`.
fn block(f: &cfg::Function, n: u32) -> &Block {
    let found = f.cfg.blocks.iter().find(|b| b.at == Some(at(n)));
    found.expect("a block starts at the instruction")
}

fn push(e: Expr) -> Op {
    Op::Push { e, cells: 1 }
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn int(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

/// Value `index` of the block, named at instruction `n`.
fn v(n: u32, index: u32) -> Var {
    Var::Value { at: at(n), index }
}

/// Cell `index` carried into the block at instruction `n`.
fn carry(n: u32, index: u32) -> Var {
    Var::Stack { at: at(n), index }
}

fn cell(var: Var, index: u32) -> Expr {
    let base = Box::new(Expr::Var(var));
    Expr::Cell { base, index }
}

fn callee() -> Callee {
    Callee::Local {
        at: 0x900,
        name: "func_000900".to_owned(),
    }
}

fn call(args: u32, returns: u32) -> Op {
    let callee = callee();
    Op::Call {
        callee,
        args,
        returns,
    }
}

fn called_with(args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: callee(),
        args,
        returns: None,
    }
}

fn operation(name: &str) -> Callee {
    Callee::Intrinsic {
        name: name.to_owned(),
        ty: None,
        wrapper: None,
    }
}

fn set(target: Var, value: Expr) -> Stmt {
    Stmt::Assign { target, value }
}

fn done() -> Vec<Op> {
    vec![Op::Return { cells: 0 }]
}

fn refused_at(result: Result<cfg::Function, LiftError>, n: u32) -> bool {
    matches!(result, Err(LiftError::Stack { at: by, .. }) if by == at(n))
}

#[test]
fn cells_that_cross_a_branch_are_handed_on_by_each_arm() {
    let copy = Op::Copy { depth: 0, cells: 1 };
    let f = lifted(vec![
        vec![push(p(0)), copy, Op::Branch { to: at(3) }],
        vec![Op::Drop { cells: 1 }],
        done(),
        vec![Op::Return { cells: 1 }],
    ])
    .expect("the function lifts");
    let arm = |to: Var, block: BlockId| Block {
        at: None,
        stmts: vec![set(to, p(0))],
        term: Terminator::Jump(block),
    };
    let blocks = vec![
        Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Jump(1),
        },
        Block {
            at: Some(AT),
            stmts: Vec::new(),
            term: Terminator::Branch {
                cond: p(0),
                then: 2,
                els: 3,
            },
        },
        arm(carry(3, 0), 5),
        arm(carry(1, 0), 4),
        Block {
            at: Some(at(1)),
            stmts: Vec::new(),
            term: Terminator::Return(None),
        },
        Block {
            at: Some(at(3)),
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::Var(carry(3, 0)))),
        },
    ];
    assert_eq!(f.cfg.blocks, blocks);
    assert_eq!(f.head.vars.len(), 2);
}

#[test]
fn two_ways_in_that_leave_different_depths_are_refused() {
    let function = |extra: Vec<Op>| {
        lifted(vec![
            vec![push(p(0)), Op::Branch { to: at(2) }],
            extra,
            done(),
        ])
    };
    assert!(refused_at(function(vec![push(int(1))]), 2));
    assert!(function(vec![Op::Nop]).is_ok());
}

#[test]
fn a_step_that_takes_more_than_the_stack_holds_is_refused() {
    let add = Op::Binary {
        op: BinOp::Add,
        at: Kind::I32,
    };
    assert!(refused_at(lifted(vec![vec![push(p(0)), add], done()]), 0));
    let below = Op::Copy { depth: 1, cells: 1 };
    assert!(refused_at(lifted(vec![vec![push(p(0)), below], done()]), 0));
    assert!(refused_at(lifted(vec![vec![push(p(0))]]), 0));
    let away = Op::Jump { to: at(1) + 1 };
    assert!(refused_at(lifted(vec![vec![away], done()]), 0));
}

#[test]
fn the_stores_of_one_instruction_are_written_deepest_first_while_none_sees_another() {
    let stores = || vec![Op::Set(Var::Local(5)), Op::Set(Var::Local(4))];
    let f = lifted(vec![vec![call(0, 2)], stores(), done()]).expect("the function lifts");
    let stmts = vec![
        set(v(0, 0), called_with(Vec::new())),
        set(Var::Local(4), cell(v(0, 0), 0)),
        set(Var::Local(5), cell(v(0, 0), 1)),
    ];
    assert_eq!(block(&f, 0).stmts, stmts);
    assert_eq!(f.head.locals, 6);

    // An exchange read after the first store would see it: the two stay one statement.
    let f = lifted(vec![vec![push(local(5)), push(local(4))], stores(), done()])
        .expect("the function lifts");
    let exchange = Stmt::AssignMany {
        targets: vec![Var::Local(4), Var::Local(5)],
        values: vec![local(5), local(4)],
    };
    assert_eq!(block(&f, 0).stmts, vec![exchange]);
}

#[test]
fn a_packed_vector_operation_takes_two_vectors_whole() {
    let read = || Op::Unsized {
        callee: operation("array_get_value"),
        args: Some(2),
        returns: None,
    };
    // The elements of two arrays multiplied: of the splits of four cells, two and two alone
    // gives each operand a value of its own.
    let f = lifted(vec![
        vec![push(p(0)), push(int(0)), read()],
        vec![push(p(1)), push(int(0)), read()],
        vec![operate("packed_vector_multiply", 4, 2)],
        vec![Op::Drop { cells: 2 }],
        done(),
    ])
    .expect("the function lifts");
    let element = operated("array_get_value", vec![p(0), int(0)], 2);
    assert_eq!(block(&f, 0).stmts.first(), Some(&set(v(0, 0), element)));
}

#[test]
fn a_step_that_takes_a_part_of_an_element_rules_its_count_out() {
    let read = Op::Unsized {
        callee: operation("array_get_value"),
        args: Some(2),
        returns: None,
    };
    // Three cells balance: one stored to a local and two handed on. ⚠ No instruction the
    // compiler writes takes one cell of an element and leaves the rest.
    let split = lifted(vec![
        vec![push(p(0)), push(p(1)), read.clone()],
        vec![Op::Set(Var::Local(0))],
        vec![call(2, 0)],
        done(),
    ]);
    assert!(split.is_err());
    // The whole element stored, cell by cell from the top, is one instruction's.
    let whole = lifted(vec![
        vec![push(p(0)), push(p(1)), read],
        vec![Op::Set(Var::Local(1)), Op::Set(Var::Local(0))],
        done(),
    ]);
    assert!(whole.is_ok());
}

#[test]
fn an_expression_nested_too_deep_is_refused() {
    let nested = |casts: u32| {
        let mut ops = vec![push(p(0))];
        ops.extend((0..casts).map(|_| Op::Cast(Scalar::I32)));
        lifted(vec![ops, vec![Op::Return { cells: 1 }]])
    };
    assert!(nested(3).is_ok());
    assert!(refused_at(nested(NESTING + 1), 0));
}

#[test]
fn a_cell_copied_until_it_is_no_longer_small_is_refused() {
    // `dup; add` doubles what the top cell holds: 30 rounds are a thousand million nodes.
    let doubled = |rounds: u32| {
        let mut ops = vec![push(p(0))];
        for _ in 0..rounds {
            ops.push(Op::Copy { depth: 0, cells: 1 });
            let (op, at) = (BinOp::Add, Kind::I32);
            ops.push(Op::Binary { op, at });
        }
        lifted(vec![ops, vec![Op::Return { cells: 1 }]])
    };
    assert!(doubled(8).is_ok());
    assert!(refused_at(doubled(30), 0));
}

#[test]
fn cells_handed_to_the_arms_of_many_branches_are_held_to_a_bound() {
    // 600 cells left on the stack at each of `tests` tests in a row: every arm is handed them all.
    let tests_of = |tests: u32| {
        let mut steps = vec![vec![push(p(0)); 600]];
        for n in 0..tests {
            steps.push(vec![push(p(1)), Op::Branch { to: at(n + 2) }]);
        }
        steps.push(vec![
            Op::Drop { cells: 600 },
            push(int(0)),
            Op::Return { cells: 1 },
        ]);
        lifted(steps)
    };
    assert!(tests_of(4).is_ok());
    assert!(tests_of(1000).is_err());
}

#[test]
fn a_function_the_tables_guard_is_refused_whole() {
    let mut program = Program::default();
    let row = FunctionRow {
        at: AT,
        end: at(1),
        ..FunctionRow::default()
    };
    // The program holds no code, so an unguarded function gets as far as the decoder's refusal.
    assert!(matches!(
        function(&program, &row),
        Err(LiftError::Disasm(_))
    ));
    program.handlers.push(super::super::program::HandlerRow {
        from: AT,
        to: at(1),
        handler: at(4),
        catches: None,
        finally: false,
    });
    assert!(matches!(
        function(&program, &row),
        Err(LiftError::Stack { .. })
    ));
}

#[test]
fn a_native_takes_the_hash_a_list_states_for_its_handlers_address() {
    let native = |rva: u32| Callee::Native {
        namespace: None,
        name: format!("rva_{rva:08X}"),
        hash: 0,
        rva,
    };
    let called = |rva: u32| Op::Call {
        callee: native(rva),
        args: 0,
        returns: 0,
    };
    let mut f =
        lifted(vec![vec![called(0x10)], vec![called(0x20)], done()]).expect("the function lifts");
    let read = |f: &cfg::Function| -> Vec<(u64, String)> {
        let calls = block(f, 0).stmts.iter().filter_map(|stmt| match stmt {
            Stmt::Eval(Expr::Call {
                callee: Callee::Native { name, hash, .. },
                ..
            }) => Some((*hash, name.clone())),
            _ => None,
        });
        calls.collect()
    };
    let unnamed = [
        (0, "rva_00000010".to_owned()),
        (0, "rva_00000020".to_owned()),
    ];

    // With no list a call keeps the address it was made by.
    let mut names = Names::default();
    hashed(&mut f, &names);
    assert_eq!(read(&f), unnamed);

    names.native_hashes.insert(0x10, 0xAA);
    hashed(&mut f, &names);
    let named = [
        (0xAA, "_0x00000000000000AA".to_owned()),
        (0, "rva_00000020".to_owned()),
    ];
    assert_eq!(read(&f), named);
}

/// A call of slot 3 of the script type numbered `ty` that takes its receiver and states no result.
fn slot_call(ty: u64) -> Op {
    let ty = TypeKey(ty).to_string();
    Op::Unsized {
        callee: Callee::Virtual {
            class: ty.clone(),
            method: "Method_3".to_owned(),
            ty,
            slot: 3,
        },
        args: Some(1),
        returns: None,
    }
}

/// A function that hands the results of slot 3 of two script types to a call of four cells.
fn two_slots(first: u64, second: u64) -> Vec<Vec<Op>> {
    vec![
        vec![push(p(0)), slot_call(first)],
        vec![push(p(1)), slot_call(second)],
        vec![call(4, 0)],
        done(),
    ]
}

/// The steps lifted with `slots`, and the counts their slot calls were sized with.
fn sized_with(
    steps: Vec<Vec<Op>>,
    slots: &Slots<'_>,
) -> Result<(cfg::Function, Counts), LiftError> {
    let insns = code(steps);
    let row = FunctionRow {
        at: AT,
        end: at(insns.len() as u32),
        params: 2,
        locals: 0,
        returns: 0,
    };
    super::steps_typed(0x1122_3344, &row, &insns, slots, &BTreeMap::new())
}

#[test]
fn a_slot_two_functions_or_two_types_below_disagree_on_is_learned_as_nothing() {
    let (known, open) = (TypeKey(0xC1), TypeKey(0xC2));
    let mut learned = Learned::new();
    learn(&mut learned, &[((known, 3), 2)]);
    learn(&mut learned, &[((known, 3), 1)]);
    assert_eq!(learned.get(&(known, 3)), Some(&None));
    let slots = Slots::new(Project::empty());
    slots.install(&learned);
    assert!(slots.bearing(&code(two_slots(known.0, open.0))).is_empty());
    assert!(sized_with(two_slots(known.0, open.0), &slots).is_err());

    // ⚠ Two types below that state different counts make the slot no one signature: what a
    // function took of it is not held either.
    let under = |returns: u32| TypeFacts {
        base: Some(known),
        returns: BTreeMap::from([(3, returns)]),
        ..TypeFacts::default()
    };
    let mut project = Project::default();
    project.types.insert(known, TypeFacts::default());
    project.types.insert(TypeKey(0xC4), under(1));
    project.types.insert(TypeKey(0xC5), under(3));
    let disputed = Slots::new(&project);
    disputed.install(&BTreeMap::from([((known, 3), Some(2))]));
    assert!(disputed
        .bearing(&code(two_slots(known.0, open.0)))
        .is_empty());
    assert!(sized_with(two_slots(known.0, open.0), &disputed).is_err());
}

/// An instruction written by hand: the word of the opcode named, then each operand byte under the key of its place.
fn encoded(name: &str, operands: &[u8]) -> Vec<u8> {
    let opcode = (0..512u16).find(|n| super::super::opcode::name(*n) == Some(name));
    let opcode = opcode.expect("an opcode of that name");
    let mut bytes = opcode.wrapping_mul(0x843D).to_le_bytes().to_vec();
    let stored = operands.iter().enumerate().map(|(place, plain)| {
        let key = 0x85 ^ 0x11u8.wrapping_mul(place as u8);
        plain.wrapping_mul(0x65) ^ key
    });
    bytes.extend(stored);
    bytes
}

#[test]
fn a_program_lifts_a_function_its_calls_left_open_with_what_its_other_functions_took() {
    let ty = |name: u64| super::super::program::TypeRow {
        name,
        ..Default::default()
    };
    // Slot 3 of the program's type `n`, handed its receiver; no table states what it returns.
    let slot = |n: u8| encoded("call_virtual", &[1, n, 0, 3]);
    let call = |at: u8| encoded("call_short", &[0, at, 0]);
    let leave = || encoded("return", &[]);
    let code = [
        // 0x00 takes two cells and 0x02 four.
        leave(),
        leave(),
        // 0x04: one slot's result handed to the function of two cells.
        encoded("push_param_0", &[]),
        slot(0),
        call(0x00),
        leave(),
        // 0x13: the results of two slots handed to the function of four.
        encoded("push_param_0", &[]),
        slot(0),
        encoded("push_param_1", &[]),
        slot(1),
        call(0x02),
        leave(),
    ]
    .concat();
    let row = |at: u32, end: u32, params: u32| FunctionRow {
        at,
        end,
        params,
        locals: 0,
        returns: 0,
    };
    let program = Program {
        program: 0x1122_3344,
        code,
        functions: vec![
            row(0x00, 0x02, 2),
            row(0x02, 0x04, 4),
            row(0x04, 0x13, 1),
            row(0x13, 0x2A, 2),
        ],
        types: vec![ty(0xC1), ty(0xC2)],
        ..Program::default()
    };
    let learner = program.functions[3];
    let alone = function_in(&program, Project::empty(), &learner);
    assert!(matches!(&alone, Err(why) if settled_later(why)));

    let all = program_in(&program, Project::empty());
    assert_eq!(all.len(), 4);
    let Some(Ok(lifted)) = all.get(3) else {
        panic!("the function lifts with what the one before it took: {all:?}");
    };
    let start = lifted
        .function
        .cfg
        .blocks
        .iter()
        .find(|b| b.at == Some(0x13));
    let start = start.expect("a block starts at the function");
    let results: Vec<Option<u32>> = (start.stmts.iter())
        .filter_map(|stmt| match stmt {
            Stmt::Assign {
                value: Expr::Call { returns, .. },
                ..
            } => Some(*returns),
            _ => None,
        })
        .collect();
    assert_eq!(results, vec![Some(2), Some(2)]);
}

#[test]
fn a_count_that_leaves_cells_at_a_return_is_turned_down_with_every_count_above_it() {
    // Four slots of four types, none of whose results anything takes: every count but none
    // leaves cells at the return, and the products of the counts are past what the search walks.
    let steps = vec![
        vec![push(p(0)), slot_call(0xD1)],
        vec![push(p(0)), slot_call(0xD2)],
        vec![push(p(0)), slot_call(0xD3)],
        vec![push(p(0)), slot_call(0xD4)],
        done(),
    ];
    let f = lifted(steps).expect("the function lifts");
    let yields_none = |stmt: &&Stmt| {
        matches!(
            stmt,
            Stmt::Eval(Expr::Call {
                returns: Some(0),
                ..
            })
        )
    };
    assert_eq!(block(&f, 0).stmts.iter().filter(yields_none).count(), 4);

    // The walk itself: a count above none leaves a cell at the return, by either way to it.
    let mut spent = 0;
    let alone = code(vec![vec![push(p(0)), slot_call(0xD1)], done()]);
    assert!(!too_deep(&alone, &Sizes::new(), &mut spent));
    assert!(too_deep(
        &alone,
        &Sizes::from([(at(0), (1, 1))]),
        &mut spent
    ));
    let met = code(vec![
        vec![push(p(0)), Op::Branch { to: at(2) }],
        vec![push(p(0)), slot_call(0xD1), Op::Jump { to: at(2) }],
        done(),
    ]);
    assert!(!too_deep(&met, &Sizes::new(), &mut spent));
    assert!(too_deep(&met, &Sizes::from([(at(1), (1, 1))]), &mut spent));
    // A jump the walk cannot follow proves nothing.
    let lost = code(vec![
        vec![push(p(0)), slot_call(0xD1)],
        vec![Op::Jump { to: 0x9999 }],
    ]);
    assert!(!too_deep(
        &lost,
        &Sizes::from([(at(0), (1, 1))]),
        &mut spent
    ));
    assert!(spent > 0);
}

#[test]
fn a_function_that_runs_past_the_last_byte_of_the_code_falls_off_the_bytecode() {
    let nop = || encoded("nop", &[]);
    let row = FunctionRow {
        at: 0,
        end: 4,
        params: 0,
        locals: 4,
        returns: 0,
    };
    let last = Program {
        program: 0x1122_3344,
        code: [nop(), nop()].concat(),
        functions: vec![row],
        ..Program::default()
    };
    let ran = function(&last, &row).expect("the function lifts");
    let blocks = &ran.function.cfg.blocks;
    let fallen = blocks.iter().filter(|b| b.term == Terminator::Unreachable);
    assert_eq!(fallen.count(), 1);

    // ⚠ Code after it would run next: running on into it is no end of the bytecode.
    let followed = Program {
        code: [nop(), nop(), encoded("return", &[])].concat(),
        ..last.clone()
    };
    let refused = function(&followed, &row);
    let off = "control runs off the end of the function";
    assert!(
        matches!(&refused, Err(LiftError::Stack { what, .. }) if what.as_str() == off),
        "{refused:?}"
    );
}

fn operate(name: &str, args: u32, returns: u32) -> Op {
    let callee = operation(name);
    Op::Call {
        callee,
        args,
        returns,
    }
}

fn operated(name: &str, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: operation(name),
        args,
        returns: Some(returns),
    }
}

#[test]
fn a_vector_store_takes_the_unsized_call_result_whole() {
    let ty = TypeKey(0x101A_0001).to_string();
    let vcall = |slot: u32| Op::Unsized {
        callee: Callee::Virtual {
            class: ty.clone(),
            method: format!("Method_{slot}"),
            ty: ty.clone(),
            slot,
        },
        args: Some(1),
        returns: None,
    };
    let store_vec = |offset: u32| Op::StoreBytes {
        offset,
        bytes: 16,
        cells: 2,
    };
    let f = lifted(vec![
        vec![push(p(0))],
        vec![push(p(1))],
        vec![
            Op::Push {
                e: Expr::ZeroSlots(4),
                cells: 4,
            },
            Op::AddrOfTop { cells: 4 },
            Op::Raise { depth: 6 },
        ],
        vec![Op::Set(Var::Local(1))],
        vec![Op::Copy { depth: 0, cells: 1 }, Op::Set(Var::Local(0))],
        vec![push(local(1))],
        vec![vcall(3)],
        vec![store_vec(0x10)],
        vec![push(local(0)), push(local(1))],
        vec![vcall(4)],
        vec![store_vec(0x20)],
        vec![
            Op::Set(Var::Local(5)),
            Op::Set(Var::Local(4)),
            Op::Set(Var::Local(3)),
            Op::Set(Var::Local(2)),
        ],
        vec![Op::Drop { cells: 1 }],
        done(),
    ])
    .expect("each store_vector forces its virtual call to return two cells");
    let calls: Vec<Option<u32>> = block(&f, 0)
        .stmts
        .iter()
        .filter_map(|s| match s {
            Stmt::Assign {
                value:
                    Expr::Call {
                        callee: Callee::Virtual { slot: 3 | 4, .. },
                        returns,
                        ..
                    },
                ..
            } => Some(*returns),
            _ => None,
        })
        .collect();
    assert_eq!(calls, vec![Some(2), Some(2)]);
}

#[test]
fn a_multi_cell_local_store_takes_one_value_whole() {
    let read = || Op::Unsized {
        callee: operation("array_get_value"),
        args: Some(2),
        returns: None,
    };
    // Two array reads whose counts sum to four: 2 + 2 hands the void call [p0, elem0_0, elem0_1, 0]
    // and stores both cells of elem1 into local_2..local_3; 3 + 1 also balances by leaving p0
    // underneath the void call and storing [p0, elem1_0] together in one multi-cell store_locals.
    let f = lifted(vec![
        vec![push(p(0))],
        vec![push(p(0)), push(int(0)), read()],
        vec![push(int(0))],
        vec![call(4, 0)],
        vec![push(p(1)), push(int(0)), read()],
        vec![Op::Set(Var::Local(3)), Op::Set(Var::Local(2))],
        done(),
    ])
    .expect("store_locals forces the second read to two cells, settling the first to two");
    let reads: Vec<Option<u32>> = block(&f, 0)
        .stmts
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Assign {
                value:
                    Expr::Call {
                        callee: Callee::Intrinsic { name, .. },
                        returns,
                        ..
                    },
                ..
            } if name == "array_get_value" => Some(*returns),
            _ => None,
        })
        .collect();
    assert_eq!(reads, vec![Some(2), Some(2)]);

    // A multi-cell push instruction (e.g. push_locals_short / push_local2) produces one value
    // whose cells may be stored together by a multi-cell store_locals alongside an unsized read.
    let grouped = lifted(vec![
        vec![push(p(0)), push(int(0)), read()],
        vec![Op::Set(Var::Local(1)), Op::Set(Var::Local(0))],
        vec![push(local(0)), push(local(1))],
        vec![Op::Set(Var::Local(3)), Op::Set(Var::Local(2))],
        done(),
    ]);
    assert!(grouped.is_ok());
}
