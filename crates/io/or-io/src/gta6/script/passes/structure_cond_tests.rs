use std::collections::BTreeMap;

use super::super::tests::{p, s, when};
use super::*;
use crate::gta6::script::cfg::{self, Block, Cfg, Terminator};
use crate::gta6::script::ir::{Head, Returns};
use crate::gta6::script::names::Names;
use crate::gta6::script::options::Pass;
use crate::gta6::script::{Context, Options, Project, Stats};

/// A `stack_` variable the arms give a value to.
const X: Var = Var::Stack { at: 0x50, index: 0 };

fn give(value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target: X, value })
}

fn truth(on: bool) -> Expr {
    Expr::Const(Const::bool(on))
}

fn int(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

/// `pN == k`: a test, which yields 0 or 1.
fn equal(n: u32, k: i32) -> Expr {
    Expr::binary(BinOp::Eq, p(n), int(k))
}

fn rewritten(stmt: Stmt) -> Vec<Stmt> {
    let mut body = vec![stmt];
    truths(&mut body);
    body
}

#[test]
fn an_if_that_gives_no_truth_or_two_places_or_more_stays() {
    let kept = [
        // `p1` may hold any bits.
        when(p(0), vec![give(truth(true))], vec![give(p(1))]),
        // Both arms give the same: the test still runs, and is no value.
        when(p(0), vec![give(truth(true))], vec![give(truth(true))]),
        // A `bool` and an `int` are no pair.
        when(p(0), vec![give(int(1))], vec![give(truth(false))]),
        // 1 next to a test is no `bool`.
        when(p(0), vec![give(int(1))], vec![give(equal(1, 2))]),
        // Floats are no truth.
        when(
            p(0),
            vec![give(Expr::Const(Const {
                bits: 1,
                kind: Kind::F32,
            }))],
            vec![give(Expr::Const(Const {
                bits: 0,
                kind: Kind::F32,
            }))],
        ),
        // Two variables.
        when(
            p(0),
            vec![give(truth(true))],
            vec![Stmt::Simple(ir::Stmt::Assign {
                target: Var::Stack { at: 0x54, index: 0 },
                value: truth(false),
            })],
        ),
        // An arm that does more.
        when(
            p(0),
            vec![s(1), give(truth(true))],
            vec![give(truth(false))],
        ),
    ];
    for stmt in kept {
        assert_eq!(rewritten(stmt.clone()), [stmt]);
    }
}

#[test]
fn the_pass_by_its_name_writes_the_flag_and_without_it_the_if() {
    // 0: p0 == 1 ? 1 : 2    1: x = true -> 3    2: x = false -> 3    3: return x
    let assign = |on: bool| ir::Stmt::Assign {
        target: X,
        value: truth(on),
    };
    let blocks = vec![
        Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Branch {
                cond: equal(0, 1),
                then: 1,
                els: 2,
            },
        },
        Block {
            at: None,
            stmts: vec![assign(true)],
            term: Terminator::Jump(3),
        },
        Block {
            at: None,
            stmts: vec![assign(false)],
            term: Terminator::Jump(3),
        },
        Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::Var(X))),
        },
    ];
    let names = Names::default();
    let run = |options: Options| {
        let f = cfg::Function {
            head: Head {
                value_types: Default::default(),
                program: 1,
                at: 0x10,
                name: "func_000010".to_owned(),
                returns: Returns::Cell,
                params: 1,
                locals: 0,
                vars: BTreeMap::new(),
                incomplete: None,
            },
            cfg: Cfg {
                blocks: blocks.clone(),
            },
        };
        let cx = Context::new(&names, Project::empty(), options);
        super::super::run_in(f, &cx, &mut Stats::default()).body
    };
    let on = Options::baseline().with(Pass::Conditions);
    let back = Stmt::Return(Some(Expr::Var(X)));
    assert_eq!(run(on), [give(equal(0, 1)), back.clone()]);
    let arms = when(
        equal(0, 1),
        vec![give(truth(true))],
        vec![give(truth(false))],
    );
    assert_eq!(run(Options::baseline()), [arms, back]);
}
