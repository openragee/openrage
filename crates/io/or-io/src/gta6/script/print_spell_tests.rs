use super::*;

fn of(bits: u64, kind: Kind) -> Const {
    Const { bits, kind }
}

#[test]
fn an_int_with_its_top_bit_set_says_it_is_an_int_and_a_hash_is_always_its_eight_digits() {
    // Eight hex digits with the top bit set are a `uint` to C#.
    let negative = Const::i32(0x8C0D_0E0Fu32 as i32);
    assert_eq!(literal(&negative), "unchecked((int)0x8C0D0E0F)");
    assert_eq!(readable_const(&negative), "0x8C0D0E0F", "the form of old");
    // The same bits as a `uint` are the literal C# reads them as.
    assert_eq!(literal(&of(0x8C0D_0E0F, Kind::U32)), "0x8C0D0E0F");
    // An `int` widened with its sign into a cell is still that `int`.
    let widened = of(0xFFFF_FFFF_8C0D_0E0F, Kind::I64);
    assert_eq!(literal(&widened), "unchecked((int)0x8C0D0E0F)");

    assert_eq!(literal(&of(7, Kind::Hash)), "0x00000007");
    assert_eq!(readable_const(&of(7, Kind::Hash)), "7", "the form of old");
    assert_eq!(literal(&of(0x00A1_B2C3, Kind::Hash)), "0x00A1B2C3");
}

#[test]
fn a_float_is_the_shortest_literal_that_reads_back_and_never_a_bare_word() {
    let cases = [
        (Const::f32(15.0), "15.0f"),
        (Const::f32(0.1), "0.1f"),
        (Const::f32(-0.0), "-0.0f"),
        (Const::f32(1e-7), "1e-7f"),
        (Const::f32(f32::INFINITY), "float.PositiveInfinity"),
        (Const::f32(f32::NEG_INFINITY), "float.NegativeInfinity"),
        (of(0x7FC0_0000, Kind::F32), "float_bits(0x7FC00000)"),
        (of(0xFFC0_0001, Kind::F32), "float_bits(0xFFC00001)"),
        (of(2.5f64.to_bits(), Kind::F64), "2.5"),
        (of(1e300f64.to_bits(), Kind::F64), "1e300"),
        (
            of(f64::INFINITY.to_bits(), Kind::F64),
            "double.PositiveInfinity",
        ),
        (
            of(f64::NEG_INFINITY.to_bits(), Kind::F64),
            "double.NegativeInfinity",
        ),
        (
            of(f64::NAN.to_bits(), Kind::F64),
            "double_bits(0x7FF8000000000000UL)",
        ),
    ];
    for (c, text) in &cases {
        assert_eq!(literal(c), *text, "{c:?}");
    }
    // What is written reads back to the same bits.
    for bits in [0x3DCC_CCCDu32, 0x0000_0001, 0x7F7F_FFFF, 0x8000_0000] {
        let text = literal(&of(u64::from(bits), Kind::F32));
        let read = text.strip_suffix('f').and_then(|t| t.parse::<f32>().ok());
        assert_eq!(read.map(f32::to_bits), Some(bits), "{text}");
    }
}

#[test]
fn a_string_keeps_to_its_line() {
    assert_eq!(string("hello"), "\"hello\"");
    assert_eq!(string("a\"b\\c\n\r\t\0"), "\"a\\\"b\\\\c\\n\\r\\t\\0\"");
    // Every character a line could end at, and no `\x`.
    assert_eq!(
        string("\u{1}\u{7F}\u{85}\u{2028}\u{2029}"),
        "\"\\u0001\\u007F\\u0085\\u2028\\u2029\""
    );
    // Any other character is itself.
    assert_eq!(string("é'{}"), "\"é'{}\"");
    for text in ["a\nb", "\u{2028}", "\r"] {
        assert_eq!(string(text).lines().count(), 1, "{text:?}");
    }
}

#[test]
fn only_a_hex_constant_with_its_top_bit_set_is_a_uint_to_c_sharp() {
    let int = |value: u32| Expr::Const(Const::i32(value as i32));
    let cast = |to, e: Expr| Expr::Cast { to, e: Box::new(e) };
    // Written `unchecked((int)0x9A3B5C7D)` alone, and `0x9A3B5C7D` as the `uint` it is beside a `uint`.
    assert_eq!(high(&int(0x9A3B_5C7D)), Some(of(0x9A3B_5C7D, Kind::U32)));
    assert_eq!(
        high(&cast(Scalar::U32, int(0x9A3B_5C7D))),
        Some(of(0x9A3B_5C7D, Kind::U32))
    );
    assert_eq!(
        high(&Expr::Const(of(0x9A3B_5C7D, Kind::Hash))),
        Some(of(0x9A3B_5C7D, Kind::Hash))
    );
    // The top bit clear, a small negative number and a round one are an `int` as they are written.
    assert_eq!(high(&int(0x1A3B_5C7D)), None);
    assert_eq!(high(&int(-1i32 as u32)), None);
    assert_eq!(high(&int(-100_000i32 as u32)), None);
    // A float's bits and a reading of fewer bits under the cast are no such constant.
    assert_eq!(high(&Expr::Const(of(0xBF80_0000, Kind::F32))), None);
    assert_eq!(
        high(&cast(Scalar::I32, cast(Scalar::U8, int(0x9A3B_5C7D)))),
        None
    );
}

#[test]
fn an_int_alone_where_32_bits_are_taken_is_its_eight_digits_without_the_cast() {
    // Only what `literal` writes under `(int)`: the same bits, and the cast gone.
    let negative = Const::i32(0x8C0D_0E0Fu32 as i32);
    assert_eq!(literal(&negative), "unchecked((int)0x8C0D0E0F)");
    assert_eq!(narrow_literal(&negative).as_deref(), Some("0x8C0D0E0F"));
    // What has no cast keeps the literal it has.
    for plain in [
        Const::i32(0x1234_ABCD),
        Const::i32(-1),
        Const::i32(-100_000),
        Const::i32(3000),
        of(0x8C0D_0E0F, Kind::U32),
        of(0x8C0D_0E0F, Kind::Hash),
        Const::f32(-1.0),
    ] {
        assert_eq!(narrow_literal(&plain), None, "{plain:?}");
    }
    // ⚠ A whole cell that is a negative `int` widened keeps the cast: it is what says the upper half.
    for wide in [Kind::I64, Kind::U64, Kind::Unknown] {
        let widened = of(0xFFFF_FFFF_8C0D_0E0F, wide.clone());
        assert_eq!(narrow_literal(&widened), None, "{wide:?}");
        assert_eq!(literal(&widened), "unchecked((int)0x8C0D0E0F)");
    }
    assert!([Kind::I32, Kind::U32, Kind::Hash, Kind::F32]
        .iter()
        .all(narrow_kind));
    assert!([
        Kind::I64,
        Kind::Unknown,
        Kind::Bool,
        Kind::U16,
        Kind::Pointer
    ]
    .iter()
    .all(|kind| !narrow_kind(kind)));
}

#[test]
fn what_the_project_proves_a_parameter_is_gives_zero_cells_their_type_and_bits_their_float() {
    use crate::gta6::script::print::tests::{high, int};
    use crate::gta6::script::project::{Param, Signature};
    use crate::gta6::script::{Level, Names, Options, Project};
    let param = |kind: Kind, cells: u32| Param { kind, cells };
    let signature = Signature {
        params: vec![
            param(Kind::F32, 1),
            param(Kind::Handle, 2),
            param(Kind::Unknown, 1),
        ],
        returns: 0,
        result: Kind::Unknown,
    };
    let mut project = Project::default();
    project
        .signatures
        .insert(FunctionKey::new(0x1122_3344, 0x100), signature);
    let call = |args: Vec<Expr>| Expr::Call {
        callee: Callee::Local {
            at: 0x100,
            name: "func_000100".to_owned(),
        },
        args,
        returns: Some(0),
    };
    let (names, structured) = (Names::default(), Options::at(Level::Structured));
    let text_of = |args: Vec<Expr>| called_in(&names, &project, structured, call(args));
    let minus_one = || {
        Expr::Const(Const {
            bits: 0xFFFF_FFFF_BF80_0000,
            kind: Kind::I64,
        })
    };
    // The float only where the parameter is one: one of no proved kind keeps the number.
    let text = text_of(vec![minus_one(), Expr::ZeroSlots(2), minus_one()]);
    let expected = "func_000100(-1.0f, default(Handle), unchecked((int)0xBF800000) /* -1.0f */)";
    assert_eq!(text, expected);

    // ⚠ Bits of no float a script states, and a constant whose upper half is no widening, stay numbers.
    let text = text_of(vec![int(5), Expr::ZeroSlots(2), int(1)]);
    assert_eq!(text, "func_000100(5, default(Handle), 1)");
    let odd = Expr::Const(Const {
        bits: 0x0000_0001_3F80_0000,
        kind: Kind::I64,
    });
    let text = text_of(vec![odd, Expr::ZeroSlots(2), high()]);
    assert!(text.starts_with("func_000100(0x13F800000, "), "{text}");
    // ⚠ An argument of other cells than its parameter takes: nothing from it on answers one.
    let text = text_of(vec![Expr::ZeroSlots(2), minus_one()]);
    let expected = "func_000100(default(Cells2), unchecked((int)0xBF800000) /* -1.0f */)";
    assert_eq!(text, expected);
}

#[test]
fn a_negative_int_in_hex_is_unchecked_under_file_class_and_the_cast_of_old_without() {
    let value = Const {
        bits: 0x8000_0001,
        kind: Kind::I32,
    };
    assert_eq!(literal(&value), "unchecked((int)0x80000001)");
    assert_eq!(literal_with(&value, false), "(int)0x80000001");
}

/// The statement that evaluates `call`, as true C# writes it with the names, the project and the options given.
fn called_in(
    names: &crate::gta6::script::Names,
    project: &crate::gta6::script::Project,
    options: crate::gta6::script::Options,
    call: Expr,
) -> String {
    let cx = crate::gta6::script::Context::new(names, project, options);
    let (head, mut out) = (crate::gta6::script::print::tests::head(), String::new());
    let s = crate::gta6::script::ir::Stmt::Eval(call);
    Writer::in_context(&mut out, &cx, &head).simple(&s)
}
