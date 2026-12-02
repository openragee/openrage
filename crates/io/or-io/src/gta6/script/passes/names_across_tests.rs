use super::*;
use crate::gta5::script::natives::{NativeDb, NativeName, NativeParam};
use crate::gta6::script::ir::{Head, Returns, Stmt, VarInfo, Width};
use crate::gta6::script::names::Names;
use crate::gta6::script::{Options, Pass, Project};

const PROGRAM: u32 = 0x1122_3344;

fn head(at: u32, params: u32, locals: u32, returns: Returns) -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns,
        params,
        locals,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn names() -> Names {
    let listed = |name: &str, params: &[(&str, &str)]| NativeName {
        namespace: Some("DEMO".to_owned()),
        name: name.to_owned(),
        params: (params.iter())
            .map(|(ty, name)| NativeParam {
                ty: (*ty).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
        returns: None,
    };
    let natives = [
        (0xA1, listed("FREEZE_PED", &[("int", "ped")])),
        (0xA2, listed("PLAYER_PED_ID", &[])),
        (0xA3, listed("USE", &[("int", "p0")])),
    ];
    Names {
        natives: Some(NativeDb::from_names("a test's", natives)),
        ..Names::default()
    }
}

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

fn local_call(at: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(1),
    }
}

fn assign(target: Var, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign { target, value })
}

fn eval(e: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Eval(e))
}

fn int_vars(head: &mut Head, vars: &[Var]) {
    for var in vars {
        let mut info = VarInfo::new(Width::Cell);
        info.kind = crate::gta6::script::ir::Kind::I32;
        head.vars.insert(*var, info);
    }
}

fn name_of(f: &tree::Function, v: Var) -> Option<&str> {
    f.head.vars.get(&v).and_then(|info| info.name.as_deref())
}

/// A program of four functions: `0x10` freezes the ped it is handed; `0x20` hands its parameter on to it and counts with it; `0x30` hands back the player's ped; `0x40` calls the others and `0x50` with what it got.
fn program() -> Vec<tree::Function> {
    let (p0, local0, local1) = (Var::Param(0), Var::Local(0), Var::Local(1));
    let mut freezes = head(0x10, 1, 0, Returns::Void);
    int_vars(&mut freezes, &[p0]);
    let freezes = tree::Function {
        head: freezes,
        body: vec![eval(native("FREEZE_PED", 0xA1, vec![Expr::Var(p0)]))],
    };
    let mut hands = head(0x20, 1, 0, Returns::Void);
    int_vars(&mut hands, &[p0]);
    let hands = tree::Function {
        head: hands,
        body: vec![
            eval(local_call(0x10, vec![Expr::Var(p0)])),
            eval(native("USE", 0xA3, vec![Expr::Var(p0)])),
        ],
    };
    let mut gets = head(0x30, 0, 1, Returns::Cell);
    int_vars(&mut gets, &[local0]);
    let gets = tree::Function {
        head: gets,
        body: vec![
            assign(local0, native("PLAYER_PED_ID", 0xA2, vec![])),
            tree::Stmt::Return(Some(Expr::Var(local0))),
        ],
    };
    let mut caller = head(0x40, 0, 2, Returns::Void);
    int_vars(&mut caller, &[local0, local1]);
    let caller = tree::Function {
        head: caller,
        body: vec![
            assign(local0, local_call(0x30, vec![])),
            assign(local1, native("_0x00000000000000B1", 0xB1, vec![])),
            eval(local_call(0x20, vec![Expr::Var(local1)])),
            eval(local_call(0x50, vec![Expr::Var(local0)])),
        ],
    };
    let mut kept = head(0x50, 1, 0, Returns::Void);
    int_vars(&mut kept, &[p0]);
    let kept = tree::Function {
        head: kept,
        body: vec![eval(native("USE", 0xA3, vec![Expr::Var(p0)]))],
    };
    vec![freezes, hands, gets, caller, kept]
}

fn closed() -> Project {
    let mut project = Project::default();
    project.outside.closed = vec![PROGRAM];
    project
}

fn options(across: bool) -> Options {
    let options = Options::baseline().with(Pass::RoleNames);
    match across {
        true => options.with(Pass::AcrossNames),
        false => options,
    }
}

#[test]
fn a_name_crosses_from_a_callees_parameter_and_a_result_to_its_callers() {
    let names = names();
    let project = closed();
    let cx = Context::new(&names, &project, options(true));
    let mut done = program();
    super::super::across(&mut done, &cx);
    let (p0, local0, local1) = (Var::Param(0), Var::Local(0), Var::Local(1));
    assert_eq!(name_of(&done[0], p0), Some("ped"), "its own body names it");
    assert_eq!(
        name_of(&done[1], p0),
        Some("ped"),
        "handed on to a parameter named ped, and used otherwise"
    );
    assert_eq!(
        name_of(&done[3], local1),
        Some("ped"),
        "the argument takes the parameter's name"
    );
    assert_eq!(
        name_of(&done[3], local0),
        Some("playerPed"),
        "a result names the local it is stored to"
    );
    assert_eq!(
        name_of(&done[4], p0),
        Some("playerPed"),
        "every call hands it a player's ped"
    );
}

#[test]
fn without_across_names_or_with_a_way_in_out_of_sight_nothing_crosses() {
    let names = names();
    let project = closed();
    let off = Context::new(&names, &project, options(false));
    let mut done = program();
    super::super::across(&mut done, &off);
    assert_eq!(name_of(&done[1], Var::Param(0)), None);
    assert_eq!(name_of(&done[3], Var::Local(0)), None);

    // A program no merge closed: something outside it may call `0x50`.
    let open = Project::default();
    let cx = Context::new(&names, &open, options(true));
    let mut done = program();
    super::super::across(&mut done, &cx);
    assert_eq!(
        name_of(&done[4], Var::Param(0)),
        None,
        "a caller out of sight"
    );
    assert_eq!(
        name_of(&done[1], Var::Param(0)),
        Some("ped"),
        "what a function does with a parameter needs no caller"
    );

    // A delegate made of `0x50`: it is called by whoever holds it.
    let cx = Context::new(&names, &project, options(true));
    let mut done = program();
    let reference = Expr::FunctionRef {
        program: PROGRAM,
        at: 0x50,
    };
    done[3]
        .body
        .push(eval(native("USE", 0xA3, vec![reference])));
    super::super::across(&mut done, &cx);
    assert_eq!(
        name_of(&done[4], Var::Param(0)),
        None,
        "a delegate is a way in"
    );

    // A function that did not lift, of which the project knows no calls: any may be called.
    let mut done = program();
    let mut unread = head(0x60, 0, 0, Returns::Void);
    unread.incomplete = Some("not lifted".to_owned());
    done.push(tree::Function {
        head: unread,
        body: Vec::new(),
    });
    super::super::across(&mut done, &cx);
    assert_eq!(
        name_of(&done[4], Var::Param(0)),
        None,
        "a call no tree shows"
    );

    // Two callers that hand it different things.
    let mut done = program();
    let other = local_call(
        0x50,
        vec![Expr::Const(crate::gta6::script::ir::Const::i32(3))],
    );
    done[0].body.push(eval(other));
    super::super::across(&mut done, &cx);
    assert_eq!(
        name_of(&done[4], Var::Param(0)),
        None,
        "callers that disagree"
    );
}

#[test]
fn a_root_is_a_name_without_its_number_and_no_kind_word_is_one() {
    assert_eq!(root("playerPed_2"), Some("playerPed"));
    assert_eq!(root("entity1"), Some("entity1"));
    for none in [
        "num",
        "cell_3",
        "i",
        "item_2",
        "local_3",
        "p1",
        "local_0_00277D",
        "@event",
    ] {
        assert_eq!(root(none), None, "{none}");
    }
}

#[test]
fn an_argument_names_only_a_parameter_it_is_the_whole_of() {
    let names = names();
    let project = closed();
    let cx = Context::new(&names, &project, options(true));
    let handle = || VarInfo {
        width: Width::Cells,
        kind: crate::gta6::script::ir::Kind::Handle,
        name: None,
        single: false,
    };
    let held = Var::Local(0);
    let mut caller = head(0x40, 0, 2, Returns::Void);
    caller.vars.insert(
        held,
        VarInfo {
            name: Some("ped".to_owned()),
            ..handle()
        },
    );
    let caller = tree::Function {
        head: caller,
        body: vec![
            eval(local_call(0x60, vec![Expr::Var(held)])),
            eval(local_call(0x70, vec![Expr::Var(held)])),
        ],
    };
    // Two cells taken one by one: the handle is the two of them, and neither alone.
    let mut split = head(0x60, 2, 0, Returns::Void);
    int_vars(&mut split, &[Var::Param(0), Var::Param(1)]);
    let use_both = vec![
        eval(native("USE", 0xA3, vec![Expr::Var(Var::Param(0))])),
        eval(native("USE", 0xA3, vec![Expr::Var(Var::Param(1))])),
    ];
    let split = tree::Function {
        head: split,
        body: use_both.clone(),
    };
    let mut whole = head(0x70, 2, 0, Returns::Void);
    whole.vars.insert(Var::Param(0), handle());
    let whole = tree::Function {
        head: whole,
        body: vec![eval(native("USE", 0xA3, vec![Expr::Var(Var::Param(0))]))],
    };
    let mut done = vec![caller, split, whole];
    super::super::across(&mut done, &cx);
    assert_eq!(
        name_of(&done[1], Var::Param(0)),
        None,
        "one cell of a handle"
    );
    assert_eq!(name_of(&done[2], Var::Param(0)), Some("ped"));
}

#[test]
fn a_call_of_another_programs_function_takes_the_names_its_own_decompile_gave() {
    const LIBRARY: u32 = 0x5566_7788;
    let mut names = names();
    let project = closed();
    let (p0, local0, local1) = (Var::Param(0), Var::Local(0), Var::Local(1));
    // The library's function as its own decompile named it: it is handed a ped and hands back the player's ped.
    let mut library = head(0x10, 1, 1, Returns::Cell);
    library.program = LIBRARY;
    int_vars(&mut library, &[p0, local0]);
    for (var, name) in [(p0, "ped"), (local0, "playerPed")] {
        if let Some(info) = library.vars.get_mut(&var) {
            info.name = Some(name.to_owned());
        }
    }
    let library = tree::Function {
        head: library,
        body: vec![tree::Stmt::Return(Some(Expr::Var(local0)))],
    };
    let unit = Unit::flat(LIBRARY, Vec::new(), vec![library]);
    let roles = Roles::of(&unit, &Context::new(&names, &project, options(true)));
    let key = FunctionKey::new(LIBRARY, 0x10);
    assert_eq!(roles.params.get(&(key, 0)), Some(&("ped".to_owned(), 1)));
    assert_eq!(
        roles.results.get(&key).map(String::as_str),
        Some("playerPed")
    );
    names.roles = roles;

    let imported = |args: Vec<Expr>| Expr::Call {
        callee: Callee::Import {
            module: "library".to_owned(),
            name: "func_000010".to_owned(),
            program: LIBRARY,
            at: 0x10,
        },
        args,
        returns: Some(1),
    };
    let mut caller = head(0x40, 0, 2, Returns::Void);
    int_vars(&mut caller, &[local0, local1]);
    let caller = tree::Function {
        head: caller,
        body: vec![
            assign(local0, imported(vec![Expr::Var(Var::Local(5))])),
            assign(local1, native("_0x00000000000000B1", 0xB1, vec![])),
            eval(imported(vec![Expr::Var(local1)])),
        ],
    };
    let cx = Context::new(&names, &project, options(true));
    let mut done = vec![caller];
    super::super::across(&mut done, &cx);
    assert_eq!(
        name_of(&done[0], local0),
        Some("playerPed"),
        "the result it hands back"
    );
    assert_eq!(
        name_of(&done[0], local1),
        Some("ped_2"),
        "the parameter it is handed to"
    );
    assert_eq!(
        name_of(&done[0], Var::Local(5)),
        Some("ped"),
        "the first the text mentions takes the bare name"
    );
    let off = Context::new(&names, &project, options(false));
    let mut done = vec![done[0].clone()];
    for info in done[0].head.vars.values_mut() {
        info.name = None;
    }
    super::super::across(&mut done, &off);
    assert_eq!(name_of(&done[0], local1), None, "across-names off");
}

#[test]
fn a_parameter_whose_address_is_taken_takes_no_name_its_callers_agree_on() {
    let names = names();
    let project = closed();
    let options = Options::baseline()
        .with(Pass::RoleNames)
        .with(Pass::AcrossNames);
    let cx = Context::new(&names, &project, options);
    let (p0, local0) = (Var::Param(0), Var::Local(0));
    let mut caller = head(0x40, 0, 1, Returns::Void);
    int_vars(&mut caller, &[local0]);
    let caller = tree::Function {
        head: caller,
        body: vec![
            assign(local0, native("PLAYER_PED_ID", 0xA2, vec![])),
            eval(local_call(0x50, vec![Expr::Var(local0)])),
        ],
    };
    let mut callee = head(0x50, 1, 0, Returns::Void);
    int_vars(&mut callee, &[p0]);
    // The address is handed on: whatever is written there is the parameter's value after.
    let callee = tree::Function {
        head: callee,
        body: vec![
            eval(local_call(0x60, vec![Expr::AddrOf { var: p0, cell: 0 }])),
            eval(native("USE", 0xA3, vec![Expr::Var(p0)])),
        ],
    };
    let mut writer = head(0x60, 1, 0, Returns::Void);
    int_vars(&mut writer, &[p0]);
    let writer = tree::Function {
        head: writer,
        body: Vec::new(),
    };
    let mut done = vec![caller, callee, writer];
    super::super::across(&mut done, &cx);
    assert_eq!(name_of(&done[0], local0), Some("playerPed"));
    assert_eq!(
        name_of(&done[1], p0),
        None,
        "an address taken is a way in no call shows"
    );
}
