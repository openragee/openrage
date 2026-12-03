use super::*;
use crate::gta5::script::natives::{NativeDb, NativeName, NativeParam};
use crate::gta6::script::ir::Const;

/// A native a list types: `(type, name)` parameters and a result.
fn typed(name: &str, params: &[(&str, &str)], returns: &str) -> NativeName {
    NativeName {
        namespace: Some("DEMO".to_owned()),
        name: name.to_owned(),
        params: (params.iter())
            .map(|(ty, name)| NativeParam {
                ty: (*ty).to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
        returns: Some(returns.to_owned()),
    }
}

fn names() -> Names {
    let natives = [
        (0xA1, typed("_GUESSED_VEHICLE", &[], "Vehicle")),
        (0xA2, typed("_GUESSED_PED", &[], "Ped")),
        (0xA3, typed("_GUESSED_PROP", &[], "Object")),
        (0xA4, typed("_GUESSED_NUMBER", &[], "int")),
        (0xA5, typed("_GUESSED_PLAYER", &[], "Player")),
        (0xA6, typed("RELEASE_PED", &[("Ped*", "ped")], "void")),
        (0xA7, typed("FILL_INT", &[("int*", "value")], "void")),
    ];
    Names {
        natives: Some(NativeDb::from_names("a test's", natives)),
        ..Names::default()
    }
}

fn head() -> Head {
    Head {
        value_types: Default::default(),
        program: 0x1122_3344,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: crate::gta6::script::ir::Returns::Void,
        params: 1,
        locals: 8,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn call(hash: u64, cells: u32) -> Expr {
    Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: format!("_0x{hash:016X}"),
            hash,
            rva: 0,
        },
        args: Vec::new(),
        returns: Some(cells),
    }
}

fn assign(target: Var, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Assign { target, value })
}

#[test]
fn a_local_given_only_handles_of_one_stated_type_takes_that_types_name() {
    let (a, b, c, d) = (Var::Local(0), Var::Local(2), Var::Local(4), Var::Local(6));
    let body = vec![
        // One stated `Vehicle` and zero cells, as `v = default` before it is looked up.
        assign(a, Expr::ZeroSlots(2)),
        assign(a, call(0xA1, 2)),
        // Copied from a vehicle.
        assign(b, Expr::Var(a)),
        // A `Ped` and a `Vehicle`: two of the world's kinds are an entity.
        assign(c, call(0xA2, 2)),
        assign(c, call(0xA1, 2)),
        // A prop, whose type's own name is a word of C#.
        assign(d, call(0xA3, 2)),
    ];
    let found = handles(&body, &head(), &names());
    assert_eq!(found.get(&a).map(String::as_str), Some("vehicle"));
    assert_eq!(found.get(&b).map(String::as_str), Some("vehicle"));
    assert_eq!(found.get(&c).map(String::as_str), Some("entity"));
    assert_eq!(found.get(&d).map(String::as_str), Some("prop"));
}

#[test]
fn a_local_given_anything_but_stated_handles_takes_no_types_name() {
    let (a, b, c, d) = (Var::Local(0), Var::Local(2), Var::Local(4), Var::Param(0));
    let body = vec![
        assign(a, call(0xA1, 2)),
        assign(a, Expr::Const(Const::i32(7))),
        // An int a list states is no handle.
        assign(b, call(0xA4, 1)),
        // A handle read by fewer cells than the list states is another value.
        assign(c, call(0xA2, 1)),
        // A parameter also holds what its callers pass.
        assign(d, call(0xA2, 2)),
        tree::Stmt::Simple(Stmt::Eval(Expr::AddrOf { var: a, cell: 0 })),
    ];
    let found = handles(&body, &head(), &names());
    assert_eq!(found, BTreeMap::new());

    let only = vec![assign(a, call(0xA5, 1))];
    let found = handles(&only, &head(), &names());
    assert_eq!(
        found.get(&a).map(String::as_str),
        Some("player"),
        "a handle of one cell is a handle too"
    );
    let addressed = vec![
        assign(a, call(0xA1, 2)),
        tree::Stmt::Simple(Stmt::Eval(Expr::AddrOf { var: a, cell: 0 })),
    ];
    assert_eq!(
        handles(&addressed, &head(), &names()),
        BTreeMap::new(),
        "an address taken may be written through"
    );
}

#[test]
fn the_narrowest_handle_the_parameters_agree_on_names_a_value_handed_to_several() {
    let set =
        |types: &[&str]| -> BTreeSet<String> { types.iter().map(|t| (*t).to_owned()).collect() };
    assert_eq!(
        narrowest(&set(&["Vehicle", "Entity"])).as_deref(),
        Some("vehicle")
    );
    assert_eq!(narrowest(&set(&["Entity"])).as_deref(), Some("entity"));
    assert_eq!(narrowest(&set(&["Ped"])).as_deref(), Some("ped"));
    assert_eq!(
        narrowest(&set(&["Object", "Entity"])).as_deref(),
        Some("prop")
    );
    assert_eq!(
        narrowest(&set(&["Ped", "Vehicle"])),
        None,
        "two narrower kinds"
    );
    assert_eq!(
        narrowest(&set(&["Ped", "int"])),
        None,
        "a number is no handle"
    );
    assert_eq!(
        narrowest(&set(&["Player", "Entity"])),
        None,
        "a player is no entity"
    );
    assert_eq!(narrowest(&set(&[])), None);
}

#[test]
fn an_address_handed_to_a_natives_stated_pointer_to_a_handle_is_that_handle_and_no_other_way() {
    let hand = |hash: u64, var: Var| {
        let call = Expr::Call {
            callee: Callee::Native {
                namespace: Some("DEMO".to_owned()),
                name: format!("_0x{hash:016X}"),
                hash,
                rva: 0,
            },
            args: vec![Expr::AddrOf { var, cell: 0 }],
            returns: Some(0),
        };
        tree::Stmt::Simple(Stmt::Eval(call))
    };
    let (released, filled) = (Var::Local(0), Var::Local(2));
    let body = vec![
        assign(released, call(0xA2, 2)),
        hand(0xA6, released),
        assign(filled, call(0xA2, 2)),
        hand(0xA7, filled),
    ];
    let mut head = head();
    let mut wide = crate::gta6::script::ir::VarInfo::new(crate::gta6::script::ir::Width::Cells);
    wide.kind = crate::gta6::script::ir::Kind::Handle;
    head.vars.insert(released, wide);
    let found = handles(&body, &head, &names());
    assert_eq!(found.get(&released).map(String::as_str), Some("ped"));
    assert_eq!(
        found.get(&filled),
        None,
        "a pointer to an int writes an int"
    );
}

#[test]
fn an_address_handed_to_a_pointer_to_a_handle_names_no_parameter_and_no_cell_narrower_than_the_handle(
) {
    use crate::gta6::script::ir::{Kind, VarInfo, Width};
    use crate::gta6::script::{Context, Options, Pass, Project, Stats};
    let release = |var: Var| {
        let call = Expr::Call {
            callee: Callee::Native {
                namespace: Some("DEMO".to_owned()),
                name: "RELEASE_PED".to_owned(),
                hash: 0xA6,
                rva: 0,
            },
            args: vec![Expr::AddrOf { var, cell: 0 }],
            returns: Some(0),
        };
        tree::Stmt::Simple(Stmt::Eval(call))
    };
    let (p0, half) = (Var::Param(0), Var::Local(0));
    let mut head = head();
    head.params = 2;
    // A handle taken as two one-cell parameters, and a local of one cell.
    for var in [p0, Var::Param(1), half] {
        let mut info = VarInfo::new(Width::Cell);
        info.kind = Kind::I32;
        head.vars.insert(var, info);
    }
    let body = vec![release(p0), release(half)];
    let names = names();
    let found = handles(&body, &head, &names);
    assert_eq!(
        found.get(&p0),
        None,
        "a parameter holds what its callers pass"
    );
    assert_eq!(found.get(&half), None, "one cell of a two-cell handle");
    let options = Options::baseline()
        .with(Pass::RoleNames)
        .with(Pass::StatedRoles);
    let project = Project::default();
    let mut f = tree::Function { head, body };
    let cx = Context::new(&names, &project, options);
    super::super::run_in(&mut f, &cx, &mut Stats::default());
    let name = |var: Var| f.head.vars.get(&var).and_then(|info| info.name.clone());
    assert_eq!(name(p0), None);
    assert_eq!(name(half), None);
}
