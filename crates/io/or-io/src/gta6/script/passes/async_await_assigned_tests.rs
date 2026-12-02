use super::*;
use crate::gta6::script::ir::{Const, FunctionKey, Kind, Returns};
use crate::gta6::script::project::{reach, Param, Signature};

const X: Var = Var::Local(5);
const Y: Var = Var::Local(6);

fn set(var: Var) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign {
        target: var,
        value: Expr::Const(Const {
            bits: 1,
            kind: Kind::Unknown,
        }),
    })
}

fn read(var: Var) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Eval(Expr::Var(var)))
}

/// A head of program 1 with eight locals and no variable proved.
fn head() -> Head {
    Head {
        value_types: Default::default(),
        program: 1,
        at: 0x100,
        name: "func_000100".to_owned(),
        returns: Returns::Void,
        params: 1,
        locals: 8,
        vars: Default::default(),
        incomplete: None,
    }
}

/// [`super::unset`] where no call is proved to fill anything.
fn unset(body: &[tree::Stmt], vars: &BTreeSet<Var>) -> BTreeSet<Var> {
    super::unset(body, vars, &head(), Project::empty(), false)
}

fn vars() -> BTreeSet<Var> {
    BTreeSet::from([X, Y])
}

fn test() -> Expr {
    Expr::Var(Var::Local(0))
}

#[test]
fn a_variable_assigned_on_every_way_before_it_is_read_is_set() {
    let body = vec![
        tree::Stmt::If {
            cond: test(),
            then: vec![set(X)],
            els: vec![set(X), set(Y)],
        },
        read(X),
        tree::Stmt::While {
            cond: test(),
            body: vec![set(Y), read(Y)],
        },
    ];
    assert!(unset(&body, &vars()).is_empty());
}

#[test]
fn a_variable_one_way_leaves_unassigned_is_unset() {
    let one_arm = vec![
        tree::Stmt::If {
            cond: test(),
            then: vec![set(X)],
            els: Vec::new(),
        },
        read(X),
    ];
    assert_eq!(unset(&one_arm, &vars()), BTreeSet::from([X]));
    // A loop may run no round: what it assigns is not assigned after it.
    let looped = vec![
        tree::Stmt::While {
            cond: test(),
            body: vec![set(X)],
        },
        read(X),
    ];
    assert_eq!(unset(&looped, &vars()), BTreeSet::from([X]));
}

#[test]
fn a_label_is_reached_with_what_its_jumps_hold() {
    let label = Label::At(0x40);
    // The jump goes past the assignment to the label, where the read stands.
    let body = vec![
        tree::Stmt::If {
            cond: test(),
            then: vec![tree::Stmt::Goto(label)],
            els: Vec::new(),
        },
        set(X),
        tree::Stmt::Label(label),
        read(X),
    ];
    assert_eq!(unset(&body, &vars()), BTreeSet::from([X]));
    // A jump the compiler alone wrote is no way the one body runs.
    let hidden = vec![
        tree::Stmt::Sugar(Box::new(Sugar::Hidden(vec![tree::Stmt::Goto(label)]))),
        set(X),
        tree::Stmt::Label(label),
        read(X),
    ];
    assert!(unset(&hidden, &vars()).is_empty());
    // A jump back to a label from where the variable is assigned keeps what the label was reached with first.
    let back = vec![
        tree::Stmt::Label(label),
        read(X),
        set(X),
        tree::Stmt::If {
            cond: test(),
            then: vec![tree::Stmt::Goto(label)],
            els: Vec::new(),
        },
    ];
    assert_eq!(unset(&back, &vars()), BTreeSet::from([X]));
}

#[test]
fn an_address_taken_before_the_assignment_is_a_read() {
    let body = vec![
        tree::Stmt::Simple(Stmt::Eval(Expr::AddrOf { var: X, cell: 0 })),
        set(X),
        read(X),
    ];
    assert_eq!(unset(&body, &vars()), BTreeSet::from([X]));
}

/// `F(&var)`, a call handed the whole address of `var`.
fn fill(var: Var) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Eval(Expr::Call {
        callee: crate::gta6::script::ir::Callee::Local {
            at: 0x400,
            name: "func_000400".to_owned(),
        },
        args: vec![Expr::AddrOf { var, cell: 0 }],
        returns: Some(0),
    }))
}

/// A project in which `func_000400` takes one cell, and does through it what `mode` says to the eight bytes it reaches.
fn reaching(mode: reach::Mode) -> Project {
    let mut project = Project::default();
    let key = FunctionKey::new(1, 0x400);
    let one = Param {
        kind: Kind::Unknown,
        cells: 1,
    };
    let signature = Signature {
        params: vec![one],
        ..Signature::default()
    };
    project.signatures.insert(key, signature);
    let held = reach::Reach {
        bytes: 8,
        mode: Some(mode),
        covered: match mode {
            reach::Mode::Out => 8,
            _ => 0,
        },
        dies: true,
        ..reach::Reach::default()
    };
    project.reach.insert(key, [(0, held)].into_iter().collect());
    project
}

#[test]
fn a_variable_whose_address_is_only_handed_whole_to_a_call_that_fills_it_is_set_by_it() {
    // `F(out x); read(x);`: the project proves F writes the whole of x before it reads any.
    let filled = vec![fill(X), read(X)];
    let out = reaching(reach::Mode::Out);
    assert!(super::unset(&filled, &vars(), &head(), &out, false).is_empty());
    // ⚠ A call that reads through the address, or one nothing proves, reads what x held: x is unset.
    let read_through = reaching(reach::Mode::Ref);
    assert_eq!(
        super::unset(&filled, &vars(), &head(), &read_through, false),
        BTreeSet::from([X])
    );
    assert_eq!(unset(&filled, &vars()), BTreeSet::from([X]));
    // Under `filled-locals`, any call handed the address alone fills it: C# reads no `ref` argument unassigned.
    assert!(super::unset(&filled, &vars(), &head(), Project::empty(), true).is_empty());
    // Its address reached otherwise too, as `&x + 4`, the call may read what x held: x is unset.
    let apart = vec![
        fill(X),
        tree::Stmt::Simple(Stmt::Eval(Expr::ByteOffset {
            addr: Box::new(Expr::AddrOf { var: X, cell: 0 }),
            offset: Box::new(Expr::Const(Const {
                bits: 4,
                kind: Kind::Unknown,
            })),
        })),
        read(X),
    ];
    assert_eq!(
        super::unset(&apart, &vars(), &head(), &out, false),
        BTreeSet::from([X])
    );
}
