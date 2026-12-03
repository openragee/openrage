use super::*;
use crate::gta6::script::ir::{Const, Var};
use crate::gta6::script::listing::Listing;
use crate::gta6::script::sample;

/// `local_n = n;`, a statement to tell apart from the others.
fn set(n: u32) -> tree::Stmt {
    tree::Stmt::Simple(mark(n))
}

fn mark(n: u32) -> Stmt {
    Stmt::Assign {
        target: Var::Local(n),
        value: Expr::Const(Const::i32(n as i32)),
    }
}

fn cond() -> Expr {
    Expr::Var(Var::Param(0))
}

fn lowered(body: Vec<tree::Stmt>) -> Cfg {
    lower_body(body).expect("the body lowers")
}

#[test]
fn lowering_keeps_every_statement_of_the_sample() {
    let listing = Listing::open(sample::LISTING).expect("the sample opens");
    let mut functions = 0;
    for (f, statements) in listing.functions().zip(sample::STATEMENTS) {
        let f = f.expect("the function reads");
        let cfg = lower(f).expect("the function lowers").cfg;
        assert_eq!(cfg.statements(), statements);
        assert!(
            cfg.reachable().iter().all(|r| *r),
            "the sample holds no dead code, and a block it does not reach is one lowering made up"
        );
        for (b, block) in cfg.blocks.iter().enumerate() {
            for target in block.term.successors() {
                assert!(
                    target < cfg.blocks.len(),
                    "block {b} jumps out of the function"
                );
            }
        }
        functions += 1;
    }
    assert_eq!(functions, sample::STATEMENTS.len());
}

#[test]
fn dead_code_is_kept_and_leaves_no_edge_into_what_is_reached() {
    let label = Label::At(0x20);
    let cfg = lowered(vec![
        tree::Stmt::Return(None),
        tree::Stmt::Label(label),
        set(0),
        tree::Stmt::Goto(label),
    ]);
    assert_eq!(cfg.blocks.len(), 2);
    assert_eq!(cfg.reachable(), [true, false]);
    assert_eq!(cfg.blocks[1].stmts, [mark(0)]);
    assert_eq!(cfg.blocks[1].term, Terminator::Jump(1));
    assert!(
        cfg.predecessors().iter().all(Vec::is_empty),
        "the dead block's jump to itself is no edge the passes see"
    );
    assert_eq!(cfg.reverse_post_order(), [0]);
    assert_eq!(cfg.dominators(), [Some(0), None]);
}

#[test]
fn a_body_that_cannot_be_cut_is_refused() {
    let label = Label::At(0x20);
    assert_eq!(
        lower_body(vec![tree::Stmt::Label(label), tree::Stmt::Label(label)]),
        Err(LowerError::DuplicateLabel(label))
    );
    assert_eq!(
        lower_body(vec![tree::Stmt::Goto(label)]),
        Err(LowerError::UnknownLabel(label))
    );
    assert_eq!(
        lower_body(vec![tree::Stmt::Break]),
        Err(LowerError::StrayBreak)
    );
    let in_switch = tree::Stmt::Switch {
        value: cond(),
        cases: vec![tree::Case {
            labels: vec![None],
            body: vec![tree::Stmt::Continue],
        }],
    };
    assert_eq!(lower_body(vec![in_switch]), Err(LowerError::StrayContinue));
}
