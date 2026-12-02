use super::*;
use crate::gta6::script::cfg;
use crate::gta6::script::ir::{BinOp, Callee, Const, Kind, Returns, Scalar, VarInfo};
use crate::gta6::script::passes::sugar_statements::{rewrite, Found};
use crate::gta6::script::project::reach::Reach;
use crate::gta6::script::project::{Member, TypeFacts};
use crate::gta6::script::{Context, Names, Options};
use std::collections::BTreeMap;

// Made up: the program, a value type's hash, and the offsets of the functions the loops call.
const PROGRAM: u32 = 1;
const ENUMERATOR: TypeKey = TypeKey(0x1357_9BDF_2468_ACE0);
const MAKE: u32 = 0x300;
const ADVANCE: u32 = 0x310;
const CURRENT: u32 = 0x320;
const OTHER_MAKE: u32 = 0x330;
const HANDS: u32 = 0x340;
/// A function the project says nothing of.
const UNKNOWN: u32 = 0x500;

const MADE: Var = Var::Value { at: 0x40, index: 0 };

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(PROGRAM, at)
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn address(var: Var) -> Expr {
    Expr::AddrOf { var, cell: 0 }
}

fn call(at: u32, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(returns),
    }
}

fn assign(target: Var, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target, value })
}

fn eval(e: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(e))
}

/// `v = default; make(&v, p0, 0); local_<e> = v;`.
fn setup(make: u32, made: Var, e: u32) -> Vec<Stmt> {
    let args = vec![address(made), Expr::Var(Var::Param(0)), int(0)];
    vec![
        assign(made, Expr::ZeroSlots(3)),
        eval(call(make, args, 0)),
        assign(Var::Local(e), Expr::Var(made)),
    ]
}

/// `(uint)advance(&local_<e>) != 0`.
fn advanced(e: u32) -> Expr {
    let advance = call(ADVANCE, vec![address(Var::Local(e))], 1);
    Expr::binary(BinOp::Ne, Expr::cast(Scalar::U32, advance), int(0))
}

/// `local_<x> = local_<e>.f_10;`.
fn field(e: u32, x: u32) -> Stmt {
    let load = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(address(Var::Local(e))),
        offset: 0x10,
    };
    assign(Var::Local(x), load)
}

/// A use of `local_<x>` by a function the project says nothing of.
fn touch(x: u32) -> Stmt {
    eval(call(UNKNOWN, vec![local(x)], 0))
}

fn looped(e: u32, item: Stmt, rest: Vec<Stmt>) -> Stmt {
    let mut body = vec![item];
    body.extend(rest);
    Stmt::While {
        cond: advanced(e),
        body,
    }
}

/// The whole expansion over `local_<e>`, its item `local_<x>` used once.
fn site(make: u32, made: Var, e: u32, x: u32) -> Vec<Stmt> {
    let mut stmts = setup(make, made, e);
    stmts.push(looped(e, field(e, x), vec![touch(x)]));
    stmts
}

fn reach(bytes: u32, mode: Mode) -> Reach {
    Reach {
        bytes,
        mode: Some(mode),
        dies: true,
        ..Reach::default()
    }
}

/// A project that proves the advance and the getter methods of a value type of three cells, and states the reach of each function.
fn project() -> Project {
    let mut project = Project::default();
    let value = TypeFacts {
        flags: 0x04,
        ..TypeFacts::default()
    };
    project.types.insert(ENUMERATOR, value);
    for at in [ADVANCE, CURRENT] {
        let member = Member {
            owner: ENUMERATOR,
            role: Role::Method,
            is_static: false,
            slot: Some(6),
        };
        project.members.insert(key(at), member);
    }
    let facts = [
        (MAKE, 0x18, Mode::Out),
        (OTHER_MAKE, 0x18, Mode::Out),
        (ADVANCE, 0x18, Mode::Ref),
        (CURRENT, 0x18, Mode::In),
        (HANDS, 0x08, Mode::Ref),
    ];
    for (at, bytes, mode) in facts {
        let held = BTreeMap::from([(0, reach(bytes, mode))]);
        project.reach.insert(key(at), held);
    }
    project
}

/// What the pass makes of `body` where `local_0` and `local_5` are values of three cells.
fn read_with(body: Vec<Stmt>, project: &Project, options: Options) -> (Vec<Stmt>, Found) {
    read_beside(body, project, options, &[])
}

/// [`read_with`] where each `(n, cells)` also makes `local_n` a value of that many cells.
fn read_beside(
    body: Vec<Stmt>,
    project: &Project,
    options: Options,
    beside: &[(u32, u32)],
) -> (Vec<Stmt>, Found) {
    let wide = |cells: u32| VarInfo {
        width: Width::Cells,
        kind: Kind::Aggregate(cells),
        name: None,
        single: false,
    };
    let mut vars = BTreeMap::from([(Var::Local(0), wide(3)), (Var::Local(5), wide(3))]);
    vars.extend(
        beside
            .iter()
            .map(|(n, cells)| (Var::Local(*n), wide(*cells))),
    );
    let mut f = tree::Function {
        head: Head {
            value_types: Default::default(),
            program: PROGRAM,
            at: 0x10,
            name: "func_000010".to_owned(),
            returns: Returns::Cell,
            params: 1,
            locals: 16,
            vars,
            incomplete: None,
        },
        body,
    };
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    let found = rewrite(&mut f, &cx);
    (f.body, found)
}

fn read(body: Vec<Stmt>) -> (Vec<Stmt>, Found) {
    read_with(body, &project(), Options::default())
}

#[test]
fn a_value_made_copied_advanced_in_place_and_read_first_is_a_foreach() {
    let was = site(MAKE, MADE, 0, 3);
    let (is, found) = read(was.clone());
    let one = Found {
        held: 1,
        ..Found::default()
    };
    assert_eq!(found, one);
    let [Stmt::Sugar(made)] = is.as_slice() else {
        panic!("{is:?}")
    };
    let Sugar::Foreach {
        setup: held,
        cond,
        item,
        body,
        step,
        after,
    } = &**made
    else {
        panic!("{made:?}")
    };
    let simples: Vec<Stmt> = held.iter().cloned().map(Stmt::Simple).collect();
    assert_eq!(simples, setup(MAKE, MADE, 0));
    assert_eq!(cond, &advanced(0));
    assert_eq!(Stmt::Simple((**item).clone()), field(0, 3));
    assert_eq!(body, &vec![touch(3)]);
    assert!(step.is_none() && after.is_empty());
    // The way back: the blocks of the loop it was read from.
    assert_eq!(cfg::lower_body(is), cfg::lower_body(was));
}

#[test]
fn an_enumerator_of_a_type_with_interfaces_is_a_foreach_that_disposes_of_nothing() {
    // ⚠ C# would dispose of a disposable enumerator; the code does not, and the header says so.
    let mut project = project();
    if let Some(t) = project.types.get_mut(&ENUMERATOR) {
        t.interfaces
            .push(crate::gta6::script::ir::TypeKey(0x8000_0001));
    }
    let (is, found) = read_with(site(MAKE, MADE, 0, 3), &project, Options::default());
    assert_eq!(found.held, 1, "{is:?}");
    assert!(matches!(is.as_slice(), [Stmt::Sugar(_)]), "{is:?}");
}

#[test]
fn a_pair_the_project_does_not_prove_stays_a_loop() {
    let unchanged = |project: &Project, why: &str| {
        let was = site(MAKE, MADE, 0, 3);
        let (is, found) = read_with(was.clone(), project, Options::default());
        assert_eq!(is, was, "{why}");
        assert_eq!((found.held, found.refused), (0, 1), "{why}");
    };
    unchanged(Project::empty(), "the project holds nothing");
    type Change = Box<dyn Fn(&mut Project)>;
    let changes: Vec<(&str, Change)> = vec![
        (
            "the advance takes no receiver",
            Box::new(|p: &mut Project| {
                if let Some(m) = p.members.get_mut(&key(ADVANCE)) {
                    m.is_static = true;
                }
            }),
        ),
        (
            "the advance fills no slot",
            Box::new(|p: &mut Project| {
                if let Some(m) = p.members.get_mut(&key(ADVANCE)) {
                    m.slot = None;
                }
            }),
        ),
        (
            "the type is no value type",
            Box::new(|p: &mut Project| {
                if let Some(t) = p.types.get_mut(&ENUMERATOR) {
                    t.flags = 0;
                }
            }),
        ),
        (
            "the advance may reach past the enumerator",
            Box::new(|p: &mut Project| {
                p.reach
                    .insert(key(ADVANCE), BTreeMap::from([(0, reach(0x20, Mode::Ref))]));
            }),
        ),
        (
            "the advance keeps the address",
            Box::new(|p: &mut Project| {
                let kept = Reach {
                    dies: false,
                    ..reach(0x18, Mode::Ref)
                };
                p.reach.insert(key(ADVANCE), BTreeMap::from([(0, kept)]));
            }),
        ),
        (
            "the advance only reads the enumerator",
            Box::new(|p: &mut Project| {
                p.reach
                    .insert(key(ADVANCE), BTreeMap::from([(0, reach(0x18, Mode::In))]));
            }),
        ),
        (
            "the make reads what it is handed",
            Box::new(|p: &mut Project| {
                p.reach
                    .insert(key(MAKE), BTreeMap::from([(0, reach(0x18, Mode::Ref))]));
            }),
        ),
        (
            "the enumerator's type is not in the project",
            Box::new(|p: &mut Project| {
                p.types.remove(&ENUMERATOR);
            }),
        ),
        (
            "the make's reach is not known",
            Box::new(|p: &mut Project| {
                p.reach.remove(&key(MAKE));
            }),
        ),
    ];
    for (why, change) in changes {
        let mut project = project();
        change(&mut project);
        unchanged(&project, why);
    }
}

#[test]
fn an_enumerator_or_a_value_named_anywhere_else_stays_a_loop() {
    let cases: Vec<(&str, Vec<Stmt>, Vec<Stmt>)> = vec![
        (
            "the enumerator is read after the loop",
            Vec::new(),
            vec![touch(0)],
        ),
        (
            "the enumerator's address is handed on after the loop",
            Vec::new(),
            vec![eval(call(UNKNOWN, vec![address(Var::Local(0))], 0))],
        ),
        (
            "a later cell of the enumerator is assigned",
            Vec::new(),
            vec![assign(Var::Local(1), int(2))],
        ),
        (
            "the value made is read again",
            Vec::new(),
            vec![eval(call(UNKNOWN, vec![Expr::Var(MADE)], 0))],
        ),
        (
            "an address below the enumerator is handed to what reaches without bound",
            vec![eval(call(UNKNOWN, vec![address(Var::Param(0))], 0))],
            Vec::new(),
        ),
    ];
    for (why, before, after) in cases {
        let mut was = before;
        was.extend(site(MAKE, MADE, 0, 3));
        was.extend(after);
        let (is, found) = read(was.clone());
        assert_eq!(is, was, "{why}");
        assert_eq!((found.held, found.refused), (0, 1), "{why}");
    }
}
