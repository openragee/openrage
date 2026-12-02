use super::*;

#[test]
fn the_profile_is_said_with_the_likely_readings_it_writes() {
    let source = Options::default();
    let said = profile_said(&source);
    assert_eq!(said, "source (also every likely reading)");
    let exact = profile_said(&source.profiled(Profile::Exact));
    assert_eq!(exact, "exact (what the code or a list states)");
    let one = profile_said(&source.profiled(Profile::Exact).with(Pass::Tests));
    assert!(one.ends_with("readings: tests)"), "{one}");
    // Where most are on, the header names those left out.
    let most = profile_said(&source.without(Pass::Tests));
    assert_eq!(most, "source (also every likely reading but tests)");
}

#[test]
fn a_class_is_declared_under_a_name_csharp_takes() {
    let shown = "System.Collections.Generic.Dictionary<System.Int64, System.Delegate>";
    assert_eq!(declared_name(shown, false), "Dictionary_Int64_Delegate");
    assert_eq!(
        declared_name(shown, true),
        "System_Collections_Generic_Dictionary_System_Int64_System_Delegate"
    );
    let nested = "System.Collections.Generic.Dictionary<HashString, System.Collections.Generic.List<type_1>>";
    assert_eq!(
        declared_name(nested, false),
        "Dictionary_HashString_List_type_1"
    );
    // A name that is one already is kept, and one C# reserves takes an `@`.
    assert_eq!(
        declared_name("type_0123456789ABCDEF", false),
        "type_0123456789ABCDEF"
    );
    assert_eq!(declared_name("Vector3", false), "Vector3");
    assert_eq!(declared_name("event", false), "@event");
    assert_eq!(ident("default"), "@default");
    assert_eq!(ident("defaults"), "defaults");
}

mod casts {
    use crate::gta6::script::ir::{
        Callee, Const, Expr, FunctionKey, Kind, Scalar, Stmt, StoreKind, TypeKey, Var,
    };
    use crate::gta6::script::print::tests::{kinds, load, local, param};
    use crate::gta6::script::print::Writer;
    use crate::gta6::script::project::FieldFacts;
    use crate::gta6::script::project::{Param, Signature};
    use crate::gta6::script::Pass;
    use crate::gta6::script::{Context, Names, Options, Project};

    const OWNER: &str = "type_00000000000000AB";

    /// A project whose type `OWNER` declares an `int` at 0 and at 0x10, a `byte` at 0x14, four bytes of no kind at 0x18 and a `double` at 0x20.
    fn project() -> Project {
        let mut project = Project::default();
        let field = |offset: u32, bytes: u32, kind: Kind| FieldFacts {
            offset,
            bytes,
            kind,
        };
        let fields = vec![
            field(0, 4, Kind::I32),
            field(0x10, 4, Kind::I32),
            field(0x14, 1, Kind::U8),
            field(0x18, 4, Kind::Unknown),
            field(0x20, 8, Kind::F64),
        ];
        project.fields.insert(TypeKey(0xAB), fields);
        project
    }

    /// The text of the simple statement `s` in a function whose `p0` holds an `OWNER`, whose `local_0` is an `int` and whose `local_1` a `uint`.
    fn written(s: &Stmt, project: &Project) -> String {
        written_with(s, project, Options::default())
    }

    /// [`written`] with the passes `options` has on.
    fn written_with(s: &Stmt, project: &Project, options: Options) -> String {
        let names = Names::default();
        let cx = Context::new(&names, project, options);
        let head = kinds(&[
            (Var::Param(0), Kind::Object(OWNER.to_owned())),
            (Var::Local(0), Kind::I32),
            (Var::Local(1), Kind::U32),
        ]);
        let mut out = String::new();
        Writer::in_context(&mut out, &cx, &head).simple(s)
    }

    fn cast(to: Scalar, e: Expr) -> Expr {
        Expr::Cast { to, e: Box::new(e) }
    }

    fn store(kind: StoreKind, offset: u32, value: Expr) -> Stmt {
        Stmt::Store {
            kind,
            addr: param(0),
            offset,
            value,
        }
    }

    fn assign(n: u32, value: Expr) -> Stmt {
        Stmt::Assign {
            target: Var::Local(n),
            value,
        }
    }

    #[test]
    fn a_read_of_a_field_the_text_names_as_wide_as_it_is_declared_takes_no_cast() {
        let declared = project();
        let read = |ty: Scalar, offset: u32| assign(2, load(ty, param(0), offset));
        assert_eq!(
            written(&read(Scalar::I32, 0x10), &declared),
            "local_2 = p0.f_10"
        );
        // Four bytes of no kind read bare are those of an int.
        assert_eq!(
            written(&read(Scalar::I32, 0x18), &declared),
            "local_2 = p0.f_18"
        );
        // Another reading of the bytes is said, and so is one of no declared field.
        assert_eq!(
            written(&read(Scalar::U32, 0x10), &declared),
            "local_2 = (uint)p0.f_10"
        );
        assert_eq!(
            written(&read(Scalar::I32, 0x20), &declared),
            "local_2 = (int)p0.f_20"
        );
        let none = Project::default();
        assert_eq!(
            written(&read(Scalar::I32, 0x10), &none),
            "local_2 = (int)p0.f_10"
        );
    }

    #[test]
    fn a_read_of_a_field_of_another_width_or_kind_keeps_its_cast_into_an_integer() {
        let declared = project();
        let int = |offset: u32| load(Scalar::I32, param(0), offset);
        // Four bytes read where the class declares a byte or a double are neither.
        assert_eq!(
            written(&assign(0, int(0x14)), &declared),
            "local_0 = (int)p0.f_14"
        );
        assert_eq!(
            written(&assign(0, int(0x20)), &declared),
            "local_0 = (int)p0.f_20"
        );
        assert_eq!(
            written(&store(StoreKind::I32, 0x10, int(0x14)), &declared),
            "p0.f_10 = (int)p0.f_14"
        );
        let call = |arg: Expr| {
            Stmt::Eval(Expr::Call {
                callee: Callee::Local {
                    at: 0x100,
                    name: "func_000100".to_owned(),
                },
                args: vec![arg],
                returns: Some(0),
            })
        };
        let mut takes = declared.clone();
        takes.signatures.insert(
            FunctionKey::new(0x1122_3344, 0x100),
            Signature {
                params: vec![Param {
                    kind: Kind::I32,
                    cells: 1,
                }],
                returns: 0,
                result: Kind::Unknown,
            },
        );
        assert_eq!(
            written(&call(int(0x20)), &takes),
            "func_000100((int)p0.f_20)"
        );
        assert_eq!(written(&call(int(0x10)), &takes), "func_000100(p0.f_10)");
    }

    #[test]
    fn the_first_bytes_of_what_a_variable_holds_name_no_field() {
        let declared = project();
        // `*p0` is the cell p0 points at, whatever the class declares at 0: the cast says four bytes.
        assert_eq!(
            written(&assign(2, load(Scalar::I32, param(0), 0)), &declared),
            "local_2 = (int)*p0"
        );
        assert_eq!(
            written(&assign(2, load(Scalar::U64, param(0), 0)), &declared),
            "local_2 = *p0"
        );
    }

    #[test]
    fn a_call_of_a_script_function_is_of_the_result_its_head_says() {
        let mut project = project();
        let signature = |params: Vec<Param>, returns: u32, result: Kind| Signature {
            params,
            returns,
            result,
        };
        let int = Param {
            kind: Kind::I32,
            cells: 1,
        };
        let key = |at: u32| FunctionKey::new(0x1122_3344, at);
        let sigs = &mut project.signatures;
        sigs.insert(key(0x100), signature(Vec::new(), 1, Kind::F32));
        sigs.insert(key(0x110), signature(Vec::new(), 1, Kind::Bool));
        sigs.insert(key(0x120), signature(Vec::new(), 1, Kind::Unknown));
        sigs.insert(key(0x200), signature(vec![int], 0, Kind::Unknown));
        let call = |at: u32, args: Vec<Expr>, returns: u32| Expr::Call {
            callee: Callee::Local {
                at,
                name: format!("func_{at:06X}"),
            },
            args,
            returns: Some(returns),
        };
        let passed = |at: u32| {
            let value = cast(Scalar::I32, call(at, vec![param(1)], 1));
            Stmt::Eval(call(0x200, vec![value], 0))
        };
        assert_eq!(
            written(&passed(0x100), &project),
            "func_000200((int)func_000100(p1))"
        );
        assert_eq!(
            written(&passed(0x110), &project),
            "func_000200((int)func_000110(p1))"
        );
        // A head of no stated result is a `Cell`'s.
        assert_eq!(
            written(&passed(0x120), &project),
            "func_000200(func_000120(p1))"
        );
        // A byte field takes a `bool` only under its cast.
        let truth = cast(Scalar::U8, call(0x110, vec![param(1)], 1));
        assert_eq!(
            written(&store(StoreKind::U8, 0x14, truth), &project),
            "p0.f_14 = (byte)func_000110(p1)"
        );
    }

    #[test]
    fn a_global_and_a_runtime_method_are_of_the_kind_they_are_declared() {
        use crate::gta6::script::project::ProgramInfo;
        let mut project = Project::default();
        let cell = |offset: u32, kind: Kind| FieldFacts {
            offset,
            bytes: 4,
            kind,
        };
        let info = ProgramInfo {
            program: 0x1122_3344,
            global_cells: vec![cell(0x10, Kind::I32), cell(0x14, Kind::F32)],
            ..ProgramInfo::default()
        };
        project.programs.insert(0x1122_3344, info);
        let global = |offset: u32| {
            let var = Var::Global {
                program: 0x1122_3344,
                offset,
                statics: false,
            };
            cast(Scalar::I32, Expr::Var(var))
        };
        assert_eq!(
            written(&assign(0, global(0x10)), &project),
            "local_0 = Global_10"
        );
        // A float's bits are no int: the cast says which reading the code makes.
        assert_eq!(
            written(&assign(0, global(0x14)), &project),
            "local_0 = (int)Global_14"
        );
        // A global no access is seen of is declared `Cell`.
        assert_eq!(
            written(&assign(0, global(0x18)), &project),
            "local_0 = Global_18"
        );
        let runtime = |path: &str| {
            let call = Expr::Call {
                callee: Callee::Builtin {
                    path: path.to_owned(),
                    ty: 1,
                    method: 2,
                },
                args: vec![param(1)],
                returns: Some(1),
            };
            assign(0, cast(Scalar::I32, call))
        };
        assert_eq!(
            written(&runtime("System.Convert.ToInt32"), &project),
            "local_0 = System.Convert.ToInt32(p1)"
        );
        assert_eq!(
            written(&runtime("System.Convert.ToInt64"), &project),
            "local_0 = (int)System.Convert.ToInt64(p1)"
        );
    }

    #[test]
    fn implied_casts_off_writes_every_cast_and_no_words_of_them() {
        let declared = project();
        let off = Options::default().without(Pass::ImpliedCasts);
        let read = assign(0, load(Scalar::I32, param(0), 0x10));
        assert_eq!(written(&read, &declared), "local_0 = p0.f_10");
        assert_eq!(
            written_with(&read, &declared, off),
            "local_0 = (int)p0.f_10"
        );
        let given = assign(0, cast(Scalar::I32, param(1)));
        assert_eq!(written_with(&given, &declared, off), "local_0 = (int)p1");
        let stored = store(StoreKind::U8, 0x14, Expr::Const(Const::i32(1)));
        assert_eq!(written_with(&stored, &declared, off), "p0.f_14 = (byte)1");
        let byte = cast(Scalar::U32, cast(Scalar::U8, param(1)));
        assert_eq!(
            written_with(&assign(2, byte), &declared, off),
            "local_2 = (uint)(byte)p1"
        );
        let words = crate::gta6::script::print::words(&Options::default()).replace("\n//   ", " ");
        assert!(words.contains("low bytes as that integer"), "{words}");
        let words = crate::gta6::script::print::words(&off).replace("\n//   ", " ");
        assert!(!words.contains("low bytes as that integer"), "{words}");
    }

    #[test]
    fn a_variable_of_an_integer_says_the_reading_a_cast_to_it_would() {
        let none = Project::default();
        // A cell of no proved kind, and an integer that widens into it, need no cast.
        assert_eq!(
            written(&assign(0, cast(Scalar::I32, param(1))), &none),
            "local_0 = p1"
        );
        let byte = load(Scalar::U8, param(1), 0x8);
        assert_eq!(
            written(&assign(0, cast(Scalar::I32, byte)), &none),
            "local_0 = (byte)p1.f_8"
        );
        // A read of four bytes through a place of no declared kind is the int it is put in.
        let read = load(Scalar::I32, param(1), 0x8);
        assert_eq!(written(&assign(0, read), &none), "local_0 = p1.f_8");
        // ⚠ A `uint` in an `int` changes the cell's upper half: the cast stays, as one of another integer does.
        assert_eq!(
            written(&assign(0, cast(Scalar::U32, param(1))), &none),
            "local_0 = (uint)p1"
        );
        assert_eq!(
            written(&assign(1, cast(Scalar::U32, local(0))), &none),
            "local_1 = (uint)local_0"
        );
    }

    #[test]
    fn a_parameter_and_a_result_of_an_integer_say_the_reading_a_cast_to_it_would() {
        use crate::gta6::script::ir::Returns;
        use crate::gta6::script::print::tests::{function_of, written_in};
        use crate::gta6::script::tree;
        let int = |cells: u32| Param {
            kind: Kind::I32,
            cells,
        };
        let mut project = Project::default();
        let signature = |result: Kind| Signature {
            params: vec![int(1)],
            returns: 1,
            result,
        };
        project
            .signatures
            .insert(FunctionKey::new(0x1122_3344, 0x100), signature(Kind::I32));
        project
            .signatures
            .insert(FunctionKey::new(0x1122_3344, 0x40), signature(Kind::I32));
        let call = Expr::Call {
            callee: Callee::Local {
                at: 0x100,
                name: "func_000100".to_owned(),
            },
            args: vec![cast(Scalar::I32, param(1))],
            returns: Some(1),
        };
        assert_eq!(
            written(&Stmt::Eval(call.clone()), &project),
            "func_000100(p1)"
        );
        let none = Project::default();
        assert_eq!(written(&Stmt::Eval(call), &none), "func_000100((int)p1)");
        // The function's own head says `int`: what it returns takes no cast to one.
        let mut head = kinds(&[]);
        head.returns = Returns::Cell;
        head.params = 2;
        let body = vec![tree::Stmt::Return(Some(cast(Scalar::I32, param(1))))];
        let names = Names::default();
        let text = written_in(
            &function_of(head.clone(), body.clone()),
            &Context::new(&names, &project, Options::default()),
        );
        assert!(text.contains("    return p1;\n"), "{text}");
        let text = written_in(
            &function_of(head, body),
            &Context::new(&names, &none, Options::default()),
        );
        assert!(text.contains("    return (int)p1;\n"), "{text}");
    }

    #[test]
    fn a_cast_over_a_narrower_integer_csharp_widens_unasked_is_left_out() {
        let none = Project::default();
        let byte = || cast(Scalar::U8, param(1));
        assert_eq!(
            written(&assign(2, cast(Scalar::U32, byte())), &none),
            "local_2 = (byte)p1"
        );
        assert_eq!(
            written(&assign(2, cast(Scalar::I32, byte())), &none),
            "local_2 = (byte)p1"
        );
        // A signed one has no unsigned home: `(uint)(short)` stays.
        let short = cast(Scalar::I16, param(1));
        assert_eq!(
            written(&assign(2, cast(Scalar::U32, short)), &none),
            "local_2 = (uint)(short)p1"
        );
    }

    #[test]
    fn a_negative_number_after_a_sign_stands_with_no_parenthesis() {
        use crate::gta6::script::ir::BinOp;
        let none = Project::default();
        let sum = Expr::binary(BinOp::Add, local(5), Expr::Const(Const::i32(-100_000)));
        assert_eq!(
            written(&assign(2, sum), &none),
            "local_2 = local_5 + -100000"
        );
    }

    #[test]
    fn a_global_of_another_program_no_list_names_is_a_member_of_its_class() {
        let none = Project::default();
        let global = |program: u32, statics: bool| {
            Expr::Var(Var::Global {
                program,
                offset: 0x48,
                statics,
            })
        };
        let read = |program: u32, statics: bool| assign(2, global(program, statics));
        assert_eq!(
            written(&read(0xCD, false), &none),
            "local_2 = program_000000CD.Global_48"
        );
        assert_eq!(
            written(&read(0xCD, true), &none),
            "local_2 = program_000000CD.Static_48"
        );
        // The program's own is its class's, written by its name alone.
        assert_eq!(
            written(&read(0x1122_3344, false), &none),
            "local_2 = Global_48"
        );
    }

    #[test]
    fn a_store_to_a_field_the_text_names_says_the_reading_a_cast_would() {
        let declared = project();
        assert_eq!(
            written(&store(StoreKind::I32, 0x10, param(1)), &declared),
            "p0.f_10 = p1"
        );
        let byte = Expr::Const(Const::i32(1));
        assert_eq!(
            written(&store(StoreKind::U8, 0x14, byte.clone()), &declared),
            "p0.f_14 = 1"
        );
        assert_eq!(
            written(
                &store(StoreKind::I32, 0x18, cast(Scalar::U32, param(1))),
                &declared
            ),
            "p0.f_18 = p1"
        );
        // A place no class declares keeps the width its cast says.
        let none = Project::default();
        assert_eq!(
            written(&store(StoreKind::U8, 0x14, byte), &none),
            "p0.f_14 = (byte)1"
        );
        assert_eq!(
            written(&store(StoreKind::I32, 0x10, param(1)), &none),
            "p0.f_10 = (int)p1"
        );
    }
}

#[test]
fn a_runtime_type_is_written_by_its_last_part_where_nothing_else_is_and_its_namespace_used() {
    let mut names = Names::default();
    let listed = [
        (0x8000_0000u64, "System.Object"),
        (0x8000_0001, "System.Int64"),
        (0x8000_0002, "System.Collections.Generic.Dictionary_2"),
        (0x8000_0003, "System.Convert"),
        (0x8000_0004, "System.Random"),
        (0x8000_0005, "System.Threading.Tasks.Task"),
    ];
    for (key, name) in listed {
        names.types.insert(key, name.to_owned());
    }
    let body = "\
class type_1 : System.Object
{
    void f(System.Collections.Generic.Dictionary<System.Int64, System.Convert> p1)
    {
        System.Collections.Generic.Dictionary_2.Insert(this, System.Convert.ToInt64(p1));
        System.Random.Next(\"System.Random\"); // System.Convert
        Task<int> t = System.Threading.Tasks.Task.Run();
        Random.Shared();
    }
}
";
    let declared = BTreeSet::new();
    let (text, used) = shortened(body, &names, &declared);
    let expected = "\
class type_1 : object
{
    void f(Dictionary<long, System.Convert> p1)
    {
        Dictionary_2.Insert(this, System.Convert.ToInt64(p1));
        System.Random.Next(\"System.Random\"); // System.Convert
        Task<int> t = System.Threading.Tasks.Task.Run();
        Random.Shared();
    }
}
";
    // ⚠ `Random` and `Task` already start a path of the code: no type of their namespaces is cut
    // short, so that a reader of the file tells each path from one cut.
    assert_eq!(text, expected);
    assert_eq!(used, vec!["System.Collections.Generic"]);
    let alone = body.replace("        Random.Shared();\n", "");
    let alone = alone.replace("Task<int> t", "var t");
    let (text, used) = shortened(&alone, &names, &BTreeSet::new());
    assert!(
        text.contains("Convert.ToInt64(p1)") && !text.contains("System.Convert.To"),
        "{text}"
    );
    assert!(
        text.contains("        Random.Next(") && text.contains("= Task.Run()"),
        "{text}"
    );
    let spaces = vec![
        "System",
        "System.Collections.Generic",
        "System.Threading.Tasks",
    ];
    assert_eq!(used, spaces);
    // The printer's own `Guid.Empty` is no head of another thing: it is `System`'s, and needs its `using`.
    let guid = alone.replace("var t", "var g = Guid.Empty;\n        var t");
    let (text, used) = shortened(&guid, &names, &BTreeSet::new());
    assert!(
        text.contains("        Random.Next(") && text.contains("Guid.Empty"),
        "{text}"
    );
    assert_eq!(used, spaces);
    let (_, used) = shortened("x = Guid.Empty;", &names, &BTreeSet::new());
    assert_eq!(used, vec!["System"]);
    let (_, used) = shortened("x = Guid.Empty;", &Names::default(), &BTreeSet::new());
    assert_eq!(used, vec!["System"]);
    let (_, used) = shortened("x = Guid.Empty; Random.Shared();", &names, &BTreeSet::new());
    assert!(used.is_empty(), "{used:?}");
    // A class of the file of the same last part keeps the full name too.
    let declared: BTreeSet<String> = ["Convert".to_owned()].into();
    let (text, _) = shortened("System.Convert.ToInt64(p1);", &names, &declared);
    assert_eq!(text, "System.Convert.ToInt64(p1);");
    assert_eq!(header_len("// a\n// b\n\nx\n"), 10);
}

#[test]
fn a_switch_needs_no_uint_where_an_int_holds_every_label() {
    use crate::gta6::script::ir::Expr;
    use crate::gta6::script::print::tests::{function_of, kinds, param, written_in};
    use crate::gta6::script::tree::{self, Case};
    use crate::gta6::script::{Context, Project};
    let case = |labels: &[Option<i64>]| Case {
        labels: labels.to_vec(),
        body: Vec::new(),
    };
    let fits = [case(&[Some(0x2DAB_CF39), Some(7)]), case(&[None])];
    assert!(int_labels(&fits));
    let past = [case(&[Some(0x2DAB_CF39)]), case(&[Some(0xB5FE_237E)])];
    assert!(!int_labels(&past));
    // A label below zero is written as the `uint` of its bits.
    assert!(!int_labels(&[case(&[Some(-5)])]));
    // The switch itself: on the `int` the code compares, or the `uint` where a label is past it.
    let switch = |labels: &[Option<i64>]| {
        let value = Expr::Cast {
            to: Scalar::I32,
            e: Box::new(param(1)),
        };
        let cases = vec![case(labels), case(&[None])];
        let mut head = kinds(&[]);
        head.params = 2;
        function_of(head, vec![tree::Stmt::Switch { value, cases }])
    };
    let (names, none) = (Names::default(), Project::default());
    let on = Context::new(&names, &none, Options::default());
    let text = written_in(&switch(&[Some(0x2DAB_CF39), Some(7)]), &on);
    assert!(text.contains("switch ((int)p1)"), "{text}");
    let text = written_in(&switch(&[Some(0xB5FE_237E)]), &on);
    assert!(text.contains("switch ((uint)p1)"), "{text}");
    let off = Options::default().without(Pass::ImpliedCasts);
    let off = Context::new(&names, &none, off);
    let text = written_in(&switch(&[Some(0x2DAB_CF39), Some(7)]), &off);
    assert!(text.contains("switch ((uint)p1)"), "{text}");
}

#[test]
fn implied_unwraps_field_sugar_and_elides_cast_on_cell_field() {
    use crate::gta6::script::ir::{Expr, ExprSugar, Kind, Scalar, Stmt, TypeKey, Var};
    use crate::gta6::script::print::tests::{kinds, load, param};
    use crate::gta6::script::print::Writer;
    use crate::gta6::script::project::FieldFacts;
    use crate::gta6::script::{Context, Names, Options, Project};
    let owner = TypeKey(0xAB);
    let mut project = Project::default();
    project.fields.insert(
        owner,
        vec![
            FieldFacts {
                offset: 0x10,
                bytes: 4,
                kind: Kind::I32,
            },
            FieldFacts {
                offset: 0x18,
                bytes: 8,
                kind: Kind::Unknown,
            },
        ],
    );
    let mut head = kinds(&[
        (
            Var::Param(0),
            Kind::Object("type_00000000000000AB".to_owned()),
        ),
        (Var::Local(0), Kind::I32),
    ]);
    head.params = 1;
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let mut out = String::new();
    let sugar_i32 = Expr::sugar(
        ExprSugar::Field { owner },
        load(Scalar::I32, param(0), 0x10),
    );
    let s1 = Stmt::Assign {
        target: Var::Local(0),
        value: sugar_i32,
    };
    assert_eq!(
        Writer::in_context(&mut out, &cx, &head).simple(&s1),
        "local_0 = p0.f_10"
    );
    let cell_field = Expr::sugar(
        ExprSugar::Field { owner },
        load(Scalar::U64, param(0), 0x18),
    );
    let s2 = Stmt::Assign {
        target: Var::Local(0),
        value: Expr::cast(Scalar::I32, cell_field),
    };
    assert_eq!(
        Writer::in_context(&mut out, &cx, &head).simple(&s2),
        "local_0 = p0.f_18"
    );
}
