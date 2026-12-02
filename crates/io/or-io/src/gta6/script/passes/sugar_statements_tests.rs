use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::cfg;
use crate::gta6::script::ir::{Const, Returns, StoreKind};
use crate::gta6::script::{Names, Options, Project};

// Made up: a script type's hash for the collection's interface and for the type whose slot
// yields the item, and two builtin indices for the enumerator's interface and the disposable's.
const ENUMERABLE: u64 = 0x1111_2222_3333_4444;
const ITEMS: u64 = 0x5555_6666_7777_8888;
const ENUMERATOR: u64 = 0x8000_0F01;
const DISPOSABLE: u64 = 0x8000_0F02;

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

fn set(n: u32, value: Expr) -> Stmt {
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

fn op(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Intrinsic {
            name: name.to_owned(),
            ty: None,
            wrapper: Some(name.to_owned()),
        },
        args,
        returns: Some(1),
    }
}

/// A call of slot 0 of the type `ty`.
fn slot(ty: u64, args: Vec<Expr>) -> Expr {
    let ty = TypeKey(ty).to_string();
    Expr::Call {
        callee: Callee::Virtual {
            class: ty.clone(),
            method: "Method_0".to_owned(),
            ty,
            slot: 0,
        },
        args,
        returns: Some(1),
    }
}

fn function(body: Vec<Stmt>) -> tree::Function {
    tree::Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at: 0x10,
            name: "func_000010".to_owned(),
            returns: Returns::Cell,
            params: 1,
            locals: 8,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        body,
    }
}

/// What the pass makes of `body` with every name on, and what it found.
fn read(body: Vec<Stmt>, names: &Names) -> (Vec<Stmt>, Found) {
    let mut f = function(body);
    let cx = Context::new(names, Project::empty(), Options::default());
    let found = rewrite(&mut f, &cx);
    (f.body, found)
}

/// [`read`] with the names of the blocks off: what is made of the loops alone.
// A loop that is no `foreach` may still be the body of a `using` of its enumerator.
fn read_loops(body: Vec<Stmt>, names: &Names) -> (Vec<Stmt>, Found) {
    let mut f = function(body);
    let loops = Options::default().without(Pass::Using).without(Pass::Lock);
    let found = rewrite(&mut f, &Context::new(names, Project::empty(), loops));
    (f.body, found)
}

/// [`read`] where `local_3` is known to be a value of three cells.
fn read_wide(body: Vec<Stmt>) -> (Vec<Stmt>, Found) {
    let mut f = function(body);
    let wide = VarInfo {
        width: Width::Cells,
        kind: Kind::Aggregate(3),
        name: None,
        single: false,
    };
    f.head.vars.insert(Var::Local(3), wide);
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let found = rewrite(&mut f, &cx);
    (f.body, found)
}

/// `local_5 <op> array_length(local_<array>)`, both sides read as `int`.
fn length_test(op_: BinOp, array: u32) -> Expr {
    let length = Expr::cast(Scalar::I32, op("array_length", vec![local(array)]));
    Expr::binary(op_, Expr::cast(Scalar::I32, local(5)), length)
}

/// `local_6 = <reader>(local_<array>, local_5);`.
fn element(reader: &str, array: u32) -> Stmt {
    set(6, op(reader, vec![local(array), local(5)]))
}

/// `for (local_5 = 0; <cond>; local_5++) { <body> }`.
fn looped(cond: Expr, body: Vec<Stmt>) -> Stmt {
    let up = Expr::binary(BinOp::Add, Expr::cast(Scalar::I32, local(5)), int(1));
    Stmt::For {
        init: Some(Box::new(assign(5, int(0)))),
        cond: Some(cond),
        step: Some(Box::new(assign(5, up))),
        body,
    }
}

/// `for (local_5 = 0; local_5 < local_4.Length; local_5++) { local_6 = local_4[local_5]; <rest> }`.
fn counted(rest: Vec<Stmt>) -> Stmt {
    let mut body = vec![element("array_get_u64", 4)];
    body.extend(rest);
    looped(length_test(BinOp::Lt, 4), body)
}

#[test]
fn a_counted_loop_that_reads_each_element_first_is_a_foreach() {
    let was = vec![counted(vec![eval(call(vec![local(6)]))])];
    let (is, found) = read(was.clone(), &Names::default());
    let one = Found {
        arrays: 1,
        ..Found::default()
    };
    assert_eq!(found, one);
    let [Stmt::Sugar(made)] = is.as_slice() else {
        panic!("{is:?}")
    };
    let Sugar::Foreach {
        setup,
        item,
        body,
        step,
        after,
        ..
    } = &**made
    else {
        panic!("{made:?}")
    };
    assert_eq!(setup, &vec![assign(5, int(0))]);
    assert_eq!(Stmt::Simple((**item).clone()), element("array_get_u64", 4));
    assert_eq!(body, &vec![eval(call(vec![local(6)]))]);
    assert!(step.is_some() && after.is_empty());
    // The way back: the blocks of the loop it was read from.
    assert_eq!(cfg::lower_body(is), cfg::lower_body(was));
}

#[test]
fn a_loop_that_uses_its_index_its_array_or_its_item_otherwise_stays_a_for() {
    let touch = |n: u32| eval(call(vec![local(n)]));
    let address = |n: u32| {
        eval(call(vec![Expr::AddrOf {
            var: Var::Local(n),
            cell: 0,
        }]))
    };
    let inside = Stmt::Label(tree::Label::Block(1));
    let cases: Vec<(&str, Vec<Stmt>, usize)> = vec![
        (
            "the index is read in the body",
            vec![counted(vec![touch(5)])],
            1,
        ),
        (
            "the index is read after the loop",
            vec![counted(Vec::new()), touch(5)],
            1,
        ),
        (
            "a loop inside steps the same index",
            vec![counted(vec![counted(Vec::new())])],
            2,
        ),
        (
            "the array is assigned in the body",
            vec![counted(vec![set(4, local(0))])],
            1,
        ),
        (
            "the item is assigned again",
            vec![counted(vec![set(6, int(7))])],
            1,
        ),
        (
            "the address of the index is taken",
            vec![address(5), counted(Vec::new())],
            1,
        ),
        (
            "the address of the array is taken and the body makes a call",
            vec![address(4), counted(vec![touch(0)])],
            1,
        ),
        (
            "the address of the item is taken",
            vec![counted(vec![address(6)])],
            1,
        ),
        ("a label stands in the body", vec![counted(vec![inside])], 1),
    ];
    for (why, was, refused) in cases {
        let (is, found) = read(was.clone(), &Names::default());
        assert_eq!(is, was, "{why}");
        let none = Found {
            refused,
            ..Found::default()
        };
        assert_eq!(found, none, "{why}");
    }
}

/// A list that names slot 0 of the three made-up types as the members a `foreach` is made of.
fn members() -> Names {
    let mut names = Names::default();
    let listed = [
        (ENUMERABLE, "GetEnumerator"),
        (ENUMERATOR, "MoveNext"),
        (ITEMS, "get_Current"),
        (DISPOSABLE, "Dispose"),
    ];
    for (ty, name) in listed {
        names.methods.insert((TypeKey(ty), 0), name.to_owned());
    }
    names
}

/// `local_e = local_c.GetEnumerator(); while ((uint)local_e.MoveNext() != 0) { local_x = local_e.Current; <rest> }`, then `after`.
fn enumerated_as(c: u32, e: u32, x: u32, rest: Vec<Stmt>, after: Vec<Stmt>) -> Vec<Stmt> {
    let mut body = vec![set(x, slot(ITEMS, vec![local(e)]))];
    body.extend(rest);
    let moved = Expr::cast(Scalar::U32, slot(ENUMERATOR, vec![local(e)]));
    let mut all = vec![
        set(e, slot(ENUMERABLE, vec![local(c)])),
        Stmt::While {
            cond: Expr::binary(BinOp::Ne, moved, int(0)),
            body,
        },
    ];
    all.extend(after);
    all
}

/// [`enumerated_as`] over `local_0`, with the enumerator in `local_1` and the item in `local_2`.
fn enumerated(rest: Vec<Stmt>, after: Vec<Stmt>) -> Vec<Stmt> {
    enumerated_as(0, 1, 2, rest, after)
}

/// `local_n.Dispose();`.
fn dispose(n: u32) -> Stmt {
    eval(slot(DISPOSABLE, vec![local(n)]))
}

/// `if (local_n != null) { local_n.Dispose(); }`.
fn dispose_unless_null(n: u32) -> Stmt {
    Stmt::If {
        cond: Expr::binary(BinOp::Ne, Expr::cast(Scalar::U64, local(n)), int(0)),
        then: vec![dispose(n)],
        els: Vec::new(),
    }
}

/// `if (local_2) { <before> return <value>; }`.
fn leave(before: Vec<Stmt>, value: Expr) -> Stmt {
    let mut then = before;
    then.push(Stmt::Return(Some(value)));
    Stmt::If {
        cond: local(2),
        then,
        els: Vec::new(),
    }
}

#[test]
fn an_enumerator_loop_stays_a_loop_where_a_way_out_or_another_use_says_otherwise() {
    let guard = || dispose_unless_null(1);
    let touch = |n: u32| eval(call(vec![local(n)]));
    let field = Expr::Load {
        ty: Scalar::I32,
        addr: Box::new(local(0)),
        offset: 8,
    };
    let away = Stmt::Goto(tree::Label::Block(9));
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "a return skips the disposal",
            enumerated(vec![leave(Vec::new(), int(1))], vec![guard()]),
        ),
        (
            "a return disposes in another shape",
            enumerated(vec![leave(vec![dispose(1)], int(1))], vec![guard()]),
        ),
        (
            "a return hands back what the disposal may change",
            enumerated(vec![leave(vec![guard()], field)], vec![guard()]),
        ),
        (
            "only a return disposes",
            enumerated(vec![leave(vec![guard()], int(1))], Vec::new()),
        ),
        (
            "the enumerator is used in the body",
            enumerated(vec![touch(1)], vec![guard()]),
        ),
        (
            "the enumerator is used after the loop",
            enumerated(Vec::new(), vec![guard(), touch(1)]),
        ),
        (
            "a jump leaves the body",
            enumerated(vec![away], vec![guard()]),
        ),
        (
            "the item is assigned again",
            enumerated(vec![set(2, int(0))], vec![guard()]),
        ),
    ];
    for (why, was) in cases {
        let (is, found) = read_loops(was.clone(), &members());
        assert_eq!(is, was, "{why}");
        let none = Found {
            refused: 1,
            ..Found::default()
        };
        assert_eq!(found, none, "{why}");
    }
}

/// `local_4[local_5]` read as an `int`, where the loop of [`looped`] reads it in place.
fn in_place() -> Expr {
    op("array_get_i32", vec![local(4), local(5)])
}

/// `local_4[local_5]` read as a value of the cells `returns` states.
fn wide(returns: Option<u32>) -> Expr {
    Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_value".to_owned(),
            ty: None,
            wrapper: Some("array_get_value".to_owned()),
        },
        args: vec![local(4), local(5)],
        returns,
    }
}

/// `local_4 = p0; for (local_5 = 0; local_5 < local_4.Length; local_5++) { <body> }`.
fn over_parameter(body: Vec<Stmt>) -> Vec<Stmt> {
    vec![
        set(4, Expr::Var(Var::Param(0))),
        looped(length_test(BinOp::Lt, 4), body),
    ]
}

#[test]
fn an_element_read_in_place_is_no_item_where_it_may_have_changed_or_is_read_otherwise() {
    let used = |element: Expr| eval(call(vec![element]));
    let store = Stmt::Simple(ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: local(0),
        offset: 8,
        value: int(1),
    });
    let unstated = wide(None);
    let at_two_types = op("array_get_u32", vec![local(4), local(5)]);
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "a call is made before the read, in the same statement",
            vec![eval(call(vec![call(vec![local(0)]), in_place()]))],
        ),
        (
            "a call is made before the read, in the statement before",
            vec![used(local(0)), used(in_place())],
        ),
        (
            "a store is made before the read",
            vec![store, used(in_place())],
        ),
        (
            "the read is under a test that calls",
            vec![Stmt::If {
                cond: call(vec![local(0)]),
                then: vec![used(in_place())],
                els: Vec::new(),
            }],
        ),
        (
            "the way before the read calls under a test",
            vec![
                Stmt::If {
                    cond: local(0),
                    then: vec![used(local(1))],
                    els: Vec::new(),
                },
                used(in_place()),
            ],
        ),
        (
            "the read is in a loop of the body",
            vec![Stmt::While {
                cond: local(0),
                body: vec![used(in_place())],
            }],
        ),
        (
            "the element is read again after a call",
            vec![used(in_place()), used(in_place())],
        ),
        (
            "the element is read again after a store",
            vec![
                Stmt::Simple(ir::Stmt::Store {
                    kind: StoreKind::I32,
                    addr: local(0),
                    offset: 8,
                    value: in_place(),
                }),
                set(7, in_place()),
            ],
        ),
        (
            "the element is read at two types",
            vec![eval(call(vec![in_place(), at_two_types]))],
        ),
        (
            "the element is read again in a loop that calls",
            vec![Stmt::If {
                cond: Expr::binary(BinOp::Gt, in_place(), int(0)),
                then: vec![Stmt::While {
                    cond: local(0),
                    body: vec![used(in_place())],
                }],
                els: Vec::new(),
            }],
        ),
        (
            "the cells of the element are not stated",
            vec![used(unstated)],
        ),
        (
            "the index is read as itself",
            vec![used(Expr::cast(Scalar::I32, local(5)))],
        ),
    ];
    for (why, body) in cases {
        let was = over_parameter(body);
        let mut f = function(was.clone());
        let names = Names::default();
        let cx = Context::new(&names, Project::empty(), Options::default());
        let found = rewrite(&mut f, &cx);
        assert_eq!((found.arrays, found.refused), (0, 1), "{why}");
        assert_eq!((f.body, f.head.vars.len()), (was, 0), "{why}");
    }
}

/// A global cell of the program's statics, which a call may change behind its name.
fn global(offset: u32) -> Var {
    Var::Global {
        program: 1,
        offset,
        statics: true,
    }
}

/// `for (local_5 = 0; local_5 < <array>.Length; local_5++) { local_6 = <array>[local_5]; <rest> }`.
fn counted_over(array: Expr, rest: Vec<Stmt>) -> Stmt {
    let length = Expr::cast(Scalar::I32, op("array_length", vec![array.clone()]));
    let cond = Expr::binary(BinOp::Lt, Expr::cast(Scalar::I32, local(5)), length);
    let mut body = vec![set(6, op("array_get_u64", vec![array, local(5)]))];
    body.extend(rest);
    looped(cond, body)
}

/// `local_7 = local_7 + local_6;`: what writes no memory and calls nothing.
fn summed() -> Stmt {
    set(7, Expr::binary(BinOp::Add, local(7), local(6)))
}

#[test]
fn an_array_something_else_may_change_is_gone_through_where_the_loop_runs_nothing_that_may() {
    let names = Names::default();
    let over_global = |rest: Vec<Stmt>| vec![counted_over(Expr::Var(global(0x40)), rest)];

    // A global array, and a local one whose address a call was handed before the loop.
    let handed = eval(call(vec![Expr::AddrOf {
        var: Var::Local(4),
        cell: 0,
    }]));
    let quiet: Vec<Vec<Stmt>> = vec![
        over_global(vec![summed()]),
        vec![handed.clone(), counted(vec![summed()])],
    ];
    for was in quiet {
        let (is, found) = read(was.clone(), &names);
        assert_eq!((found.arrays, found.refused), (1, 0), "{was:?}");
        assert!(
            is.iter().any(|stmt| matches!(stmt, Stmt::Sugar(_))),
            "{is:?}"
        );
        assert_eq!(cfg::lower_body(is), cfg::lower_body(was));
    }

    // ⚠ The test reads the array again each round: a call, a store or a write to another global
    // there may change it, and the loop stays.
    let store = Stmt::Simple(ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: local(0),
        offset: 8,
        value: int(1),
    });
    let other = Stmt::Simple(ir::Stmt::Assign {
        target: global(0x48),
        value: local(6),
    });
    let loud: Vec<(&str, Vec<Stmt>)> = vec![
        ("a call", over_global(vec![eval(call(Vec::new()))])),
        ("a store", over_global(vec![store])),
        ("another global assigned", over_global(vec![other])),
        (
            "a call after the address was handed",
            vec![handed, counted(vec![eval(call(Vec::new()))])],
        ),
    ];
    for (why, was) in loud {
        let (is, found) = read(was.clone(), &names);
        assert_eq!(is, was, "{why}");
        assert_eq!((found.arrays, found.refused), (0, 1), "{why}");
    }
}

#[test]
fn an_index_a_wider_variable_names_by_its_cells_is_no_loops_alone() {
    // `local_3`, of three cells, holds the index's: reading it reads what the loop left there.
    let was = vec![counted(Vec::new()), eval(call(vec![local(3)]))];
    let (is, found) = read(was.clone(), &Names::default());
    assert_eq!((found.arrays, found.refused), (1, 0));
    assert_ne!(is, was);
    let (is, found) = read_wide(was.clone());
    assert_eq!((is, found.arrays, found.refused), (was, 0, 1));
}

#[test]
fn dead_zero_init_immediately_overwritten_is_removed_only_when_sound() {
    let names = Names::default();
    let zero_bytes = |n: u32, bytes: u32| {
        Stmt::Simple(ir::Stmt::ZeroBytes {
            addr: Expr::AddrOf {
                var: Var::Local(n),
                cell: 0,
            },
            bytes,
        })
    };
    let g = global(0x20);
    let set_g = |value: Expr| Stmt::Simple(ir::Stmt::Assign { target: g, value });

    // Removed: plain zero-init followed by call or constant overwrite, and whole-var ZeroBytes,
    // including inside nested blocks.
    let nested = Stmt::If {
        cond: local(7),
        then: vec![set(0, int(0)), set(0, call(vec![int(1)]))],
        els: vec![zero_bytes(1, 8), set(1, int(9))],
    };
    let (is, _) = read(vec![nested], &names);
    assert_eq!(
        is,
        vec![Stmt::If {
            cond: local(7),
            then: vec![set(0, call(vec![int(1)]))],
            els: vec![set(1, int(9))],
        }]
    );

    // Preserved: rhs mentions the target, target is global, target is addressed elsewhere,
    // or rhs may throw inside a try body.
    let self_read = vec![
        set(0, int(0)),
        set(0, Expr::binary(BinOp::Add, local(0), int(1))),
    ];
    assert_eq!(read(self_read.clone(), &names).0, self_read);

    let global_write = vec![set_g(int(0)), set_g(int(5))];
    assert_eq!(read(global_write.clone(), &names).0, global_write);

    let addressed = vec![
        eval(call(vec![Expr::AddrOf {
            var: Var::Local(0),
            cell: 0,
        }])),
        set(0, int(0)),
        set(0, int(5)),
    ];
    assert_eq!(read(addressed.clone(), &names).0, addressed);

    let in_try = vec![Stmt::Sugar(Box::new(Sugar::Try {
        body: vec![
            set(0, int(0)),
            set(0, call(Vec::new())),
            set(1, int(0)),
            set(1, int(42)),
        ],
        catches: Vec::new(),
        finally: vec![eval(call(vec![local(0)]))],
    }))];
    let (after_try, _) = read(in_try, &names);
    assert_eq!(
        after_try,
        vec![Stmt::Sugar(Box::new(Sugar::Try {
            body: vec![set(0, int(0)), set(0, call(Vec::new())), set(1, int(42))],
            catches: Vec::new(),
            finally: vec![eval(call(vec![local(0)]))],
        }))]
    );

    // With Pass::ZeroInit off, dead zero-inits stay untouched.
    let mut f = function(vec![set(0, int(0)), set(0, int(5))]);
    let off = Options::default().without(Pass::ZeroInit);
    rewrite(&mut f, &Context::new(&names, Project::empty(), off));
    assert_eq!(f.body, vec![set(0, int(0)), set(0, int(5))]);
}
