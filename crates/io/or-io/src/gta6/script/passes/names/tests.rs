use super::*;
use crate::gta5::script::natives::NativeDb;
use crate::gta6::script::ir::{BinOp, Returns, Scalar, VmType};
use crate::gta6::script::project::Member;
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

/// A native a list types, with `(type, name)` parameters and a result.
fn typed_native(name: &str, params: &[(&str, &str)], returns: &str) -> NativeName {
    NativeName {
        returns: Some(returns.to_owned()),
        ..listed(name, params)
    }
}

/// A call of a native that yields `cells` cells.
fn yielding(name: &str, hash: u64, args: Vec<Expr>, cells: u32) -> Expr {
    match native(name, hash, args) {
        Expr::Call { callee, args, .. } => Expr::Call {
            callee,
            args,
            returns: Some(cells),
        },
        other => other,
    }
}

#[test]
fn a_local_given_two_natives_of_one_stated_handle_type_takes_that_types_name() {
    let names = list(vec![
        (
            0xC1,
            typed_native("GET_CAR_OF_DRIVER", &[("Ped", "ped")], "Vehicle"),
        ),
        (
            0xC2,
            typed_native("_GUESSED_LAST_CAR", &[("Ped", "ped")], "Vehicle"),
        ),
        (
            0xC3,
            typed_native(
                "SET_TANK",
                &[("Vehicle", "vehicle"), ("BOOL", "toggle")],
                "void",
            ),
        ),
    ]);
    let car = Var::Local(0);
    let mut wide = head(2, 2);
    wide.vars.insert(car, handle());
    let body = vec![
        assign(
            car,
            yielding("GET_CAR_OF_DRIVER", 0xC1, vec![var(Var::Param(0))], 2),
        ),
        tree::Stmt::If {
            cond: Expr::Var(car),
            then: vec![],
            els: vec![assign(
                car,
                yielding("_GUESSED_LAST_CAR", 0xC2, vec![var(Var::Param(0))], 2),
            )],
        },
        eval(native("SET_TANK", 0xC3, vec![var(car), int(0)])),
    ];
    let on = with(&names, &[Pass::RoleNames, Pass::StatedRoles]);
    let (f, _) = applied(wide.clone(), body.clone(), &on);
    assert_eq!(name_of(&f, car), Some("vehicle"));
    let off = with(&names, &[Pass::RoleNames]);
    let (f, _) = applied(wide, body, &off);
    assert_eq!(
        name_of(&f, car),
        None,
        "stated-roles off names nothing more"
    );
}

#[test]
fn a_value_handed_to_an_entity_and_to_a_vehicle_is_a_vehicle() {
    let names = list(vec![
        (
            0xC3,
            typed_native("SET_TANK", &[("Vehicle", "vehicle")], "void"),
        ),
        (
            0xC4,
            typed_native("FREEZE", &[("Entity", "entity")], "void"),
        ),
        (0xC5, typed_native("HURT", &[("Ped", "victim")], "void")),
    ]);
    let (car, both) = (Var::Param(0), Var::Param(2));
    let mut wide = head(4, 0);
    wide.vars.insert(car, handle());
    wide.vars.insert(both, handle());
    let body = vec![
        eval(native("SET_TANK", 0xC3, vec![var(car)])),
        eval(native("FREEZE", 0xC4, vec![var(car)])),
        eval(native("HURT", 0xC5, vec![var(both)])),
        eval(native("SET_TANK", 0xC3, vec![var(both)])),
    ];
    let on = with(&names, &[Pass::RoleNames, Pass::StatedRoles]);
    let (f, _) = applied(wide.clone(), body.clone(), &on);
    assert_eq!(name_of(&f, car), Some("vehicle"));
    assert_eq!(name_of(&f, both), None, "a ped and a vehicle say nothing");
    let (f, _) = applied(wide, body, &with(&names, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, car), None, "two names and no ranking");
}

#[test]
fn a_number_an_array_is_indexed_by_is_index() {
    let none = Names::default();
    let (low, high, float, addressed, counter) = (
        Var::Param(1),
        Var::Local(0),
        Var::Local(1),
        Var::Local(2),
        Var::Local(3),
    );
    let mut head = counting(4);
    head.vars.get_mut(&float).expect("declared").kind = Kind::F32;
    let store = |index: Var| {
        let args = vec![var(Var::Param(0)), var(index), int(0)];
        eval(intrinsic("array_set_u32", args))
    };
    let body = vec![
        assign(high, Expr::binary(BinOp::Add, var(low), int(4))),
        element(low),
        store(high),
        eval(native("USE", 0xA4, vec![var(high)])),
        element(float),
        element(addressed),
        fill(2),
        counted(counter, int(8), vec![element(counter)]),
    ];
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(head.clone(), body.clone(), &cx);
    assert_eq!(name_of(&f, low), Some("index"));
    assert_eq!(
        name_of(&f, high),
        Some("index_2"),
        "an index used otherwise too"
    );
    assert_eq!(name_of(&f, float), None, "a float indexes nothing");
    assert_eq!(
        name_of(&f, addressed),
        None,
        "an address may write anything to it"
    );
    assert_eq!(
        name_of(&f, counter),
        Some("i"),
        "a counter is a counter first"
    );
    let off = with(&none, &[Pass::RoleNames]);
    let (f, _) = applied(head, body, &off);
    assert_eq!((name_of(&f, low), name_of(&f, high)), (None, None));
}

#[test]
fn a_counter_of_no_proved_kind_is_lettered_under_shape_names() {
    let none = Names::default();
    let index = Var::Local(0);
    let mut head = head(2, 1);
    head.vars.insert(index, VarInfo::new(Width::Cell));
    let body = vec![counted(index, var(Var::Param(1)), vec![element(index)])];
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(head.clone(), body.clone(), &cx);
    assert_eq!(name_of(&f, index), Some("i"));
    let (f, _) = applied(head, body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(
        name_of(&f, index),
        None,
        "an index of no proved kind, without shape-names"
    );
}

#[test]
fn a_local_a_loop_sets_before_it_stops_and_given_constants_alone_is_found() {
    let none = Names::default();
    let (flag, counted) = (Var::Local(0), Var::Local(1));
    let head = counting(2);
    let set = |var: Var, value: i32| assign(var, int(value));
    let search = |extra: Vec<tree::Stmt>| {
        let mut body = vec![
            set(flag, 0),
            tree::Stmt::While {
                cond: var(Var::Param(0)),
                body: vec![tree::Stmt::If {
                    cond: var(Var::Param(1)),
                    then: vec![set(flag, 1), tree::Stmt::Break],
                    els: vec![],
                }],
            },
            tree::Stmt::If {
                cond: var(flag),
                then: vec![],
                els: vec![],
            },
        ];
        body.extend(extra);
        body
    };
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(head.clone(), search(vec![]), &cx);
    assert_eq!(name_of(&f, flag), Some("found"));
    let given = vec![assign(flag, var(counted))];
    let (f, _) = applied(head.clone(), search(given), &cx);
    assert_eq!(name_of(&f, flag), None, "a value that is no constant");
    let off = with(&none, &[Pass::RoleNames]);
    let (f, _) = applied(head, search(vec![]), &off);
    assert_eq!(name_of(&f, flag), None);
}

#[test]
fn the_value_a_swap_holds_is_temp() {
    let none = Names::default();
    let (i, j, held) = (Var::Param(1), Var::Param(2), Var::Local(0));
    let get = |index: Var| intrinsic("array_get_u64", vec![var(Var::Param(0)), var(index)]);
    let put = |index: Var, value: Expr| {
        eval(intrinsic(
            "array_set_u64",
            vec![var(Var::Param(0)), var(index), value],
        ))
    };
    let body = vec![assign(held, get(i)), put(i, get(j)), put(j, var(held))];
    let mut head = head(3, 1);
    head.vars.insert(held, VarInfo::new(Width::Cell));
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(head.clone(), body.clone(), &cx);
    assert_eq!(name_of(&f, held), Some("temp"));
    let mut twice = body.clone();
    twice.push(eval(native("USE", 0xA4, vec![var(held)])));
    let (f, _) = applied(head.clone(), twice, &cx);
    assert_eq!(name_of(&f, held), None, "read again after the swap");
    let (f, _) = applied(head, body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, held), None);
}

#[test]
fn a_local_given_only_copies_of_one_role_and_constants_takes_that_role() {
    let none = Names::default();
    let (ped, copy, reset, mixed) = (Var::Local(0), Var::Local(1), Var::Local(2), Var::Local(3));
    let body = vec![
        assign(ped, native("PLAYER_PED_ID", 0xA2, vec![])),
        assign(copy, var(ped)),
        assign(reset, int(0)),
        assign(reset, var(copy)),
        assign(mixed, var(ped)),
        assign(mixed, var(Var::Param(0))),
        eval(native("USE", 0xA4, vec![var(copy), var(reset), var(mixed)])),
    ];
    let cx = with(&none, &[Pass::RoleNames, Pass::AcrossNames]);
    let (f, _) = applied(head(1, 4), body.clone(), &cx);
    assert_eq!(name_of(&f, ped), Some("playerPed"));
    assert_eq!(name_of(&f, copy), Some("playerPed_2"));
    assert_eq!(
        name_of(&f, reset),
        Some("playerPed_3"),
        "a copy of a copy, and a constant"
    );
    assert_eq!(name_of(&f, mixed), None, "a copy of a variable of no role");
    let (f, _) = applied(head(1, 4), body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, copy), None);
}

#[test]
fn a_constant_among_the_values_names_no_other_role_under_across_names() {
    let none = Names::default();
    let (scene, other) = (Var::Local(0), Var::Local(1));
    let body = vec![
        assign(scene, native("CREATE_STAGE_SCENE", 0xA5, vec![])),
        assign(scene, int(0)),
        assign(other, native("CREATE_STAGE_SCENE", 0xA5, vec![])),
        assign(other, var(Var::Param(0))),
        eval(native("USE", 0xA4, vec![var(scene), var(other)])),
    ];
    let cx = with(&none, &[Pass::RoleNames, Pass::AcrossNames]);
    let (f, _) = applied(head(1, 2), body.clone(), &cx);
    assert_eq!(name_of(&f, scene), Some("stageScene"));
    assert_eq!(name_of(&f, other), None, "a value of no role");
    let (f, _) = applied(head(1, 2), body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, scene), None);
}

#[test]
fn a_handle_whose_address_a_native_releases_keeps_its_types_name() {
    let names = list(vec![
        (0xC2, typed_native("_GUESSED_PED", &[], "Ped")),
        (
            0xC6,
            typed_native("RELEASE_PED", &[("Ped*", "ped")], "void"),
        ),
    ]);
    let ped = Var::Local(0);
    let mut wide = head(0, 2);
    wide.vars.insert(ped, handle());
    let released = Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "RELEASE_PED".to_owned(),
            hash: 0xC6,
            rva: 0,
        },
        args: vec![Expr::AddrOf { var: ped, cell: 0 }],
        returns: Some(0),
    };
    let body = vec![
        assign(ped, yielding("_GUESSED_PED", 0xC2, vec![], 2)),
        eval(released),
    ];
    let on = with(&names, &[Pass::RoleNames, Pass::StatedRoles]);
    let (f, _) = applied(wide.clone(), body.clone(), &on);
    assert_eq!(name_of(&f, ped), Some("ped"));
    let (f, _) = applied(wide, body, &with(&names, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, ped), None);
}

#[test]
fn a_parameter_is_named_by_the_script_type_it_is_proved_to_hold() {
    let mut names = Names::default();
    names
        .types
        .insert(0x0123_4567_89AB_CDEF, "AnimScene".to_owned());
    names
        .types
        .insert(0x0FED_CBA9_8765_4321, "IThing".to_owned());
    let (scene, object, assigned) = (Var::Param(0), Var::Param(1), Var::Param(2));
    let mut head = head(3, 0);
    for (var, ty) in [
        (scene, "type_0123456789ABCDEF"),
        (object, "type_0FEDCBA987654321"),
        (assigned, "type_0123456789ABCDEF"),
    ] {
        let info = VarInfo {
            kind: Kind::Object(ty.to_owned()),
            ..VarInfo::new(Width::Cell)
        };
        head.vars.insert(var, info);
    }
    let body = vec![
        eval(native("USE", 0xA4, vec![var(scene), var(object)])),
        assign(assigned, Expr::Const(Const::i32(0))),
        eval(native("USE", 0xA4, vec![var(assigned)])),
    ];
    let cx = with(&names, &[Pass::RoleNames, Pass::StatedRoles]);
    let (f, _) = applied(head.clone(), body.clone(), &cx);
    assert_eq!(name_of(&f, scene), Some("animScene"));
    assert_eq!(name_of(&f, object), Some("thing"));
    assert_eq!(
        name_of(&f, assigned),
        None,
        "a parameter given another value"
    );
    let (f, _) = applied(head, body, &with(&names, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, scene), None);
}

#[test]
fn a_delegate_made_of_a_method_no_list_names_is_handler() {
    let none = Names::default();
    let (made, lambda, reset) = (Var::Local(0), Var::Local(1), Var::Local(2));
    let method = || Expr::FunctionRef {
        program: 0x1122_3344,
        at: 0x0001_0080,
    };
    let lambda_of = Expr::Sugar {
        kind: ExprSugar::Lambda,
        e: Box::new(method()),
    };
    let body = vec![
        delegate(made, method()),
        delegate(lambda, lambda_of),
        delegate(reset, method()),
        assign(reset, int(0)),
        eval(native(
            "USE",
            0xA4,
            vec![var(made), var(lambda), var(reset)],
        )),
    ];
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(head(1, 3), body.clone(), &cx);
    assert_eq!(name_of(&f, made), Some("handler"));
    assert_eq!(name_of(&f, lambda), None, "a lambda is written in place");
    assert_eq!(
        name_of(&f, reset),
        Some("handler_2"),
        "a delegate, or nothing"
    );
    let (f, _) = applied(head(1, 3), body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, made), None);
}

#[test]
fn what_a_loop_counting_from_nought_up_by_one_stops_before_is_count() {
    let none = Names::default();
    let (i, n, twice, moved, j) = (
        Var::Local(0),
        Var::Local(1),
        Var::Local(2),
        Var::Local(3),
        Var::Local(4),
    );
    let body = vec![
        assign(n, int(8)),
        counted(i, var(n), vec![element(i)]),
        assign(twice, int(4)),
        assign(twice, int(5)),
        counted(i, var(twice), vec![]),
        // Given its one value in the loop that stops before it: no count when first tested.
        counted(j, var(moved), vec![assign(moved, int(2))]),
        counted(j, var(Var::Param(1)), vec![]),
    ];
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(counting(5), body.clone(), &cx);
    let mut counts = vec![name_of(&f, n), name_of(&f, Var::Param(1))];
    counts.sort();
    assert_eq!(counts, vec![Some("count"), Some("count_2")]);
    assert_eq!(name_of(&f, twice), None, "given two values");
    assert_eq!(name_of(&f, moved), None, "written by its loop");
    let (f, _) = applied(counting(5), body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, n), None);
}

#[test]
fn the_element_a_counted_loop_reads_at_its_index_is_its_item() {
    let none = Names::default();
    let (i, item, twice, outside) = (Var::Local(0), Var::Local(1), Var::Local(2), Var::Local(3));
    let get = |index: Var| intrinsic("array_get_u64", vec![var(Var::Param(0)), var(index)]);
    let body = vec![
        counted(
            i,
            int(8),
            vec![
                assign(item, get(i)),
                eval(native("USE", 0xA4, vec![var(item)])),
                assign(twice, get(i)),
                assign(twice, int(0)),
            ],
        ),
        // Read at the index once the loop is done.
        assign(outside, get(i)),
        eval(native("USE", 0xA4, vec![var(twice), var(outside)])),
    ];
    let cx = with(&none, &[Pass::RoleNames, Pass::ShapeNames]);
    let (f, _) = applied(counting(4), body.clone(), &cx);
    assert_eq!(name_of(&f, item), Some("item"));
    assert_eq!(name_of(&f, twice), None, "given another value too");
    assert_eq!(name_of(&f, outside), None, "outside the loop");
    let (f, _) = applied(counting(4), body, &with(&none, &[Pass::RoleNames]));
    assert_eq!(name_of(&f, item), None);
}

#[test]
fn no_variable_of_a_member_declared_under_a_setters_name_is_named_value() {
    let mut names = list(vec![(0xE1, listed("SET_DEMO", &[("int", "value")]))]);
    let body = || vec![eval(native("SET_DEMO", 0xE1, vec![var(Var::Local(0))]))];
    // A method of the slot a list names as a setter, which the classes pass declares as one.
    let method = Member {
        owner: TypeKey(0xA0),
        role: Role::Method,
        is_static: false,
        slot: Some(3),
    };
    let mut project = Project::default();
    project
        .members
        .insert(FunctionKey::new(0x1122_3344, 0x40), method);
    let cx = Context::new(&names, &project, Options::baseline());
    let (f, _) = applied(head(0, 1), body(), &cx);
    assert_eq!(name_of(&f, Var::Local(0)), Some("value"));
    names
        .methods
        .insert((TypeKey(0xA0), 3), "set_Demo".to_owned());
    let cx = Context::new(&names, &project, Options::baseline());
    let (f, _) = applied(head(0, 1), body(), &cx);
    assert_eq!(name_of(&f, Var::Local(0)), Some("value_2"));
}

fn object(ty: &str) -> Expr {
    Expr::NewObject(VmType {
        name: ty.to_owned(),
        byte_size: 16,
        id: 3,
        flags: 0,
    })
}

/// A call handed the address of `local_n`: a write through it, for all its caller knows.
fn fill(local: u32) -> tree::Stmt {
    let address = Expr::AddrOf {
        var: Var::Local(local),
        cell: 0,
    };
    eval(native("FILL", 0xA4, vec![address]))
}

fn intrinsic(name: &str, args: Vec<Expr>) -> Expr {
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

/// `for (index = 0; index < below; index = index + 1) { body }`.
fn counted(index: Var, below: Expr, body: Vec<tree::Stmt>) -> tree::Stmt {
    let start = Stmt::Assign {
        target: index,
        value: int(0),
    };
    let step = Stmt::Assign {
        target: index,
        value: Expr::binary(BinOp::Add, var(index), int(1)),
    };
    tree::Stmt::For {
        init: Some(Box::new(start)),
        cond: Some(Expr::binary(BinOp::Lt, var(index), below)),
        step: Some(Box::new(step)),
        body,
    }
}

/// The element of the array `p0` at `index`, read and dropped.
fn element(index: Var) -> tree::Stmt {
    let read = vec![var(Var::Param(0)), var(index)];
    eval(intrinsic("array_get_u64", read))
}

/// A head whose first `locals` locals are each proved an `int`.
fn counting(locals: u32) -> Head {
    let mut head = head(2, locals);
    for n in 0..locals {
        let info = VarInfo {
            kind: Kind::I32,
            ..VarInfo::new(Width::Cell)
        };
        head.vars.insert(Var::Local(n), info);
    }
    head
}

/// `d = new System.Delegate(); ctor(d, p0, function)`: a delegate made in `d` of `function`, bound to `p0`.
fn delegate(d: Var, function: Expr) -> tree::Stmt {
    let made = Stmt::Assign {
        target: d,
        value: object("System.Delegate"),
    };
    let args = vec![var(d), var(Var::Param(0)), function];
    tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
        kind: tree::Group::Delegate,
        parts: vec![made, Stmt::Eval(intrinsic("delegate_ctor", args))],
    }))
}

#[test]
fn a_vehicle_handle_local_passed_to_a_ped_parameter_keeps_vehicle() {
    let mut create_sig = listed("CREATE_VEHICLE", &[]);
    create_sig.returns = Some("Vehicle".to_owned());
    let mut check_sig = listed(
        "IS_TRACKED_PED_VISIBILITY_PERCENTAGE_NOT_LESS_THAN",
        &[("Ped", "ped")],
    );
    check_sig.returns = Some("BOOL".to_owned());
    let names = list(vec![(0x101, create_sig), (0x102, check_sig)]);
    let (v0, v) = (Var::Local(0), Var::Local(2));
    let mut h = head(0, 4);
    for local in [v0, v] {
        h.vars.insert(
            local,
            VarInfo {
                kind: Kind::Handle,
                ..VarInfo::new(Width::Cells)
            },
        );
    }
    let create = Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "CREATE_VEHICLE".to_owned(),
            hash: 0x101,
            rva: 0,
        },
        args: Vec::new(),
        returns: Some(2),
    };
    let check = Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "IS_TRACKED_PED_VISIBILITY_PERCENTAGE_NOT_LESS_THAN".to_owned(),
            hash: 0x102,
            rva: 0,
        },
        args: vec![var(v)],
        returns: Some(1),
    };
    let body = vec![assign(v0, create), assign(v, var(v0)), eval(check)];
    let cx = with(
        &names,
        &[
            Pass::RoleNames,
            Pass::NativeParams,
            Pass::NativeTypes,
            Pass::StatedRoles,
        ],
    );
    let (f, _) = applied(h, body, &cx);
    assert_eq!(name_of(&f, v0), Some("vehicle"));
    assert_eq!(name_of(&f, v), Some("vehicle_2"));
}
