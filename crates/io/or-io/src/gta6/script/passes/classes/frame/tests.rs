use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::ir::{Callee, Returns, Scalar};

fn head() -> Head {
    Head {
        value_types: BTreeMap::new(),
        program: 3,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 8,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn address(var: Var) -> Expr {
    Expr::AddrOf { var, cell: 0 }
}

fn local(n: u32) -> Var {
    Var::Local(n)
}

/// A statement that hands `args` to the program's function at 0x80.
fn hands(args: Vec<Expr>) -> Stmt {
    let callee = Callee::Local {
        at: 0x80,
        name: "func_000080".to_owned(),
    };
    Stmt::Simple(ir::Stmt::Eval(Expr::Call {
        callee,
        args,
        returns: None,
    }))
}

/// A load of `ty` at `offset` through `addr`.
fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
    }
}

/// Which of locals 0 to 4 `body` leaves private in a project that says nothing.
fn private(body: &[Stmt], head: &Head) -> Vec<u32> {
    private_in(body, head, &Project::default())
}

fn private_in(body: &[Stmt], head: &Head, project: &Project) -> Vec<u32> {
    let frame = Frame::of(body, head, project);
    (0..5).filter(|n| frame.private(local(*n), head)).collect()
}

#[test]
fn an_address_handed_on_or_kept_reaches_its_local_and_every_one_after_it() {
    let head = head();
    let handed = hands(vec![address(local(2))]);
    assert_eq!(private(&[handed], &head), [0, 1]);
    let kept = Stmt::Simple(ir::Stmt::Assign {
        target: local(4),
        value: address(local(1)),
    });
    assert_eq!(private(&[kept], &head), [0]);
    // An address moved by a count of bytes is handed on, wherever it then points.
    let moved = Expr::ByteOffset {
        addr: Box::new(address(local(3))),
        offset: Box::new(Expr::Var(Var::Param(1))),
    };
    let read = hands(vec![load(Scalar::I32, moved, 0)]);
    assert_eq!(private(&[read], &head), [0, 1, 2]);
    // A global's address reaches no local.
    let global = Var::Global {
        program: 3,
        offset: 0x10,
        statics: false,
    };
    assert_eq!(
        private(&[hands(vec![address(global)])], &head),
        [0, 1, 2, 3, 4]
    );
}

#[test]
fn a_jump_or_a_label_anywhere_in_a_body_runs_it_out_of_the_order_it_is_written_in() {
    let label = tree::Label::Block(1);
    let cond = Expr::Var(Var::Param(1));
    let nested = |inner: Stmt| Stmt::If {
        cond: cond.clone(),
        then: Vec::new(),
        els: vec![Stmt::While {
            cond: cond.clone(),
            body: vec![inner],
        }],
    };
    assert!(!jumps(&[]));
    assert!(!jumps(&[
        hands(vec![address(local(1))]),
        nested(Stmt::Break),
        Stmt::Return(None),
    ]));
    for inner in [Stmt::Goto(label), Stmt::Label(label)] {
        let around = [hands(Vec::new()), nested(inner.clone())];
        assert!(jumps(&around), "{inner:?}");
        assert!(jumps(&[inner]));
    }
    // A construct's own statements are looked in too.
    let hidden = Stmt::Sugar(Box::new(Sugar::Hidden(vec![Stmt::Goto(label)])));
    assert!(jumps(&[hidden]));
}
