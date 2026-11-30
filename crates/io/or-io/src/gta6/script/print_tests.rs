use super::*;
use crate::gta6::script::ir::VarInfo;
use crate::gta6::script::sample;
use crate::gta6::script::tree::Label;

pub(super) fn head() -> Head {
    Head {
        program: 0x1122_3344,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 1,
        locals: 2,
        vars: BTreeMap::new(),
        incomplete: None,
        value_types: BTreeMap::new(),
    }
}

/// A head whose variables have the kinds given.
pub(super) fn kinds(of: &[(Var, Kind)]) -> Head {
    let mut head = head();
    for (var, kind) in of {
        let mut info = VarInfo::new(Width::Cell);
        info.kind = kind.clone();
        head.vars.insert(*var, info);
    }
    head
}

fn text_in(head: &Head, names: &Names, e: &Expr, plain: bool) -> String {
    let mut out = String::new();
    Writer::new(&mut out, plain, names, head).expr(e, 0)
}

fn text_of(e: &Expr, plain: bool) -> String {
    text_in(&head(), &Names::default(), e, plain)
}

fn readable(e: &Expr) -> String {
    text_of(e, false)
}

/// `e` as the condition of an `if`.
fn cond_of(e: &Expr) -> String {
    let (head, names, mut out) = (head(), Names::default(), String::new());
    Writer::new(&mut out, false, &names, &head).cond(e, 0)
}

/// A simple statement of the readable form, without its semicolon.
fn stmt_of(s: &Stmt) -> String {
    let (head, names, mut out) = (head(), Names::default(), String::new());
    Writer::new(&mut out, false, &names, &head).simple(s)
}

fn written(f: &tree::Function, names: &Names) -> String {
    let mut out = String::new();
    function(&mut out, f, names);
    out
}

pub(super) fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

pub(super) fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

pub(super) fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

pub(super) fn constant_of(bits: u64, kind: Kind) -> Expr {
    Expr::Const(Const { bits, kind })
}

pub(super) fn not(e: Expr) -> Expr {
    Expr::Unary {
        op: UnOp::Not,
        e: Box::new(e),
    }
}

pub(super) fn truth(e: Expr) -> Expr {
    Expr::Truth(Box::new(e))
}

/// `(int)local_0 < (int)local_1`, as a listing compares two cells.
fn less() -> Expr {
    Expr::binary(
        BinOp::Lt,
        Expr::cast(Scalar::I32, local(0)),
        Expr::cast(Scalar::I32, local(1)),
    )
}

pub(super) fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
    }
}

pub(super) fn address(var: Var, cell: u32) -> Expr {
    Expr::AddrOf { var, cell }
}

fn offset(addr: Expr, by: Expr) -> Expr {
    Expr::ByteOffset {
        addr: Box::new(addr),
        offset: Box::new(by),
    }
}

pub(super) fn intrinsic(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Intrinsic {
            name: name.to_owned(),
            ty: None,
            wrapper: None,
        },
        args,
        returns: Some(1),
    }
}

pub(super) fn native(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: name.to_owned(),
            hash: 0xA1,
            rva: 0,
        },
        args,
        returns: Some(0),
    }
}

pub(super) fn assign(target: Var, value: Expr) -> Stmt {
    Stmt::Assign { target, value }
}

fn read(text: &str) -> (Listing<'_>, Vec<tree::Function>) {
    let listing = Listing::open(text).expect("the listing opens");
    let functions = listing
        .functions()
        .collect::<Result<_, _>>()
        .expect("every function reads");
    (listing, functions)
}

#[test]
fn what_is_read_and_written_plainly_reads_back_the_same() {
    let (listing, functions) = read(sample::LISTING);
    let mut writer = ListingWriter::new(listing.program, &listing.imports);
    for f in &functions {
        writer.function(f);
    }
    let written = writer.finish();

    let (again, read_back) = read(&written);
    assert_eq!(again.program, listing.program);
    assert_eq!(again.imports, listing.imports);
    assert_eq!(again.declarations().len(), listing.declarations().len());
    for (path, wrapper) in listing.declarations().iter() {
        assert_eq!(again.declarations().get(path), Some(wrapper), "{path}");
    }
    assert_eq!(read_back.len(), functions.len());
    for (back, first) in read_back.iter().zip(&functions) {
        assert_eq!(back, first, "{} in:\n{written}", first.head.name);
    }
}

#[test]
fn parentheses_are_written_only_where_binding_needs_them() {
    let (a, b, c) = (local(0), local(1), local(2));
    let binary = |op, l: &Expr, r: &Expr| Expr::binary(op, l.clone(), r.clone());
    let sum = binary(BinOp::Add, &a, &b);
    let cases = [
        (
            binary(BinOp::Mul, &sum, &c),
            "(local_0 + local_1) * local_2",
        ),
        (binary(BinOp::Add, &sum, &c), "local_0 + local_1 + local_2"),
        (
            binary(BinOp::Add, &c, &sum),
            "local_2 + (local_0 + local_1)",
        ),
        (
            binary(BinOp::Sub, &a, &binary(BinOp::Mul, &b, &c)),
            "local_0 - local_1 * local_2",
        ),
        (
            binary(BinOp::And, &binary(BinOp::Eq, &a, &b), &c),
            "local_0 == local_1 & local_2",
        ),
        (
            binary(BinOp::Eq, &a, &binary(BinOp::And, &b, &c)),
            "local_0 == (local_1 & local_2)",
        ),
        (
            binary(BinOp::Shl, &binary(BinOp::Shl, &a, &b), &c),
            "local_0 << local_1 << local_2",
        ),
        (binary(BinOp::Sub, &a, &int(-1)), "local_0 - (-1)"),
        (
            Expr::Unary {
                op: UnOp::Neg,
                e: Box::new(Expr::Unary {
                    op: UnOp::Neg,
                    e: Box::new(a.clone()),
                }),
            },
            "-(-local_0)",
        ),
        (not(binary(BinOp::Lt, &a, &b)), "!(local_0 < local_1)"),
        (
            Expr::Cell {
                base: Box::new(Expr::Cells(vec![a.clone(), b.clone()])),
                index: 1,
            },
            "new VmValues(local_0, local_1)[1]",
        ),
    ];
    for (e, text) in &cases {
        assert_eq!(text_of(e, true), *text);
    }
    assert_eq!(
        text_of(&int(-1), true),
        "-1",
        "nothing stands before it to run into"
    );

    // The readable form keeps a sign off the operator before it, and nowhere else.
    assert_eq!(
        readable(&binary(BinOp::Sub, &a, &int(-1))),
        "local_0 - (-1)"
    );
    assert_eq!(readable(&binary(BinOp::Eq, &a, &int(-1))), "local_0 == -1");
    assert_eq!(readable(&binary(BinOp::Mul, &sum, &c)), cases[0].1);
}

#[test]
fn a_condition_is_written_as_a_condition() {
    let float_less = || {
        Expr::binary(
            BinOp::Lt,
            Expr::cast(Scalar::F32, local(0)),
            Expr::cast(Scalar::F32, local(1)),
        )
    };
    let float_same = Expr::binary(
        BinOp::Eq,
        Expr::cast(Scalar::F32, local(0)),
        Expr::cast(Scalar::F32, local(1)),
    );
    let zero_test = |op, of: Expr| Expr::binary(op, Expr::cast(Scalar::U32, of), int(0));
    let cases = [
        (truth(Expr::Const(Const::bool(true))), "true"),
        (truth(int(0)), "false"),
        (truth(local(0)), "local_0"),
        (not(truth(local(0))), "!local_0"),
        (not(not(truth(local(0)))), "local_0"),
        (less(), "(int)local_0 < (int)local_1"),
        (not(less()), "(int)local_0 >= (int)local_1"),
        // ⚠ An order of floats is not turned round: neither holds for a NaN.
        (not(float_less()), "!((float)local_0 < (float)local_1)"),
        (not(float_same), "(float)local_0 != (float)local_1"),
        (zero_test(BinOp::Eq, less()), "(int)local_0 >= (int)local_1"),
        (zero_test(BinOp::Ne, less()), "(int)local_0 < (int)local_1"),
        (
            Expr::binary(BinOp::Ne, less(), truth(int(0))),
            "(int)local_0 < (int)local_1",
        ),
        (
            zero_test(BinOp::Eq, float_less()),
            "!((float)local_0 < (float)local_1)",
        ),
        // A cell of no known kind tested in 32 bits is not a truth: the test stays as it is.
        (zero_test(BinOp::Eq, local(0)), "(uint)local_0 == 0"),
        (zero_test(BinOp::Ne, local(0)), "(uint)local_0 != 0"),
        (
            Expr::binary(BinOp::Eq, less(), int(1)),
            "(int)local_0 < (int)local_1 == 1",
        ),
        (
            Expr::Binary {
                op: BinOp::LogicalAnd,
                at: Kind::Bool,
                l: Box::new(truth(local(0))),
                r: Box::new(not(less())),
            },
            "local_0 && (int)local_0 >= (int)local_1",
        ),
        (
            not(Expr::Binary {
                op: BinOp::LogicalOr,
                at: Kind::Bool,
                l: Box::new(truth(local(0))),
                r: Box::new(less()),
            }),
            "!(local_0 || (int)local_0 < (int)local_1)",
        ),
    ];
    for (e, text) in &cases {
        assert_eq!(cond_of(e), *text);
    }

    // Outside a condition the value is the truth of the cell, never the cell.
    assert_eq!(readable(&truth(local(0))), "local_0 != 0");
    assert_eq!(readable(&not(truth(local(0)))), "local_0 == 0");
    assert_eq!(readable(&not(less())), "(int)local_0 >= (int)local_1");
    let flag = kinds(&[(Var::Local(0), Kind::Bool)]);
    let none = Names::default();
    assert_eq!(text_in(&flag, &none, &truth(local(0)), false), "local_0");
    assert_eq!(
        text_in(&flag, &none, &not(truth(local(0))), false),
        "!local_0"
    );
    let select = Expr::Select {
        cond: Box::new(Expr::binary(BinOp::Ne, less(), truth(int(0)))),
        then: Box::new(Expr::cast(Scalar::U64, local(0))),
        els: Box::new(int(7)),
    };
    assert_eq!(
        readable(&select),
        "(int)local_0 < (int)local_1 ? local_0 : 7"
    );
}

#[test]
fn memory_is_written_as_the_fields_of_what_an_address_points_at() {
    let p0 = param(0);
    let v = Var::Value { at: 0x96, index: 1 };
    let l3 = || address(Var::Local(3), 0);
    let cases = [
        (load(Scalar::U64, p0.clone(), 0x10), "p0->f_10"),
        (load(Scalar::U8, p0.clone(), 0x10), "(byte)p0->f_10"),
        (
            load(Scalar::U64, load(Scalar::U64, p0.clone(), 0x10), 0x8),
            "p0->f_10->f_8",
        ),
        // The first bytes of what a pointer points at are the thing itself.
        (load(Scalar::U64, p0.clone(), 0), "*p0"),
        (load(Scalar::I32, p0.clone(), 0), "(int)*p0"),
        (
            load(Scalar::U64, load(Scalar::U64, p0.clone(), 0), 0x8),
            "(*p0)->f_8",
        ),
        // Through the address of a variable, the variable.
        (load(Scalar::U64, l3(), 0), "local_3"),
        (load(Scalar::I32, l3(), 0), "(int)local_3"),
        (load(Scalar::U64, l3(), 8), "local_3.f_8"),
        (load(Scalar::U64, address(v, 2), 8), "v_000096_1[2].f_8"),
        // A struct inside another: an offset, then the field's own.
        (
            load(Scalar::I32, offset(p0.clone(), int(0x28)), 4),
            "(int)p0->f_28.f_4",
        ),
        (load(Scalar::U64, offset(p0.clone(), int(8)), 0), "p0->f_8"),
        (
            load(Scalar::U64, offset(offset(l3(), int(0x10)), int(0x20)), 4),
            "local_3.f_10.f_20.f_4",
        ),
        (offset(p0.clone(), int(0x28)), "&p0->f_28"),
        (offset(p0.clone(), int(0)), "p0"),
        // An offset that is no constant is arithmetic on the address.
        (offset(p0.clone(), local(0)), "byte_offset(p0, local_0)"),
        (
            load(Scalar::U64, offset(p0.clone(), local(0)), 8),
            "byte_offset(p0, local_0)->f_8",
        ),
    ];
    for (e, text) in &cases {
        assert_eq!(readable(e), *text);
    }

    let store = |kind, addr: Expr, offset, value: Expr| Stmt::Store {
        kind,
        addr,
        offset,
        value,
    };
    let step = |addr: Expr, offset, down| Stmt::StepI32 { addr, offset, down };
    let statements = [
        (
            store(StoreKind::U8, p0.clone(), 0x10, int(1)),
            "p0->f_10 = (byte)1",
        ),
        (
            store(StoreKind::I32, p0.clone(), 0x10, local(1)),
            "p0->f_10 = (int)local_1",
        ),
        (
            store(StoreKind::I32, p0.clone(), 0x10, int(0x1234_ABCD)),
            "p0->f_10 = 0x1234ABCD",
        ),
        (
            store(
                StoreKind::I32,
                p0.clone(),
                0x10,
                Expr::Const(Const::f32(1.5)),
            ),
            "p0->f_10 = 1.5f",
        ),
        (
            store(
                StoreKind::U16,
                p0.clone(),
                0x10,
                Expr::cast(Scalar::U16, local(1)),
            ),
            "p0->f_10 = (ushort)local_1",
        ),
        (
            store(
                StoreKind::U64,
                p0.clone(),
                0x8,
                Expr::cast(Scalar::U64, local(1)),
            ),
            "p0->f_8 = local_1",
        ),
        (
            store(StoreKind::Ref, p0.clone(), 0, local(1)),
            "*p0 = local_1",
        ),
        (
            store(StoreKind::I32, p0.clone(), 0, local(1)),
            "*p0 = (int)local_1",
        ),
        // A whole cell written through a variable's address is an assignment to it.
        (
            store(StoreKind::U64, l3(), 0, local(1)),
            "local_3 = local_1",
        ),
        // ⚠ Four bytes of it are not: the other four stay.
        (store(StoreKind::I32, l3(), 0, int(5)), "local_3.f_0 = 5"),
        (store(StoreKind::I32, l3(), 4, int(5)), "local_3.f_4 = 5"),
        (step(p0.clone(), 12, false), "p0->f_C++"),
        (step(p0.clone(), 0, true), "(*p0)--"),
        (step(l3(), 0, false), "local_3.f_0++"),
        // A bare number reads as the four bytes of an `int`: a store of another width says so.
        (
            store(StoreKind::U16, p0.clone(), 0x10, int(7)),
            "p0->f_10 = (ushort)7",
        ),
        (
            store(StoreKind::U64, p0.clone(), 0x8, int(5)),
            "p0->f_8 = 5L",
        ),
        (
            store(
                StoreKind::Ref,
                p0.clone(),
                0x8,
                constant_of(0, Kind::Pointer),
            ),
            "p0->f_8 = null",
        ),
    ];
    for (s, text) in &statements {
        assert_eq!(stmt_of(s), *text);
    }

    // ⚠ The pointer a variable holds and the variable's own cells are two places.
    let through = load(Scalar::U64, local(3), 8);
    let in_place = load(Scalar::U64, l3(), 8);
    assert_eq!(readable(&through), "local_3->f_8");
    assert_eq!(readable(&in_place), "local_3.f_8");
}

#[test]
fn a_store_of_a_whole_cell_says_so_where_its_value_is_narrower() {
    let typed = kinds(&[
        (Var::Local(0), Kind::I32),
        (Var::Local(1), Kind::F32),
        (Var::Local(2), Kind::Bool),
    ]);
    let stored = |kind: StoreKind, value: Expr| {
        let (names, mut out) = (Names::default(), String::new());
        let cx = at(&names, Level::Structured);
        let store = Stmt::Store {
            kind,
            addr: param(1),
            offset: 0x8,
            value,
        };
        Writer::in_context(&mut out, &cx, &typed).simple(&store)
    };
    // ⚠ A store reads as wide as its value: eight bytes of an `int` would read as four.
    assert_eq!(stored(StoreKind::U64, local(0)), "p1->f_8 = (long)local_0");
    assert_eq!(stored(StoreKind::I32, local(0)), "p1->f_8 = local_0");
    assert_eq!(
        stored(StoreKind::U64, local(1)),
        "p1->f_8 = as_u64(local_1)"
    );
    assert_eq!(stored(StoreKind::U64, local(2)), "p1->f_8 = (long)local_2");
    // A whole cell stored whole says nothing more, and a number says `L`.
    assert_eq!(stored(StoreKind::U64, local(3)), "p1->f_8 = local_3");
    assert_eq!(stored(StoreKind::U64, int(5)), "p1->f_8 = 5L");
}

#[test]
fn a_sum_of_whole_cells_is_not_written_as_one_of_narrower_numbers() {
    let typed = kinds(&[(Var::Local(0), Kind::I32), (Var::Local(1), Kind::U32)]);
    let names = Names::default();
    let cx = at(&names, Level::Structured);
    let whole = |op: BinOp, l: Expr, r: Expr| {
        let sum = Expr::Binary {
            op,
            at: Kind::I64,
            l: Box::new(Expr::cast(Scalar::I64, l)),
            r: Box::new(Expr::cast(Scalar::I64, r)),
        };
        sharp_in(&typed, &cx, &sum)
    };
    // ⚠ C# adds two `int`s in 32 bits: the sum of their cells is of 64.
    let narrow = whole(BinOp::Add, local(0), local(1));
    assert_eq!(narrow, "(long)local_0 + local_1");
    assert_eq!(whole(BinOp::Mul, local(0), int(3)), "(long)local_0 * 3");
    assert_eq!(whole(BinOp::Sub, int(3), local(0)), "3 - (long)local_0");
    // A cell of no proved kind is 64 bits to C# already, and so is the sum with it.
    assert_eq!(whole(BinOp::Add, local(2), local(0)), "local_2 + local_0");
    // What the sign of a cell does not count to keeps no reading.
    assert_eq!(whole(BinOp::Or, local(0), local(1)), "local_0 | local_1");
}

#[test]
fn a_variable_is_declared_where_it_is_first_assigned_or_at_the_top() {
    let simple = |s: Stmt| tree::Stmt::Simple(s);
    let v = Var::Value { at: 0x10, index: 0 };
    let below =
        |n: u32, limit| Expr::binary(BinOp::Lt, Expr::cast(Scalar::I32, local(n)), int(limit));
    let step = |n: u32| {
        assign(
            Var::Local(n),
            Expr::binary(BinOp::Add, Expr::cast(Scalar::I32, local(n)), int(1)),
        )
    };
    let body = vec![
        simple(assign(Var::Local(0), int(5))),
        simple(assign(v, Expr::ZeroSlots(2))),
        simple(Stmt::Store {
            kind: StoreKind::I32,
            addr: address(v, 0),
            offset: 0,
            value: local(0),
        }),
        tree::Stmt::If {
            cond: param(0),
            then: vec![simple(assign(Var::Local(1), local(0)))],
            els: vec![tree::Stmt::If {
                cond: below(0, 3),
                then: vec![simple(assign(Var::Local(1), int(0)))],
                els: vec![
                    simple(assign(Var::Local(3), int(1))),
                    simple(Stmt::Eval(native("FILL", vec![address(Var::Local(3), 0)]))),
                ],
            }],
        },
        simple(step(2)),
        simple(Stmt::Eval(native("USE", vec![local(1), local(2)]))),
        tree::Stmt::For {
            init: Some(Box::new(assign(Var::Local(4), int(0)))),
            cond: Some(below(4, 4)),
            step: Some(Box::new(step(4))),
            body: vec![tree::Stmt::Continue],
        },
        simple(assign(Var::Local(5), int(1))),
        tree::Stmt::Label(Label::Block(3)),
        simple(Stmt::Eval(native("USE", vec![local(5)]))),
    ];
    let mut head = kinds(&[(Var::Local(0), Kind::I32)]);
    head.locals = 6;
    head.vars.insert(v, VarInfo::new(Width::Cells));
    let f = tree::Function { head, body };
    // local_1 is read outside the block that assigns it, local_2 before any assignment,
    // local_3 through its address, and local_5 after a label a jump may come to round its
    // assignment. The address of `v_000010_0` is only ever taken after its one assignment.
    let expected = "\
void func_000040(var p0)
{
    var local_1, local_2, local_3, local_5;
    int local_0 = 5;
    var[] v_000010_0 = default(var[2]);
    v_000010_0.f_0 = local_0;
    if (p0)
    {
        local_1 = local_0;
    }
    else if (local_0 < 3)
    {
        local_1 = 0;
    }
    else
    {
        local_3 = 1;
        DEMO.FILL(&local_3);
    }
    local_2 = (int)local_2 + 1;
    DEMO.USE(local_1, local_2);
    for (var local_4 = 0; (int)local_4 < 4; local_4 = (int)local_4 + 1)
    {
        continue;
    }
    local_5 = 1;
    block_3: ;
    DEMO.USE(local_5);
}
";
    assert_eq!(written(&f, &Names::default()), expected);
}

#[test]
fn a_structured_body_is_written_with_its_loops_and_labels() {
    let body = vec![
        tree::Stmt::For {
            init: Some(Box::new(assign(Var::Local(0), int(0)))),
            cond: Some(Expr::binary(BinOp::Lt, local(0), int(4))),
            step: None,
            body: vec![tree::Stmt::Continue],
        },
        tree::Stmt::DoWhile {
            body: vec![tree::Stmt::Goto(Label::Block(3))],
            cond: local(1),
        },
        tree::Stmt::Label(Label::Block(3)),
        tree::Stmt::Switch {
            value: Expr::cast(Scalar::I32, local(0)),
            cases: vec![
                tree::Case {
                    labels: vec![Some(0), Some(2)],
                    body: vec![tree::Stmt::Break],
                },
                tree::Case {
                    labels: vec![None],
                    body: vec![tree::Stmt::Return(Some(int(1)))],
                },
            ],
        },
        tree::Stmt::Return(Some(local(0))),
    ];
    let f = tree::Function { head: head(), body };
    // local_0 is read after the loop whose head assigns it, so the head does not declare it.
    let expected = "\
void func_000040(var p0)
{
    var local_0, local_1;
    for (local_0 = 0; local_0 < 4; )
    {
        continue;
    }
    do
    {
        goto block_3;
    }
    while (local_1);
    block_3: ;
    switch ((int)local_0)
    {
        case 0:
        case 2:
            break;
        default:
            return 1;
    }
    return local_0;
}
";
    assert_eq!(written(&f, &Names::default()), expected);
}

/// A context of every pass of `level`, with nothing gathered over an install.
pub(super) fn at(names: &Names, level: Level) -> Context<'_> {
    Context::new(names, Project::empty(), Options::at(level))
}

/// `e` as true C# writes it in a function of the head given.
fn sharp_in(head: &Head, cx: &Context<'_>, e: &Expr) -> String {
    let mut out = String::new();
    Writer::in_context(&mut out, cx, head).expr(e, 0)
}

fn sharp(e: &Expr) -> String {
    let (head, names) = (head(), Names::default());
    sharp_in(&head, &at(&names, Level::Structured), e)
}

pub(super) fn written_in(f: &tree::Function, cx: &Context<'_>) -> String {
    let mut out = String::new();
    function_in(&mut out, f, cx);
    out
}

/// `f` as true C# with no name supplied.
fn written_sharp(f: &tree::Function) -> String {
    let names = Names::default();
    written_in(f, &at(&names, Level::Structured))
}

pub(super) fn simple(s: Stmt) -> tree::Stmt {
    tree::Stmt::Simple(s)
}

pub(super) fn function_of(head: Head, body: Vec<tree::Stmt>) -> tree::Function {
    tree::Function { head, body }
}

/// A 32-bit constant with its top bit set, as an `int`.
pub(super) fn high() -> Expr {
    int(0x9A3B_5C7Du32 as i32)
}

#[test]
fn a_case_of_true_c_sharp_says_where_it_goes_on_to() {
    let used = || simple(Stmt::Eval(native("USE", vec![])));
    let leaves = |els: Vec<tree::Stmt>| tree::Stmt::If {
        cond: param(0),
        then: vec![tree::Stmt::Break],
        els,
    };
    let case = |label: Option<i64>, body: Vec<tree::Stmt>| tree::Case {
        labels: vec![label],
        body,
    };
    let body = vec![
        tree::Stmt::Switch {
            value: Expr::cast(Scalar::I32, local(0)),
            cases: vec![
                case(Some(0), vec![used()]),
                case(Some(1), Vec::new()),
                case(Some(2), vec![tree::Stmt::Return(None)]),
                case(Some(3), vec![leaves(vec![tree::Stmt::Return(None)])]),
                case(Some(4), vec![leaves(Vec::new())]),
                case(None, vec![used()]),
            ],
        },
        tree::Stmt::Unreachable,
    ];
    let f = function_of(head(), body);
    // A body that can be left by its end names the next case; one that cannot, and an empty
    // one whose labels share the next case's, are written as they are.
    let expected = "\
void func_000040(Cell p0)
{
    Cell local_0;
    switch ((int)local_0)
    {
        case 0:
            DEMO.USE();
            goto case 1;
        case 1:
        case 2:
            return;
        case 3:
            if (p0)
            {
                break;
            }
            else
            {
                return;
            }
        case 4:
            if (p0)
            {
                break;
            }
            goto default;
        default:
            DEMO.USE();
            break;
    }
    throw new System.Diagnostics.UnreachableException();
}
";
    assert_eq!(written_sharp(&f), expected);

    let old = written(&f, &Names::default());
    assert!(!old.contains("goto "), "{old}");
    assert_eq!(old.matches("break;").count(), 2, "{old}");
    assert!(old.contains("    unreachable;\n"), "{old}");
}

#[test]
fn a_switch_on_hashes_is_written_in_32_unsigned_bits() {
    let switch = |value: Expr, labels: Vec<Option<i64>>| {
        let first = tree::Case {
            labels,
            body: vec![tree::Stmt::Break],
        };
        let other = tree::Case {
            labels: vec![None],
            body: vec![tree::Stmt::Return(None)],
        };
        let cases = vec![first, other];
        vec![tree::Stmt::Switch { value, cases }]
    };
    let has = |text: &str, line: &str| text.lines().any(|l| l == line);
    let hashes = vec![Some(-1_978_987_507), Some(5)];

    let narrow = Expr::cast(Scalar::I32, param(0));
    let f = function_of(head(), switch(narrow.clone(), hashes.clone()));
    let text = written_sharp(&f);
    for line in [
        "    switch ((uint)p0)",
        "        case 0x8A0B0C0D:",
        "        case 0x00000005:",
    ] {
        assert!(has(&text, line), "no line `{line}` in:\n{text}");
    }

    // ⚠ The labels are compared with the low 32 bits: on a whole cell the text says so.
    let f = function_of(head(), switch(param(0), hashes.clone()));
    let whole = written_sharp(&f);
    assert!(has(&whole, "    switch ((int)p0)"), "{whole}");
    assert!(has(&whole, "        case -1978987507:"), "{whole}");
    // Small labels stay numbers, and a label that fits no 32 bits leaves them all decimal.
    let labels = vec![Some(-3), Some(65_536)];
    let small = written_sharp(&function_of(head(), switch(narrow.clone(), labels.clone())));
    assert!(has(&small, "    switch ((int)p0)"), "{small}");
    assert!(has(&small, "        case -3:"), "{small}");
    // A subject declared an `int` is compared as one already, and a byte widens to one.
    for kind in [Kind::I32, Kind::U8] {
        let declared = kinds(&[(Var::Param(0), kind)]);
        let bare = written_sharp(&function_of(declared, switch(param(0), labels.clone())));
        assert!(has(&bare, "    switch (p0)"), "{bare}");
    }
    let labels = vec![Some(0x1_0000_0001)];
    let long = written_sharp(&function_of(head(), switch(narrow, labels)));
    assert!(has(&long, "        case 4294967297:"), "{long}");

    // A value that is a hash shows the text a supplied vocabulary has for a label.
    let mut names = Names::default();
    names.texts.insert(0x8A0B_0C0D, "door_left".to_owned());
    let hashed = kinds(&[(Var::Param(0), Kind::Hash)]);
    let f = function_of(hashed, switch(param(0), hashes));
    let named = written_in(&f, &at(&names, Level::Structured));
    assert!(has(&named, "    switch (p0)"), "{named}");
    assert!(has(&named, "        case Hash(\"door_left\"):"), "{named}");
    assert!(has(&named, "        case 0x00000005:"), "{named}");
    // With `hash-text` off the label is its eight digits.
    let off = Options::at(Level::Structured).without(Pass::HashText);
    let unnamed = written_in(&f, &Context::new(&names, Project::empty(), off));
    assert!(has(&unnamed, "        case 0x8A0B0C0D:"), "{unnamed}");
    assert!(!unnamed.contains("door_left"), "{unnamed}");
}

#[test]
fn bits_read_as_a_float_are_never_written_as_a_cast() {
    let typed = kinds(&[(Var::Local(0), Kind::F32)]);
    let names = Names::default();
    let cx = at(&names, Level::Structured);
    let field = |offset| load(Scalar::F32, param(0), offset);
    let cases = [
        (Expr::cast(Scalar::F32, local(1)), "as_f32(local_1)"),
        (field(0x20), "as_f32(p0->f_20)"),
        (
            Expr::Binary {
                op: BinOp::Mul,
                at: Kind::F32,
                l: Box::new(field(0x20)),
                r: Box::new(field(0x24)),
            },
            "as_f32(p0->f_20) * as_f32(p0->f_24)",
        ),
        // ⚠ Whole cells compared are their bits compared: C# would compare two floats as floats.
        (
            Expr::Binary {
                op: BinOp::Eq,
                at: Kind::U64,
                l: Box::new(local(0)),
                r: Box::new(field(0x24)),
            },
            "as_i64(local_0) == as_i64(as_f32(p0->f_24))",
        ),
        (
            intrinsic("array_get_f32", vec![local(1), local(2)]),
            "as_f32(local_1[local_2])",
        ),
        (Expr::cast(Scalar::F64, local(1)), "as_f64(local_1)"),
        // A float read as a float says nothing, and an integer reading of one keeps its word.
        (Expr::cast(Scalar::F32, local(0)), "local_0"),
        (Expr::cast(Scalar::I32, local(0)), "as_i32(local_0)"),
        // An integer reading is the cast it always was.
        (Expr::cast(Scalar::I32, local(1)), "(int)local_1"),
        (load(Scalar::I32, param(0), 0x10), "(int)p0->f_10"),
    ];
    for (e, text) in &cases {
        assert_eq!(sharp_in(&typed, &cx, e), *text);
    }
    // The form of old: `(float)x` for the bits of a cell of no known kind.
    let cast = Expr::cast(Scalar::F32, local(1));
    assert_eq!(readable(&cast), "(float)local_1");
    assert_eq!(readable(&field(0x20)), "(float)p0->f_20");
}

#[test]
fn equality_with_a_hex_constant_reads_the_other_side_unsigned() {
    let int_p0 = || Expr::cast(Scalar::I32, param(0));
    let at_i32 = |op, l: Expr, r: Expr| Expr::Binary {
        op,
        at: Kind::I32,
        l: Box::new(l),
        r: Box::new(r),
    };
    let typed = kinds(&[(Var::Local(0), Kind::I32)]);
    let names = Names::default();
    let cx = at(&names, Level::Structured);
    let unsigned = Expr::cast(Scalar::U32, param(0));
    let top = constant_of(0x8000_0000, Kind::U32);
    let cases = [
        (
            Expr::binary(BinOp::Eq, int_p0(), high()),
            "(uint)p0 == 0x9A3B5C7D",
        ),
        (
            at_i32(BinOp::Ne, load(Scalar::I32, param(0), 0x10), high()),
            "(uint)p0->f_10 != 0x9A3B5C7D",
        ),
        (
            Expr::binary(BinOp::Eq, high(), int_p0()),
            "0x9A3B5C7D == (uint)p0",
        ),
        (
            at_i32(BinOp::Eq, local(0), high()),
            "(uint)local_0 == 0x9A3B5C7D",
        ),
        // ⚠ Never for an order: which of two numbers is the greater asks their sign.
        (
            Expr::binary(BinOp::Lt, int_p0(), high()),
            "(int)p0 < (int)0x9A3B5C7D",
        ),
        (
            Expr::binary(BinOp::Lt, unsigned, top),
            "(uint)p0 < 0x80000000",
        ),
        // A small number and one with its top bit clear are an `int` as they are written.
        (Expr::binary(BinOp::Eq, int_p0(), int(-1)), "(int)p0 == -1"),
        (
            Expr::binary(BinOp::Eq, int_p0(), int(0x1A3B_5C7D)),
            "(int)p0 == 0x1A3B5C7D",
        ),
    ];
    for (e, text) in &cases {
        assert_eq!(sharp_in(&typed, &cx, e), *text);
    }
    // A comparison of whole cells needs nothing.
    let wide = kinds(&[(Var::Local(0), Kind::I64)]);
    let whole = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::I64,
        l: Box::new(local(0)),
        r: Box::new(constant_of(0x9A3B_5C7D, Kind::I64)),
    };
    assert_eq!(sharp_in(&wide, &cx, &whole), "local_0 == 0x9A3B5C7D");
    // The form of old.
    let old = Expr::binary(BinOp::Eq, int_p0(), high());
    assert_eq!(readable(&old), "(int)p0 == 0x9A3B5C7D");
}

#[test]
fn a_shift_of_64_bits_says_so_on_a_bare_number() {
    let shift = |at: Kind, kind: Kind| Expr::Binary {
        op: BinOp::Shl,
        at,
        l: Box::new(constant_of(1, kind)),
        r: Box::new(Expr::cast(Scalar::I32, local(1))),
    };
    assert_eq!(sharp(&shift(Kind::I64, Kind::I64)), "1L << (int)local_1");
    assert_eq!(sharp(&shift(Kind::U64, Kind::U64)), "1UL << (int)local_1");
    let cell = shift(Kind::Unknown, Kind::Unknown);
    assert_eq!(sharp(&cell), "1L << (int)local_1");
    // ⚠ A shift of 32 bits stays bare: `1L` there would shift 64.
    let narrow = Expr::binary(BinOp::Shl, int(1), Expr::cast(Scalar::I32, local(1)));
    assert_eq!(sharp(&narrow), "1 << (int)local_1");
    // A variable on the left states its own width.
    let var = Expr::Binary {
        op: BinOp::Shl,
        at: Kind::I64,
        l: Box::new(local(0)),
        r: Box::new(int(3)),
    };
    assert_eq!(sharp(&var), "local_0 << 3");
    let old = readable(&shift(Kind::I64, Kind::I64));
    assert_eq!(old, "1 << (int)local_1", "the form of old");
}

#[test]
fn a_variable_used_apart_in_sibling_blocks_each_entered_at_its_assignment_is_declared_in_each() {
    let simple = |s: Stmt| tree::Stmt::Simple(s);
    let used = |n: u32| simple(Stmt::Eval(native("USE", vec![local(n)])));
    let apart = |els: Vec<tree::Stmt>| tree::Stmt::If {
        cond: param(0),
        then: vec![simple(assign(Var::Local(0), int(1))), used(0)],
        els,
    };
    let written_with = |els: Vec<tree::Stmt>| {
        let mut head = kinds(&[]);
        head.locals = 1;
        let f = tree::Function {
            head,
            body: vec![apart(els)],
        };
        written(&f, &Names::default())
    };
    let both = written_with(vec![simple(assign(Var::Local(0), int(2))), used(0)]);
    let expected = "\
void func_000040(var p0)
{
    if (p0)
    {
        var local_0 = 1;
        DEMO.USE(local_0);
    }
    else
    {
        var local_0 = 2;
        DEMO.USE(local_0);
    }
}
";
    assert_eq!(both, expected);
    // A block that reads the variable before it assigns it reads what the other left, or zero.
    let read_first = written_with(vec![used(0), simple(assign(Var::Local(0), int(2)))]);
    assert!(read_first.contains("    var local_0;\n"), "{read_first}");
}
