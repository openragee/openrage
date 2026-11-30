use super::*;
use crate::gta6::script::class::Method;
use crate::gta6::script::ir::{Head, StoreKind, VmType};
use crate::gta6::script::print::tests::{
    address, assign, constant_of, function_of, head, int, intrinsic, kinds, load, local, native,
    not, param, simple, written_in,
};
use crate::gta6::script::print::{bound_in_place, method_in, Lambdas};
use crate::gta6::script::tree::{Arm, Sugar};
use crate::gta6::script::{Context, Names, Options, Project};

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
    let expected = "    Cell local_1;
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
    let whole = "    Cell local_0;
    foreach (Cell local_1 in p0)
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
            "func_00ED00",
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
    let named = "\n    Cell local_1 = local_0.func_000200;\n";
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
