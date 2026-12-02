use std::collections::BTreeMap;

use super::super::{absorb, disputed, of_function, provisional, settle, unseen};
use super::*;
use crate::gta6::script::cfg::{self, Block, Cfg, Terminator};
use crate::gta6::script::ir::{self, Returns, StoreKind, VarInfo};
use crate::gta6::script::project::{Param, Signature, TypeFacts};

const PROGRAM: u32 = 0x51;
/// A builtin type: the base of a class that derives from no script type.
const OBJECT: TypeKey = TypeKey(0x8000_0000);
/// A class of 24 bytes; the function at 0x100 fills its slot 4.
const BASE: TypeKey = TypeKey(0x61 << 40);
/// A class made from `BASE` of 40 bytes; the functions at 0x110 and 0x120 fill its slots 5 and 6.
const DERIVED: TypeKey = TypeKey(0x62 << 40);
/// A class under no script type.
const OTHER: TypeKey = TypeKey(0x63 << 40);
/// An interface: it states no base.
const SHAPE: TypeKey = TypeKey(0x64 << 40);

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(PROGRAM, at)
}

fn head(at: u32) -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns: Returns::Void,
        params: 2,
        locals: 1,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

/// A function of two parameters whose one block holds `stmts`.
fn function(at: u32, stmts: Vec<ir::Stmt>) -> cfg::Function {
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    cfg::Function {
        head: head(at),
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

/// A call of the program's own function at `at` that yields `returns` cells.
fn called(at: u32, args: Vec<Expr>, returns: Option<u32>) -> Expr {
    let callee = Callee::Local {
        at,
        name: format!("func_{at:06X}"),
    };
    Expr::Call {
        callee,
        args,
        returns,
    }
}

fn call(at: u32, args: Vec<Expr>) -> ir::Stmt {
    ir::Stmt::Eval(called(at, args, None))
}

/// A store of the second parameter to four bytes at `offset` of the first.
fn writes(offset: u32) -> ir::Stmt {
    ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: p(0),
        offset,
        value: p(1),
    }
}

/// A class of `PROGRAM` under `base` whose objects hold `byte_size` bytes past their header.
fn class(base: TypeKey, byte_size: u32, slots: &[(u32, u32)]) -> TypeFacts {
    TypeFacts {
        byte_size,
        base: Some(base),
        home: PROGRAM,
        slots: slots.iter().map(|&(slot, at)| (slot, key(at))).collect(),
        ..TypeFacts::default()
    }
}

/// A settled signature of two parameters of one cell, the first of kind `first`.
fn taking(first: Kind) -> Signature {
    let param = |kind: Kind| Param { kind, cells: 1 };
    Signature {
        params: vec![param(first), param(Kind::Unknown)],
        returns: 0,
        result: Kind::Unknown,
    }
}

fn of(ty: TypeKey) -> Kind {
    Kind::Object(ty.to_string())
}

/// The types of these tests, and the signature of the function at 0x200 where one is given.
fn project(first: Option<Kind>) -> Project {
    let mut project = Project::default();
    project.types.insert(OBJECT, TypeFacts::default());
    project.types.insert(BASE, class(OBJECT, 24, &[(4, 0x100)]));
    let derived = class(BASE, 40, &[(5, 0x110), (6, 0x120)]);
    project.types.insert(DERIVED, derived);
    project.types.insert(OTHER, class(OBJECT, 24, &[]));
    let shape = TypeFacts {
        home: PROGRAM,
        ..TypeFacts::default()
    };
    project.types.insert(SHAPE, shape);
    if let Some(first) = first {
        project.signatures.insert(key(0x200), taking(first));
    }
    project
}

fn method(owner: TypeKey) -> Option<Member> {
    Some(provisional(owner, Role::Method))
}

/// A function that hands the function at 0x200 `first` and its own second parameter.
fn hands_on(at: u32, first: Expr) -> cfg::Function {
    function(at, vec![call(0x200, vec![first, p(1)])])
}

#[test]
fn what_two_parts_gathered_of_the_values_callers_hand_is_settled_together() {
    let merged = |works: cfg::Function| {
        let mut project = project(Some(of(BASE)));
        for f in [works, hands_on(0x300, local(0))] {
            let mut part = Project::default();
            of_function(&mut part, &f);
            absorb(&mut project, &mut part);
        }
        settle(&mut project);
        let left = project.programs.values();
        assert!(left
            .into_iter()
            .all(|row| row.carried == Carried::default()));
        project.members.get(&key(0x200)).cloned()
    };
    let works = function(0x200, vec![writes(8)]);
    assert_eq!(merged(works.clone()), method(BASE));
    // One part says its own code types its first parameter.
    let mut own = works;
    let info = VarInfo {
        width: Width::Cell,
        kind: of(BASE),
        name: None,
        single: false,
    };
    own.head.vars.insert(Var::Param(0), info);
    assert_eq!(merged(own), None);
}

#[test]
fn a_function_of_a_program_whose_code_was_not_all_read_is_handed_anything() {
    let mut carried = Carried::default();
    carried
        .typed
        .insert(key(0x200), BTreeSet::from([key(0x300)]));
    carried.blind.insert(PROGRAM);
    let mut gathered = BTreeMap::new();
    unseen(&Project::default(), &carried, &mut gathered);
    assert_eq!(gathered.get(&key(0x200)), Some(&disputed()));
}

#[test]
fn a_local_call_with_unsaid_returns_counts_as_a_handed_value() {
    let settle_with = |returns: Option<u32>| {
        let mut project = project(Some(of(BASE)));
        let works = function(0x200, vec![writes(8)]);
        let caller = hands_on(0x300, called(0x400, vec![], returns));
        of_function(&mut project, &works);
        of_function(&mut project, &caller);
        settle(&mut project);
        project.members.get(&key(0x200)).cloned()
    };
    assert_eq!(settle_with(None), method(BASE));
    assert_eq!(settle_with(Some(1)), method(BASE));
    assert_eq!(settle_with(Some(0)), None);
    assert_eq!(settle_with(Some(2)), None);
}

#[test]
fn select_coalesce_method_and_property_sugars_count_as_handed_values() {
    use crate::gta6::script::ir::{Const, ExprSugar};

    let settle_first = |first: Expr| {
        let mut project = project(Some(of(BASE)));
        let works = function(0x200, vec![writes(8)]);
        let caller = hands_on(0x300, first);
        of_function(&mut project, &works);
        of_function(&mut project, &caller);
        settle(&mut project);
        project.members.get(&key(0x200)).cloned()
    };

    let null = || Expr::Const(Const::i32(0));
    let select = |then: Expr, els: Expr| Expr::Select {
        cond: Box::new(p(0)),
        then: Box::new(then),
        els: Box::new(els),
    };

    assert_eq!(settle_first(select(local(0), local(1))), method(BASE));
    assert_eq!(settle_first(select(local(0), null())), method(BASE));
    assert_eq!(settle_first(select(null(), local(0))), method(BASE));
    assert_eq!(
        settle_first(Expr::sugar(ExprSugar::Coalesce, select(local(0), local(1)),)),
        method(BASE)
    );
    assert_eq!(
        settle_first(Expr::sugar(
            ExprSugar::Method,
            called(0x400, vec![local(0)], Some(1)),
        )),
        method(BASE)
    );
    assert_eq!(
        settle_first(Expr::sugar(
            ExprSugar::Property,
            called(0x400, vec![local(0)], Some(1)),
        )),
        method(BASE)
    );
    assert_eq!(
        settle_first(Expr::sugar(
            ExprSugar::NullConditional,
            select(called(0x400, vec![local(0)], Some(1)), null()),
        )),
        method(BASE)
    );

    // Negative cases: both arms null, or an unproved parameter in one arm.
    assert_eq!(settle_first(select(null(), null())), None);
    assert_eq!(settle_first(select(local(0), p(1))), None);
    assert_eq!(settle_first(select(p(1), local(0))), None);
}
