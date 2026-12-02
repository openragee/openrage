use crate::gta5::script::natives::{NativeDb, NativeName, NativeParam};
use crate::gta6::script::ir::{BinOp, Callee, Const, Expr, Kind, Scalar, Stmt, Var};
use crate::gta6::script::print::tests::{assign, head};
use crate::gta6::script::{Context, Level, Names, Options, Pass, Project};

use super::Writer;

/// A natives list of `BOOL ZQ_IS_READY()` at 0xA1, `int ZQ_COUNT()` at 0xB2, `void ZQ_GET_COUNT(int* count)` at 0xC3, `void ZQ_GET_WHERE(Vector3* at)` at 0xD4, `Ped ZQ_GET_PED()` at 0xE5, `Vehicle ZQ_GET_VEHICLE()` at 0xF6, `Vector3 ZQ_GET_POSITION()` at 0x1A, `Hash ZQ_MODEL()` at 0x2B, `void ZQ_USE_MODEL(Hash model)` at 0x3C, `const char* ZQ_NAME()` at 0x4D, `void ZQ_DELETE_PED(Ped* ped)` at 0x5E and `void ZQ_FACE(float heading)` at 0x6F.
fn listed() -> Names {
    let native = |name: &str, params: &[&str], returns: &str| NativeName {
        namespace: Some("ZQ".to_owned()),
        name: name.to_owned(),
        params: (params.iter())
            .map(|ty| NativeParam {
                ty: (*ty).to_owned(),
                name: "p0".to_owned(),
            })
            .collect(),
        returns: Some(returns.to_owned()),
    };
    Names {
        natives: Some(NativeDb::from_names(
            "a test's",
            [
                (0xA1, native("ZQ_IS_READY", &[], "BOOL")),
                (0xB2, native("ZQ_COUNT", &[], "int")),
                (0xC3, native("ZQ_GET_COUNT", &["int*"], "void")),
                (0xD4, native("ZQ_GET_WHERE", &["Vector3*"], "void")),
                (0xE5, native("ZQ_GET_PED", &[], "Ped")),
                (0xF6, native("ZQ_GET_VEHICLE", &[], "Vehicle")),
                (0x1A, native("ZQ_GET_POSITION", &[], "Vector3")),
                (0x2B, native("ZQ_MODEL", &[], "Hash")),
                (0x3C, native("ZQ_USE_MODEL", &["Hash"], "void")),
                (0x4D, native("ZQ_NAME", &[], "const char*")),
                (0x5E, native("ZQ_DELETE_PED", &["Ped*"], "void")),
                (0x6F, native("ZQ_FACE", &["float"], "void")),
            ],
        )),
        ..Names::default()
    }
}

fn call(hash: u64) -> Expr {
    called(hash, Vec::new(), 1)
}

fn called(hash: u64, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: None,
            name: format!("_0x{hash:016X}"),
            hash,
            rva: 0,
        },
        args,
        returns: Some(returns),
    }
}

fn cast(to: Scalar, e: Expr) -> Expr {
    Expr::Cast { to, e: Box::new(e) }
}

fn compared(op: BinOp, l: Expr) -> Expr {
    Expr::Binary {
        op,
        at: Kind::U32,
        l: Box::new(l),
        r: Box::new(Expr::Const(Const::i32(0))),
    }
}

fn written(options: Options, s: &Stmt) -> String {
    let names = listed();
    let cx = Context::new(&names, Project::empty(), options);
    let (head, mut out) = (head(), String::new());
    Writer::in_context(&mut out, &cx, &head).simple(s)
}

#[test]
fn a_result_a_list_states_is_written_without_the_cast_or_the_test_that_say_its_kind() {
    let on = Options::at(Level::Source);
    let off = on.without(Pass::NativeTypes);
    let local = Var::Local(0);
    let ready = assign(local, compared(BinOp::Ne, cast(Scalar::U32, call(0xA1))));
    assert_eq!(written(on, &ready), "local_0 = ZQ.ZQ_IS_READY()");
    assert_ne!(written(off, &ready), written(on, &ready));
    let unready = assign(local, compared(BinOp::Eq, call(0xA1)));
    assert_eq!(written(on, &unready), "local_0 = !ZQ.ZQ_IS_READY()");
    let counted = assign(local, cast(Scalar::I32, call(0xB2)));
    assert_eq!(written(on, &counted), "local_0 = ZQ.ZQ_COUNT()");
    assert_eq!(written(off, &counted), "local_0 = (int)ZQ.ZQ_COUNT()");
    let tested = assign(local, compared(BinOp::Ne, cast(Scalar::U32, call(0xB2))));
    assert_eq!(written(on, &tested), "local_0 = ZQ.ZQ_COUNT() != 0");
    // ⚠ The low byte of a number is not the number: its test keeps the cast.
    let low = assign(local, compared(BinOp::Ne, cast(Scalar::U8, call(0xB2))));
    assert!(
        written(on, &low).contains("(byte)"),
        "{}",
        written(on, &low)
    );
}

#[test]
fn the_address_of_a_variable_a_stated_pointer_reaches_within_is_handed_by_ref() {
    let on = Options::at(Level::Source);
    let address = || Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let count = Stmt::Eval(called(0xC3, vec![address()], 0));
    assert_eq!(written(on, &count), "ZQ.ZQ_GET_COUNT(ref local_0)");
    assert_eq!(
        written(on.without(Pass::NativeTypes), &count),
        "ZQ.ZQ_GET_COUNT(&local_0)"
    );
    // ⚠ Twelve bytes of a vector run past a variable of one cell: the address stays an address.
    let at = Stmt::Eval(called(0xD4, vec![address()], 0));
    assert_eq!(written(on, &at), "ZQ.ZQ_GET_WHERE(&local_0)");
}

#[test]
fn a_local_handle_every_value_of_which_a_native_states_the_type_of_is_declared_by_it() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::print::function_in;
    use crate::gta6::script::tree;
    let mut head = head();
    for n in 0..5 {
        let mut info = VarInfo::new(Width::Cells);
        info.kind = Kind::Handle;
        head.vars.insert(Var::Local(n), info);
    }
    let set = |n: u32, value: Expr| tree::Stmt::Simple(assign(Var::Local(n), value));
    let body = vec![
        set(0, called(0xE5, Vec::new(), 2)),
        // A copy of a handle is a handle of its type, and zero cells are any handle.
        set(1, Expr::Var(Var::Local(0))),
        set(1, Expr::ZeroSlots(2)),
        // A ped and a vehicle are both entities.
        set(2, called(0xE5, Vec::new(), 2)),
        set(2, called(0xF6, Vec::new(), 2)),
        // ⚠ Sixteen bytes from anywhere else name nothing.
        set(3, called(0xE5, Vec::new(), 2)),
        set(
            3,
            Expr::LoadBytes {
                addr: Box::new(Expr::Var(Var::Param(0))),
                offset: 0x10,
                bytes: 16,
            },
        ),
        set(4, called(0xE5, Vec::new(), 2)),
        tree::Stmt::Simple(Stmt::Eval(Expr::AddrOf {
            var: Var::Local(4),
            cell: 0,
        })),
    ];
    let f = tree::Function { head, body };
    let names = listed();
    let written = |options: Options| {
        let cx = Context::new(&names, Project::empty(), options);
        let mut out = String::new();
        function_in(&mut out, &f, &cx);
        out
    };
    let text = written(Options::at(Level::Source));
    for line in [
        "Ped local_0 = ZQ.ZQ_GET_PED();",
        "Ped local_1 = local_0;",
        "Entity local_2 = ZQ.ZQ_GET_PED();",
        "Handle local_3 = ZQ.ZQ_GET_PED();",
        // An address taken is a way in no list states.
        "Handle local_4;",
        "local_4 = ZQ.ZQ_GET_PED();",
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let off = written(Options::at(Level::Source).without(Pass::NativeTypes));
    assert!(off.contains("Handle local_0 = ZQ.ZQ_GET_PED();"), "{off}");
}

#[test]
fn the_float_a_vector_holds_is_written_by_its_member_and_read_back_so() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::print::function_in;
    use crate::gta6::script::{reparse, tree};
    let mut head = head();
    let mut info = VarInfo::new(Width::Cells);
    info.kind = Kind::Vector;
    head.vars.insert(Var::Local(0), info);
    let z = || Expr::ExtractBytes {
        value: Box::new(Expr::Var(Var::Local(0))),
        offset: 8,
        bytes: 4,
    };
    let body = vec![
        tree::Stmt::Simple(assign(
            Var::Local(1),
            cast(Scalar::F32, cast(Scalar::U32, z())),
        )),
        // ⚠ The same bytes read as bits are a field.
        tree::Stmt::Simple(assign(Var::Local(2), z())),
        // A native's result the list states a vector of is one too.
        tree::Stmt::Simple(assign(
            Var::Local(3),
            cast(
                Scalar::F32,
                Expr::ExtractBytes {
                    value: Box::new(called(0x1A, Vec::new(), 2)),
                    offset: 4,
                    bytes: 4,
                },
            ),
        )),
    ];
    let f = tree::Function { head, body };
    let written = |names: &Names, options: Options| {
        let cx = Context::new(names, Project::empty(), options);
        let mut out = String::new();
        function_in(&mut out, &f, &cx);
        out
    };
    let on = Options::at(Level::Source);
    let listed = written(&listed(), on);
    assert!(listed.contains(" = ZQ.ZQ_GET_POSITION().Y;"), "{listed}");
    // The read-back reads text written with no names list.
    let text = written(&Names::default(), on);
    assert!(text.contains(" = local_0.Z;"), "{text}");
    assert!(text.contains(" = (uint)local_0.f_8;"), "{text}");
    reparse::agrees_source(&f, &text, on, false).expect("the text reads back");
    let off = on.without(Pass::NativeTypes);
    let old = written(&Names::default(), off);
    assert!(!old.contains(".Z"), "{old}");
    reparse::agrees_source(&f, &old, off, false).expect("the text reads back");
}

#[test]
fn a_zero_a_hash_parameter_is_handed_is_written_as_zero() {
    let on = Options::at(Level::Source);
    let hash = |bits: u64| {
        Expr::Const(Const {
            bits,
            kind: Kind::Hash,
        })
    };
    let used = |bits: u64| Stmt::Eval(called(0x3C, vec![hash(bits)], 0));
    assert_eq!(written(on, &used(0)), "ZQ.ZQ_USE_MODEL(0)");
    assert_eq!(written(on, &used(0xA1)), "ZQ.ZQ_USE_MODEL(0x000000A1)");
    let off = on.without(Pass::NativeTypes);
    assert_eq!(written(off, &used(0)), "ZQ.ZQ_USE_MODEL(0x00000000)");
}

fn wide_compared(op: BinOp, l: Expr) -> Expr {
    Expr::Binary {
        op,
        at: Kind::U64,
        l: Box::new(l),
        r: Box::new(Expr::Const(Const::i32(0))),
    }
}

#[test]
fn a_test_of_the_whole_cell_a_list_states_a_number_of_32_bits_of_keeps_its_width() {
    let on = Options::at(Level::Source);
    let off = on.without(Pass::NativeTypes);
    let local = Var::Local(0);
    // ⚠ The list does not say how the native fills the cell's upper bits, which a test of 64 bits reads.
    for hash in [0xB2, 0x2B] {
        let whole = assign(local, wide_compared(BinOp::Ne, call(hash)));
        assert_eq!(written(on, &whole), written(off, &whole));
        assert!(
            written(on, &whole).ends_with("0L"),
            "{}",
            written(on, &whole)
        );
        let low = assign(
            local,
            wide_compared(BinOp::Ne, cast(Scalar::U32, call(hash))),
        );
        assert!(
            written(on, &low).ends_with("() != 0"),
            "{}",
            written(on, &low)
        );
    }
    // A truth the list states is zero or not at any width.
    let truth = assign(local, wide_compared(BinOp::Ne, call(0xA1)));
    assert_eq!(written(on, &truth), "local_0 = ZQ.ZQ_IS_READY()");
}

#[test]
fn a_string_or_a_pointer_a_list_states_is_no_reference_a_test_of_32_bits_says_null_of() {
    let on = Options::at(Level::Source);
    let named = assign(Var::Local(0), compared(BinOp::Eq, call(0x4D)));
    assert!(
        !written(on, &named).contains("null"),
        "{}",
        written(on, &named)
    );
    assert_eq!(
        written(on, &named),
        written(on.without(Pass::NativeTypes), &named)
    );
}

#[test]
fn a_stated_number_stored_in_a_whole_cell_is_stored_as_the_cell_the_native_wrote() {
    use crate::gta6::script::ir::StoreKind;
    let on = Options::at(Level::Source);
    let stored = Stmt::Store {
        kind: StoreKind::U64,
        addr: Expr::Var(Var::Param(0)),
        offset: 0x10,
        value: call(0xB2),
    };
    assert!(
        !written(on, &stored).contains("(long)"),
        "{}",
        written(on, &stored)
    );
}

#[test]
fn a_vector_member_is_said_in_the_header_wherever_native_types_writes_it() {
    use crate::gta6::script::print::{worded, words};
    let on = Options::at(Level::Source);
    for said in [words(&on), worded(&on, true)] {
        assert!(said.contains("v.X"), "{said}");
    }
    assert!(!words(&on.without(Pass::NativeTypes)).contains("v.X"));
    assert!(!words(&on).contains("natives list states"));
}

/// A function of each form a natives list makes the printer write, printed with the list and read back with it.
#[test]
fn every_form_a_list_writes_is_read_back_with_the_list() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::print::function_in;
    use crate::gta6::script::{reparse, tree};
    let mut head = head();
    let mut ped = VarInfo::new(Width::Cells);
    ped.kind = Kind::Handle;
    head.vars.insert(Var::Local(0), ped);
    let mut vector = VarInfo::new(Width::Cells);
    vector.kind = Kind::Vector;
    head.vars.insert(Var::Local(6), vector);
    let set = |n: u32, value: Expr| tree::Stmt::Simple(assign(Var::Local(n), value));
    let address = |n: u32| Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    };
    let member = |value: Expr, offset: u32| Expr::ExtractBytes {
        value: Box::new(value),
        offset,
        bytes: 4,
    };
    let body = vec![
        set(0, called(0xE5, Vec::new(), 2)),
        set(1, compared(BinOp::Ne, cast(Scalar::U32, call(0xA1)))),
        set(2, compared(BinOp::Eq, call(0xA1))),
        set(3, cast(Scalar::I32, call(0xB2))),
        set(4, cast(Scalar::F32, member(called(0x1A, Vec::new(), 2), 4))),
        tree::Stmt::Simple(Stmt::Eval(called(0xC3, vec![address(5)], 0))),
        tree::Stmt::Simple(Stmt::Eval(called(0x5E, vec![address(0)], 0))),
        set(6, called(0x1A, Vec::new(), 2)),
        set(7, cast(Scalar::F32, member(Expr::Var(Var::Local(6)), 8))),
        // A stated `float` reads the low 32 bits of the cell, however a cast widened them.
        tree::Stmt::Simple(Stmt::Eval(called(
            0x6F,
            vec![cast(Scalar::I32, member(Expr::Var(Var::Local(6)), 4))],
            0,
        ))),
    ];
    let f = tree::Function { head, body };
    let names = listed();
    let on = Options::at(Level::Source);
    let cx = Context::new(&names, Project::empty(), on);
    let mut text = String::new();
    function_in(&mut text, &f, &cx);
    for form in [
        // An address taken declares the variable first.
        "Ped local_0;",
        "local_0 = ZQ.ZQ_GET_PED();",
        " = ZQ.ZQ_IS_READY();",
        " = !ZQ.ZQ_IS_READY();",
        " = ZQ.ZQ_COUNT();",
        " = ZQ.ZQ_GET_POSITION().Y;",
        "ZQ.ZQ_GET_COUNT(ref local_5);",
        "ZQ.ZQ_DELETE_PED(ref local_0);",
        " = local_6.Z;",
        "ZQ.ZQ_FACE(local_6.Y);",
    ] {
        assert!(text.contains(form), "{form} in {text}");
    }
    reparse::agrees_source_named(&f, &text, on, Project::empty(), &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
}

#[test]
fn a_handle_a_stated_pointer_is_handed_the_address_of_is_declared_by_the_pointee() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::print::function_in;
    use crate::gta6::script::tree;
    let mut head = head();
    for n in 0..2 {
        let mut info = VarInfo::new(Width::Cells);
        info.kind = Kind::Handle;
        head.vars.insert(Var::Local(n), info);
    }
    let address = |n: u32| Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    };
    let body = vec![
        // The only way in is the stated `Ped*`, a pointer of sixteen bytes the handle holds.
        tree::Stmt::Simple(Stmt::Eval(called(0x5E, vec![address(0)], 0))),
        // ⚠ An address handed to a pointer of no handle is a way in no list states.
        tree::Stmt::Simple(Stmt::Eval(called(0xC3, vec![address(1)], 0))),
    ];
    let f = tree::Function { head, body };
    let names = listed();
    let cx = Context::new(&names, Project::empty(), Options::at(Level::Source));
    let mut text = String::new();
    function_in(&mut text, &f, &cx);
    assert!(text.contains("Ped local_0 = default;"), "{text}");
    assert!(text.contains("ZQ.ZQ_DELETE_PED(ref local_0);"), "{text}");
    assert!(text.contains("Handle local_1 = default;"), "{text}");
}

#[test]
fn a_float_variable_given_the_bits_of_a_vector_member_is_given_the_member() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::print::function_in;
    use crate::gta6::script::{reparse, tree};
    let mut head = head();
    let mut float = VarInfo::new(Width::Cell);
    float.kind = Kind::F32;
    head.vars.insert(Var::Local(1), float);
    let member = Expr::ExtractBytes {
        value: Box::new(called(0x1A, Vec::new(), 2)),
        offset: 0,
        bytes: 4,
    };
    let f = tree::Function {
        head,
        body: vec![tree::Stmt::Simple(assign(Var::Local(1), member))],
    };
    let names = listed();
    let on = Options::at(Level::Source);
    let cx = Context::new(&names, Project::empty(), on);
    let mut text = String::new();
    function_in(&mut text, &f, &cx);
    assert!(
        text.contains("float local_1 = ZQ.ZQ_GET_POSITION().X;"),
        "{text}"
    );
    reparse::agrees_source_named(&f, &text, on, Project::empty(), &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
}

#[test]
fn the_address_of_a_field_a_stated_pointer_reaches_within_is_handed_by_ref() {
    use crate::gta6::script::ir::{TypeKey, VarInfo, Width};
    use crate::gta6::script::project::FieldFacts;
    let ty = "type_00000000000000AA";
    let mut head = head();
    let mut info = VarInfo::new(Width::Cell);
    info.kind = Kind::Object(ty.to_owned());
    head.vars.insert(Var::Param(0), info);
    let mut project = Project::default();
    let key = TypeKey::of_name(ty).expect("a type's name");
    let field = |offset: u32, bytes: u32| FieldFacts {
        offset,
        bytes,
        kind: Kind::Unknown,
    };
    project
        .fields
        .insert(key, vec![field(0x10, 4), field(0x18, 2)]);
    let names = listed();
    let at = |offset: u64| {
        let field = Expr::ByteOffset {
            addr: Box::new(Expr::Var(Var::Param(0))),
            offset: Box::new(Expr::Const(Const {
                bits: offset,
                kind: Kind::U64,
            })),
        };
        Stmt::Eval(called(0xC3, vec![field], 0))
    };
    let written = |s: &Stmt| {
        let cx = Context::new(&names, &project, Options::at(Level::Source));
        let mut out = String::new();
        Writer::in_context(&mut out, &cx, &head).simple(s)
    };
    assert_eq!(written(&at(0x10)), "ZQ.ZQ_GET_COUNT(ref p0.f_10)");
    // ⚠ An int written into a field of two bytes runs past it: the address stays an address.
    assert_eq!(written(&at(0x18)), "ZQ.ZQ_GET_COUNT(addr(ref p0.f_18))");
}
