use super::super::tests::{case, p, returns, s, same_flow, when};
use super::super::tidy;
use super::*;
use crate::gta6::script::cfg;
use crate::gta6::script::ir::Callee;

const L: Label = Label::Block(7);

fn goes(label: Label) -> Stmt {
    Stmt::Goto(label)
}

fn only(cond: Expr, then: Vec<Stmt>) -> Stmt {
    when(cond, then, Vec::new())
}

/// The `goto`s that name each label of `body`.
fn counted(body: &[Stmt]) -> HashMap<Label, u32> {
    let mut named = HashMap::new();
    for stmt in body {
        let mut gotos = Vec::new();
        jumps(stmt, &mut gotos);
        for label in gotos {
            *named.entry(label).or_insert(0) += 1;
        }
    }
    named
}

/// [`landed`] over `body`, then the tidy-up: the flow must be the same, and the count of each label's `goto`s what is left of them.
fn copied(body: Vec<Stmt>, void: bool) -> Vec<Stmt> {
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut named = counted(&body);
    let mut out = body;
    if landed(&mut out, &mut named, void) {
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

fn switch_on(n: u32, cases: Vec<crate::gta6::script::tree::Case>) -> Stmt {
    Stmt::Switch { value: p(n), cases }
}

/// `if (p0) { s0; goto L; }` then a switch whose second body, past its `return`, holds `L: s3; break;`, then `return`.
fn behind_a_return(tail: Vec<Stmt>) -> Vec<Stmt> {
    let mut second = vec![s(2), returns(), Stmt::Label(L)];
    second.extend(tail);
    vec![
        only(p(0), vec![s(0), goes(L)]),
        switch_on(
            1,
            vec![
                case(&[Some(1)], vec![s(1), Stmt::Break]),
                case(&[Some(2)], second),
            ],
        ),
        s(4),
        returns(),
    ]
}

#[test]
fn a_jump_to_a_few_statements_that_leave_is_a_copy_of_them_that_leaves_alike() {
    // The `break` leaves a switch the `goto` stands outside of: the copy goes on past it.
    let out = copied(behind_a_return(vec![s(3), Stmt::Break]), false);
    assert_eq!(
        out,
        [
            only(p(0), vec![s(0), s(3), s(4), returns()]),
            switch_on(
                1,
                vec![
                    case(&[Some(1)], vec![s(1), Stmt::Break]),
                    case(&[Some(2)], vec![s(2), returns()]),
                ],
            ),
            s(4),
            returns(),
        ]
    );
}

#[test]
fn a_jump_to_code_that_calls_or_runs_long_stays() {
    let call = Stmt::Simple(crate::gta6::script::ir::Stmt::Eval(Expr::Call {
        callee: Callee::Intrinsic {
            name: "use".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: Vec::new(),
        returns: Some(0),
    }));
    let calling = behind_a_return(vec![call, Stmt::Break]);
    assert_eq!(copied(calling.clone(), false), calling);
    let long = behind_a_return(vec![s(3), s(5), s(6), s(8), Stmt::Break]);
    assert_eq!(copied(long.clone(), false), long);
}

#[test]
fn a_jump_out_of_a_loop_to_the_end_of_another_loop_s_body_stays() {
    // `while (p0) { while (p1) { if (p2) goto L; s1; } s2; L: }`: the end of the outer body is
    // its `continue`, which the inner loop's would not be.
    let inner = Stmt::While {
        cond: p(1),
        body: vec![only(p(2), vec![goes(L)]), s(1)],
    };
    let outer = vec![Stmt::While {
        cond: p(0),
        body: vec![inner, s(2), Stmt::Label(L)],
    }];
    assert_eq!(copied(outer.clone(), true), outer);
    // From the outer loop's own body it is that `continue`.
    let own = vec![Stmt::While {
        cond: p(0),
        body: vec![only(p(2), vec![goes(L)]), s(2), Stmt::Label(L), s(3)],
    }];
    let out = copied(own, true);
    let body = vec![only(p(2), vec![s(3), Stmt::Continue]), s(2), s(3)];
    assert_eq!(out, [Stmt::While { cond: p(0), body }]);
}

#[test]
fn code_after_a_construct_entered_by_a_label_inside_it_stays() {
    const M: Label = Label::Block(8);
    // `if (p5) goto M; goto L; if (p0) { M: use(); } s2; L: return;`: the jump to L is the
    // return, and `s2` is still reached through M, whose code calls.
    let used = Stmt::Simple(crate::gta6::script::ir::Stmt::Eval(Expr::Call {
        callee: Callee::Intrinsic {
            name: "use".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: Vec::new(),
        returns: Some(0),
    }));
    let body = vec![
        only(p(5), vec![goes(M)]),
        goes(L),
        when(p(0), vec![Stmt::Label(M), used.clone()], Vec::new()),
        s(2),
        Stmt::Label(L),
        returns(),
    ];
    let out = copied(body, false);
    assert_eq!(
        out,
        [
            only(p(5), vec![goes(M)]),
            returns(),
            when(p(0), vec![Stmt::Label(M), used], Vec::new()),
            s(2),
            returns(),
        ]
    );
}

#[test]
fn a_jump_to_code_that_runs_on_to_where_the_jump_runs_on_is_that_code_alone() {
    // `if (p0) { s0; if (p1) goto L; } else { L: s3; } if (p5) s5; return;`: both run on to the
    // `if` after, so the jump is `s3`.
    let after = when(p(5), vec![s(5)], Vec::new());
    let body = vec![
        when(
            p(0),
            vec![s(0), only(p(1), vec![goes(L)])],
            vec![Stmt::Label(L), s(3)],
        ),
        after.clone(),
        returns(),
    ];
    let out = copied(body, false);
    assert_eq!(
        out,
        [
            when(p(0), vec![s(0), only(p(1), vec![s(3)])], vec![s(3)]),
            after,
            returns(),
        ]
    );
}

#[test]
fn the_header_states_the_bound_the_copies_are_held_to() {
    let said = format!("at most {LANDED} statements with no call");
    assert!(LANDED_SAID.contains(&said), "{LANDED_SAID}");
}
