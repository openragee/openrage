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
    assert!(text.contains("addr(ref p0.f_8.f_18)"), "{text}");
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

const STRUCT: TypeKey = TypeKey(0x0B0B_0000_0000_0005);

#[test]
fn a_64bit_cast_around_try_cast_wraps_as_a_field() {
    use crate::gta6::script::ir::Callee;
    let project = project();
    let cast_call = || {
        Expr::cast(
            Scalar::U64,
            Expr::Call {
                callee: Callee::Intrinsic {
                    name: format!("try_cast<{MADE}>"),
                    ty: None,
                    wrapper: None,
                },
                args: vec![param(1)],
                returns: Some(1),
            },
        )
    };
    let body = vec![
        set(Var::Local(0), load(Scalar::I32, cast_call(), 0x10)),
        tree::Stmt::Simple(ir::Stmt::Store {
            kind: StoreKind::I32,
            addr: cast_call(),
            offset: 0x10,
            value: Expr::Const(Const::i32(7)),
        }),
    ];
    let done = read(function(body), &project, Options::default());
    assert_eq!(
        done.body[0],
        set(
            Var::Local(0),
            of(MADE, load(Scalar::I32, cast_call(), 0x10))
        )
    );
    assert!(matches!(
        &done.body[1],
        tree::Stmt::Sugar(sugar)
            if matches!(&**sugar, Sugar::Group { kind: Group::Field { owner }, .. } if *owner == MADE)
    ));
}

#[test]
fn a_value_struct_local_resolves_its_fields_and_chains_through_references() {
    use crate::gta6::script::{print, Level};
    let mut project = project();
    project.types.insert(
        STRUCT,
        TypeFacts {
            byte_size: 16,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        HELD,
        TypeFacts {
            byte_size: 24,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        STRUCT,
        vec![
            typed(0, 4, Kind::I32),
            typed(8, 8, Kind::Object(HELD.to_string())),
        ],
    );
    project.fields.insert(HELD, vec![typed(0x10, 4, Kind::I32)]);

    let addr = || Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let direct = load(Scalar::I32, addr(), 0);
    let chained = load(Scalar::I32, load(Scalar::U64, addr(), 8), 0x10);
    let mut f = function(vec![
        set(Var::Local(1), direct.clone()),
        set(Var::Local(2), chained),
    ]);
    let mut info = VarInfo::new(ir::Width::Cells);
    info.kind = Kind::Value {
        ty: STRUCT.to_string(),
        cells: 2,
    };
    f.head.vars.insert(Var::Local(0), info);

    let options = Options::at(Level::Source);
    let done = read(f, &project, options);
    assert_eq!(done.body[0], set(Var::Local(1), of(STRUCT, direct)));
    assert_eq!(
        done.body[1],
        set(
            Var::Local(2),
            of(
                HELD,
                load(Scalar::I32, of(STRUCT, load(Scalar::U64, addr(), 8)), 0x10)
            )
        )
    );
    let names = Names::default();
    let cx = Context::new(&names, &project, options);
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    assert!(text.contains("local_0.f_0"), "{text}");
    assert!(text.contains("local_0.f_8.f_10"), "{text}");
    assert!(!text.contains("->"), "{text}");
}

#[test]
fn global_objects_and_arrays_resolve_fields_from_program_tables_and_cells() {
    use crate::gta6::script::ir::Callee;
    use crate::gta6::script::project::ProgramInfo;

    let mut project = project();
    project.types.insert(
        STRUCT,
        TypeFacts {
            byte_size: 16,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(STRUCT, vec![typed(0, 4, Kind::I32)]);

    let mut info = ProgramInfo {
        program: PROGRAM,
        ..ProgramInfo::default()
    };
    info.globals.insert(0x10, Kind::Object(MADE.to_string()));
    info.globals
        .insert(0x20, Kind::Array(Box::new(Kind::Object(MADE.to_string()))));
    info.globals.insert(
        0x30,
        Kind::Array(Box::new(Kind::Value {
            ty: STRUCT.to_string(),
            cells: 2,
        })),
    );
    info.statics.insert(0x40, Kind::Pointer);
    info.static_cells
        .push(typed(0x40, 8, Kind::Object(MADE.to_string())));
    project.programs.insert(PROGRAM, info);

    let g_obj = Expr::Var(Var::Global {
        program: PROGRAM,
        offset: 0x10,
        statics: false,
    });
    let s_obj = Expr::cast(
        Scalar::U64,
        Expr::Var(Var::Global {
            program: PROGRAM,
            offset: 0x40,
            statics: true,
        }),
    );
    let g_arr = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_u64".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![
            Expr::cast(
                Scalar::U64,
                Expr::Var(Var::Global {
                    program: PROGRAM,
                    offset: 0x20,
                    statics: false,
                }),
            ),
            Expr::Const(Const::i32(0)),
        ],
        returns: Some(1),
    };
    let g_val_elem = Expr::cast(
        Scalar::U64,
        Expr::Call {
            callee: Callee::Intrinsic {
                name: "array_element_address".to_owned(),
                ty: None,
                wrapper: None,
            },
            args: vec![
                Expr::cast(
                    Scalar::U64,
                    Expr::Var(Var::Global {
                        program: PROGRAM,
                        offset: 0x30,
                        statics: false,
                    }),
                ),
                Expr::Const(Const::i32(0)),
            ],
            returns: Some(1),
        },
    );

    let body = vec![
        set(Var::Local(0), load(Scalar::I32, g_obj.clone(), 0x10)),
        set(Var::Local(1), load(Scalar::I32, s_obj.clone(), 0x10)),
        set(Var::Local(2), load(Scalar::I32, g_arr.clone(), 0x10)),
        set(Var::Local(3), load(Scalar::I32, g_val_elem.clone(), 0)),
    ];
    let done = read(function(body), &project, Options::default());
    assert_eq!(
        done.body[0],
        set(Var::Local(0), of(MADE, load(Scalar::I32, g_obj, 0x10)))
    );
    assert_eq!(
        done.body[1],
        set(Var::Local(1), of(MADE, load(Scalar::I32, s_obj, 0x10)))
    );
    assert_eq!(
        done.body[2],
        set(Var::Local(2), of(MADE, load(Scalar::I32, g_arr, 0x10)))
    );
    assert_eq!(
        done.body[3],
        set(Var::Local(3), of(STRUCT, load(Scalar::I32, g_val_elem, 0)))
    );
}

#[test]
fn calls_with_none_returns_and_selects_of_one_class_resolve_fields() {
    use crate::gta6::script::ir::Callee;
    use crate::gta6::script::project::Signature;

    let mut project = project();
    project.types.insert(
        HELD,
        TypeFacts {
            byte_size: 24,
            ..TypeFacts::default()
        },
    );
    project.signatures.insert(
        FunctionKey::new(PROGRAM, 0x90),
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::Object(MADE.to_string()),
        },
    );
    project.signatures.insert(
        FunctionKey::new(PROGRAM, 0x94),
        Signature {
            params: Vec::new(),
            returns: 0,
            result: Kind::Object(MADE.to_string()),
        },
    );

    let call_one = Expr::Call {
        callee: Callee::Local {
            at: 0x90,
            name: "func_000090".to_owned(),
        },
        args: Vec::new(),
        returns: None,
    };
    let call_void = Expr::Call {
        callee: Callee::Local {
            at: 0x94,
            name: "func_000094".to_owned(),
        },
        args: Vec::new(),
        returns: None,
    };
    let select_null = Expr::Select {
        cond: Box::new(param(0)),
        then: Box::new(param(1)),
        els: Box::new(Expr::Const(Const::i32(0))),
    };
    let select_same = Expr::Select {
        cond: Box::new(param(0)),
        then: Box::new(param(1)),
        els: Box::new(local(0)),
    };
    let select_mixed = Expr::Select {
        cond: Box::new(param(0)),
        then: Box::new(param(1)),
        els: Box::new(local(1)),
    };

    let mut f = function(vec![
        set(Var::Local(2), load(Scalar::I32, call_one.clone(), 0x10)),
        set(Var::Local(3), load(Scalar::I32, call_void.clone(), 0x10)),
        set(Var::Local(2), load(Scalar::I32, select_null.clone(), 0x10)),
        set(Var::Local(2), load(Scalar::I32, select_same.clone(), 0x10)),
        set(Var::Local(3), load(Scalar::I32, select_mixed.clone(), 0x10)),
    ]);
    let mut made_var = VarInfo::new(ir::Width::Cell);
    made_var.kind = Kind::Object(MADE.to_string());
    f.head.vars.insert(Var::Param(1), made_var.clone());
    f.head.vars.insert(Var::Local(0), made_var);
    let mut held_var = VarInfo::new(ir::Width::Cell);
    held_var.kind = Kind::Object(HELD.to_string());
    f.head.vars.insert(Var::Local(1), held_var);

    let done = read(f, &project, Options::default());
    assert_eq!(
        done.body[0],
        set(Var::Local(2), of(MADE, load(Scalar::I32, call_one, 0x10)))
    );
    assert_eq!(
        done.body[1],
        set(Var::Local(3), load(Scalar::I32, call_void, 0x10))
    );
    assert_eq!(
        done.body[2],
        set(
            Var::Local(2),
            of(MADE, load(Scalar::I32, select_null, 0x10))
        )
    );
    assert_eq!(
        done.body[3],
        set(
            Var::Local(2),
            of(MADE, load(Scalar::I32, select_same, 0x10))
        )
    );
    assert_eq!(
        done.body[4],
        set(Var::Local(3), load(Scalar::I32, select_mixed, 0x10))
    );
}

#[test]
fn embedded_value_struct_byte_offset_resolves_nested_fields_and_reads_back() {
    use crate::gta6::script::{print, reparse, Level};

    const OUTER_STRUCT: TypeKey = TypeKey(0x0C0C_0000_0000_0006);

    let mut project = project();
    project.types.insert(
        STRUCT,
        TypeFacts {
            byte_size: 16,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        OUTER_STRUCT,
        TypeFacts {
            byte_size: 32,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        HELD,
        TypeFacts {
            byte_size: 32,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        MADE,
        vec![typed(
            0x10,
            16,
            Kind::Value {
                ty: STRUCT.to_string(),
                cells: 2,
            },
        )],
    );
    project.fields.insert(
        OUTER_STRUCT,
        vec![typed(
            0x10,
            16,
            Kind::Value {
                ty: STRUCT.to_string(),
                cells: 2,
            },
        )],
    );
    project.fields.insert(
        STRUCT,
        vec![
            typed(0, 4, Kind::I32),
            typed(4, 4, Kind::I32),
            typed(8, 8, Kind::Object(HELD.to_string())),
        ],
    );
    project.fields.insert(HELD, vec![typed(0x18, 4, Kind::I32)]);

    let embedded_on_obj = || Expr::ByteOffset {
        addr: Box::new(param(0)),
        offset: Box::new(Expr::Const(Const::i32(0x10))),
    };
    let embedded_on_local = || Expr::ByteOffset {
        addr: Box::new(Expr::AddrOf {
            var: Var::Local(0),
            cell: 0,
        }),
        offset: Box::new(Expr::Const(Const::i32(0x10))),
    };

    let direct_in_embedded = load(Scalar::I32, embedded_on_obj(), 4);
    let ref_through_embedded = load(Scalar::I32, load(Scalar::U64, embedded_on_obj(), 8), 0x18);
    let ref_through_local_embedded =
        load(Scalar::I32, load(Scalar::U64, embedded_on_local(), 8), 0x18);

    let mut f = function(vec![
        set(Var::Local(1), direct_in_embedded),
        set(Var::Local(2), ref_through_embedded),
        set(Var::Local(3), ref_through_local_embedded),
    ]);
    let mut obj_var = VarInfo::new(ir::Width::Cell);
    obj_var.kind = Kind::Object(MADE.to_string());
    f.head.vars.insert(Var::Param(0), obj_var);
    let mut outer_var = VarInfo::new(ir::Width::Cells);
    outer_var.kind = Kind::Value {
        ty: OUTER_STRUCT.to_string(),
        cells: 4,
    };
    f.head.vars.insert(Var::Local(0), outer_var);

    let options = Options::at(Level::Source);
    let done = read(f, &project, options);
    let names = Names::default();
    let cx = Context::new(&names, &project, options);
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    assert!(text.contains("p0.f_10.f_4"), "{text}");
    assert!(text.contains("p0.f_10.f_8.f_18"), "{text}");
    assert!(text.contains("local_0.f_10.f_8.f_18"), "{text}");
    assert!(!text.contains("->"), "{text}");
    assert!(!text.contains("addr(ref"), "{text}");
    reparse::agrees_source_named(&done, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
}

#[test]
fn property_method_coalesce_and_null_conditional_bases_resolve_fields_and_read_back() {
    use crate::gta6::script::ir::Callee;
    use crate::gta6::script::project::Signature;
    use crate::gta6::script::{print, reparse, Level};

    const IFACE: TypeKey = TypeKey(0x0D0D_0000_0000_0007);
    const ENUMERATOR: TypeKey = TypeKey(0x0E0E_0000_0000_0008);

    let mut project = project();
    project.types.insert(
        HELD,
        TypeFacts {
            byte_size: 32,
            ..TypeFacts::default()
        },
    );
    project.types.insert(IFACE, TypeFacts::default());
    let fn_current = FunctionKey::new(PROGRAM, 0x90);
    project.types.insert(
        ENUMERATOR,
        TypeFacts {
            byte_size: 16,
            base: Some(BASE),
            slots: BTreeMap::from([(4, fn_current)]),
            ..TypeFacts::default()
        },
    );
    project.interface_slots.insert(ENUMERATOR, vec![(4, IFACE)]);
    project
        .slot_results
        .insert(fn_current, Kind::Object(HELD.to_string()));
    project
        .fields
        .insert(BASE, vec![typed(8, 8, Kind::Object(HELD.to_string()))]);
    project.fields.insert(HELD, vec![typed(0x18, 4, Kind::I32)]);

    let fn_get_item = FunctionKey::new(PROGRAM, 0x98);
    project.signatures.insert(
        fn_get_item,
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::Object(HELD.to_string()),
        },
    );

    let current = Expr::sugar(
        ExprSugar::Property,
        Expr::Call {
            callee: Callee::Virtual {
                class: IFACE.to_string(),
                method: "Method_0".to_owned(),
                ty: IFACE.to_string(),
                slot: 0,
            },
            args: vec![local(0)],
            returns: Some(1),
        },
    );
    let get_item = Expr::sugar(
        ExprSugar::Method,
        Expr::Call {
            callee: Callee::Local {
                at: 0x98,
                name: "func_000098".to_owned(),
            },
            args: vec![param(0), Expr::Const(Const::i32(0))],
            returns: Some(1),
        },
    );
    let coal = Expr::sugar(
        ExprSugar::Coalesce,
        Expr::Select {
            cond: Box::new(Expr::Binary {
                op: ir::BinOp::Ne,
                at: Kind::Unknown,
                l: Box::new(param(0)),
                r: Box::new(Expr::Const(Const::i32(0))),
            }),
            then: Box::new(param(0)),
            els: Box::new(param(1)),
        },
    );
    let null_cond = Expr::sugar(
        ExprSugar::NullConditional,
        Expr::Select {
            cond: Box::new(Expr::Binary {
                op: ir::BinOp::Ne,
                at: Kind::Unknown,
                l: Box::new(param(0)),
                r: Box::new(Expr::Const(Const::i32(0))),
            }),
            then: Box::new(of(BASE, load(Scalar::U64, param(0), 8))),
            els: Box::new(Expr::Const(Const::i32(0))),
        },
    );
    let coal_store = tree::Stmt::Simple(ir::Stmt::Store {
        kind: StoreKind::U64,
        addr: coal.clone(),
        offset: 8,
        value: Expr::Const(Const::i32(0)),
    });

    let mut f = function(vec![
        set(Var::Local(1), load(Scalar::I32, current, 0x18)),
        set(Var::Local(2), load(Scalar::I32, get_item, 0x18)),
        set(Var::Local(3), load(Scalar::U64, coal, 8)),
        set(Var::Local(1), load(Scalar::I32, null_cond, 0x18)),
        coal_store,
    ]);
    let mut made_var = VarInfo::new(ir::Width::Cell);
    made_var.kind = Kind::Object(MADE.to_string());
    f.head.vars.insert(Var::Param(0), made_var);
    let mut base_var = VarInfo::new(ir::Width::Cell);
    base_var.kind = Kind::Object(BASE.to_string());
    f.head.vars.insert(Var::Param(1), base_var);
    let mut enum_var = VarInfo::new(ir::Width::Cell);
    enum_var.kind = Kind::Object(ENUMERATOR.to_string());
    f.head.vars.insert(Var::Local(0), enum_var);

    let options = Options::at(Level::Source);
    let done = read(f, &project, options);
    // Store through `Coalesce` is NOT wrapped in `Group::Field` because `field_store_addr` rejects it.
    assert!(matches!(
        done.body[4],
        tree::Stmt::Simple(ir::Stmt::Store { .. })
    ));

    let mut names = Names::default();
    names.methods.insert((IFACE, 0), "get_Current".to_owned());
    names.functions.insert(fn_get_item, "get_Item".to_owned());
    let cx = Context::new(&names, &project, options);
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    assert!(text.contains("local_0.Current.f_18"), "{text}");
    assert!(text.contains("p0.get_Item(0).f_18"), "{text}");
    assert!(text.contains("(p0 ?? p1).f_8"), "{text}");
    assert!(text.contains("p0?.f_8.f_18"), "{text}");
    reparse::agrees_source_named(&done, &text, options, &project, &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
}
