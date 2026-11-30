use std::collections::{BTreeMap, HashSet};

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
