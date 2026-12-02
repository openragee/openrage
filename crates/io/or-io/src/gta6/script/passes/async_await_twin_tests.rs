use super::*;
use crate::gta6::script::decode::Insn;
use crate::gta6::script::opcode::Op;

#[test]
fn a_name_is_the_place_it_is_first_met() {
    let a = canonical(
        "void f(Cell p0)\n{\n    Cell local_3, local_9;\n    local_9 = p0;\n    goto label_000210;\n    label_000210: ;\n    USE(local_9);\n    return;\n}",
    );
    let b = canonical(
        "void g()\n{\n    void* local_1,\n        local_4;\n    local_1 = local_4;\n    goto label_004C06;\n    label_004C06: ;\n    USE(local_1);\n}",
    );
    assert_eq!(a, b);
    assert_eq!(a.first().map(String::as_str), Some("    #0 = #1;"));
    // ⚠ A variable read where the other reads another is no twin.
    let c = canonical("void g()\n{\n    local_1 = local_4;\n    goto label_004C06;\n    label_004C06: ;\n    USE(local_4);\n}");
    assert_ne!(a, c);
    // A word that only starts as a slot's name is no slot.
    assert_eq!(
        renamed("pool + p1 + local_ + v_", &mut BTreeMap::new()),
        "pool + #0 + local_ + v_"
    );
}

fn insn(at: u32, ops: Vec<Op>) -> Insn {
    Insn {
        at,
        len: 4,
        opcode: 0,
        ops,
    }
}

fn int(bits: u64) -> Expr {
    Expr::Const(crate::gta6::script::ir::Const {
        bits,
        kind: crate::gta6::script::ir::Kind::I32,
    })
}

/// A step's instructions from `at`, its machine pushed as `machine`, its locals from `first`, each `return` as `leave` makes it.
fn code(at: u32, machine: &Expr, first: u32, constant: u64, leave: &dyn Fn() -> Op) -> Vec<Insn> {
    use crate::gta6::script::ir::{Callee, Scalar, StoreKind};
    let push = |e: Expr| Op::Push { e, cells: 1 };
    vec![
        insn(
            at,
            vec![
                push(machine.clone()),
                Op::Load {
                    ty: Scalar::I32,
                    offset: 0,
                },
                Op::Set(Var::Local(first)),
            ],
        ),
        insn(
            at + 4,
            vec![
                push(Expr::Var(Var::Local(first))),
                Op::Branch { to: at + 16 },
            ],
        ),
        insn(
            at + 8,
            vec![
                push(machine.clone()),
                push(int(constant)),
                Op::Store {
                    kind: StoreKind::I32,
                    offset: 0x18,
                },
            ],
        ),
        insn(at + 12, vec![leave()]),
        insn(
            at + 16,
            vec![
                push(Expr::AddrOf {
                    var: Var::Local(first + 1),
                    cell: 0,
                }),
                Op::Call {
                    callee: Callee::Local {
                        at: 0x300,
                        name: "func_000300".to_owned(),
                    },
                    args: 1,
                    returns: 0,
                },
            ],
        ),
        insn(at + 20, vec![leave()]),
    ]
}

#[test]
fn a_kick_off_that_runs_the_steps_instructions_in_line_is_their_twin() {
    let machine = Var::Local(4);
    let step = code(0x10, &Expr::Var(Var::Param(0)), 0, 5, &|| Op::Return {
        cells: 0,
    });
    let kick = |constant: u64, held: Expr| {
        let mut kick = vec![insn(
            0x50,
            vec![
                Op::Push {
                    e: Expr::AddrOf {
                        var: machine,
                        cell: 0,
                    },
                    cells: 1,
                },
                Op::Set(Var::Local(9)),
            ],
        )];
        kick.extend(code(0x54, &held, 10, constant, &|| Op::Jump { to: 0x80 }));
        kick.push(insn(0x80, vec![Op::Return { cells: 1 }]));
        kick
    };
    // The machine through the local that holds its address, or by its address itself.
    assert!(same_code(
        &step,
        &kick(5, Expr::Var(Var::Local(9))),
        machine
    ));
    assert!(same_code(
        &step,
        &kick(
            5,
            Expr::AddrOf {
                var: machine,
                cell: 0
            }
        ),
        machine
    ));
    // ⚠ Another constant, another variable for the machine, or a jump elsewhere is other code.
    assert!(!same_code(
        &step,
        &kick(6, Expr::Var(Var::Local(9))),
        machine
    ));
    assert!(!same_code(
        &step,
        &kick(5, Expr::Var(Var::Local(8))),
        machine
    ));
    let mut elsewhere = kick(5, Expr::Var(Var::Local(9)));
    elsewhere[2].ops[1] = Op::Branch { to: 0x5C };
    assert!(!same_code(&step, &elsewhere, machine));
    // A step that writes its parameter is no twin of anything.
    let mut written = step.clone();
    written[0].ops[2] = Op::Set(Var::Param(0));
    assert!(!same_code(
        &written,
        &kick(5, Expr::Var(Var::Local(9))),
        machine
    ));
}
