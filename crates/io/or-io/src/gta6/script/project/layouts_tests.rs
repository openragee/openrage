use super::*;
use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
use crate::gta6::script::ir::{Const, Returns, VmType, Width};

const PROGRAM: u32 = 0x1122_3344;
const MADE: TypeKey = TypeKey(0x0123_4567_89AB_CDEF);
const BASE: TypeKey = TypeKey(0x0FED_CBA9_8765_4321);

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn set(target: Var, value: Expr) -> Stmt {
    Stmt::Assign { target, value }
}

fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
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

/// An object of the type `MADE`, of 32 bytes after its header.
fn made() -> Expr {
    Expr::NewObject(VmType {
        name: MADE.to_string(),
        byte_size: 32,
        id: 7,
        flags: 0x22,
    })
}

/// A function of one block at `at`, of two parameters and four locals.
fn function(at: u32, stmts: Vec<Stmt>) -> Function {
    let head = Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns: Returns::Void,
        params: 2,
        locals: 4,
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

fn field(offset: u32, bytes: u32, kind: Kind) -> FieldFacts {
    FieldFacts {
        offset,
        bytes,
        kind,
    }
}

/// The settled fields of what `functions` show, each function read as a part of its own.
fn settled(functions: &[Function]) -> Project {
    let mut project = Project::default();
    for f in functions {
        let mut part = Project::default();
        of_function(&mut part, f);
        absorb(&mut project, &mut part);
    }
    settle(&mut project);
    project
}

#[test]
fn the_accesses_of_an_object_a_function_makes_are_its_types_fields() {
    let receiver = Callee::Virtual {
        class: "type_00000000000000AA".to_owned(),
        method: "Method_4".to_owned(),
        ty: "type_00000000000000AA".to_owned(),
        slot: 4,
    };
    let through = Expr::Call {
        callee: receiver,
        args: vec![load(Scalar::U64, local(0), 0x20)],
        returns: Some(0),
    };
    let body = || {
        vec![
            set(Var::Local(0), made()),
            store(StoreKind::I32, local(0), 8, int(3)),
            store(StoreKind::Ref, local(0), 0x10, param(1)),
            set(Var::Local(1), load(Scalar::F32, local(0), 0x18)),
            Stmt::Eval(through.clone()),
            // The header is no field.
            set(Var::Local(2), load(Scalar::U64, local(0), 0)),
        ]
    };
    let project = settled(&[function(0x40, body())]);
    let fields = vec![
        field(8, 4, Kind::Unknown),
        field(0x10, 8, Kind::Pointer),
        field(0x18, 4, Kind::F32),
        field(0x20, 8, Kind::Pointer),
    ];
    assert_eq!(project.fields, BTreeMap::from([(MADE, fields)]));

    // A variable that is also given something else holds no object of a known type.
    let mut also = body();
    also.push(set(Var::Local(0), param(0)));
    assert!(settled(&[function(0x40, also)]).fields.is_empty());
    // Nor does a local at or after one whose address is taken.
    let mut reached = body();
    let lower = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    reached.push(set(Var::Local(3), lower));
    assert!(settled(&[function(0x40, reached)]).fields.is_empty());
}

#[test]
fn an_offset_seen_at_two_widths_has_no_field_and_two_kinds_leave_the_width() {
    let one = function(
        0x40,
        vec![
            set(Var::Local(0), made()),
            set(Var::Local(1), load(Scalar::I32, local(0), 0x10)),
            set(Var::Local(1), load(Scalar::U8, local(0), 0x18)),
            set(Var::Local(1), load(Scalar::F32, local(0), 0x1C)),
            store(StoreKind::Ref, local(0), 0x20, param(1)),
        ],
    );
    let other = function(
        0x80,
        vec![
            set(Var::Local(0), made()),
            set(Var::Local(1), load(Scalar::U64, local(0), 0x10)),
            store(StoreKind::U8, local(0), 0x18, int(1)),
            store(StoreKind::I32, local(0), 0x1C, int(7)),
            store(StoreKind::U64, local(0), 0x20, int(7)),
        ],
    );
    let project = settled(&[one, other]);
    let fields = vec![
        field(0x18, 1, Kind::U8),
        field(0x1C, 4, Kind::F32),
        // A reference in one function and a number in the other.
        field(0x20, 8, Kind::Unknown),
    ];
    assert_eq!(project.fields.get(&MADE), Some(&fields));
}

#[test]
fn a_field_that_lies_in_a_base_type_is_the_base_types() {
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
    let seen = vec![
        field(8, 8, Kind::Pointer),
        field(0x10, 4, Kind::Unknown),
        // Past the 24 bytes the type has: no field of it.
        field(0x20, 4, Kind::Unknown),
    ];
    project.fields.insert(MADE, seen);
    // A receiver nothing came to read is no type.
    let waited = waiting(0x40).expect("an offset this low is a key");
    project
        .fields
        .insert(waited, vec![field(0, 0, Kind::Pointer)]);

    settle(&mut project);
    let own = vec![field(0x10, 4, Kind::Unknown)];
    let inherited = vec![field(8, 8, Kind::Pointer)];
    assert_eq!(
        project.fields,
        BTreeMap::from([(MADE, own), (BASE, inherited)])
    );
    assert_eq!(project.field(MADE, 8).map(|field| field.bytes), Some(8));
}

#[test]
fn a_typed_local_no_address_handed_on_reaches_is_a_base_and_a_parameter_only_its_signature_types_is_not(
) {
    use crate::gta6::script::ir::VarInfo;
    use crate::gta6::script::project::reach::Reach;
    use crate::gta6::script::project::{Param, Signature};
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 32,
        ..TypeFacts::default()
    };
    project.types.insert(MADE, facts);
    let seen = Some(vec![field(0x10, 4, Kind::F32)]);
    let read = |project: &Project, f: &Function| {
        let mut part = Project::default();
        of_typed_function(&mut part, f, project);
        part.fields.get(&MADE).cloned()
    };

    // The address of `local_1`, handed to the function at 0x80, then a read through `local_3`.
    let callee = FunctionKey::new(PROGRAM, 0x80);
    let handed = Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x80,
            name: "func_000080".to_owned(),
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(1),
            cell: 0,
        }],
        returns: Some(0),
    });
    let read_through = set(Var::Local(2), load(Scalar::F32, local(3), 0x10));
    let mut typed = function(0x20, vec![handed, read_through]);
    let mut info = VarInfo::new(Width::Cell);
    info.kind = Kind::Object(MADE.to_string());
    typed.head.vars.insert(Var::Local(3), info);
    let reaching = |bytes: u32| {
        let mut held = project.clone();
        let cells = BTreeMap::from([(
            0,
            Reach {
                bytes,
                dies: true,
                ..Reach::default()
            },
        )]);
        held.reach.insert(callee, cells);
        held
    };
    // With no reach known, the address may reach every local after it.
    assert_eq!(read(&project, &typed), None);
    // One cell from `local_1`, and two, miss `local_3`; four reach it, and so does an address nothing bounds.
    assert_eq!(read(&reaching(8), &typed), seen);
    assert_eq!(read(&reaching(16), &typed), seen);
    assert_eq!(read(&reaching(32), &typed), None);
    assert_eq!(read(&reaching(reach::UNBOUNDED), &typed), None);

    // ⚠ A parameter only the function's signature gives an object of `MADE` is none: the kinds
    // pass weighs what the calls pass with the function's own code, and its kind is the proof.
    let own = FunctionKey::new(PROGRAM, 0x30);
    let one = |kind: Kind| Param { kind, cells: 1 };
    let signature = Signature {
        params: vec![one(Kind::Object(MADE.to_string())), one(Kind::Unknown)],
        returns: 0,
        result: Kind::Unknown,
    };
    project.signatures.insert(own, signature);
    let through = function(
        0x30,
        vec![set(Var::Local(0), load(Scalar::F32, param(0), 0x10))],
    );
    assert_eq!(read(&project, &through), None);
    let mut kinded = through.clone();
    let mut info = VarInfo::new(Width::Cell);
    info.kind = Kind::Pointer;
    kinded.head.vars.insert(Var::Param(0), info);
    assert_eq!(read(&project, &kinded), None);
}
