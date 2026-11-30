use super::*;
use crate::gta6::script::sample;

/// A listing of one function with one parameter and two locals, whose statements start on line 12.
fn listing_of(body: &str) -> String {
    format!(
        "[VmProgram(0x00000001U)]
public static class Program_00000001
{{
    [VmFunction(0x000000)]
    public static void func_000000(VmValue arg0) // 0x000000
    {{
        VmValue[] parameters = new VmValue[] {{ arg0 }};
        VmValue[] locals = new VmValue[2];
        ref VmValue p0 = ref parameters[0];
        ref VmValue local_0 = ref locals[0];
        ref VmValue local_1 = ref locals[1];
{body}
    }}
}}
"
    )
}

fn read(body: &str) -> Result<Vec<tree::Stmt>, ListingError> {
    let text = listing_of(body);
    let listing = Listing::open(&text)?;
    let mut functions = listing.functions();
    let first = functions.next().expect("the listing holds a function")?;
    if let Some(second) = functions.next() {
        second?;
        panic!("the listing holds one function");
    }
    Ok(first.body)
}

/// The value the one statement `local_0 = <expr>;` assigns.
fn value(expr: &str) -> Expr {
    let body = read(&format!("        local_0 = {expr};")).expect("the statement reads");
    match body.as_slice() {
        [tree::Stmt::Simple(Stmt::Assign {
            target: Var::Local(0),
            value,
        })] => value.clone(),
        other => panic!("not one assignment to local_0: {other:?}"),
    }
}

fn sample_functions() -> Vec<tree::Function> {
    let listing = Listing::open(sample::LISTING).expect("the sample opens");
    listing
        .functions()
        .collect::<Result<_, _>>()
        .expect("every function of the sample reads")
}

#[test]
fn the_sample_reads_with_its_head_and_declarations() {
    let listing = Listing::open(sample::LISTING).expect("the sample opens");
    assert_eq!(listing.program, 0x1122_3344);
    assert_eq!(
        listing.imports,
        [
            Import {
                index: 1,
                program: 0x0A0B_0C0D,
                types: 2..100
            },
            Import {
                index: 2,
                program: 0x1A2B_3C4D,
                types: 100..250
            },
        ]
    );
    assert_eq!(listing.declarations().len(), 12);
    let native = listing.declarations().get("Native.DEMO.GET_THING");
    assert_eq!(
        native,
        Some(&Wrapper {
            target: Target::Call(Callee::Native {
                namespace: Some("DEMO".to_owned()),
                name: "GET_THING".to_owned(),
                hash: 0x5555_6666_7777_8888,
                rva: 0x0102_030C,
            }),
            returns: 1,
            params: 1,
        })
    );

    let functions = sample_functions();
    let names: Vec<&str> = functions.iter().map(|f| f.head.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "func_000000",
            "func_000100",
            "func_000200",
            "func_000300",
            "main"
        ]
    );
    let statements: Vec<usize> = functions
        .iter()
        .map(|f| tree::counts(&f.body).statements)
        .collect();
    assert_eq!(statements, sample::STATEMENTS);
}

#[test]
fn operators_bind_as_c_sharp_binds_them() {
    let var = |n| Expr::cast(Scalar::I32, Expr::Var(Var::Local(n)));
    let one = || Expr::Const(Const::i32(1));
    assert_eq!(
        value("as_i32(local_0) + as_i32(local_1) * 1"),
        Expr::binary(BinOp::Add, var(0), Expr::binary(BinOp::Mul, var(1), one()))
    );
    assert_eq!(
        value("as_i32(local_0) - as_i32(local_1) - 1"),
        Expr::binary(BinOp::Sub, Expr::binary(BinOp::Sub, var(0), var(1)), one())
    );
    assert_eq!(
        value("as_i32(local_0) << 1 < as_i32(local_1) & 1"),
        Expr::binary(
            BinOp::And,
            Expr::binary(BinOp::Lt, Expr::binary(BinOp::Shl, var(0), one()), var(1)),
            one()
        )
    );
}

#[test]
fn a_step_is_an_assignment_of_the_stepped_low_bits() {
    let step_of = |var: Var, op: BinOp| {
        tree::Stmt::Simple(Stmt::Assign {
            target: var,
            value: Expr::binary(
                op,
                Expr::cast(Scalar::I32, Expr::Var(var)),
                Expr::Const(Const::i32(1)),
            ),
        })
    };
    let body = read("        local_0++;\n        p0--;\n        local_1 = p0++;").expect("reads");
    assert_eq!(
        body,
        [
            step_of(Var::Local(0), BinOp::Add),
            step_of(Var::Param(0), BinOp::Sub),
            tree::Stmt::Simple(Stmt::Assign {
                target: Var::Local(1),
                value: Expr::Var(Var::Param(0)),
            }),
            step_of(Var::Param(0), BinOp::Add),
        ]
    );
    assert_eq!(
        read("        local_0 = as_i32(local_0) + 1;").expect("reads"),
        [step_of(Var::Local(0), BinOp::Add)],
        "the spelled-out form is the same statement"
    );
    assert!(
        read("        p0 = p0++;").is_err(),
        "a variable stepped into itself keeps its old value, which two statements would not"
    );
}

#[test]
fn a_malformed_listing_is_refused_with_its_line() {
    let line_of = |body: &str| read(body).expect_err("the body is refused").line();
    assert_eq!(
        line_of("        local_0 = 1;\n        local_1 = bogus(2);"),
        13
    );
    assert_eq!(line_of("        local_0 = (1;"), 12);
    assert_eq!(line_of("        local_0 = load_u32(p0, 0x0);"), 12);
    assert_eq!(line_of("        local_0 = 1\n        local_1 = 2;"), 13);
    assert_eq!(line_of("        local_0 = 12x;"), 12);
    assert_eq!(line_of("        1 = local_0;"), 12);
    assert_eq!(line_of("        local_0;"), 12);
    assert_eq!(line_of("        (local_0, local_1) = (1);"), 12);
    assert_eq!(line_of("        goto somewhere;"), 12);
    assert_eq!(line_of("        local_0 = \"open;"), 12);
    assert_eq!(
        line_of("        if (p0)\n        {\n            local_0 = 1;"),
        17,
        "a block left open takes the function's brace, and the listing then ends a brace short"
    );
    assert_eq!(
        line_of("        local_0 = 1;\n        }"),
        15,
        "a brace too many closes the program class early"
    );
    assert_eq!(
        line_of("        local_0 = ((as_i32(1) << unchecked((int)(1.5f))));"),
        12,
        "an `(int)` cast of a float is no reinterpretation"
    );
    assert_eq!(
        read("        local_0 = 1;\n\n        Native.DEMO.MISSING(1);"),
        Err(ListingError::Undeclared {
            line: 14,
            path: "Native.DEMO.MISSING".to_owned()
        })
    );
}

#[test]
fn a_malformed_head_or_declaration_is_refused() {
    let no_program = Listing::open("public static class Program_00000001\n{\n}\n");
    assert_eq!(no_program.expect_err("no program line").line(), 2);
    let stray = Listing::open("[VmProgram(0x00000001U)]\nint x;\n");
    assert_eq!(stray.expect_err("a line no head holds").line(), 2);

    let with = |declaration: &str| {
        let text = format!(
            "[VmProgram(0x00000001U)]\npublic static class Program_00000001\n{{\n    public static class Native\n    {{\n        {declaration}\n    }}\n}}\n"
        );
        Listing::open(&text).map(|listing| listing.declarations().len())
    };
    assert_eq!(
        with("public static void A(VmValue p0) => Vm.Native(0x1UL, 0x2U, 0, p0);"),
        Ok(1)
    );
    let refused = [
        // One cell that is not opened with `[0]`.
        "public static VmValue A(VmValue p0) => Vm.Native(0x1UL, 0x2U, 1, p0);",
        // Declared to yield nothing, and yielding a cell.
        "public static void A(VmValue p0) => Vm.Native(0x1UL, 0x2U, 1, p0)[0];",
        // Arguments out of order.
        "public static void A(VmValue p0, VmValue p1) => Vm.Native(0x1UL, 0x2U, 0, p1, p0);",
        // A script call in the natives' class.
        "public static void A(VmValue p0) => Vm.Script(0x1U, 0x2, 0, p0);",
    ];
    for declaration in refused {
        let error = with(declaration).expect_err(declaration);
        assert_eq!(error.line(), 6, "{declaration}");
    }
}
