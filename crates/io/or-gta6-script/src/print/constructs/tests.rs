use super::*;
use crate::class::{Method, Role};
use crate::ir::{Head, StoreKind, VmType};
use crate::print::tests::{
    address, assign, at, constant_of, function_of, head, int, intrinsic, kinds, load, local,
    native, not, param, simple, written_in,
};
use crate::print::{bound_in_place, method, method_in, Lambdas};
use crate::project::FieldFacts;
use crate::tree::{Arm, Label, Sugar};
use crate::{Context, Level, Names, Options, Project};

fn group(kind: Group, parts: Vec<Stmt>) -> tree::Stmt {
    tree::Stmt::Sugar(Box::new(Sugar::Group { kind, parts }))
}

fn sugar(sugar: Sugar) -> tree::Stmt {
    tree::Stmt::Sugar(Box::new(sugar))
}

fn object() -> VmType {
    VmType {
        name: "type_00000000000000AB".to_owned(),
        byte_size: 32,
        id: 7,
        flags: 0,
    }
}

fn local_call(at: u32, args: Vec<Expr>) -> Expr {
    let name = format!("func_{at:06X}");
    Expr::Call {
        callee: Callee::Local { at, name },
        args,
        returns: Some(1),
    }
}

fn builtin(path: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 2,
            method: 0,
        },
        args,
        returns: Some(1),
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

fn used(args: Vec<Expr>) -> tree::Stmt {
    simple(Stmt::Eval(native("USE", args)))
}

/// The lines of a function of the head given between its braces, as the passes of `options` write `body`.
fn lines_in(head: Head, names: &Names, options: Options, body: Vec<tree::Stmt>) -> String {
    let cx = Context::new(names, Project::empty(), options);
    let text = written_in(&function_of(head, body), &cx);
    let open = text.find("{\n").map_or(0, |at| at + 2);
    let close = text.rfind('}').unwrap_or(text.len());
    text[open..close].to_owned()
}

/// The lines of `body` at `Source`, with the passes of `off` switched off, each group written as the statement it is.
// `in-place` is off: these tests read a group's own statement, which that name would write into the next.
fn lines(off: &[Pass], body: Vec<tree::Stmt>) -> String {
    let apart = Options::default().without(Pass::InPlace);
    let options = off.iter().fold(apart, |o, pass| o.without(*pass));
    lines_in(head(), &Names::default(), options, body)
}

/// `e` as the source level writes it with the passes of `off` switched off.
fn text(off: &[Pass], head: &Head, e: Expr) -> String {
    let body = vec![used(vec![e])];
    let options = off
        .iter()
        .fold(Options::default(), |o, pass| o.without(*pass));
    let written = lines_in(head.clone(), &Names::default(), options, body);
    let line = written.lines().last().unwrap_or_default().trim();
    let inner = line
        .strip_prefix("DEMO.USE(")
        .and_then(|l| l.strip_suffix(");"));
    inner.unwrap_or(line).to_owned()
}

#[test]
fn a_store_that_is_no_field_of_the_object_leaves_the_stores_statements() {
    // ⚠ The second store goes through another variable: an initialiser would say it is the object's.
    let parts = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        Stmt::Eval(local_call(0x100, vec![local(0), param(0)])),
        store(StoreKind::Ref, local(0), 0x18, param(0)),
        store(StoreKind::Ref, local(1), 0x18, param(0)),
    ];
    let body = vec![group(Group::Construct, parts), used(vec![local(0)])];
    let expected = "    Cell local_1 = 0;
    Cell local_0 = new type_00000000000000AB(p0);
    local_0.f_18 = p0;
    local_1.f_18 = p0;
    DEMO.USE(local_0);
";
    assert_eq!(lines(&[], body), expected);

    // A second statement that is no call on the object is no constructor: nothing is joined.
    let parts = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        Stmt::Eval(local_call(0x100, vec![param(0), local(0)])),
    ];
    let body = vec![group(Group::Construct, parts), used(vec![local(0)])];
    let apart = "    Cell local_0 = new type_00000000000000AB();
    func_000100(p0, local_0);
    DEMO.USE(local_0);
";
    assert_eq!(lines(&[], body), apart);
}

#[test]
fn a_statement_that_works_on_the_place_it_writes_is_a_compound_assignment() {
    let field = |offset| load(Scalar::U64, param(0), offset);
    let or = |read: Expr| Expr::binary(BinOp::Or, read, int(0x400));
    let compound = |part: Stmt| vec![group(Group::Compound, vec![part])];

    let flagged = store(StoreKind::U64, param(0), 0x30, or(field(0x30)));
    assert_eq!(
        lines(&[], compound(flagged.clone())),
        "    p0.f_30 |= 1024;\n"
    );
    assert_eq!(
        lines(&[Pass::Compound], compound(flagged)),
        "    p0.f_30 = p0.f_30 | 1024;\n"
    );

    let shifted = Expr::Binary {
        op: BinOp::Shl,
        at: Kind::I32,
        l: Box::new(load(Scalar::I32, param(0), 0x10)),
        r: Box::new(int(2)),
    };
    // ⚠ Four bytes through a pointer of no proved type: `<<=` would read as the whole cell.
    let narrow = store(StoreKind::I32, param(0), 0x10, shifted);
    assert_eq!(
        lines(&[], compound(narrow)),
        "    p0.f_10 = (int)p0.f_10 << 2;\n"
    );

    let stepped = |at: Expr| Expr::Binary {
        op: BinOp::Add,
        at: Kind::I64,
        l: Box::new(at),
        r: Box::new(int(1)),
    };
    let step = assign(Var::Local(0), stepped(Expr::cast(Scalar::I64, local(0))));
    assert_eq!(
        lines(&[], compound(step)),
        "    Cell local_0 = 0;\n    local_0++;\n"
    );
    // ⚠ `p0.f_30++` is the step of an `int` there: a whole cell stepped says `+= 1`.
    let counted = store(StoreKind::U64, param(0), 0x30, stepped(field(0x30)));
    assert_eq!(lines(&[], compound(counted)), "    p0.f_30 += 1;\n");

    // ⚠ Another place on the left of the operator is no compound assignment.
    let other = store(StoreKind::U64, param(0), 0x30, or(field(0x38)));
    assert_eq!(
        lines(&[], compound(other)),
        "    p0.f_30 = p0.f_38 | 1024;\n"
    );
    // ⚠ Nor is an address that calls: the one statement would call once where the two call twice.
    let got = || native("GET", vec![]);
    let read = load(Scalar::U64, got(), 0x30);
    let called = store(StoreKind::U64, got(), 0x30, or(read));
    assert_eq!(
        lines(&[], compound(called)),
        "    DEMO.GET()->f_30 = DEMO.GET()->f_30 | 1024;\n"
    );
}

#[test]
fn a_field_its_type_declares_is_written_with_a_dot_and_its_name() {
    let owner = TypeKey(0xAB);
    let mut head = head();
    head.params = 2;
    let body = || {
        let stored = store(StoreKind::I32, param(0), 0x8, param(1));
        let read = Expr::sugar(ExprSugar::Field { owner }, load(Scalar::I32, param(0), 0x8));
        let wide = Expr::LoadBytes {
            addr: Box::new(param(0)),
            offset: 0x10,
            bytes: 16,
        };
        let pair = Expr::sugar(ExprSugar::Field { owner }, wide);
        vec![
            group(Group::Field { owner }, vec![stored]),
            used(vec![read, pair]),
        ]
    };
    let names = Names::default();
    // The field's bytes read as a number are still said: nothing declares it an `int`.
    let read = "    p0.f_8 = (int)p1;
    DEMO.USE((int)p0.f_8, p0.f_10);
";
    assert_eq!(
        lines_in(head.clone(), &names, Options::default(), body()),
        read
    );
    let off = Options::default().without(Pass::Fields);
    let through = "    p0->f_8 = (int)p1;
    DEMO.USE((int)p0->f_8, (Cells2)p0->f_10);
";
    assert_eq!(lines_in(head.clone(), &names, off, body()), through);

    // A field declared an `int` is read bare, and one the user named goes by that name.
    let mut named = Names::default();
    named.fields.insert((owner, 0x8), "count".to_owned());
    let mut project = Project::default();
    let declared = FieldFacts {
        offset: 0x8,
        bytes: 4,
        kind: Kind::I32,
    };
    project.fields.insert(owner, vec![declared]);
    let cx = Context::new(&named, &project, Options::default());
    let text = written_in(&function_of(head, body()), &cx);
    assert!(text.contains("    p0.count = p1;\n"), "{text}");
    assert!(
        text.contains("    DEMO.USE(p0.count, p0.f_10);\n"),
        "{text}"
    );
}

#[test]
fn a_switch_is_refused_over_a_value_that_calls() {
    // ⚠ A switch reads its value once, and the tests it stands for read it once each.
    let got = || Expr::cast(Scalar::I32, native("GET", vec![]));
    let arm = |n: i32| Arm {
        test: Expr::binary(BinOp::Eq, got(), int(n)),
        body: vec![tree::Stmt::Return(None)],
    };
    let arms = vec![arm(1), arm(2), arm(3)];
    let body = vec![sugar(Sugar::SwitchOn {
        arms,
        default: Vec::new(),
    })];
    let written = lines(&[], body);
    assert!(!written.contains("switch"), "{written}");
    assert!(
        written.starts_with("    if ((int)DEMO.GET() == 1)\n"),
        "{written}"
    );
}

#[test]
fn an_await_and_a_yield_are_written_as_what_they_take_and_give() {
    let awaited = || Sugar::Await {
        before: vec![assign(Var::Local(1), local_call(0x100, vec![param(0)]))],
        ready: local_call(0x104, vec![local(1)]),
        suspend: vec![tree::Stmt::Return(None)],
        resumed: Label::At(0x200),
        resume: Vec::new(),
        after: vec![assign(Var::Local(2), local_call(0x108, vec![local(1)]))],
    };
    let body = || vec![sugar(awaited()), used(vec![local(2)])];
    let whole = "    Cell local_2;
    local_2 = await func_000100(p0);
    DEMO.USE(local_2);
";
    assert_eq!(lines(&[], body()), whole);
    // What it awaits is a choice: `await` binds before the choice does, so the choice is in parentheses.
    let chosen = Sugar::Await {
        before: vec![assign(
            Var::Local(1),
            Expr::Select {
                cond: Box::new(param(0)),
                then: Box::new(local_call(0x100, vec![param(0)])),
                els: Box::new(param(1)),
            },
        )],
        ready: local_call(0x104, vec![local(1)]),
        suspend: vec![tree::Stmt::Return(None)],
        resumed: Label::At(0x200),
        resume: Vec::new(),
        after: vec![assign(Var::Local(2), local_call(0x108, vec![local(1)]))],
    };
    let written = lines(&[], vec![sugar(chosen), used(vec![local(2)])]);
    let line = written.lines().find(|line| line.contains("await"));
    let line = line.unwrap_or_default();
    assert!(
        line.starts_with("    local_2 = await (") && line.ends_with(");"),
        "{written}"
    );
    let lowered = lines(&[Pass::Await], body());
    assert!(!lowered.contains("await"), "{lowered}");
    // The arm taken while ready writes nothing, so the test is written the other way round.
    let taken = "    local_1 = func_000100(p0);\n    if (!func_000104(local_1))\n";
    assert!(lowered.contains(taken), "{lowered}");
    assert!(lowered.contains("        label_000200: ;\n"), "{lowered}");
    assert!(
        lowered.contains("    local_2 = func_000108(local_1);\n"),
        "{lowered}"
    );

    let yielded = || Sugar::Yield {
        value: vec![assign(Var::Local(0), int(5))],
        suspend: vec![tree::Stmt::Return(None)],
        resumed: Label::At(0x300),
        resume: Vec::new(),
    };
    let written = lines(&[], vec![sugar(yielded())]);
    assert!(written.ends_with("    yield return 5;\n"), "{written}");
    let lowered = lines(&[Pass::Iterators], vec![sugar(yielded())]);
    assert!(
        lowered.contains("    local_0 = 5;\n    return;\n"),
        "{lowered}"
    );
}

#[test]
fn a_foreach_declares_its_item_and_its_loop_is_written_from_the_same_parts() {
    // The enumerator no text names is declared nowhere.
    let whole = "    foreach (Cell local_2 in p0)
    {
        func_000200(local_2);
    }
";
    assert_eq!(lines(&[], vec![sugar(enumerated())]), whole);
    let looped = "    Cell local_1;
    local_1 = func_000100(p0);
    while (func_000104(local_1))
    {
        Cell local_2 = func_000108(local_1);
        func_000200(local_2);
    }
";
    assert_eq!(lines(&[Pass::Foreach], vec![sugar(enumerated())]), looped);

    // ⚠ An item read after the loop is no variable the `foreach` declares: the loop stays.
    let body = vec![sugar(enumerated()), used(vec![local(2)])];
    let written = lines(&[], body);
    assert!(!written.contains("foreach"), "{written}");
    assert!(
        written.starts_with("    Cell local_1, local_2 = 0;\n"),
        "{written}"
    );
    assert!(
        written.contains("        local_2 = func_000108(local_1);\n"),
        "{written}"
    );
}

#[test]
fn an_index_stepped_over_an_array_is_a_foreach_over_the_array() {
    let step = Expr::binary(BinOp::Add, Expr::cast(Scalar::I32, local(0)), int(1));
    let length = intrinsic("array_length", vec![param(0)]);
    let below = Expr::binary(
        BinOp::Lt,
        Expr::cast(Scalar::I32, local(0)),
        Expr::cast(Scalar::I32, length),
    );
    let over = |start: i32, at: Expr| Sugar::Foreach {
        setup: vec![assign(Var::Local(0), int(start))],
        cond: below.clone(),
        item: Box::new(assign(
            Var::Local(1),
            intrinsic("array_get_u64", vec![param(0), at]),
        )),
        body: vec![used(vec![local(1)])],
        step: Some(Box::new(assign(Var::Local(0), step.clone()))),
        after: Vec::new(),
    };
    let whole = "    foreach (Cell local_1 in p0)
    {
        DEMO.USE(local_1);
    }
";
    assert_eq!(lines(&[], vec![sugar(over(0, local(0)))]), whole);
    let looped = lines(&[Pass::Foreach], vec![sugar(over(0, local(0)))]);
    let opens = "    Cell local_0;\n    local_0 = 0;\n    for (; ";
    assert!(looped.starts_with(opens), "{looped}");
    let stepped = "; local_0 = (int)local_0 + 1)\n    {\n";
    assert!(looped.contains(stepped), "{looped}");
    let item = "        Cell local_1 = p0[local_0];\n";
    assert!(looped.contains(item), "{looped}");

    // ⚠ An index that starts past the first element, and an item read at another index, go
    // through less than the array.
    for refused in [over(1, local(0)), over(0, param(0))] {
        let written = lines(&[], vec![sugar(refused)]);
        assert!(!written.contains("foreach"), "{written}");
        assert!(written.contains("    for (; "), "{written}");
    }
}

#[test]
fn an_expression_reads_as_its_construct_only_under_its_pass() {
    let class = "type_00000000000000AA";
    let update = Expr::Call {
        callee: Callee::Virtual {
            class: class.to_owned(),
            method: "Method_3".to_owned(),
            ty: class.to_owned(),
            slot: 3,
        },
        args: vec![param(0), local(1)],
        returns: Some(1),
    };
    let equal = builtin(
        "System.Guid.op_Equality",
        vec![local(0), Expr::ZeroSlots(2)],
    );
    let set = Expr::binary(BinOp::Ne, local(0), int(0));
    let select = |then: Expr, els: Expr| Expr::Select {
        cond: Box::new(set.clone()),
        then: Box::new(then),
        els: Box::new(els),
    };
    let null = || constant_of(0, Kind::Pointer);
    let own = Expr::FunctionRef {
        program: 0x1122_3344,
        at: 0xED00,
    };
    let joined = builtin("System.String.Concat", vec![local(0), local(1)]);
    let field = load(Scalar::U64, local(0), 0x10);
    let head = head();
    let cases = [
        (
            Expr::sugar(ExprSugar::Method, update.clone()),
            Pass::Receivers,
            "p0.Method_3(local_1)",
            "type_00000000000000AA.Method_3(p0, local_1)",
        ),
        (
            Expr::sugar(ExprSugar::Operator, equal.clone()),
            Pass::Operators,
            "local_0 == default",
            "System.Guid.op_Equality(local_0, default(Cells2))",
        ),
        (
            Expr::sugar(ExprSugar::Coalesce, select(local(0), local(1))),
            Pass::NullOps,
            "local_0 ?? local_1",
            "local_0 != 0 ? local_0 : local_1",
        ),
        (
            Expr::sugar(ExprSugar::NullConditional, select(field, null())),
            Pass::NullOps,
            "local_0?.f_10",
            "local_0 != 0 ? local_0.f_10 : null",
        ),
        (
            Expr::sugar(ExprSugar::Lambda, own),
            Pass::Lambdas,
            "del(func_00ED00)",
            "&func_00ED00",
        ),
        (
            Expr::sugar(ExprSugar::Concat, joined),
            Pass::Concat,
            "local_0 + local_1",
            "string.Concat(local_0, local_1)",
        ),
        (
            Expr::sugar(ExprSugar::Tuple, Expr::Cells(vec![local(0), local(1)])),
            Pass::Tuples,
            "(local_0, local_1)",
            "(local_0, local_1)",
        ),
    ];
    for (e, pass, on, off) in cases {
        assert_eq!(text(&[], &head, e.clone()), on);
        assert_eq!(text(&[pass], &head, e), off);
    }

    // ⚠ The printer reads no call as a construct itself: without the reading the call is the call.
    let bare = "System.Guid.op_Equality(local_0, default(Cells2))";
    assert_eq!(text(&[], &head, equal.clone()), bare);
    let typed = kinds(&[(Var::Param(0), Kind::Object(class.to_owned()))]);
    let called = "type_00000000000000AA.Method_3(p0, local_1)";
    assert_eq!(text(&[], &typed, update), called);

    // The negation of a type's own `==` is its `!=`.
    let unequal = not(Expr::sugar(ExprSugar::Operator, equal));
    assert_eq!(text(&[], &head, unequal), "local_0 != default");
    // ⚠ A narrower reading of nothing would not be null: only a field read whole is `?.`.
    let narrow = load(Scalar::I32, local(0), 0x10);
    let read = Expr::sugar(ExprSugar::NullConditional, select(narrow, null()));
    let chosen = "local_0 != 0 ? (int)local_0.f_10 : null";
    assert_eq!(text(&[], &head, read), chosen);
    // A conversion is the cast it is in C#.
    let unboxed = intrinsic("unbox<System.Int32>", vec![local(0)]);
    let converted = Expr::sugar(ExprSugar::Convert, unboxed);
    assert_eq!(text(&[], &head, converted), "(int)local_0");
}

/// A function that makes a closure object in `local_0`, keeps `p0` in it, and binds the function at 0x200 of its program to it in `local_1`.
fn binder() -> tree::Function {
    let delegate = VmType {
        name: "System.Delegate".to_owned(),
        byte_size: 32,
        id: 9,
        flags: 0,
    };
    let reference = Expr::FunctionRef {
        program: 0x1122_3344,
        at: 0x200,
    };
    let bound = Expr::sugar(ExprSugar::Lambda, reference);
    let parts = vec![
        assign(Var::Local(1), Expr::NewObject(delegate)),
        Stmt::Eval(builtin(
            "System.Delegate.Ctor",
            vec![local(1), local(0), bound],
        )),
    ];
    let body = vec![
        simple(assign(Var::Local(0), Expr::NewObject(object()))),
        simple(store(StoreKind::U64, local(0), 0x8, param(0))),
        group(Group::Delegate, parts),
        used(vec![local(1)]),
    ];
    function_of(head(), body)
}

/// The function at 0x200 that `binder` binds: its closure object first, then one parameter.
fn bound_body(body: Vec<tree::Stmt>) -> tree::Function {
    let mut head = head();
    head.at = 0x200;
    head.name = "func_000200".to_owned();
    head.params = 2;
    function_of(head, body)
}

/// `binder` as the source level writes it with `body` the one lambda written where it is bound.
fn bound_in(binder: &tree::Function, body: &tree::Function) -> String {
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, body);
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let held = Method::free(binder.clone());
    let mut out = String::new();
    method_in(&mut out, &held, None, 0, &cx, &lambdas);
    out
}

#[test]
fn a_lambda_is_written_where_it_is_bound_with_the_object_it_reads_named_as_the_binder_holds_it() {
    let field = || load(Scalar::U64, param(0), 0x8);
    let one = bound_body(vec![used(vec![field(), param(1)])]);
    let expected = "\
void func_000040(Cell p0)
{
    Cell local_0 = new type_00000000000000AB();
    local_0.f_8 = p0;
    DEMO.USE(del((Cell p1) => DEMO.USE(local_0.f_8, p1)));
}
";
    assert_eq!(bound_in(&binder(), &one), expected);

    // A body of a few statements is a block under the statement that binds it.
    let kept = simple(store(StoreKind::U64, param(0), 0x8, param(1)));
    let few = bound_body(vec![used(vec![param(1)]), kept]);
    let block = "    DEMO.USE(del((Cell p1) =>
    {
        DEMO.USE(p1);
        local_0.f_8 = p1;
    }));
";
    let text = bound_in(&binder(), &few);
    assert!(text.ends_with(&format!("{block}}}\n")), "{text}");

    // ⚠ A value that names a variable of the body's own is a block too: the block declares it.
    let scratch = bound_body(vec![used(vec![param(1), address(Var::Local(3), 0)])]);
    let block = "    DEMO.USE(del((Cell p1) =>
    {
        Cell local_3 = 0;
        DEMO.USE(p1, addr(ref local_3));
    }));
";
    let text = bound_in(&binder(), &scratch);
    assert!(text.ends_with(&format!("{block}}}\n")), "{text}");

    // With no body at hand, and with `lambdas` off, the delegate names the function.
    let names = Names::default();
    let named = "\n    DEMO.USE(del(local_0.func_000200));\n";
    let cx = Context::new(&names, Project::empty(), Options::default());
    let alone = written_in(&binder(), &cx);
    assert!(alone.contains(named), "{alone}");
    let off = Options::default().without(Pass::Lambdas);
    let cx = Context::new(&names, Project::empty(), off);
    let mut lambdas = Lambdas::new();
    lambdas.insert(0x200, &one);
    assert!(bound_in_place(&binder(), &lambdas, &cx).is_empty());
}

#[test]
fn a_lambda_keeps_its_name_where_its_body_in_place_would_read_another_object() {
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let field = || load(Scalar::U64, param(0), 0x8);
    let sited = |binder: &tree::Function, body: &tree::Function| {
        let mut lambdas = Lambdas::new();
        lambdas.insert(0x200, body);
        bound_in_place(binder, &lambdas, &cx)
    };
    let reads = bound_body(vec![used(vec![field(), param(1)])]);
    assert_eq!(
        sited(&binder(), &reads).into_iter().collect::<Vec<_>>(),
        [0x200]
    );

    // ⚠ A variable of the body that goes by the name the binder's object goes by would hide it.
    let own = simple(assign(Var::Local(0), param(1)));
    let hides = bound_body(vec![own, used(vec![local(0), field()])]);
    assert!(sited(&binder(), &hides).is_empty());
    let named = "\n    DEMO.USE(del(local_0.func_000200));\n";
    assert!(bound_in(&binder(), &hides).contains(named));

    // ⚠ A variable assigned twice holds two objects, and the body was bound to one of them.
    let mut twice = binder();
    let again = simple(assign(Var::Local(0), Expr::NewObject(object())));
    twice.body.push(again);
    assert!(sited(&twice, &reads).is_empty());
    // ⚠ So may one whose address is handed on.
    let mut reached = binder();
    reached.body.push(used(vec![address(Var::Local(0), 0)]));
    assert!(sited(&reached, &reads).is_empty());

    // ⚠ And a variable of a body that never reads its object would still read as the binder's.
    let scratch = bound_body(vec![used(vec![param(1), address(Var::Local(0), 0)])]);
    assert!(sited(&binder(), &scratch).is_empty());

    // A body that never reads its object is written in place whatever it was bound to.
    let free = bound_body(vec![used(vec![param(1)])]);
    assert_eq!(
        sited(&twice, &free).into_iter().collect::<Vec<_>>(),
        [0x200]
    );
    // No body is written in place for a function the map does not hold.
    assert!(bound_in_place(&binder(), &Lambdas::new(), &cx).is_empty());
}

#[test]
fn a_field_declared_four_bytes_of_no_kind_is_read_and_stored_with_no_word_on_its_width() {
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    let plain = |offset: u32, kind: Kind| FieldFacts {
        offset,
        bytes: 4,
        kind,
    };
    project.fields.insert(
        owner,
        vec![plain(0x10, Kind::Unknown), plain(0x14, Kind::I32)],
    );
    let read = |ty: Scalar, offset: u32| {
        Expr::sugar(ExprSugar::Field { owner }, load(ty, param(0), offset))
    };
    let set = |offset: u32, value: Expr| {
        let stored = store(StoreKind::I32, param(0), offset, value);
        group(Group::Field { owner }, vec![stored])
    };
    let body = vec![
        used(vec![read(Scalar::I32, 0x10), read(Scalar::U32, 0x10)]),
        set(0x10, param(1)),
        set(0x10, int(7)),
        set(0x14, param(1)),
    ];
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&function_of(head(), body.clone()), &cx);
    // Its bytes widened by their sign are the field itself, and widened with zeroes say so.
    assert!(text.contains("USE(p0.f_10, (uint)p0.f_10)"), "{text}");
    assert!(text.contains("    p0.f_10 = p1;\n"), "{text}");
    assert!(text.contains("    p0.f_10 = 7;\n"), "{text}");
    // A field proved an int says the reading a cast of a cell would.
    assert!(text.contains("    p0.f_14 = p1;\n"), "{text}");
    // A field no project declares keeps the cast that is all there is to say its width.
    let text = written_in(&function_of(head(), body), &at(&names, Level::Source));
    assert!(text.contains("USE((int)p0.f_10, (uint)p0.f_10)"), "{text}");
    assert!(text.contains("    p0.f_10 = (int)p1;\n"), "{text}");
}

#[test]
fn a_constant_stored_to_a_field_of_an_enum_is_the_member_a_list_names_for_it() {
    use crate::project::TypeFacts;
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 4,
        flags: 0x08,
        constants: vec![1, 2, 5],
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
    names.enum_members.insert((mode, 2), "zqSecond".to_owned());
    let stored = |value: i32| {
        let set = store(StoreKind::I32, param(0), 0x10, int(value));
        vec![group(Group::Field { owner }, vec![set])]
    };
    let written = |value: i32, options: Options| {
        let cx = Context::new(&names, &project, options);
        written_in(&function_of(head(), stored(value)), &cx)
    };
    let text = written(2, Options::default());
    assert!(text.contains("    p0.f_10 = ZqMode.zqSecond;\n"), "{text}");
    // With `enums` off a value no list names a member of, and any value with `kinds` off, is the number it is.
    let text = written(5, Options::default().without(Pass::Enums));
    assert!(text.contains("    p0.f_10 = 5;\n"), "{text}");
    let text = written(2, Options::default().without(Pass::Kinds));
    assert!(text.contains("    p0.f_10 = 2;\n"), "{text}");
}

#[test]
fn a_complement_into_an_unsigned_place_says_the_place_is_unsigned() {
    use crate::ir::UnOp;
    use crate::print::tests::kinds;
    let complement = |n: i32| Expr::Unary {
        op: UnOp::BitNot,
        e: Box::new(int(n)),
    };
    let and = |n: i32| Expr::binary(BinOp::And, local(0), complement(n));
    let compound = |part: Stmt| vec![group(Group::Compound, vec![part])];
    let options = Options::default().without(Pass::InPlace);
    let names = Names::default();
    for (kind, said) in [(Kind::U32, "~16U"), (Kind::U64, "~16UL")] {
        let head = kinds(&[(Var::Local(0), kind)]);
        let text = lines_in(
            head,
            &names,
            options,
            compound(assign(Var::Local(0), and(16))),
        );
        assert!(text.contains(&format!("local_0 &= {said};")), "{text}");
    }
    // A division is signed or not by its own kind, which `~16U` would make unsigned: it keeps its form.
    let at = |op: BinOp, at: Kind| Expr::Binary {
        op,
        at,
        l: Box::new(local(0)),
        r: Box::new(complement(16)),
    };
    for op in [BinOp::Div, BinOp::Rem, BinOp::Shr] {
        let head = kinds(&[(Var::Local(0), Kind::U32)]);
        let text = lines_in(
            head,
            &names,
            options,
            compound(assign(Var::Local(0), at(op, Kind::I32))),
        );
        assert!(!text.contains("~16U"), "{text}");
    }
    // An operator of 32 bits says nothing of the high bits of a place of 64.
    let head = kinds(&[(Var::Local(0), Kind::U64)]);
    let text = lines_in(
        head,
        &names,
        options,
        compound(assign(Var::Local(0), at(BinOp::And, Kind::I32))),
    );
    assert!(!text.contains("~16UL"), "{text}");
    // Off, the place's kind says nothing of the constant.
    let head = kinds(&[(Var::Local(0), Kind::U32)]);
    let off = options.without(Pass::UnsignedComplement);
    let text = lines_in(head, &names, off, compound(assign(Var::Local(0), and(16))));
    assert!(text.contains("local_0 &= ~16;"), "{text}");
    // An int takes the int `~16`.
    let head = kinds(&[(Var::Local(0), Kind::I32)]);
    let text = lines_in(
        head,
        &names,
        options,
        compound(assign(Var::Local(0), and(16))),
    );
    assert!(text.contains("local_0 &= ~16;"), "{text}");
}

#[test]
fn a_method_group_of_the_receiver_reads_back_by_its_name_alone() {
    use crate::ir::TypeKey;
    use crate::reparse;
    let delegate = VmType {
        name: "System.Delegate".to_owned(),
        byte_size: 32,
        id: 0x8000_0002,
        flags: 0,
    };
    let own = Expr::FunctionRef {
        program: 0x1122_3344,
        at: 0xED00,
    };
    let bind = builtin("System.Delegate.Ctor", vec![local(1), param(0), own]);
    let parts = vec![
        assign(Var::Local(1), Expr::NewObject(delegate)),
        Stmt::Eval(bind),
    ];
    let body = vec![group(Group::Delegate, parts), used(vec![local(1)])];
    let member = Method {
        function: tree::Function { head: head(), body },
        role: Role::Method,
        is_static: false,
        is_async: false,
        slot: None,
        overrides: false,
    };
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let mut out = String::new();
    method(&mut out, &member, Some((TypeKey(0xAB), "CThing")), 1, &cx);
    // Read once, the delegate is written where it is read; `implied-this` writes it bare, as here.
    assert!(out.contains("(this.func_00ED00)"), "{out}");
    let bare = out.replace("this.func_00ED00", "func_00ED00");
    let f = &member.function;
    reparse::agrees_source(f, &bare, cx.options, true)
        .expect("the group reads back as the receiver's");
    // Another function's group is another statement.
    let other = bare.replace("(func_00ED00)", "(func_00ED01)");
    assert!(
        reparse::agrees_source(f, &other, cx.options, true).is_err(),
        "{other}"
    );
}

#[test]
fn empty_ctor_with_object_initialiser_omits_parens_and_reads_back() {
    use crate::reparse;
    // 0-arg constructor + field stores emits `new T { f_18 = p0 }` without `()`.
    let parts = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        Stmt::Eval(local_call(0x100, vec![local(0)])),
        store(StoreKind::Ref, local(0), 0x18, param(0)),
    ];
    let f = function_of(
        head(),
        vec![group(Group::Construct, parts), used(vec![local(0)])],
    );
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let text = written_in(&f, &cx);
    assert!(
        text.contains("new type_00000000000000AB { f_18 = p0 }"),
        "{text}"
    );
    assert!(!text.contains("() {"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("empty-ctor initialiser without parens reads back");
    // 1-arg constructor + field stores keeps `(p0)` before `{ ... }`.
    let parts_with_arg = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        Stmt::Eval(local_call(0x100, vec![local(0), param(0)])),
        store(StoreKind::Ref, local(0), 0x18, param(0)),
    ];
    let f2 = function_of(
        head(),
        vec![
            group(Group::Construct, parts_with_arg),
            used(vec![local(0)]),
        ],
    );
    let text2 = written_in(&f2, &cx);
    assert!(
        text2.contains("new type_00000000000000AB(p0) { f_18 = p0 }"),
        "{text2}"
    );
    reparse::agrees_source(&f2, &text2, cx.options, false)
        .expect("1-arg ctor initialiser reads back");
}

#[test]
fn generalized_field_store_and_value_type_offset_zero_read_back() {
    use crate::ir::VarInfo;
    use crate::reparse;
    let val_ty = "type_00000000000000CD";
    let val_key = TypeKey(0xCD);
    let obj_key = TypeKey(0xAB);
    let mut project = Project::default();
    project.types.insert(
        val_key,
        TypeFacts {
            byte_size: 8,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        val_key,
        vec![FieldFacts {
            offset: 0,
            bytes: 4,
            kind: Kind::I32,
        }],
    );
    let mut h = head();
    h.params = 2;
    let mut info = VarInfo::new(Width::Cell);
    info.kind = Kind::Value {
        ty: val_ty.to_owned(),
        cells: 1,
    };
    h.vars.insert(Var::Local(0), info);
    let val_store = store(
        StoreKind::I32,
        Expr::AddrOf {
            var: Var::Local(0),
            cell: 0,
        },
        0,
        int(7),
    );
    let val_read = load(
        Scalar::I32,
        Expr::AddrOf {
            var: Var::Local(0),
            cell: 0,
        },
        0,
    );
    let call_store = store(
        StoreKind::I32,
        local_call(0x100, vec![param(0)]),
        0x10,
        int(3),
    );
    let body = vec![
        group(Group::Field { owner: val_key }, vec![val_store]),
        group(Group::Field { owner: obj_key }, vec![call_store]),
        used(vec![val_read]),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("local_0.f_0 = 7;"), "{text}");
    assert!(text.contains("func_000100(p0).f_10 = 3;"), "{text}");
    assert!(text.contains("DEMO.USE((int)local_0.f_0);"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("generalized field_store and 1-cell value offset 0 read back");
}

#[test]
fn made_in_place_inlines_into_throw_yield_and_method_receiver_and_reads_back() {
    use crate::reparse;
    let names = Names::default();
    let cx = at(&names, Level::Source);

    // 1. `throw new T(p0);`
    let ctor_parts = || {
        vec![
            assign(Var::Local(0), Expr::NewObject(object())),
            Stmt::Eval(local_call(0x100, vec![local(0), param(0)])),
        ]
    };
    let throw_f = function_of(
        head(),
        vec![
            group(Group::Construct, ctor_parts()),
            sugar(Sugar::Throw(Box::new(Stmt::Eval(builtin(
                "System.Throw",
                vec![local(0)],
            ))))),
        ],
    );
    let throw_text = written_in(&throw_f, &cx);
    assert!(
        throw_text.contains("    throw new type_00000000000000AB(p0);\n"),
        "{throw_text}"
    );
    reparse::agrees_source(&throw_f, &throw_text, cx.options, false)
        .expect("throw new T(p0) reads back");
    let no_try = cx.options.without(Pass::Try);
    let no_try_text = written_in(&throw_f, &Context::new(&names, Project::empty(), no_try));
    reparse::agrees_source(&throw_f, &no_try_text, no_try, false)
        .expect("throw with Pass::Try off reads back");

    // 2. `yield return new T(p0);` and `yield return new T[4];`
    let yield_obj = function_of(
        head(),
        vec![
            group(Group::Construct, ctor_parts()),
            sugar(Sugar::Yield {
                value: vec![store(StoreKind::Ref, param(0), 0x10, local(0))],
                suspend: vec![tree::Stmt::Return(Some(int(1)))],
                resumed: Label::Block(1),
                resume: Vec::new(),
            }),
        ],
    );
    let yield_text = written_in(&yield_obj, &cx);
    assert!(
        yield_text.contains("    yield return new type_00000000000000AB(p0);\n"),
        "{yield_text}"
    );
    reparse::agrees_source(&yield_obj, &yield_text, cx.options, false)
        .expect("yield return new T(p0) reads back");
    let no_iter = cx.options.without(Pass::Iterators);
    let no_iter_text = written_in(&yield_obj, &Context::new(&names, Project::empty(), no_iter));
    reparse::agrees_source(&yield_obj, &no_iter_text, no_iter, false)
        .expect("yield with Pass::Iterators off reads back");

    let yield_arr = function_of(
        head(),
        vec![
            simple(assign(
                Var::Local(0),
                Expr::NewArray {
                    ty: object(),
                    len: Box::new(int(4)),
                    wrapper: "new_arr".to_owned(),
                },
            )),
            sugar(Sugar::Yield {
                value: vec![store(StoreKind::Ref, param(0), 0x10, local(0))],
                suspend: vec![tree::Stmt::Return(Some(int(1)))],
                resumed: Label::Block(2),
                resume: Vec::new(),
            }),
        ],
    );
    let yield_arr_text = written_in(&yield_arr, &cx);
    assert!(
        yield_arr_text.contains("    yield return new type_00000000000000AB[4];\n"),
        "{yield_arr_text}"
    );
    reparse::agrees_source(&yield_arr, &yield_arr_text, cx.options, false)
        .expect("yield return new T[4] reads back");

    // 3. `new T(p0).func_000200(p1);` and `Cell local_1 = new T(p0).func_000200(p1);`
    let mut h = head();
    h.params = 2;
    let method_call = Expr::sugar(
        ExprSugar::Method,
        local_call(0x200, vec![local(0), param(1)]),
    );
    let eval_recv = function_of(
        h.clone(),
        vec![
            group(Group::Construct, ctor_parts()),
            simple(Stmt::Eval(method_call.clone())),
        ],
    );
    let eval_text = written_in(&eval_recv, &cx);
    assert!(
        eval_text.contains("    new type_00000000000000AB(p0).func_000200(p1);\n"),
        "{eval_text}"
    );
    reparse::agrees_source(&eval_recv, &eval_text, cx.options, false)
        .expect("new T(p0).M(p1) statement reads back");

    let assign_recv = function_of(
        h,
        vec![
            group(Group::Construct, ctor_parts()),
            simple(assign(Var::Local(1), method_call)),
            used(vec![local(1)]),
        ],
    );
    let assign_text = written_in(&assign_recv, &cx);
    assert!(
        assign_text.contains("    Cell local_1 = new type_00000000000000AB(p0).func_000200(p1);\n"),
        "{assign_text}"
    );
    reparse::agrees_source(&assign_recv, &assign_text, cx.options, false)
        .expect("local = new T(p0).M(p1) reads back");
    let no_recv = cx.options.without(Pass::Receivers);
    let no_recv_text = written_in(
        &assign_recv,
        &Context::new(&names, Project::empty(), no_recv),
    );
    reparse::agrees_source(&assign_recv, &no_recv_text, no_recv, false)
        .expect("new T(p0) with Pass::Receivers off reads back");
}

#[test]
fn field_store_and_initialiser_into_i32_field_wrap_high_bit_hex_in_unchecked_int() {
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x2BC,
            bytes: 4,
            kind: Kind::I32,
        }],
    );
    let high_u32 = constant_of(0xABD0_9F09, Kind::U32);
    let field_set = group(
        Group::Field { owner },
        vec![store(StoreKind::I32, param(0), 0x2BC, high_u32.clone())],
    );
    let init_parts = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        store(StoreKind::I32, local(0), 0x2BC, high_u32),
    ];
    let f = function_of(
        head(),
        vec![
            field_set,
            group(Group::Construct, init_parts),
            used(vec![local(0)]),
        ],
    );
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("    p0.f_2BC = unchecked((int)0xABD09F09);\n"),
        "{text}"
    );
    assert!(
        text.contains("new type_00000000000000AB { f_2BC = unchecked((int)0xABD09F09) }"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("unchecked((int)0x...) in field_store and object initialiser reads back");
}

#[test]
fn switch_on_bytes4_and_cell_casts_scrutinee_and_reads_back() {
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
    ]);
    h.params = 2;
    let field_read = Expr::sugar(
        ExprSugar::Field { owner },
        load(Scalar::I32, param(0), 0x124),
    );
    let arm_for = |at: Kind, subject: Expr, label: Expr| Arm {
        test: Expr::Binary {
            op: BinOp::Eq,
            at,
            l: Box::new(subject),
            r: Box::new(label),
        },
        body: vec![used(vec![]), tree::Stmt::Return(None)],
    };
    let body = vec![
        sugar(Sugar::SwitchOn {
            arms: vec![
                arm_for(Kind::I32, field_read.clone(), int(0)),
                arm_for(Kind::I32, field_read.clone(), int(1)),
                arm_for(Kind::I32, field_read, int(2)),
            ],
            default: Vec::new(),
        }),
        sugar(Sugar::SwitchOn {
            arms: vec![
                arm_for(Kind::U64, param(1), constant_of(0, Kind::U64)),
                arm_for(Kind::U64, param(1), constant_of(1, Kind::U64)),
                arm_for(Kind::U64, param(1), constant_of(0x8000_0001, Kind::U64)),
            ],
            default: Vec::new(),
        }),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("switch ((int)p0.f_124)"), "{text}");
    assert!(text.contains("switch ((uint)p1)"), "{text}");
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("SwitchOn casts on Bytes4/Cell scrutinees read back");
}

#[test]
fn compound_bitwise_ulong_with_long_rhs_casts_and_reads_back() {
    use crate::ir::UnOp;
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0xF0,
            bytes: 8,
            kind: Kind::U64,
        }],
    );
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::I32),
    ]);
    h.params = 2;
    let field_read = Expr::sugar(
        ExprSugar::Field { owner },
        load(Scalar::U64, param(0), 0xF0),
    );
    let to_i64 = builtin("System.Convert.ToInt64", vec![param(1)]);
    let not_i64 = Expr::Unary {
        op: UnOp::BitNot,
        e: Box::new(to_i64.clone()),
    };
    let body = vec![
        group(
            Group::Compound,
            vec![store(
                StoreKind::U64,
                param(0),
                0xF0,
                Expr::Binary {
                    op: BinOp::Or,
                    at: Kind::U64,
                    l: Box::new(field_read.clone()),
                    r: Box::new(to_i64),
                },
            )],
        ),
        group(
            Group::Compound,
            vec![store(
                StoreKind::U64,
                param(0),
                0xF0,
                Expr::Binary {
                    op: BinOp::And,
                    at: Kind::U64,
                    l: Box::new(field_read),
                    r: Box::new(not_i64),
                },
            )],
        ),
    ];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("p0.f_F0 |= (ulong)System.Convert.ToInt64(p1);"),
        "{text}"
    );
    assert!(
        text.contains("p0.f_F0 &= (ulong)~System.Convert.ToInt64(p1);"),
        "{text}"
    );
    reparse::agrees_source_with(&f, &text, cx.options, false, &project)
        .expect("compound ulong |= / &= long casts read back");
}

#[test]
fn field_store_and_initialiser_int_to_uint_and_enum_array_initialiser_read_back() {
    use crate::project::TypeFacts;
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let enum_ty = TypeKey(0xE2);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x138,
            bytes: 4,
            kind: Kind::U32,
        }],
    );
    project.types.insert(
        enum_ty,
        TypeFacts {
            byte_size: 4,
            flags: 0x08,
            constants: vec![0xC3D2_E1F0],
            ..TypeFacts::default()
        },
    );
    let mut names = Names::default();
    names.texts.insert(0xC3D2_E1F0, "zq_intro".to_owned());
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::I32),
    ]);
    h.params = 2;
    let enum_vm = VmType {
        name: enum_ty.to_string(),
        byte_size: 4,
        id: 8,
        flags: 0x08,
    };
    let field_set = group(
        Group::Field { owner },
        vec![store(StoreKind::I32, param(0), 0x138, param(1))],
    );
    let init_parts = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        store(StoreKind::I32, local(0), 0x138, param(1)),
    ];
    let enum_arr_parts = vec![
        assign(
            Var::Local(1),
            Expr::NewArray {
                ty: enum_vm,
                len: Box::new(int(4)),
                wrapper: "new_arr".to_owned(),
            },
        ),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(1), int(0), local_call(0x9A, vec![])],
        )),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(1), int(1), constant_of(0xC3D2_E1F0, Kind::U32)],
        )),
        Stmt::Eval(intrinsic("array_set_u32", vec![local(1), int(2), int(0)])),
        Stmt::Eval(intrinsic("array_set_u32", vec![local(1), int(3), int(5)])),
    ];
    let f = function_of(
        h,
        vec![
            field_set,
            group(Group::Construct, init_parts),
            group(Group::Collection, enum_arr_parts),
            used(vec![local(0), local(1)]),
        ],
    );
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("    p0.f_138 = (uint)p1;\n"), "{text}");
    assert!(
        text.contains("new type_00000000000000AB { f_138 = (uint)p1 }"),
        "{text}"
    );
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains(
            "new type_00000000000000E2[] { (type_00000000000000E2)(uint)func_00009A(), type_00000000000000E2.zq_intro, 0, (type_00000000000000E2)5 }"
        ),
        "{text}"
    );
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("int->uint field/initialiser stores and enum array initialiser read back");
}

#[test]
fn int_array_initialiser_and_object_initialiser_cast_high_hex_and_hash_native_to_int_and_read_back()
{
    use crate::reparse;
    use or_io::gta5::script::natives::{NativeDb, NativeName};
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x20,
            bytes: 4,
            kind: Kind::I32,
        }],
    );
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
    let mut h = kinds(&[
        (Var::Param(0), Kind::Object(owner.to_string())),
        (Var::Param(1), Kind::U32),
    ]);
    h.params = 2;
    let int_vm = VmType {
        name: "System.Int32".to_owned(),
        byte_size: 4,
        id: 2,
        flags: 0x04,
    };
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
    let field_set = group(
        Group::Field { owner },
        vec![store(StoreKind::I32, param(0), 0x20, get_hash())],
    );
    let init_parts = vec![
        assign(Var::Local(0), Expr::NewObject(object())),
        store(StoreKind::I32, local(0), 0x20, get_hash()),
    ];
    let arr_parts = vec![
        assign(
            Var::Local(1),
            Expr::NewArray {
                ty: int_vm,
                len: Box::new(int(4)),
                wrapper: "new_arr".to_owned(),
            },
        ),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(1), int(0), constant_of(0x7994_84A4, Kind::U32)],
        )),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(1), int(1), constant_of(0xFD92_05DA, Kind::U32)],
        )),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(1), int(2), get_hash()],
        )),
        Stmt::Eval(intrinsic("array_set_u32", vec![local(1), int(3), param(1)])),
    ];
    let f = function_of(
        h,
        vec![
            field_set,
            group(Group::Construct, init_parts),
            group(Group::Collection, arr_parts),
            used(vec![local(0), local(1)]),
        ],
    );
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("    p0.f_20 = (int)PLAYER.GET_HASH();\n"),
        "{text}"
    );
    assert!(
        text.contains("new type_00000000000000AB { f_20 = (int)PLAYER.GET_HASH() }"),
        "{text}"
    );
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains(
            "new int[] { 0x799484A4, unchecked((int)0xFD9205DA), (int)PLAYER.GET_HASH(), (int)p1 }"
        ),
        "{text}"
    );
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("int array initialiser and Hash->int object initialiser read back");
}

/// An enumerator taken from `p0` and gone through, each item handed to a function.
fn enumerated() -> Sugar {
    Sugar::Foreach {
        setup: vec![assign(Var::Local(1), local_call(0x100, vec![param(0)]))],
        cond: local_call(0x104, vec![local(1)]),
        item: Box::new(assign(Var::Local(2), local_call(0x108, vec![local(1)]))),
        body: vec![simple(Stmt::Eval(local_call(0x200, vec![local(2)])))],
        step: None,
        after: Vec::new(),
    }
}

#[test]
fn a_delegate_of_a_method_group_or_a_lambda_is_made_with_del_and_reads_back() {
    use crate::reparse;
    let delegate = VmType {
        name: "System.Delegate".to_owned(),
        byte_size: 32,
        id: 0x8000_0002,
        flags: 0,
    };
    let own = || Expr::FunctionRef {
        program: 0x1122_3344,
        at: 0x200,
    };
    // A delegate bound to nothing and kept: no delegate type of C# takes the group as it stands.
    let bind = builtin("System.Delegate.Ctor", vec![local(1), int(0), own()]);
    let parts = vec![
        assign(Var::Local(1), Expr::NewObject(delegate)),
        Stmt::Eval(bind),
    ];
    let passed = Expr::sugar(ExprSugar::Lambda, own());
    let body = vec![
        group(Group::Delegate, parts),
        used(vec![local(1), local(1)]),
        used(vec![passed]),
    ];
    let f = function_of(head(), body);
    let names = Names::default();
    let cx = at(&names, Level::Source);
    let text = written_in(&f, &cx);
    assert!(text.contains("local_1 = del(func_000200);"), "{text}");
    assert!(text.contains("DEMO.USE(del(func_000200));"), "{text}");
    reparse::agrees_source(&f, &text, cx.options, false).expect("a delegate made reads back");
    // Another function's group is another statement.
    let other = text.replace("local_1 = del(func_000200)", "local_1 = del(func_000204)");
    assert!(
        reparse::agrees_source(&f, &other, cx.options, false).is_err(),
        "{other}"
    );
}

#[test]
fn a_class_cast_to_one_apart_from_it_goes_through_object() {
    use crate::ir::TypeKey;
    use crate::project::TypeFacts;
    let (to, base, apart) = (TypeKey(0xA1), TypeKey(0xA2), TypeKey(0xA3));
    let mut project = Project::default();
    let class = |base: Option<TypeKey>| TypeFacts {
        byte_size: 16,
        base,
        ..TypeFacts::default()
    };
    project.types.insert(to, class(Some(base)));
    project.types.insert(base, class(None));
    project.types.insert(apart, class(None));
    let made = |key: TypeKey| {
        Expr::NewObject(VmType {
            name: key.to_string(),
            byte_size: 16,
            id: 9,
            flags: 0,
        })
    };
    let cast = |value: Expr| {
        Expr::sugar(
            ExprSugar::Convert,
            intrinsic(&format!("cast<{to}>"), vec![value]),
        )
    };
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let h = kinds(&[(Var::Local(0), Kind::Object(apart.to_string()))]);
    let said = |e: Expr| {
        let mut out = String::new();
        Writer::in_context(&mut out, &cx, &h).expr(&e, 0)
    };
    assert_eq!(
        said(cast(made(apart))),
        format!("({to})(object)new {apart}()")
    );
    assert_eq!(said(cast(local(0))), format!("({to})(object)local_0"));
    // A base converts to what derives from it, as C# has it.
    assert_eq!(said(cast(made(base))), format!("({to})new {base}()"));
}

#[test]
fn a_byte_of_a_field_declared_a_truth_is_read_as_the_truth() {
    use crate::ir::TypeKey;
    use crate::project::TypeFacts;
    use crate::reparse;
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.types.insert(owner, TypeFacts::default());
    project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x21,
            bytes: 1,
            kind: Kind::Bool,
        }],
    );
    let mut h = kinds(&[(Var::Param(0), Kind::Object(owner.to_string()))]);
    h.params = 1;
    let flag = || load(Scalar::U8, param(0), 0x21);
    let unset = Expr::Binary {
        op: BinOp::Eq,
        at: Kind::I32,
        l: Box::new(flag()),
        r: Box::new(int(0)),
    };
    let body = vec![tree::Stmt::If {
        cond: unset,
        then: vec![used(vec![flag()])],
        els: Vec::new(),
    }];
    let f = function_of(h, body);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains("if (!p0.f_21)"), "{text}");
    assert!(!text.contains("(byte)"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("a truth read of a field reads back");
}

#[test]
fn an_element_of_an_array_of_an_enum_is_stored_as_a_value_of_the_enum() {
    use crate::ir::TypeKey;
    use crate::project::TypeFacts;
    use crate::reparse;
    let enum_ty = TypeKey(0xE2);
    let mut project = Project::default();
    project.types.insert(
        enum_ty,
        TypeFacts {
            byte_size: 4,
            flags: 0x08,
            constants: vec![5],
            ..TypeFacts::default()
        },
    );
    let element = Kind::Value {
        ty: enum_ty.to_string(),
        cells: 1,
    };
    let mut h = kinds(&[
        (Var::Param(0), Kind::Array(Box::new(element))),
        (Var::Param(1), Kind::U32),
    ]);
    h.params = 2;
    let set = |value: Expr| {
        simple(Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![param(0), int(1), value],
        )))
    };
    let f = function_of(h, vec![set(param(1)), set(int(0))]);
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(text.contains(&format!("p0[1] = ({enum_ty})p1;")), "{text}");
    assert!(text.contains("p0[1] = 0;"), "{text}");
    reparse::agrees_source_named(&f, &text, cx.options, &project, &names)
        .expect("an enum stored into an array reads back");
}
