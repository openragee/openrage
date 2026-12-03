use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
use crate::gta6::script::class::Role;
use crate::gta6::script::ir::{
    Callee, Const, Expr, FunctionKey, Head, Kind, Returns, Scalar, Stmt, TypeKey, Var, VmType,
};
use crate::gta6::script::names::Names;
use crate::gta6::script::project::{FieldFacts, Member, Project, TypeFacts};
use crate::gta6::script::{Context, Options, Pass, Stats};
use std::collections::BTreeMap;

/// The program the tests' functions belong to.
const PROGRAM: u32 = 0x1122_3344;
/// The names of two script types: `THING` is `TypeKey(0xAA)`, `OTHER` is `TypeKey(0xBB)`.
const THING: &str = "type_00000000000000AA";
const OTHER: &str = "type_00000000000000BB";

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn set(n: u32, value: Expr) -> Stmt {
    Stmt::Assign {
        target: Var::Local(n),
        value,
    }
}

fn load(addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(addr),
        offset,
    }
}

fn object(name: &str) -> Kind {
    Kind::Object(name.to_owned())
}

/// A call of a function of the program of which nothing is known.
fn unknown() -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args: Vec::new(),
        returns: None,
    }
}

/// A call through slot `slot` of the type named `ty`.
fn virtual_call(ty: &str, slot: u32, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Virtual {
            class: ty.to_owned(),
            method: format!("Method_{slot}"),
            ty: ty.to_owned(),
            slot,
        },
        args,
        returns: Some(returns),
    }
}

/// `array_get_u64(array, index)`.
fn element(array: Expr, index: Expr) -> Expr {
    Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_u64".to_owned(),
            ty: None,
            wrapper: Some("array_get_u64".to_owned()),
        },
        args: vec![array, index],
        returns: Some(1),
    }
}

/// `new T[2]`, of objects where `flags` say so and of values held in place otherwise.
fn array(name: &str, flags: u32) -> Expr {
    Expr::NewArray {
        ty: VmType {
            name: name.to_owned(),
            byte_size: 8,
            id: 3,
            flags,
        },
        len: Box::new(int(2)),
        wrapper: String::new(),
    }
}

/// `new T()`.
fn made(name: &str) -> Expr {
    Expr::NewObject(VmType {
        name: name.to_owned(),
        byte_size: 32,
        id: 7,
        flags: 0,
    })
}

/// A function at offset 0 of the tests' program, of one block that holds `stmts`.
fn function(stmts: Vec<Stmt>) -> Function {
    let head = Head {
        value_types: Default::default(),
        program: PROGRAM,
        at: 0,
        name: "func_000000".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 8,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    Function {
        head,
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

/// `stmts` typed under `options` with `project` at hand.
fn typed_with(stmts: Vec<Stmt>, project: &Project, options: Options) -> Function {
    let mut f = function(stmts);
    let names = Names::default();
    super::super::run_in(
        &mut f,
        &Context::new(&names, project, options),
        &mut Stats::default(),
    );
    f
}

/// `stmts` typed with `kinds` and `signs` on.
fn typed(stmts: Vec<Stmt>, project: &Project) -> Function {
    let options = Options::baseline().with(Pass::Kinds).with(Pass::Signs);
    typed_with(stmts, project, options)
}

fn kind_of(f: &Function, var: Var) -> Kind {
    (f.head.vars.get(&var)).map_or(Kind::Unknown, |info| info.kind.clone())
}

/// A project that holds `THING` as an object type whose field at 0x18 refers to an `OTHER`, and the tests' function as a member of `THING` under `member`.
fn with_member(flags: u32, member: Option<bool>) -> Project {
    let mut project = Project::default();
    let facts = TypeFacts {
        flags,
        byte_size: 32,
        ..TypeFacts::default()
    };
    project.types.insert(TypeKey(0xAA), facts);
    let field = FieldFacts {
        offset: 0x18,
        bytes: 8,
        kind: object(OTHER),
    };
    project.fields.insert(TypeKey(0xAA), vec![field]);
    if let Some(is_static) = member {
        let member = Member {
            owner: TypeKey(0xAA),
            role: Role::Method,
            is_static,
            slot: None,
        };
        project.members.insert(FunctionKey::new(PROGRAM, 0), member);
    }
    project
}

#[test]
fn a_virtual_calls_integer_result_is_widened_as_its_line_proves_and_never_on_a_lists_word() {
    let slot = FunctionKey::new(PROGRAM, 0x200);
    let read = || {
        vec![set(
            0,
            Expr::cast(Scalar::I32, virtual_call(THING, 3, vec![param(1)], 1)),
        )]
    };
    let mut project = with_member(0, None);
    if let Some(facts) = project.types.get_mut(&TypeKey(0xAA)) {
        facts.slots.insert(3, slot);
    }
    project.slot_results.insert(slot, Kind::I32);
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Interproc);
    let f = typed_with(read(), &project, options);
    assert_eq!(
        f.cfg.blocks[0].stmts,
        [set(0, virtual_call(THING, 3, vec![param(1)], 1))]
    );
    // The kind a natives list states of what the line hands back says nothing of the cell above it.
    project.stated.slots.insert(slot);
    let f = typed_with(read(), &project, options);
    assert_eq!(f.cfg.blocks[0].stmts, read());
}

/// A call of the function at `at` of the tests' program.
fn direct(at: u32, args: Vec<Expr>) -> Stmt {
    Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(0),
    })
}

/// `project` with the function at `at` of the tests' program a member of the type `owner`.
fn member_at(mut project: Project, at: u32, owner: TypeKey, is_static: bool) -> Project {
    let member = Member {
        owner,
        role: Role::Method,
        is_static,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(PROGRAM, at), member);
    project
}

#[test]
fn calls_made_on_a_value_as_a_type_and_as_its_base_make_it_an_object_of_the_derived_one() {
    let stmts = || {
        vec![
            set(0, unknown()),
            Stmt::Eval(virtual_call(THING, 3, vec![local(0)], 0)),
            direct(0x300, vec![local(0)]),
        ]
    };
    let mut project = member_at(with_member(0, None), 0x300, TypeKey(0xBB), false);
    let derived = TypeFacts {
        base: Some(TypeKey(0xAA)),
        ..TypeFacts::default()
    };
    project.types.insert(TypeKey(0xBB), derived);
    let f = typed(stmts(), &project);
    assert_eq!(kind_of(&f, Var::Local(0)), object(OTHER));

    // Of two types neither of which derives from the other, the value is a managed reference of no
    // concrete class (`System.Object`), unless it is also raw-dereferenced as a pointer.
    project.types.insert(TypeKey(0xBB), TypeFacts::default());
    let f = typed(stmts(), &project);
    assert_eq!(kind_of(&f, Var::Local(0)), object("System.Object"));

    let mut raw_stmts = stmts();
    raw_stmts.push(set(1, load(local(0), 0)));
    let f = typed(raw_stmts, &project);
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Pointer);
}

#[test]
fn an_element_read_from_an_array_of_references_refers_to_what_the_array_holds() {
    let mut project = with_member(0, None);
    let held = FieldFacts {
        offset: 0x20,
        bytes: 8,
        kind: Kind::Array(Box::new(object(OTHER))),
    };
    if let Some(fields) = project.fields.get_mut(&TypeKey(0xAA)) {
        fields.push(held);
    }
    let stmts = vec![
        set(0, array(THING, 0)),
        set(1, element(local(0), int(0))),
        // Arrays of two types: an element of neither.
        set(2, array(THING, 0)),
        set(2, array(OTHER, 0)),
        set(3, element(local(2), int(0))),
        // Values held in place are no references.
        set(4, array(OTHER, 0x08)),
        set(5, element(local(4), int(0))),
        // An array a field of a typed object holds.
        set(6, made(THING)),
        set(7, element(load(local(6), 0x20), int(1))),
    ];
    let f = typed(stmts.clone(), &project);
    assert_eq!(kind_of(&f, Var::Local(1)), object(THING));
    assert_eq!(kind_of(&f, Var::Local(3)), Kind::Unknown);
    assert_eq!(kind_of(&f, Var::Local(5)), Kind::Unknown);
    assert_eq!(kind_of(&f, Var::Local(7)), object(OTHER));

    // With `kinds` off an array is a pointer, and its element nothing.
    let off = typed_with(stmts, &project, Options::baseline());
    assert_eq!(kind_of(&off, Var::Local(1)), Kind::Unknown);
    assert_eq!(kind_of(&off, Var::Local(7)), Kind::Unknown);
}

#[test]
fn a_parameter_copied_to_what_a_virtual_call_is_made_on_takes_no_likely_int() {
    let mut project = with_member(0, None);
    let own = FunctionKey::new(PROGRAM, 0);
    project
        .widened
        .insert(own, std::collections::BTreeSet::from([1, 2]));
    let stmts = vec![
        set(0, param(1)),
        Stmt::Eval(virtual_call(THING, 3, vec![local(0), int(1)], 0)),
        direct(0x300, vec![param(2)]),
    ];
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Interproc)
        .with(Pass::WidenedInts);
    let mut f = function(stmts);
    f.head.params = 3;
    let names = Names::default();
    super::super::run_in(
        &mut f,
        &Context::new(&names, &project, options),
        &mut Stats::default(),
    );
    // The local a call is made on is an object, which an `int` copied to it would undo.
    assert_eq!(kind_of(&f, Var::Local(0)), object(THING));
    assert_ne!(kind_of(&f, Var::Param(1)), Kind::I32);
    // The other parameter, handed on whole, keeps its likely reading.
    assert_eq!(kind_of(&f, Var::Param(2)), Kind::I32);
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}
