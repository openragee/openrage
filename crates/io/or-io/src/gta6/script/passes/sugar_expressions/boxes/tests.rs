use super::*;
use crate::gta6::script::ir::{Const, VarInfo, Width};
use crate::gta6::script::project::{Param, Signature};

/// An enum of a script, of four bytes and no constant below zero.
const ENUM: &str = "type_1111222233334444";

/// An enum of a script, of one byte.
const SMALL: &str = "type_99990000AAAABBBB";

/// A struct of a script.
const STRUCT_TYPE: &str = "type_5555666677778888";

fn int(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn boxed_as(ty: &str, value: Expr) -> Expr {
    Expr::Call {
        callee: Callee::Intrinsic {
            name: format!("box<{ty}>"),
            ty: None,
            wrapper: Some(format!("box_{ty}_")),
        },
        args: vec![value],
        returns: Some(1),
    }
}

/// The box read as the conversion it is.
fn converted(ty: &str, value: Expr) -> Expr {
    Expr::sugar(ExprSugar::Convert, boxed_as(ty, value))
}

fn called(callee: Callee, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee,
        args,
        returns: Some(1),
    }
}

fn own(at: u32) -> Callee {
    Callee::Local {
        at,
        name: format!("func_{at:06X}"),
    }
}

fn types() -> Project {
    let mut project = Project::default();
    let facts = |flags: u32, byte_size: u32| TypeFacts {
        flags,
        byte_size,
        constants: vec![1, 2],
        ..TypeFacts::default()
    };
    let key = |name: &str| TypeKey::of_name(name).unwrap_or(TypeKey(0));
    project.types.insert(key(ENUM), facts(0x08, 4));
    project.types.insert(key(SMALL), facts(0x08, 1));
    project.types.insert(key(STRUCT_TYPE), facts(0x04, 16));
    // The function the tests call takes two objects.
    let object = Param {
        kind: Kind::Object("System.Object".to_owned()),
        cells: 1,
    };
    let signature = Signature {
        params: vec![object; 2],
        ..Signature::default()
    };
    project
        .signatures
        .insert(FunctionKey::new(1, 0x200), signature);
    project
}

/// A function of one cell's result whose local 0 is a float, local 1 the struct and local 2 a truth.
fn frame(returns: Returns) -> Head {
    let info = |width: Width, kind: Kind| VarInfo {
        width,
        kind,
        name: None,
        single: false,
    };
    let kinds = [
        (Var::Local(0), info(Width::Cell, Kind::F32)),
        (
            Var::Local(1),
            info(
                Width::Cells,
                Kind::Value {
                    ty: STRUCT_TYPE.to_owned(),
                    cells: 2,
                },
            ),
        ),
        (Var::Local(2), info(Width::Cell, Kind::Bool)),
    ];
    Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns,
        params: 2,
        locals: 8,
        vars: kinds.into_iter().collect(),
        incomplete: None,
    }
}

/// A list that names two builtins, by indices no program states, as the runtime's `int` and `float`.
fn listed() -> Names {
    let mut names = Names::default();
    names.types.insert(0x8000_0ABC, "System.Int32".to_owned());
    names.types.insert(0x8000_0ABD, "System.Single".to_owned());
    names
}

fn read_in(head: &Head, body: Vec<Stmt>, project: &Project) -> Vec<Stmt> {
    read_listed(head, body, project, &listed())
}

fn read_listed(head: &Head, body: Vec<Stmt>, project: &Project, names: &Names) -> Vec<Stmt> {
    let mut body = body;
    run(&mut body, head, project, names);
    body
}

/// What the evaluation of `value` reads as, in a function that returns one cell.
fn read(value: Expr, project: &Project) -> Expr {
    let body = vec![Stmt::Simple(ir::Stmt::Eval(value))];
    match read_in(&frame(Returns::Cell), body, project).pop() {
        Some(Stmt::Simple(ir::Stmt::Eval(value))) => value,
        other => panic!("the statement stays an evaluation: {other:?}"),
    }
}

#[test]
fn a_box_is_read_as_a_conversion_only_where_the_conversion_keeps_what_the_box_copies() {
    let project = types();
    let ours = |value: Expr| called(own(0x200), vec![value]);
    let reads = |ty: &str, value: Expr| {
        let found = read(ours(boxed_as(ty, value.clone())), &project);
        found == ours(converted(ty, value))
    };
    assert!(reads(ENUM, local(3)));
    assert!(reads("System.Boolean", local(2)));
    assert!(reads(STRUCT_TYPE, local(1)));
    let stays = [
        ("a float made an enum by its value", ENUM, local(0)),
        ("a float of the runtime", "System.Single", local(3)),
        ("a constant written with its sign", ENUM, int(-1)),
        ("a number made a truth", "System.Boolean", int(1)),
        (
            "a struct of a variable of no such type",
            STRUCT_TYPE,
            local(3),
        ),
        (
            "a global, whose kind the function does not state",
            ENUM,
            Expr::Var(Var::Global {
                program: 1,
                offset: 8,
                statics: false,
            }),
        ),
        (
            "a type the project does not hold",
            "type_0F0F0F0F0F0F0F0F",
            local(3),
        ),
    ];
    for (why, ty, value) in stays {
        assert!(!reads(ty, value), "{why}");
    }
}
