use std::collections::BTreeMap;

use super::super::tests::{p, returns, s, same_flow, when};
use super::*;
use crate::gta6::script::cfg;
use crate::gta6::script::ir::{self, Callee, Expr, Head, Returns};
use crate::gta6::script::names::Names;
use crate::gta6::script::options::{Options, Pass};
use crate::gta6::script::reparse::{self, ReparseError};
use crate::gta6::script::{print, Context, Project};

const L: Label = Label::Block(7);
const M: Label = Label::Block(8);

fn goes(label: Label) -> Stmt {
    Stmt::Goto(label)
}

fn only(cond: Expr, then: Vec<Stmt>) -> Stmt {
    when(cond, then, Vec::new())
}

/// `DEMO.WORK(n);`: code that calls.
fn work(n: i32) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "WORK".to_owned(),
            hash: 0xA1,
            rva: 0,
        },
        args: vec![Expr::Const(ir::Const::i32(n))],
        returns: Some(1),
    }))
}

/// [`outlined`] over `body`: the flow is the same, and the constructs it made give `body` back.
fn outlined_as(body: Vec<Stmt>) -> Vec<Stmt> {
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut out = body.clone();
    outlined(&mut out);
    let after = cfg::lower_body(tree::desugar(out.clone())).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{out:#?}");
    }
    assert_eq!(tree::desugar(out.clone()), body, "the way back");
    out
}

fn hidden(label: Label) -> Stmt {
    Stmt::Sugar(Box::new(Sugar::Hidden(vec![Stmt::Label(label)])))
}

fn made(test: Option<Expr>, helper: Vec<Stmt>, rest: Vec<Stmt>, number: u32) -> Stmt {
    Stmt::Sugar(Box::new(Sugar::Inlined {
        test,
        helper,
        rest,
        end: L,
        number,
        stop: None,
        returns: Vec::new(),
    }))
}

#[test]
fn a_jump_out_of_nested_ifs_to_the_end_of_a_run_is_the_return_of_a_local_function() {
    // `if (p0) { s1; if (p1) { work(2); goto L; } work(3); } L: work(4);`
    let copy = only(
        p(0),
        vec![s(1), only(p(1), vec![work(2), goes(L)]), work(3)],
    );
    let out = outlined_as(vec![copy.clone(), Stmt::Label(L), work(4)]);
    assert_eq!(
        out,
        [made(None, vec![copy], Vec::new(), 1), hidden(L), work(4)]
    );
}

#[test]
fn statements_between_the_copy_and_its_label_run_where_the_call_runs_off_its_end() {
    // What stands between leaves the function, so the call says whether it left early.
    let copy = only(p(0), vec![s(1), only(p(1), vec![goes(L)])]);
    let out = outlined_as(vec![
        copy.clone(),
        work(5),
        returns(),
        Stmt::Label(L),
        work(4),
    ]);
    assert_eq!(
        out,
        [
            made(None, vec![copy], vec![work(5), returns()], 1),
            hidden(L),
            work(4)
        ]
    );
}

#[test]
fn a_copy_that_begins_after_the_test_of_the_if_in_front_of_the_label_is_called_under_that_test() {
    // `if (p0) { s1; if (p1) goto L; work(3); return p9; } L: work(4);`: the `return` is the caller's.
    let body = vec![
        only(
            p(0),
            vec![s(1), only(p(1), vec![goes(L)]), work(3), returns()],
        ),
        Stmt::Label(L),
        work(4),
    ];
    let out = outlined_as(body);
    assert_eq!(
        out,
        [
            made(
                Some(p(0)),
                vec![s(1), only(p(1), vec![goes(L)])],
                vec![work(3), returns()],
                1
            ),
            hidden(L),
            work(4),
        ]
    );
}

#[test]
fn a_copy_that_leaves_in_another_way_stays_as_it_is() {
    // A `break` of the loop around, a `return` of the function, a jump elsewhere: each would mean
    // another thing in a local function.
    let ways = [
        only(p(2), vec![Stmt::Break]),
        only(p(2), vec![returns()]),
        only(p(2), vec![goes(M)]),
    ];
    for way in ways {
        let body = vec![Stmt::While {
            cond: p(8),
            body: vec![
                only(p(0), vec![way.clone(), only(p(1), vec![goes(L)]), work(3)]),
                work(5),
                Stmt::Label(L),
                work(4),
            ],
        }];
        // `M` stands before the loop: a jump back, which nothing writes as a call.
        let mut with_m = vec![Stmt::Label(M)];
        with_m.extend(body);
        assert_eq!(outlined_as(with_m.clone()), with_m, "{way:?}");
    }
    // A label inside that a jump from outside enters.
    let entered = vec![
        only(
            p(0),
            vec![work(9), Stmt::Label(M), only(p(1), vec![goes(L)]), work(3)],
        ),
        work(5),
        only(p(3), vec![goes(M)]),
        returns(),
        Stmt::Label(L),
        work(4),
    ];
    assert_eq!(outlined_as(entered.clone()), entered);
    // A jump to the label from after it stays a jump, and the label stays written for it.
    let copy = only(p(0), vec![only(p(1), vec![goes(L)]), work(3)]);
    let back = vec![
        copy.clone(),
        Stmt::Label(L),
        work(4),
        only(p(2), vec![goes(L)]),
    ];
    assert_eq!(
        outlined_as(back),
        [
            made(None, vec![copy], Vec::new(), 1),
            Stmt::Label(L),
            work(4),
            only(p(2), vec![goes(L)]),
        ]
    );
}

#[test]
fn a_copy_in_each_arm_of_the_if_in_front_of_the_label_is_called_in_its_arm() {
    // `if (p0) { if (p1) goto L; return p9; } else { if (p2) goto L; work(5); return p9; } L: work(4);`
    let then = vec![only(p(1), vec![goes(L)]), returns()];
    let els = vec![only(p(2), vec![goes(L)]), work(5), returns()];
    let out = outlined_as(vec![when(p(0), then, els), Stmt::Label(L), work(4)]);
    assert_eq!(
        out,
        [
            when(
                p(0),
                vec![made(
                    None,
                    vec![only(p(1), vec![goes(L)])],
                    vec![returns()],
                    1
                )],
                vec![made(
                    None,
                    vec![only(p(2), vec![goes(L)])],
                    vec![work(5), returns()],
                    2
                )],
            ),
            hidden(L),
            work(4),
        ]
    );
}

#[test]
fn what_follows_a_call_that_jumps_again_is_a_call_in_its_turn() {
    // `if (p0) goto L; work(1); return p9;` stand between two copies: the second is in the first's rest.
    let first = only(p(0), vec![work(1), goes(L)]);
    let second = only(
        p(2),
        vec![Stmt::While {
            cond: p(3),
            body: vec![only(p(4), vec![goes(L)]), Stmt::Break],
        }],
    );
    let body = vec![
        first.clone(),
        returns_if(5),
        second.clone(),
        work(6),
        returns(),
        Stmt::Label(L),
        work(4),
    ];
    let out = outlined_as(body);
    assert_eq!(
        out,
        [
            made(
                None,
                vec![first],
                vec![
                    returns_if(5),
                    made(None, vec![second], vec![work(6), returns()], 2)
                ],
                1
            ),
            hidden(L),
            work(4),
        ]
    );
}

fn returns_if(n: u32) -> Stmt {
    only(p(n), vec![returns()])
}

#[test]
fn a_break_or_continue_of_a_loop_inside_the_copy_is_its_own() {
    let copy = only(
        p(0),
        vec![Stmt::While {
            cond: p(1),
            body: vec![
                only(p(2), vec![Stmt::Continue]),
                only(p(3), vec![goes(L)]),
                only(p(4), vec![Stmt::Break]),
            ],
        }],
    );
    let out = outlined_as(vec![
        copy.clone(),
        work(5),
        returns(),
        Stmt::Label(L),
        work(4),
    ]);
    assert_eq!(
        out,
        [
            made(None, vec![copy], vec![work(5), returns()], 1),
            hidden(L),
            work(4)
        ]
    );
}

#[test]
fn inlined_calls_are_numbered_in_the_order_the_text_writes_them() {
    let inner = only(p(5), vec![only(p(6), vec![goes(M)]), work(7)]);
    let body = vec![
        only(
            p(0),
            vec![inner.clone(), Stmt::Label(M), only(p(1), vec![goes(L)])],
        ),
        Stmt::Label(L),
        only(p(2), vec![only(p(3), vec![goes(Label::Block(9))]), work(8)]),
        Stmt::Label(Label::Block(9)),
    ];
    let out = outlined_as(body);
    let mut numbers = Vec::new();
    tree::each_sugar(&out, &mut |sugar| {
        if let Sugar::Inlined { number, end, .. } = sugar {
            numbers.push((*number, *end));
        }
    });
    assert_eq!(numbers, [(1, L), (2, M), (3, Label::Block(9))]);
}

fn function(body: Vec<Stmt>) -> tree::Function {
    let head = Head {
        value_types: Default::default(),
        program: 0x1122_3344,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Cell,
        params: 10,
        locals: 4,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    tree::Function { head, body }
}

/// What the source level writes of `f` with `options`, and whether that reads back as it.
fn round_trip(f: &tree::Function, options: Options) -> (String, Result<(), ReparseError>) {
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    let mut text = String::new();
    print::function_in(&mut text, f, &cx);
    let read = reparse::agrees_source(f, &text, options, false);
    (text, read)
}

#[test]
fn an_inlined_call_is_written_as_its_local_function_and_its_call_and_reads_back() {
    let copy = only(p(0), vec![s(1), only(p(1), vec![work(2), goes(L)])]);
    let tested = vec![
        only(p(4), vec![copy.clone(), work(5), returns()]),
        Stmt::Label(L),
        work(4),
    ];
    let cases = [
        (
            vec![copy.clone(), Stmt::Label(L), work(4)],
            ["void inlined_1()", "return;", "inlined_1();"],
        ),
        (
            vec![copy.clone(), work(5), returns(), Stmt::Label(L), work(4)],
            ["bool inlined_1()", "return true;", "if (!inlined_1())"],
        ),
        (
            tested,
            [
                "bool inlined_1()",
                "return false;",
                "if (p4 && !inlined_1())",
            ],
        ),
    ];
    for (body, lines) in cases {
        let mut f = function(body);
        outlined(&mut f.body);
        let (text, read) = round_trip(&f, Options::default());
        assert_eq!(read, Ok(()), "{text}");
        for line in lines {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert!(!text.contains("goto"), "{text}");
        assert!(!text.contains("block_7"), "{text}");
        // A way out written as another value reads back as another function.
        let changed = text.replacen("return true;", "return false;", 1);
        if changed != text {
            let read = reparse::agrees_source(&f, &changed, Options::default(), false);
            assert!(
                matches!(read, Err(ReparseError::Differs { .. })),
                "{changed}"
            );
        }
        // With the pass off the statements are written as they stand, with their jump.
        let off = Options::default().without(Pass::Inlined);
        let (text, read) = round_trip(&f, off);
        assert_eq!(read, Ok(()), "{text}");
        assert!(
            text.contains("goto block_7;") && !text.contains("inlined_1"),
            "{text}"
        );
    }
}

#[test]
fn a_jump_the_local_function_writes_as_its_return_is_no_jump_the_source_level_counts() {
    let copy = only(p(0), vec![only(p(1), vec![goes(L)]), work(3)]);
    let mut body = vec![copy, Stmt::Label(L), work(4)];
    outlined(&mut body);
    assert_eq!(tree::counts(&body).gotos, 1);
    assert_eq!(tree::shown(&body).gotos, 0);
}

#[test]
fn a_switch_over_tests_each_way_out_of_which_goes_on_after_it_is_left_by_break() {
    use crate::gta6::script::ir::{BinOp, Kind, Scalar};
    let is = |value: i32| Expr::Binary {
        op: BinOp::Eq,
        at: Kind::I32,
        l: Box::new(Expr::cast(Scalar::I32, p(0))),
        r: Box::new(Expr::Const(ir::Const::i32(value))),
    };
    let switch = |first: Vec<Stmt>| {
        Stmt::Sugar(Box::new(Sugar::SwitchOn {
            arms: vec![
                tree::Arm {
                    test: is(1),
                    body: first,
                },
                tree::Arm {
                    test: is(2),
                    body: vec![work(2)],
                },
            ],
            default: vec![work(3), goes(L)],
        }))
    };
    let whole = switch(vec![only(p(1), vec![work(1), goes(L)]), work(5)]);
    let mut f = function(vec![whole, Stmt::Label(L), work(4)]);
    outlined(&mut f.body);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert!(
        text.contains("switch (") && text.contains("break;"),
        "{text}"
    );
    assert!(
        !text.contains("goto") && !text.contains("inlined_"),
        "{text}"
    );
    // A way out from inside a loop of an arm would leave the loop as a `break`: a local function.
    let looped = switch(vec![Stmt::While {
        cond: p(1),
        body: vec![only(p(2), vec![goes(L)])],
    }]);
    let mut f = function(vec![looped, Stmt::Label(L), work(4)]);
    outlined(&mut f.body);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert!(
        text.contains("void inlined_1()") && !text.contains("goto"),
        "{text}"
    );
}

#[test]
fn a_copy_that_jumps_into_the_start_of_an_arm_of_the_next_if_is_called_in_its_test() {
    let copy = only(p(0), vec![s(1), only(p(1), vec![work(2), goes(L)])]);
    let cases = [
        (
            when(p(3), vec![Stmt::Label(L), work(4)], vec![work(5)]),
            "if (inlined_1() || p3)",
        ),
        (
            when(p(3), vec![work(5)], vec![Stmt::Label(L), work(4)]),
            "if (!inlined_1() && p3)",
        ),
    ];
    for (next, line) in cases {
        let body = vec![copy.clone(), next.clone()];
        let out = outlined_as(body.clone());
        assert!(matches!(out.as_slice(), [Stmt::Sugar(_)]), "{out:#?}");
        let mut f = function(body);
        outlined(&mut f.body);
        let (text, read) = round_trip(&f, Options::default());
        assert_eq!(read, Ok(()), "{text}");
        assert!(
            text.contains(line) && !text.contains("goto") && !text.contains("block_7"),
            "{text}"
        );
        // The test turned round reads as another function.
        let other = text.replace(line, &line.replace("p3", "!p3"));
        assert!(
            reparse::agrees_source(&f, &other, Options::default(), false).is_err(),
            "{other}"
        );
    }
    // An arm that writes nothing past the label is no test of the call.
    let empty = vec![
        copy.clone(),
        when(p(3), vec![Stmt::Label(L)], vec![work(5)]),
    ];
    let out = outlined_as(empty.clone());
    assert!(!matches!(out.as_slice(), [Stmt::Sugar(_)]), "{out:#?}");
}

#[test]
fn a_continue_of_the_loop_whose_body_the_label_ends_is_a_way_out_of_the_copy_too() {
    // `while (p8) { if (p0) { if (p1) goto L; } else if (p2) { continue; } if (p3) return p9; L: ; }`
    let copy = when(
        p(0),
        vec![only(p(1), vec![goes(L)])],
        vec![only(p(2), vec![Stmt::Continue])],
    );
    let looped = |copy: Stmt| Stmt::While {
        cond: p(8),
        body: vec![copy, only(p(3), vec![returns()]), Stmt::Label(L)],
    };
    let body = vec![looped(copy.clone())];
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut out = body;
    outlined(&mut out);
    let after = cfg::lower_body(tree::desugar(out.clone())).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{out:#?}");
    }
    // The `continue` is the jump to the label that ends the body: the same place.
    let jumped = when(
        p(0),
        vec![only(p(1), vec![goes(L)])],
        vec![only(p(2), vec![goes(L)])],
    );
    let Stmt::While { body, .. } = &out[0] else {
        panic!("a loop: {out:#?}");
    };
    assert_eq!(
        body.as_slice(),
        [
            made(None, vec![jumped], vec![only(p(3), vec![returns()])], 1),
            hidden(L),
        ]
    );
    // Where the label does not end the body, a `continue` goes elsewhere and the copy stays.
    let elsewhere = vec![Stmt::While {
        cond: p(8),
        body: vec![copy, only(p(3), vec![returns()]), Stmt::Label(L), work(4)],
    }];
    assert_eq!(outlined_as(elsewhere.clone()), elsewhere);
}

#[test]
fn a_label_is_written_for_once_though_a_later_call_takes_its_call_in() {
    // The second call holds the first and its label: its jumps are not taken again in there.
    let first = only(p(1), vec![work(1), goes(L)]);
    let body = vec![
        only(p(0), vec![goes(M)]),
        first.clone(),
        Stmt::Label(L),
        work(2),
        Stmt::Label(M),
        work(3),
    ];
    let out = outlined_as(body);
    let mut ends = Vec::new();
    tree::each_sugar(&out, &mut |sugar| {
        if let Sugar::Inlined { end, .. } = sugar {
            ends.push(*end);
        }
    });
    assert_eq!(ends, [M, L], "{out:#?}");
    assert_eq!(tree::counts(&out).gotos, 2);
    assert_eq!(tree::shown(&out).gotos, 0);
}

#[test]
fn copies_that_jump_further_into_the_if_after_them_are_with_what_runs_before_there_its_test() {
    // `if (A() || B() || C()) body`: two searches jump to the body, and the third runs on into it
    // after its own search, or out of the `if` where it finds nothing.
    let search = |found: Label| Stmt::While {
        cond: p(1),
        body: vec![only(p(2), vec![goes(found)]), Stmt::Break],
    };
    let first = only(p(0), vec![search(L)]);
    let second = only(p(3), vec![goes(L)]);
    let third = only(
        p(4),
        vec![
            work(5),
            Stmt::While {
                cond: p(6),
                body: vec![only(p(7), vec![goes(M)]), Stmt::Break],
            },
            Stmt::Label(L),
            work(8),
        ],
    );
    let body = vec![first, second, third, Stmt::Label(M), work(9)];
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut f = function(body);
    assert_eq!(outlined(&mut f.body), 1);
    let after = cfg::lower_body(tree::desugar(f.body.clone())).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{:#?}", f.body);
    }
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    for line in [
        "bool inlined_1()",
        "if (!p4)",
        "return false;",
        "return true;",
        "if (inlined_1())",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    assert!(!text.contains("goto") && !text.contains("block_"), "{text}");
    assert_eq!(tree::shown(&f.body).gotos, 0);
    // A jump to the label from after it keeps the label written: no call.
    let mut back = vec![
        only(p(3), vec![goes(L)]),
        only(p(4), vec![work(5), Stmt::Label(L), work(8)]),
        Stmt::Label(M),
        only(p(9), vec![goes(L)]),
    ];
    let was = back.clone();
    assert_eq!(outlined(&mut back), 0);
    assert_eq!(back, was);
}

#[test]
fn code_that_returns_which_jumps_from_before_it_reach_is_a_local_function_they_return_the_call_of()
{
    // The jumps stand where the copies before them leave in another way too: no call takes them in.
    let body = vec![
        only(p(0), vec![only(p(1), vec![work(1), goes(L)]), returns()]),
        only(p(2), vec![goes(L)]),
        work(3),
        returns(),
        Stmt::Label(L),
        work(4),
        returns(),
    ];
    let mut f = function(body.clone());
    assert_eq!(outlined(&mut f.body), 1);
    assert_eq!(tree::desugar(f.body.clone()), body, "the way back");
    let Some(Stmt::Sugar(sugar)) = f.body.last() else {
        panic!("a construct: {:#?}", f.body);
    };
    assert!(
        matches!(&**sugar, Sugar::Tail { fallen: false, .. }),
        "{sugar:?}"
    );
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert_eq!(text.matches("return inlined_1();").count(), 2, "{text}");
    assert!(
        text.contains("Cell inlined_1()") && !text.contains("goto"),
        "{text}"
    );
    assert_eq!(tree::shown(&f.body).gotos, 0);
    // In a function that returns nothing, the call is made and the function left.
    let void = vec![
        only(p(0), vec![only(p(1), vec![goes(L)]), Stmt::Return(None)]),
        work(3),
        Stmt::Return(None),
        Stmt::Label(L),
        work(4),
        Stmt::Return(None),
    ];
    let mut f = function(void);
    f.head.returns = Returns::Void;
    assert_eq!(outlined(&mut f.body), 1);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert_eq!(text.matches("inlined_1(); return;").count(), 1, "{text}");
    assert!(text.contains("void inlined_1()"), "{text}");
    // Code that runs on past its list, or a jump from after it, is no local function.
    let tails = |body: &[Stmt]| {
        let mut found = 0;
        tree::each_sugar(body, &mut |sugar| {
            found += usize::from(matches!(sugar, Sugar::Tail { .. }))
        });
        found
    };
    let jumped = only(p(0), vec![only(p(1), vec![goes(L)]), returns()]);
    let open = vec![jumped.clone(), returns(), Stmt::Label(L), work(4)];
    let mut f = function(open);
    outlined(&mut f.body);
    assert_eq!(tails(&f.body), 0, "{:#?}", f.body);
    let back = vec![
        jumped,
        returns(),
        Stmt::Label(L),
        work(4),
        only(p(3), vec![goes(L)]),
        returns(),
    ];
    let mut f = function(back);
    outlined(&mut f.body);
    assert_eq!(tails(&f.body), 0, "{:#?}", f.body);
}

#[test]
fn a_jump_to_the_start_of_another_case_of_its_switch_is_goto_case() {
    use crate::gta6::script::tree::Case;
    let switch = |cases: Vec<Case>| Stmt::Switch {
        value: Expr::cast(crate::gta6::script::ir::Scalar::I32, p(0)),
        cases,
    };
    let case = |labels: &[Option<i64>], body: Vec<Stmt>| Case {
        labels: labels.to_vec(),
        body,
    };
    let cases = |first: Vec<Stmt>| {
        vec![
            case(&[Some(1)], first),
            case(&[Some(2)], vec![Stmt::Label(L), work(2), Stmt::Break]),
            case(&[None], vec![work(3), Stmt::Break]),
        ]
    };
    let inside = vec![
        switch(cases(vec![only(p(1), vec![goes(L)]), work(1), Stmt::Break])),
        returns(),
    ];
    let f = function(inside);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert!(
        text.contains("goto case 2;") && !text.contains("block_7"),
        "{text}"
    );
    // A jump from outside the switch keeps its label, and so the jumps inside.
    let outside = vec![
        only(p(4), vec![goes(L)]),
        switch(cases(vec![only(p(1), vec![goes(L)]), work(1), Stmt::Break])),
        returns(),
    ];
    let f = function(outside);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert!(
        text.contains("goto block_7;") && !text.contains("goto case 2;"),
        "{text}"
    );
}

#[test]
fn the_calls_that_are_an_ifs_test_are_made_before_one_for_a_label_further_out() {
    // The chain of `copies_that_jump_further_into_..` inside an `if` that the label after it ends:
    // a call made first for that label would hold the third copy and the label it runs on to apart.
    let search = |found: Label| Stmt::While {
        cond: p(1),
        body: vec![only(p(2), vec![goes(found)]), Stmt::Break],
    };
    let third = only(
        p(4),
        vec![
            work(5),
            Stmt::While {
                cond: p(6),
                body: vec![only(p(7), vec![goes(M)]), Stmt::Break],
            },
            Stmt::Label(L),
            work(8),
        ],
    );
    let chain = only(
        p(9),
        vec![
            only(p(0), vec![search(L)]),
            only(p(3), vec![goes(L)]),
            third,
        ],
    );
    let body = vec![chain, Stmt::Label(M), work(9)];
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut f = function(body);
    outlined(&mut f.body);
    let after = cfg::lower_body(tree::desugar(f.body.clone())).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{:#?}", f.body);
    }
    let mut stops = 0;
    tree::each_sugar(&f.body, &mut |sugar| {
        stops += usize::from(matches!(sugar, Sugar::Inlined { stop: Some(_), .. }));
    });
    assert_eq!(stops, 1, "{:#?}", f.body);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert!(
        text.contains("if (inlined_1())") && !text.contains("goto"),
        "{text}"
    );
}

#[test]
fn a_jump_to_the_label_from_outside_the_copy_stays_a_jump() {
    // A jump left in what runs where the call runs off its end, one from the other arm of the
    // `if` the copy jumps into, and one from after the label: none is a `return` of the caller.
    let bodies = [
        vec![
            only(p(0), vec![goes(L)]),
            only(p(1), vec![returns_if(2), goes(L)]),
            work(3),
            Stmt::Label(L),
            work(4),
            returns(),
        ],
        vec![
            only(p(0), vec![work(1), goes(L)]),
            when(p(3), vec![Stmt::Label(L), work(4)], vec![work(5), goes(L)]),
            returns(),
        ],
        vec![
            only(p(0), vec![goes(L)]),
            work(2),
            Stmt::Label(L),
            work(4),
            only(p(1), vec![goes(L)]),
            returns(),
        ],
    ];
    for body in bodies {
        let mut f = function(body);
        assert!(outlined(&mut f.body) > 0, "{:#?}", f.body);
        let (text, read) = round_trip(&f, Options::default());
        assert_eq!(read, Ok(()), "{text}");
        assert!(text.contains("goto block_7;"), "{text}");
        assert!(text.contains("block_7: ;"), "{text}");
    }
}

/// `return n;`, a value that names no variable.
fn returns_const(n: i32) -> Stmt {
    Stmt::Return(Some(Expr::Const(ir::Const::i32(n))))
}

#[test]
fn a_copy_that_also_returns_alike_from_its_function_is_a_call_its_caller_returns_after() {
    // `if (p0) { if (p2) return 0; if (p1) goto L; work(3); } L: work(4);`: code at the label that
    // returns is a local function the jumps return the call of instead.
    let copy = only(
        p(0),
        vec![
            only(p(2), vec![returns_const(0)]),
            only(p(1), vec![goes(L)]),
            work(3),
        ],
    );
    let body = vec![copy, Stmt::Label(L), work(4)];
    let out = outlined_as(body.clone());
    // The copy is all of the arm: it is called under the test, `if (p0 && inlined_1()) return 0;`.
    let call = Stmt::Sugar(Box::new(Sugar::Inlined {
        test: Some(p(0)),
        helper: vec![
            only(p(2), vec![returns_const(0)]),
            only(p(1), vec![goes(L)]),
            work(3),
        ],
        rest: Vec::new(),
        end: L,
        number: 1,
        stop: None,
        returns: vec![returns_const(0)],
    }));
    assert_eq!(out, [call, hidden(L), work(4)]);
    let mut f = function(body);
    outlined(&mut f.body);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    for line in [
        "bool inlined_1()",
        "return true;",
        "return false;",
        "if (p0 && inlined_1())",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    assert!(!text.contains("goto"), "{text}");
    // The `return` after the call is the caller's: written as a way out of the copy, it reads back as another function.
    let changed = text.replacen("return true;", "return false;", 1);
    let read = reparse::agrees_source(&f, &changed, Options::default(), false);
    assert!(
        matches!(read, Err(ReparseError::Differs { .. })),
        "{changed}"
    );
    // Where the arms of the `if` the run ends in take every jump, they are the calls, though the
    // run returns alike: `if (p0 && !inlined_1()) { work(3); return 0; }`.
    let arm = vec![
        only(
            p(0),
            vec![s(1), only(p(1), vec![goes(L)]), work(3), returns_const(0)],
        ),
        Stmt::Label(L),
        work(4),
    ];
    let out = outlined_as(arm);
    assert!(
        matches!(out.first(), Some(Stmt::Sugar(sugar)) if matches!(&**sugar, Sugar::Inlined { test: Some(_), returns, .. } if returns.is_empty())),
        "{out:#?}"
    );
    // A switch in the run is no copy that returns.
    let switched = vec![
        Stmt::Switch {
            value: p(0),
            cases: vec![
                tree::Case {
                    labels: vec![Some(1)],
                    body: vec![returns_const(0)],
                },
                tree::Case {
                    labels: vec![None],
                    body: vec![goes(L)],
                },
            ],
        },
        Stmt::Label(L),
        work(4),
    ];
    assert_eq!(outlined_as(switched.clone()), switched);
    // Returns of two values, and a jump from outside the copy into it, stay as they are.
    let two = vec![
        only(
            p(0),
            vec![
                only(p(2), vec![returns_const(0)]),
                only(p(3), vec![returns_const(1)]),
                only(p(1), vec![goes(L)]),
                work(3),
            ],
        ),
        Stmt::Label(L),
        work(4),
    ];
    assert_eq!(outlined_as(two.clone()), two);
}

/// `local_N = n;`, an assignment with no call.
fn given(n: i32) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign {
        target: ir::Var::Local(1),
        value: Expr::Const(ir::Const::i32(n)),
    })
}

/// [`outlined`] over `body` where it may copy: the flow is the same.
fn outlined_flow(body: Vec<Stmt>) -> Vec<Stmt> {
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut out = body;
    outlined(&mut out);
    let after = cfg::lower_body(tree::desugar(out.clone())).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{out:#?}");
    }
    out
}

#[test]
fn jumps_to_one_assignment_at_the_end_of_an_if_are_that_assignment_and_the_return_of_a_call() {
    // `if (p0) { if (p1) goto L; work(3); x = 1; } else { L: x = 0; } work(9);`: the value of a
    // `bool` helper the compiler copied in, `x = Check();`.
    let chain = |label: Stmt| {
        when(
            p(0),
            vec![only(p(1), vec![goes(L)]), work(3), given(1)],
            vec![label, given(0)],
        )
    };
    let body = vec![chain(Stmt::Label(L)), work(9)];
    let out = outlined_flow(body.clone());
    let [Stmt::Sugar(sugar), Stmt::Sugar(hid), rest] = out.as_slice() else {
        panic!("a call, its hidden label, the rest: {out:#?}");
    };
    let Sugar::Inlined {
        helper,
        rest: after,
        returns: back,
        test: None,
        ..
    } = &**sugar
    else {
        panic!("{out:#?}");
    };
    assert!(after.is_empty() && back.is_empty(), "{out:#?}");
    assert!(matches!(&**hid, Sugar::Hidden(_)), "{out:#?}");
    assert_eq!(*rest, work(9));
    let [Stmt::If { then, els, .. }] = helper.as_slice() else {
        panic!("{helper:#?}");
    };
    assert_eq!(els.as_slice(), [given(0)]);
    assert!(
        matches!(then.first(), Some(Stmt::If { then: jump, .. }) if jump.first() == Some(&given(0))),
        "{then:#?}"
    );
    let mut f = function(body);
    outlined(&mut f.body);
    let (text, read) = round_trip(&f, Options::default());
    assert_eq!(read, Ok(()), "{text}");
    assert!(
        text.contains("void inlined_1()") && text.contains("inlined_1();"),
        "{text}"
    );
    assert!(!text.contains("goto"), "{text}");
    // The same where the assignment ends the `default` of a switch.
    let switched = vec![
        Stmt::Switch {
            value: p(0),
            cases: vec![
                tree::Case {
                    labels: vec![Some(1)],
                    body: vec![only(p(1), vec![goes(L)]), given(1), Stmt::Break],
                },
                tree::Case {
                    labels: vec![None],
                    body: vec![Stmt::Label(L), given(0), Stmt::Break],
                },
            ],
        },
        work(9),
    ];
    let out = outlined_flow(switched);
    assert!(
        matches!(out.first(), Some(Stmt::Sugar(sugar)) if matches!(**sugar, Sugar::Inlined { .. })),
        "{out:#?}"
    );
    // An assignment that calls, a jump from outside the `if`, a `return` in it: nothing changes.
    let calls = Stmt::Simple(ir::Stmt::Assign {
        target: ir::Var::Local(1),
        value: match work(0) {
            Stmt::Simple(ir::Stmt::Eval(call)) => call,
            _ => unreachable!(),
        },
    });
    let called = vec![
        when(
            p(0),
            vec![only(p(1), vec![goes(L)]), work(3), given(1)],
            vec![Stmt::Label(L), calls],
        ),
        work(9),
    ];
    assert_eq!(outlined_flow(called.clone()), called);
    let outside = vec![chain(Stmt::Label(L)), work(9), only(p(5), vec![goes(L)])];
    assert_eq!(outlined_flow(outside.clone()), outside);
    // A `return` of the caller in front of the jump: no call takes the jump, so nothing is copied.
    let returning = vec![
        when(
            p(0),
            vec![
                only(p(2), vec![returns()]),
                only(p(1), vec![goes(L)]),
                given(1),
            ],
            vec![Stmt::Label(L), given(0)],
        ),
        work(9),
    ];
    assert_eq!(outlined_flow(returning.clone()), returning);
}
