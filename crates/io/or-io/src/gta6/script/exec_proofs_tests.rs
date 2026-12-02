//! The proofs of a project held to the code of the functions they are about: each is caught
//! where a function's own code denies it, and left alone where the code agrees.

use super::*;
use crate::gta6::script::class::Role;
use crate::gta6::script::ir::{Const, Head, StoreKind, VmType};
use crate::gta6::script::project::reach::Reach;
use crate::gta6::script::project::{FieldFacts, Member, Param, TypeFacts};

/// The program and offset of the function each test runs.
const PROGRAM: u32 = 0x0000_0001;
const AT: u32 = 0x10;
/// A function it calls.
const CALLED: u32 = 0x40;

/// Types the tests make objects of: one a field or a parameter is declared as, one of no relation to it, one that holds the field.
const WANT: &str = "type_00000000000000C1";
const OTHER: &str = "type_00000000000000C2";
const HOLDER: &str = "type_00000000000000C3";

fn key(name: &str) -> TypeKey {
    TypeKey::of_name(name).expect("a type's name")
}

fn own() -> FunctionKey {
    FunctionKey::new(PROGRAM, AT)
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn native(name: &str, hash: u64, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: name.to_owned(),
            hash,
            rva: 0,
        },
        args,
        returns: Some(returns),
    }
}

/// The native whose result a project may prove only ever tested for zero.
fn gauge() -> Expr {
    native("GAUGE", 0xB1, vec![p(0)], 1)
}

/// A native that takes one cell and yields none.
fn tally(arg: Expr) -> Stmt {
    Stmt::Eval(native("TALLY", 0xB2, vec![arg], 0))
}

fn called(args: Vec<Expr>) -> Stmt {
    Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: CALLED,
            name: format!("func_{CALLED:06X}"),
        },
        args,
        returns: Some(0),
    })
}

fn made(name: &str) -> Expr {
    Expr::NewObject(VmType {
        name: name.to_owned(),
        byte_size: 32,
        id: 7,
        flags: 0,
    })
}

fn set(n: u32, value: Expr) -> Stmt {
    Stmt::Assign {
        target: Var::Local(n),
        value,
    }
}

fn store(kind: StoreKind, addr: Expr, offset: u32, value: Expr) -> Stmt {
    Stmt::Store {
        kind,
        addr,
        offset,
        value,
    }
}

fn head(params: u32, locals: u32) -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at: AT,
        name: format!("func_{AT:06X}"),
        returns: Returns::Cell,
        params,
        locals,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

/// A function of `params` parameters and four locals: `blocks`, each its statements and how it ends.
fn function(params: u32, blocks: Vec<(Vec<Stmt>, Terminator)>) -> cfg::Function {
    let blocks = blocks.into_iter().map(|(stmts, term)| cfg::Block {
        at: None,
        stmts,
        term,
    });
    cfg::Function {
        head: head(params, 4),
        cfg: cfg::Cfg {
            blocks: blocks.collect(),
        },
    }
}

/// A function of one block that ends returning `value`.
fn straight(params: u32, stmts: Vec<Stmt>, value: Expr) -> cfg::Function {
    function(params, vec![(stmts, Terminator::Return(Some(value)))])
}

/// The seeds the tests run on: enough that a made-up cell is other than zero or one on some.
const RUNS: u64 = 16;

/// What [`proofs_held`] finds of `f` under `project`, over [`RUNS`] seeds: the kind of the first proof denied.
fn denied(f: &cfg::Function, project: &Project) -> Option<String> {
    let singles = BTreeSet::new();
    let was: Vec<(Input, Run)> = (0..RUNS)
        .map(|seed| {
            let input = Input::of(seed);
            let run = run_on(f, &input, &[], Limits::DEFAULT, project, &singles);
            (input, run)
        })
        .collect();
    let found = proofs_held(f, &was, Limits::DEFAULT, project, &singles)?;
    Some(found.split(',').next().unwrap_or_default().to_owned())
}

fn types(relations: &[(&str, Option<&str>)]) -> BTreeMap<TypeKey, TypeFacts> {
    let facts = |base: &Option<&str>| TypeFacts {
        base: base.map(key),
        ..TypeFacts::default()
    };
    (relations.iter())
        .map(|(name, base)| (key(name), facts(base)))
        .collect()
}

#[test]
fn a_native_proved_a_truth_that_is_read_for_more_is_caught() {
    let mut project = Project::default();
    project.native_truths.insert(0xB1);
    // Its result handed on whole, three times over.
    let handed = straight(
        1,
        vec![tally(gauge()), tally(gauge()), tally(gauge())],
        int(0),
    );
    assert_eq!(denied(&handed, &project).as_deref(), Some("native truth"));
    // Tested, the result says no more than whether it is zero.
    let tested = |n: usize| {
        let test = Terminator::Branch {
            cond: Expr::Truth(Box::new(gauge())),
            then: n + 1,
            els: n + 2,
        };
        vec![
            (vec![], test),
            (vec![tally(int(1))], Terminator::Jump(n + 2)),
        ]
    };
    let mut blocks = tested(0);
    blocks.extend(tested(2));
    blocks.push((vec![], Terminator::Return(Some(int(0)))));
    assert_eq!(denied(&function(1, blocks), &project), None);
    // Returned, it is held as a truth: whether the function's callers only test it is the project's.
    assert_eq!(denied(&straight(1, vec![], gauge()), &project), None);
    // With no such proof, nothing is held.
    assert_eq!(denied(&handed, &Project::default()), None);
}

#[test]
fn an_object_of_another_type_handed_to_a_typed_parameter_is_caught() {
    let signature = Signature {
        params: vec![Param {
            kind: Kind::Object(WANT.to_owned()),
            cells: 1,
        }],
        returns: 0,
        result: Kind::Unknown,
    };
    let f = straight(0, vec![set(0, made(OTHER)), called(vec![local(0)])], int(0));
    let mut project = Project::default();
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, CALLED), signature);
    project.types = types(&[(WANT, None), (OTHER, None)]);
    assert_eq!(denied(&f, &project).as_deref(), Some("typed parameter"));
    // An object of a type derived from the one declared stands for it.
    project.types = types(&[(WANT, None), (OTHER, Some(WANT))]);
    assert_eq!(denied(&f, &project), None);
    // Of a type the project holds no facts of, nothing is said.
    project.types = types(&[(WANT, None)]);
    assert_eq!(denied(&f, &project), None);
}

#[test]
fn an_object_of_another_type_returned_by_a_function_of_a_slot_line_said_to_return_a_type_is_caught()
{
    let f = straight(0, vec![set(0, made(OTHER))], local(0));
    let mut project = Project::default();
    project
        .slot_results
        .insert(own(), Kind::Object(WANT.to_owned()));
    project.types = types(&[(WANT, None), (OTHER, None)]);
    assert_eq!(denied(&f, &project).as_deref(), Some("slot result"));
    project.types = types(&[(WANT, None), (OTHER, Some(WANT))]);
    assert_eq!(denied(&f, &project), None);
}

/// A project in which the function is a method of [`HOLDER`], whose byte 0x10 is a `bool`.
fn with_a_bool_field() -> Project {
    let mut project = Project::default();
    let member = Member {
        owner: key(HOLDER),
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project.members.insert(own(), member);
    let field = FieldFacts {
        offset: 0x10,
        bytes: 1,
        kind: Kind::Bool,
    };
    project.fields.insert(key(HOLDER), vec![field]);
    project.types = types(&[(HOLDER, None)]);
    project
}

/// A project that says parameter cell 0 of the function reaches `bytes` bytes, and cell 0 of the function it calls `theirs`.
fn reaching(bytes: u32, theirs: u32) -> Project {
    let reach = |bytes: u32| {
        let cell = Reach {
            bytes,
            ..Reach::default()
        };
        BTreeMap::from([(0, cell)])
    };
    let mut project = Project::default();
    project.reach.insert(own(), reach(bytes));
    project
        .reach
        .insert(FunctionKey::new(PROGRAM, CALLED), reach(theirs));
    project
}

#[test]
fn an_access_past_the_reach_the_project_gives_a_parameter_is_caught() {
    let project = reaching(8, 8);
    let within = straight(1, vec![store(StoreKind::I32, p(0), 4, int(1))], int(0));
    assert_eq!(denied(&within, &project), None);
    let past = straight(1, vec![store(StoreKind::I32, p(0), 8, int(1))], int(0));
    assert_eq!(denied(&past, &project).as_deref(), Some("reach"));
    let load = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(p(0)),
        offset: 8,
    };
    assert_eq!(
        denied(&straight(1, vec![tally(load)], int(0)), &project).as_deref(),
        Some("reach")
    );
    // Unbounded, the reach says nothing to hold.
    let unbounded = reaching(UNBOUNDED, 8);
    assert_eq!(denied(&past, &unbounded), None);
}

#[test]
fn a_bool_field_of_four_bytes_written_with_more_than_a_truth_is_caught() {
    let mut project = with_a_bool_field();
    if let Some(fields) = project.fields.get_mut(&key(HOLDER)) {
        for field in fields.iter_mut() {
            field.bytes = 4;
        }
    }
    // The upper bytes of the field are the field's: a truth is 0 or 1 in all four.
    let high = straight(
        1,
        vec![store(StoreKind::I32, p(0), 0x10, int(0x100))],
        int(0),
    );
    assert_eq!(denied(&high, &project).as_deref(), Some("bool field"));
    let one = straight(1, vec![store(StoreKind::I32, p(0), 0x10, int(1))], int(0));
    assert_eq!(denied(&one, &project), None);
    // A byte written alone is held for itself.
    let low = straight(1, vec![store(StoreKind::U8, p(0), 0x10, int(1))], int(0));
    assert_eq!(denied(&low, &project), None);
}

/// A project whose signature of the function states its one parameter of `kind`.
fn stating(kind: Kind) -> Project {
    let mut project = Project::default();
    let signature = Signature {
        params: vec![Param { kind, cells: 1 }],
        returns: 1,
        result: Kind::Unknown,
    };
    project.signatures.insert(own(), signature);
    project
}

/// What [`read_high`] finds of `f` under `project`, over [`RUNS`] seeds.
fn read_for_more(f: &cfg::Function, project: &Project) -> bool {
    let singles = BTreeSet::new();
    let was: Vec<(Input, Run)> = (0..RUNS)
        .map(|seed| {
            let input = Input::of(seed);
            let run = run_on(f, &input, &[], Limits::DEFAULT, project, &singles);
            (input, run)
        })
        .collect();
    read_high(f, &was, Limits::DEFAULT, project, &singles).is_some()
}

#[test]
fn a_parameter_stated_32_bits_whose_upper_half_the_function_reads_is_found() {
    let int32 = stating(Kind::I32);
    // Returned whole, all of its bits are the result.
    assert!(read_for_more(&straight(1, vec![], p(0)), &int32));
    // Read as 32 bits and handed to a callee, its low half is all that is read here.
    let low = Expr::cast(Scalar::I32, p(0));
    let narrowed = straight(1, vec![tally(low.clone())], int(0));
    assert!(!read_for_more(&narrowed, &int32));
    assert!(!read_for_more(
        &straight(1, vec![tally(p(0))], int(0)),
        &int32
    ));
    // Stored whole, it is read whole.
    let global = Var::Global {
        program: PROGRAM,
        offset: 0x20,
        statics: false,
    };
    let kept = Stmt::Assign {
        target: global,
        value: p(0),
    };
    assert!(read_for_more(&straight(1, vec![kept], int(0)), &int32));
    // A float is held as an int is; a parameter every caller is proved to widen is not held.
    assert!(read_for_more(
        &straight(1, vec![], p(0)),
        &stating(Kind::F32)
    ));
    let mut widened = int32.clone();
    widened.widened.insert(own(), BTreeSet::from([0]));
    assert!(!read_for_more(&straight(1, vec![], p(0)), &widened));
    // Of no stated kind, nothing is held.
    assert!(!read_for_more(
        &straight(1, vec![], p(0)),
        &stating(Kind::Unknown)
    ));
    assert!(!read_for_more(&straight(1, vec![], low), &int32));
}

#[test]
fn a_cell_of_another_kind_handed_to_a_parameter_the_calls_type_a_plain_kind_is_caught() {
    let mut project = Project::default();
    let param = Param {
        kind: Kind::U32,
        cells: 1,
    };
    let signature = Signature {
        params: vec![param],
        returns: 0,
        result: Kind::Unknown,
    };
    let callee = FunctionKey::new(PROGRAM, CALLED);
    project.signatures.insert(callee, signature);
    project.handed.insert(callee, BTreeSet::from([0]));
    let names = Names::default();
    let checked = |f: &cfg::Function, project: &Project| {
        let cx = Context::new(&names, project, Options::baseline());
        check_blocks(f, &cx, Limits::DEFAULT)
    };
    // A parameter of the caller's own is any cell; a `uint` read of it is one widened so.
    let any = straight(1, vec![called(vec![p(0)])], int(0));
    let held = straight(1, vec![called(vec![Expr::cast(Scalar::U32, p(0))])], int(0));
    let why = checked(&any, &project).expect_err("a cell of any bits is no uint");
    assert!(why.starts_with("signature"), "{why}");
    assert!(checked(&held, &project).is_ok());
    // A kind only a natives list states proves nothing a run holds.
    let mut stated = project.clone();
    stated.stated.cells.insert(callee, BTreeSet::from([0]));
    assert!(checked(&any, &stated).is_ok());
}
