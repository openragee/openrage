//! What the source level writes of a construct, a place and a name, read back against what the function holds.

use super::*;
use crate::gta6::script::class::Method;
use crate::gta6::script::ir::{TypeKey, VarInfo, Width};
use crate::gta6::script::project::TypeFacts;

/// A variable of two cells whose layout nothing states.
fn two_cells(n: u32) -> (Var, Width, Kind) {
    (Var::Local(n), Width::Cells, Kind::Aggregate(2))
}

fn an_object(n: u32) -> (Var, Width, Kind) {
    let ty = "type_00000000000000AA".to_owned();
    (Var::Local(n), Width::Cell, Kind::Object(ty))
}

fn address(n: u32) -> Expr {
    Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    }
}

#[test]
fn a_difference_is_known_by_the_innermost_forms_where_the_two_part() {
    let form = |body: Vec<tree::Stmt>, lines: &str| match agrees(&function(body), &text_of(lines)) {
        Err(ReparseError::Differs { form, .. }) => form,
        other => panic!("{other:?}\nin:\n{lines}"),
    };
    let sum = vec![used(op(BinOp::Add, p(0), p(1)))];
    let taken = "    DEMO.USE(p0 + extract_bytes(p1, 0, 8));\n";
    assert_eq!(form(sum, taken), "`extract_bytes` against a name");
    let word = form(vec![tree::Stmt::Break], "    continue;\n");
    assert_eq!(word, "`continue` against `break`");
}

/// What the source level writes of `f`, and whether that reads back as it.
fn round_trip(f: &tree::Function) -> (String, Result<(), ReparseError>) {
    let names = Names::default();
    let project = crate::gta6::script::Project::empty();
    let cx = crate::gta6::script::Context::new(&names, project, Options::default());
    let mut text = String::new();
    print::function_in(&mut text, f, &cx);
    let read = agrees_source(f, &text, cx.options, false);
    (text, read)
}

/// Asserts that what the source level writes of `f` holds `line` and reads back, and that the text with `line` changed to `other` does not.
fn reads_back_alone(f: &tree::Function, line: &str, other: &str) {
    let (text, read) = round_trip(f);
    assert!(text.contains(line), "{text}");
    assert_eq!(read, Ok(()), "{text}");
    let changed = text.replace(line, other);
    let read = agrees_source(f, &changed, Options::default(), false);
    assert!(
        matches!(read, Err(ReparseError::Differs { .. })),
        "{read:?}\n{changed}"
    );
}

#[test]
fn a_field_stored_by_its_name_reads_as_the_store_through_a_variable_or_a_field() {
    let owner = TypeKey::of(&a_type()).expect("a key");
    let stored = |store: Stmt, vars: &[(Var, Width, Kind)]| {
        let mut f = function(vec![construct(Sugar::Group {
            kind: Group::Field { owner },
            parts: vec![store],
        })]);
        for (var, width, kind) in vars {
            let mut info = VarInfo::new(*width);
            info.kind = kind.clone();
            f.head.vars.insert(*var, info);
        }
        f
    };
    let through = || {
        let held = Expr::Load {
            ty: Scalar::U64,
            addr: boxed(p(0)),
            offset: 0x18,
        };
        Expr::sugar(ExprSugar::Field { owner }, held)
    };
    // Whole cells at a field of an object, of several cells and of one.
    let cells = |bytes: u32, value: Expr| Stmt::StoreBytes {
        addr: local(1),
        offset: 0x10,
        bytes,
        value,
    };
    let wide = stored(cells(16, local(2)), &[two_cells(2), an_object(1)]);
    reads_back_alone(&wide, "local_1.f_10 = local_2;", "local_1.f_18 = local_2;");
    let one = stored(cells(8, p(1)), &[an_object(1)]);
    reads_back_alone(&one, "local_1.f_10 = p1;", "local_1.f_10 = p0;");
    // Through a field read as a reference.
    let store = |kind: StoreKind, value: Expr| Stmt::Store {
        kind,
        addr: through(),
        offset: 0x10,
        value,
    };
    let whole = stored(store(StoreKind::U64, p(1)), &[]);
    reads_back_alone(&whole, "p0.f_18.f_10 = p1;", "p0.f_18.f_18 = p1;");
    reads_back_alone(&whole, "p0.f_18.f_10 = p1;", "p0.f_20.f_10 = p1;");
    let narrow = stored(store(StoreKind::I32, int(3)), &[]);
    reads_back_alone(&narrow, "p0.f_18.f_10 = 3;", "p0.f_18.f_10 = 4;");
    // Whole cells of a value of several, through such a field.
    let cells = stored(
        Stmt::StoreBytes {
            addr: through(),
            offset: 0x10,
            bytes: 16,
            value: local(2),
        },
        &[two_cells(2)],
    );
    let (text, read) = round_trip(&cells);
    assert_eq!(read, Ok(()), "{text}");
    assert!(text.contains("f_10 = local_2;"), "{text}");
    let other = text.replace("f_10 = local_2;", "f_18 = local_2;");
    let read = agrees_source(&cells, &other, Options::default(), false);
    assert!(
        matches!(read, Err(ReparseError::Differs { .. })),
        "{read:?}\n{other}"
    );
}

/// An enum of a script the tests box: four bytes, one of its constants below zero.
const ENUM: &str = "type_00000000000000E1";

/// What the source level writes of `f` with `project`.
fn written_with(f: &tree::Function, project: &Project) -> String {
    let names = Names::default();
    let cx = crate::gta6::script::Context::new(&names, project, Options::default());
    let mut text = String::new();
    print::function_in(&mut text, f, &cx);
    text
}

#[test]
fn a_boxed_value_compared_or_converted_reads_as_the_project_the_printer_had_writes_it() {
    let boxed = |ty: &str, e: Expr| intrinsic(&format!("box<{ty}>"), vec![e]);
    let equal = |ty: &str| {
        let compared = builtin(
            "System.Object.Equals",
            vec![boxed(ty, p(0)), boxed(ty, p(1))],
        );
        function(vec![used(compared)])
    };
    let converted = |ty: &str| {
        let made = builtin("System.Convert.ToInt32", vec![boxed(ty, p(0))]);
        function(vec![used(made)])
    };
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 4,
        flags: 0x08,
        constants: vec![-1, 2],
        ..TypeFacts::default()
    };
    project
        .types
        .insert(TypeKey::of_name(ENUM).expect("a key"), facts);
    let holds = |f: &tree::Function, shown: &str, other: &str| {
        let text = written_with(f, &project);
        assert!(text.contains(shown), "{text}");
        let read = agrees_source_with(f, &text, Options::default(), false, &project);
        assert_eq!(read, Ok(()), "{text}");
        let changed = text.replace(shown, other);
        let read = agrees_source_with(f, &changed, Options::default(), false, &project);
        assert!(
            matches!(read, Err(ReparseError::Differs { .. })),
            "{read:?}\n{changed}"
        );
        // With no project the reader cannot say which of the two the printer wrote.
        let unread = agrees_source(f, &text, Options::default(), false);
        assert!(
            matches!(&unread, Err(ReparseError::Unread { form, .. }) if form == BOXED),
            "{unread:?}"
        );
    };
    holds(&equal("System.Int32"), "p0 == p1", "p0 == p0");
    holds(&equal(ENUM), "p0 == p1", "p1 == p1");
    // ⚠ Two floats `Equals` holds equal may differ by `==`: the call is written.
    holds(&equal("System.Single"), "box<float>(p1)", "box<float>(p0)");
    holds(&converted("System.Int16"), "(int)p0", "(int)p1");
    holds(&converted(ENUM), "(int)p0", "(int)p1");
    // A value past an int's range throws where a cast would not: the call is written.
    holds(&converted("System.Int64"), "box<long>(p0)", "box<long>(p1)");
    // Of an enum none of whose constants is below zero, a value may be past an int's range.
    let mut unsigned = project.clone();
    if let Some(facts) = unsigned.types.values_mut().next() {
        facts.constants = vec![1, 2];
    }
    let wide = converted(ENUM);
    let text = written_with(&wide, &unsigned);
    assert!(text.contains("ToInt32("), "{text}");
    let read = agrees_source_with(&wide, &text, Options::default(), false, &unsigned);
    assert_eq!(read, Ok(()), "{text}");
    let cast = text_of("    DEMO.USE((int)p0);\n").replace("var", "Cell");
    let read = agrees_source_with(&wide, &cast, Options::default(), false, &unsigned);
    assert!(
        matches!(read, Err(ReparseError::Differs { .. })),
        "{read:?}\n{cast}"
    );
}

/// A function that makes a closure object in `local_0`, keeps `p0` in it, binds the function at 0x200 of its program to it in `local_1` and hands `local_1` on.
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
    let parts = vec![
        set(Var::Local(1), Expr::NewObject(delegate)),
        Stmt::Eval(builtin(
            "System.Delegate.Ctor",
            vec![
                local(1),
                local(0),
                Expr::sugar(ExprSugar::Lambda, reference),
            ],
        )),
    ];
    function(vec![
        simple(set(Var::Local(0), Expr::NewObject(a_type()))),
        simple(Stmt::Store {
            kind: StoreKind::U64,
            addr: local(0),
            offset: 8,
            value: p(0),
        }),
        construct(Sugar::Group {
            kind: Group::Delegate,
            parts,
        }),
        used(local(1)),
    ])
}

/// The function at 0x200 that [`binder`] binds, of no result: its object first, then one parameter.
fn lambda_body(body: Vec<tree::Stmt>) -> tree::Function {
    let mut f = function(body);
    f.head.at = 0x200;
    f.head.name = "func_000200".to_owned();
    f.head.returns = Returns::Void;
    f
}

/// `binder` as the export writes it with `body` written where it is bound, and `text` read back against the two.
fn bound_read(
    binder: &tree::Function,
    body: &tree::Function,
    text: Option<&str>,
) -> (String, Result<(), ReparseError>) {
    let mut lambdas = BTreeMap::new();
    lambdas.insert(0x200, body);
    let names = Names::default();
    let project = Project::empty();
    let cx = crate::gta6::script::Context::new(&names, project, Options::default());
    let sited = print::bound_in_place(binder, &lambdas, &cx);
    assert_eq!(sited.iter().copied().collect::<Vec<u32>>(), [0x200]);
    let mut written = String::new();
    let method = Method::free(binder.clone());
    print::method_in(&mut written, &method, None, 0, &cx, &lambdas);
    let text = text.map_or_else(|| written.clone(), str::to_owned);
    let read = agrees_source_binding(binder, &text, cx.options, project, &lambdas, &sited, &names);
    (written, read)
}

/// Asserts that `binder` with `body` in place reads back, holds `shown`, and that the text with each of `changes` made reads as another function.
fn lambda_holds(body: &tree::Function, shown: &str, changes: &[(&str, &str)]) {
    let (text, read) = bound_read(&binder(), body, None);
    assert!(text.contains(shown), "{text}");
    assert_eq!(read, Ok(()), "{text}");
    for (from, to) in changes {
        let changed = text.replace(from, to);
        assert_ne!(changed, text, "{from}");
        let (_, read) = bound_read(&binder(), body, Some(changed.as_str()));
        assert!(
            matches!(read, Err(ReparseError::Differs { .. })),
            "{read:?}\n{changed}"
        );
    }
}

#[test]
fn a_lambda_written_where_it_is_bound_reads_as_its_parameters_and_its_body() {
    let field = || Expr::Load {
        ty: Scalar::U64,
        addr: boxed(p(0)),
        offset: 8,
    };
    let call = simple(Stmt::Eval(native("USE", vec![field(), p(1)])));
    let value = lambda_body(vec![call]);
    lambda_holds(
        &value,
        "DEMO.USE((Cell p1) => DEMO.USE(local_0.f_8, p1));",
        &[
            ("(Cell p1) =>", "(Cell p2) =>"),
            ("(Cell p1) =>", "(Cell p1, Cell p2) =>"),
            ("DEMO.USE(local_0.f_8, p1)", "DEMO.USE(local_0.f_10, p1)"),
            ("DEMO.USE(local_0.f_8, p1)", "DEMO.USE(local_2.f_8, p1)"),
            (
                "=> DEMO.USE(local_0.f_8, p1)",
                "=> DEMO.USE(p1, local_0.f_8)",
            ),
        ],
    );
    // A body of a few statements is a block under the statement that binds it.
    let kept = simple(Stmt::Store {
        kind: StoreKind::U64,
        addr: p(0),
        offset: 8,
        value: p(1),
    });
    let block = lambda_body(vec![used(p(1)), kept]);
    lambda_holds(
        &block,
        "DEMO.USE((Cell p1) =>\n",
        &[
            ("local_0.f_8 = p1;", "local_0.f_10 = p1;"),
            ("        local_0.f_8 = p1;\n", ""),
            (
                "        DEMO.USE(p1);\n",
                "        DEMO.USE(p1);\n        DEMO.USE(p1);\n",
            ),
        ],
    );
    // The delegate written as the function it binds is not the lambda the export writes.
    let (text, _) = bound_read(&binder(), &value, None);
    let lambda = "(Cell p1) => DEMO.USE(local_0.f_8, p1)";
    let group = text.replace(lambda, "local_0.func_000200");
    let (_, read) = bound_read(&binder(), &value, Some(group.as_str()));
    assert!(
        matches!(read, Err(ReparseError::Differs { .. })),
        "{read:?}\n{group}"
    );
    // Read without the lambdas it is written with, the lambda stays a form not read.
    let unread = agrees_source(&binder(), &text, Options::default(), false);
    let lambda = "a lambda written where it is bound";
    assert!(
        matches!(&unread, Err(ReparseError::Unread { form, .. }) if form == lambda),
        "{unread:?}"
    );
}

#[test]
fn what_a_group_makes_is_written_where_the_next_statement_reads_it_alone() {
    let own = 0x1122_3344;
    let made = |extra: Vec<Stmt>| {
        let mut parts = vec![set(Var::Local(1), Expr::NewObject(a_type()))];
        parts.extend(extra);
        construct(Sugar::Group {
            kind: Group::Construct,
            parts,
        })
    };
    let bound = || {
        let ctor = format!("{}.Ctor", a_type().name);
        let function = Expr::FunctionRef {
            program: own,
            at: 0x80,
        };
        construct(Sugar::Group {
            kind: Group::Delegate,
            parts: vec![
                set(Var::Local(1), Expr::NewObject(a_type())),
                Stmt::Eval(builtin(&ctor, vec![local(1), p(0), function])),
            ],
        })
    };
    let stored = |addr: Expr| {
        simple(Stmt::Store {
            kind: StoreKind::U64,
            addr,
            offset: 0x38,
            value: local(1),
        })
    };
    let field = Stmt::Store {
        kind: StoreKind::U64,
        addr: local(1),
        offset: 8,
        value: p(1),
    };
    // An object made and filled, stored to a field of a variable by the statement after it.
    let filled = function(vec![made(vec![field.clone()]), stored(p(0))]);
    let line = "p0.f_38 = new type_0123456789ABCDEF { f_8 = p1 };";
    reads_back_alone(
        &filled,
        line,
        "p0.f_38 = new type_0123456789ABCDEF { f_8 = p0 };",
    );
    reads_back_alone(
        &filled,
        line,
        "p0.f_40 = new type_0123456789ABCDEF { f_8 = p1 };",
    );
    // Returned, and handed to a call after an argument that calls nothing.
    let bare = || simple(set(Var::Local(1), Expr::NewObject(a_type())));
    let returned = function(vec![bare(), tree::Stmt::Return(Some(local(1)))]);
    reads_back_alone(
        &returned,
        "return new type_0123456789ABCDEF();",
        "return p0;",
    );
    let handed = function(vec![bound(), used(local(1))]);
    reads_back_alone(
        &handed,
        "DEMO.USE(p0.func_000080);",
        "DEMO.USE(p1.func_000080);",
    );
    // Read again further on, the variable keeps its statement.
    let twice = function(vec![bare(), stored(p(0)), used(local(1))]);
    let (text, read) = round_trip(&twice);
    assert!(
        text.contains("local_1 = new type_0123456789ABCDEF();"),
        "{text}"
    );
    assert!(text.contains("p0.f_38 = local_1;"), "{text}");
    assert_eq!(read, Ok(()), "{text}");
    // An argument before it that calls could change what the making reads: the two stay apart.
    let after_call = function(vec![
        bound(),
        simple(Stmt::Eval(native(
            "USE",
            vec![native("GET", vec![p(1)]), local(1)],
        ))),
    ]);
    let (text, read) = round_trip(&after_call);
    assert!(text.contains("DEMO.USE(DEMO.GET(p1), local_1);"), "{text}");
    assert_eq!(read, Ok(()), "{text}");
    // With the name off every statement stands as it did.
    let options = Options::default().without(Pass::InPlace);
    let names = Names::default();
    let project = crate::gta6::script::Project::empty();
    let cx = crate::gta6::script::Context::new(&names, project, options);
    let mut text = String::new();
    print::function_in(&mut text, &filled, &cx);
    assert!(text.contains("p0.f_38 = local_1;"), "{text}");
    assert_eq!(
        agrees_source(&filled, &text, options, false),
        Ok(()),
        "{text}"
    );
    // A local an address handed out below it may reach keeps the statement that assigns it.
    let seen = function(vec![
        simple(Stmt::Eval(native("FILL", vec![address(0)]))),
        bare(),
        stored(p(0)),
    ]);
    let (text, read) = round_trip(&seen);
    assert!(text.contains("p0.f_38 = local_1;"), "{text}");
    assert_eq!(read, Ok(()), "{text}");
}

#[test]
fn a_string_reads_as_its_text_where_the_project_read_the_programs_strings() {
    use crate::gta6::script::project::ProgramInfo;
    let own = 0x1122_3344;
    let held = |offset: u32| {
        function(vec![tree::Stmt::Return(Some(Expr::StringConstant {
            program: own,
            offset,
        }))])
    };
    let mut project = crate::gta6::script::Project::default();
    let mut info = ProgramInfo {
        program: own,
        ..ProgramInfo::default()
    };
    info.strings.insert(8, String::new());
    info.strings.insert(16, "zq text".to_owned());
    project.programs.insert(own, info);
    let names = Names::default();
    let cx = crate::gta6::script::Context::new(&names, &project, Options::default());
    let read = |f: &tree::Function, text: &str| {
        agrees_source_with(f, text, Options::default(), false, &project)
    };
    for (offset, written) in [(8, "return \"\";"), (16, "return \"zq text\";")] {
        let f = held(offset);
        let mut text = String::new();
        print::function_in(&mut text, &f, &cx);
        assert!(text.contains(written), "{text}");
        assert_eq!(read(&f, &text), Ok(()), "{text}");
        let other = text.replace(written, "return \"zq other\";");
        assert!(
            matches!(read(&f, &other), Err(ReparseError::Differs { .. })),
            "{other}"
        );
    }
    // A string the project read no text of goes by its offset.
    let f = held(24);
    let mut text = String::new();
    print::function_in(&mut text, &f, &cx);
    assert!(text.contains("return String_18;"), "{text}");
    assert_eq!(read(&f, &text), Ok(()), "{text}");
}

#[test]
fn a_zero_at_the_top_of_a_lambda_is_no_statement_and_one_of_its_binder_is_its_own() {
    use crate::gta6::script::ir::Expr;
    // The lambda reads through the address of a local of its own first: declared at its top with its zero.
    let address = Expr::AddrOf {
        var: Var::Local(3),
        cell: 0,
    };
    let lambda = lambda_body(vec![simple(Stmt::Eval(native("USE", vec![p(1), address])))]);
    // The binder assigns a zero to a local of the same name first, where it declares it.
    let mut binds = binder();
    binds.body.insert(
        0,
        simple(set(
            Var::Local(3),
            Expr::Const(crate::gta6::script::ir::Const::i32(0)),
        )),
    );
    binds.body.push(used(local(3)));
    let (text, read) = bound_read(&binds, &lambda, None);
    assert_eq!(text.matches("Cell local_3 = 0;").count(), 2, "{text}");
    assert_eq!(read, Ok(()), "{text}");
    // The binder's own is its statement: without it, the text holds another function.
    let first = text.find("Cell local_3 = 0;").unwrap_or(0);
    let mut dropped = text.clone();
    dropped.replace_range(first..first + "Cell local_3 = 0;".len(), "");
    let (_, read) = bound_read(&binds, &lambda, Some(dropped.as_str()));
    assert!(read.is_err(), "{dropped}");
}

#[test]
fn a_single_use_block_lambda_inlines_into_its_call_and_reads_back() {
    let lambda = lambda_body(vec![
        simple(Stmt::Eval(native("USE", vec![p(1)]))),
        simple(Stmt::Eval(native("USE", vec![p(1)]))),
    ]);
    let mut binds = binder();
    // Make local_2 single-use right in the next call so `in-place` inlines the block lambda.
    binds.body.push(used(local(2)));
    let (text, read) = bound_read(&binds, &lambda, None);
    assert!(text.contains("DEMO.USE((Cell p1) =>"), "{text}");
    assert!(!text.contains("local_2 = ("), "{text}");
    assert_eq!(read, Ok(()), "{text}");
    // Dropping a statement inside the inlined block lambda is detected as differing.
    let broken = text.replacen("DEMO.USE(p1);\n", "", 1);
    let (_, read) = bound_read(&binds, &lambda, Some(broken.as_str()));
    assert!(read.is_err(), "{broken}");
}
