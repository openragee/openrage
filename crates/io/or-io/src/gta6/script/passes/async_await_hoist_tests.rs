use std::collections::BTreeMap;

use super::super::hoist::{hoisted, Filled, Machine};
use super::*;
use crate::gta6::script::class::Field;
use crate::gta6::script::exec::{agree, Limits};
use crate::gta6::script::ir::Kind;

/// The fields of the machine of `FRAME`'s step function past its builder: what the kick-off copies in, and the awaiter kept.
fn fields() -> Vec<Field> {
    [0x18, 0x20]
        .into_iter()
        .map(|offset| Field {
            offset,
            bytes: 8,
            kind: Kind::Unknown,
            is_static: false,
        })
        .collect()
}

/// Whether the two functions do the same on every input the oracle tries.
fn runs_as(a: &tree::Function, b: &tree::Function) -> bool {
    let a = cfg::lower(a.clone()).expect("the function lowers");
    let b = cfg::lower(b.clone()).expect("the function lowers");
    // ⚠ A pair the oracle does not run proves nothing.
    agree(&a, &b, Limits::CORPUS, Project::empty()).is_ok_and(|held| !held.skipped)
}

/// Every load and store through `var` at an offset of 0x18 or more that `body` makes where the source wrote it.
fn fields_shown(body: &[tree::Stmt], var: Var) -> usize {
    let mut seen = 0usize;
    let through = |e: &Expr| matches!(e, Expr::Var(v) if *v == var);
    let shown: Vec<tree::Stmt> = body
        .iter()
        .filter(
            |stmt| !matches!(stmt, tree::Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_))),
        )
        .cloned()
        .collect();
    tree::each_expr(&shown, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Load { addr, offset, .. } = e {
                seen += usize::from(through(addr) && *offset >= 0x18);
            }
        });
    });
    seen
}

#[test]
fn a_step_function_reads_its_fields_as_the_parameters_and_locals_of_its_method() {
    let read = two(CALLS);
    let step = &read[0];
    assert!(
        fields_shown(&step.body, Var::Param(0)) > 0,
        "{:#?}",
        step.body
    );
    let made = hoisted(
        step,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("the step is hoisted");
    let copy = &made.whole;
    // The field the kick-off copies in is the method's parameter, and nothing in sight reads the machine.
    assert_eq!(copy.head.params, 1);
    assert_eq!(
        fields_shown(&copy.body, Var::Param(0)),
        0,
        "{:#?}",
        copy.body
    );
    let shown = stated(&copy.body);
    assert!(
        shown.contains("Assign { target: Local(1), value: Var(Param(0)) }"),
        "{shown}"
    );
    // Written back from the copy, the step function does what it did.
    let back = made.back_of(&made.whole).expect("the copy goes back");
    assert_eq!(back.head, step.head);
    assert!(runs_as(&back, step));
    // A copy that lost a statement gives back another function.
    let mut lost = made.clone();
    let at = lost
        .whole
        .body
        .iter()
        .position(|stmt| matches!(stmt, tree::Stmt::Simple(_)))
        .expect("a statement in sight");
    lost.whole.body.remove(at);
    let back = lost.back_of(&lost.whole).expect("the copy goes back");
    assert!(!runs_as(&back, step));
    // ⚠ A field read two ways is no one variable, and a read below the fields is the machine's own.
    let mut twice = step.clone();
    twice.body.insert(
        0,
        tree::Stmt::Simple(Stmt::Eval(Expr::Load {
            ty: Scalar::I32,
            addr: Box::new(Expr::Var(Var::Param(0))),
            offset: 0x18,
        })),
    );
    let made = hoisted(
        &twice,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    assert!(runs_as(&made.back_of(&made.whole).expect("back"), &twice));
    // An address of a field handed to a call is the address of the field's variable.
    let mut handed = step.clone();
    let address = Expr::ByteOffset {
        addr: Box::new(Expr::Var(Var::Param(0))),
        offset: Box::new(Expr::Const(crate::gta6::script::ir::Const {
            bits: 0x20,
            kind: Kind::Unknown,
        })),
    };
    let call = Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "USE".to_owned(),
            hash: 3,
            rva: 3,
        },
        args: vec![address],
        returns: Some(0),
    };
    handed.body.insert(0, tree::Stmt::Simple(Stmt::Eval(call)));
    let made = hoisted(
        &handed,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    assert!(
        format!("{:?}", made.whole.body[0]).contains("AddrOf"),
        "{:#?}",
        made.whole.body[0]
    );
    assert!(runs_as(&made.back_of(&made.whole).expect("back"), &handed));
    let mut builder = step.clone();
    builder.body.insert(
        0,
        tree::Stmt::Simple(Stmt::Eval(Expr::Load {
            ty: Scalar::U64,
            addr: Box::new(Expr::Var(Var::Param(0))),
            offset: 0x8,
        })),
    );
    assert!(hoisted(
        &builder,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty())
    )
    .is_none());
}

#[test]
fn a_joined_method_reads_the_field_its_parameter_is_copied_into_as_that_parameter() {
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let kick = joined(two(CALLS), &cx).remove(1);
    // The copy of the parameter into the machine, at the top of the body.
    let copies = |stmt: &tree::Stmt| {
        matches!(
            stmt,
            tree::Stmt::Simple(Stmt::Store {
                offset: 0x18,
                value: Expr::Var(Var::Param(1)),
                ..
            })
        )
    };
    let at = kick
        .body
        .iter()
        .position(copies)
        .expect("the parameter copied in");
    let machine = Machine::Local(Var::Local(0));
    let given = [(0x18, Var::Param(1), at, 8)];
    let made = hoisted(
        &kick,
        machine,
        &fields(),
        &given,
        &[],
        &BTreeMap::new(),
        Filled::proved(Project::empty()),
    )
    .expect("the method is hoisted");
    let copy = &made.whole;
    // The copy of the parameter into the machine is out of sight, and still runs.
    let top = stated(&copy.body);
    assert!(!top.contains("offset: 24, value: Var(Param(1))"), "{top}");
    let shown = format!("{:?}", tree::desugar(copy.body.clone()));
    assert!(
        shown.contains("offset: 24, value: Var(Param(1))"),
        "{shown}"
    );
    // The step's read of the field is the parameter itself.
    let reads = copy.body.iter().any(|stmt| {
        matches!(
            stmt,
            tree::Stmt::Simple(Stmt::Assign {
                target: Var::Local(_),
                value: Expr::Var(Var::Param(1))
            })
        )
    });
    assert!(reads, "{:#?}", copy.body);
    assert!(runs_as(
        &made.back_of(&made.whole).expect("the copy goes back"),
        &kick
    ));
    // ⚠ A parameter read again elsewhere keeps its field a variable of its own, given it where the copy stands.
    let mut again = kick.clone();
    again
        .body
        .insert(0, tree::Stmt::Simple(Stmt::Eval(Expr::Var(Var::Param(1)))));
    let given = [(0x18, Var::Param(1), at + 1, 8)];
    let made = hoisted(
        &again,
        machine,
        &fields(),
        &given,
        &[],
        &BTreeMap::new(),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    let copied = made.whole.body.iter().any(|stmt| {
        matches!(
            stmt,
            tree::Stmt::Simple(Stmt::Assign {
                target: Var::Local(_),
                value: Expr::Var(Var::Param(1))
            })
        )
    });
    assert!(copied, "{:#?}", made.whole.body);
    assert!(runs_as(&made.back_of(&made.whole).expect("back"), &again));
}

/// Whether `body` reads `var` anywhere in sight but under a cast to `ty`.
fn read_bare(body: &[tree::Stmt], var: Var, ty: Scalar) -> (usize, usize) {
    let (mut bare, mut cut) = (0usize, 0usize);
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| match e {
            Expr::Cast { to, e: inner } if *to == ty && **inner == Expr::Var(var) => cut += 1,
            Expr::Var(v) if *v == var => bare += 1,
            _ => {}
        });
    });
    (bare - cut, cut)
}

#[test]
fn a_parameter_copied_into_a_narrower_field_is_read_as_the_field_reads_it() {
    // The kick-off copies one byte of p1 into f_18, and the step reads that byte.
    let step_body = in_line().replace(
        "local_1 = load_u64(p0, 0x18);",
        "local_1 = load_u8(p0, 0x18);",
    );
    assert_ne!(step_body, in_line());
    let (_, f, machine) = untangled(&step_body);
    let (step, _) = put_back(f, machine.expect("the machine is proved"));
    let calls = CALLS.replace(
        "store_ref(Vm.Address(locals, 0), 0x18, p1);",
        "store_u8(Vm.Address(locals, 0), 0x18, p1);",
    );
    assert_ne!(calls, CALLS);
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let kick = joined(vec![step, cfg::flat(kick_off(&calls))], &cx).remove(1);
    let copies = |stmt: &tree::Stmt| {
        matches!(
            stmt,
            tree::Stmt::Simple(Stmt::Store {
                offset: 0x18,
                value: Expr::Var(Var::Param(1)),
                ..
            })
        )
    };
    let at = kick
        .body
        .iter()
        .position(copies)
        .expect("the parameter copied in");
    let machine = Machine::Local(Var::Local(0));
    let given = [(0x18, Var::Param(1), at, 1)];
    let made = hoisted(
        &kick,
        machine,
        &[],
        &given,
        &[],
        &BTreeMap::new(),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    // ⚠ The field holds the byte of p1 that fits: it is read as that byte, never as p1 whole.
    let shown: Vec<tree::Stmt> = (made.whole.body.iter())
        .filter(
            |stmt| !matches!(stmt, tree::Stmt::Sugar(sugar) if matches!(**sugar, Sugar::Hidden(_))),
        )
        .cloned()
        .collect();
    assert_eq!(
        read_bare(&shown, Var::Param(1), Scalar::U8),
        (0, 1),
        "{}",
        stated(&made.whole.body)
    );
    assert!(runs_as(&made.back_of(&made.whole).expect("back"), &kick));
    // The way back refuses the parameter read whole.
    let mut whole = made.whole.clone();
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![&mut whole.body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            tree::own_exprs_mut(stmt, &mut |e| {
                e.walk_mut(&mut |node| {
                    if let Expr::Cast { e: inner, .. } = node {
                        if **inner == Expr::Var(Var::Param(1)) {
                            *node = Expr::Var(Var::Param(1));
                        }
                    }
                })
            });
            work.extend(tree::nested_mut(stmt));
        }
    }
    assert_ne!(whole, made.whole);
    assert!(made.back_of(&whole).is_none());
}

#[test]
fn a_local_stored_into_a_narrower_field_is_assigned_what_the_field_keeps() {
    // The step writes a whole cell into a field of four bytes and reads it back as an int.
    let step_body = in_line().replace(
        "Native.DEMO.USE(local_2);",
        "store_i32(p0, 0x28, Native.DEMO.GET(local_2));\n        Native.DEMO.USE(load_i32(p0, 0x28));",
    );
    assert_ne!(step_body, in_line());
    let (_, f, machine) = untangled(&step_body);
    let (step, _) = put_back(f, machine.expect("the machine is proved"));
    let made = hoisted(
        &step,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    let shown = format!("{:?}", made.whole.body);
    // The variable is given the four bytes the store keeps, read as the load reads them.
    assert!(shown.contains("Cast { to: I32, e: Call"), "{shown}");
    assert!(runs_as(&made.back_of(&made.whole).expect("back"), &step));
    assert!(made.unset().is_empty());
}

#[test]
fn a_field_the_program_states_keeps_its_kind_where_a_call_copies_into_it() {
    let read = two(CALLS);
    let step = &read[0];
    let stated_kind = vec![Field {
        offset: 0x18,
        bytes: 8,
        kind: Kind::I64,
        is_static: false,
    }];
    let made = hoisted(
        step,
        Machine::Param,
        &stated_kind,
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    assert_eq!(
        made.whole
            .head
            .vars
            .get(&Var::Param(0))
            .map(|info| info.kind.clone()),
        Some(Kind::I64)
    );
    // ⚠ A parameter is a field only where the calls fill it.
    assert!(hoisted(
        step,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 4)]),
        Filled::proved(Project::empty())
    )
    .is_none());
    assert!(hoisted(
        step,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::new(),
        Filled::proved(Project::empty())
    )
    .is_none());
}

#[test]
fn a_field_read_or_stored_by_compatible_whole_forms_stays_one_variable() {
    // Field 0x28 is stored once as `store_ref` and once as `store_u64`, and read as both `load_u64` and `load_bytes(..., 8)`.
    let step_body = in_line().replace(
        "Native.DEMO.USE(local_2);",
        "store_ref(p0, 0x28, local_2);\n        Native.DEMO.USE(load_u64(p0, 0x28));\n        store_u64(p0, 0x28, local_1);\n        Native.DEMO.USE(load_bytes(p0, 0x28, 8));",
    );
    assert_ne!(step_body, in_line());
    let (_, f, machine) = untangled(&step_body);
    let (step, _) = put_back(f, machine.expect("the machine is proved"));
    let made = hoisted(
        &step,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    let shown = stated(&made.whole.body);
    // Compatible 8-byte loads and stores stay direct variable reads/assignments with no `AddrOf`.
    assert!(!shown.contains("AddrOf"), "{shown}");
    assert!(runs_as(&made.back_of(&made.whole).expect("back"), &step));
}

#[test]
fn zero_unset_initializes_unset_fields_and_round_trips_back() {
    let step_body = in_line().replace(
        "Native.DEMO.USE(local_2);",
        "Native.DEMO.USE(load_u64(p0, 0x28));\n        store_u64(p0, 0x28, local_2);",
    );
    assert_ne!(step_body, in_line());
    let (_, f, machine) = untangled(&step_body);
    let (step, _) = put_back(f, machine.expect("the machine is proved"));
    let mut made = hoisted(
        &step,
        Machine::Param,
        &fields(),
        &[],
        &[0x18],
        &BTreeMap::from([(0x18, 8)]),
        Filled::proved(Project::empty()),
    )
    .expect("hoisted");
    assert!(made.unset().contains(&0x28));
    made.zero_unset();
    assert!(made.unset().is_empty());
    assert!(matches!(
        made.whole.body.first(),
        Some(tree::Stmt::Simple(Stmt::Assign {
            value: Expr::Const(c),
            ..
        })) if c.bits == 0
    ));
    let back = made.back_of(&made.whole).expect("back");
    assert!(runs_as(&back, &step));
}
