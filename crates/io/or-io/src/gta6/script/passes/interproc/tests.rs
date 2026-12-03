use super::*;
use crate::gta6::script::ir::{Callee, Const};
use crate::gta6::script::listing::Listing;
use crate::gta6::script::project::signatures::tests::{function, listing};
use crate::gta6::script::project::Signature;

/// The function at 0x10 of program 1 that runs `body`, as the reader makes it.
fn lowered(ty: &str, body: &str) -> cfg::Function {
    let text = listing(1, &[function(ty, 0x10, 1, body)]);
    let listing = Listing::open(&text).expect("the listing opens");
    let read = listing.functions().next().expect("a function");
    cfg::lower(read.expect("the function reads")).expect("the function lowers")
}

/// A project in which the function at 0x20 of program 1 takes `params` and returns `returns` cells that are `result`.
fn project(params: Vec<Param>, returns: u32, result: Kind) -> Project {
    let signature = Signature {
        params,
        returns,
        result,
    };
    let mut project = Project::default();
    project
        .signatures
        .insert(FunctionKey::new(1, 0x20), signature);
    project
}

fn truth() -> Project {
    project(Vec::new(), 1, Kind::Bool)
}

fn is_call(e: &Expr) -> bool {
    matches!(e, Expr::Call { .. })
}

fn is_cast(e: &Expr) -> bool {
    matches!(e, Expr::Cast { .. })
}

const TWICE: &str = "v_000002_1 = func_000020(p0); func_000030(v_000002_1[0]); return;";

#[test]
fn a_signature_that_still_waits_states_nothing() {
    let waiting = Param {
        kind: Kind::Unknown,
        cells: 0,
    };
    let mut f = lowered("void", TWICE);
    let was = f.clone();
    let done = apply(&mut f, &project(vec![waiting], 2, Kind::Bool));
    assert_eq!((done, &f), (Applied::default(), &was));
}

#[test]
fn the_value_a_variable_is_assigned_keeps_its_reading_unless_the_variable_is_proved() {
    let set = "local_0 = as_u32(func_000020(p0));";
    let value = |f: &cfg::Function| match &f.cfg.blocks[0].stmts[0] {
        Stmt::Assign { value, .. } => value.clone(),
        other => panic!("no assignment: {other:?}"),
    };
    let kind = |f: &cfg::Function| {
        f.head
            .vars
            .get(&Var::Local(0))
            .map(|info| info.kind.clone())
    };

    let mut f = lowered("VmValue", &format!("{set} return local_0;"));
    let done = apply(&mut f, &truth());
    assert!(is_call(&value(&f)), "{:?}", value(&f));
    assert_eq!((kind(&f), done.kinds), (Some(Kind::Bool), 1));

    // Assigned twice, the local is typed by what it is assigned: the cast is that.
    let mut f = lowered("VmValue", &format!("{set} local_0 = 5; return local_0;"));
    apply(&mut f, &truth());
    assert!(is_cast(&value(&f)), "{:?}", value(&f));
    assert_eq!(kind(&f), None);

    // A callee given its address may write it.
    let reached = format!("{set} Native.DEMO.USE(Vm.Address(locals, 0)); return local_0;");
    let mut f = lowered("VmValue", &reached);
    apply(&mut f, &truth());
    assert!(is_cast(&value(&f)), "{:?}", value(&f));
    assert_eq!(kind(&f), None);
}

/// The constants passed in each call of the function at 0x20, call by call, as their kind and bits.
fn passed(f: &cfg::Function) -> Vec<Vec<(Kind, u64)>> {
    let mut calls = Vec::new();
    let mut note = |top: &Expr| {
        top.walk(&mut |e| {
            if let Expr::Call {
                callee: Callee::Local { at: 0x20, .. },
                args,
                ..
            } = e
            {
                let constants = args.iter().filter_map(|arg| match arg {
                    Expr::Const(c) => Some((c.kind.clone(), c.bits)),
                    _ => None,
                });
                calls.push(constants.collect());
            }
        });
    };
    for block in &f.cfg.blocks {
        for stmt in &block.stmts {
            stmt.each_expr(&mut note);
        }
        if let Some(e) = block.term.expr() {
            note(e);
        }
    }
    calls
}

#[test]
fn only_the_bits_of_a_value_of_the_kind_take_it() {
    let int = |bits: u64| {
        Expr::Const(Const {
            bits,
            kind: Kind::I32,
        })
    };
    let written = |bits: u64, kind: Kind| {
        let mut e = int(bits);
        let took = written_as(&mut e, &kind, 0);
        let same_bits = matches!(&e, Expr::Const(c) if c.bits == bits);
        let kind_now = match e {
            Expr::Const(c) => c.kind,
            _ => Kind::Unknown,
        };
        (took, same_bits, kind_now)
    };
    // A negative float, widened as the `int` of its bits: the same cell, written as the float.
    let minus_one = (-1.0f32).to_bits() as i32 as i64 as u64;
    assert_eq!(written(minus_one, Kind::F32), (1, true, Kind::F32));
    assert_eq!(written(0, Kind::F32), (1, true, Kind::F32));
    assert_eq!(written(5, Kind::F32), (0, true, Kind::I32));
    assert_eq!(written(0x1_3F00_0000, Kind::F32), (0, true, Kind::I32));
    assert_eq!(written(1, Kind::Bool), (1, true, Kind::Bool));
    assert_eq!(written(2, Kind::Bool), (0, true, Kind::I32));
    // A parameter of another kind writes its constants as they were.
    assert_eq!(written(1, Kind::Pointer), (0, true, Kind::I32));

    // A float already written as one is not counted again.
    let mut float = Expr::Const(Const::f32(0.5));
    assert_eq!(written_as(&mut float, &Kind::F32, 0), 0);

    // Either way of a choice is the argument.
    let mut choice = Expr::Select {
        cond: Box::new(Expr::Var(Var::Param(0))),
        then: Box::new(int(u64::from(0.5f32.to_bits()))),
        els: Box::new(int(0)),
    };
    assert_eq!(written_as(&mut choice, &Kind::F32, 0), 2);
    let floats = |e: &Expr| matches!(e, Expr::Const(c) if c.kind == Kind::F32);
    assert!(
        matches!(&choice, Expr::Select { then, els, .. } if floats(then) && floats(els)),
        "{choice:?}"
    );
}

/// Puts a value of several cells whose count the code does not say in place of the first argument of each call of the function at 0x20.
fn first_of_unsaid_cells(f: &mut cfg::Function) {
    let wide = Var::Local(3);
    f.head.vars.insert(wide, VarInfo::new(Width::Cells));
    for block in &mut f.cfg.blocks {
        for stmt in &mut block.stmts {
            stmt.each_expr_mut(&mut |top| {
                top.walk_mut(&mut |e| {
                    if let Expr::Call {
                        callee: Callee::Local { at: 0x20, .. },
                        args,
                        ..
                    } = e
                    {
                        if let Some(first) = args.first_mut() {
                            *first = Expr::Var(wide);
                        }
                    }
                });
            });
        }
    }
}

#[test]
fn an_argument_after_one_of_cells_not_said_is_matched_back_from_the_last_parameter() {
    let of = |kind: Kind| Param { kind, cells: 1 };
    let body = "func_000020(p0, 0x3F000000); return;";
    let mut f = lowered("void", body);
    first_of_unsaid_cells(&mut f);
    let was = passed(&f);
    // The first argument fills the first two cells: the second the third, a `float`.
    let three = vec![of(Kind::Unknown), of(Kind::Unknown), of(Kind::F32)];
    let done = apply(&mut f, &project(three, 0, Kind::Unknown));
    let half = u64::from(0.5f32.to_bits());
    assert_eq!(passed(&f), [vec![(Kind::F32, half)]]);
    assert_eq!(done.consts, 1);

    // One cell is too few for both arguments: nothing says where the second lands.
    let mut f = lowered("void", body);
    first_of_unsaid_cells(&mut f);
    let done = apply(&mut f, &project(vec![of(Kind::F32)], 0, Kind::Unknown));
    assert_eq!((passed(&f), done.consts), (was, 0));
}

#[test]
fn slot_params_alone_type_passed_on_parameters() {
    let body = "func_000020(p0); return;";
    let mut f = lowered("void", body);
    let mut project = Project::default();
    project.slot_params.insert(
        FunctionKey::new(1, 0x10),
        vec![Param {
            kind: Kind::F32,
            cells: 1,
        }],
    );
    let done = apply(&mut f, &project);
    assert_eq!(done.kinds, 1);
    assert_eq!(
        f.head.vars.get(&Var::Param(0)).map(|info| &info.kind),
        Some(&Kind::F32)
    );
}
