use super::*;
use crate::gta6::script::ir::{self, Const, Expr, Var};

fn set(n: i64) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign {
        target: Var::Local(0),
        value: Expr::Const(Const::i32(n as i32)),
    })
}

fn case(labels: &[Option<i64>], body: Vec<Stmt>) -> Case {
    Case {
        labels: labels.to_vec(),
        body,
    }
}

fn switch(cases: Vec<Case>) -> Vec<Stmt> {
    vec![Stmt::Switch {
        value: Expr::Var(Var::Param(0)),
        cases,
    }]
}

fn labels(body: &[Stmt]) -> Vec<Vec<Option<i64>>> {
    match body {
        [Stmt::Switch { cases, .. }] => cases.iter().map(|case| case.labels.clone()).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn a_default_that_leaves_goes_after_the_cases_and_the_last_case_leaves_by_a_break() {
    let mut body = switch(vec![
        case(&[None], vec![Stmt::Return(None)]),
        case(&[Some(1)], vec![set(1), Stmt::Return(None)]),
        case(&[Some(2)], vec![set(2)]),
    ]);
    run(&mut body);
    assert_eq!(labels(&body), [vec![Some(1)], vec![Some(2)], vec![None]]);
    let Stmt::Switch { cases, .. } = &body[0] else {
        panic!("{body:?}");
    };
    assert_eq!(cases[1].body, [set(2), Stmt::Break]);
    assert_eq!(cases[2].body, [Stmt::Return(None)]);
}

#[test]
fn a_default_stays_where_moving_it_would_change_a_way_through_the_switch() {
    // It runs into the case after it.
    let falls = switch(vec![
        case(&[None], vec![set(0)]),
        case(&[Some(1)], vec![Stmt::Return(None)]),
    ]);
    // The case before it runs into it, or holds no statement and so is its.
    let into = switch(vec![
        case(&[Some(1)], vec![set(1)]),
        case(&[None], vec![Stmt::Return(None)]),
        case(&[Some(2)], vec![Stmt::Return(None)]),
    ]);
    let shared = switch(vec![
        case(&[Some(1)], Vec::new()),
        case(&[None], vec![Stmt::Return(None)]),
        case(&[Some(2)], vec![Stmt::Return(None)]),
    ]);
    // It is last already, or there is none.
    let last = switch(vec![
        case(&[Some(1)], vec![Stmt::Return(None)]),
        case(&[None], vec![Stmt::Return(None)]),
    ]);
    let none = switch(vec![case(&[Some(1)], vec![Stmt::Return(None)])]);
    for body in [falls, into, shared, last, none] {
        let mut moved = body.clone();
        run(&mut moved);
        assert_eq!(moved, body);
    }
}

#[test]
fn a_default_nested_in_a_case_moves_too() {
    let inner = switch(vec![
        case(&[None], vec![Stmt::Break]),
        case(&[Some(3)], vec![Stmt::Break]),
    ]);
    let mut body = vec![Stmt::If {
        cond: Expr::Var(Var::Param(1)),
        then: inner,
        els: Vec::new(),
    }];
    run(&mut body);
    let Stmt::If { then, .. } = &body[0] else {
        panic!("{body:?}");
    };
    assert_eq!(labels(then), [vec![Some(3)], vec![None]]);
}
