use super::*;
use crate::gta6::script::class::Role;
use crate::gta6::script::ir::{
    Const, FunctionKey, Returns, StoreKind, TypeKey, VarInfo, VmType, Width,
};
use crate::gta6::script::project::Member;
use crate::gta6::script::{Level, Names, Options};

const OBJECT: &str = "type_0123456789ABCDEF";

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn int(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

fn binary(op: BinOp, at: Kind, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        op,
        at,
        l: Box::new(l),
        r: Box::new(r),
    }
}

fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
    }
}

fn store(kind: StoreKind, addr: Expr, offset: u32, value: Expr) -> ir::Stmt {
    ir::Stmt::Store {
        kind,
        addr,
        offset,
        value,
    }
}

fn assign(target: Var, value: Expr) -> ir::Stmt {
    ir::Stmt::Assign { target, value }
}

/// A call of the function at `at` of the program itself.
fn call(at: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(1),
    }
}

fn does(at: u32, args: Vec<Expr>) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(call(at, args)))
}

fn simples(parts: &[ir::Stmt]) -> Vec<Stmt> {
    parts.iter().cloned().map(Stmt::Simple).collect()
}

fn ty(name: &str) -> VmType {
    VmType {
        name: name.to_owned(),
        byte_size: 32,
        id: 5,
        flags: 0x22,
    }
}

fn head(vars: &[(Var, Kind)]) -> Head {
    let info = |kind: &Kind| VarInfo {
        width: Width::Cell,
        kind: kind.clone(),
        name: None,
        single: false,
    };
    Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 8,
        vars: vars.iter().map(|(var, kind)| (*var, info(kind))).collect(),
        incomplete: None,
    }
}

/// One of this file's names and no other pass.
fn only(pass: Pass) -> Options {
    Options::at(Level::Lifted).with(pass)
}

fn rewritten(
    body: Vec<Stmt>,
    vars: &[(Var, Kind)],
    project: &Project,
    options: Options,
) -> Vec<Stmt> {
    rewritten_in(head(vars), body, project, options)
}

fn rewritten_in(head: Head, body: Vec<Stmt>, project: &Project, options: Options) -> Vec<Stmt> {
    let mut f = tree::Function { head, body };
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    run(&mut f, &cx, &mut Stats::default());
    f.body
}

fn compounded_alone(s: &ir::Stmt, vars: &[(Var, Kind)]) -> Vec<Stmt> {
    let body = vec![Stmt::Simple(s.clone())];
    rewritten(body, vars, Project::empty(), only(Pass::Compound))
}

/// `p0->f_10`, four bytes.
fn place() -> Expr {
    load(Scalar::I32, p(0), 0x10)
}

/// `p0->f_30`, a whole cell.
fn cell() -> Expr {
    load(Scalar::U64, p(0), 0x30)
}

/// `p0->f_8`, an address that is loaded.
fn far() -> Expr {
    load(Scalar::U64, p(0), 0x8)
}

#[test]
fn a_store_stays_a_store_where_the_compound_form_would_say_something_else() {
    let (i32s, u64s) = (StoreKind::I32, StoreKind::U64);
    let or = |l: Expr, r: Expr| binary(BinOp::Or, Kind::U64, l, r);
    let made = || call(0x100, Vec::new());
    let byte = Expr::cast(Scalar::I32, load(Scalar::U8, p(0), 0x10));
    let float = Expr::cast(Scalar::F64, cell());
    let half = Expr::Const(Const::f32(0.5));
    let stays = vec![
        // ⚠ Through a pointer of no proved type `p0->f_10 |= 4` would read as the whole cell.
        (
            "four bytes of no declared type",
            store(
                i32s,
                p(0),
                0x10,
                binary(BinOp::Or, Kind::I32, place(), int(4)),
            ),
        ),
        (
            "a byte of no declared type",
            store(
                StoreKind::U8,
                p(0),
                0x10,
                binary(BinOp::Add, Kind::I32, byte, int(1)),
            ),
        ),
        (
            "a whole cell worked on as a float",
            store(u64s, p(0), 0x30, binary(BinOp::Add, Kind::F64, float, half)),
        ),
        (
            "a signed division of the cell as it lies",
            store(
                u64s,
                p(0),
                0x30,
                binary(BinOp::Div, Kind::I64, cell(), int(2)),
            ),
        ),
        (
            "the place on the right",
            store(u64s, p(0), 0x30, or(int(4), cell())),
        ),
        (
            "another offset",
            store(u64s, p(0), 0x38, or(cell(), int(4))),
        ),
        (
            "another object",
            store(u64s, p(1), 0x30, or(cell(), int(4))),
        ),
        (
            "a narrower load",
            store(u64s, p(0), 0x30, or(load(Scalar::U8, p(0), 0x30), int(4))),
        ),
        (
            "an operator of another width",
            store(
                u64s,
                p(0),
                0x30,
                binary(BinOp::Or, Kind::I32, cell(), int(4)),
            ),
        ),
        (
            "a comparison",
            store(
                u64s,
                p(0),
                0x30,
                binary(BinOp::Lt, Kind::U64, cell(), int(4)),
            ),
        ),
        (
            "a reading that cuts bits",
            store(u64s, p(0), 0x30, or(Expr::cast(Scalar::U8, cell()), int(4))),
        ),
        (
            "an address a call yields",
            store(
                u64s,
                made(),
                0x30,
                or(load(Scalar::U64, made(), 0x30), int(4)),
            ),
        ),
        (
            "a loaded address beside a call",
            store(
                u64s,
                far(),
                0x30,
                or(load(Scalar::U64, far(), 0x30), made()),
            ),
        ),
    ];
    for (why, s) in stays {
        assert_eq!(compounded_alone(&s, &[]), vec![Stmt::Simple(s)], "{why}");
    }
}

fn temporary() -> Var {
    Var::Value {
        at: 0x100,
        index: 0,
    }
}

fn made_object(target: Var) -> ir::Stmt {
    assign(target, Expr::NewObject(ty(OBJECT)))
}

fn field(object: Var, kind: StoreKind, offset: u32, value: Expr) -> ir::Stmt {
    store(kind, Expr::Var(object), offset, value)
}

fn initialised(body: Vec<Stmt>) -> Vec<Stmt> {
    rewritten(body, &[], Project::empty(), only(Pass::Initialisers))
}

#[test]
fn an_initialiser_ends_before_a_store_the_source_form_would_run_otherwise() {
    let v = temporary();
    let first = field(v, StoreKind::Ref, 0x8, p(0));
    let moved = Expr::ByteOffset {
        addr: Box::new(Expr::Var(v)),
        offset: Box::new(int(8)),
    };
    let ends = vec![
        (
            "a value that reads the object",
            field(v, StoreKind::Ref, 0x18, Expr::Var(v)),
        ),
        ("a field stored twice", field(v, StoreKind::U8, 0xA, int(1))),
        (
            "a store to another object",
            store(StoreKind::Ref, p(1), 0x18, p(0)),
        ),
        (
            "a store over the object's type",
            field(v, StoreKind::U64, 0x0, int(1)),
        ),
        (
            "a store through a moved address",
            store(StoreKind::Ref, moved, 0x18, p(0)),
        ),
    ];
    for (why, last) in ends {
        let body = simples(&[made_object(v), first.clone(), last.clone()]);
        let held = group(Group::Construct, vec![made_object(v), first.clone()]);
        assert_eq!(initialised(body), vec![held, Stmt::Simple(last)], "{why}");
    }

    // Nothing joins across a statement that is no store.
    let apart = vec![
        Stmt::Simple(made_object(v)),
        does(0x300, Vec::new()),
        Stmt::Simple(first),
    ];
    assert_eq!(initialised(apart.clone()), apart);
}

#[test]
fn a_variable_a_pointer_reaches_takes_no_value_that_could_read_it() {
    let v = Var::Local(3);
    let loaded = field(v, StoreKind::Ref, 0x8, far());
    let body = |pointed: u32| {
        let pointer = Expr::AddrOf {
            var: Var::Local(pointed),
            cell: 0,
        };
        vec![
            does(0x300, vec![pointer]),
            Stmt::Simple(made_object(v)),
            Stmt::Simple(loaded.clone()),
        ]
    };
    // The address of a local reaches the locals after it.
    assert_eq!(initialised(body(2)), body(2));
    assert_eq!(made(&initialised(body(4))).objects, 1);

    // A value that reads no memory cannot tell when the variable was assigned.
    let constant = field(v, StoreKind::I32, 0x8, int(1));
    let mut reached = body(2);
    reached.pop();
    reached.push(Stmt::Simple(constant));
    assert_eq!(made(&initialised(reached)).objects, 1);
}

/// `local_5 = object`.
fn copies_of(object: Var) -> ir::Stmt {
    assign(Var::Local(5), Expr::Var(object))
}

/// `local_6 = p1`.
fn keeps_of() -> ir::Stmt {
    assign(Var::Local(6), p(1))
}

#[test]
fn an_initialiser_moves_no_statement_that_could_tell() {
    let v = temporary();
    let stored = field(v, StoreKind::I32, 0x8, local(6));
    let last = field(v, StoreKind::I32, 0x10, int(1));
    let global = Var::Global {
        program: 1,
        offset: 8,
        statics: false,
    };
    let between = vec![
        (
            "an assignment a store before it reads",
            assign(Var::Local(6), int(2)),
        ),
        (
            "a call after a store",
            assign(Var::Local(7), call(0x200, Vec::new())),
        ),
        (
            "an assignment that reads the object",
            assign(Var::Local(7), load(Scalar::I32, Expr::Var(v), 0x8)),
        ),
        ("an assignment to a global", assign(global, int(2))),
        (
            "another object made",
            assign(Var::Local(7), Expr::NewObject(ty(OBJECT))),
        ),
    ];
    for (why, moved) in between {
        let body = simples(&[made_object(v), stored.clone(), moved.clone(), last.clone()]);
        let held = group(Group::Construct, vec![made_object(v), stored.clone()]);
        let stays = vec![held, Stmt::Simple(moved), Stmt::Simple(last.clone())];
        assert_eq!(initialised(body), stays, "{why}");
    }

    // No object is made before another that was made first.
    let other = assign(Var::Local(7), Expr::NewObject(ty(OBJECT)));
    let apart = simples(&[made_object(v), other, stored.clone()]);
    assert_eq!(initialised(apart.clone()), apart);

    // A copy assigned again is no name of the object any more.
    let again = simples(&[
        made_object(v),
        copies_of(v),
        assign(Var::Local(5), p(1)),
        field(Var::Local(5), StoreKind::I32, 0x8, int(1)),
    ]);
    assert_eq!(initialised(again.clone()), again);

    // ⚠ Past a constructor's call nothing moves that the call could read through a pointer.
    let constructed = vec![
        made_object(v),
        ir::Stmt::Eval(call(0x200, vec![Expr::Var(v)])),
    ];
    let body = |pointed: u32| {
        let pointer = Expr::AddrOf {
            var: Var::Local(pointed),
            cell: 0,
        };
        vec![
            does(0x300, vec![pointer]),
            group(Group::Construct, constructed.clone()),
            Stmt::Simple(keeps_of()),
            Stmt::Simple(stored.clone()),
        ]
    };
    assert_eq!(initialised(body(2)), body(2));
    let moved = initialised(body(7));
    assert_eq!(moved.get(1), Some(&Stmt::Simple(keeps_of())));
    assert_eq!(made(&moved).objects, 1);
}

fn made_array(target: Var, len: Expr) -> ir::Stmt {
    let made = Expr::NewArray {
        ty: ty("type_0"),
        len: Box::new(len),
        wrapper: "NewArray_type_0".to_owned(),
    };
    assign(target, made)
}

fn set(array: Var, index: i32, value: Expr) -> ir::Stmt {
    ir::Stmt::Eval(Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_set_u32".to_owned(),
            ty: None,
            wrapper: Some("array_set_u32".to_owned()),
        },
        args: vec![Expr::Var(array), int(index), value],
        returns: Some(0),
    })
}

#[test]
fn an_array_filled_in_part_or_out_of_order_stays_statements() {
    let a = temporary();
    let stays = vec![
        (
            "an element left out",
            vec![made_array(a, int(3)), set(a, 0, int(1)), set(a, 1, int(2))],
        ),
        (
            "out of order",
            vec![made_array(a, int(2)), set(a, 1, int(1)), set(a, 0, int(2))],
        ),
        (
            "an element that reads the array",
            vec![
                made_array(a, int(2)),
                set(a, 0, int(1)),
                set(a, 1, Expr::Var(a)),
            ],
        ),
        (
            "a length that is no constant",
            vec![made_array(a, local(1)), set(a, 0, int(1))],
        ),
        (
            "another array's element",
            vec![made_array(a, int(1)), set(Var::Local(5), 0, int(1))],
        ),
    ];
    for (why, parts) in stays {
        let body = simples(&parts);
        assert_eq!(initialised(body.clone()), body, "{why}");
    }
}

fn builtin(path: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 6,
            method: 1,
        },
        args,
        returns: Some(1),
    }
}

#[test]
fn the_address_of_a_variable_handed_to_a_call_is_a_ref() {
    let address = |n: u32| Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    };
    let by_ref = |n: u32| Expr::sugar(ExprSugar::Ref, address(n));
    let native = |args: Vec<Expr>| Expr::Call {
        callee: Callee::Native {
            namespace: None,
            name: "_0x0000000000000001".to_owned(),
            hash: 1,
            rva: 0x10,
        },
        args,
        returns: Some(1),
    };
    let none = Project::empty();
    // Locals 1 to 3 are each proved a variable of one cell; 4 to 7 are proved nothing.
    let frame = || {
        let mut head = head(&[]);
        for n in 1..4 {
            let mut info = VarInfo::new(Width::Cell);
            info.single = true;
            head.vars.insert(Var::Local(n), info);
        }
        head
    };
    let read_in = |head: Head, value: &Expr, project: &Project| {
        let body = vec![Stmt::Simple(ir::Stmt::Eval(value.clone()))];
        match rewritten_in(head, body, project, only(Pass::RefOut)).pop() {
            Some(Stmt::Simple(ir::Stmt::Eval(value))) => value,
            other => panic!("the statement stays an evaluation: {other:?}"),
        }
    };
    let read = |value: &Expr, project: &Project| read_in(frame(), value, project);

    // A native takes no receiver: every address that reaches its variable alone is a `ref`.
    let both = native(vec![address(1), p(0), address(2)]);
    assert_eq!(read(&both, none), native(vec![by_ref(1), p(0), by_ref(2)]));

    // ⚠ An address reaches the locals after its own up to the next proved to start a variable:
    // of a local proved nothing with such locals after it, it stays an address.
    let open = native(vec![address(4), address(5)]);
    assert_eq!(read(&open, none), open);
    assert_eq!(read_in(head(&[]), &both, none), both);
    // The last local of the frame has none after it, and a temporary is storage of its own.
    let temporary = Var::Value { at: 0x10, index: 0 };
    let of_temporary = Expr::AddrOf {
        var: temporary,
        cell: 0,
    };
    let ends = native(vec![address(7), of_temporary.clone()]);
    let by_ref_of = |address: Expr| Expr::sugar(ExprSugar::Ref, address);
    assert_eq!(
        read(&ends, none),
        native(vec![by_ref(7), by_ref_of(of_temporary)])
    );
    // A value of several cells ends where a proved local starts, and the last parameter at the frame's end.
    let mut wide = frame();
    let value = VarInfo {
        width: Width::Cells,
        kind: Kind::Aggregate(2),
        ..VarInfo::new(Width::Cells)
    };
    wide.vars.insert(Var::Local(4), value.clone());
    wide.vars.remove(&Var::Local(1));
    wide.vars.insert(Var::Local(0), value);
    let of_param = |n: u32| Expr::AddrOf {
        var: Var::Param(n),
        cell: 0,
    };
    let values = native(vec![address(0), address(4), of_param(0), of_param(1)]);
    assert_eq!(
        read_in(wide, &values, none),
        native(vec![
            by_ref(0),
            address(4),
            of_param(0),
            by_ref_of(of_param(1))
        ])
    );

    // ⚠ The first cell handed to a method not proved to take no receiver may be its receiver; a
    // function of no type takes none.
    let own = call(0x200, vec![address(1), address(2)]);
    let after_first = call(0x200, vec![address(1), by_ref(2)]);
    assert_eq!(read(&own, none), call(0x200, vec![by_ref(1), by_ref(2)]));
    let mut project = Project::default();
    let member = |is_static: bool| Member {
        owner: TypeKey(7),
        role: Role::Method,
        is_static,
        slot: None,
    };
    project
        .members
        .insert(FunctionKey::new(1, 0x200), member(false));
    assert_eq!(read(&own, &project), after_first);
    project
        .members
        .insert(FunctionKey::new(1, 0x200), member(true));
    assert_eq!(
        read(&own, &project),
        call(0x200, vec![by_ref(1), by_ref(2)])
    );
    assert_eq!(
        read(&builtin("Rope.Fill", vec![address(1), address(2)]), none),
        builtin("Rope.Fill", vec![address(1), by_ref(2)])
    );

    // A call read as a method is written on its first argument, and an operator with no call.
    let method = Expr::sugar(ExprSugar::Method, both.clone());
    let on_first = native(vec![address(1), p(0), by_ref(2)]);
    assert_eq!(
        read(&method, none),
        Expr::sugar(ExprSugar::Method, on_first)
    );
    let operator = Expr::sugar(ExprSugar::Operator, native(vec![address(1), address(2)]));
    assert_eq!(read(&operator, none), operator);

    // No `ref` of a global, of one cell of a variable, or to an operation of the machine.
    let global = Expr::AddrOf {
        var: Var::Global {
            program: 1,
            offset: 8,
            statics: false,
        },
        cell: 0,
    };
    let inner = Expr::AddrOf {
        var: Var::Local(1),
        cell: 1,
    };
    let apart = native(vec![global, inner]);
    assert_eq!(read(&apart, none), apart);
    let operation = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_set_u32".to_owned(),
            ty: None,
            wrapper: Some("array_set_u32".to_owned()),
        },
        args: vec![address(1), int(0), address(2)],
        returns: Some(0),
    };
    assert_eq!(read(&operation, none), operation);
    let mut back = read(&both, none);
    back.desugar();
    assert_eq!(back, both);
}

fn equals(value: &Expr, constant: i32) -> Expr {
    binary(BinOp::Eq, Kind::I32, value.clone(), int(constant))
}

/// `if (value == a) { func_a(); } else if (value == b) { func_b(); } .. else { default }`.
fn chain_of(value: &Expr, constants: &[i32], default: Vec<Stmt>) -> Vec<Stmt> {
    let mut els = default;
    for constant in constants.iter().rev() {
        els = vec![Stmt::If {
            cond: equals(value, *constant),
            then: vec![does(0x1000 + constant.unsigned_abs(), Vec::new())],
            els,
        }];
    }
    els
}

fn switched_alone(body: Vec<Stmt>) -> Vec<Stmt> {
    rewritten(body, &[], Project::empty(), only(Pass::SwitchOn))
}

#[test]
fn a_chain_stays_ifs_where_a_switch_would_run_otherwise() {
    let value = place();
    let leaving = vec![Stmt::If {
        cond: equals(&value, 1),
        then: vec![Stmt::Break],
        els: chain_of(&value, &[2, 3], Vec::new()),
    }];
    let stays = vec![
        ("two arms", chain_of(&value, &[1, 2], Vec::new())),
        (
            "a constant tested twice",
            chain_of(&value, &[1, 2, 1], Vec::new()),
        ),
        (
            "a value a call yields",
            chain_of(&call(0x300, vec![p(0)]), &[1, 2, 3], Vec::new()),
        ),
        (
            "a third test of another value",
            chain_of(&value, &[1, 2], chain_of(&local(1), &[3], Vec::new())),
        ),
        ("an arm that leaves by a break", leaving),
        (
            "a default that leaves by a break",
            chain_of(&value, &[1, 2, 3], vec![Stmt::Break]),
        ),
    ];
    for (why, body) in stays {
        assert_eq!(switched_alone(body.clone()), body, "{why}");
    }

    // A float has no case labels to be one of.
    let float = |constant: i32| binary(BinOp::Eq, Kind::F32, value.clone(), int(constant));
    let mut body = Vec::new();
    for constant in [3, 2, 1] {
        body = vec![Stmt::If {
            cond: float(constant),
            then: Vec::new(),
            els: body,
        }];
    }
    assert_eq!(switched_alone(body.clone()), body);
}

#[test]
fn a_bitwise_store_through_a_typed_or_four_byte_unknown_field_reads_as_compound() {
    use crate::gta6::script::ir::{Scalar, StoreKind};
    use crate::gta6::script::project::FieldFacts;
    let owner = TypeKey(0xAA);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![
            FieldFacts {
                offset: 0x334,
                bytes: 4,
                kind: Kind::Unknown,
            },
            FieldFacts {
                offset: 0x338,
                bytes: 4,
                kind: Kind::I32,
            },
        ],
    );
    let mk_store = |offset: u32, rhs: Expr| {
        let load = Expr::Load {
            ty: Scalar::U32,
            addr: Box::new(p(0)),
            offset,
        };
        let value = Expr::Binary {
            op: BinOp::Or,
            at: Kind::U32,
            l: Box::new(Expr::Cast {
                to: Scalar::U32,
                e: Box::new(load),
            }),
            r: Box::new(rhs),
        };
        ir::Stmt::Store {
            kind: StoreKind::I32,
            addr: p(0),
            offset,
            value,
        }
    };
    let head = Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns: Returns::Void,
        params: 1,
        locals: 0,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    // 4-byte unknown (`Bytes4`) field and `int` field with small constant both compound.
    let s_bytes4 = mk_store(0x334, int(16));
    assert!(compound(&s_bytes4, &head, &project, Some(owner)).is_some());
    let s_int = mk_store(0x338, int(8));
    assert!(compound(&s_int, &head, &project, Some(owner)).is_some());
    // An `int` field OR'd with a non-constant U32 expression does not compound cross-signedness.
    let s_int_var = mk_store(0x338, p(0));
    assert!(compound(&s_int_var, &head, &project, Some(owner)).is_none());
}

#[path = "sugar_expressions_nested_tests.rs"]
mod inside;
