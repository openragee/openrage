use super::*;
use crate::gta5::script::natives::NativeDb;
use crate::gta6::script::ir::{BinOp, Returns, Scalar};
use crate::gta6::script::tree::Function;
use crate::gta6::script::{Options, Project};

fn head(params: u32, locals: u32) -> Head {
    Head {
        value_types: Default::default(),
        program: 0x1122_3344,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params,
        locals,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

/// A call of a native the listing names `DEMO.<name>`.
fn native(name: &str, hash: u64, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: name.to_owned(),
            hash,
            rva: 0,
        },
        args,
        returns: Some(1),
    }
}

/// A native as a user's list has it, with `(type, name)` parameters.
fn listed(name: &str, params: &[(&str, &str)]) -> NativeName {
    NativeName {
        namespace: Some("DEMO".to_owned()),
        name: name.to_owned(),
        params: params
            .iter()
            .map(|(ty, name)| NativeParam {
                ty: (*ty).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
        returns: None,
    }
}

fn list(natives: Vec<(u64, NativeName)>) -> Names {
    Names {
        natives: Some(NativeDb::from_names("a test's", natives)),
        ..Names::default()
    }
}

fn var(v: Var) -> Expr {
    Expr::Var(v)
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn assign(target: Var, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign { target, value })
}

fn eval(e: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Eval(e))
}

fn named(head: Head, body: Vec<tree::Stmt>, names: &Names) -> Function {
    let mut f = Function { head, body };
    run(&mut f, names, &mut Stats::default());
    f
}

fn name_of(f: &Function, v: Var) -> Option<&str> {
    f.head.vars.get(&v).and_then(|info| info.name.as_deref())
}

fn handle() -> VarInfo {
    VarInfo {
        width: Width::Cells,
        kind: Kind::Handle,
        name: None,
        single: false,
    }
}

#[test]
fn a_variable_with_another_value_or_an_address_keeps_its_slot_name() {
    let none = Names::default();
    let get = || native("GET_DEMO_THING", 0xA1, vec![]);
    let fill = |local: u32| {
        let address = Expr::AddrOf {
            var: Var::Local(local),
            cell: 0,
        };
        eval(native("FILL", 0xA4, vec![address]))
    };
    let (first, second) = (Var::Local(0), Var::Local(1));

    let twice = vec![assign(first, get()), assign(first, int(0))];
    assert_eq!(name_of(&named(head(0, 1), twice, &none), first), None);

    let tuple = Stmt::AssignMany {
        targets: vec![first, second],
        values: vec![int(1), int(2)],
    };
    let many = vec![assign(first, get()), tree::Stmt::Simple(tuple)];
    assert_eq!(name_of(&named(head(0, 2), many, &none), first), None);

    // A write through its address is another value.
    let addressed = vec![assign(first, get()), fill(0)];
    assert_eq!(name_of(&named(head(0, 1), addressed, &none), first), None);

    // A parameter holds what its caller passed too.
    let param = vec![assign(Var::Param(0), get())];
    let f = named(head(1, 0), param, &none);
    assert_eq!(name_of(&f, Var::Param(0)), None);

    // The address of an earlier local of two cells is the address of this one too.
    let after = || vec![assign(second, get()), fill(0)];
    let mut wide = head(0, 2);
    wide.vars.insert(first, handle());
    assert_eq!(name_of(&named(wide, after(), &none), second), None);
    // The same address on a local of one cell reaches nothing after it.
    let apart = named(head(0, 2), after(), &none);
    assert_eq!(name_of(&apart, second), Some("demoThing"));
}

#[test]
fn a_variable_used_any_other_way_takes_no_parameters_name() {
    let names = list(vec![
        (
            0xB1,
            listed("SET_DEMO_VALUE", &[("int", "index"), ("float", "amount")]),
        ),
        (0xB3, listed("COUNT_DEMO", &[("int", "count")])),
        (
            0xB4,
            listed("HOLD_DEMO", &[("int", "p0"), ("Any", "unk_1")]),
        ),
        (
            0xB5,
            listed("HANDLE_DEMO", &[("Ped", "ped"), ("int", "flags")]),
        ),
    ]);
    let (a, b, c) = (Var::Local(0), Var::Local(1), Var::Local(2));
    let set = || eval(native("SET_DEMO_VALUE", 0xB1, vec![var(a), int(0)]));

    // One read that is no argument.
    let read = named(head(0, 2), vec![set(), assign(b, var(a))], &names);
    assert_eq!(name_of(&read, a), None);

    // Two parameters of different names.
    let count = eval(native("COUNT_DEMO", 0xB3, vec![var(a)]));
    let two = named(head(0, 1), vec![set(), count], &names);
    assert_eq!(name_of(&two, a), None);

    // A placeholder is no name.
    let hold = eval(native("HOLD_DEMO", 0xB4, vec![var(a), var(b)]));
    let held = named(head(0, 2), vec![hold], &names);
    assert_eq!((name_of(&held, a), name_of(&held, b)), (None, None));

    // An argument more than the list's parameters cover: the list is of another signature.
    let more = eval(native("COUNT_DEMO", 0xB3, vec![var(a), int(0)]));
    let uncovered = named(head(0, 1), vec![more], &names);
    assert_eq!(name_of(&uncovered, a), None);

    // One cell of a handle is not the handle; the parameter after it still lines up.
    let cells = eval(native("HANDLE_DEMO", 0xB5, vec![var(a), var(b), var(c)]));
    let spread = named(head(0, 3), vec![cells], &names);
    assert_eq!(
        (
            name_of(&spread, a),
            name_of(&spread, b),
            name_of(&spread, c)
        ),
        (None, None, Some("flags"))
    );

    // The handle in one variable is the whole parameter.
    let mut whole = head(0, 2);
    whole.vars.insert(a, handle());
    let one = eval(native("HANDLE_DEMO", 0xB5, vec![var(a), var(b)]));
    let merged = named(whole, vec![one], &names);
    assert_eq!(
        (name_of(&merged, a), name_of(&merged, b)),
        (Some("ped"), Some("flags"))
    );
}

#[test]
fn a_role_is_one_variables_and_never_a_name_the_printer_writes() {
    let get = || native("GET_DEMO_THING", 0xA1, vec![]);
    let import = Expr::Call {
        callee: Callee::Import {
            module: "shared".to_owned(),
            name: "func_0000A0".to_owned(),
            program: 0xAB,
            at: 0xA0,
        },
        args: vec![],
        returns: Some(0),
    };
    let body = vec![
        assign(Var::Local(0), get()),
        assign(Var::Local(1), get()),
        // `shared` is what the call after it prints under.
        assign(Var::Local(2), native("GET_SHARED", 0xA5, vec![])),
        eval(import),
        assign(Var::Local(3), native("GET_OBJECT", 0xA6, vec![])),
    ];
    let f = named(head(0, 4), body, &Names::default());
    assert_eq!(name_of(&f, Var::Local(0)), Some("demoThing"));
    assert_eq!(name_of(&f, Var::Local(1)), Some("demoThing_2"));
    assert_eq!(name_of(&f, Var::Local(2)), Some("shared_2"));
    assert_eq!(name_of(&f, Var::Local(3)), Some("@object"));

    // A name another pass gave stays, and is taken.
    let mut given = head(0, 2);
    let mut info = VarInfo::new(Width::Cell);
    info.name = Some("demoThing".to_owned());
    given.vars.insert(Var::Local(0), info);
    let body = vec![assign(Var::Local(0), int(0)), assign(Var::Local(1), get())];
    let f = named(given, body, &Names::default());
    assert_eq!(name_of(&f, Var::Local(0)), Some("demoThing"));
    assert_eq!(name_of(&f, Var::Local(1)), Some("demoThing_2"));
}

/// The baseline's passes and `passes`, over an empty project.
fn with<'a>(names: &'a Names, passes: &[Pass]) -> Context<'a> {
    let options = passes
        .iter()
        .fold(Options::baseline(), |o, pass| o.with(*pass));
    Context::new(names, Project::empty(), options)
}

fn applied(head: Head, body: Vec<tree::Stmt>, cx: &Context<'_>) -> (Function, Did) {
    let mut f = Function { head, body };
    let did = apply(&mut f, cx);
    (f, did)
}

#[test]
fn a_constant_keeps_the_kind_hash_only_in_a_cell_a_table_says_holds_hashes() {
    const NAMED: u32 = 0x1A2B_3C4D;
    const NEGATIVE: u32 = 0x8A2B_3C4D;
    let mut names = Names::default();
    names.texts.insert(NAMED, "demo_name".to_owned());
    names.texts.insert(NEGATIVE, "demo_other".to_owned());
    names.texts.insert(0xCAFE, "small".to_owned());
    names.hash_slots.insert((0xD1, 2));
    let cx = with(&names, &[Pass::HashText]);

    let constant = |bits: u64, kind: Kind| Expr::Const(Const { bits, kind });
    let hash = |kind: Kind| constant(u64::from(NAMED), kind);
    // The handle in front takes cells 0 and 1, so the value is cell 2.
    let set = |value: Expr| eval(native("SET_THING", 0xD1, vec![var(Var::Param(0)), value]));
    let other = |value: Expr| eval(native("SET_OTHER", 0xD2, vec![var(Var::Param(0)), value]));
    let product = Expr::binary(BinOp::Mul, var(Var::Local(0)), hash(Kind::Hash));
    let body = vec![
        set(hash(Kind::I32)),
        set(Expr::cast(Scalar::U32, hash(Kind::Hash))),
        set(constant(
            0xFFFF_FFFF_0000_0000 | u64::from(NEGATIVE),
            Kind::I32,
        )),
        // A float literal is its bits where the vocabulary knows them, and a float where it does not.
        set(constant(u64::from(NAMED), Kind::F32)),
        set(Expr::Const(Const::f32(10.0))),
        // A hash the vocabulary has no text for is still a hash.
        set(constant(0x5566_7788, Kind::U32)),
        // Too small to be a hash: an enum's value passed where a hash goes.
        set(constant(0xCAFE, Kind::I32)),
        // A parameter typed as a hash that no table vouches for, and an operand of arithmetic.
        other(hash(Kind::Hash)),
        assign(Var::Local(0), product),
    ];
    let kinds = |f: &Function| {
        let mut kinds = Vec::new();
        tree::each_expr(&f.body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::Const(c) = e {
                    kinds.push(c.kind.clone());
                }
            });
        });
        kinds
    };
    let wide = || {
        let mut wide = head(1, 1);
        wide.vars.insert(Var::Param(0), handle());
        wide
    };

    let (f, did) = applied(wide(), body.clone(), &cx);
    let expected = [
        Kind::Hash,
        Kind::Hash,
        Kind::Hash,
        Kind::Hash,
        Kind::F32,
        Kind::Hash,
        Kind::I32,
        Kind::U32,
        Kind::U32,
    ];
    assert_eq!(kinds(&f), expected);
    assert_eq!(did.texts, 4);

    // Where the handle is one cell the value is cell 1, which no table names.
    let (narrow, did) = applied(head(1, 1), vec![set(hash(Kind::Hash))], &cx);
    assert_eq!(kinds(&narrow), [Kind::U32]);
    assert_eq!(did.texts, 0);

    // With `hash-text` off every constant is as it was.
    let off = named(wide(), body.clone(), &names);
    assert_eq!(off.body, body);
}

#[test]
fn a_native_a_list_names_with_a_guess_gives_no_role_nor_do_its_parameters() {
    let names = list(vec![
        (0xF1, listed("_GET_DEMO_GUESS", &[])),
        (0xF2, listed("_SET_DEMO_GUESS", &[("int", "index")])),
        (0xF3, listed("GET_DEMO_SURE", &[])),
        (0xF4, listed("SET_DEMO_SURE", &[("int", "index")])),
    ]);
    let (a, b) = (Var::Local(0), Var::Local(1));
    let body = |get: u64, set: u64| {
        vec![
            assign(a, native("GET", get, vec![])),
            assign(b, int(1)),
            eval(native("SET", set, vec![var(b)])),
        ]
    };
    let cx = with(&names, &[Pass::RoleNames]);
    let (f, did) = applied(head(0, 2), body(0xF1, 0xF2), &cx);
    assert_eq!((name_of(&f, a), name_of(&f, b), did.roles), (None, None, 0));
    let (f, _) = applied(head(0, 2), body(0xF3, 0xF4), &cx);
    assert_eq!(
        (name_of(&f, a), name_of(&f, b)),
        (Some("demoSure"), Some("index"))
    );
}
