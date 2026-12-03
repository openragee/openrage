use super::*;
use crate::gta6::script::project::{Param, Signature};

fn address(n: u32) -> Expr {
    Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    }
}

fn native(args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: None,
            name: "_0x0000000000000001".to_owned(),
            hash: 1,
            rva: 0x10,
        },
        args,
        returns: Some(1),
    }
}

/// `func_000200(p0, handed, ..)`: what is handed lands in parameter cell 1, and the rest after it.
fn fill(handed: Expr, rest: Vec<Expr>) -> Expr {
    let mut args = vec![p(0), handed];
    args.extend(rest);
    call(0x200, args)
}

fn evaluated(value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(value))
}

/// A project in which `func_000200` takes `cells` parameter cells, and whose reach table says of cell 1 only `held`.
fn reaching(held: reach::Reach, cells: u32) -> Project {
    let mut project = Project::default();
    let key = FunctionKey::new(1, 0x200);
    let one = Param {
        kind: Kind::Unknown,
        cells: 1,
    };
    let signature = Signature {
        params: vec![one; cells as usize],
        ..Signature::default()
    };
    project.signatures.insert(key, signature);
    project.reach.insert(key, [(1, held)].into_iter().collect());
    project
}

/// What a function does through a cell: the bytes it touches, how, the bytes every path writes, and whether the address dies with the call.
fn uses(bytes: u32, mode: reach::Mode, covered: u32, dies: bool) -> reach::Reach {
    reach::Reach {
        bytes,
        mode: Some(mode),
        covered,
        dies,
        ..reach::Reach::default()
    }
}

fn referred_in(head: Head, body: Vec<Stmt>, project: &Project) -> Vec<Stmt> {
    rewritten_in(head, body, project, only(Pass::RefOut))
}

/// The value the statement at `at` of `done` evaluates.
fn value_at(done: &[Stmt], at: usize) -> Expr {
    match done.get(at) {
        Some(Stmt::Simple(ir::Stmt::Eval(value))) => value.clone(),
        other => panic!("an evaluation: {other:?}"),
    }
}

#[test]
fn an_out_needs_that_nothing_else_the_callee_can_reach_holds_the_address() {
    let out = reaching(uses(8, reach::Mode::Out, 8, true), 2);
    let out_of_three = reaching(uses(8, reach::Mode::Out, 8, true), 3);
    let by = |kind: ExprSugar, rest: Vec<Expr>| fill(Expr::sugar(kind, address(4)), rest);

    // Another argument that is an address the callee may follow anywhere.
    let other = fill(address(4), vec![address(6)]);
    let done = referred_in(head(&[]), vec![evaluated(other)], &out_of_three);
    assert_eq!(value_at(&done, 0), by(ExprSugar::Ref, vec![address(6)]));

    // An address of a local at or before it, taken elsewhere and kept, may reach it; one after it may not.
    let plain = fill(address(4), Vec::new());
    for (taken, kind) in [
        (2, ExprSugar::Ref),
        (4, ExprSugar::Ref),
        (6, ExprSugar::Out),
    ] {
        let body = vec![
            evaluated(plain.clone()),
            evaluated(native(vec![address(taken)])),
        ];
        let done = referred_in(head(&[]), body, &out);
        assert_eq!(value_at(&done, 0), by(kind, Vec::new()), "local {taken}");
    }

    // Its address handed to a function that keeps nothing dies there.
    let body = vec![evaluated(plain.clone()), evaluated(plain.clone())];
    let done = referred_in(head(&[]), body, &out);
    assert_eq!(value_at(&done, 0), by(ExprSugar::Out, Vec::new()));
    assert_eq!(value_at(&done, 1), by(ExprSugar::Out, Vec::new()));
}
