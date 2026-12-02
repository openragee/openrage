use super::super::tests::{case, forever, not, p, returns, s, same_flow, when};
use super::super::tidy;
use super::*;
use crate::gta6::script::cfg;
use crate::gta6::script::ir::{Callee, Returns, VarInfo};

const L: Label = Label::Block(7);
const M: Label = Label::Block(8);

fn goes(label: Label) -> Stmt {
    Stmt::Goto(label)
}

/// `if (cond) { then }`.
fn only(cond: Expr, then: Vec<Stmt>) -> Stmt {
    when(cond, then, Vec::new())
}

/// The `goto`s that name each label of `body`.
fn counted(body: &[Stmt]) -> HashMap<Label, u32> {
    let mut named = HashMap::new();
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(label) => *named.entry(*label).or_insert(0) += 1,
                Stmt::If { then, els, .. } => {
                    work.push(then.as_slice());
                    work.push(els.as_slice());
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push(body.as_slice());
                }
                Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|case| case.body.as_slice()));
                }
                _ => {}
            }
        }
    }
    named
}

/// The rules over `body`, with the tidy-up between rounds as the pass runs them: the result must be the same flow, and the count of each label's `goto`s must be what is left of them.
fn swept(body: Vec<Stmt>) -> Vec<Stmt> {
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut named = counted(&body);
    let mut out = body;
    for _ in 0..4 {
        if !rewritten(&mut out, &mut named, None, true) {
            break;
        }
        tidy(&mut out, &mut named);
    }
    let after = cfg::lower_body(out.clone()).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{out:#?}");
    }
    let left = counted(&out);
    for (label, count) in &named {
        assert_eq!(left.get(label).copied().unwrap_or(0), *count, "{label}");
    }
    out
}

// ---- a jump over statements ---------------------------------------------------------------

#[test]
fn a_jump_is_not_nested_past_another_label_or_beside_an_else_that_leaves() {
    // `M` stands between the jump and `L`: as an else, `s1` would take `M` with it or stop short of `L`.
    let crossed = vec![
        only(p(0), vec![goes(L)]),
        s(1),
        Stmt::Label(M),
        s(2),
        only(p(1), vec![goes(M)]),
        Stmt::Label(L),
        s(3),
        returns(),
    ];
    assert_eq!(swept(crossed.clone()), crossed);
    // The else returns, so nothing ran on into `s1`.
    let left = vec![
        when(p(0), vec![goes(L)], vec![returns()]),
        s(1),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    assert_eq!(swept(left.clone()), left);
}

// ---- break and continue -------------------------------------------------------------------

// ---- a guard that returns -----------------------------------------------------------------

#[test]
fn a_return_that_calls_is_not_written_twice() {
    let call = Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args: Vec::new(),
        returns: None,
    };
    let arm = vec![s(1), only(p(1), vec![goes(L)])];
    let body = vec![
        only(p(0), arm),
        Stmt::Return(Some(call)),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    assert_eq!(swept(body.clone()), body);
}

// ---- a loop and what follows it -----------------------------------------------------------

#[test]
fn a_loop_keeps_out_a_tail_that_would_leave_it_or_that_two_breaks_lead_to() {
    let lp = |ways: Vec<Stmt>| {
        let mut body = vec![only(p(0), vec![goes(L)]), s(1)];
        body.extend(ways);
        body.push(s(2));
        Stmt::While {
            cond: forever(),
            body,
        }
    };
    let one = only(p(1), vec![Stmt::Break]);
    // Two ways to the tail: at either, the other would need the tail too.
    let twice = vec![
        lp(vec![one.clone(), only(p(2), vec![Stmt::Break])]),
        s(3),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    assert_eq!(swept(twice.clone()), twice);
    // The tail's `break` leaves the outer loop; inside the inner one it would leave that.
    let outer = vec![
        Stmt::While {
            cond: p(3),
            body: vec![lp(vec![one]), s(3), Stmt::Break, Stmt::Label(L), s(4)],
        },
        returns(),
    ];
    assert_eq!(swept(outer.clone()), outer);
}

#[test]
fn a_do_that_continues_or_breaks_keeps_its_test() {
    for way in [Stmt::Continue, Stmt::Break] {
        // A `continue` goes to the test and a `break` lands before `s3`: neither does in `while (true)`.
        let body = vec![
            Stmt::DoWhile {
                body: vec![s(1), only(p(0), vec![goes(L)]), only(p(2), vec![way]), s(2)],
                cond: p(1),
            },
            s(3),
            Stmt::Label(L),
            s(4),
            returns(),
        ];
        assert_eq!(swept(body.clone()), body);
    }
}

// ---- a constant set after a construct whose jumps past it set the variable first ----------

/// A `stack_` variable, one cell.
const T: Var = Var::Stack { at: 0x40, index: 0 };

fn give(var: Var, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target: var, value })
}

fn k(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

/// A head that declares each variable one cell wide, proved alone in its cells or not.
fn head_of(vars: &[(Var, Width, bool)]) -> Head {
    Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns: Returns::Cell,
        params: 10,
        locals: 100,
        vars: vars
            .iter()
            .map(|(var, width, single)| {
                let info = VarInfo {
                    single: *single,
                    ..VarInfo::new(*width)
                };
                (*var, info)
            })
            .collect(),
        incomplete: None,
    }
}

/// `f(&var);`: a call handed the address of `var`.
fn handing(var: Var) -> ir::Stmt {
    let call = Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "func_000200".to_owned(),
        },
        args: vec![Expr::AddrOf { var, cell: 0 }],
        returns: None,
    };
    ir::Stmt::Eval(call)
}

fn handed(var: Var) -> Stmt {
    Stmt::Simple(handing(var))
}

/// The rules as the pass runs them, `head` saying which assignments may move: the count of each label's `goto`s must be what is left of them.
fn moved(body: Vec<Stmt>, head: &Head) -> Vec<Stmt> {
    moved_beside(body, head, &HashSet::new())
}

/// [`moved`], with `alone` the locals the blocks show no address reaches.
fn moved_beside(body: Vec<Stmt>, head: &Head, alone: &HashSet<Var>) -> Vec<Stmt> {
    let mut named = counted(&body);
    let mut out = body;
    for _ in 0..4 {
        let private = Private::of(head, &out, alone);
        if !rewritten(&mut out, &mut named, Some(&private), true) {
            break;
        }
        tidy(&mut out, &mut named);
    }
    let left = counted(&out);
    for (label, count) in &named {
        assert_eq!(left.get(label).copied().unwrap_or(0), *count, "{label}");
    }
    out
}

/// `while (p1) { s1; if (p2) { var = p3; <way> } }`.
fn search(var: Var, way: Stmt) -> Stmt {
    Stmt::While {
        cond: p(1),
        body: vec![s(1), only(p(2), vec![give(var, p(3)), way])],
    }
}

#[test]
fn a_constant_stays_behind_a_construct_a_way_out_of_which_does_not_set_it() {
    let head = head_of(&[(T, Width::Cell, false)]);
    // A jump past it that sets nothing: `t` keeps what it held before. (`s1` keeps the loop's
    // test from being tested again after it.)
    let unset = vec![
        Stmt::While {
            cond: p(1),
            body: vec![
                s(1),
                only(p(2), vec![give(T, p(3)), goes(L)]),
                only(p(5), vec![goes(L)]),
            ],
        },
        give(T, k(-1)),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    assert_eq!(moved(unset.clone(), &head), unset);
    // An assignment that runs on: the constant must still come after it.
    let runs_on = vec![
        Stmt::While {
            cond: p(1),
            body: vec![
                s(1),
                give(T, p(6)),
                only(p(2), vec![give(T, p(3)), goes(L)]),
            ],
        },
        give(T, k(-1)),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    assert_eq!(moved(runs_on.clone(), &head), runs_on);
    // A test of the loop reads it.
    let read = vec![
        Stmt::While {
            cond: Expr::Var(T),
            body: vec![s(1), only(p(2), vec![give(T, p(3)), goes(L)])],
        },
        give(T, k(-1)),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    assert_eq!(moved(read.clone(), &head), read);
}

#[test]
fn a_constant_of_a_variable_an_address_may_reach_stays_where_it_is() {
    let body = |var: Var, extra: Vec<Stmt>| {
        let mut body = vec![search(var, goes(L)), give(var, k(-1)), Stmt::Label(L), s(4)];
        body.extend(extra);
        body.push(returns());
        body
    };
    // The temporary's own address is handed out.
    let head = head_of(&[(T, Width::Cell, false)]);
    let handed_out = body(T, vec![handed(T)]);
    assert_eq!(moved(handed_out.clone(), &head), handed_out);
    // A local of one cell moves only while it is proved alone and no frame address is taken.
    let local = Var::Local(30);
    let alone = head_of(&[(local, Width::Cell, true)]);
    let out = moved(body(local, Vec::new()), &alone);
    assert_eq!(out[0], give(local, k(-1)));
    let unproved = head_of(&[(local, Width::Cell, false)]);
    assert_eq!(
        moved(body(local, Vec::new()), &unproved),
        body(local, Vec::new())
    );
    let framed = body(local, vec![handed(Var::Local(29))]);
    assert_eq!(moved(framed.clone(), &alone), framed);
}

#[test]
fn a_local_is_alone_only_where_no_address_handed_out_reaches_it() {
    let (low, held, high) = (Var::Local(28), Var::Local(29), Var::Local(30));
    let blocks = vec![cfg::Block {
        at: None,
        stmts: vec![handing(held)],
        term: cfg::Terminator::Return(None),
    }];
    let of = |vars: &[(Var, Width, bool)]| cfg::Function {
        head: head_of(vars),
        cfg: cfg::Cfg {
            blocks: blocks.clone(),
        },
    };
    // One cell wide, the local handed out ends where it starts.
    let bounded = of(&[
        (low, Width::Cell, true),
        (held, Width::Cell, true),
        (high, Width::Cell, true),
    ]);
    assert_eq!(alone(&bounded), HashSet::from([low, high]));
    // Nothing bounds it: every local from its own on may be reached.
    let open = of(&[
        (low, Width::Cell, true),
        (held, Width::Cell, false),
        (high, Width::Cell, false),
    ]);
    assert_eq!(alone(&open), HashSet::from([low]));
}

// ---- the else a loop's body ends in, and a switch's last body -------------------------------

#[test]
fn a_jump_out_of_a_body_before_the_last_still_needs_its_break() {
    // `switch (p0) { case 0: switch (p1) { case 0: s2; goto L; } s3; case 1: s1; break; } L: s4; return;`:
    // the first body runs off into the second, so `goto L` there is no `break` of the inner switch.
    let inner = Stmt::Switch {
        value: p(1),
        cases: vec![
            case(&[Some(0)], vec![s(2), goes(L)]),
            case(&[Some(1)], vec![Stmt::Break]),
        ],
    };
    let body = vec![
        Stmt::Switch {
            value: p(0),
            cases: vec![
                case(&[Some(0)], vec![inner, s(3)]),
                case(&[Some(1)], vec![s(1), Stmt::Break]),
            ],
        },
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    assert_eq!(swept(body.clone()), body);
}

// ---- a body that runs into the next, and a loop's counter stepped last ----------------------

/// `rule` over `body`, which must leave the flow as it was; the result, and whether the rule said it changed anything.
fn kept_flow(body: Vec<Stmt>, rule: fn(&mut Vec<Stmt>) -> bool) -> (Vec<Stmt>, bool) {
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut out = body;
    let changed = rule(&mut out);
    let after = cfg::lower_body(out.clone()).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{out:#?}");
    }
    (out, changed)
}

/// `func_000300()`, a value that calls.
fn called() -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at: 0x300,
            name: "func_000300".to_owned(),
        },
        args: Vec::new(),
        returns: None,
    }
}

/// `switch (p0) { case 0: <first> case 1: <next> }`.
fn two_cases(first: Vec<Stmt>, next: Vec<Stmt>) -> Vec<Stmt> {
    vec![Stmt::Switch {
        value: p(0),
        cases: vec![case(&[Some(0)], first), case(&[Some(1)], next)],
    }]
}

#[test]
fn a_body_run_into_is_not_copied_where_it_calls_or_runs_on_nor_behind_labels_or_a_loop() {
    let unchanged = |body: Vec<Stmt>| assert_eq!(kept_flow(body.clone(), fallen), (body, false));
    // The next body calls: in an assignment, in what it hands back, or alone.
    unchanged(two_cases(vec![s(1)], vec![give(T, called()), Stmt::Break]));
    unchanged(two_cases(vec![s(1)], vec![Stmt::Return(Some(called()))]));
    unchanged(two_cases(vec![s(1)], vec![handed(T), Stmt::Break]));
    // The next body runs on itself.
    unchanged(two_cases(vec![s(1)], vec![s(4)]));
    // A body of labels alone stands above the next one, and one that ends in a loop never runs off.
    unchanged(two_cases(vec![Stmt::Label(M)], vec![Stmt::Break]));
    let lp = Stmt::While {
        cond: p(2),
        body: vec![s(3)],
    };
    unchanged(two_cases(vec![s(1), lp], vec![Stmt::Break]));
    // A body that leaves runs into nothing.
    unchanged(two_cases(vec![s(1), returns()], vec![Stmt::Break]));
}

// ---- a run of constants, a loop's test again, and what an if runs on into ---------------------

/// A second `stack_` variable, one cell.
const W: Var = Var::Stack { at: 0x4C, index: 0 };

#[test]
fn a_run_of_constants_after_a_loop_whose_jumps_set_each_first_is_set_before_the_loop() {
    // `while (p1) { s1; if (p2) { t = p3; w = p4; goto L; } } t = -1; w = 0; L: s4; return;`
    let lp = |way: Stmt| Stmt::While {
        cond: p(1),
        body: vec![s(1), only(p(2), vec![give(T, p(3)), give(W, p(4)), way])],
    };
    let head = head_of(&[(T, Width::Cell, false), (W, Width::Cell, false)]);
    let body = vec![
        lp(goes(L)),
        give(T, k(-1)),
        give(W, k(0)),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    let out = moved(body, &head);
    assert_eq!(
        out,
        [
            give(T, k(-1)),
            give(W, k(0)),
            lp(Stmt::Break),
            s(4),
            returns()
        ]
    );
    assert_eq!(gotos(&out), 0);
    // A jump that sets `t` alone: `t = -1` still goes in front, `w = 0` stays where it ran. The
    // loop's test calls, so it is not tested again after the loop: `w = 0` goes under that test.
    let body = vec![
        Stmt::While {
            cond: called(),
            body: vec![only(p(2), vec![give(T, p(3)), goes(L)])],
        },
        give(T, k(-1)),
        give(W, k(0)),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    let out = moved(body, &head);
    let ran_out = only(cond::negate(called()), vec![give(W, k(0)), Stmt::Break]);
    let sought = Stmt::While {
        cond: forever(),
        body: vec![ran_out, only(p(2), vec![give(T, p(3)), Stmt::Break])],
    };
    assert_eq!(out, [give(T, k(-1)), sought, s(4), returns()]);
}

/// `*(int*)p1`, a test that reads memory.
fn loaded() -> Expr {
    Expr::Load {
        ty: ir::Scalar::I32,
        addr: Box::new(p(1)),
        offset: 0,
    }
}

/// `while (<cond>) { <body> } s3; L: s5; return;`.
fn searching(cond: Expr, body: Vec<Stmt>) -> Vec<Stmt> {
    vec![
        Stmt::While { cond, body },
        s(3),
        Stmt::Label(L),
        s(5),
        returns(),
    ]
}

#[test]
fn a_loop_is_not_tested_again_where_its_test_may_read_otherwise_or_a_way_in_passes_it() {
    let head = head_of(&[(T, Width::Cell, false)]);
    let unchanged = |body: Vec<Stmt>| assert_eq!(moved(body.clone(), &head), body);
    let jump = || only(p(2), vec![goes(L)]);
    // The way to the jump sets what the test reads.
    unchanged(searching(p(1), vec![give(Var::Param(1), k(0)), jump()]));
    // A local no proof keeps from the test's variable.
    unchanged(searching(p(1), vec![s(6), jump()]));
    // The test calls: `sought` takes the loop, and nothing is tested again.
    let sought = moved(searching(called(), vec![jump()]), &head);
    assert_eq!(gotos(&sought), 0);
    assert!(
        matches!(&sought[0], Stmt::While { cond, .. } if *cond == forever()),
        "{sought:?}"
    );
    // The test reads memory and a call comes before the jump.
    let call = Stmt::Simple(ir::Stmt::Eval(called()));
    unchanged(searching(loaded(), vec![call, jump()]));
    // A `break` leaves the loop to what follows it too.
    unchanged(searching(p(1), vec![only(p(4), vec![Stmt::Break]), jump()]));
    // A label in the loop lets a way in pass its test by.
    let mut entered = searching(p(1), vec![Stmt::Label(M), jump()]);
    entered.insert(0, only(p(6), vec![goes(M)]));
    unchanged(entered);
}

#[test]
fn what_an_if_runs_on_into_stays_where_it_calls_is_long_or_a_jump_would_stay() {
    let unchanged = |body: Vec<Stmt>| assert_eq!(swept(body.clone()), body);
    let with = |arm: Vec<Stmt>, passed: Vec<Stmt>| {
        let mut body = vec![only(p(0), arm)];
        body.extend(passed);
        body.extend([Stmt::Label(L), s(5), returns()]);
        body
    };
    let arm = || vec![only(p(1), vec![goes(L)]), s(2)];
    // Both arms run off, so it would be written twice: not where it calls, nor past two.
    unchanged(with(arm(), vec![give(W, called())]));
    unchanged(with(arm(), vec![give(W, k(0)), s(6), s(7)]));
    // A jump nested deeper than the rules that follow read.
    let deep = vec![only(p(1), vec![only(p(4), vec![goes(L)])]), s(2)];
    unchanged(with(deep, vec![give(W, k(0))]));
}

#[test]
fn a_loop_whose_test_calls_takes_the_code_it_runs_out_into_under_its_test() {
    // `while (more()) { if (p1) goto L; s1; } s2; s3; L: s4; return;`
    let more = Expr::Call {
        callee: Callee::Intrinsic {
            name: "more".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: Vec::new(),
        returns: Some(1),
    };
    let body = vec![
        Stmt::While {
            cond: more.clone(),
            body: vec![only(p(1), vec![goes(L)]), s(1)],
        },
        s(2),
        s(3),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    let out = swept(body);
    assert_eq!(gotos(&out), 0, "{out:#?}");
    let ran_out = only(cond::negate(more), vec![s(2), s(3), Stmt::Break]);
    let expected = Stmt::While {
        cond: forever(),
        body: vec![ran_out, only(p(1), vec![Stmt::Break]), s(1)],
    };
    assert_eq!(out, [expected, s(4), returns()]);
    // A loop its test advances through an address is left for the `foreach` it may be.
    let advanced = Expr::Call {
        callee: Callee::Intrinsic {
            name: "more".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(3),
            cell: 0,
        }],
        returns: Some(1),
    };
    let body = vec![
        Stmt::While {
            cond: advanced,
            body: vec![only(p(1), vec![goes(L)]), s(1)],
        },
        s(2),
        Stmt::Label(L),
        s(4),
        returns(),
    ];
    assert_eq!(gotos(&swept(body)), 1);
}

#[test]
fn a_loop_that_returns_at_its_top_and_breaks_further_on_is_the_loop_of_the_opposite_test() {
    let head = head_of(&[(T, Width::Cell, false)]);
    // `while (true) { if (p1) return p9; if (p2) break; s2; } s3; return p9;`
    let body = vec![
        Stmt::While {
            cond: forever(),
            body: vec![
                only(p(1), vec![returns()]),
                only(p(2), vec![Stmt::Break]),
                s(2),
            ],
        },
        s(3),
        returns(),
    ];
    let out = moved(body, &head);
    let lp = Stmt::While {
        cond: not(p(1)),
        body: vec![only(p(2), vec![Stmt::Break]), s(2)],
    };
    assert_eq!(out, [lp, only(p(1), vec![returns()]), s(3), returns()]);
    // Where the way to a `break` sets what the test reads, the test is not evaluated again.
    let set = vec![
        Stmt::While {
            cond: forever(),
            body: vec![
                only(p(1), vec![returns()]),
                give(Var::Param(1), k(0)),
                only(p(2), vec![Stmt::Break]),
            ],
        },
        s(3),
        returns(),
    ];
    assert_eq!(moved(set.clone(), &head), set);
    // An intrinsic that only reads what it is given, on the way to the `break`, changes nothing
    // the test reads; a call that may write does.
    let element = |name: &str| Expr::Call {
        callee: Callee::Intrinsic {
            name: name.to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![p(3), p(1)],
        returns: Some(1),
    };
    let searching = |name: &str| {
        vec![
            Stmt::While {
                cond: forever(),
                body: vec![
                    only(p(1), vec![returns()]),
                    only(element(name), vec![Stmt::Break]),
                    s(2),
                ],
            },
            s(3),
            returns(),
        ]
    };
    let out = moved(searching("array_element_address"), &head);
    assert!(
        matches!(&out[0], Stmt::While { cond, .. } if *cond == not(p(1))),
        "{out:#?}"
    );
    let called = searching("func");
    assert_eq!(moved(called.clone(), &head), called);
    // A test of an array's length reads the variable that holds the array, which a call on the
    // way to the `break` cannot reach: `while (true) { if (i >= a.Length) return p9; if (f()) break; }`.
    let (index, array) = (Var::Stack { at: 0x48, index: 0 }, T);
    let both = head_of(&[(index, Width::Cell, false), (array, Width::Cell, false)]);
    let length = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_length".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![Expr::Var(array)],
        returns: Some(1),
    };
    let ran_out = Expr::binary(ir::BinOp::Ge, Expr::Var(index), length);
    let counted = |set: Vec<Stmt>| {
        let mut body = vec![only(ran_out.clone(), vec![returns()])];
        body.extend(set);
        body.push(only(element("func"), vec![Stmt::Break]));
        vec![
            Stmt::While {
                cond: forever(),
                body,
            },
            s(3),
            returns(),
        ]
    };
    let out = moved(counted(Vec::new()), &both);
    assert!(
        matches!(&out[0], Stmt::While { cond, .. } if *cond == cond::negate(ran_out.clone())),
        "{out:#?}"
    );
    // Where the way to the `break` gives the variable another array, its length is not read again.
    let given = counted(vec![give(array, p(4))]);
    assert_eq!(moved(given.clone(), &both), given);
}

#[test]
fn every_loop_of_a_body_is_looked_at_for_a_return_at_its_top() {
    let head = head_of(&[(T, Width::Cell, false)]);
    let lp = |cond: Expr, body: Vec<Stmt>| Stmt::While { cond, body };
    // `if (p5) { while (true) { if (p1) return p9; if (p2) break; } s3; }`: one `if` deep, no `goto`.
    let mut body = vec![
        only(
            p(5),
            vec![
                lp(
                    forever(),
                    vec![only(p(1), vec![returns()]), only(p(2), vec![Stmt::Break])],
                ),
                s(3),
            ],
        ),
        returns(),
    ];
    let mut named = HashMap::new();
    let private = Private::of(&head, &body, &HashSet::new());
    assert!(returned_everywhere(&mut body, &mut named, Some(&private)));
    let inner = vec![
        lp(not(p(1)), vec![only(p(2), vec![Stmt::Break])]),
        only(p(1), vec![returns()]),
        s(3),
    ];
    assert_eq!(body, [only(p(5), inner), returns()]);
}

fn gotos(body: &[Stmt]) -> u32 {
    counted(body).values().sum()
}
