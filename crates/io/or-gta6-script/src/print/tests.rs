use super::*;
use crate::ir::VarInfo;
use crate::sample;
use crate::tree::Label;
use or_io::gta5::script::natives::{NativeDb, NativeName};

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
fn a_hash_by_its_text_and_another_programs_global_by_its_name_read_back_with_the_lists() {
    let mut names = Names::default();
    let door = or_io::hash::literal_string_hash(b"door_left");
    names.texts.insert(door, "door_left".to_owned());
    names
        .read_list("programs", "0x0A0B0C0D shared\n")
        .expect("a names list");
    let global = Expr::Var(Var::Global {
        program: 0x0A0B_0C0D,
        offset: 0x30,
        statics: false,
    });
    let case = |label: i64| tree::Case {
        labels: vec![Some(label)],
        body: vec![tree::Stmt::Break],
    };
    let body = vec![
        simple(Stmt::Eval(native(
            "USE",
            vec![constant_of(u64::from(door), Kind::Hash), global],
        ))),
        tree::Stmt::Switch {
            value: param(0),
            cases: vec![case(i64::from(door)), case(5)],
        },
    ];
    let f = function_of(kinds(&[(Var::Param(0), Kind::Hash)]), body);
    let options = Options::at(Level::Source);
    let text = written_in(&f, &Context::new(&names, Project::empty(), options));
    for line in [
        "DEMO.USE(Hash(\"door_left\"), shared.Global_30);",
        "case Hash(\"door_left\"):",
    ] {
        assert!(text.contains(line), "{line} in\n{text}");
    }
    let read = crate::reparse::agrees_source_named(&f, &text, options, Project::empty(), &names);
    assert_eq!(read, Ok(()), "{text}");
    // Another text is another number.
    let other = text.replace(
        "Hash(\"door_left\"), shared",
        "Hash(\"door_right\"), shared",
    );
    let read = crate::reparse::agrees_source_named(&f, &other, options, Project::empty(), &names);
    assert!(read.is_err(), "{other}");
}

#[test]
fn a_call_through_a_slot_of_a_generic_types_instance_a_list_names_reads_back_with_its_arguments() {
    use crate::project::TypeFacts;
    const GENERIC: TypeKey = TypeKey(0x0000_0007_0000_0001);
    const ARGUMENT: TypeKey = TypeKey(0x0000_0007_0000_0002);
    const INSTANCE: TypeKey = TypeKey(0x0000_0007_0000_0003);
    let mut names = Names::default();
    let list = format!("0x{:016X} Pair\n0x{:016X} Part\n", GENERIC.0, ARGUMENT.0);
    names.read_list("types", &list).expect("a names list");
    let mut project = Project::default();
    let facts = TypeFacts {
        generic: Some((GENERIC, vec![ARGUMENT, ARGUMENT])),
        ..TypeFacts::default()
    };
    project.types.insert(INSTANCE, facts);
    let call = Expr::Call {
        callee: Callee::Virtual {
            class: INSTANCE.to_string(),
            method: "Method_3".to_owned(),
            ty: INSTANCE.to_string(),
            slot: 3,
        },
        args: vec![param(0)],
        returns: Some(0),
    };
    let f = function_of(head(), vec![simple(Stmt::Eval(call))]);
    let options = Options::at(Level::Source);
    let text = written_in(&f, &Context::new(&names, &project, options));
    assert!(text.contains("Pair<Part, Part>.Method_3(p0);"), "{text}");
    let read = crate::reparse::agrees_source_named(&f, &text, options, &project, &names);
    assert_eq!(read, Ok(()), "{text}");
    // So does an instance a list names by the generic type and its arguments.
    names
        .types
        .insert(INSTANCE.0, "Other<Part, Part>".to_owned());
    let text = written_in(&f, &Context::new(&names, &project, options));
    assert!(text.contains("Other<Part, Part>.Method_3(p0);"), "{text}");
    let read = crate::reparse::agrees_source_named(&f, &text, options, &project, &names);
    assert_eq!(read, Ok(()), "{text}");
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
            "(int)p0 < unchecked((int)0x9A3B5C7D)",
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
fn a_function_goes_by_the_users_name_at_its_head_and_wherever_it_is_named() {
    let mut names = Names::default();
    names.programs.insert(0xAB, "shared".to_owned());
    let own = FunctionKey::new(0x1122_3344, 0x40);
    names.functions.insert(own, "DoThing".to_owned());
    let other = FunctionKey::new(0xAB, 0xB0);
    names.functions.insert(other, "Helper".to_owned());
    let call = Expr::Call {
        callee: Callee::Local {
            at: 0x40,
            name: "func_000040".to_owned(),
        },
        args: vec![],
        returns: Some(0),
    };
    let import = Expr::Call {
        callee: Callee::Import {
            module: "module_0x00000000000000EE".to_owned(),
            name: "func_0000B0".to_owned(),
            program: 0xAB,
            at: 0xB0,
        },
        args: vec![],
        returns: Some(0),
    };
    let reference = Expr::FunctionRef {
        program: 0x1122_3344,
        at: 0x40,
    };
    let head = head();
    let cx = at(&names, Level::Structured);
    for (e, new, old) in [
        (&call, "DoThing()", "func_000040()"),
        (&import, "shared.Helper()", "shared.func_0000B0()"),
        (&reference, "&DoThing", "&func_000040"),
    ] {
        assert_eq!(sharp_in(&head, &cx, e), new);
        assert_eq!(text_in(&head, &names, e, false), old);
    }

    // A head whose name is not its offset says the offset after it, always.
    let f = function_of(head.clone(), vec![tree::Stmt::Return(None)]);
    let named = written_in(&f, &cx);
    let first = "void DoThing(Cell p0) // func_000040\n";
    assert!(named.starts_with(first), "{named}");
    let mut entry = head.clone();
    entry.name = "main".to_owned();
    entry.at = 0x80;
    let main = function_of(entry, vec![tree::Stmt::Return(None)]);
    let entered = written_in(&main, &cx);
    let first = "void main(Cell p0) // func_000080\n";
    assert!(entered.starts_with(first), "{entered}");
    // One that is its offset says nothing more, and the form of old never does.
    let unnamed = written_sharp(&f);
    let first = "void func_000040(Cell p0)\n";
    assert!(unnamed.starts_with(first), "{unnamed}");
    let old = written(&main, &names);
    assert!(old.starts_with("void main(var p0)\n"), "{old}");

    // A function with no body is a comment under its offset.
    let mut unread = head;
    unread.incomplete = Some("Widths are underdetermined.".to_owned());
    assert_eq!(
        written_sharp(&function_of(unread.clone(), Vec::new())),
        "// func_000040: no body (Widths are underdetermined.)\n"
    );
    // A long reason goes on under the comment's first line, which names the function.
    unread.incomplete = Some("more than one count of cells ".repeat(5));
    let long = written_in(
        &function_of(unread.clone(), Vec::new()),
        &at(&names, Level::Source),
    );
    assert!(
        long.starts_with("// func_000040: no body (more than one"),
        "{long}"
    );
    assert!(long.contains("\n//   "), "{long}");
    assert!(long.lines().all(|line| line.len() <= 120), "{long}");
    // Off, `head-lay` writes the comment on its one line.
    let off = Context {
        options: Options::default().without(Pass::HeadLay),
        ..at(&names, Level::Source)
    };
    let one = written_in(&function_of(unread, Vec::new()), &off);
    assert_eq!(one.lines().count(), 1, "{one}");
}

#[test]
fn a_listing_of_true_c_sharp_opens_with_one_fact_a_line() {
    let (listing, functions) = read(sample::LISTING);
    let stats = Stats {
        functions: 5,
        incomplete: 1,
        gotos_in: 3,
        gotos_out: 2,
        ..Stats::default()
    };
    let source = |cx: &Context<'_>| {
        let mut writer = SourceWriter::in_context(cx);
        for f in &functions {
            writer.function(f);
        }
        writer.finish(&listing, &stats)
    };
    let names = Names::default();
    let text = source(&at(&names, Level::Structured));
    let words = words(&Options::at(Level::Structured));
    // The legend holds of the words those the text uses, and only those.
    let legend = "// words: Cell is one 64-bit cell of no proved kind, Cells2 two of them;";
    let head = "\
// OpenRage: GTA VI script, program 0x11223344, read from a lifted listing
// level: structured; passes off: none
// lists: none; natives: 3 declared: 2 named by the program itself, 1 by hash
// 5 function(s), 1 with no body, 2 goto(s) left
// imports (2): 0x0A0B0C0D, 0x1A2B3C4D
";
    assert!(text.starts_with(&format!("{head}{legend}")), "{text}");
    assert!(!text.contains("Handle is a value"), "{text}");
    assert!(words.contains("Handle is a value"), "{words}");
    let legend: Vec<&str> = text
        .lines()
        .skip(5)
        .take_while(|line| line.starts_with("//"))
        .collect();
    let head = format!(
        "{head}{}\n\nvoid func_000000(Cell p0, Cell p1)\n",
        legend.join("\n")
    );
    assert!(text.starts_with(&head), "{text}");
    let next = "}\n\nCell func_000100(Cell p0)\n{\n";
    assert!(text.contains(next), "{text}");
    let unread = "\n// func_000300: no body (Widths are underdetermined.)\n";
    assert!(text.contains(unread), "{text}");
    let again = source(&at(&names, Level::Structured));
    assert_eq!(text, again, "the same bytes twice");
    // No path, no date and no token that spans a line: every line of the header is a comment.
    let top: Vec<&str> = text.lines().take_while(|line| !line.is_empty()).collect();
    assert_eq!(top.len(), 5 + legend.len());
    assert!(top.iter().all(|line| line.starts_with("// ")), "{text}");
    assert!(top.iter().all(|line| line.chars().count() <= 120), "{text}");

    // A pass switched off is named, in the order of `Pass::ALL`.
    let off = Options::at(Level::Structured)
        .without(Pass::RoleNames)
        .without(Pass::Gotos);
    let partly = source(&Context::new(&names, Project::empty(), off));
    let said = "\n// level: structured; passes off: gotos, role-names\n";
    assert!(partly.contains(said), "{partly}");

    // The lists that named things are named by their labels.
    let listed = NativeName {
        namespace: Some("LISTED".to_owned()),
        name: "NAMED_BY_THE_LIST".to_owned(),
        ..NativeName::default()
    };
    let mut named = Names {
        natives: Some(NativeDb::from_names("a test's", [(0xBB, listed)])),
        ..Names::default()
    };
    let list = "0x11223344 demo.program\n0x0A0B0C0D shared\n";
    named.read_list("names.txt", list).expect("the list reads");
    let text = source(&at(&named, Level::Structured));
    let head = "\
// OpenRage: GTA VI script, program 0x11223344 (demo.program), read from a lifted listing
// level: structured; passes off: none
// lists: 1 of names, 1 of natives; natives: 3 declared: 1 named by a list, 2 by the program itself, 0 by hash
// 5 function(s), 1 with no body, 2 goto(s) left
// imports (2): shared, 0x1A2B3C4D
";
    assert!(text.starts_with(head), "{text}");
    // What each list named is the conventions' to say, once for every file.
    let said = conventions(&Options::at(Level::Structured), &named, &[]);
    let lists = "- natives: named by `a test's`\n- names: programs from `names.txt` (0 proved by hash, 2 on trust)\n";
    assert!(said.contains(lists), "{said}");
}

#[test]
fn a_header_says_how_each_native_is_shown_what_the_lists_named_and_what_its_words_mean() {
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let stats = Stats::default();
    let mut hashed = BTreeMap::new();
    hashed.insert(0xA1u64, false);
    // ⚠ A compiled program names no native: the ones no list reaches are known by an address alone.
    let compiled = |natives: &BTreeMap<u64, bool>, by_address: usize| {
        let read = Read {
            front: Some(PROGRAM),
            natives,
            by_address,
            counted: "called",
        };
        header(0x1122_3344, &[], &read, &cx, &stats)
    };
    let both =
        "\n// lists: none; natives: 4 called: 1 by hash, 3 by the address of their handler\n";
    let text = compiled(&hashed, 3);
    assert!(text.contains(both), "{text}");
    let addresses = "\n// lists: none; natives: 2 called: 2 by the address of their handler\n";
    let text = compiled(&BTreeMap::new(), 2);
    assert!(text.contains(addresses), "{text}");
    assert!(
        !text.contains("by hash") && !text.contains("itself"),
        "{text}"
    );
    // At most six lines, each a fact and none a word's meaning: those are the legend's.
    assert!(text.lines().count() <= 6, "{text}");
    assert!(!text.contains("words:"), "{text}");

    // What the passes on write, the words say: a pass off takes its sentence with it.
    let all = conventions(&cx.options, &names, &[]);
    assert!(all.contains("unchecked((int)0x89ABCDEF)"), "{all}");
    assert!(all.contains("typeof(T).TypeHandle"), "{all}");
    assert!(all.contains("derived"), "{all}");
    let bare = Options::baseline().without(Pass::Names);
    let said = words(&bare);
    assert!(
        said.starts_with("// words: Cell is one 64-bit cell"),
        "{said}"
    );
    for gone in ["unchecked", "TypeHandle", "derived"] {
        assert!(!said.contains(gone), "{said}");
    }
    // A text read alone says only the words it uses.
    let used = legend(
        &cx.options,
        &names,
        "",
        "    int local_0 = unchecked((int)0x89ABCDEF);\n",
    );
    assert!(used.contains("unchecked((int)0x89ABCDEF)"), "{used}");
    assert!(
        !used.contains("TypeHandle") && !used.contains("Cell is one"),
        "{used}"
    );
    assert!(!legend(&cx.options, &names, "", "    return;\n").contains("Handle"));

    // Each kind of thing a list named is said, by the conventions, with every list.
    let mut named = Names::default();
    named.types.insert(1, "CThing".to_owned());
    named.fields.insert((TypeKey(1), 8), "zq_held".to_owned());
    named.texts.insert(5, "zq_made".to_owned());
    named
        .builtins
        .insert((1, 2), "System.Object.ToString".to_owned());
    named.lists.push("one.tsv".to_owned());
    let read = Read {
        front: None,
        natives: &BTreeMap::new(),
        by_address: 0,
        counted: "called",
    };
    let said = conventions(&cx.options, &named, &[]);
    let kinds =
        "- names: types, fields, the texts of hashes and the runtime's methods from `one.tsv`\n";
    assert!(said.contains(kinds), "{said}");
    for n in 0..40 {
        named.lists.push(format!("list_{n}.tsv"));
    }
    let cx = at(&named, Level::Source);
    let text = header(0x1122_3344, &[], &read, &cx, &stats);
    assert!(text.contains("\n// lists: 41 of names\n"), "{text}");
    assert!(conventions(&cx.options, &named, &[]).contains("`list_39.tsv`"));
    assert!(
        text.lines().all(|line| line.chars().count() <= 120),
        "{text}"
    );
    assert!(text.lines().all(|line| line.starts_with("// ")), "{text}");
}

#[test]
fn an_int_alone_where_32_bits_are_taken_stands_without_its_cast() {
    let names = Names::default();
    let cx = at(&names, Level::Structured);
    let head = kinds(&[
        (Var::Local(0), Kind::I32),
        (Var::Local(1), Kind::Unknown),
        (Var::Local(2), Kind::U32),
    ]);
    let stmt = |s: &Stmt| {
        let mut out = String::new();
        Writer::in_context(&mut out, &cx, &head).simple(s)
    };
    // An argument of a native, an unsigned 32-bit variable and a store of four bytes; an `int` keeps `unchecked((int)...)`.
    let passed = Stmt::Eval(native("USE", vec![high(), param(0)]));
    assert_eq!(stmt(&passed), "DEMO.USE(0x9A3B5C7D, p0)");
    assert_eq!(
        stmt(&assign(Var::Local(0), high())),
        "local_0 = unchecked((int)0x9A3B5C7D)"
    );
    assert_eq!(stmt(&assign(Var::Local(2), high())), "local_2 = 0x9A3B5C7D");
    let store = |kind, value: Expr| Stmt::Store {
        kind,
        addr: param(0),
        offset: 0x10,
        value,
    };
    assert_eq!(
        stmt(&store(StoreKind::I32, high())),
        "p0->f_10 = 0x9A3B5C7D"
    );

    // ⚠ A whole cell keeps the cast, which says what its upper half is.
    assert_eq!(
        stmt(&assign(Var::Local(1), high())),
        "local_1 = unchecked((int)0x9A3B5C7D)"
    );
    assert_eq!(
        stmt(&store(StoreKind::U64, high())),
        "p0->f_10 = unchecked((int)0x9A3B5C7D)"
    );
    let widened = constant_of(0xFFFF_FFFF_9A3B_5C7D, Kind::I64);
    let wide = Stmt::Eval(native("USE", vec![widened]));
    assert_eq!(stmt(&wide), "DEMO.USE(unchecked((int)0x9A3B5C7D))");
    // ⚠ So does an operand: C# would compare, or add, a `uint`.
    let less = Expr::binary(BinOp::Lt, Expr::cast(Scalar::I32, param(0)), high());
    let tested = Stmt::Eval(native("USE", vec![less]));
    assert_eq!(
        stmt(&tested),
        "DEMO.USE((int)p0 < unchecked((int)0x9A3B5C7D))"
    );
    // A small number and a positive one are written as they always were.
    let plain = Stmt::Eval(native("USE", vec![int(-1), int(0x1234_ABCD)]));
    assert_eq!(stmt(&plain), "DEMO.USE(-1, 0x1234ABCD)");

    // A float read as 32 bits is the float where exactly 32 bits are kept.
    let bits = || Expr::cast(Scalar::I32, Expr::Const(Const::f32(-1.0)));
    assert_eq!(stmt(&store(StoreKind::I32, bits())), "p0->f_10 = -1.0f");
    assert_eq!(stmt(&assign(Var::Local(0), bits())), "local_0 = -1.0f");
    let handed = Stmt::Eval(native("USE", vec![bits()]));
    assert_eq!(stmt(&handed), "DEMO.USE(0xBF800000)");

    // `signs` off writes the cast again, and the form of old never dropped it.
    let off = Options::at(Level::Structured).without(Pass::Signs);
    let cx = Context::new(&names, Project::empty(), off);
    let mut out = String::new();
    let cast = Writer::in_context(&mut out, &cx, &head).simple(&passed);
    assert_eq!(cast, "DEMO.USE(unchecked((int)0x9A3B5C7D), p0)");
}

#[test]
fn a_parameter_and_a_result_the_project_proves_32_bits_take_an_int_without_its_cast() {
    use crate::project::{Param, Signature};
    let names = Names::default();
    let param_of = |kind: Kind| Param { kind, cells: 1 };
    let mut project = Project::default();
    let called = Signature {
        params: vec![
            param_of(Kind::Unknown),
            param_of(Kind::U32),
            param_of(Kind::I32),
        ],
        returns: 0,
        result: Kind::Unknown,
    };
    let own = Signature {
        params: vec![param_of(Kind::Unknown)],
        returns: 1,
        result: Kind::Hash,
    };
    project
        .signatures
        .insert(FunctionKey::new(0x1122_3344, 0x100), called);
    project
        .signatures
        .insert(FunctionKey::new(0x1122_3344, 0x40), own);
    let cx = Context::new(&names, &project, Options::at(Level::Structured));
    let call = |args: Vec<Expr>| {
        let callee = Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        };
        simple(Stmt::Eval(Expr::Call {
            callee,
            args,
            returns: Some(0),
        }))
    };
    let mut head = head();
    head.returns = Returns::Cell;
    let body = vec![
        call(vec![high(), high(), high()]),
        // ⚠ An argument of two cells where the signature has one: nothing after it answers a parameter.
        call(vec![Expr::ZeroSlots(2), high()]),
        tree::Stmt::Return(Some(high())),
    ];
    let f = function_of(head, body);
    let text = written_in(&f, &cx);
    let expected = "\
uint func_000040(Cell p0)
{
    func_000100(unchecked((int)0x9A3B5C7D), 0x9A3B5C7D, unchecked((int)0x9A3B5C7D));
    func_000100(default(Cells2), unchecked((int)0x9A3B5C7D));
    return 0x9A3B5C7D;
}
";
    assert_eq!(text, expected);

    // With no project nothing is proved of either: every cast stays.
    let alone = written_in(&f, &at(&names, Level::Structured));
    assert!(
        alone.contains(
            "    func_000100(unchecked((int)0x9A3B5C7D), unchecked((int)0x9A3B5C7D), unchecked((int)0x9A3B5C7D));\n"
        ),
        "{alone}"
    );
    assert!(
        alone.contains("    return unchecked((int)0x9A3B5C7D);\n"),
        "{alone}"
    );
}

#[test]
fn values_of_one_type_boxed_to_be_compared_or_converted_read_as_the_operator_and_the_cast() {
    let (small, wide) = (
        TypeKey(0x0000_0001_0000_0E01),
        TypeKey(0x0000_0001_0000_0E02),
    );
    let mut project = Project::default();
    let enumeration = |byte_size: u32, constants: Vec<i64>| crate::project::TypeFacts {
        flags: 0x08,
        byte_size,
        constants,
        ..Default::default()
    };
    project.types.insert(small, enumeration(2, vec![0, 1]));
    project.types.insert(wide, enumeration(4, vec![0, 1]));
    let boxed = |ty: TypeKey, v: Expr| intrinsic(&format!("box<{ty}>"), vec![v]);
    let builtin = |path: &str, args: Vec<Expr>| Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 0,
            method: 0,
        },
        args,
        returns: Some(1),
    };
    let equals = |a: TypeKey, b: TypeKey| {
        let args = vec![boxed(a, local(0)), boxed(b, local(1))];
        builtin("System.Object.Equals", args)
    };
    let converted = |ty: TypeKey| builtin("System.Convert.ToInt32", vec![boxed(ty, local(0))]);
    let names = Names::default();
    let written = |e: &Expr, options: Options, cond: bool| {
        let cx = Context::new(&names, &project, options);
        let head = head();
        let mut out = String::new();
        let mut writer = Writer::in_context(&mut out, &cx, &head);
        match cond {
            true => writer.cond(e, 0),
            false => writer.expr(e, 0),
        }
    };
    let on = Options::default();
    let tested = Expr::binary(
        BinOp::Ne,
        Expr::cast(Scalar::U32, equals(small, small)),
        int(0),
    );
    assert_eq!(written(&tested, on, true), "local_0 == local_1");
    assert_eq!(written(&converted(small), on, false), "(int)local_0");
    // A number boxed and converted back is the `int` it is written as.
    let number = builtin("System.Convert.ToInt32", vec![boxed(small, int(7))]);
    assert_eq!(written(&number, on, false), "7");
    // Two types, an enum of four bytes that may hold a value past an `int`'s, and the name off.
    let apart = equals(small, wide);
    assert!(
        written(&apart, on, false).contains("Equals("),
        "{}",
        written(&apart, on, false)
    );
    assert!(written(&converted(wide), on, false).contains("ToInt32("));
    let off = on.without(Pass::Boxing);
    assert!(written(&equals(small, small), off, false).contains("Equals("));
}

#[test]
fn the_bits_of_a_round_float_in_a_constant_of_no_proved_kind_are_said_beside_it() {
    assert_eq!(sharp(&int(0x3F80_0000)), "0x3F800000 /* 1.0f */");
    assert_eq!(
        sharp(&int(0xBF80_0000u32 as i32)),
        "unchecked((int)0xBF800000) /* -1.0f */"
    );
    // Bits of no round float, a float, and a hash say nothing more.
    assert_eq!(sharp(&high()), "unchecked((int)0x9A3B5C7D)");
    assert!(!sharp(&constant_of(0x3F80_0000, Kind::F32)).contains("/*"));
    assert!(!sharp(&constant_of(0x3F80_0000, Kind::Hash)).contains("/*"));
}

#[test]
fn a_likely_text_is_written_only_where_the_likely_readings_are() {
    let head = head();
    let mut names = Names::default();
    names
        .likely_texts
        .insert(0x5A5A_1234, Some("zqlikely".to_owned()));
    let written = |cx: &Context<'_>, e: &Expr| {
        let mut out = String::new();
        Writer::in_context(&mut out, cx, &head).expr(e, 0)
    };
    let cx = at(&names, Level::Source);
    assert_eq!(written(&cx, &int(0x5A5A_1234)), "Hash(\"zqlikely\")");
    // A constant a native's parameter vouches for is written by a stated text alone.
    let options = Options::at(Level::Source).without(Pass::HashValues);
    let off = Context::new(&names, Project::empty(), options);
    let vouched = constant_of(0x5A5A_1234, Kind::Hash);
    assert!(
        !written(&off, &vouched).contains("Hash("),
        "{}",
        written(&off, &vouched)
    );
    assert!(!written(&off, &int(0x5A5A_1234)).contains("Hash("));
    let exact = Options::at(Level::Source).profiled(crate::options::Profile::Exact);
    let exact = Context::new(&names, Project::empty(), exact);
    assert!(!written(&exact, &vouched).contains("Hash("));
    // A case of a switch on a hash, the same way.
    let case = tree::Case {
        labels: vec![Some(0x5A5A_1234)],
        body: vec![tree::Stmt::Break],
    };
    let value = param(0);
    let switch = vec![tree::Stmt::Switch {
        value,
        cases: vec![case],
    }];
    let f = function_of(kinds(&[(Var::Param(0), Kind::Hash)]), switch);
    let labelled = written_in(&f, &cx);
    assert!(labelled.contains("case Hash(\"zqlikely\"):"), "{labelled}");
    let unlabelled = written_in(&f, &exact);
    assert!(unlabelled.contains("case 0x5A5A1234:"), "{unlabelled}");
    // A switch on hex labels, the same way.
    let f = function_of(kinds(&[(Var::Param(0), Kind::U32)]), switch_of_param());
    let labelled = written_in(&f, &cx);
    assert!(labelled.contains("case Hash(\"zqlikely\"):"), "{labelled}");
    let unlabelled = written_in(&f, &exact);
    assert!(unlabelled.contains("case 0x5A5A1234:"), "{unlabelled}");
}

/// A switch on the first parameter with one label, 0x5A5A1234.
fn switch_of_param() -> Vec<tree::Stmt> {
    let case = tree::Case {
        labels: vec![Some(0x5A5A_1234)],
        body: vec![tree::Stmt::Break],
    };
    vec![tree::Stmt::Switch {
        value: param(0),
        cases: vec![case],
    }]
}

#[test]
fn a_header_names_the_places_a_natives_list_typed_on_its_one_line_of_natives() {
    use crate::ir::FunctionKey;
    let mut project = Project::default();
    for at in 0..20u32 {
        let key = FunctionKey::new(0x1122_3344, 0x1000 + at * 0x10);
        project.stated.cells.insert(key, BTreeSet::from([0]));
    }
    let names = Names {
        natives: Some(or_io::gta5::script::natives::NativeDb::from_names(
            "n.json",
            Vec::new(),
        )),
        ..Names::default()
    };
    let read = Read {
        front: None,
        natives: &BTreeMap::new(),
        by_address: 0,
        counted: "called",
    };
    let stats = Stats::default();
    let options = Options::at(Level::Source);
    let cx = Context::new(&names, &project, options);
    let head = header(0x1122_3344, &[0x0A0B_0C0D], &read, &cx, &stats);
    let lines: Vec<&str> = head.lines().collect();
    // The program, the level, the lists with the places, the functions, the imports: one line each.
    assert_eq!(lines.len(), 5, "{head}");
    assert!(
        lines.iter().all(|line| line.chars().count() <= 120),
        "{head}"
    );
    let line = lines[2];
    assert!(
        line.contains("; stated by it: func_001000 p0, func_001010 p0"),
        "{line}"
    );
    assert!(line.ends_with(" more"), "{line}");
    // Where not one place fits, the line counts them.
    let mut long_names = Names {
        natives: Some(or_io::gta5::script::natives::NativeDb::from_names(
            "n.json",
            Vec::new(),
        )),
        ..Names::default()
    };
    let first = FunctionKey::new(0x1122_3344, 0x1000);
    (long_names.functions).insert(
        first,
        "a_function_whose_name_is_too_long_for_the_line".repeat(2),
    );
    let long_cx = Context::new(&long_names, &project, options);
    let long = header(0x1122_3344, &[], &read, &long_cx, &stats);
    let line = long.lines().nth(2).unwrap_or_default();
    assert!(line.ends_with("; 20 place(s) stated by it"), "{long}");
    assert_eq!(long.lines().count(), 4, "{long}");
    // What a place so named is is the conventions' to say, and a text read alone's legend says it.
    let text = "void f()\n{\n}\n";
    let said = |head: &str| legend(&options, &names, head, text).replace("\n//   ", " ");
    assert!(said(&head).contains("as stated by it, by the natives list (func_X"));
    assert!(said(&long).contains("as stated by it, by the natives list (func_X"));
    let plain = header(0x1122_3344, &[], &read, &at(&names, Level::Source), &stats);
    assert!(!plain.contains("stated"), "{plain}");
    assert!(!legend(&options, &names, &plain, text).contains("stated by it"));
    // With `native-types` off no place is named.
    let off = Context::new(&names, &project, options.without(Pass::NativeTypes));
    assert!(!header(0x1122_3344, &[], &read, &off, &stats).contains("stated"));
    // Even with a long natives line, stated places stay on one line so the header stays <= 6 lines.
    let many_natives: BTreeMap<u64, bool> = (1..=40u64).map(|h| (h, false)).collect();
    let busy = Read {
        front: Some(PROGRAM),
        natives: &many_natives,
        by_address: 5,
        counted: "called",
    };
    let busy_head = header(0x1122_3344, &[0x0A0B_0C0D], &busy, &cx, &stats);
    assert!(busy_head.lines().count() <= 6, "{busy_head}");
    assert!(busy_head.contains("func_001000 p0"), "{busy_head}");
}

#[test]
fn a_header_says_a_likely_list_holds_guesses_and_whether_it_writes_them() {
    let one = or_io::hash::literal_string_hash(b"zq_header_likely");
    let mut names = Names::default();
    let list = format!("hash32\ttext\tlikely\n0x{one:08X}\tzq_header_likely\n");
    assert_eq!(names.read_list("likely.tsv", &list), Ok(1));
    let stats = Stats::default();
    let read = Read {
        front: None,
        natives: &BTreeMap::new(),
        by_address: 0,
        counted: "called",
    };
    let cx = at(&names, Level::Source);
    // What each list named is said once, among the conventions, and never in a source's header.
    let head = header(0x1122_3344, &[], &read, &cx, &stats);
    assert!(!head.contains("likely.tsv"), "{head}");
    let text = conventions(&cx.options, &names, &[]);
    assert!(!text.contains("proved by hash"), "{text}");
    let written = "`likely.tsv` (1 likely text(s), guesses a hash may meet by chance, written \
                   where hash-values is on)";
    assert!(text.contains(written), "{text}");
    assert!(text.contains("names: the texts of hashes from"), "{text}");
    let exact = Options::at(Level::Source).profiled(crate::options::Profile::Exact);
    let text = conventions(&exact, &names, &[]);
    let unwritten = "`likely.tsv` (1 likely text(s), guesses a hash may meet by chance, none \
                     written: hash-values is off)";
    assert!(text.contains(unwritten), "{text}");
    assert!(!text.contains("the texts of hashes"), "{text}");
    assert_eq!(
        names.sources(),
        ["`likely.tsv` (1 likely text(s), guesses a hash may meet by chance)"]
    );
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

#[test]
fn an_int_constant_handed_to_a_slot_whose_every_function_takes_32_bits_stands_without_its_cast() {
    let owner = TypeKey(0xA0A0_0010);
    let held = FunctionKey::new(0x1122_3344, 0x200);
    let mut project = Project::default();
    let mut facts = TypeFacts::default();
    facts.slots.insert(3, held);
    project.types.insert(owner, facts);
    let one = |kind: Kind| Param { kind, cells: 1 };
    let params = vec![
        one(Kind::Unknown),
        one(Kind::U32),
        one(Kind::I32),
        one(Kind::Unknown),
    ];
    project.slot_params.insert(held, params);
    let call = Expr::Call {
        callee: Callee::Virtual {
            class: owner.to_string(),
            method: "Method_3".to_owned(),
            ty: owner.to_string(),
            slot: 3,
        },
        args: vec![param(0), high(), high(), high()],
        returns: Some(0),
    };
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::at(Level::Structured));
    assert_eq!(
        sharp_in(&head(), &cx, &call),
        format!(
            "{owner}.Method_3(p0, 0x9A3B5C7D, unchecked((int)0x9A3B5C7D), unchecked((int)0x9A3B5C7D))"
        )
    );
    // ⚠ Of a slot no line states the parameters of, the cast says how the cell is filled.
    assert_eq!(
        sharp_in(&head(), &at(&names, Level::Structured), &call),
        format!(
            "{owner}.Method_3(p0, unchecked((int)0x9A3B5C7D), unchecked((int)0x9A3B5C7D), unchecked((int)0x9A3B5C7D))"
        )
    );
}

#[test]
fn a_switch_on_a_field_of_an_enum_whose_every_value_a_list_names_is_labelled_by_its_members() {
    use crate::project::FieldFacts;
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 4,
        flags: 0x08,
        constants: vec![1, 2, 3],
        ..TypeFacts::default()
    };
    project.types.insert(mode, facts);
    let field = FieldFacts {
        offset: 0x10,
        bytes: 4,
        kind: Kind::Value {
            ty: mode.to_string(),
            cells: 1,
        },
    };
    project.fields.insert(owner, vec![field]);
    let mut names = Names::default();
    names.types.insert(mode.0, "ZqMode".to_owned());
    names.enum_members.insert((mode, 1), "zqFirst".to_owned());
    names.enum_members.insert((mode, 2), "zqSecond".to_owned());
    let read = Expr::cast(
        Scalar::I32,
        Expr::sugar(
            ExprSugar::Field { owner },
            load(Scalar::I32, param(0), 0x10),
        ),
    );
    let case = |label: i64| tree::Case {
        labels: vec![Some(label)],
        body: vec![simple(Stmt::Eval(native("USE", vec![]))), tree::Stmt::Break],
    };
    let switch = |labels: &[i64]| {
        let cases = labels.iter().map(|label| case(*label)).collect();
        function_of(
            head(),
            vec![tree::Stmt::Switch {
                value: read.clone(),
                cases,
            }],
        )
    };
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&switch(&[1, 2]), &cx);
    assert!(text.contains("    switch (p0.f_10)\n"), "{text}");
    assert!(text.contains("        case ZqMode.zqFirst:\n"), "{text}");
    assert!(text.contains("        case ZqMode.zqSecond:\n"), "{text}");
    // ⚠ With `enums` off one value no list names leaves every label the number it is.
    let unnamed = Options::default().without(Pass::Enums);
    let text = written_in(&switch(&[1, 3]), &Context::new(&names, &project, unnamed));
    assert!(text.contains("        case 1:\n"), "{text}");
    assert!(!text.contains("ZqMode."), "{text}");
    // With `kinds` off the labels are numbers.
    let off = Context::new(&names, &project, Options::default().without(Pass::Kinds));
    let text = written_in(&switch(&[1, 2]), &off);
    assert!(text.contains("        case 1:\n"), "{text}");
    // ⚠ Of two values of one name the declaration writes the first a member, the second a number:
    // so does every label.
    let mut twice = names.clone();
    twice.enum_members.insert((mode, 2), "zqFirst".to_owned());
    let cx = Context::new(&twice, &project, unnamed);
    let text = written_in(&switch(&[1, 2]), &cx);
    assert!(text.contains("        case 2:\n"), "{text}");
    assert_eq!(text.matches("case ZqMode.zqFirst:").count(), 0, "{text}");
    // A value a list names but no constant of the type states is no member either.
    let mut stated = project.clone();
    if let Some(facts) = stated.types.get_mut(&mode) {
        facts.constants = vec![1];
    }
    let cx = Context::new(&names, &stated, unnamed);
    let text = written_in(&switch(&[1, 2]), &cx);
    assert!(text.contains("        case 2:\n"), "{text}");
}

#[test]
fn a_local_named_by_its_kind_is_said_apart_from_the_names_derived() {
    let kinds = crate::passes::values::locals::KINDS_SAID;
    let only = Options::at(Level::Source)
        .without(Pass::Names)
        .without(Pass::RoleNames)
        .without(Pass::NativeParams);
    let said = words(&only).replace("\n//   ", " ");
    assert!(said.contains(kinds) && !said.contains(DERIVED), "{said}");
}

#[test]
fn a_variable_no_text_names_is_declared_nowhere() {
    // `local_1` is assigned only in what the compiler added, which the source level writes as nothing.
    let set = |n: u32| simple(assign(Var::Local(n), int(1)));
    let read = |n: u32| simple(Stmt::Eval(native("USE", vec![local(n)])));
    let hidden = tree::Stmt::Sugar(Box::new(tree::Sugar::Hidden(vec![set(1)])));
    let branch = tree::Stmt::If {
        cond: param(0),
        then: vec![set(0), set(1), hidden],
        els: vec![set(0)],
    };
    let f = function_of(head(), vec![branch, read(0)]);
    let names = Names::default();
    let below = written_in(&f, &at(&names, Level::Structured));
    let text = written_in(&f, &at(&names, Level::Source));
    assert!(below.contains("local_1"), "{below}");
    assert!(text.contains("local_1 = 1;"), "{text}");
    // Assigned in the text once, it is declared where it is first assigned; only once hoisted does the rule speak.
    let hoisted = function_of(
        head(),
        vec![
            tree::Stmt::If {
                cond: param(0),
                then: vec![
                    set(0),
                    tree::Stmt::Sugar(Box::new(tree::Sugar::Hidden(vec![set(2)]))),
                ],
                els: vec![
                    set(0),
                    tree::Stmt::Sugar(Box::new(tree::Sugar::Hidden(vec![set(2)]))),
                ],
            },
            read(0),
            tree::Stmt::Sugar(Box::new(tree::Sugar::Hidden(vec![read(2)]))),
        ],
    );
    let text = written_in(&hoisted, &at(&names, Level::Source));
    assert!(!text.contains("local_2"), "{text}");
    assert!(text.contains("local_0"), "{text}");
    // Off, `declared-used` leaves the earlier form, which declares no variable only code kept out
    // of sight names, and the rest it holds.
    let off = Context {
        options: Options::default().without(Pass::DeclaredUsed),
        ..at(&names, Level::Source)
    };
    let text = written_in(&hoisted, &off);
    assert!(
        !text.contains("local_2") && text.contains("local_0"),
        "{text}"
    );
    let below = written_in(&hoisted, &at(&names, Level::Structured));
    assert!(below.contains("local_2"), "{below}");
}

#[test]
fn a_variable_two_sections_of_a_switch_assign_is_declared_once() {
    let set = |n: i32| simple(assign(Var::Local(4), int(n)));
    let read = || simple(Stmt::Eval(native("USE", vec![local(4)])));
    let case = |label: i64, n: i32| tree::Case {
        labels: vec![Some(label)],
        body: vec![set(n), read(), tree::Stmt::Break],
    };
    let f = function_of(
        head(),
        vec![tree::Stmt::Switch {
            value: param(0),
            cases: vec![case(1, 10), case(2, 20)],
        }],
    );
    let names = Names::default();
    let text = written_in(&f, &at(&names, Level::Source));
    // C# holds the sections in one block, and each is entered at its label: neither assignment
    // declares, as the other section never runs through it, and the name is declared once.
    assert!(!text.contains("Cell local_4 = 10"), "{text}");
    assert_eq!(text.matches("Cell local_4").count(), 1, "{text}");
    assert!(text.contains("            local_4 = 10;\n"), "{text}");
    assert!(text.contains("            local_4 = 20;\n"), "{text}");
}

#[test]
fn a_section_that_reads_what_another_assigns_finds_no_declaration_there() {
    let read = || simple(Stmt::Eval(native("USE", vec![local(4)])));
    let switch = tree::Stmt::Switch {
        value: param(0),
        cases: vec![
            tree::Case {
                labels: vec![Some(1)],
                body: vec![
                    simple(assign(Var::Local(4), int(10))),
                    read(),
                    tree::Stmt::Break,
                ],
            },
            tree::Case {
                labels: vec![Some(2)],
                body: vec![read(), tree::Stmt::Break],
            },
        ],
    };
    let names = Names::default();
    let f = function_of(head(), vec![switch.clone()]);
    let text = written_in(&f, &at(&names, Level::Source));
    // `case 2:` is entered from the switch: the value it reads is the function's, never case 1's.
    assert!(!text.contains("Cell local_4 = 10;"), "{text}");
    assert!(text.contains("    Cell local_4 = 0;\n"), "{text}");
    // One section alone holds every mention: it declares where it assigns first.
    let alone = tree::Stmt::Switch {
        value: param(0),
        cases: vec![
            tree::Case {
                labels: vec![Some(1)],
                body: vec![
                    simple(assign(Var::Local(4), int(10))),
                    read(),
                    tree::Stmt::Break,
                ],
            },
            tree::Case {
                labels: vec![Some(2)],
                body: vec![tree::Stmt::Break],
            },
        ],
    };
    let text = written_in(
        &function_of(head(), vec![alone]),
        &at(&names, Level::Source),
    );
    assert!(text.contains("Cell local_4 = 10;"), "{text}");
    // Assigned before the switch, a variable every section reads is declared there.
    let before = vec![simple(assign(Var::Local(4), int(3))), switch];
    let text = written_in(&function_of(head(), before), &at(&names, Level::Source));
    assert!(text.contains("    Cell local_4 = 3;\n"), "{text}");
}

#[test]
fn a_legend_says_no_sentence_of_a_form_the_text_does_not_use_and_names_the_lists() {
    let mut names = Names::default();
    let options = Options::default();
    let legend = |names: &Names, text: &str| legend(&options, names, "", text);
    let plain = "static void f() { }\n";
    for start in [
        "int p where",
        "E.Member is",
        "switch ((E)x)",
        "a name derived from a list's types",
        "a local given once",
        "ref x handed",
        "a field of the state machine",
    ] {
        assert!(!legend(&names, plain).contains(start), "{start}");
    }
    let used = "async Task f(int p1) { F(ref local_1); Native.DEMO.USE(vehicle); }\n";
    let said = legend(&names, used).replace("\n//   ", " ");
    for start in [
        "int p where",
        "ref x handed",
        "a field of the state machine",
    ] {
        assert!(said.contains(start), "{start} in {said}");
    }
    // A text read alone says what each list it was written with named, and how.
    assert!(!said.contains("the lists:"), "{said}");
    names
        .read_list("demo.tsv", "0x0A0B0C0D shared\n")
        .expect("a names list");
    let said = legend(&names, plain).replace("\n//   ", " ");
    assert!(
        said.contains("the lists: names: ") && said.contains("`demo.tsv` ("),
        "{said}"
    );
}

#[test]
fn a_legend_says_a_local_starts_as_zero_where_any_declaration_gives_none() {
    let names = Names::default();
    let options = Options::default().without(Pass::ZeroInit);
    let said = "a local declared without a value starts as zero";
    let legend = |text: &str| legend(&options, &names, "", text).replace("\n//   ", " ");
    for text in [
        "    Cell local_1;\n",
        "    Cell local_1, local_2;\n    local_2 = F(local_1);\n",
        "    Dictionary<int, int> local_3;\n",
    ] {
        assert!(legend(text).contains(said), "{text}");
    }
    for text in [
        "    Cell local_1 = 0;\n",
        "    return local_1;\n",
        "    F(a, b);\n",
    ] {
        assert!(!legend(text).contains(said), "{text}");
    }
}

#[test]
fn a_bitwise_operator_of_two_comparisons_is_a_truth_of_truths() {
    use crate::reparse;
    let cmp = |n: u32| Expr::binary(BinOp::Eq, param(n), int(0));
    // The code works the operator on 32 bits, as the machine does: no truth by its own kind.
    let worked = |op: BinOp, l: Expr, r: Expr| Expr::Binary {
        op,
        at: Kind::I32,
        l: Box::new(l),
        r: Box::new(r),
    };
    let tested = |op: BinOp, test: BinOp, other: Expr| tree::Stmt::If {
        cond: Expr::binary(test, worked(op, cmp(0), other), int(0)),
        then: vec![tree::Stmt::Return(None)],
        els: Vec::new(),
    };
    let mut two = head();
    two.params = 2;
    let names = Names::default();
    let cx = at(&names, Level::Source);
    for (op, test, said) in [
        (BinOp::Or, BinOp::Ne, "if (p0 == 0 | p1 == 0)"),
        (BinOp::And, BinOp::Eq, "if (!(p0 == 0 & p1 == 0))"),
        (BinOp::Xor, BinOp::Ne, "if (p0 == 0 ^ p1 == 0)"),
    ] {
        let f = function_of(two.clone(), vec![tested(op, test, cmp(1))]);
        let text = written_in(&f, &cx);
        assert!(text.contains(said), "{text}");
        reparse::agrees_source(&f, &text, cx.options, false).expect("the truth reads back");
        // Off, the operator is compared with zero as it was.
        let off = Context {
            options: cx.options.without(Pass::TruthOps),
            ..at(&names, Level::Source)
        };
        let text = written_in(&f, &off);
        assert!(!text.contains(said), "{text}");
    }
    // A comparison and a value of no proved kind are no two truths.
    let f = function_of(two, vec![tested(BinOp::And, BinOp::Ne, param(1))]);
    let text = written_in(&f, &cx);
    assert!(text.contains(") != 0)"), "{text}");
}

#[test]
fn a_local_declared_at_the_top_is_given_its_zero_and_reads_back_as_no_statement() {
    use crate::reparse;
    let set = |n: u32, v: i32| simple(assign(Var::Local(n), int(v)));
    let read = |n: u32| simple(Stmt::Eval(native("USE", vec![local(n)])));
    // `local_1` is assigned only on one way to its read: declared at the top. `local_2` is
    // assigned its zero first, where it is declared.
    let body = vec![
        set(2, 0),
        tree::Stmt::If {
            cond: param(0),
            then: vec![set(1, 5)],
            els: Vec::new(),
        },
        read(1),
        read(2),
    ];
    let f = function_of(head(), body);
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let text = written_in(&f, &cx);
    assert!(text.contains("    Cell local_1 = 0;\n"), "{text}");
    assert!(text.contains("    Cell local_2 = 0;\n"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("the zero declares, and states nothing");
    // The local declared where it is first assigned is that assignment: without it, another statement.
    let dropped = text.replacen("    Cell local_2 = 0;\n", "", 1);
    assert!(
        reparse::agrees_source(&f, &dropped, cx.options, false).is_err(),
        "{dropped}"
    );
    // A zero given where no zero is held is a statement the function does not hold.
    let more = text.replacen(
        "    DEMO.USE(local_1);\n",
        "    local_1 = 0;\n    DEMO.USE(local_1);\n",
        1,
    );
    assert!(
        reparse::agrees_source(&f, &more, cx.options, false).is_err(),
        "{more}"
    );
    // Off, the local is declared with no value, as it was.
    let off = Context {
        options: cx.options.without(Pass::ZeroInit),
        ..at(&names, Level::Source)
    };
    let text = written_in(&f, &off);
    assert!(text.contains("    Cell local_1;\n"), "{text}");
    // The reader takes the zero of a variable declared at the top for no statement, whoever wrote it.
    let zeroed = text.replacen("    Cell local_1;\n", "    Cell local_1 = default;\n", 1);
    reparse::agrees_source(&f, &zeroed, cx.options, false)
        .expect("a zero at the top states nothing");
    // Several of a type on one line, each given the zero of its type.
    for (ty, zero) in [
        ("bool", "false"),
        ("float", "0"),
        ("Bytes4", "0"),
        ("void*", "null"),
        ("Cells3", "default"),
        ("type_0123456789ABCDEF", "default"),
    ] {
        assert_eq!(zero_of(ty), zero, "{ty}");
    }
    let body = vec![
        tree::Stmt::If {
            cond: param(0),
            then: vec![set(1, 5), set(5, 6)],
            els: Vec::new(),
        },
        simple(Stmt::Eval(native("USE", vec![local(1), local(5)]))),
    ];
    let text = written_in(&function_of(head(), body), &cx);
    assert!(
        text.contains("    Cell local_1 = 0, local_5 = 0;\n"),
        "{text}"
    );
}

#[test]
fn indexing_a_new_array_parenthesizes_the_creation_and_reads_back() {
    use crate::reparse;
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let mut h = head();
    h.vars.insert(
        Var::Local(0),
        VarInfo {
            kind: Kind::I32,
            ..VarInfo::new(Width::Cell)
        },
    );
    let new_arr = Expr::NewArray {
        ty: VmType {
            name: "int".to_owned(),
            byte_size: 4,
            id: 0,
            flags: 0,
        },
        len: Box::new(int(1)),
        wrapper: "new_array".to_owned(),
    };
    let elem_store = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_set_u32".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![new_arr.clone(), int(0), int(42)],
        returns: Some(0),
    };
    let elem_read = Expr::Call {
        callee: Callee::Intrinsic {
            name: "array_get_i32".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![new_arr, int(0)],
        returns: Some(1),
    };
    let body = vec![
        simple(Stmt::Eval(elem_store)),
        simple(Stmt::Assign {
            target: Var::Local(0),
            value: elem_read,
        }),
    ];
    let f = function_of(h, body);
    let text = written_in(&f, &cx);
    assert!(text.contains("(new int[1])[0] = 42;"), "{text}");
    assert!(text.contains("local_0 = (int)(new int[1])[0];"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("parenthesized new-array indexing reads back");
}

#[test]
fn header_without_natives_list_does_not_say_stated_by_it() {
    let mut project = Project::default();
    let key = FunctionKey::new(0x1122_3344, 0x1000);
    project.stated.cells.entry(key).or_default().insert(0);
    let names = Names::default();
    let options = Options::at(Level::Source).with(Pass::NativeTypes);
    let cx = Context::new(&names, &project, options);
    let stats = Stats::default();
    let read = Read {
        front: None,
        natives: &BTreeMap::new(),
        by_address: 0,
        counted: "called",
    };
    let head = header(0x1122_3344, &[], &read, &cx, &stats);
    let line = head.lines().nth(2).unwrap_or_default();
    assert!(!line.contains("stated by it"), "{head}");
    assert!(
        line.contains("stated by a natives list: func_001000 p0"),
        "{head}"
    );
    let said = legend(&options, &names, &head, "void f()\n{\n}\n").replace("\n//   ", " ");
    assert!(said.contains("by the natives list (func_X"), "{said}");
}

#[test]
fn try_get_value_writes_out_and_dotnet_bool_methods_omit_zero_test_and_read_back() {
    use crate::reparse;
    let mut names = Names::default();
    let ty = TypeKey(0x1111_2222_3333_4444);
    names.methods.insert((ty, 1), "TryGetValue".to_owned());
    names.methods.insert((ty, 2), "Contains".to_owned());
    let cx = at(&names, Level::Source);
    let mut h = head();
    h.vars.insert(
        Var::Param(0),
        VarInfo {
            kind: Kind::Object(ty.to_string()),
            ..VarInfo::new(Width::Cell)
        },
    );
    h.vars.insert(
        Var::Local(0),
        VarInfo {
            kind: Kind::I32,
            ..VarInfo::new(Width::Cell)
        },
    );
    let try_get = Expr::Call {
        callee: Callee::Virtual {
            class: ty.to_string(),
            method: "Method_1".to_owned(),
            ty: ty.to_string(),
            slot: 1,
        },
        args: vec![
            param(0),
            int(5),
            Expr::Sugar {
                kind: ExprSugar::Ref,
                e: Box::new(Expr::AddrOf {
                    var: Var::Local(0),
                    cell: 0,
                }),
            },
        ],
        returns: Some(1),
    };
    let contains = Expr::sugar(
        ExprSugar::Method,
        Expr::Call {
            callee: Callee::Virtual {
                class: ty.to_string(),
                method: "Method_2".to_owned(),
                ty: ty.to_string(),
                slot: 2,
            },
            args: vec![param(0), int(7)],
            returns: Some(1),
        },
    );
    let cond = Expr::Binary {
        op: BinOp::Ne,
        at: Kind::I32,
        l: Box::new(try_get),
        r: Box::new(int(0)),
    };
    let neg = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::I32,
        l: Box::new(contains),
        r: Box::new(int(0)),
    };
    let body = vec![
        tree::Stmt::If {
            cond,
            then: vec![simple(Stmt::Eval(native("USE", vec![local(0)])))],
            els: Vec::new(),
        },
        tree::Stmt::If {
            cond: neg,
            then: vec![simple(Stmt::Eval(native("USE", vec![int(1)])))],
            els: Vec::new(),
        },
    ];
    let f = function_of(h, body);
    let text = written_in(&f, &cx);
    assert!(text.contains(".TryGetValue(p0, 5, out local_0))"), "{text}");
    assert!(text.contains("if (!p0.Contains(7))"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, cx.project, &names)
        .expect("TryGetValue out and bool-method tests read back");
}

#[test]
fn typed_array_reads_and_widening_casts_elide_redundant_casts_while_bool_and_hash_keep_csharp_types(
) {
    let mut h = kinds(&[
        (Var::Param(0), Kind::Array(Box::new(Kind::I32))),
        (Var::Param(1), Kind::Array(Box::new(Kind::Hash))),
        (Var::Local(0), Kind::U8),
        (Var::Local(1), Kind::I16),
        (Var::Local(2), Kind::Bool),
        (Var::Local(3), Kind::Hash),
        (Var::Local(4), Kind::U32),
        (Var::Local(5), Kind::I32),
        (Var::Local(6), Kind::U64),
    ]);
    h.params = 2;
    let names = Names::default();
    let cx = at(&names, Level::Source);
    // Typed array element reads skip the redundant scalar cast.
    let get_i32 = intrinsic("array_get_i32", vec![param(0), int(0)]);
    let get_hash = intrinsic(
        "array_get_u32",
        vec![param(1), Expr::cast(Scalar::I32, local(7))],
    );
    assert_eq!(sharp_in(&h, &cx, &get_i32), "p0[0]");
    assert_eq!(sharp_in(&h, &cx, &get_hash), "p1[local_7]");
    // Widening casts on narrower integer locals elide; signed -> uint stays.
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::I32, local(0))),
        "local_0"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::U32, local(0))),
        "local_0"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::I32, local(1))),
        "local_1"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::U32, local(1))),
        "(uint)local_1"
    );
    // Bool never drops integer casts under sharp; Hash keeps (int) and drops (uint).
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::I32, local(2))),
        "as_i32(local_2)"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::U32, local(2))),
        "as_u32(local_2)"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::U8, local(2))),
        "(byte)as_i32(local_2)"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::I32, local(3))),
        "(int)local_3"
    );
    assert_eq!(
        sharp_in(&h, &cx, &Expr::cast(Scalar::U32, local(3))),
        "local_3"
    );
    // NewArray length uses implied(I32) to elide redundant (int).
    let arr = Expr::NewArray {
        ty: VmType {
            name: "System.Int32".to_owned(),
            byte_size: 4,
            id: 0,
            flags: 0,
        },
        len: Box::new(Expr::cast(Scalar::I32, local(7))),
        wrapper: "new_array".to_owned(),
    };
    assert_eq!(sharp_in(&h, &cx, &arr), "new int[local_7]");
    // Symmetric `0 == refVar` writes `null == refVar`.
    let zero_eq = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::U64,
        l: Box::new(int(0)),
        r: Box::new(param(0)),
    };
    assert_eq!(sharp_in(&h, &cx, &zero_eq), "null == p0");
    // UnsignedComplement extends to binary bitwise ops on U32/U64.
    let bit_not = |n: i32| Expr::Unary {
        op: UnOp::BitNot,
        e: Box::new(int(n)),
    };
    let u32_and = Expr::Binary {
        op: BinOp::And,
        at: Kind::U32,
        l: Box::new(local(4)),
        r: Box::new(bit_not(16)),
    };
    let u64_and = Expr::Binary {
        op: BinOp::And,
        at: Kind::U64,
        l: Box::new(local(6)),
        r: Box::new(bit_not(16)),
    };
    let i32_and = Expr::Binary {
        op: BinOp::And,
        at: Kind::I32,
        l: Box::new(local(5)),
        r: Box::new(bit_not(16)),
    };
    assert_eq!(sharp_in(&h, &cx, &u32_and), "local_4 & ~16U");
    assert_eq!(sharp_in(&h, &cx, &u64_and), "local_6 & ~16UL");
    assert_eq!(sharp_in(&h, &cx, &i32_and), "local_5 & ~16");
}

#[test]
fn pointer_deref_index_and_is_as_box_for_csharp_and_read_back() {
    use crate::reparse;
    let mut h = kinds(&[(Var::Param(0), Kind::Pointer)]);
    h.params = 2;
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let ty = "type_00000000000000AB";
    let deref = load(Scalar::U64, param(0), 0);
    let indexed = intrinsic("array_get_u64", vec![param(0), int(2)]);
    let ptr_as = intrinsic(&format!("try_cast<{ty}>"), vec![param(0)]);
    let cell_as = intrinsic(&format!("try_cast<{ty}>"), vec![param(1)]);
    let ptr_is = Expr::sugar(
        ExprSugar::Is,
        Expr::Binary {
            op: BinOp::Ne,
            at: Kind::U64,
            l: Box::new(ptr_as.clone()),
            r: Box::new(int(0)),
        },
    );
    let cell_is = Expr::sugar(
        ExprSugar::Is,
        Expr::Binary {
            op: BinOp::Ne,
            at: Kind::U64,
            l: Box::new(cell_as.clone()),
            r: Box::new(int(0)),
        },
    );
    let body = vec![
        simple(assign(Var::Local(0), deref)),
        simple(assign(Var::Local(1), indexed)),
        simple(assign(Var::Local(2), ptr_as)),
        simple(assign(Var::Local(3), cell_as)),
        simple(Stmt::Eval(native("USE", vec![ptr_is, cell_is]))),
    ];
    let f = function_of(h, body);
    let text = written_in(&f, &cx);
    assert!(text.contains("*(Cell*)p0;"), "{text}");
    assert!(text.contains("((Cell*)p0)[2];"), "{text}");
    assert!(
        text.contains(&format!("((object)(Cell)p0) as {ty};")),
        "{text}"
    );
    assert!(text.contains(&format!("((object)p1) as {ty};")), "{text}");
    assert!(
        text.contains(&format!("((object)(Cell)p0) is {ty}, ((object)p1) is {ty}")),
        "{text}"
    );
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("pointer deref/index and boxed is/as read back");
}

#[test]
fn typed_zero_bytes_and_bitwise_truthy_and_default_idioms_read_back() {
    use crate::project::Signature;
    use crate::reparse;
    let ty = "type_00000000000000CD";
    let key = TypeKey::of_name(ty).expect("key");
    let mut project = Project::default();
    project.types.insert(
        key,
        TypeFacts {
            byte_size: 4,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.signatures.insert(
        FunctionKey::new(0x1122_3344, 0x200),
        Signature {
            params: vec![Param {
                kind: Kind::Aggregate(2),
                cells: 2,
            }],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let mut h = kinds(&[
        (Var::Local(0), Kind::I32),
        (
            Var::Local(1),
            Kind::Value {
                ty: ty.to_owned(),
                cells: 1,
            },
        ),
        (Var::Local(3), Kind::Bool),
        (Var::Local(4), Kind::Bool),
    ]);
    let mut vec_info = VarInfo::new(Width::Cells);
    vec_info.kind = Kind::Vector;
    h.vars.insert(Var::Local(2), vec_info);
    let call_default = Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "func_000200".to_owned(),
        },
        args: vec![Expr::ZeroSlots(2)],
        returns: Some(0),
    };
    let select_default = Expr::Select {
        cond: Box::new(local(3)),
        then: Box::new(local(2)),
        els: Box::new(Expr::ZeroSlots(2)),
    };
    let bit_truth = Expr::Binary {
        op: BinOp::Ne,
        at: Kind::I32,
        l: Box::new(Expr::Binary {
            op: BinOp::Or,
            at: Kind::I32,
            l: Box::new(Expr::cast(Scalar::I32, local(3))),
            r: Box::new(Expr::cast(Scalar::I32, local(4))),
        }),
        r: Box::new(int(0)),
    };
    let body = vec![
        simple(Stmt::ZeroBytes {
            addr: address(Var::Local(0), 0),
            bytes: 4,
        }),
        simple(Stmt::ZeroBytes {
            addr: address(Var::Local(1), 0),
            bytes: 4,
        }),
        simple(Stmt::ZeroBytes {
            addr: address(Var::Local(2), 0),
            bytes: 12,
        }),
        simple(Stmt::Eval(call_default)),
        simple(assign(Var::Local(5), select_default)),
        simple(assign(Var::Local(6), bit_truth)),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("int local_0 = default;"), "{text}");
    assert!(text.contains(&format!("{ty} local_1 = default;")), "{text}");
    assert!(text.contains("Vector3 local_2 = default;"), "{text}");
    assert!(text.contains("func_000200(default);"), "{text}");
    assert!(text.contains("local_3 ? local_2 : default;"), "{text}");
    assert!(text.contains("local_3 | local_4;"), "{text}");
    assert!(!text.contains("!= 0"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("typed zero_bytes, default idioms, and bitwise truthy read back");
}

#[test]
fn reference_typed_field_load_compares_with_null_on_both_sides_and_reads_back() {
    use crate::reparse;
    let owner = TypeKey(0x0000_0001_0000_0F01);
    let dict = TypeKey(0x0000_0001_0000_0F02);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x288,
            bytes: 8,
            kind: Kind::Object(dict.to_string()),
        }],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (
            Var::Param(1),
            Kind::Array(Box::new(Kind::Object(dict.to_string()))),
        ),
    ]);
    h.params = 2;
    let field_load = || load(Scalar::U64, param(0), 0x288);
    let arr_elem = || intrinsic("array_get_u64", vec![param(1), Expr::Const(Const::i32(0))]);
    let eq_right = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::U64,
        l: Box::new(field_load()),
        r: Box::new(int(0)),
    };
    let eq_left = Expr::Binary {
        op: BinOp::Ne,
        at: Kind::U64,
        l: Box::new(int(0)),
        r: Box::new(field_load()),
    };
    let gt_zero = Expr::Binary {
        op: BinOp::Gt,
        at: Kind::U64,
        l: Box::new(field_load()),
        r: Box::new(int(0)),
    };
    let elem_eq = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::U64,
        l: Box::new(arr_elem()),
        r: Box::new(int(0)),
    };
    let body = vec![
        tree::Stmt::If {
            cond: eq_right,
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        tree::Stmt::If {
            cond: eq_left,
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        tree::Stmt::If {
            cond: gt_zero,
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        tree::Stmt::If {
            cond: elem_eq,
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("if (p0.f_288 == null)"), "{text}");
    assert!(text.contains("if (null != p0.f_288)"), "{text}");
    assert!(text.contains("if (p0.f_288 != null)"), "{text}");
    assert!(text.contains("if (p1[0] == null)"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("reference field and array element null comparisons read back");
}

#[test]
fn high_bit_hex_into_i32_targets_wraps_in_unchecked_int_and_reads_back() {
    use crate::project::{Param, Signature};
    use crate::reparse;
    let owner = TypeKey(0x0000_0001_0000_0F10);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x2BC,
            bytes: 4,
            kind: Kind::I32,
        }],
    );
    project.signatures.insert(
        FunctionKey::new(0x1122_3344, 0x40),
        Signature {
            params: vec![Param {
                kind: Kind::Object(owner.to_string()),
                cells: 1,
            }],
            returns: 1,
            result: Kind::I32,
        },
    );
    project.signatures.insert(
        FunctionKey::new(0x1122_3344, 0x200),
        Signature {
            params: vec![Param {
                kind: Kind::I32,
                cells: 1,
            }],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Local(0), Kind::I32),
    ]);
    h.returns = Returns::Cell;
    let u32_high = constant_of(0xABD0_9F09, Kind::U32);
    let i32_high = constant_of(0xBE88_C2FE, Kind::I32);
    let call_i32 = Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "func_000200".to_owned(),
        },
        args: vec![u32_high.clone()],
        returns: Some(0),
    };
    let body = vec![
        simple(Stmt::Store {
            kind: StoreKind::I32,
            addr: param(0),
            offset: 0x2BC,
            value: u32_high.clone(),
        }),
        simple(assign(Var::Local(0), i32_high)),
        simple(Stmt::Eval(call_i32)),
        tree::Stmt::Return(Some(u32_high)),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("p0.f_2BC = unchecked((int)0xABD09F09);"),
        "{text}"
    );
    assert!(
        text.contains("int local_0 = unchecked((int)0xBE88C2FE);"),
        "{text}"
    );
    assert!(
        text.contains("func_000200(unchecked((int)0xABD09F09));"),
        "{text}"
    );
    assert!(
        text.contains("return unchecked((int)0xABD09F09);"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("unchecked((int)0x...) into i32 targets reads back");
}

#[test]
fn bool_meeting_integer_in_bitwise_or_ordering_wraps_in_as_i32_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::I32),
        (Var::Param(1), Kind::I32),
        (Var::Param(2), Kind::U64),
        (Var::Local(0), Kind::Bool),
    ]);
    h.params = 3;
    let eq_zero = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::I32,
        l: Box::new(param(0)),
        r: Box::new(int(0)),
    };
    let bit_and = Expr::Binary {
        op: BinOp::Ne,
        at: Kind::I32,
        l: Box::new(Expr::Binary {
            op: BinOp::And,
            at: Kind::I32,
            l: Box::new(eq_zero.clone()),
            r: Box::new(param(1)),
        }),
        r: Box::new(int(0)),
    };
    let bit_or_right = Expr::Binary {
        op: BinOp::Or,
        at: Kind::I32,
        l: Box::new(param(1)),
        r: Box::new(local(0)),
    };
    let ord = Expr::Binary {
        op: BinOp::Lt,
        at: Kind::I32,
        l: Box::new(eq_zero),
        r: Box::new(param(1)),
    };
    let u64_and = Expr::Binary {
        op: BinOp::And,
        at: Kind::U64,
        l: Box::new(local(0)),
        r: Box::new(param(2)),
    };
    let body = vec![
        tree::Stmt::If {
            cond: bit_and,
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        simple(assign(Var::Local(1), bit_or_right)),
        tree::Stmt::If {
            cond: ord,
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        simple(assign(Var::Local(2), u64_and)),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let text = written_in(&f, &cx);
    assert!(text.contains("if ((as_i32(p0 == 0) & p1) != 0)"), "{text}");
    assert!(text.contains("p1 | as_i32(local_0);"), "{text}");
    assert!(text.contains("if (as_i32(p0 == 0) < p1)"), "{text}");
    assert!(text.contains("as_u64(local_0) & p2;"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("bool-to-int coercion in bitwise/ordering ops reads back");
}

#[test]
fn unfixed_address_of_global_array_element_and_object_field_uses_addr_ref_and_reads_back() {
    use crate::reparse;
    let owner = TypeKey(0x0000_0001_0000_0F20);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 8,
            bytes: 12,
            kind: Kind::Unknown,
        }],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::Array(Box::new(Kind::I32))),
        (Var::Local(0), Kind::I32),
    ]);
    h.params = 2;
    let global_addr = Expr::AddrOf {
        var: Var::Global {
            program: 0x1122_3344,
            offset: 0,
            statics: false,
        },
        cell: 0,
    };
    let elem_addr = intrinsic(
        "array_element_address",
        vec![param(1), Expr::Const(Const::i32(0))],
    );
    let field_addr = Expr::ByteOffset {
        addr: Box::new(param(0)),
        offset: Box::new(int(8)),
    };
    let local_addr = address(Var::Local(0), 0);
    let body = vec![
        simple(Stmt::StoreBytes {
            addr: global_addr,
            offset: 0,
            bytes: 4,
            value: int(1),
        }),
        simple(Stmt::ZeroBytes {
            addr: field_addr,
            bytes: 12,
        }),
        simple(Stmt::Eval(native("USE", vec![elem_addr, local_addr]))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("store_bytes(addr(ref Global_0), 0x0, 4, 1);"),
        "{text}"
    );
    assert!(text.contains("zero_bytes(addr(ref p0.f_8), 12);"), "{text}");
    assert!(
        text.contains("DEMO.USE(addr(ref p1[0]), &local_0);"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("addr(ref ...) for unfixed globals, fields and array elements reads back");
}

#[test]
fn switch_on_bytes4_and_cell_casts_scrutinee_by_label_range_and_reads_back() {
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x124,
            bytes: 4,
            kind: Kind::Unknown,
        }],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::Unknown),
        (Var::Param(2), Kind::Unknown),
    ]);
    h.params = 3;
    let case = |label: i64| tree::Case {
        labels: vec![Some(label)],
        body: vec![simple(Stmt::Eval(native("USE", vec![]))), tree::Stmt::Break],
    };
    let field_read = Expr::sugar(
        ExprSugar::Field { owner },
        load(Scalar::I32, param(0), 0x124),
    );
    let body = vec![
        tree::Stmt::Switch {
            value: field_read,
            cases: vec![case(0), case(1)],
        },
        tree::Stmt::Switch {
            value: param(1),
            cases: vec![case(0), case(0x8000_0001)],
        },
        tree::Stmt::Switch {
            value: param(2),
            cases: vec![case(0), case(0x1_0000_0001)],
        },
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("switch ((int)p0.f_124)"), "{text}");
    assert!(text.contains("switch ((uint)p1)"), "{text}");
    assert!(text.contains("switch ((long)p2)"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("switch casts on Bytes4/Cell scrutinees read back");
}

#[test]
fn pointer_global_compares_with_null_and_coalesce_boxes_cell_or_pointer_and_reads_back() {
    use crate::project::ProgramInfo;
    use crate::reparse;
    let mut project = Project::default();
    project.programs.insert(
        0x1122_3344,
        ProgramInfo {
            program: 0x1122_3344,
            global_cells: vec![
                FieldFacts {
                    offset: 0x0,
                    bytes: 8,
                    kind: Kind::Pointer,
                },
                FieldFacts {
                    offset: 0xD0,
                    bytes: 8,
                    kind: Kind::Pointer,
                },
            ],
            ..ProgramInfo::default()
        },
    );
    let mut h = kinds(&[
        (
            Var::Param(0),
            Kind::Object("type_00000000000000AB".to_owned()),
        ),
        (Var::Param(1), Kind::Unknown),
        (Var::Param(2), Kind::Object("System.Object".to_owned())),
    ]);
    h.params = 3;
    h.locals = 5;
    let g_0 = Expr::Var(Var::Global {
        program: 0x1122_3344,
        offset: 0x0,
        statics: false,
    });
    let g_d0 = Expr::Var(Var::Global {
        program: 0x1122_3344,
        offset: 0xD0,
        statics: false,
    });
    let coalesce = |lhs: Expr, rhs: Expr| {
        Expr::sugar(
            ExprSugar::Coalesce,
            Expr::Select {
                cond: Box::new(Expr::binary(BinOp::Ne, lhs.clone(), int(0))),
                then: Box::new(lhs),
                els: Box::new(rhs),
            },
        )
    };
    let body = vec![
        tree::Stmt::If {
            cond: Expr::Binary {
                op: BinOp::Ne,
                at: Kind::Unknown,
                l: Box::new(g_d0),
                r: Box::new(int(0)),
            },
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        simple(assign(Var::Local(0), coalesce(param(0), param(1)))),
        simple(assign(Var::Local(1), coalesce(param(0), g_0.clone()))),
        simple(assign(Var::Local(2), coalesce(param(0), int(0)))),
        simple(assign(Var::Local(3), coalesce(param(2), param(1)))),
        simple(assign(Var::Local(4), coalesce(param(2), g_0))),
        simple(Stmt::Eval(native(
            "USE",
            vec![local(0), local(1), local(2), local(3), local(4)],
        ))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("if (Global_D0 != null)"), "{text}");
    assert!(
        text.contains("p0 ?? (type_00000000000000AB)(object)p1;"),
        "{text}"
    );
    assert!(
        text.contains("p0 ?? (type_00000000000000AB)(object)(Cell)Global_0;"),
        "{text}"
    );
    assert!(text.contains("p0 ?? null;"), "{text}");
    assert!(text.contains("(Cell)(p2 ?? (object)p1);"), "{text}");
    assert!(
        text.contains("(Cell)(p2 ?? (object)(Cell)Global_0);"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("pointer global null comparison and boxed coalesce read back");
}

#[test]
fn bitwise_64_bit_sign_mismatch_casts_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::U64),
        (Var::Param(1), Kind::I64),
        (Var::Param(2), Kind::I32),
        (Var::Local(0), Kind::U64),
        (Var::Local(1), Kind::I64),
        (Var::Local(2), Kind::U64),
    ]);
    h.params = 3;
    h.locals = 3;
    let to_i64 = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Convert.ToInt64".to_owned(),
            ty: 1,
            method: 0,
        },
        args: vec![param(2)],
        returns: Some(1),
    };
    let shl_i64 = Expr::Binary {
        op: BinOp::Shl,
        at: Kind::I64,
        l: Box::new(int(1)),
        r: Box::new(param(2)),
    };
    let body = vec![
        simple(assign(
            Var::Local(0),
            Expr::Binary {
                op: BinOp::Or,
                at: Kind::U64,
                l: Box::new(param(0)),
                r: Box::new(to_i64),
            },
        )),
        simple(assign(
            Var::Local(1),
            Expr::Binary {
                op: BinOp::And,
                at: Kind::I64,
                l: Box::new(param(1)),
                r: Box::new(param(0)),
            },
        )),
        simple(assign(
            Var::Local(2),
            Expr::Binary {
                op: BinOp::Or,
                at: Kind::U64,
                l: Box::new(param(0)),
                r: Box::new(shl_i64),
            },
        )),
        simple(Stmt::Eval(native(
            "USE",
            vec![local(0), local(1), local(2)],
        ))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let text = written_in(&f, &cx);
    assert!(
        text.contains("p0 | (ulong)System.Convert.ToInt64(p2);"),
        "{text}"
    );
    assert!(text.contains("p1 & (long)p0;"), "{text}");
    assert!(text.contains("p0 | (ulong)(1L << p2);"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("64-bit bitwise sign-mismatch casts read back");
}

#[test]
fn enum_convert_and_cast_of_cell_or_bytes4_inserts_primitive_cast_and_reads_back() {
    use crate::project::TypeFacts;
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let signed_enum = TypeKey(0xE1);
    let unsigned_enum = TypeKey(0xE2);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x10,
            bytes: 4,
            kind: Kind::Unknown,
        }],
    );
    project.types.insert(
        signed_enum,
        TypeFacts {
            byte_size: 4,
            flags: 0x08,
            constants: vec![0, 1, 2],
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        unsigned_enum,
        TypeFacts {
            byte_size: 4,
            flags: 0x08,
            constants: vec![0xC3D2_E1F0],
            ..TypeFacts::default()
        },
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::Unknown),
        (Var::Param(2), Kind::I32),
    ]);
    h.params = 3;
    let conv_field = Expr::sugar(
        ExprSugar::Convert,
        intrinsic(
            &format!("cast<{signed_enum}>"),
            vec![Expr::sugar(
                ExprSugar::Field { owner },
                load(Scalar::I32, param(0), 0x10),
            )],
        ),
    );
    let cast_cell = intrinsic(&format!("cast<{unsigned_enum}>"), vec![param(1)]);
    let cast_int = intrinsic(&format!("cast<{signed_enum}>"), vec![param(2)]);
    let body = vec![simple(Stmt::Eval(native(
        "USE",
        vec![conv_field, cast_cell, cast_int],
    )))];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("(type_00000000000000E1)(int)p0.f_10"),
        "{text}"
    );
    assert!(text.contains("(type_00000000000000E2)(uint)p1"), "{text}");
    assert!(text.contains("(type_00000000000000E1)p2"), "{text}");
    assert!(!text.contains("(type_00000000000000E1)(int)p2"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("two-step enum casts on Cell/Bytes4 read back");
}

#[test]
fn int_to_uint_targets_and_narrow_typed_stores_read_back() {
    use crate::project::{Param, Signature, TypeFacts};
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.types.insert(
        owner,
        TypeFacts {
            byte_size: 16,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        owner,
        vec![
            FieldFacts {
                offset: 0,
                bytes: 1,
                kind: Kind::U8,
            },
            FieldFacts {
                offset: 2,
                bytes: 2,
                kind: Kind::U16,
            },
            FieldFacts {
                offset: 4,
                bytes: 4,
                kind: Kind::U32,
            },
        ],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::I32),
        (Var::Param(1), Kind::Array(Box::new(Kind::I32))),
        (Var::Param(2), Kind::Array(Box::new(Kind::U8))),
        (Var::Param(3), Kind::Array(Box::new(Kind::U32))),
        (Var::Param(4), Kind::Unknown),
        (Var::Local(0), Kind::U32),
    ]);
    let mut struct_var = VarInfo::new(Width::Cells);
    struct_var.kind = Kind::Value {
        ty: owner.to_string(),
        cells: 2,
    };
    h.vars.insert(Var::Local(1), struct_var);
    h.params = 5;
    h.locals = 3;
    h.returns = Returns::Cell;
    project.signatures.insert(
        FunctionKey::new(h.program, h.at),
        Signature {
            params: vec![
                Param {
                    kind: Kind::I32,
                    cells: 1,
                },
                Param {
                    kind: Kind::Array(Box::new(Kind::I32)),
                    cells: 1,
                },
                Param {
                    kind: Kind::Array(Box::new(Kind::U8)),
                    cells: 1,
                },
                Param {
                    kind: Kind::Array(Box::new(Kind::U32)),
                    cells: 1,
                },
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                },
            ],
            returns: 1,
            result: Kind::U32,
        },
    );
    let body = vec![
        simple(assign(Var::Local(0), param(0))),
        simple(Stmt::Store {
            kind: StoreKind::U8,
            addr: address(Var::Local(1), 0),
            offset: 0,
            value: int(1),
        }),
        simple(Stmt::Store {
            kind: StoreKind::U16,
            addr: address(Var::Local(1), 0),
            offset: 2,
            value: int(258),
        }),
        simple(Stmt::Store {
            kind: StoreKind::I32,
            addr: address(Var::Local(1), 0),
            offset: 4,
            value: param(0),
        }),
        simple(Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![param(1), int(0), param(4)],
        ))),
        simple(Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![param(3), int(0), param(0)],
        ))),
        simple(Stmt::Eval(intrinsic(
            "array_set_u8",
            vec![param(2), int(0), int(1)],
        ))),
        simple(Stmt::Eval(native("USE", vec![local(0), local(1)]))),
        tree::Stmt::Return(Some(param(0))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("uint local_0 = (uint)p0;"), "{text}");
    assert!(text.contains("local_1.f_0 = 1;"), "{text}");
    assert!(text.contains("local_1.f_2 = 258;"), "{text}");
    assert!(text.contains("local_1.f_4 = (uint)p0;"), "{text}");
    assert!(text.contains("p1[0] = (int)p4;"), "{text}");
    assert!(text.contains("p3[0] = (uint)p0;"), "{text}");
    assert!(text.contains("p2[0] = 1;"), "{text}");
    assert!(text.contains("return (uint)p0;"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("int->uint targets and narrow typed stores read back");

    let no_implied = Options::default().without(Pass::ImpliedCasts);
    let off_cx = Context::new(&names, &project, no_implied);
    let off_text = written_in(&f, &off_cx);
    assert!(off_text.contains("local_1.f_0 = (byte)1;"), "{off_text}");
    assert!(off_text.contains("p2[0] = (byte)1;"), "{off_text}");
    reparse::agrees_source_with(&f, &off_text, no_implied, false, &project)
        .expect("narrow stores with Pass::ImpliedCasts off read back");
}

#[test]
fn zero_bytes_on_implied_this_field_and_addr_of_local_inside_lambda_use_addr_ref_and_read_back() {
    use crate::class::{Method, Role};
    use crate::ir::VmType;
    use crate::project::TypeFacts;
    use crate::reparse;
    use crate::tree::Sugar;
    // Part A (CS0212): `zero_bytes` on a class instance field via `this` with untyped Param(0).
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.types.insert(
        owner,
        TypeFacts {
            byte_size: 40,
            flags: 0,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x10,
            bytes: 24,
            kind: Kind::Unknown,
        }],
    );
    let h = head();
    let field_addr = Expr::ByteOffset {
        addr: Box::new(param(0)),
        offset: Box::new(int(0x10)),
    };
    let member = Method {
        function: function_of(
            h,
            vec![simple(Stmt::ZeroBytes {
                addr: field_addr,
                bytes: 24,
            })],
        ),
        role: Role::Method,
        is_static: false,
        is_async: false,
        slot: None,
        overrides: false,
    };
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let mut out = String::new();
    method(
        &mut out,
        &member,
        Some((owner, "type_00000000000000AB")),
        1,
        &cx,
    );
    assert!(
        out.contains("zero_bytes(addr(ref this.f_10), 24);"),
        "{out}"
    );
    reparse::agrees_source_with(&member.function, &out, cx.options, true, &project)
        .expect("zero_bytes(addr(ref this.f_10), 24) on class receiver reads back");

    // Part B (CS1686): taking the address of a local inside an inlined lambda uses `addr(ref ...)`.
    let closure = VmType {
        name: "type_00000000000000CC".to_owned(),
        byte_size: 16,
        id: 5,
        flags: 0,
    };
    let delegate = VmType {
        name: "System.Delegate".to_owned(),
        byte_size: 32,
        id: 9,
        flags: 0,
    };
    let bind_call = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Ctor".to_owned(),
            ty: 9,
            method: 0,
        },
        args: vec![
            local(1),
            local(0),
            Expr::sugar(
                ExprSugar::Lambda,
                Expr::FunctionRef {
                    program: 0x1122_3344,
                    at: 0x200,
                },
            ),
        ],
        returns: Some(0),
    };
    let binder_body = vec![
        simple(assign(Var::Local(0), Expr::NewObject(closure))),
        simple(Stmt::Store {
            kind: StoreKind::U64,
            addr: local(0),
            offset: 8,
            value: param(0),
        }),
        tree::Stmt::Sugar(Box::new(Sugar::Group {
            kind: tree::Group::Delegate,
            parts: vec![
                assign(Var::Local(1), Expr::NewObject(delegate)),
                Stmt::Eval(bind_call),
            ],
        })),
        simple(Stmt::Eval(native("RUN", vec![local(1)]))),
    ];
    let binder = function_of(head(), binder_body);
    let mut lam_head = head();
    lam_head.at = 0x200;
    lam_head.name = "func_000200".to_owned();
    lam_head.params = 1;
    lam_head.locals = 3;
    let lambda_fn = function_of(
        lam_head,
        vec![
            simple(Stmt::ZeroBytes {
                addr: address(Var::Local(2), 0),
                bytes: 20,
            }),
            simple(Stmt::Eval(native(
                "USE",
                vec![address(Var::Local(2), 0), load(Scalar::U64, param(0), 8)],
            ))),
        ],
    );
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, &lambda_fn);
    let cx_empty = Context::new(&names, Project::empty(), Options::default());
    let sited = bound_in_place(&binder, &lambdas, &cx_empty);
    assert_eq!(sited.iter().copied().collect::<Vec<u32>>(), [0x200]);
    let mut lam_out = String::new();
    method_in(
        &mut lam_out,
        &Method::free(binder.clone()),
        None,
        0,
        &cx_empty,
        &lambdas,
    );
    assert!(
        lam_out.contains("zero_bytes(addr(ref local_2), 20);"),
        "{lam_out}"
    );
    assert!(
        lam_out.contains("DEMO.USE(addr(ref local_2), local_0.f_8);"),
        "{lam_out}"
    );
    reparse::agrees_source_binding(
        &binder,
        &lam_out,
        cx_empty.options,
        cx_empty.project,
        &lambdas,
        &sited,
        &names,
    )
    .expect("addr(ref local) inside inlined lambda reads back");
}

#[test]
fn try_cast_to_value_type_uses_helper_while_is_and_reference_as_stay_operators_and_read_back() {
    use crate::project::TypeFacts;
    use crate::reparse;
    let val_key = TypeKey(0xCD);
    let ref_key = TypeKey(0xAB);
    let val_ty = val_key.to_string();
    let ref_ty = ref_key.to_string();
    let mut project = Project::default();
    project.types.insert(
        val_key,
        TypeFacts {
            byte_size: 16,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        ref_key,
        TypeFacts {
            byte_size: 16,
            flags: 0,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        val_key,
        vec![FieldFacts {
            offset: 0x8,
            bytes: 4,
            kind: Kind::I32,
        }],
    );
    let mut h = kinds(&[(Var::Param(0), Kind::Unknown)]);
    h.params = 1;
    h.locals = 4;
    let as_val = intrinsic(&format!("try_cast<{val_ty}>"), vec![param(0)]);
    let as_val_field = Expr::sugar(
        ExprSugar::Field { owner: val_key },
        load(Scalar::I32, as_val.clone(), 0x8),
    );
    let as_u64 = intrinsic("try_cast<System.UInt64>", vec![param(0)]);
    let as_ref = intrinsic(&format!("try_cast<{ref_ty}>"), vec![param(0)]);
    let is_val = Expr::sugar(
        ExprSugar::Is,
        Expr::Binary {
            op: BinOp::Ne,
            at: Kind::U64,
            l: Box::new(as_val.clone()),
            r: Box::new(int(0)),
        },
    );
    let f = function_of(
        h,
        vec![
            simple(assign(Var::Local(0), as_val)),
            simple(assign(Var::Local(1), as_val_field)),
            simple(assign(Var::Local(2), as_u64)),
            simple(assign(Var::Local(3), as_ref)),
            simple(Stmt::Eval(native(
                "USE",
                vec![is_val, local(0), local(1), local(2), local(3)],
            ))),
        ],
    );
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains(&format!("try_cast<{val_ty}>(p0);")), "{text}");
    assert!(
        text.contains(&format!("try_cast<{val_ty}>(p0).f_8;")),
        "{text}"
    );
    assert!(text.contains("try_cast<ulong>(p0);"), "{text}");
    assert!(
        text.contains(&format!("((object)p0) as {ref_ty};")),
        "{text}"
    );
    assert!(
        text.contains(&format!("((object)p0) is {val_ty}")),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("try_cast<ValueStruct> helper and reference as operator read back");
}

#[test]
fn bool_returning_virtual_and_local_methods_simplify_zero_tests_and_read_back() {
    use crate::project::{Signature, TypeFacts};
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let slot_82_fn = FunctionKey::new(0x1122_3344, 0x300);
    let slot_83_fn = FunctionKey::new(0x1122_3344, 0x310);
    let local_bool_fn = FunctionKey::new(0x1122_3344, 0x320);
    let mut project = Project::default();
    let mut facts = TypeFacts::default();
    facts.slots.insert(82, slot_82_fn);
    facts.slots.insert(83, slot_83_fn);
    project.types.insert(owner, facts);
    project.slot_results.insert(slot_82_fn, Kind::Bool);
    project.signatures.insert(
        slot_83_fn,
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::Bool,
        },
    );
    project.signatures.insert(
        local_bool_fn,
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::Bool,
        },
    );
    let mut h = kinds(&[(Var::Param(0), Kind::Object(owner.to_string()))]);
    h.params = 1;
    h.locals = 2;
    let vcall = |slot: u32| {
        Expr::sugar(
            ExprSugar::Method,
            Expr::Call {
                callee: Callee::Virtual {
                    class: owner.to_string(),
                    ty: owner.to_string(),
                    slot,
                    method: format!("Method_{slot}"),
                },
                args: vec![param(0)],
                returns: Some(1),
            },
        )
    };
    let lcall = Expr::Call {
        callee: Callee::Local {
            at: 0x320,
            name: "func_000320".to_owned(),
        },
        args: Vec::new(),
        returns: Some(1),
    };
    let body = vec![
        tree::Stmt::If {
            cond: Expr::binary(BinOp::Eq, vcall(82), int(0)),
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        tree::Stmt::If {
            cond: Expr::binary(BinOp::Ne, vcall(83), int(0)),
            then: vec![tree::Stmt::Return(None)],
            els: Vec::new(),
        },
        simple(assign(
            Var::Local(0),
            Expr::binary(BinOp::Eq, lcall, int(0)),
        )),
        simple(assign(
            Var::Local(1),
            Expr::binary(BinOp::Ne, vcall(82), int(0)),
        )),
        simple(Stmt::Eval(native("USE", vec![local(0), local(1)]))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("if (!p0.Method_82())"), "{text}");
    assert!(text.contains("if (p0.Method_83())"), "{text}");
    assert!(text.contains("local_0 = !func_000320();"), "{text}");
    assert!(text.contains("local_1 = p0.Method_82();"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("bool-returning virtual and local zero tests read back");
}

#[test]
fn u32_and_hash_values_cast_to_int_for_i32_targets_and_read_back() {
    use crate::project::{Param, Signature};
    use crate::reparse;
    let hash_native = NativeName {
        namespace: Some("PLAYER".to_owned()),
        name: "GET_HASH".to_owned(),
        params: Vec::new(),
        returns: Some("Hash".to_owned()),
    };
    let names = Names {
        natives: Some(NativeDb::from_names("test", [(0x55AA, hash_native)])),
        ..Names::default()
    };
    let mut project = Project::default();
    project.signatures.insert(
        FunctionKey::new(0x1122_3344, 0x40),
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::I32,
        },
    );
    project.signatures.insert(
        FunctionKey::new(0x1122_3344, 0x400),
        Signature {
            params: vec![
                Param {
                    kind: Kind::I32,
                    cells: 1,
                },
                Param {
                    kind: Kind::I32,
                    cells: 1,
                },
            ],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::U32),
        (Var::Param(1), Kind::Array(Box::new(Kind::I32))),
        (Var::Local(0), Kind::I32),
        (Var::Local(1), Kind::I32),
    ]);
    h.params = 2;
    h.locals = 2;
    h.returns = Returns::Cell;
    let get_hash = || Expr::Call {
        callee: Callee::Native {
            namespace: Some("PLAYER".to_owned()),
            name: "GET_HASH".to_owned(),
            hash: 0x55AA,
            rva: 0,
        },
        args: Vec::new(),
        returns: Some(1),
    };
    let take_ints = Expr::Call {
        callee: Callee::Local {
            at: 0x400,
            name: "func_000400".to_owned(),
        },
        args: vec![param(0), get_hash()],
        returns: Some(0),
    };
    let body = vec![
        simple(assign(Var::Local(0), param(0))),
        simple(assign(Var::Local(1), get_hash())),
        simple(Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![param(1), int(0), get_hash()],
        ))),
        simple(Stmt::Eval(take_ints)),
        simple(Stmt::Eval(native("USE", vec![local(0), local(1)]))),
        tree::Stmt::Return(Some(get_hash())),
    ];
    let f = function_of(h, body);
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("int local_0 = (int)p0;"), "{text}");
    assert!(
        text.contains("int local_1 = (int)PLAYER.GET_HASH();"),
        "{text}"
    );
    assert!(text.contains("p1[0] = (int)PLAYER.GET_HASH();"), "{text}");
    assert!(
        text.contains("func_000400((int)p0, (int)PLAYER.GET_HASH());"),
        "{text}"
    );
    assert!(text.contains("return (int)PLAYER.GET_HASH();"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("u32 and Hash values cast to int for i32 targets read back");
}

#[test]
fn array_element_address_field_deref_casts_via_cell_ptr_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (
            Var::Param(0),
            Kind::Array(Box::new(Kind::Value {
                ty: "type_00000000000000EE".to_owned(),
                cells: 4,
            })),
        ),
        (Var::Param(1), Kind::I32),
        (Var::Param(2), Kind::Unknown),
    ]);
    h.params = 3;
    h.locals = 2;
    let managed_elem = intrinsic("array_element_address", vec![param(0), param(1)]);
    let cell_elem = intrinsic("array_element_address", vec![param(2), param(1)]);
    let elem_field_addr = Expr::ByteOffset {
        addr: Box::new(managed_elem),
        offset: Box::new(int(0xC)),
    };
    let boxed = intrinsic("box_at<type_00000000000000CD>", vec![elem_field_addr]);
    let cell_field_read = load(Scalar::I32, cell_elem.clone(), 0);
    let bytes_eq = intrinsic("bytes_equal_24", vec![cell_elem, address(Var::Local(0), 0)]);
    let body = vec![
        simple(assign(Var::Local(0), boxed)),
        simple(assign(Var::Local(1), cell_field_read)),
        simple(Stmt::Eval(native(
            "USE",
            vec![bytes_eq, local(0), local(1)],
        ))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("box_at<type_00000000000000CD>(&((Cell*)(void*)addr(ref p0[p1]))->f_C);"),
        "{text}"
    );
    assert!(
        text.contains("(int)(&((Cell*)(void*)p2)[p1])->f_0;"),
        "{text}"
    );
    assert!(
        text.contains("bytes_equal_24(&((Cell*)(void*)p2)[p1], &local_0)"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("array_element_address pointer casts read back");
}

#[test]
fn object_rhs_casts_to_concrete_non_object_targets_and_reads_back() {
    use crate::project::{FieldFacts, TypeFacts};
    use crate::reparse;
    const OWNER: TypeKey = TypeKey(0x22 << 40);
    let mut project = Project::default();
    project.types.insert(
        OWNER,
        TypeFacts {
            flags: 0,
            home: 0x1122_3344,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        OWNER,
        vec![
            FieldFacts {
                offset: 0x08,
                bytes: 8,
                kind: Kind::String,
            },
            FieldFacts {
                offset: 0x10,
                bytes: 8,
                kind: Kind::Pointer,
            },
            FieldFacts {
                offset: 0x18,
                bytes: 8,
                kind: Kind::Object("System.Object".to_owned()),
            },
            FieldFacts {
                offset: 0x20,
                bytes: 8,
                kind: Kind::Unknown,
            },
        ],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object("System.Object".to_owned())),
        (Var::Param(1), Kind::Object(OWNER.to_string())),
        (Var::Local(0), Kind::String),
        (Var::Local(1), Kind::Unknown),
        (Var::Local(2), Kind::Pointer),
        (Var::Local(3), Kind::Object("System.Object".to_owned())),
    ]);
    h.params = 2;
    h.locals = 4;
    let global = Expr::Var(Var::Global {
        program: 0x1122_3344,
        offset: 0,
        statics: false,
    });
    let coalesce = Expr::sugar(
        ExprSugar::Coalesce,
        Expr::Select {
            cond: Box::new(Expr::Binary {
                op: BinOp::Ne,
                at: Kind::Unknown,
                l: Box::new(param(0)),
                r: Box::new(int(0)),
            }),
            then: Box::new(param(0)),
            els: Box::new(global),
        },
    );
    let field_group = |offset: u32, rhs: Expr| {
        tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
            kind: tree::Group::Field { owner: OWNER },
            parts: vec![Stmt::Store {
                kind: StoreKind::Ref,
                addr: param(1),
                offset,
                value: rhs,
            }],
        }))
    };
    let body = vec![
        simple(assign(Var::Local(0), coalesce.clone())),
        simple(assign(Var::Local(1), coalesce.clone())),
        simple(assign(Var::Local(2), coalesce.clone())),
        simple(assign(Var::Local(3), coalesce.clone())),
        field_group(0x08, coalesce.clone()),
        field_group(0x10, coalesce.clone()),
        field_group(0x18, coalesce.clone()),
        field_group(0x20, coalesce),
        simple(Stmt::Eval(native(
            "USE",
            vec![local(0), local(1), local(2), local(3)],
        ))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("string local_0 = (string)(p0 ?? (object)Global_0);"),
        "{text}"
    );
    assert!(
        text.contains("Cell local_1 = (Cell)(p0 ?? (object)Global_0);"),
        "{text}"
    );
    assert!(
        text.contains("void* local_2 = (void*)(Cell)(p0 ?? (object)Global_0);"),
        "{text}"
    );
    assert!(
        text.contains("object local_3 = p0 ?? (object)Global_0;"),
        "{text}"
    );
    assert!(
        text.contains("p1.f_8 = (string)(p0 ?? (object)Global_0);"),
        "{text}"
    );
    assert!(
        text.contains("p1.f_10 = (void*)(Cell)(p0 ?? (object)Global_0);"),
        "{text}"
    );
    assert!(text.contains("p1.f_18 = p0 ?? (object)Global_0;"), "{text}");
    assert!(
        text.contains("p1.f_20 = (Cell)(p0 ?? (object)Global_0);"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("object-to-target casts read back");
}

#[test]
fn non_native_ref_out_unwraps_and_managed_ref_uses_addr_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Local(0), Kind::I32),
        (Var::Local(1), Kind::Object("MyClass".to_owned())),
        (Var::Local(2), Kind::I32),
    ]);
    h.locals = 3;
    let script_call = Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x300,
            name: "func_000300".to_owned(),
        },
        args: vec![
            Expr::sugar(ExprSugar::Out, address(Var::Local(0), 0)),
            Expr::sugar(ExprSugar::Ref, address(Var::Local(1), 0)),
        ],
        returns: Some(0),
    });
    let native_call = Stmt::Eval(Expr::Call {
        callee: Callee::Native {
            namespace: Some("MISC".to_owned()),
            name: "GET_VAL".to_owned(),
            hash: 0x1234,
            rva: 0,
        },
        args: vec![Expr::sugar(ExprSugar::Out, address(Var::Local(2), 0))],
        returns: Some(0),
    });
    let body = vec![
        tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
            kind: tree::Group::Out,
            parts: vec![assign(Var::Local(0), int(0)), script_call],
        })),
        tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
            kind: tree::Group::Out,
            parts: vec![assign(Var::Local(2), int(0)), native_call],
        })),
        simple(Stmt::Eval(native(
            "USE",
            vec![local(0), local(1), local(2)],
        ))),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("func_000300(&local_0, addr(ref local_1));"),
        "{text}"
    );
    assert!(text.contains("MISC.GET_VAL(out local_2);"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("non-native ref/out unwrap and native out read back");
}

#[test]
fn captured_outer_local_uses_addr_ref_in_outer_method_and_reads_back() {
    use crate::class::Method;
    use crate::ir::VmType;
    use crate::reparse;
    let mut lambda_head = head();
    lambda_head.at = 0x200;
    lambda_head.params = 1;
    lambda_head.vars.insert(
        Var::Param(1),
        VarInfo {
            name: Some("local_0".to_owned()),
            kind: Kind::I32,
            ..VarInfo::new(Width::Cell)
        },
    );
    let lambda_fn = function_of(
        lambda_head,
        vec![tree::Stmt::Return(Some(Expr::Var(Var::Param(1))))],
    );
    let mut h = kinds(&[
        (Var::Local(0), Kind::I32),
        (Var::Local(1), Kind::I32),
        (Var::Local(2), Kind::Object("System.Delegate".to_owned())),
    ]);
    h.locals = 3;
    let bind = tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: tree::Group::Delegate,
        parts: vec![
            assign(
                Var::Local(2),
                Expr::NewObject(VmType {
                    name: "System.Delegate".to_owned(),
                    byte_size: 32,
                    id: 9,
                    flags: 0,
                }),
            ),
            Stmt::Eval(Expr::Call {
                callee: Callee::Builtin {
                    path: "System.Delegate.Ctor".to_owned(),
                    ty: 9,
                    method: 0,
                },
                args: vec![
                    local(2),
                    int(0),
                    Expr::sugar(
                        ExprSugar::Lambda,
                        Expr::FunctionRef {
                            program: 0x1122_3344,
                            at: 0x200,
                        },
                    ),
                ],
                returns: Some(0),
            }),
        ],
    }));
    let binder = function_of(
        h,
        vec![
            simple(assign(Var::Local(0), int(1))),
            simple(assign(Var::Local(1), int(2))),
            bind,
            simple(Stmt::Eval(native(
                "USE",
                vec![
                    address(Var::Local(0), 0),
                    address(Var::Local(1), 0),
                    local(2),
                ],
            ))),
        ],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, &lambda_fn);
    let sited = bound_in_place(&binder, &lambdas, &cx);
    assert_eq!(sited.iter().copied().collect::<Vec<u32>>(), [0x200]);
    let mut text = String::new();
    method_in(
        &mut text,
        &Method::free(binder.clone()),
        None,
        0,
        &cx,
        &lambdas,
    );
    assert!(
        text.contains("USE(addr(ref local_0), &local_1, local_2);"),
        "{text}"
    );
    assert!(
        text.contains("ScriptDelegate local_2 = del(() => local_0);"),
        "{text}"
    );
    reparse::agrees_source_binding(
        &binder, &text, cx.options, &project, &lambdas, &sited, &names,
    )
    .expect("captured outer local addr(ref ...) reads back");
}

#[test]
fn script_call_bool_params_align_after_wide_mismatch_and_read_back() {
    use crate::project::{Param, Signature};
    use crate::reparse;
    let mut project = Project::default();
    project.signatures.insert(
        FunctionKey::new(0x1122_3344, 0x410),
        Signature {
            params: vec![
                Param {
                    kind: Kind::Vector,
                    cells: 2,
                },
                Param {
                    kind: Kind::Bool,
                    cells: 1,
                },
                Param {
                    kind: Kind::Bool,
                    cells: 1,
                },
                Param {
                    kind: Kind::Bool,
                    cells: 1,
                },
            ],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Unknown),
        (Var::Param(1), Kind::Unknown),
        (Var::Param(2), Kind::I32),
    ]);
    h.params = 3;
    let cmp = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::I32,
        l: Box::new(param(2)),
        r: Box::new(int(0)),
    };
    let call = Expr::Call {
        callee: Callee::Local {
            at: 0x410,
            name: "func_000410".to_owned(),
        },
        args: vec![param(0), param(1), int(1), param(2), cmp],
        returns: Some(0),
    };
    let f = function_of(h, vec![simple(Stmt::Eval(call))]);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("func_000410(p0, p1, true, (bool)(Cell)p2, p2 == 0);"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("bool param literals and casts read back");
}

#[test]
fn delegate_spelling_invoke_and_event_casts_read_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object("System.Delegate".to_owned())),
        (Var::Param(1), Kind::Unknown),
        (Var::Param(2), Kind::Pointer),
        (Var::Param(3), Kind::Object("System.Object".to_owned())),
        (
            Var::Local(0),
            Kind::Object("System.MulticastDelegate".to_owned()),
        ),
    ]);
    h.params = 4;
    h.locals = 1;
    let combine = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Combine".to_owned(),
            ty: 1,
            method: 1,
        },
        args: vec![param(0), param(3)],
        returns: Some(1),
    };
    let invoke_typed = intrinsic("invoke_delegate", vec![param(0), param(1)]);
    let invoke_cell = intrinsic("invoke_delegate", vec![param(1), param(2)]);
    let invoke_ptr = intrinsic("invoke_delegate", vec![param(2), param(2)]);
    let invoke_obj = intrinsic("invoke_delegate", vec![param(3), param(1)]);
    let f = function_of(
        h,
        vec![
            simple(assign(Var::Local(0), combine)),
            simple(Stmt::Eval(invoke_typed)),
            simple(Stmt::Eval(invoke_cell)),
            simple(Stmt::Eval(invoke_ptr)),
            simple(Stmt::Eval(invoke_obj)),
            simple(Stmt::Eval(native("USE", vec![local(0)]))),
        ],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("ScriptDelegate p0"), "{text}");
    assert!(
        text.contains("ScriptDelegate local_0 = (ScriptDelegate)System.Delegate.Combine(p0, p3);"),
        "{text}"
    );
    assert!(text.contains("p0(p1);"), "{text}");
    assert!(
        text.contains("((ScriptDelegate)(object)p1)((Cell)p2);"),
        "{text}"
    );
    assert!(
        text.contains("((ScriptDelegate)(object)(Cell)p2)((Cell)p2);"),
        "{text}"
    );
    assert!(text.contains("((ScriptDelegate)p3)(p1);"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("ScriptDelegate spelling and invoke casts read back");
}

#[test]
fn foreach_cells_aggregate_over_concrete_collection_uses_var_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object("MyCollection".to_owned())),
        (Var::Param(1), Kind::Object("System.Object".to_owned())),
        (Var::Local(0), Kind::Aggregate(2)),
        (Var::Local(1), Kind::Aggregate(2)),
        (Var::Local(2), Kind::Aggregate(2)),
    ]);
    h.params = 2;
    h.locals = 3;
    h.vars.get_mut(&Var::Local(0)).unwrap().width = Width::Cells;
    h.vars.get_mut(&Var::Local(1)).unwrap().width = Width::Cells;
    h.vars.get_mut(&Var::Local(2)).unwrap().width = Width::Cells;
    let mk_foreach = |source: Expr, target: Var, body: Vec<tree::Stmt>| {
        let enumerator = Var::Local(10);
        tree::Stmt::Sugar(Box::new(tree::Sugar::Foreach {
            setup: vec![assign(
                enumerator,
                Expr::Call {
                    callee: Callee::Virtual {
                        class: "MyCollection".to_owned(),
                        method: "GetEnumerator".to_owned(),
                        ty: "MyCollection".to_owned(),
                        slot: 1,
                    },
                    args: vec![source],
                    returns: Some(1),
                },
            )],
            cond: Expr::Call {
                callee: Callee::Virtual {
                    class: "IEnumerator".to_owned(),
                    method: "MoveNext".to_owned(),
                    ty: "IEnumerator".to_owned(),
                    slot: 2,
                },
                args: vec![Expr::Var(enumerator)],
                returns: Some(1),
            },
            item: Box::new(assign(
                target,
                Expr::Call {
                    callee: Callee::Virtual {
                        class: "IEnumerator".to_owned(),
                        method: "get_Current".to_owned(),
                        ty: "IEnumerator".to_owned(),
                        slot: 3,
                    },
                    args: vec![Expr::Var(enumerator)],
                    returns: Some(2),
                },
            )),
            body,
            step: None,
            after: Vec::new(),
        }))
    };
    let f = function_of(
        h,
        vec![
            mk_foreach(
                param(0),
                Var::Local(0),
                vec![simple(Stmt::Eval(native("USE", vec![local(0)])))],
            ),
            mk_foreach(
                param(0),
                Var::Local(1),
                vec![simple(Stmt::Eval(native(
                    "USE",
                    vec![Expr::Cell {
                        base: Box::new(local(1)),
                        index: 0,
                    }],
                )))],
            ),
            mk_foreach(
                param(1),
                Var::Local(2),
                vec![simple(Stmt::Eval(native("USE", vec![local(2)])))],
            ),
        ],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("foreach (var local_0 in p0)"), "{text}");
    assert!(text.contains("foreach (Cells2 local_1 in p0)"), "{text}");
    assert!(text.contains("foreach (Cells2 local_2 in p1)"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("foreach var and Cells2 read back");
}

#[test]
fn byte_offset_on_non_pointer_box_and_property_emits_byte_offset_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[(Var::Param(0), Kind::Object("MyEnum".to_owned()))]);
    h.params = 1;
    let boxed = intrinsic("box<Vector3>", vec![param(0)]);
    let prop = Expr::sugar(
        ExprSugar::Property,
        Expr::Call {
            callee: Callee::Virtual {
                class: "MyEnum".to_owned(),
                method: "get_Current".to_owned(),
                ty: "MyEnum".to_owned(),
                slot: 1,
            },
            args: vec![param(0)],
            returns: Some(1),
        },
    );
    let off_box = Expr::ByteOffset {
        addr: Box::new(boxed),
        offset: Box::new(int(8)),
    };
    let off_prop = Expr::ByteOffset {
        addr: Box::new(prop),
        offset: Box::new(int(8)),
    };
    let f = function_of(
        h,
        vec![simple(Stmt::Eval(native("USE", vec![off_box, off_prop])))],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("USE(byte_offset(box<Vector3>(p0), 8), byte_offset(p0.Current, 8));"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("byte_offset on non-pointer calls reads back");
}

#[test]
fn large_unsigned_complement_and_unchecked_ulong_cast_read_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::U64),
        (Var::Param(1), Kind::U32),
        (Var::Local(0), Kind::U64),
        (Var::Local(1), Kind::U32),
        (Var::Local(2), Kind::U64),
    ]);
    h.params = 2;
    h.locals = 3;
    let mask64 = Expr::Unary {
        op: UnOp::BitNot,
        e: Box::new(Expr::Const(Const {
            bits: 0x200_0000_0000,
            kind: Kind::I64,
        })),
    };
    let mask32 = Expr::Unary {
        op: UnOp::BitNot,
        e: Box::new(Expr::Const(Const {
            bits: 0x8000_0000,
            kind: Kind::U32,
        })),
    };
    let neg_const = Expr::Const(Const {
        bits: (-5i64) as u64,
        kind: Kind::I64,
    });
    let f = function_of(
        h,
        vec![
            simple(assign(
                Var::Local(0),
                Expr::Binary {
                    op: BinOp::And,
                    at: Kind::U64,
                    l: Box::new(param(0)),
                    r: Box::new(mask64.clone()),
                },
            )),
            simple(assign(
                Var::Local(1),
                Expr::Binary {
                    op: BinOp::And,
                    at: Kind::U32,
                    l: Box::new(param(1)),
                    r: Box::new(mask32),
                },
            )),
            simple(assign(
                Var::Local(2),
                Expr::Binary {
                    op: BinOp::And,
                    at: Kind::U64,
                    l: Box::new(param(0)),
                    r: Box::new(neg_const),
                },
            )),
            simple(Stmt::Eval(native(
                "USE",
                vec![local(0), local(1), local(2)],
            ))),
        ],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("p0 & ~0x20000000000UL;"), "{text}");
    assert!(text.contains("p1 & ~0x80000000U;"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("large unsigned complement reads back");

    // With UnsignedComplement off, cast_64 wraps `(ulong)~0x20000000000` in `unchecked(...)`.
    let cx_no_comp = Context::new(
        &names,
        &project,
        Options::default().without(Pass::UnsignedComplement),
    );
    let text_no_comp = written_in(&f, &cx_no_comp);
    assert!(
        text_no_comp.contains("unchecked((ulong)~0x20000000000)")
            || text_no_comp.contains("unchecked((ulong)~2199023255552)"),
        "{text_no_comp}"
    );
    reparse::agrees_source_with(&f, &text_no_comp, cx_no_comp.options, false, &project)
        .expect("unchecked((ulong)~...) reads back");
}

#[test]
fn value_type_builtin_method_unwraps_addrof_receiver_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[(Var::Param(0), Kind::I32), (Var::Local(0), Kind::I32)]);
    h.params = 1;
    h.locals = 1;
    let call = Expr::sugar(
        ExprSugar::Method,
        Expr::Call {
            callee: Callee::Builtin {
                path: "System.Int32.GetHashCode".to_owned(),
                ty: 1,
                method: 2,
            },
            args: vec![address(Var::Param(0), 0)],
            returns: Some(1),
        },
    );
    let f = function_of(
        h,
        vec![
            simple(assign(Var::Local(0), call)),
            simple(Stmt::Eval(native("USE", vec![local(0)]))),
        ],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("int local_0 = p0.GetHashCode();"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("value-type builtin method unwrap reads back");
}

#[test]
fn indexer_on_object_receiver_stays_method_call_and_reads_back() {
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object("System.Object".to_owned())),
        (Var::Param(1), Kind::I32),
        (Var::Local(0), Kind::Unknown),
    ]);
    h.params = 2;
    h.locals = 1;
    let call = Expr::sugar(
        ExprSugar::Property,
        Expr::Call {
            callee: Callee::Virtual {
                class: "System.Object".to_owned(),
                method: "get_Item".to_owned(),
                ty: "System.Object".to_owned(),
                slot: 3,
            },
            args: vec![param(0), param(1)],
            returns: Some(1),
        },
    );
    let f = function_of(
        h,
        vec![
            simple(assign(Var::Local(0), call)),
            simple(Stmt::Eval(native("USE", vec![local(0)]))),
        ],
    );
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("Cell local_0 = p0.get_Item(p1);"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("get_Item on object receiver reads back");
}

#[test]
fn listed_delegate_type_make_delegate_and_combine_cast_read_back() {
    use crate::reparse;
    let listed_key = TypeKey(0xDE1E_0000_0000_0001);
    let listed_name = listed_key.to_string();
    let mut names = Names::default();
    names
        .types
        .insert(listed_key.0, "System.Delegate".to_owned());
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(listed_name.clone())),
        (Var::Param(1), Kind::Object("System.Object".to_owned())),
        (Var::Param(2), Kind::I32),
        (Var::Local(0), Kind::Object(listed_name.clone())),
        (Var::Local(1), Kind::Object(listed_name.clone())),
        (Var::Local(2), Kind::Unknown),
    ]);
    h.params = 3;
    h.locals = 3;
    let delegate_ty = VmType {
        name: listed_name,
        byte_size: 32,
        id: 9,
        flags: 0,
    };
    let make_del = tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: tree::Group::Delegate,
        parts: vec![
            assign(Var::Local(0), Expr::NewObject(delegate_ty)),
            Stmt::Eval(Expr::Call {
                callee: Callee::Builtin {
                    path: "System.Delegate.Ctor".to_owned(),
                    ty: 9,
                    method: 0,
                },
                args: vec![
                    local(0),
                    param(1),
                    Expr::BuiltinFunctionRef { ty: 1, method: 2 },
                ],
                returns: Some(0),
            }),
        ],
    }));
    let remove_call = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Remove".to_owned(),
            ty: 1,
            method: 2,
        },
        args: vec![param(0), local(0)],
        returns: Some(1),
    };
    let invoke = intrinsic("invoke_delegate", vec![param(0), param(2)]);
    let get_item = Expr::sugar(
        ExprSugar::Property,
        Expr::Call {
            callee: Callee::Virtual {
                class: listed_key.to_string(),
                method: "get_Item".to_owned(),
                ty: listed_key.to_string(),
                slot: 4,
            },
            args: vec![param(0), param(2)],
            returns: Some(1),
        },
    );
    let f = function_of(
        h,
        vec![
            make_del,
            simple(assign(Var::Local(1), remove_call)),
            simple(Stmt::Eval(invoke)),
            simple(assign(Var::Local(2), get_item)),
            simple(Stmt::Eval(native(
                "USE",
                vec![local(0), local(1), local(2)],
            ))),
        ],
    );
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("ScriptDelegate p0"), "{text}");
    assert!(
        text.contains("ScriptDelegate local_0 = make_delegate(p1, BuiltinFunction(1, 2));"),
        "{text}"
    );
    assert!(
        text.contains(
            "ScriptDelegate local_1 = (ScriptDelegate)System.Delegate.Remove(p0, local_0);"
        ),
        "{text}"
    );
    assert!(text.contains("p0(p2);"), "{text}");
    assert!(text.contains("p0.get_Item(p2)"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("listed System.Delegate, make_delegate, and Remove cast read back");
}

#[test]
fn double_cast_avoided_and_generalized_one_cell_coercions_read_back() {
    use crate::project::{FieldFacts, Param, Signature, TypeFacts};
    use crate::reparse;
    let owner = TypeKey(0xAA00_0000_0000_0001);
    let held = TypeKey(0xAA00_0000_0000_0002);
    let mut names = Names::default();
    names.types.insert(owner.0, "Holder".to_owned());
    names.types.insert(held.0, "MyClass".to_owned());
    let mut project = Project::default();
    project.types.insert(
        owner,
        TypeFacts {
            byte_size: 0x20,
            home: 0x1122_3344,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        held,
        TypeFacts {
            byte_size: 0x10,
            home: 0x1122_3344,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 8,
            bytes: 8,
            kind: Kind::Object(held.to_string()),
        }],
    );
    let callee_key = FunctionKey::new(0x1122_3344, 0x200);
    project.signatures.insert(
        callee_key,
        Signature {
            params: vec![
                Param {
                    kind: Kind::Object(held.to_string()),
                    cells: 1,
                },
                Param {
                    kind: Kind::Object("System.Object".to_owned()),
                    cells: 1,
                },
                Param {
                    kind: Kind::Pointer,
                    cells: 1,
                },
            ],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let self_key = FunctionKey::new(0x1122_3344, 0x40);
    project.signatures.insert(
        self_key,
        Signature {
            params: Vec::new(),
            returns: 1,
            result: Kind::Object(held.to_string()),
        },
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::Object("System.Object".to_owned())),
        (Var::Param(2), Kind::Unknown),
        (Var::Param(3), Kind::Pointer),
        (Var::Param(4), Kind::Object(held.to_string())),
        (
            Var::Param(5),
            Kind::Array(Box::new(Kind::Object(held.to_string()))),
        ),
        (Var::Local(0), Kind::Pointer),
        (Var::Local(1), Kind::Object("System.Object".to_owned())),
        (Var::Local(2), Kind::Object(held.to_string())),
        (Var::Local(3), Kind::Object(held.to_string())),
    ]);
    h.params = 6;
    h.locals = 4;
    h.returns = Returns::Cell;
    let coalesce = Expr::sugar(
        ExprSugar::Coalesce,
        Expr::Select {
            cond: Box::new(param(1)),
            then: Box::new(param(1)),
            els: Box::new(param(4)),
        },
    );
    let field_store = tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: tree::Group::Field { owner },
        parts: vec![Stmt::Store {
            kind: StoreKind::Ref,
            addr: param(0),
            offset: 8,
            value: coalesce,
        }],
    }));
    let arr_set = Stmt::Eval(intrinsic("array_set_ref", vec![param(5), int(0), param(2)]));
    let call_local = Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "func_000200".to_owned(),
        },
        args: vec![param(2), param(3), param(4)],
        returns: Some(0),
    });
    let f = function_of(
        h,
        vec![
            field_store,
            simple(assign(Var::Local(0), param(1))),
            simple(assign(Var::Local(1), param(3))),
            simple(assign(Var::Local(2), param(3))),
            simple(assign(Var::Local(3), constant_of(0, Kind::Pointer))),
            simple(arr_set),
            simple(call_local),
            simple(Stmt::Eval(native(
                "USE",
                vec![local(0), local(1), local(2), local(3)],
            ))),
            tree::Stmt::Return(Some(param(2))),
        ],
    );
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    // Double-cast is avoided: single `(MyClass)(p1 ?? p4)`, never `((MyClass)(Cell)...)`.
    assert!(text.contains("p0.f_8 = (MyClass)(p1 ?? p4);"), "{text}");
    assert!(!text.contains("(Cell)(p1 ?? p4)"), "{text}");
    assert!(text.contains("void* local_0 = (void*)(Cell)p1;"), "{text}");
    assert!(
        text.contains("object local_1 = (object)(Cell)p3;"),
        "{text}"
    );
    assert!(
        text.contains("MyClass local_2 = (MyClass)(object)(Cell)p3;"),
        "{text}"
    );
    assert!(text.contains("MyClass local_3 = null;"), "{text}");
    assert!(text.contains("p5[0] = (MyClass)(object)p2;"), "{text}");
    assert!(
        text.contains("func_000200((MyClass)(object)p2, (object)(Cell)p3, p4);"),
        "{text}"
    );
    assert!(text.contains("return (MyClass)(object)p2;"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("generalized 1-cell coercions read back");
}

#[test]
fn async_method_avoids_unsafe_pointers_and_reads_back() {
    use crate::class::{Method, Role};
    use crate::reparse;
    let mut h = kinds(&[
        (Var::Param(0), Kind::Pointer),
        (Var::Local(0), Kind::Unknown),
    ]);
    h.params = 1;
    h.locals = 1;
    h.returns = Returns::Void;
    let body = vec![
        simple(Stmt::StoreBytes {
            addr: address(Var::Local(0), 0),
            offset: 8,
            bytes: 16,
            value: Expr::ZeroSlots(2),
        }),
        simple(Stmt::Eval(native(
            "USE",
            vec![
                load(Scalar::I32, address(Var::Local(0), 0), 8),
                Expr::ByteOffset {
                    addr: Box::new(param(0)),
                    offset: Box::new(int(0x10)),
                },
                address(Var::Local(0), 0),
            ],
        ))),
    ];
    let func = function_of(h, body);
    let m = Method {
        function: func.clone(),
        role: Role::Method,
        is_static: true,
        is_async: true,
        slot: None,
        overrides: false,
    };
    let names = Names::default();
    let project = Project::default();
    let cx = Context::new(&names, &project, Options::default());
    let mut text = String::new();
    method(&mut text, &m, None, 0, &cx);
    assert!(text.contains("async void func_000040(Cell p0)"), "{text}");
    assert!(!text.contains("void*"), "{text}");
    assert!(!text.contains("->"), "{text}");
    assert!(!text.contains('&'), "{text}");
    assert!(
        text.contains("store_bytes(addr(ref local_0), 0x8, 16, default(Cells2));"),
        "{text}"
    );
    assert!(
        text.contains("(int)load_bytes(addr(ref local_0), 0x8, 4)"),
        "{text}"
    );
    assert!(text.contains("byte_offset_cell(p0, 16)"), "{text}");
    reparse::agrees_source_named(&func, &text, cx.options, &project, &names)
        .expect("safe async emission reads back");
}

#[test]
fn non_pointer_field_arrow_and_byte_offset_use_helpers_and_read_back() {
    use crate::project::{FieldFacts, TypeFacts};
    use crate::reparse;
    let outer = TypeKey(0xBB00_0000_0000_0001);
    let inner = TypeKey(0xBB00_0000_0000_0002);
    let mut project = Project::default();
    project.types.insert(
        outer,
        TypeFacts {
            byte_size: 0x300,
            home: 0x1122_3344,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        inner,
        TypeFacts {
            byte_size: 0x100,
            home: 0x1122_3344,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        outer,
        vec![FieldFacts {
            offset: 8,
            bytes: 8,
            kind: Kind::Object(inner.to_string()),
        }],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(outer.to_string())),
        (Var::Local(0), Kind::I32),
    ]);
    h.params = 1;
    h.locals = 1;
    let field_ref = || {
        Expr::sugar(
            ExprSugar::Field { owner: outer },
            load(Scalar::U64, param(0), 8),
        )
    };
    let f = function_of(
        h,
        vec![
            simple(assign(Var::Local(0), load(Scalar::I32, field_ref(), 0x28))),
            simple(Stmt::Store {
                kind: StoreKind::I32,
                addr: field_ref(),
                offset: 0x28,
                value: local(0),
            }),
            simple(Stmt::Eval(native(
                "USE",
                vec![Expr::ByteOffset {
                    addr: Box::new(field_ref()),
                    offset: Box::new(int(0x238)),
                }],
            ))),
        ],
    );
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(!text.contains("->"), "{text}");
    assert!(
        text.contains("int local_0 = (int)load_bytes(p0.f_8, 0x28, 4);"),
        "{text}"
    );
    assert!(
        text.contains("store_bytes(p0.f_8, 0x28, 4, local_0);"),
        "{text}"
    );
    assert!(text.contains("byte_offset(p0.f_8, 568)"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("non-pointer field arrow and byte_offset read back");
}

#[test]
fn taken_kinds_positional_fallback_keeps_trailing_bool_and_reads_back() {
    use crate::project::{Param, Signature};
    use crate::reparse;
    let mut project = Project::default();
    let target_key = FunctionKey::new(0x1122_3344, 0x300);
    project.signatures.insert(
        target_key,
        Signature {
            params: vec![
                Param {
                    kind: Kind::Unknown,
                    cells: 2,
                },
                Param {
                    kind: Kind::I32,
                    cells: 1,
                },
                Param {
                    kind: Kind::Bool,
                    cells: 1,
                },
            ],
            returns: 0,
            result: Kind::Unknown,
        },
    );
    let mut h = head();
    h.params = 2;
    h.vars.insert(Var::Param(0), VarInfo::new(Width::Cells));
    let mut p1_info = VarInfo::new(Width::Cell);
    p1_info.kind = Kind::I32;
    h.vars.insert(Var::Param(1), p1_info);
    let call = Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x300,
            name: "func_000300".to_owned(),
        },
        args: vec![param(0), param(1), int(1)],
        returns: Some(0),
    });
    let f = function_of(h, vec![simple(call)]);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("func_000300(p0, p1, true);"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("positional fallback trailing bool reads back");
}

#[test]
fn a_typed_value_stored_through_a_pointer_goes_through_a_pointer_to_its_type() {
    use crate::reparse;
    let ty = "type_00000000000000CD";
    let mut h = kinds(&[
        (Var::Param(0), Kind::Pointer),
        (Var::Local(1), Kind::Object(ty.to_owned())),
    ]);
    let mut data = VarInfo::new(Width::Cells);
    data.kind = Kind::Value {
        ty: ty.to_owned(),
        cells: 3,
    };
    h.vars.insert(Var::Local(0), data);
    h.locals = 5;
    let body = vec![
        simple(Stmt::StoreBytes {
            addr: param(0),
            offset: 0,
            bytes: 24,
            value: local(0),
        }),
        simple(Stmt::Store {
            kind: StoreKind::Ref,
            addr: param(0),
            offset: 0,
            value: local(1),
        }),
        simple(Stmt::Store {
            kind: StoreKind::U64,
            addr: param(0),
            offset: 0,
            value: local(4),
        }),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let text = written_in(&f, &cx);
    assert!(text.contains(&format!("*({ty}*)p0 = local_0;")), "{text}");
    assert!(text.contains(&format!("*({ty}*)p0 = local_1;")), "{text}");
    // A cell of no kind is still what an untyped pointer takes.
    assert!(text.contains("*(Cell*)p0 = local_4;"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("a store through a typed pointer reads back");
}
