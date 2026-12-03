use std::collections::{BTreeMap, HashMap, HashSet};

use super::*;
use crate::gta6::script::cfg::{Block, BlockId, Cfg, Terminator};
use crate::gta6::script::ir::{
    self, BinOp, Callee, Const, Head, Scalar, UnOp, Var, VarInfo, Width,
};
use crate::gta6::script::listing::Listing;
use crate::gta6::script::sample;
use crate::gta6::script::tree::Case;

// ---- what the tests build with ------------------------------------------------------------

/// `local_n = n;`, a statement to tell apart from the others.
fn set(n: u32) -> ir::Stmt {
    ir::Stmt::Assign {
        target: Var::Local(n),
        value: Expr::Const(Const::i32(n as i32)),
    }
}

pub(super) fn s(n: u32) -> Stmt {
    Stmt::Simple(set(n))
}

/// `pN`, a condition no rewrite looks into.
pub(super) fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

pub(super) fn not(e: Expr) -> Expr {
    Expr::Unary {
        op: UnOp::Not,
        e: Box::new(e),
    }
}

fn int(e: Expr) -> Expr {
    Expr::cast(Scalar::I32, e)
}

fn number(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

/// `(int)p0 == k`.
fn is(k: i32) -> Expr {
    Expr::binary(BinOp::Eq, int(p(0)), number(k))
}

fn block(stmts: &[u32], term: Terminator) -> Block {
    Block {
        at: None,
        stmts: stmts.iter().map(|n| set(*n)).collect(),
        term,
    }
}

fn jump(stmts: &[u32], to: BlockId) -> Block {
    block(stmts, Terminator::Jump(to))
}

fn branch(stmts: &[u32], cond: Expr, then: BlockId, els: BlockId) -> Block {
    block(stmts, Terminator::Branch { cond, then, els })
}

/// `return p9;`.
fn ret(stmts: &[u32]) -> Block {
    block(stmts, Terminator::Return(Some(p(9))))
}

pub(super) fn returns() -> Stmt {
    Stmt::Return(Some(p(9)))
}

pub(super) fn when(cond: Expr, then: Vec<Stmt>, els: Vec<Stmt>) -> Stmt {
    Stmt::If { cond, then, els }
}

pub(super) fn forever() -> Expr {
    Expr::Const(Const::bool(true))
}

fn head(returns: Returns) -> Head {
    Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns,
        params: 10,
        locals: 100,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn function(blocks: Vec<Block>, returns: Returns) -> cfg::Function {
    cfg::Function {
        head: head(returns),
        cfg: Cfg { blocks },
    }
}

/// The pass over blocks, with no check of the result.
fn rebuilt(blocks: Vec<Block>) -> Vec<Stmt> {
    let f = function(blocks, Returns::Cell);
    run(f, &Names::default(), &mut Stats::default()).body
}

/// The pass over blocks whose tests it may join but not rewrite: the result must be the same flow, every statement once.
fn structured(blocks: Vec<Block>) -> Vec<Stmt> {
    let before = Cfg {
        blocks: blocks.clone(),
    };
    let body = rebuilt(blocks);
    let after = cfg::lower_body(body.clone()).expect("the body lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{body:#?}");
    }
    assert_eq!(tree::counts(&body).statements, before.statements());
    body
}

fn shows(body: &[Stmt], what: &str) -> bool {
    format!("{body:?}").contains(what)
}

/// How deep the statements of a body nest.
fn depth(body: &[Stmt]) -> usize {
    let mut deepest = 0;
    let mut work: Vec<(&[Stmt], usize)> = vec![(body, 1)];
    while let Some((list, at)) = work.pop() {
        deepest = deepest.max(at);
        for stmt in list {
            match stmt {
                Stmt::If { then, els, .. } => {
                    work.push((then.as_slice(), at + 1));
                    work.push((els.as_slice(), at + 1));
                }
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push((body.as_slice(), at + 1));
                }
                Stmt::Switch { cases, .. } => {
                    for case in cases {
                        work.push((case.body.as_slice(), at + 1));
                    }
                }
                _ => {}
            }
        }
    }
    deepest
}

// ---- whether two block graphs are the same flow -------------------------------------------

/// One step of a function: jumps and labels are edges between these.
#[derive(Debug)]
enum Node {
    Stmt(ir::Stmt, usize),
    /// A test nothing joins: where it leads when it holds, and when not.
    Test(Expr, usize, usize),
    Switch(Expr, Vec<(i64, usize)>, usize),
    Return(Option<Expr>),
    Unreachable,
    /// A block's entry: the node its first statement or its terminator is.
    Entry(usize),
}

/// The node a condition's outcome is decided from, with `&&`, `||`, `?:` and `!` taken apart again.
fn test(nodes: &mut Vec<Node>, cond: &Expr, yes: usize, no: usize) -> usize {
    match cond {
        Expr::Unary { op: UnOp::Not, e } => test(nodes, e, no, yes),
        Expr::Binary {
            op: BinOp::LogicalAnd,
            l,
            r,
            ..
        } => {
            let right = test(nodes, r, yes, no);
            test(nodes, l, right, no)
        }
        Expr::Binary {
            op: BinOp::LogicalOr,
            l,
            r,
            ..
        } => {
            let right = test(nodes, r, yes, no);
            test(nodes, l, yes, right)
        }
        Expr::Select { cond, then, els } => {
            let (a, b) = (test(nodes, then, yes, no), test(nodes, els, yes, no));
            test(nodes, cond, a, b)
        }
        // A comparison and its opposite are one test with its arms swapped.
        Expr::Binary {
            op: op @ (BinOp::Ne | BinOp::Ge | BinOp::Gt),
            at,
            l,
            r,
        } if *op == BinOp::Ne || at.is_integer() => {
            let turned = Expr::Binary {
                op: match op {
                    BinOp::Ne => BinOp::Eq,
                    BinOp::Ge => BinOp::Lt,
                    _ => BinOp::Le,
                },
                at: at.clone(),
                l: l.clone(),
                r: r.clone(),
            };
            nodes.push(Node::Test(turned, no, yes));
            nodes.len() - 1
        }
        atom => {
            nodes.push(Node::Test(atom.clone(), yes, no));
            nodes.len() - 1
        }
    }
}

/// A block graph as nodes; block `b` enters at node `b`.
fn nodes_of(cfg: &Cfg) -> Vec<Node> {
    let mut nodes: Vec<Node> = cfg.blocks.iter().map(|_| Node::Unreachable).collect();
    for (b, block) in cfg.blocks.iter().enumerate() {
        let mut next = match &block.term {
            Terminator::Jump(to) => *to,
            Terminator::Branch { cond, then, els } => test(&mut nodes, cond, *then, *els),
            Terminator::Switch {
                value,
                cases,
                default,
            } => {
                nodes.push(Node::Switch(value.clone(), cases.clone(), *default));
                nodes.len() - 1
            }
            Terminator::Return(value) => {
                nodes.push(Node::Return(value.clone()));
                nodes.len() - 1
            }
            Terminator::Unreachable => {
                nodes.push(Node::Unreachable);
                nodes.len() - 1
            }
        };
        for stmt in block.stmts.iter().rev() {
            nodes.push(Node::Stmt(stmt.clone(), next));
            next = nodes.len() - 1;
        }
        nodes[b] = Node::Entry(next);
    }
    nodes
}

/// The node control is at once it has passed the entries; `usize::MAX` for a ring of blocks that do nothing.
fn passed(nodes: &[Node], mut at: usize) -> usize {
    for _ in 0..=nodes.len() {
        match &nodes[at] {
            Node::Entry(next) => at = *next,
            _ => return at,
        }
    }
    usize::MAX
}

/// Whether two block graphs run the same statements, tests, switches and returns on every path from their entries.
pub(super) fn same_flow(a: &Cfg, b: &Cfg) -> Result<(), String> {
    let (left, right) = (nodes_of(a), nodes_of(b));
    let mut seen = HashSet::new();
    let mut work = vec![(0usize, 0usize)];
    while let Some((x, y)) = work.pop() {
        let (x, y) = (passed(&left, x), passed(&right, y));
        if !seen.insert((x, y)) {
            continue;
        }
        if x == usize::MAX || y == usize::MAX {
            if x != y {
                return Err("one side spins".to_owned());
            }
            continue;
        }
        match (&left[x], &right[y]) {
            (Node::Stmt(s, on), Node::Stmt(t, to)) if s == t => work.push((*on, *to)),
            (Node::Test(c, yes, no), Node::Test(d, so, not)) if c == d => {
                work.push((*yes, *so));
                work.push((*no, *not));
            }
            (Node::Switch(v, cases, default), Node::Switch(w, others, other)) if v == w => {
                for (label, to) in cases {
                    let there = others.iter().find(|case| case.0 == *label);
                    work.push((*to, there.map_or(*other, |case| case.1)));
                }
                for (label, to) in others {
                    if !cases.iter().any(|case| case.0 == *label) {
                        work.push((*default, *to));
                    }
                }
                work.push((*default, *other));
            }
            (Node::Return(v), Node::Return(w)) if v == w => {}
            (Node::Unreachable, Node::Unreachable) => {}
            (was, is) => return Err(format!("{was:?} became {is:?}")),
        }
    }
    Ok(())
}

#[test]
fn the_check_tells_two_flows_apart() {
    let straight = Cfg {
        blocks: vec![branch(&[0], p(0), 1, 2), jump(&[1], 2), ret(&[])],
    };
    let crossed = Cfg {
        blocks: vec![branch(&[0], p(0), 2, 1), jump(&[1], 2), ret(&[])],
    };
    let turned = Cfg {
        blocks: vec![branch(&[0], not(p(0)), 2, 1), jump(&[1], 2), ret(&[])],
    };
    assert!(same_flow(&straight, &straight).is_ok());
    assert!(same_flow(&straight, &crossed).is_err());
    assert!(
        same_flow(&straight, &turned).is_ok(),
        "a test turned and its arms swapped is the same test"
    );
}

// ---- if and else --------------------------------------------------------------------------

#[test]
fn an_else_is_only_what_the_then_arm_cannot_reach() {
    // 0: p0 ? 3 : 1    1: s5; p1 ? 3 : 2    2: s1 -> 4    3: s2 -> 4
    // Block 3 looks like the else of block 0, but block 1 leads into it too.
    let blocks = vec![
        branch(&[0], p(0), 3, 1),
        branch(&[5], p(1), 3, 2),
        jump(&[1], 4),
        jump(&[2], 4),
        ret(&[4]),
    ];
    let body = structured(blocks);
    assert_eq!(tree::counts(&body).gotos, 1, "{body:#?}");
    let Some(Stmt::If { els, .. }) = body.get(1) else {
        panic!("no if after the first statement: {body:#?}");
    };
    assert!(
        els.is_empty(),
        "the shared block was made an else: {body:#?}"
    );
}

// ---- conditions ---------------------------------------------------------------------------

#[test]
fn a_second_test_with_a_statement_before_it_is_not_joined() {
    // As the `and`, but block 1 runs a statement before it tests: joined, the statement would
    // have nowhere to run.
    let blocks = vec![
        branch(&[0], p(0), 1, 3),
        branch(&[5], p(1), 2, 3),
        jump(&[1], 3),
        ret(&[]),
    ];
    assert_eq!(
        structured(blocks),
        [
            s(0),
            when(
                p(0),
                vec![s(5), when(p(1), vec![s(1)], Vec::new())],
                Vec::new()
            ),
            returns()
        ]
    );
}

#[test]
fn a_second_test_reached_from_elsewhere_is_not_joined() {
    // 0: p0 ? 1 : 2    1: p1 ? 3 : 4    2: s5 -> 1    3: s1 -> 4    4: return
    // Block 1 is reached past block 2 without `p0` holding.
    let blocks = vec![
        branch(&[0], p(0), 1, 2),
        branch(&[], p(1), 3, 4),
        jump(&[5], 1),
        jump(&[1], 4),
        ret(&[]),
    ];
    let body = structured(blocks);
    assert!(!shows(&body, "LogicalAnd"), "{body:#?}");
}

#[test]
fn a_negation_goes_into_a_comparison_only_where_that_is_the_same_test() {
    let less = |ty: Scalar| Expr::binary(BinOp::Lt, Expr::cast(ty, p(0)), Expr::cast(ty, p(1)));
    let not_less = Expr::binary(BinOp::Ge, int(p(0)), int(p(1)));
    assert_eq!(cond::negate(less(Scalar::I32)), not_less);
    // ⚠ `!(a < b)` holds for a NaN and `a >= b` does not.
    assert_eq!(cond::negate(less(Scalar::F32)), not(less(Scalar::F32)));
    assert_eq!(cond::negate(not(p(0))), p(0));
    assert_eq!(
        cond::negate(Expr::binary(BinOp::LogicalAnd, p(0), not(p(1)))),
        Expr::binary(BinOp::LogicalOr, not(p(0)), p(1))
    );
}

// ---- loops --------------------------------------------------------------------------------

fn counter() -> (ir::Stmt, Expr, ir::Stmt) {
    let i = || Expr::Var(Var::Local(0));
    let init = ir::Stmt::Assign {
        target: Var::Local(0),
        value: number(0),
    };
    let below = Expr::binary(BinOp::Lt, int(i()), int(p(0)));
    let step = ir::Stmt::Assign {
        target: Var::Local(0),
        value: Expr::binary(BinOp::Add, int(i()), number(1)),
    };
    (init, below, step)
}

fn simple(stmt: &ir::Stmt, term: Terminator) -> Block {
    Block {
        at: None,
        stmts: vec![stmt.clone()],
        term,
    }
}

#[test]
fn a_jump_back_past_the_step_makes_no_for() {
    // 2: s5; p1 ? 1 : 3    Block 2 goes back to the test without stepping: in a `for`, a
    // `continue` there would step.
    let (init, below, step) = counter();
    let blocks = vec![
        simple(&init, Terminator::Jump(1)),
        branch(&[], below.clone(), 2, 4),
        branch(&[5], p(1), 1, 3),
        simple(&step, Terminator::Jump(1)),
        ret(&[]),
    ];
    let lp = Stmt::While {
        cond: below,
        body: vec![
            s(5),
            when(p(1), vec![Stmt::Continue], Vec::new()),
            Stmt::Simple(step),
        ],
    };
    assert_eq!(structured(blocks), [Stmt::Simple(init), lp, returns()]);
}

// ---- switch -------------------------------------------------------------------------------

pub(super) fn case(labels: &[Option<i64>], body: Vec<Stmt>) -> Case {
    Case {
        labels: labels.to_vec(),
        body,
    }
}

#[test]
fn a_switch_on_a_value_less_a_constant_is_a_switch_on_the_value() {
    let biased = |by: i32, labels: [i64; 2]| {
        vec![
            block(
                &[0],
                Terminator::Switch {
                    value: int(Expr::binary(BinOp::Sub, int(p(0)), number(by))),
                    cases: vec![(labels[0], 1), (labels[1], 2)],
                    default: 3,
                },
            ),
            jump(&[1], 3),
            jump(&[2], 3),
            ret(&[]),
        ]
    };
    let labels = |body: &[Stmt]| match body.get(1) {
        Some(Stmt::Switch { value, cases }) => (
            value.clone(),
            cases
                .iter()
                .flat_map(|c| c.labels.clone())
                .collect::<Vec<_>>(),
        ),
        _ => panic!("no switch: {body:#?}"),
    };
    let moved = rebuilt(biased(3, [0, 1]));
    assert_eq!(
        labels(moved.as_slice()),
        (int(p(0)), vec![Some(3), Some(4)])
    );

    // A label that would leave the range of an `int` keeps the subtraction.
    let top = i64::from(i32::MAX);
    let kept = int(Expr::binary(BinOp::Sub, int(p(0)), number(1)));
    let unmoved = rebuilt(biased(1, [0, top]));
    assert_eq!(labels(unmoved.as_slice()), (kept, vec![Some(0), Some(top)]));
}

/// The blocks of `if (p0 == 10) s1; else if (p0 == 20) s2; else if (p0 == 30) s3; else s4;`.
fn chain(second: &[u32]) -> Vec<Block> {
    vec![
        branch(&[0], is(10), 3, 1),
        branch(second, is(20), 4, 2),
        branch(&[], is(30), 5, 6),
        jump(&[1], 7),
        jump(&[2], 7),
        jump(&[3], 7),
        jump(&[4], 7),
        ret(&[]),
    ]
}

#[test]
fn tests_with_a_statement_between_them_are_no_switch() {
    // The second test runs `s9` first: read as a switch, `s9` would not run for 20 or 30.
    let body = structured(chain(&[9]));
    assert!(!shows(&body, "Switch"), "{body:#?}");
}

#[test]
fn a_test_compares_as_its_operator_reads_the_bits() {
    let signed = cond::Test::of(&Expr::binary(BinOp::Lt, int(p(0)), number(3)));
    let high = Expr::Const(Const {
        bits: 0x8000_0000,
        kind: ir::Kind::U32,
    });
    let unsigned = cond::Test::of(&Expr::binary(
        BinOp::Lt,
        Expr::cast(Scalar::U32, p(0)),
        high,
    ));
    let (Some(signed), Some(unsigned)) = (signed, unsigned) else {
        panic!("a comparison with a constant is a test");
    };
    let minus_five = -5i32 as u32;
    assert!(signed.holds(minus_five), "-5 < 3");
    assert!(
        !unsigned.holds(minus_five),
        "0xFFFFFFFB is not below 0x80000000"
    );
    assert!(unsigned.holds(7));
    // Nothing to read where neither side is a constant, or the comparison is of floats.
    assert_eq!(
        cond::Test::of(&Expr::binary(BinOp::Lt, int(p(0)), int(p(1)))),
        None
    );
    let float = Expr::binary(
        BinOp::Lt,
        Expr::cast(Scalar::F32, p(0)),
        Expr::Const(Const::f32(1.0)),
    );
    assert_eq!(cond::Test::of(&float), None);
}

// ---- a value a join only tests ------------------------------------------------------------

const CARRIED: Var = Var::Stack { at: 0x40, index: 0 };

/// `if (p0) { first; carried = p1 > 5; } else carried = 0;` then `if (carried != 0) guarded;`.
fn carried(first: Vec<ir::Stmt>, guarded: ir::Stmt) -> cfg::Function {
    let over = Expr::binary(BinOp::Gt, int(p(1)), number(5));
    let mut first_arm = first;
    first_arm.push(ir::Stmt::Assign {
        target: CARRIED,
        value: over,
    });
    let set_zero = ir::Stmt::Assign {
        target: CARRIED,
        value: number(0),
    };
    let tested = Expr::binary(
        BinOp::Ne,
        Expr::cast(Scalar::U32, Expr::Var(CARRIED)),
        number(0),
    );
    let blocks = vec![
        branch(&[0], p(0), 1, 2),
        Block {
            at: None,
            stmts: first_arm,
            term: Terminator::Jump(3),
        },
        simple(&set_zero, Terminator::Jump(3)),
        branch(&[], tested, 4, 5),
        simple(&guarded, Terminator::Jump(5)),
        ret(&[]),
    ];
    let mut f = function(blocks, Returns::Cell);
    f.head.vars.insert(CARRIED, VarInfo::new(Width::Cell));
    f
}

#[test]
fn a_value_read_again_stays_in_its_variable() {
    // The guarded statement reads the variable too: threaded, it would read nothing.
    let reads = ir::Stmt::Assign {
        target: Var::Local(7),
        value: Expr::Var(CARRIED),
    };
    let f = carried(Vec::new(), reads);
    let before = f.cfg.statements();
    let out = run(f, &Names::default(), &mut Stats::default());
    assert_eq!(tree::counts(&out.body).statements, before);
    assert!(out.head.vars.contains_key(&CARRIED));
}

/// `if (p0) { s8; carried = first; } else carried = second;` then `if (carried != 0) s1;`.
fn flagged(first: i32, second: i32) -> cfg::Function {
    let handed = |n: i32| ir::Stmt::Assign {
        target: CARRIED,
        value: number(n),
    };
    let tested = Expr::binary(
        BinOp::Ne,
        Expr::cast(Scalar::U32, Expr::Var(CARRIED)),
        number(0),
    );
    let blocks = vec![
        branch(&[0], p(0), 1, 2),
        Block {
            at: None,
            stmts: vec![set(8), handed(first)],
            term: Terminator::Jump(3),
        },
        simple(&handed(second), Terminator::Jump(3)),
        branch(&[], tested, 4, 5),
        jump(&[1], 5),
        ret(&[]),
    ];
    let mut f = function(blocks, Returns::Cell);
    f.head.vars.insert(CARRIED, VarInfo::new(Width::Cell));
    f
}

#[test]
fn a_flag_an_arm_sets_after_its_statements_is_the_test_it_was_made_for() {
    let out = run(flagged(1, 0), &Names::default(), &mut Stats::default());
    assert_eq!(
        out.body,
        [s(0), when(p(0), vec![s(8), s(1)], Vec::new()), returns()]
    );
    assert!(!out.head.vars.contains_key(&CARRIED));
    // Both arms sending the test one way would give the guarded statement two ways in.
    let f = flagged(1, 2);
    let before = f.cfg.statements();
    let out = run(f, &Names::default(), &mut Stats::default());
    assert_eq!(tree::counts(&out.body).statements, before);
    assert!(out.head.vars.contains_key(&CARRIED));
}

// ---- return, goto and what is left over ---------------------------------------------------

/// A loop that leaves from its middle to the function's `return`, which is `last`.
fn leaves_from_a_loop(last: Block) -> Vec<Block> {
    // 0: s0 -> 1    1: p0 ? 2 : 4    2: s1; p1 ? 5 : 3    3: s2 -> 1    4: s3 -> 5    5: last
    vec![
        jump(&[0], 1),
        branch(&[], p(0), 2, 4),
        branch(&[1], p(1), 5, 3),
        jump(&[2], 1),
        jump(&[3], 5),
        last,
    ]
}

#[test]
fn a_jump_to_a_return_that_calls_stays_a_goto() {
    // Written at the jump too, the call would be in the source twice.
    let call = Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args: Vec::new(),
        returns: None,
    };
    let last = block(&[], Terminator::Return(Some(call.clone())));
    let end = Label::Block(5);
    let lp = Stmt::While {
        cond: p(0),
        body: vec![s(1), when(p(1), vec![Stmt::Goto(end)], Vec::new()), s(2)],
    };
    assert_eq!(
        structured(leaves_from_a_loop(last)),
        [s(0), lp, s(3), Stmt::Label(end), Stmt::Return(Some(call))]
    );
}

#[test]
fn a_shape_no_construct_explains_keeps_its_jumps() {
    // A ring of two blocks entered at both: 0: p0 ? 1 : 2    1: s1; p1 ? 2 : 3    2: s2; p2 ? 1 : 3
    let blocks = vec![
        branch(&[0], p(0), 1, 2),
        branch(&[1], p(1), 2, 3),
        branch(&[2], p(2), 1, 3),
        ret(&[]),
    ];
    let body = structured(blocks);
    let counts = tree::counts(&body);
    assert!(counts.gotos >= 1, "{body:#?}");
    assert!(
        counts.labels <= counts.gotos,
        "a label nothing names: {body:#?}"
    );
}

#[test]
fn nesting_stops_at_its_bound_and_the_rest_is_written_with_jumps() {
    // 300 ifs, each inside the one before, each with a statement so that none joins another.
    let n = 300;
    let mut blocks: Vec<Block> = (0..n)
        .map(|i| branch(&[i as u32], p(0), i + 1, n + 1))
        .collect();
    blocks.push(jump(&[n as u32], n + 1));
    blocks.push(ret(&[]));
    let body = structured(blocks);
    assert!(depth(&body) <= region::MAX_NEST + 1, "{}", depth(&body));
    assert!(depth(&body) >= region::MAX_NEST - 1, "{}", depth(&body));
}

// ---- the sample listing -------------------------------------------------------------------

#[test]
fn every_function_of_the_sample_keeps_its_statements_and_lowers_again() {
    let listing = Listing::open(sample::LISTING).expect("the sample opens");
    let mut seen = 0;
    for (f, statements) in listing.functions().zip(sample::STATEMENTS) {
        let f = f.expect("the function reads");
        let lowered = cfg::lower(f).expect("the function lowers");
        let out = run(lowered, &Names::default(), &mut Stats::default());
        let counts = tree::counts(&out.body);
        assert_eq!(counts.statements, statements, "{}", out.head.name);
        assert_eq!(counts.gotos, 0, "{}: {:#?}", out.head.name, out.body);
        assert_eq!(counts.labels, 0, "{}", out.head.name);
        assert!(
            cfg::lower_body(out.body).is_ok(),
            "what the pass wrote does not lower"
        );
        seen += 1;
    }
    assert_eq!(seen, sample::STATEMENTS.len());
}

// ---- the `gotos` rules --------------------------------------------------------------------

// ---- the `gotos` rules: a switch cut in two, and the ways out ------------------------------

// ---- what never runs off its end ------------------------------------------------------------

/// `switch (p1) { case 0: return; default: <last> }`.
fn ended_switch(last: Vec<Stmt>) -> Stmt {
    Stmt::Switch {
        value: int(p(1)),
        cases: vec![
            case(&[Some(0)], vec![Stmt::Return(None)]),
            case(&[None], last),
        ],
    }
}

#[test]
fn a_switch_with_a_default_every_way_out_of_which_leaves_never_runs_off() {
    assert!(never_runs_off(&ended_switch(vec![Stmt::Return(None)])));
    // Its last body runs off, a `break` leaves it, or no `default` takes what no case names.
    assert!(!never_runs_off(&ended_switch(vec![s(1)])));
    let broken = when(p(2), vec![Stmt::Break], Vec::new());
    assert!(!never_runs_off(&ended_switch(vec![
        broken,
        Stmt::Return(None)
    ])));
    let undefaulted = Stmt::Switch {
        value: int(p(1)),
        cases: vec![case(&[Some(0)], vec![Stmt::Return(None)])],
    };
    assert!(!never_runs_off(&undefaulted));
    // A `break` of a loop inside leaves that loop alone.
    let looped = Stmt::While {
        cond: p(3),
        body: vec![Stmt::Break],
    };
    assert!(never_runs_off(&ended_switch(vec![
        looped,
        Stmt::Return(None)
    ])));
    // A loop with no test runs off only by a `break` that leaves it.
    let endless = |body: Vec<Stmt>| Stmt::While {
        cond: forever(),
        body,
    };
    assert!(never_runs_off(&endless(vec![s(4)])));
    assert!(!never_runs_off(&endless(vec![when(
        p(2),
        vec![Stmt::Break],
        Vec::new()
    )])));
    assert!(!never_runs_off(&Stmt::While {
        cond: p(3),
        body: vec![s(4)]
    }));
    // A switch over tests, each arm and its default leaving.
    let over = |default: Vec<Stmt>| {
        Stmt::Sugar(Box::new(tree::Sugar::SwitchOn {
            arms: vec![tree::Arm {
                test: p(5),
                body: vec![Stmt::Return(None)],
            }],
            default,
        }))
    };
    assert!(never_runs_off(&over(vec![Stmt::Return(None)])));
    assert!(!never_runs_off(&over(Vec::new())));
    assert!(!never_runs_off(&over(vec![s(6)])));
}

#[test]
fn a_case_that_ends_in_what_never_runs_off_names_no_next_case() {
    use crate::gta6::script::{print, reparse, Level, Options, Project};
    let outer = Stmt::Switch {
        value: int(p(0)),
        cases: vec![
            case(
                &[Some(1)],
                vec![s(1), ended_switch(vec![Stmt::Return(None)])],
            ),
            case(&[Some(2)], vec![s(2), Stmt::Return(None)]),
        ],
    };
    let mut head = head(Returns::Void);
    head.locals = 4;
    let f = tree::Function {
        head,
        body: vec![outer],
    };
    let names = Names::default();
    let options = Options::at(Level::Structured);
    let cx = Context::new(&names, Project::empty(), options);
    let mut text = String::new();
    print::function_in(&mut text, &f, &cx);
    assert!(!text.contains("goto case"), "{text}");
    reparse::agrees_source(&f, &text, options, false).expect("the text reads back");
}

// ---- a body the other bodies of its switch jump into -----------------------------------------

/// The `goto`s that name each label of `body`, wherever they stand.
fn named_in(body: &[Stmt]) -> HashMap<Label, u32> {
    let mut named = HashMap::new();
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::Goto(label) => *named.entry(*label).or_insert(0) += 1,
                Stmt::If { then, els, .. } => work.extend([then.as_slice(), els.as_slice()]),
                Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                    work.push(body)
                }
                Stmt::Switch { cases, .. } => work.extend(cases.iter().map(|c| c.body.as_slice())),
                _ => {}
            }
        }
    }
    named
}

/// [`cases::lifted`] and the tidy-up over `body`: the flow must be the same.
fn lifted_cases(body: Vec<Stmt>) -> Vec<Stmt> {
    let before = cfg::lower_body(body.clone()).expect("the body lowers");
    let mut named = named_in(&body);
    let mut out = body;
    if cases::lifted(&mut out, &mut named) {
        tidy(&mut out, &mut named);
    }
    let after = cfg::lower_body(out.clone()).expect("the result lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{out:#?}");
    }
    out
}

#[test]
fn a_body_the_other_bodies_jump_into_is_the_code_after_the_switch() {
    const L: Label = Label::Block(7);
    let jumps = |n: u32| when(p(n), vec![Stmt::Goto(L)], Vec::new());
    let switch = |cases: Vec<Case>| Stmt::Switch {
        value: int(p(0)),
        cases,
    };
    let body = vec![switch(vec![
        case(&[Some(3)], vec![jumps(2), returns()]),
        case(&[None], vec![returns()]),
        case(&[Some(2)], vec![Stmt::Label(L), s(1), returns()]),
    ])];
    let breaks = |n: u32| when(p(n), vec![Stmt::Break], Vec::new());
    assert_eq!(
        lifted_cases(body),
        [
            switch(vec![
                case(&[Some(3)], vec![breaks(2), returns()]),
                case(&[None], vec![returns()]),
                case(&[Some(2)], vec![Stmt::Break]),
            ]),
            s(1),
            returns(),
        ]
    );
    // A switch that runs off, or a body that does, stays.
    let open = vec![
        switch(vec![
            case(&[Some(3)], vec![jumps(2), Stmt::Break]),
            case(&[None], vec![returns()]),
            case(&[Some(2)], vec![Stmt::Label(L), s(1), returns()]),
        ]),
        s(5),
        returns(),
    ];
    assert_eq!(lifted_cases(open.clone()), open);
}

#[test]
fn code_behind_a_way_out_of_a_body_that_one_other_body_jumps_to_is_that_body() {
    const L: Label = Label::Block(7);
    let switch = |cases: Vec<Case>| Stmt::Switch {
        value: int(p(0)),
        cases,
    };
    let behind = |body: Vec<Stmt>| {
        let before = cfg::lower_body(body.clone()).expect("the body lowers");
        let mut named = named_in(&body);
        let mut out = body;
        if cases::behind(&mut out, &mut named) {
            tidy(&mut out, &mut named);
        }
        let after = cfg::lower_body(out.clone()).expect("the result lowers");
        if let Err(why) = same_flow(&before, &after) {
            panic!("the flow changed: {why}\n{out:#?}");
        }
        out
    };
    // `case 3: s1; return; L: s2; break; case 4: s3; break; default: goto L;`
    let body = vec![
        switch(vec![
            case(
                &[Some(3)],
                vec![s(1), returns(), Stmt::Label(L), s(2), Stmt::Break],
            ),
            case(&[Some(4)], vec![s(3), Stmt::Break]),
            case(&[None], vec![Stmt::Goto(L)]),
        ]),
        s(9),
        returns(),
    ];
    assert_eq!(
        behind(body),
        [
            switch(vec![
                case(&[Some(3)], vec![s(1), returns()]),
                case(&[Some(4)], vec![s(3), Stmt::Break]),
                case(&[None], vec![s(2), Stmt::Break]),
            ]),
            s(9),
            returns(),
        ]
    );
    // Code that runs off its body's end, or a label two bodies jump to, stays.
    let open = vec![
        switch(vec![
            case(&[Some(3)], vec![s(1), returns(), Stmt::Label(L), s(2)]),
            case(&[Some(4)], vec![s(3), Stmt::Break]),
            case(&[None], vec![Stmt::Goto(L)]),
        ]),
        s(9),
        returns(),
    ];
    assert_eq!(behind(open.clone()), open);
    let twice = vec![
        switch(vec![
            case(
                &[Some(3)],
                vec![s(1), returns(), Stmt::Label(L), s(2), Stmt::Break],
            ),
            case(&[Some(4)], vec![Stmt::Goto(L)]),
            case(&[None], vec![Stmt::Goto(L)]),
        ]),
        s(9),
        returns(),
    ];
    assert_eq!(behind(twice.clone()), twice);
}

#[test]
fn code_only_the_bodies_of_cases_jump_to_is_the_first_of_those_bodies() {
    const L: Label = Label::Block(7);
    let switch = |cases: Vec<Case>| Stmt::Switch {
        value: int(p(0)),
        cases,
    };
    let moved = |body: Vec<Stmt>| {
        let before = cfg::lower_body(body.clone()).expect("the body lowers");
        let mut named = named_in(&body);
        let mut out = body;
        if cases::bodies(&mut out, &mut named) {
            tidy(&mut out, &mut named);
        }
        let after = cfg::lower_body(out.clone()).expect("the result lowers");
        if let Err(why) = same_flow(&before, &after) {
            panic!("the flow changed: {why}\n{out:#?}");
        }
        out
    };
    let jumps = |more: Vec<Stmt>| {
        switch(vec![
            case(&[Some(2)], vec![Stmt::Goto(L)]),
            case(&[Some(3)], more),
            case(&[None], vec![Stmt::Goto(L)]),
        ])
    };
    // `switch (p0) { case 2: goto L; case 3: s3; break; default: goto L; } s9; return; L: s2; return;`
    let body = vec![
        jumps(vec![s(3), Stmt::Break]),
        s(9),
        returns(),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    let into = |more: Vec<Stmt>| {
        switch(vec![
            case(&[Some(2)], vec![Stmt::Label(L), s(2), returns()]),
            case(&[Some(3)], more),
            case(&[None], vec![Stmt::Goto(L)]),
        ])
    };
    assert_eq!(
        moved(body),
        [into(vec![s(3), Stmt::Break]), s(9), returns()]
    );
    // The code may stand anywhere: here in an arm past its `return`.
    let deep = vec![
        jumps(vec![s(3), Stmt::Break]),
        when(
            p(1),
            vec![s(5), returns(), Stmt::Label(L), s(2), returns()],
            Vec::new(),
        ),
        s(9),
        returns(),
    ];
    assert_eq!(
        moved(deep),
        [
            into(vec![s(3), Stmt::Break]),
            when(p(1), vec![s(5), returns()], Vec::new()),
            s(9),
            returns()
        ]
    );
    // Code that runs into the next such code of the switch jumps to it, the head of its case.
    const M: Label = Label::Block(8);
    let chain = vec![
        switch(vec![
            case(&[Some(2)], vec![Stmt::Goto(L)]),
            case(&[Some(3)], vec![Stmt::Goto(M)]),
            case(&[None], vec![s(3), Stmt::Break]),
        ]),
        s(9),
        returns(),
        Stmt::Label(L),
        s(2),
        Stmt::Label(M),
        s(4),
        returns(),
    ];
    assert_eq!(
        moved(chain),
        [
            switch(vec![
                case(&[Some(2)], vec![s(2), Stmt::Goto(M)]),
                case(&[Some(3)], vec![Stmt::Label(M), s(4), returns()]),
                case(&[None], vec![s(3), Stmt::Break]),
            ]),
            s(9),
            returns(),
        ]
    );
    // Code another jump reaches, code that runs on, and code with a `break` of the loop around stay.
    let other = vec![
        jumps(vec![s(3), Stmt::Goto(L)]),
        s(9),
        returns(),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    assert_eq!(moved(other.clone()), other);
    let runs_on = vec![
        jumps(vec![s(3), Stmt::Break]),
        when(
            p(1),
            vec![s(5), returns(), Stmt::Label(L), s(2)],
            Vec::new(),
        ),
        s(9),
        returns(),
    ];
    assert_eq!(moved(runs_on.clone()), runs_on);
    let broken = vec![Stmt::While {
        cond: p(8),
        body: vec![
            jumps(vec![s(3), Stmt::Break]),
            s(9),
            returns(),
            Stmt::Label(L),
            s(2),
            Stmt::Break,
        ],
    }];
    assert_eq!(moved(broken.clone()), broken);
    // Another switch met first takes nothing: the code goes into the body that jumps to it.
    let other_first = vec![
        switch(vec![
            case(&[Some(7)], vec![s(7), Stmt::Break]),
            case(&[None], vec![s(8), Stmt::Break]),
        ]),
        jumps(vec![s(3), Stmt::Break]),
        s(9),
        returns(),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    assert_eq!(
        moved(other_first),
        [
            switch(vec![
                case(&[Some(7)], vec![s(7), Stmt::Break]),
                case(&[None], vec![s(8), Stmt::Break])
            ]),
            into(vec![s(3), Stmt::Break]),
            s(9),
            returns()
        ]
    );
    // A switch a construct holds is out of reach of the move: the code stays where it is.
    let held = vec![
        Stmt::Sugar(Box::new(tree::Sugar::SwitchOn {
            arms: vec![tree::Arm {
                test: p(5),
                body: vec![jumps(vec![s(3), Stmt::Break])],
            }],
            default: vec![s(4)],
        })),
        s(9),
        returns(),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    assert_eq!(moved(held.clone()), held);
    // A label the bodies of two switches jump to stays.
    let two = vec![
        switch(vec![
            case(&[Some(2)], vec![Stmt::Goto(L)]),
            case(&[None], vec![s(4), Stmt::Break]),
        ]),
        jumps(vec![s(3), Stmt::Break]),
        s(9),
        returns(),
        Stmt::Label(L),
        s(2),
        returns(),
    ];
    assert_eq!(moved(two.clone()), two);
}

/// The tests of the loops of `body`, at every depth.
fn loop_tests(body: &[Stmt]) -> Vec<Expr> {
    let mut found = Vec::new();
    let mut work = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                Stmt::While { cond, body } => {
                    found.push(cond.clone());
                    work.push(body);
                }
                Stmt::If { then, els, .. } => {
                    work.push(then);
                    work.push(els);
                }
                _ => {}
            }
        }
    }
    found
}

#[test]
fn a_jump_out_of_a_loop_to_a_short_tail_is_that_tail_and_the_loop_keeps_its_test() {
    let call = |name: &str, returns| Expr::Call {
        callee: Callee::Intrinsic {
            name: name.to_owned(),
            ty: None,
            wrapper: None,
        },
        args: Vec::new(),
        returns,
    };
    // 0: p0 ? 1 : 4    1: more() ? 2 : 3    2: s1; p1 ? 4 : 1    3: s2 -> 4    4: done(); return p9
    // `if (p0) { while (more()) { s1; if (p1) goto L; } s2; } L: done(); return p9;`: the copy of
    // the tail takes the jump, where a search loop would have made the loop `while (true)`.
    let mut end = ret(&[]);
    end.stmts.push(ir::Stmt::Eval(call("done", Some(0))));
    let blocks = vec![
        branch(&[], p(0), 1, 4),
        branch(&[], call("more", Some(1)), 2, 3),
        branch(&[1], p(1), 4, 1),
        jump(&[2], 4),
        end,
    ];
    let body = untangled(blocks);
    assert_eq!(gotos(&body), 0, "{body:#?}");
    assert_eq!(loop_tests(&body), [call("more", Some(1))], "{body:#?}");
}

/// The pass with the `gotos` rules on: the result must be the same flow, with no statement lost.
fn untangled(blocks: Vec<Block>) -> Vec<Stmt> {
    let before = Cfg {
        blocks: blocks.clone(),
    };
    let names = Names::default();
    let options = crate::gta6::script::Options::baseline().with(Pass::Gotos);
    let cx = Context::new(&names, crate::gta6::script::Project::empty(), options);
    let f = function(blocks, Returns::Cell);
    let body = run_in(f, &cx, &mut Stats::default()).body;
    let after = cfg::lower_body(body.clone()).expect("the body lowers");
    if let Err(why) = same_flow(&before, &after) {
        panic!("the flow changed: {why}\n{body:#?}");
    }
    assert!(tree::counts(&body).statements >= before.statements());
    body
}

fn gotos(body: &[Stmt]) -> usize {
    tree::counts(body).gotos
}
