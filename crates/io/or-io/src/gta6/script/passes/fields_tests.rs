use super::*;
use crate::gta6::script::ir::{Head, Kind, Returns, Scalar, StoreKind, VarInfo, VmType};
use crate::gta6::script::project::{FieldFacts, TypeFacts};
use crate::gta6::script::{Names, Options};

const PROGRAM: u32 = 0x1122_3344;
const AT: u32 = 0x40;
const MADE: TypeKey = TypeKey(0x0123_4567_89AB_CDEF);
const BASE: TypeKey = TypeKey(0x0FED_CBA9_8765_4321);

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn set(target: Var, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(ir::Stmt::Assign { target, value })
}

fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
    }
}

/// An object of the type `MADE`.
fn made() -> Expr {
    Expr::NewObject(VmType {
        name: MADE.to_string(),
        byte_size: 24,
        id: 7,
        flags: 0x22,
    })
}

fn function(body: Vec<tree::Stmt>) -> tree::Function {
    let head = Head {
        value_types: Default::default(),
        program: PROGRAM,
        at: AT,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 4,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    tree::Function { head, body }
}

fn field(offset: u32, bytes: u32) -> FieldFacts {
    FieldFacts {
        offset,
        bytes,
        kind: Kind::Unknown,
    }
}

/// `MADE`, of four bytes at 0x10, on `BASE`, of eight bytes at 8.
fn project() -> Project {
    let mut project = Project::default();
    let derived = TypeFacts {
        byte_size: 24,
        base: Some(BASE),
        ..TypeFacts::default()
    };
    let base = TypeFacts {
        byte_size: 8,
        ..TypeFacts::default()
    };
    project.types.insert(MADE, derived);
    project.types.insert(BASE, base);
    project.fields.insert(MADE, vec![field(0x10, 4)]);
    project.fields.insert(BASE, vec![field(8, 8)]);
    project
}

fn read(mut f: tree::Function, project: &Project, options: Options) -> tree::Function {
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    run(&mut f, &cx, &mut Stats::default());
    f
}

fn of(owner: TypeKey, load: Expr) -> Expr {
    Expr::sugar(ExprSugar::Field { owner }, load)
}

#[test]
fn a_variable_that_may_hold_anything_else_is_no_base() {
    let project = project();
    let reads = || {
        vec![
            set(Var::Local(1), made()),
            set(Var::Local(2), load(Scalar::I32, local(1), 0x10)),
        ]
    };
    let done = read(function(reads()), &project, Options::default());
    assert_ne!(done.body, reads());

    // Given a parameter as well.
    let mut also = reads();
    also.push(set(Var::Local(1), param(1)));
    let done = read(function(also.clone()), &project, Options::default());
    assert_eq!(done.body, also);
    // A local at or after one whose address is taken.
    let mut reached = reads();
    let lower = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    reached.push(set(Var::Local(3), lower));
    let done = read(function(reached.clone()), &project, Options::default());
    assert_eq!(done.body, reached);
    // Two widths seen at the offset, in a project nothing has settled.
    let mut unsettled = project.clone();
    unsettled
        .fields
        .insert(MADE, vec![field(0x10, 4), field(0x10, 8)]);
    let done = read(function(reads()), &unsettled, Options::default());
    assert_eq!(done.body, reads());
}

#[test]
fn an_address_used_only_to_reach_its_own_cell_reaches_no_local_after_it() {
    let mut f = function(vec![
        tree::Stmt::Simple(ir::Stmt::ZeroBytes {
            addr: Expr::AddrOf {
                var: Var::Local(0),
                cell: 0,
            },
            bytes: 4,
        }),
        set(Var::Local(1), made()),
        set(Var::Local(2), load(Scalar::I32, local(1), 0x10)),
    ]);
    let project = project();
    let done = read(f.clone(), &project, Options::default());
    let wanted = set(Var::Local(2), of(MADE, load(Scalar::I32, local(1), 0x10)));
    assert_eq!(done.body[2], wanted);
    // An address handed on may reach every local after it.
    f.body[0] = tree::Stmt::Simple(ir::Stmt::Eval(Expr::Call {
        callee: ir::Callee::Local {
            at: 0x80,
            name: "func_000080".to_owned(),
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(0),
            cell: 0,
        }],
        returns: Some(0),
    }));
    let done = read(f.clone(), &project, Options::default());
    assert_eq!(done.body, f.body);
    // A local written through its own address holds what was stored, whatever was assigned.
    let stored = ir::Stmt::Store {
        kind: StoreKind::U64,
        addr: Expr::AddrOf {
            var: Var::Local(1),
            cell: 0,
        },
        offset: 0,
        value: param(0),
    };
    let body = vec![
        set(Var::Local(1), made()),
        tree::Stmt::Simple(stored),
        set(Var::Local(2), load(Scalar::I32, local(1), 0x10)),
    ];
    let f = function(body);
    assert_eq!(read(f.clone(), &project, Options::default()).body, f.body);
}

#[test]
fn a_parameter_only_the_projects_signature_types_is_no_base() {
    use crate::gta6::script::project::{Param, Signature};
    let one = |kind: Kind| Param { kind, cells: 1 };
    let mut project = project();
    let signature = Signature {
        params: vec![one(Kind::Object(MADE.to_string())), one(Kind::Unknown)],
        returns: 0,
        result: Kind::Unknown,
    };
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, AT), signature);
    // ⚠ What a call passes is a kind the kinds pass weighs with the function's own code, and
    // leaves a reference of no type where that code argues otherwise: the head's kind is the
    // proof, never the signature's alone.
    let reads = || vec![set(Var::Local(0), load(Scalar::I32, param(0), 0x10))];
    for kind in [Kind::Unknown, Kind::Pointer] {
        let mut f = function(reads());
        let mut info = VarInfo::new(ir::Width::Cell);
        info.kind = kind;
        f.head.vars.insert(Var::Param(0), info);
        assert_eq!(read(f, &project, Options::default()).body, reads());
    }
    assert_eq!(
        read(function(reads()), &project, Options::default()).body,
        reads()
    );
}
