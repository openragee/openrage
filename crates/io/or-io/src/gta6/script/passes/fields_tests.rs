use super::*;
use crate::gta6::script::ir::{Const, Head, Kind, Returns, Scalar, StoreKind, VarInfo, VmType};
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

#[test]
fn bytes_past_the_type_a_reference_field_holds_are_reached_with_an_arrow_and_read_back() {
    use crate::gta6::script::{print, reparse, Level};
    // `p0` holds a `MADE`; the reference `BASE` holds at 8 is to a `HELD` of no bytes, so the
    // access at 0x18 is of no field the type declares: a member C# would read of `HELD` is none.
    let mut project = project();
    project.types.insert(HELD, TypeFacts::default());
    let typed_as = |project: &Project, refers: Kind| {
        let mut project = project.clone();
        project.fields.insert(BASE, vec![typed(8, 8, refers)]);
        let body = vec![set(
            Var::Local(1),
            load(Scalar::I32, load(Scalar::U64, param(0), 8), 0x18),
        )];
        let mut f = function(body);
        let mut info = VarInfo::new(ir::Width::Cell);
        info.kind = Kind::Object(MADE.to_string());
        f.head.vars.insert(Var::Param(0), info);
        let done = read(f, &project, Options::default());
        let names = Names::default();
        let on = Options::at(Level::Source);
        let cx = Context::new(&names, &project, on);
        let mut text = String::new();
        print::function_in(&mut text, &done, &cx);
        reparse::agrees_source_named(&done, &text, on, &project, &names)
            .unwrap_or_else(|why| panic!("{why} in {text}"));
        text
    };
    for refers in [Kind::Object(HELD.to_string()), Kind::Pointer] {
        let text = typed_as(&project, refers);
        assert!(text.contains("p0.f_8->f_18"), "{text}");
    }
}

#[test]
fn bytes_through_a_typed_reference_field_and_bytes_beside_it_in_place_read_apart() {
    use crate::gta6::script::{print, Level};
    let mut project = project();
    project.types.insert(HELD, TypeFacts::default());
    project
        .fields
        .insert(BASE, vec![typed(8, 8, Kind::Object(HELD.to_string()))]);
    // Bytes 0x18 of what the field at 8 refers to, and byte 0x20 of `p0`'s own object.
    let through = load(Scalar::I32, load(Scalar::U64, param(0), 8), 0x18);
    let beside = load(
        Scalar::I32,
        Expr::ByteOffset {
            addr: Box::new(param(0)),
            offset: Box::new(Expr::Const(Const::i32(8))),
        },
        0x18,
    );
    let mut f = function(vec![
        set(Var::Local(1), through),
        set(Var::Local(2), beside),
    ]);
    let mut info = VarInfo::new(ir::Width::Cell);
    info.kind = Kind::Object(MADE.to_string());
    f.head.vars.insert(Var::Param(0), info);
    let done = read(f, &project, Options::default());
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::at(Level::Source));
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("local_"))
        .collect();
    let read_of = |n: u32| {
        let name = format!("local_{n} =");
        let line = lines.iter().find(|line| line.contains(&name));
        line.and_then(|line| line.split_once('='))
            .map(|(_, read)| read.trim().to_owned())
    };
    assert_ne!(read_of(1), read_of(2), "{text}");
}

#[test]
fn a_field_reached_through_an_address_moved_by_a_constant_is_the_field_and_reads_back() {
    use crate::gta6::script::{print, reparse, Level};
    // `p0` holds a `MADE`, whose reference at 8 is to a `HELD` with eight bytes at 0x18, and the
    // compiled code moves the address to them before it reads and writes there.
    let mut project = project();
    project.types.insert(
        HELD,
        TypeFacts {
            byte_size: 24,
            ..TypeFacts::default()
        },
    );
    let refers = typed(8, 8, Kind::Object(HELD.to_string()));
    project.fields.insert(BASE, vec![refers]);
    project.fields.insert(HELD, vec![typed(0x18, 8, Kind::U64)]);
    let moved = || Expr::ByteOffset {
        addr: Box::new(load(Scalar::U64, param(0), 8)),
        offset: Box::new(Expr::Const(Const::i32(0x18))),
    };
    let body = || {
        let value = Expr::Binary {
            op: ir::BinOp::Or,
            at: Kind::I64,
            l: Box::new(load(Scalar::U64, moved(), 0)),
            r: Box::new(Expr::Const(Const::i32(1))),
        };
        let stored = ir::Stmt::Store {
            kind: StoreKind::U64,
            addr: moved(),
            offset: 0,
            value,
        };
        vec![tree::Stmt::Simple(stored)]
    };
    let text = |options: Options| {
        let mut f = function(body());
        let mut info = VarInfo::new(ir::Width::Cell);
        info.kind = Kind::Object(MADE.to_string());
        f.head.vars.insert(Var::Param(0), info);
        let done = read(f, &project, options);
        let names = Names::default();
        let cx = Context::new(&names, &project, options);
        let mut text = String::new();
        print::function_in(&mut text, &done, &cx);
        reparse::agrees_source_named(&done, &text, options, &project, &names)
            .unwrap_or_else(|why| panic!("{why} in {text}"));
        text
    };
    let on = Options::at(Level::Source);
    let written = text(on);
    assert!(written.contains("p0.f_8.f_18"), "{written}");
    assert!(!written.contains("->"), "{written}");
    // With the pass off the access keeps the form it has.
    let off = text(on.without(Pass::Fields));
    assert!(off.contains("p0->f_8->f_18"), "{off}");
}

const HELD: TypeKey = TypeKey(0x0A0A_0000_0000_0004);

fn typed(offset: u32, bytes: u32, kind: Kind) -> FieldFacts {
    FieldFacts {
        offset,
        bytes,
        kind,
    }
}

#[test]
fn a_field_address_through_a_typed_reference_writes_as_addr_of_field_and_reads_back() {
    use crate::gta6::script::ir::Callee;
    use crate::gta6::script::{print, reparse, Level};
    let mut project = project();
    project.types.insert(
        HELD,
        TypeFacts {
            byte_size: 0x20,
            ..TypeFacts::default()
        },
    );
    project
        .fields
        .insert(BASE, vec![typed(8, 8, Kind::Object(HELD.to_string()))]);
    project.fields.insert(HELD, vec![typed(0x18, 4, Kind::I32)]);
    let moved = Expr::ByteOffset {
        addr: Box::new(load(Scalar::U64, param(0), 8)),
        offset: Box::new(Expr::Const(Const::i32(0x18))),
    };
    let call = Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "TAKE".to_owned(),
            hash: 1,
            rva: 0,
        },
        args: vec![moved],
        returns: Some(0),
    };
    let mut f = function(vec![tree::Stmt::Simple(ir::Stmt::Eval(call))]);
    let mut info = VarInfo::new(ir::Width::Cell);
    info.kind = Kind::Object(MADE.to_string());
    f.head.vars.insert(Var::Param(0), info);
    let options = Options::at(Level::Source);
    let done = read(f, &project, options);
    let names = Names::default();
    let cx = Context::new(&names, &project, options);
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    assert!(text.contains("&p0.f_8.f_18"), "{text}");
    assert!(!text.contains("->"), "{text}");
    reparse::agrees_source_named(&done, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
}

#[test]
fn a_field_through_an_object_array_element_writes_with_a_dot_and_reads_back() {
    use crate::gta6::script::ir::Callee;
    use crate::gta6::script::{print, reparse, Level};
    let mut project = project();
    project.fields.insert(BASE, vec![typed(0x10, 4, Kind::I32)]);
    let element = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_u64".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![param(0), Expr::Const(Const::i32(0))],
        returns: Some(1),
    };
    let read_field = load(Scalar::I32, element, 0x10);
    let mut f = function(vec![tree::Stmt::Simple(ir::Stmt::Assign {
        target: Var::Local(0),
        value: read_field,
    })]);
    let mut info = VarInfo::new(ir::Width::Cell);
    info.kind = Kind::Array(Box::new(Kind::Object(MADE.to_string())));
    f.head.vars.insert(Var::Param(0), info);
    let options = Options::at(Level::Source);
    let done = read(f, &project, options);
    let names = Names::default();
    let cx = Context::new(&names, &project, options);
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    assert!(text.contains("p0[0].f_10"), "{text}");
    assert!(!text.contains("->"), "{text}");
    reparse::agrees_source_named(&done, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
}
