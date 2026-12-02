use super::*;
use crate::gta6::script::ir::Const;

fn set(var: Var, value: i32) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign {
        target: var,
        value: Expr::Const(Const::i32(value)),
    })
}

fn looped(body: Vec<tree::Stmt>) -> tree::Stmt {
    tree::Stmt::While {
        cond: Expr::Const(Const::i32(1)),
        body,
    }
}

#[test]
fn a_flag_set_just_before_a_break_out_of_a_loop_is_found() {
    let (flag, zero, apart, switched) =
        (Var::Local(0), Var::Local(1), Var::Local(2), Var::Local(3));
    let case = tree::Case {
        labels: vec![Some(1)],
        body: vec![set(switched, 1), tree::Stmt::Break],
    };
    let body = vec![
        set(flag, 0),
        looped(vec![tree::Stmt::If {
            cond: Expr::Var(Var::Param(0)),
            then: vec![set(flag, 1), tree::Stmt::Break],
            els: vec![],
        }]),
        // Set to zero: it stops nothing found.
        looped(vec![set(zero, 0), tree::Stmt::Break]),
        // Set, then something else, then the break.
        looped(vec![
            set(apart, 1),
            set(Var::Local(4), 0),
            tree::Stmt::Break,
        ]),
        // A break that leaves a switch, in a loop.
        looped(vec![tree::Stmt::Switch {
            value: Expr::Var(Var::Param(0)),
            cases: vec![case],
        }]),
    ];
    let found = found(&body);
    assert_eq!(found.get(&flag), Some(&1));
    assert_eq!(found.get(&zero), None);
    assert_eq!(found.get(&apart), None);
    assert_eq!(found.get(&switched), None, "a switch's break is no loop's");
    let outside = vec![set(flag, 1), tree::Stmt::Break];
    assert_eq!(super::found(&outside).get(&flag), None, "no loop at all");
}

fn intrinsic(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: crate::gta6::script::ir::Callee::Intrinsic {
            name: name.to_owned(),
            ty: None,
            wrapper: None,
        },
        args,
        returns: Some(1),
    }
}

fn get(index: Var) -> Expr {
    intrinsic(
        "array_get_u64",
        vec![Expr::Var(Var::Param(0)), Expr::Var(index)],
    )
}

fn put(index: Var, value: Expr) -> tree::Stmt {
    let args = vec![Expr::Var(Var::Param(0)), Expr::Var(index), value];
    tree::Stmt::Simple(Stmt::Eval(intrinsic("array_set_u64", args)))
}

fn hold(var: Var, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign { target: var, value })
}

#[test]
fn the_value_a_swap_holds_while_its_place_is_written_is_found_by_its_three_statements() {
    let (i, j, temp, other) = (Var::Param(1), Var::Param(2), Var::Local(0), Var::Local(1));
    let swap = vec![hold(temp, get(i)), put(i, get(j)), put(j, Expr::Var(temp))];
    assert_eq!(swaps(&swap), BTreeSet::from([temp]));
    let nested = vec![looped(swap.clone())];
    assert_eq!(swaps(&nested), BTreeSet::from([temp]), "in a loop too");
    // The second statement writes another place: the first's is not overwritten.
    let apart = vec![hold(temp, get(i)), put(j, get(i)), put(j, Expr::Var(temp))];
    assert_eq!(swaps(&apart), BTreeSet::new());
    // The third writes something else.
    let other_value = vec![hold(temp, get(i)), put(i, get(j)), put(j, Expr::Var(other))];
    assert_eq!(swaps(&other_value), BTreeSet::new());
    // Fields: `t = p.f_8; p.f_8 = q.f_8; q.f_8 = t;`.
    let load = |var: Var| Expr::Load {
        ty: crate::gta6::script::ir::Scalar::I32,
        addr: Box::new(Expr::Var(var)),
        offset: 8,
    };
    let store = |var: Var, value: Expr| {
        tree::Stmt::Simple(Stmt::Store {
            kind: crate::gta6::script::ir::StoreKind::I32,
            addr: Expr::Var(var),
            offset: 8,
            value,
        })
    };
    let fields = vec![
        hold(temp, load(i)),
        store(i, load(j)),
        store(j, Expr::Var(temp)),
    ];
    assert_eq!(swaps(&fields), BTreeSet::from([temp]));
}

#[test]
fn a_state_a_loop_sets_to_a_hash_or_code_before_it_stops_is_no_flag() {
    let (hash, code, truth) = (Var::Local(0), Var::Local(1), Var::Local(2));
    let stop = |var: Var, value: i32| tree::Stmt::If {
        cond: Expr::Var(Var::Param(0)),
        then: vec![set(var, value), tree::Stmt::Break],
        els: vec![],
    };
    let body = vec![
        set(hash, 0x1A2B_3C4D),
        looped(vec![stop(hash, 0x5E6F_7081)]),
        // Set to one before the break, but given a code elsewhere.
        set(code, 3),
        looped(vec![stop(code, 1)]),
        set(truth, 0),
        looped(vec![stop(truth, 1)]),
    ];
    let found = found(&body);
    assert_eq!(found.get(&hash), None, "a hash is no truth");
    assert_eq!(found.get(&code), None, "a code is no truth");
    assert_eq!(found.get(&truth), Some(&1));
}
