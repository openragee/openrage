use std::collections::BTreeMap as Map;

use super::super::rewrite;
use super::*;
use crate::gta6::script::ir::{Const, Head, Kind, Returns, Scalar, StoreKind, VarInfo, Width};
use crate::gta6::script::{Names, Options, Project};

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn assign(n: u32, value: Expr) -> ir::Stmt {
    ir::Stmt::Assign {
        target: Var::Local(n),
        value,
    }
}

fn set_to(n: u32, value: Expr) -> Stmt {
    Stmt::Simple(assign(n, value))
}

fn eval(e: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(e))
}

/// A call of a function of the program itself.
fn call(args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "func_000200".to_owned(),
        },
        args,
        returns: Some(1),
    }
}

/// A call of the method of the runtime a list gives `path`.
fn runtime(path: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 0x0F03,
            method: 0,
        },
        args,
        returns: Some(0),
    }
}

fn head() -> Head {
    Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns: Returns::Cell,
        params: 1,
        locals: 8,
        vars: Map::new(),
        incomplete: None,
    }
}

fn function(body: Vec<Stmt>) -> tree::Function {
    tree::Function { head: head(), body }
}

/// What the pass makes of `body` under `options`, and what it found.
fn read_with(body: Vec<Stmt>, options: Options) -> (Vec<Stmt>, Found) {
    let mut f = function(body);
    let names = Names::default();
    let found = rewrite(&mut f, &Context::new(&names, Project::empty(), options));
    (f.body, found)
}

/// [`read_with`] every name on.
fn read(body: Vec<Stmt>) -> (Vec<Stmt>, Found) {
    read_with(body, Options::default())
}

/// The four bytes at offset 8 of the object `p0` refers to.
fn field() -> Expr {
    Expr::Load {
        ty: Scalar::I32,
        addr: Box::new(Expr::Var(Var::Param(0))),
        offset: 8,
    }
}

/// `store_i32(p0, 8, 0);`.
fn field_start() -> ir::Stmt {
    ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: Expr::Var(Var::Param(0)),
        offset: 8,
        value: int(0),
    }
}

/// `increment_i32(p0, 8);`.
fn field_step() -> ir::Stmt {
    ir::Stmt::StepI32 {
        addr: Expr::Var(Var::Param(0)),
        offset: 8,
        down: false,
    }
}

/// `while (load_i32(p0, 8) < 4) { <body> }`.
fn while_field(body: Vec<Stmt>) -> Stmt {
    Stmt::While {
        cond: Expr::binary(BinOp::Lt, field(), int(4)),
        body,
    }
}

#[test]
fn a_while_of_another_shape_is_no_for() {
    let step = || Stmt::Simple(field_step());
    let start = || Stmt::Simple(field_start());
    let work = || eval(call(Vec::new()));
    let skip = Stmt::If {
        cond: local(2),
        then: vec![Stmt::Continue],
        els: Vec::new(),
    };
    let elsewhere = ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: Expr::Var(Var::Param(0)),
        offset: 12,
        value: int(0),
    };
    let untested = Stmt::While {
        cond: local(2),
        body: vec![work(), step()],
    };
    let by_two = Stmt::While {
        cond: Expr::binary(BinOp::Lt, local(1), int(9)),
        body: vec![set_to(1, Expr::binary(BinOp::Add, local(1), int(2)))],
    };
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "the step is of more than one",
            vec![set_to(1, int(0)), by_two],
        ),
        (
            "a `continue` would go round the step",
            vec![start(), while_field(vec![skip, step()])],
        ),
        (
            "the statement before sets another place",
            vec![Stmt::Simple(elsewhere), while_field(vec![step()])],
        ),
        (
            "the body does not end in a step",
            vec![start(), while_field(vec![step(), work()])],
        ),
        ("the test does not read the place", vec![start(), untested]),
        (
            "nothing stands before the loop",
            vec![while_field(vec![step()])],
        ),
        (
            "something stands between",
            vec![start(), work(), while_field(vec![step()])],
        ),
    ];
    for (why, was) in cases {
        assert_eq!(read(was.clone()), (was, Found::default()), "{why}");
    }
}

/// `local_n = func();`: the taking of what is disposed.
fn take(n: u32) -> Stmt {
    set_to(n, call(Vec::new()))
}

/// `local_n.Dispose();`, through the runtime.
fn dispose(n: u32) -> Stmt {
    eval(runtime("Sample.Resource.Dispose", vec![local(n)]))
}

/// `if (local_n != null) { local_n.Dispose(); }`.
fn dispose_unless_null(n: u32) -> Stmt {
    Stmt::If {
        cond: Expr::binary(BinOp::Ne, Expr::cast(Scalar::U64, local(n)), int(0)),
        then: vec![dispose(n)],
        els: Vec::new(),
    }
}

/// `if (local_7) { <before> return 1; }`.
fn leave(before: Vec<Stmt>) -> Stmt {
    let mut then = before;
    then.push(Stmt::Return(Some(int(1))));
    Stmt::If {
        cond: local(7),
        then,
        els: Vec::new(),
    }
}

#[test]
fn statements_that_do_not_dispose_at_every_way_out_are_no_using() {
    let guard = || dispose_unless_null(1);
    let touch = |n: u32| eval(call(vec![local(n)]));
    let address = eval(call(vec![Expr::AddrOf {
        var: Var::Local(1),
        cell: 0,
    }]));
    let out = Stmt::If {
        cond: local(7),
        then: vec![Stmt::Break],
        els: Vec::new(),
    };
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "a return skips the disposal",
            vec![take(1), leave(Vec::new()), guard()],
        ),
        (
            "the disposal has no test for null",
            vec![take(1), touch(1), dispose(1)],
        ),
        (
            "a return disposes with no test for null",
            vec![take(1), leave(vec![dispose(1)]), guard()],
        ),
        (
            "the variable is read after the disposal",
            vec![take(1), guard(), touch(1)],
        ),
        (
            "the variable is taken again before the disposal",
            vec![take(1), touch(1), take(1), touch(1), guard()],
        ),
        (
            "the address of the variable is taken",
            vec![take(1), address, guard()],
        ),
        (
            "a jump leaves the statements",
            vec![take(1), Stmt::Goto(tree::Label::Block(9)), guard()],
        ),
        (
            "a `break` leaves the statements for the loop around them",
            vec![Stmt::While {
                cond: local(6),
                body: vec![take(1), out, guard()],
            }],
        ),
        ("nothing takes the variable", vec![touch(1), guard()]),
    ];
    for (why, was) in cases {
        let (is, found) = read(was.clone());
        assert_eq!((is, found.usings), (was, 0), "{why}");
    }
}

/// `Monitor.Enter(local_n);` or `Monitor.Exit(local_n);`, through the runtime.
fn monitor_call(member: &str, n: u32) -> Stmt {
    let path = format!("System.Threading.Monitor.{member}");
    eval(runtime(&path, vec![local(n)]))
}

#[test]
fn statements_that_do_not_leave_a_monitor_at_every_way_out_are_no_lock() {
    let two = eval(runtime(
        "System.Threading.Monitor.Enter",
        vec![local(3), local(4)],
    ));
    let other = eval(runtime("Sample.Resource.Enter", vec![local(3)]));
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "a return does not leave the monitor",
            vec![
                monitor_call("Enter", 3),
                leave(Vec::new()),
                monitor_call("Exit", 3),
            ],
        ),
        (
            "the variable is set between",
            vec![
                monitor_call("Enter", 3),
                set_to(3, int(0)),
                monitor_call("Exit", 3),
            ],
        ),
        (
            "another object is left",
            vec![monitor_call("Enter", 3), monitor_call("Exit", 4)],
        ),
        (
            "the entry takes a second argument",
            vec![two, monitor_call("Exit", 3)],
        ),
        (
            "the entry is of another type",
            vec![other, monitor_call("Exit", 3)],
        ),
        ("nothing enters", vec![monitor_call("Exit", 3)]),
    ];
    for (why, was) in cases {
        assert_eq!(read(was.clone()), (was, Found::default()), "{why}");
    }
}

/// `func(n);`.
fn marked(n: i32) -> ir::Stmt {
    ir::Stmt::Eval(call(vec![int(n)]))
}

fn block(n: i32, term: Terminator) -> cfg::Block {
    cfg::Block {
        at: None,
        stmts: vec![marked(n)],
        term,
    }
}

fn catching(ty: Option<u64>, blocks: Vec<usize>, handler: usize) -> cfg::Region {
    cfg::Region {
        kind: cfg::RegionKind::Catch(ty.map(TypeKey)),
        blocks,
        handler,
    }
}

fn all_on(names: &Names) -> Context<'_> {
    Context::new(names, Project::empty(), Options::default())
}

#[test]
fn a_jump_into_a_handler_from_outside_it_leaves_the_function_as_its_blocks() {
    // The third block is reached by no jump, and jumps into the handler after it.
    let blocks = vec![
        block(0, Terminator::Jump(1)),
        block(1, Terminator::Jump(4)),
        block(2, Terminator::Jump(3)),
        block(3, Terminator::Jump(4)),
        block(4, Terminator::Return(None)),
    ];
    let f = cfg::Function {
        head: head(),
        cfg: cfg::Cfg { blocks },
    };
    let names = Names::default();
    let regions = [catching(None, vec![1], 3), catching(None, vec![0], 2)];
    let flat = cfg::flat(f.clone());
    assert_eq!(protected(f, &regions, &all_on(&names)), flat);
}

/// [`read`] where `local_n` is a value of `cells` cells: the variables after it are cells of its own.
fn read_wide(body: Vec<Stmt>, n: u32, cells: u32) -> (Vec<Stmt>, Found) {
    let mut f = function(body);
    let info = VarInfo {
        width: Width::Cells,
        kind: Kind::Aggregate(cells),
        name: None,
        single: false,
    };
    f.head.vars.insert(Var::Local(n), info);
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let found = rewrite(&mut f, &cx);
    (f.body, found)
}

#[test]
fn what_a_wider_variable_changes_by_its_cells_is_no_using_and_no_lock() {
    // Between the taking and the leaving, `local_0` or `local_2`, where of two cells, is assigned
    // over the disposed `local_1` or the locked `local_3`.
    let used = vec![take(1), set_to(0, int(0)), dispose_unless_null(1)];
    let locked = vec![
        monitor_call("Enter", 3),
        set_to(2, int(0)),
        monitor_call("Exit", 3),
    ];
    for (was, wide) in [(used, 0), (locked, 2)] {
        let (is, found) = read(was.clone());
        assert_eq!(found.usings + found.locks, 1, "{was:?}");
        assert_ne!(is, was);
        let (is, found) = read_wide(was.clone(), wide, 2);
        assert_eq!((is, found.usings + found.locks, found.refused), (was, 0, 0));
    }
}
