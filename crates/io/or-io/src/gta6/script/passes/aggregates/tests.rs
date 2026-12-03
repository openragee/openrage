use super::*;
use crate::gta5::script::natives::{NativeDb, NativeName, NativeParam};
use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
use crate::gta6::script::class::Role;
use crate::gta6::script::exec;
use crate::gta6::script::ir::{Const, Returns, Scalar};
use crate::gta6::script::project::{FieldFacts, Member, Param, Signature, TypeFacts};
use crate::gta6::script::{print, reparse, Level, Names, Options};

const PROGRAM: u32 = 0x1122_3344;
/// The function every test groups.
const AT: u32 = 0x40;

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn cell(of: Expr, index: u32) -> Expr {
    Expr::Cell {
        base: Box::new(of),
        index,
    }
}

fn set(target: Var, value: Expr) -> Stmt {
    Stmt::Assign { target, value }
}

/// `&local_n`.
fn address(n: u32) -> Expr {
    Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    }
}

/// A call of the program's function at `at`.
fn call(at: u32, args: Vec<Expr>, returns: Option<u32>) -> Expr {
    let callee = Callee::Local {
        at,
        name: format!("func_{at:06X}"),
    };
    Expr::Call {
        callee,
        args,
        returns,
    }
}

fn used(at: u32, args: Vec<Expr>) -> Stmt {
    Stmt::Eval(call(at, args, Some(0)))
}

/// A function of one block, `params` parameter cells and eight locals.
fn function(params: u32, stmts: Vec<Stmt>, term: Terminator) -> Function {
    let head = Head {
        value_types: Default::default(),
        program: PROGRAM,
        at: AT,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params,
        locals: 8,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    let block = Block {
        at: None,
        stmts,
        term,
    };
    Function {
        head,
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

/// A signature of parameters of these cells and kinds.
fn takes(params: &[(u32, Kind)]) -> Signature {
    let params = params.iter().map(|(cells, kind)| Param {
        kind: kind.clone(),
        cells: *cells,
    });
    Signature {
        params: params.collect(),
        ..Signature::default()
    }
}

/// A project that has `signature` for the function at `at`.
fn knowing(at: u32, signature: Signature) -> Project {
    let mut project = Project::default();
    project
        .signatures
        .insert(FunctionKey::new(PROGRAM, at), signature);
    project
}

fn on() -> Options {
    Options::at(Level::Structured)
}

fn grouped(mut f: Function, project: &Project, options: Options) -> Function {
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    run(&mut f, &cx, &mut Stats::default());
    f
}

fn shape(f: &Function, var: Var) -> Option<(Width, Kind)> {
    let info = f.head.vars.get(&var);
    info.map(|info| (info.width, info.kind.clone()))
}

#[test]
fn a_run_with_a_cell_assigned_alone_or_a_load_across_its_end_stays_cells() {
    let project = knowing(
        AT,
        takes(&[(1, Kind::Unknown), (2, Kind::Vector), (1, Kind::Unknown)]),
    );
    let passed = || used(0x100, vec![param(1), param(2)]);

    let assigned = vec![passed(), set(Var::Param(2), int(0))];
    let f = function(4, assigned, Terminator::Return(None));
    assert_eq!(grouped(f.clone(), &project, on()), f);

    // Sixteen bytes from the run's second cell reach the parameter after it.
    let across = Expr::LoadBytes {
        addr: Box::new(Expr::AddrOf {
            var: Var::Param(2),
            cell: 0,
        }),
        offset: 0,
        bytes: 16,
    };
    let crossed = vec![passed(), set(Var::Local(0), across)];
    let f = function(4, crossed, Terminator::Return(None));
    assert_eq!(grouped(f.clone(), &project, on()), f);

    // Neither there, the run is made.
    let f = function(4, vec![passed()], Terminator::Return(None));
    let done = grouped(f, &project, on());
    assert_eq!(done.cfg.blocks[0].stmts, [used(0x100, vec![param(1)])]);
}

#[test]
fn a_run_inside_another_is_a_part_of_it_and_two_that_cross_are_neither() {
    let mut project = knowing(0x200, takes(&[(3, Kind::Unknown)]));
    let pair = FunctionKey::new(PROGRAM, 0x300);
    project
        .signatures
        .insert(pair, takes(&[(2, Kind::Unknown)]));
    let three = || used(0x200, vec![local(4), local(5), local(6)]);

    let inside = vec![three(), used(0x300, vec![local(5), local(6)])];
    let done = grouped(
        function(1, inside, Terminator::Return(None)),
        &project,
        on(),
    );
    let parts = vec![cell(local(4), 1), cell(local(4), 2)];
    assert_eq!(
        done.cfg.blocks[0].stmts,
        [used(0x200, vec![local(4)]), used(0x300, parts)]
    );

    let crossing = vec![three(), used(0x300, vec![local(6), local(7)])];
    let f = function(1, crossing, Terminator::Return(None));
    assert_eq!(grouped(f.clone(), &project, on()), f);
}

/// `extract_bytes(value, offset, bytes)`.
fn extract(value: Expr, offset: u32, bytes: u32) -> Expr {
    Expr::ExtractBytes {
        value: Box::new(value),
        offset,
        bytes,
    }
}

/// `zero_bytes(&local_n, bytes);`.
fn clear(n: u32, bytes: u32) -> Stmt {
    Stmt::ZeroBytes {
        addr: address(n),
        bytes,
    }
}

fn leaves() -> Terminator {
    Terminator::Return(None)
}

#[test]
fn an_address_a_whole_write_takes_away_exposes_nothing() {
    // The one address of the local is under the bytes cleared, which become an assignment.
    let group = Expr::Cells(vec![local(4), local(5)]);
    let body = vec![clear(4, 16), set(Var::Local(0), extract(group, 8, 4))];
    let made = grouped(function(1, body, leaves()), Project::empty(), on());
    assert_eq!(
        made.cfg.blocks[0].stmts,
        [
            set(Var::Local(4), Expr::ZeroSlots(2)),
            set(Var::Local(0), extract(local(4), 8, 4)),
        ]
    );
}

#[test]
fn bytes_of_a_parameter_of_several_cells_are_loaded_only_below_an_address_already_taken() {
    let project = knowing(AT, takes(&[(1, Kind::Unknown), (3, Kind::Unknown)]));
    let body = |before: Option<Stmt>| {
        let group = Expr::Cells(vec![param(1), param(2), param(3)]);
        let mut stmts: Vec<Stmt> = before.into_iter().collect();
        stmts.push(used(0x100, vec![extract(group, 17, 1)]));
        stmts
    };
    let of_param = |n: u32| Expr::AddrOf {
        var: Var::Param(n),
        cell: 0,
    };
    let handed = || used(0x300, vec![of_param(0)]);

    let made = grouped(function(4, body(Some(handed())), leaves()), &project, on());
    let field = Expr::Load {
        ty: Scalar::U8,
        addr: Box::new(of_param(1)),
        offset: 17,
    };
    assert_eq!(
        made.cfg.blocks[0].stmts,
        [handed(), used(0x100, vec![field])]
    );

    let made = grouped(function(4, body(None), leaves()), &project, on());
    let bytes = extract(param(1), 17, 1);
    assert_eq!(made.cfg.blocks[0].stmts, [used(0x100, vec![bytes])]);
}

#[test]
fn what_the_code_suggests_gives_way_to_what_something_states() {
    // Sixteen bytes cleared state two cells; a group of three from the same local only suggests three.
    let three = || Expr::Cells(vec![local(4), local(5), local(6)]);
    let body = vec![clear(4, 16), used(0x100, vec![three()])];
    let made = grouped(function(1, body, leaves()), Project::empty(), on());
    let parts = Expr::Cells(vec![local(4), local(6)]);
    assert_eq!(
        made.cfg.blocks[0].stmts,
        [
            set(Var::Local(4), Expr::ZeroSlots(2)),
            used(0x100, vec![parts])
        ]
    );

    // Of two groups from one local the longer is the value, and the shorter is cells of it.
    let two = Expr::Cells(vec![local(4), local(5)]);
    let body = vec![used(0x100, vec![two]), used(0x100, vec![three()])];
    let made = grouped(function(1, body, leaves()), Project::empty(), on());
    let first_two = Expr::Cells(vec![cell(local(4), 0), cell(local(4), 1)]);
    assert_eq!(
        made.cfg.blocks[0].stmts,
        [used(0x100, vec![first_two]), used(0x100, vec![local(4)])]
    );
    assert_eq!(
        shape(&made, Var::Local(4)),
        Some((Width::Cells, Kind::Aggregate(3)))
    );
}

#[test]
fn a_local_addressed_past_its_first_cell_is_widened_to_a_multi_cell_aggregate() {
    use crate::gta6::script::ir::StoreKind;
    let addr = Expr::AddrOf {
        var: Var::Local(4),
        cell: 0,
    };
    let body = vec![
        Stmt::Store {
            kind: StoreKind::I32,
            addr: addr.clone(),
            offset: 0,
            value: Expr::Const(Const::i32(1)),
        },
        Stmt::Store {
            kind: StoreKind::I32,
            addr,
            offset: 8,
            value: Expr::Const(Const::i32(2)),
        },
    ];
    let made = grouped(function(1, body, leaves()), Project::empty(), on());
    assert_eq!(
        shape(&made, Var::Local(4)),
        Some((Width::Cells, Kind::Aggregate(2)))
    );
}

#[test]
fn parameters_passed_to_multi_cell_callees_natives_and_groups_coalesce_and_agree() {
    const WAVE: u64 = 0x7E57_1001;
    let wave_native = NativeName {
        namespace: Some("DEMO".to_owned()),
        name: "WAVE_AT_PED".to_owned(),
        params: vec![
            NativeParam {
                ty: "Ped".to_owned(),
                name: "ped".to_owned(),
            },
            NativeParam {
                ty: "int".to_owned(),
                name: "times".to_owned(),
            },
        ],
        returns: Some("void".to_owned()),
    };
    let names = Names {
        natives: Some(NativeDb::from_names("test", [(WAVE, wave_native)])),
        ..Names::default()
    };
    let native_call = Expr::Call {
        callee: Callee::Native {
            namespace: Some("DEMO".to_owned()),
            name: "_0x000000007E571001".to_owned(),
            hash: WAVE,
            rva: 0,
        },
        args: vec![param(0), param(1), param(2)],
        returns: Some(0),
    };
    let before = function(3, vec![Stmt::Eval(native_call)], leaves());
    let project = Project::default();

    // With NativeTypes off, native signatures are not consulted.
    let no_native = Options::at(Level::Source).without(Pass::NativeTypes);
    let mut untouched = before.clone();
    run(
        &mut untouched,
        &Context::new(&names, &project, no_native),
        &mut Stats::default(),
    );
    assert_eq!(shape(&untouched, Var::Param(0)), None);

    // With NativeTypes on, `(p0, p1)` coalesces into a single 2-cell Handle parameter.
    let opts = Options::at(Level::Source);
    let mut after = before.clone();
    let cx = Context::new(&names, &project, opts);
    run(&mut after, &cx, &mut Stats::default());
    assert_eq!(
        shape(&after, Var::Param(0)),
        Some((Width::Cells, Kind::Handle))
    );
    assert!(!after.head.vars.contains_key(&Var::Param(1)));
    assert!(
        !exec::agree(&before, &after, exec::Limits::DEFAULT, &project)
            .expect("coalesced param agrees under oracle")
            .skipped
    );

    // Printing and reparsing agree, and the printed signature takes two C# parameters instead of three.
    let tree_fn = cfg::flat(after);
    let mut text = String::new();
    print::function_in(&mut text, &tree_fn, &cx);
    reparse::agrees_source_named(&tree_fn, &text, opts, &project, &names)
        .unwrap_or_else(|why| panic!("{why} in {text}"));
    assert!(!text.contains("p1"), "p1 should be coalesced away:\n{text}");
}

#[test]
fn parameters_in_cells_group_or_copied_to_multi_cell_local_or_stored_to_wide_field_coalesce() {
    // 1. `Expr::Cells([p1, p2])` coalesces `p1..p2`, even without a project signature.
    let group = Expr::Cells(vec![param(1), param(2)]);
    let before = function(3, vec![used(0x100, vec![group])], leaves());
    let after = grouped(before.clone(), Project::empty(), on());
    assert_eq!(
        shape(&after, Var::Param(1)),
        Some((Width::Cells, Kind::Aggregate(2)))
    );
    assert_eq!(after.cfg.blocks[0].stmts, [used(0x100, vec![param(1)])]);
    assert!(
        !exec::agree(&before, &after, exec::Limits::DEFAULT, Project::empty())
            .expect("cells param agrees")
            .skipped
    );

    // 2. Copying `(p0, p1)` into a multi-cell local run coalesces `(p0, p1)` too,
    //    while copying into unrelated single-cell locals leaves `(p0, p1)` separate.
    let project = knowing(0x200, takes(&[(2, Kind::Handle)]));
    let copied_wide = vec![
        set(Var::Local(0), param(0)),
        set(Var::Local(1), param(1)),
        used(0x200, vec![local(0), local(1)]),
    ];
    let after_copy = grouped(function(2, copied_wide, leaves()), &project, on());
    assert_eq!(
        shape(&after_copy, Var::Param(0)),
        Some((Width::Cells, Kind::Handle))
    );
    assert_eq!(
        shape(&after_copy, Var::Local(0)),
        Some((Width::Cells, Kind::Handle))
    );

    let copied_plain = vec![
        set(Var::Local(0), param(0)),
        set(Var::Local(1), param(1)),
        used(0x300, vec![local(0)]),
        used(0x300, vec![local(1)]),
    ];
    let plain = grouped(function(2, copied_plain, leaves()), Project::empty(), on());
    assert_eq!(shape(&plain, Var::Param(0)), None);

    // 3. Storing `(p1, p2)` into a 16-byte field of `this` coalesces `(p1, p2)`,
    //    and never coalesces `Param(0)` (`this`) of an instance method.
    let owner = TypeKey(0xCAFE);
    let mut field_project = Project::default();
    field_project.members.insert(
        FunctionKey::new(PROGRAM, AT),
        Member {
            owner,
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );
    field_project.fields.insert(
        owner,
        vec![FieldFacts {
            offset: 0x20,
            bytes: 16,
            kind: Kind::Handle,
        }],
    );
    let stores = vec![
        Stmt::Store {
            kind: StoreKind::U64,
            addr: param(0),
            offset: 0x20,
            value: param(1),
        },
        Stmt::Store {
            kind: StoreKind::U64,
            addr: param(0),
            offset: 0x28,
            value: param(2),
        },
    ];
    let after_store = grouped(function(3, stores, leaves()), &field_project, on());
    assert_eq!(
        shape(&after_store, Var::Param(1)),
        Some((Width::Cells, Kind::Handle))
    );

    // Instance method receiver `p0` is never coalesced with `p1`.
    let bad_receiver = function(
        2,
        vec![used(0x100, vec![Expr::Cells(vec![param(0), param(1)])])],
        leaves(),
    );
    let kept = grouped(bad_receiver, &field_project, on());
    assert_eq!(shape(&kept, Var::Param(0)), None);
}

#[test]
fn virtual_override_inherits_base_multi_cell_param_unless_later_cell_is_typed() {
    let base_ty = TypeKey(0x1001);
    let derived_ty = TypeKey(0x1002);
    let base_fn = FunctionKey::new(PROGRAM, 0x200);
    let derived_fn = FunctionKey::new(PROGRAM, AT);

    let mut project = Project::default();
    let mut base_facts = TypeFacts::default();
    base_facts.slots.insert(4, base_fn);
    let mut derived_facts = TypeFacts {
        base: Some(base_ty),
        ..TypeFacts::default()
    };
    derived_facts.slots.insert(4, derived_fn);
    project.types.insert(base_ty, base_facts);
    project.types.insert(derived_ty, derived_facts);
    project.members.insert(
        derived_fn,
        Member {
            owner: derived_ty,
            role: Role::Method,
            is_static: false,
            slot: Some(4),
        },
    );
    project
        .signatures
        .insert(base_fn, takes(&[(1, Kind::Unknown), (2, Kind::Handle)]));

    // Derived body only reads `p1` alone, yet inherits the 2-cell Handle parameter from base.
    let f = function(3, vec![used(0x300, vec![param(1)])], leaves());
    let done = grouped(f.clone(), &project, on());
    assert_eq!(
        shape(&done, Var::Param(1)),
        Some((Width::Cells, Kind::Handle))
    );

    // If derived's own signature types `p2` as a known 1-cell kind, `types` would re-insert `p2`,
    // so coalescing is skipped to avoid emitting both `Handle p1` and `int p2`.
    let mut blocked = project.clone();
    blocked.signatures.insert(
        derived_fn,
        takes(&[(1, Kind::Unknown), (1, Kind::Unknown), (1, Kind::I32)]),
    );
    let skipped = grouped(f, &blocked, on());
    assert_eq!(shape(&skipped, Var::Param(1)), None);
}

#[test]
fn virtual_override_and_overridden_base_do_not_diverge_on_local_multi_cell_params() {
    let base_ty = TypeKey(0x2001);
    let derived_ty = TypeKey(0x2002);
    let base_fn = FunctionKey::new(PROGRAM, 0x200);
    let derived_fn = FunctionKey::new(PROGRAM, AT);

    let mut project = Project::default();
    let mut base_facts = TypeFacts::default();
    base_facts.slots.insert(6, base_fn);
    let mut derived_facts = TypeFacts {
        base: Some(base_ty),
        ..TypeFacts::default()
    };
    derived_facts.slots.insert(6, derived_fn);
    project.types.insert(base_ty, base_facts);
    project.types.insert(derived_ty, derived_facts);
    project.members.insert(
        base_fn,
        Member {
            owner: base_ty,
            role: Role::Method,
            is_static: false,
            slot: Some(6),
        },
    );
    project.members.insert(
        derived_fn,
        Member {
            owner: derived_ty,
            role: Role::Method,
            is_static: false,
            slot: Some(6),
        },
    );
    // Base has a settled signature with 3 separate 1-cell parameters (after `this`).
    project.signatures.insert(
        base_fn,
        takes(&[
            (1, Kind::Unknown),
            (1, Kind::Unknown),
            (1, Kind::Unknown),
            (1, Kind::Unknown),
        ]),
    );
    // Even if derived's own signature or body groups `(p1, p2, p3)` into `Cells(3)`, it must
    // stay `(Cell, Cell, Cell)` so `override` matches `base` (`CS0115`).
    project.signatures.insert(
        derived_fn,
        takes(&[(1, Kind::Unknown), (3, Kind::Aggregate(3))]),
    );

    let derived_body = vec![used(
        0x300,
        vec![Expr::Cells(vec![param(1), param(2), param(3)])],
    )];
    let derived_done = grouped(function(4, derived_body.clone(), leaves()), &project, on());
    assert_eq!(shape(&derived_done, Var::Param(1)), None);

    // Likewise, the overridden base must not coalesce `(p1, p2, p3)` from local body evidence alone.
    let mut base_f = function(4, derived_body, leaves());
    base_f.head.at = 0x200;
    let base_done = grouped(base_f, &project, on());
    assert_eq!(shape(&base_done, Var::Param(1)), None);
}
