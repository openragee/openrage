use crate::gta6::script::ir::{BinOp, Expr, ExprSugar, Kind, Scalar, Stmt, TypeKey, Var};
use crate::gta6::script::print::tests::{
    address, assign, constant_of, function_of, head, kinds, load, local, native, param, simple,
    written_in,
};
use crate::gta6::script::project::{FieldFacts, TypeFacts};
use crate::gta6::script::reparse;
use crate::gta6::script::{tree, Context, Names, Options, Pass, Project};

/// Hand-made values of an enum of hashes: the first has its top bit set, the third leads with a zero digit.
const FIRST: i64 = 0xC3D2_E1F0;
const SECOND: i64 = 0x2B3C_4D5E;
const THIRD: i64 = 0x0ABC_DEF1;

/// `FIRST` as a switch of 32 bits labels it: the `int` its bits are.
const FIRST_LABEL: i64 = FIRST as u32 as i32 as i64;

/// An enum of four bytes with these values.
fn with_enum(key: TypeKey, values: &[i64]) -> Project {
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 4,
        flags: 0x08,
        constants: values.to_vec(),
        ..TypeFacts::default()
    };
    project.types.insert(key, facts);
    project
}

/// [`with_enum`], and the field at 0x10 of `owner` declared of it.
fn with_field(owner: TypeKey, key: TypeKey, values: &[i64]) -> Project {
    let mut project = with_enum(key, values);
    let field = FieldFacts {
        offset: 0x10,
        bytes: 4,
        kind: Kind::Value {
            ty: key.to_string(),
            cells: 1,
        },
    };
    project.fields.insert(owner, vec![field]);
    project
}

/// The names a list gives the text `zq_intro` of `FIRST`.
fn texted() -> Names {
    let mut names = Names::default();
    names.texts.insert(FIRST as u32, "zq_intro".to_owned());
    names
}

fn switch_on(value: Expr, labels: &[i64]) -> tree::Function {
    let case = |label: i64| tree::Case {
        labels: vec![Some(label)],
        body: vec![simple(Stmt::Eval(native("USE", vec![]))), tree::Stmt::Break],
    };
    let mut cases: Vec<tree::Case> = labels.iter().map(|label| case(*label)).collect();
    cases.push(tree::Case {
        labels: vec![None],
        body: vec![tree::Stmt::Return(None)],
    });
    function_of(head(), vec![tree::Stmt::Switch { value, cases }])
}

/// `(int)p0.f_10`, the four bytes at 0x10 of a `p0` of `owner`.
fn field_read(owner: TypeKey) -> Expr {
    Expr::cast(
        Scalar::I32,
        Expr::sugar(
            ExprSugar::Field { owner },
            load(Scalar::I32, param(0), 0x10),
        ),
    )
}

fn has(text: &str, line: &str) -> bool {
    text.lines().any(|l| l == line)
}

/// Checks the text reads back as `f` with the project and the names it was written with.
fn reads_back(f: &tree::Function, text: &str, options: Options, project: &Project, names: &Names) {
    let back = reparse::agrees_source_named(f, text, options, project, names);
    assert!(back.is_ok(), "{back:?} of:\n{text}");
}

/// Checks the text, once `from` is `to` in it, does not read back as `f`.
fn edited_differs(f: &tree::Function, text: &str, (from, to): (&str, &str), cx: &Context<'_>) {
    assert!(text.contains(from), "{text}");
    let edited = text.replace(from, to);
    let back = reparse::agrees_source_named(f, &edited, cx.options, cx.project, cx.names);
    assert!(back.is_err(), "read back as agreeing:\n{edited}");
}

#[test]
fn a_switch_on_a_field_of_an_enum_writes_each_label_as_its_member_or_the_cast_of_its_number() {
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let project = with_field(owner, mode, &[1, 2, 3]);
    let mut names = Names::default();
    names.types.insert(mode.0, "ZqMode".to_owned());
    names.enum_members.insert((mode, 1), "zqFirst".to_owned());
    names.enum_members.insert((mode, 2), "zqSecond".to_owned());
    let f = switch_on(field_read(owner), &[1, 3]);
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(has(&text, "    switch (p0.f_10)"), "{text}");
    assert!(has(&text, "        case ZqMode.zqFirst:"), "{text}");
    assert!(has(&text, "        case (ZqMode)3:"), "{text}");
    reads_back(&f, &text, cx.options, &project, &names);
    // ⚠ The member is read as the value the declaration gives it: another member, a cast to a
    // type no enum is, or a number the enum does not hold, is another label.
    let swapped = ("case ZqMode.zqFirst:", "case ZqMode.zqSecond:");
    edited_differs(&f, &text, swapped, &cx);
    edited_differs(&f, &text, ("case (ZqMode)3:", "case (ZqOther)3:"), &cx);
    edited_differs(&f, &text, ("case (ZqMode)3:", "case (ZqMode)4:"), &cx);
    // With `enums` off a label no list names leaves them all the numbers they are.
    let off = Options::default().without(Pass::Enums);
    let text = written_in(&f, &Context::new(&names, &project, off));
    assert!(has(&text, "        case 3:"), "{text}");
    assert!(!text.contains("ZqMode"), "{text}");
    // With no names the casts read back as the numbers they hold.
    let none = Names::default();
    let text = written_in(&f, &Context::new(&none, &project, Options::default()));
    assert!(
        has(&text, "        case (type_00000000000000E1)3:"),
        "{text}"
    );
    reads_back(&f, &text, Options::default(), &project, &none);
}

#[test]
fn with_enums_off_a_switch_on_a_field_of_an_enum_every_value_of_which_is_named_is_the_earlier_text()
{
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let project = with_field(owner, mode, &[1, 2]);
    let mut names = Names::default();
    names.types.insert(mode.0, "ZqMode".to_owned());
    names.enum_members.insert((mode, 1), "zqFirst".to_owned());
    names.enum_members.insert((mode, 2), "zqSecond".to_owned());
    // The field read through the address of a variable.
    let read = Expr::cast(
        Scalar::I32,
        Expr::sugar(
            ExprSugar::Field { owner },
            load(Scalar::I32, address(Var::Local(1), 0), 0x10),
        ),
    );
    let f = switch_on(read, &[1, 2]);
    let off = Options::default().without(Pass::Enums);
    let text = written_in(&f, &Context::new(&names, &project, off));
    assert!(has(&text, "    switch ((&local_1).f_10)"), "{text}");
    assert!(has(&text, "        case ZqMode.zqFirst:"), "{text}");
}

#[test]
fn a_narrow_field_of_an_enum_keeps_its_labels_where_one_lies_past_what_its_read_holds() {
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let mut project = Project::default();
    let facts = TypeFacts {
        byte_size: 1,
        flags: 0x08,
        constants: vec![1, 2, 0xFF],
        ..TypeFacts::default()
    };
    project.types.insert(mode, facts);
    let field = FieldFacts {
        offset: 0x10,
        bytes: 1,
        kind: Kind::Value {
            ty: mode.to_string(),
            cells: 1,
        },
    };
    project.fields.insert(owner, vec![field]);
    let names = Names::default();
    let read = Expr::cast(
        Scalar::I32,
        Expr::sugar(ExprSugar::Field { owner }, load(Scalar::U8, param(0), 0x10)),
    );
    // ⚠ The byte is read with zeros: -1 never matches it, and as the enum's 0xFF it would.
    let f = switch_on(read.clone(), &[1, -1]);
    let text = written_in(&f, &Context::new(&names, &project, Options::default()));
    assert!(!text.contains("(type_00000000000000E1)"), "{text}");
    let f = switch_on(read, &[1, 255]);
    let text = written_in(&f, &Context::new(&names, &project, Options::default()));
    assert!(
        has(&text, "        case (type_00000000000000E1)255:"),
        "{text}"
    );
    reads_back(&f, &text, Options::default(), &project, &names);
}

#[test]
fn a_switch_whose_labels_are_values_of_one_enum_reads_its_value_as_of_it_where_a_label_is_a_member()
{
    let state = TypeKey(0xE2);
    let project = with_enum(state, &[FIRST, SECOND, 7]);
    let names = texted();
    let narrow = Expr::cast(Scalar::I32, param(0));
    let f = switch_on(narrow.clone(), &[FIRST_LABEL, SECOND]);
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        has(&text, "    switch ((type_00000000000000E2)(uint)p0)"),
        "{text}"
    );
    assert!(
        has(&text, "        case type_00000000000000E2.zq_intro:"),
        "{text}"
    );
    // A label no list has a text for stays its digits, cast, beside one that has.
    assert!(
        has(&text, "        case (type_00000000000000E2)0x2B3C4D5E:"),
        "{text}"
    );
    reads_back(&f, &text, cx.options, &project, &names);
    // ⚠ The cast is held: the same text without it is another switch.
    let uncast = (
        "switch ((type_00000000000000E2)(uint)p0)",
        "switch ((uint)p0)",
    );
    edited_differs(&f, &text, uncast, &cx);
    // ⚠ A cast to an enum no list names, before labels none of which is a member, says nothing
    // the numbers do not: no reading.
    let none = Names::default();
    let text = written_in(&f, &Context::new(&none, &project, Options::default()));
    assert!(has(&text, "        case 0xC3D2E1F0:"), "{text}");
    assert!(!text.contains("type_"), "{text}");
    // An enum a list names is a reading by its name alone.
    let mut named = none.clone();
    named.types.insert(state.0, "ZqState".to_owned());
    let text = written_in(&f, &Context::new(&named, &project, Options::default()));
    assert!(has(&text, "    switch ((ZqState)(uint)p0)"), "{text}");
    assert!(has(&text, "        case (ZqState)0xC3D2E1F0:"), "{text}");
    reads_back(&f, &text, Options::default(), &project, &named);
    let numbers = |text: &str| has(text, "        case 0x2B3C4D5E:") && !text.contains("type_");
    // A reading: off with `hash-values`, as under the exact profile, and off with `enums`.
    for off in [Pass::HashValues, Pass::Enums] {
        let options = Options::default().without(off);
        let text = written_in(&f, &Context::new(&names, &project, options));
        assert!(numbers(&text), "{text}");
    }
    // ⚠ Two enums of other programs that hold every label are no reading of either.
    let mut twice = project.clone();
    let other = twice.types[&state].clone();
    twice.types.insert(TypeKey(0xE3), other);
    let text = written_in(&f, &Context::new(&names, &twice, Options::default()));
    assert!(numbers(&text), "{text}");
    // Of two, the one the program defines is the reading.
    if let Some(facts) = twice.types.get_mut(&TypeKey(0xE3)) {
        facts.home = f.head.program;
    }
    let text = written_in(&f, &Context::new(&names, &twice, Options::default()));
    assert!(
        has(&text, "    switch ((type_00000000000000E3)(uint)p0)"),
        "{text}"
    );
    // A label the enum does not hold, small labels alone, or one label alone, read nothing.
    for labels in [&[FIRST, 5][..], &[7, 0][..], &[FIRST][..]] {
        let f = switch_on(narrow.clone(), labels);
        let text = written_in(&f, &Context::new(&names, &project, Options::default()));
        assert!(!text.contains("type_"), "{text}");
    }
    // A hash is its eight digits.
    let padded = with_enum(state, &[FIRST, THIRD]);
    let g = switch_on(narrow, &[FIRST_LABEL, THIRD]);
    let text = written_in(&g, &Context::new(&names, &padded, Options::default()));
    let line = "        case (type_00000000000000E2)0x0ABCDEF1:";
    assert!(has(&text, line), "{text}");
}

#[test]
fn a_switch_read_from_its_labels_casts_only_an_integer_whose_bits_the_cast_keeps() {
    let (state, owner) = (TypeKey(0xE2), TypeKey(0xAB));
    let project = with_enum(state, &[FIRST, SECOND, 7]);
    let names = texted();
    let options = Options::default();
    let labels = [FIRST_LABEL, SECOND];
    let reads = |value: Expr| {
        let f = switch_on(value, &labels);
        let text = written_in(&f, &Context::new(&names, &project, options));
        (text.contains("switch ((type_00000000000000E2)"), f, text)
    };
    // ⚠ A C# cast of a float to an enum converts the number: the code reads its bits.
    let float = load(Scalar::F32, param(0), 0x10);
    let sum = Expr::Binary {
        op: BinOp::Add,
        at: Kind::F32,
        l: Box::new(float.clone()),
        r: Box::new(constant_of(1.0f32.to_bits().into(), Kind::F32)),
    };
    let none = Names::default();
    for value in [float.clone(), sum] {
        let (read, f, _) = reads(Expr::cast(Scalar::I32, value));
        let text = written_in(&f, &Context::new(&none, &project, options));
        assert!(!read && !text.contains("type_"), "{text}");
        reads_back(&f, &text, options, &project, &none);
        // ⚠ The read-back holds the cast to the enum against the tree, apart from the labels.
        let forged = text.replace("switch (as_u32(", "switch ((type_00000000000000E2)(");
        let back = reparse::agrees_source_named(&f, &forged, options, &project, &none);
        assert!(back.is_err(), "read back as agreeing:\n{forged}");
    }
    // ⚠ Nor an address, nor a value a type states a hash, a truth or a float.
    let (read, _, text) = reads(Expr::cast(Scalar::I32, address(Var::Local(1), 0)));
    assert!(!read, "{text}");
    for kind in [Kind::Hash, Kind::Bool, Kind::F32] {
        let mut f = switch_on(param(0), &labels);
        f.head = kinds(&[(Var::Param(0), kind)]);
        let text = written_in(&f, &Context::new(&names, &project, options));
        assert!(!text.contains("type_"), "{text}");
    }
    // ⚠ Nor a field the layouts give such a kind.
    let mut typed = project.clone();
    let field = FieldFacts {
        offset: 0x10,
        bytes: 4,
        kind: Kind::Hash,
    };
    typed.fields.insert(owner, vec![field]);
    let f = switch_on(field_read(owner), &labels);
    let text = written_in(&f, &Context::new(&names, &typed, options));
    assert!(!text.contains("type_"), "{text}");
    // A field of four bytes no layout gives a kind is cast through the enum's underlying integer.
    let (read, f, text) = reads(field_read(owner));
    assert!(read, "{text}");
    assert!(
        has(&text, "    switch ((type_00000000000000E2)(uint)p0.f_10)"),
        "{text}"
    );
    reads_back(&f, &text, options, &project, &names);
    // So is one whose readings stand inside the field.
    let inside = Expr::cast(Scalar::I32, load(Scalar::U32, param(0), 0x10));
    let read = Expr::sugar(ExprSugar::Field { owner }, inside);
    let (_, f, text) = reads(Expr::cast(Scalar::I32, read));
    let line = "    switch ((type_00000000000000E2)(uint)p0.f_10)";
    assert!(has(&text, line), "{text}");
    reads_back(&f, &text, options, &project, &names);
    // So are four bytes no field names, read through a reference.
    let (read, f, text) = reads(Expr::cast(Scalar::I32, load(Scalar::I32, param(0), 0x10)));
    assert!(read, "{text}");
    assert!(
        has(&text, "    switch ((type_00000000000000E2)(uint)p0.f_10)"),
        "{text}"
    );
    assert!(!text.contains("(type_00000000000000E2)(int)"), "{text}");
    reads_back(&f, &text, options, &project, &names);
    // A native's result no list states the kind of is a number of no stated kind, as the local
    // it is assigned to is.
    let (read, f, text) = reads(Expr::cast(Scalar::I32, native("HASH", vec![])));
    assert!(read, "{text}");
    reads_back(&f, &text, options, &project, &names);
    let mut f = switch_on(Expr::cast(Scalar::I32, local(0)), &labels);
    f.body
        .insert(0, simple(assign(Var::Local(0), native("HASH", vec![]))));
    let text = written_in(&f, &Context::new(&names, &project, options));
    assert!(text.contains("switch ((type_00000000000000E2)"), "{text}");
    reads_back(&f, &text, options, &project, &names);
}

#[test]
fn a_value_of_an_enum_no_list_names_is_the_text_a_list_hashes_to_it_where_hash_values_is_on() {
    let state = TypeKey(0xE2);
    let project = with_enum(state, &[FIRST, SECOND, 7]);
    let mut names = texted();
    names.texts.insert(SECOND as u32, "class".to_owned());
    let f = switch_on(Expr::cast(Scalar::I32, param(0)), &[FIRST_LABEL, SECOND]);
    let options = Options::default();
    let text = written_in(&f, &Context::new(&names, &project, options));
    assert!(
        has(&text, "        case type_00000000000000E2.zq_intro:"),
        "{text}"
    );
    // ⚠ A text C# reads as a keyword names no member.
    assert!(
        has(&text, "        case (type_00000000000000E2)0x2B3C4D5E:"),
        "{text}"
    );
    reads_back(&f, &text, options, &project, &names);
    // Under the exact profile the member is no reading.
    let exact = options.without(Pass::HashValues);
    let members = crate::gta6::script::project::types::declared_members_with;
    assert_eq!(members(&project, &names, false, state), vec![]);
    let named = members(&project, &names, true, state);
    assert_eq!(named, vec![(FIRST, FIRST as u64, "zq_intro")]);
    let text = written_in(&f, &Context::new(&names, &project, exact));
    assert!(!text.contains("zq_intro"), "{text}");
}

#[test]
fn a_store_of_a_constant_to_a_field_of_an_enum_casts_a_number_no_list_names() {
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let project = with_field(owner, mode, &[1, 2, 5]);
    let names = Names::default();
    let set = Stmt::Store {
        kind: crate::gta6::script::ir::StoreKind::I32,
        addr: param(0),
        offset: 0x10,
        value: constant_of(5, Kind::I32),
    };
    let group = tree::Sugar::Group {
        kind: crate::gta6::script::tree::Group::Field { owner },
        parts: vec![set],
    };
    let f = function_of(head(), vec![tree::Stmt::Sugar(Box::new(group))]);
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    assert!(
        text.contains("    p0.f_10 = (type_00000000000000E1)5;\n"),
        "{text}"
    );
    reads_back(&f, &text, Options::default(), &project, &names);
    let stored = ("= (type_00000000000000E1)5;", "= (type_00000000000000E1)2;");
    edited_differs(&f, &text, stored, &cx);
    let off = Options::default().without(Pass::Enums);
    let text = written_in(&f, &Context::new(&names, &project, off));
    assert!(text.contains("    p0.f_10 = 5;\n"), "{text}");
}

#[test]
fn the_largest_int_and_uint_are_written_by_their_names_except_as_a_mask() {
    let call = |c: Expr| simple(Stmt::Eval(native("USE", vec![c])));
    let mask = Expr::Binary {
        op: BinOp::And,
        at: Kind::U32,
        l: Box::new(Expr::cast(Scalar::U32, param(0))),
        r: Box::new(constant_of(0xFFFF_FFFF, Kind::U32)),
    };
    let body = vec![
        call(constant_of(0x7FFF_FFFF, Kind::I32)),
        call(constant_of(0xFFFF_FFFF, Kind::U32)),
        call(constant_of(0x7FFF_FFFF, Kind::Unknown)),
        call(mask),
    ];
    let f = function_of(head(), body);
    let names = Names::default();
    let project = Project::default();
    let text = written_in(&f, &Context::new(&names, &project, Options::default()));
    assert!(text.contains("USE(int.MaxValue);"), "{text}");
    assert!(text.contains("USE(uint.MaxValue);"), "{text}");
    // A number of no proved kind is not one.
    assert!(text.contains("USE(0x7FFFFFFF);"), "{text}");
    // ⚠ A bitwise operation on every bit set masks: no largest value.
    assert!(text.contains(" & 0xFFFFFFFF);"), "{text}");
    assert_eq!(text.matches("MaxValue").count(), 2, "{text}");
    reads_back(&f, &text, Options::default(), &project, &names);
    let off = Options::default().without(Pass::Enums);
    let text = written_in(&f, &Context::new(&names, &project, off));
    assert!(!text.contains("MaxValue"), "{text}");
}

#[test]
fn a_test_of_a_field_of_an_enum_against_a_number_writes_the_number_as_a_value_of_the_enum() {
    let (owner, mode) = (TypeKey(0xAB), TypeKey(0xE1));
    let project = with_field(owner, mode, &[0, 1, 2, 3]);
    let mut names = Names::default();
    names.enum_members.insert((mode, 1), "zqFirst".to_owned());
    names.enum_members.insert((mode, 2), "zqSecond".to_owned());
    let read = field_read(owner);
    let test = |op: BinOp, value: i32| Expr::Binary {
        op,
        at: Kind::I32,
        l: Box::new(read.clone()),
        r: Box::new(constant_of(value as u32 as u64, Kind::I32)),
    };
    let use_of = |e: Expr| simple(Stmt::Eval(native("USE", vec![e])));
    let f = function_of(
        head(),
        vec![
            use_of(test(BinOp::Eq, 1)),
            use_of(test(BinOp::Ne, 3)),
            use_of(test(BinOp::Eq, 0)),
        ],
    );
    let options = Options::default();
    let cx = Context::new(&names, &project, options);
    let text = written_in(&f, &cx);
    assert!(
        text.contains("USE(p0.f_10 == type_00000000000000E1.zqFirst);"),
        "{text}"
    );
    assert!(
        text.contains("USE(p0.f_10 != (type_00000000000000E1)3);"),
        "{text}"
    );
    // A zero is a value of any enum to C#, written as it is.
    assert!(text.contains("USE(p0.f_10 == 0);"), "{text}");
    reads_back(&f, &text, options, &project, &names);
    let swapped = (
        "== type_00000000000000E1.zqFirst",
        "== type_00000000000000E1.zqSecond",
    );
    edited_differs(&f, &text, swapped, &cx);
    let none = Names::default();
    let text = written_in(&f, &Context::new(&none, &project, options));
    reads_back(&f, &text, options, &project, &none);
    let off = options.without(Pass::Enums);
    let text = written_in(&f, &Context::new(&names, &project, off));
    assert!(!text.contains("type_"), "{text}");
}

#[test]
fn a_case_that_runs_into_the_next_goes_on_to_its_label_as_a_value_of_the_enum_and_reads_back() {
    let state = TypeKey(0xE2);
    let project = with_enum(state, &[FIRST, SECOND]);
    let names = texted();
    let first = tree::Case {
        labels: vec![Some(SECOND)],
        body: vec![simple(Stmt::Eval(native("USE", vec![])))],
    };
    let second = tree::Case {
        labels: vec![Some(FIRST_LABEL)],
        body: vec![simple(Stmt::Eval(native("USE", vec![]))), tree::Stmt::Break],
    };
    let value = Expr::cast(Scalar::I32, param(0));
    let switch = tree::Stmt::Switch {
        value,
        cases: vec![first, second],
    };
    let f = function_of(head(), vec![switch]);
    let cx = Context::new(&names, &project, Options::default());
    let text = written_in(&f, &cx);
    let line = "            goto case type_00000000000000E2.zq_intro;";
    assert!(has(&text, line), "{text}");
    reads_back(&f, &text, Options::default(), &project, &names);
}

#[test]
fn enum_switch_subject_casts_cell_via_underlying_int_and_keeps_primitive_int_single_cast() {
    let signed_enum = TypeKey(0xE4);
    let project = with_enum(signed_enum, &[SECOND, THIRD]);
    let mut names = Names::default();
    names.types.insert(signed_enum.0, "ZqSigned".to_owned());
    let options = Options::default();
    let cx = Context::new(&names, &project, options);

    // Untyped `Cell` scrutinee uses two-step `(ZqSigned)(int)p0`.
    let f_cell = switch_on(Expr::cast(Scalar::I32, param(0)), &[SECOND, THIRD]);
    let text_cell = written_in(&f_cell, &cx);
    assert!(
        has(&text_cell, "    switch ((ZqSigned)(int)p0)"),
        "{text_cell}"
    );
    reads_back(&f_cell, &text_cell, options, &project, &names);

    // Typed `int` scrutinee keeps single-step `(ZqSigned)p0`.
    let mut f_int = switch_on(Expr::cast(Scalar::I32, param(0)), &[SECOND, THIRD]);
    f_int.head = kinds(&[(Var::Param(0), Kind::I32)]);
    let text_int = written_in(&f_int, &cx);
    assert!(has(&text_int, "    switch ((ZqSigned)p0)"), "{text_int}");
    assert!(!text_int.contains("(ZqSigned)(int)"), "{text_int}");
    reads_back(&f_int, &text_int, options, &project, &names);
}
