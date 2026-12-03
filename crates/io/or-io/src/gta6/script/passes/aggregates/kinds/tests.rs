use super::*;
use crate::gta5::script::natives::{NativeDb, NativeName, NativeParam};
use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
use crate::gta6::script::ir::{Const, Returns, VarInfo};
use crate::gta6::script::{Level, Options};

const PROGRAM: u32 = 0x5566_7788;

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn set(n: u32, value: Expr) -> Stmt {
    Stmt::Assign {
        target: Var::Local(n),
        value,
    }
}

/// `&local_n`.
fn own(n: u32) -> Expr {
    Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    }
}

/// A call of the program's function at `at`, yielding `returns` cells.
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

/// A native no list names, yielding two cells.
fn engine() -> Expr {
    let callee = Callee::Native {
        namespace: None,
        name: "_0x00000000DEADBEEF".to_owned(),
        hash: 0xDEAD_BEEF,
        rva: 0,
    };
    Expr::Call {
        callee,
        args: Vec::new(),
        returns: Some(2),
    }
}

/// A function of one block whose locals of several cells are these, of these kinds.
fn function(wide: &[(u32, Kind)], stmts: Vec<Stmt>) -> Function {
    let mut vars = BTreeMap::new();
    for (n, kind) in wide {
        let mut info = VarInfo::new(Width::Cells);
        info.kind = kind.clone();
        vars.insert(Var::Local(*n), info);
    }
    let head = Head {
        value_types: Default::default(),
        program: PROGRAM,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 8,
        vars,
        incomplete: None,
    };
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    Function {
        head,
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

fn on() -> Options {
    Options::at(Level::Structured)
}

fn kinded(mut f: Function, project: &Project, options: Options) -> Function {
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    copied_kinds(&mut f, &cx, &mut Stats::default());
    f
}

fn kind_of(f: &Function, var: Var) -> Option<Kind> {
    f.head.vars.get(&var).map(|info| info.kind.clone())
}

const TWO: Kind = Kind::Aggregate(2);

#[test]
fn a_value_two_kinds_reach_or_a_way_in_no_kind_is_read_off_keeps_its_cells_alone() {
    let project = Project::default();
    let untouched = |wide: &[(u32, Kind)], body: Vec<Stmt>| {
        let f = function(wide, body);
        assert_eq!(kinded(f.clone(), &project, on()), f);
    };
    // Copied from a handle and from a vector.
    let wide = [(0, TWO), (2, Kind::Handle), (4, Kind::Vector)];
    untouched(&wide, vec![set(0, local(2)), set(0, local(4))]);
    // A copy of a handle whose address is handed to a function, which may write anything there.
    let wide = [(0, TWO), (2, Kind::Handle)];
    untouched(&wide, vec![set(0, local(2)), used(0x100, vec![own(0)])]);
    // Assigned a group of cells, or among other targets at once.
    let cells = Expr::Cells(vec![Expr::Const(Const::i32(1)), Expr::Const(Const::i32(2))]);
    untouched(&wide, vec![set(0, local(2)), set(0, cells)]);
    let many = Stmt::AssignMany {
        targets: vec![Var::Local(0), Var::Local(6)],
        values: vec![local(2), Expr::Const(Const::i32(0))],
    };
    untouched(&wide, vec![set(0, local(2)), many]);
    // A handle has two cells, not three.
    untouched(
        &[(0, Kind::Aggregate(3)), (4, Kind::Handle)],
        vec![set(0, local(4))],
    );
    // Zero alone says nothing of what the cells are.
    untouched(&[(0, TWO)], vec![set(0, Expr::ZeroSlots(2))]);

    // A parameter is of what its signature says, whatever it is handed.
    let handed = Stmt::Assign {
        target: Var::Param(0),
        value: local(2),
    };
    let mut f = function(&wide, vec![handed]);
    let mut info = VarInfo::new(Width::Cells);
    info.kind = TWO;
    f.head.vars.insert(Var::Param(0), info);
    assert_eq!(kinded(f.clone(), &project, on()), f);
}

/// A list's natives: `void WAVE_AT_FRIEND(Ped friend, int times)`, `void POINT_AT_SPOT(Vector3 spot)`, `Vehicle PICK_FRIEND()`.
fn listed() -> Names {
    let takes = |ty: &str, name: &str| NativeParam {
        ty: ty.to_owned(),
        name: name.to_owned(),
    };
    let native = |name: &str, params: Vec<NativeParam>, returns: &str| NativeName {
        namespace: Some("DEMO".to_owned()),
        name: name.to_owned(),
        params,
        returns: Some(returns.to_owned()),
    };
    let wave = native(
        "WAVE_AT_FRIEND",
        vec![takes("Ped", "friend"), takes("int", "times")],
        "void",
    );
    let point = native("POINT_AT_SPOT", vec![takes("Vector3", "spot")], "void");
    let pick = native("PICK_FRIEND", Vec::new(), "Vehicle");
    let natives = [(WAVE, wave), (POINT, point), (PICK, pick)];
    Names {
        natives: Some(NativeDb::from_names("a test's", natives)),
        ..Names::default()
    }
}

const WAVE: u64 = 0x7E57_0001;
const POINT: u64 = 0x7E57_0002;
const PICK: u64 = 0x7E57_0003;

/// A call of the native of hash `hash`.
fn native(hash: u64, args: Vec<Expr>, returns: u32) -> Expr {
    let callee = Callee::Native {
        namespace: Some("DEMO".to_owned()),
        name: format!("_0x{hash:016X}"),
        hash,
        rva: 0,
    };
    Expr::Call {
        callee,
        args,
        returns: Some(returns),
    }
}

fn int(n: i32) -> Expr {
    Expr::Const(Const::i32(n))
}

fn kinded_with(mut f: Function, names: &Names, options: Options) -> Function {
    let project = Project::default();
    let cx = Context::new(names, &project, options);
    copied_kinds(&mut f, &cx, &mut Stats::default());
    f
}

#[test]
fn a_value_handed_whole_to_a_native_a_list_says_takes_a_handle_or_a_vector_is_of_that_kind() {
    let names = listed();
    let body = || {
        vec![
            set(0, engine()),
            Stmt::Eval(native(WAVE, vec![local(0), int(3)], 0)),
            set(2, Expr::ZeroSlots(2)),
            Stmt::Eval(native(POINT, vec![local(2)], 0)),
        ]
    };
    let wide = [(0, TWO), (2, TWO)];
    let done = kinded_with(function(&wide, body()), &names, on());
    assert_eq!(kind_of(&done, Var::Local(0)), Some(Kind::Handle));
    assert_eq!(kind_of(&done, Var::Local(2)), Some(Kind::Vector));
    assert_eq!(done.cfg, function(&wide, body()).cfg);

    // With no list, or with either name off, nothing is given a kind.
    let f = function(&wide, body());
    assert_eq!(kinded_with(f.clone(), &Names::default(), on()), f);
    for off in [Pass::Kinds, Pass::Aggregates] {
        assert_eq!(kinded_with(f.clone(), &names, on().without(off)), f);
    }

    // A call that passes other cells than its list's parameters take says nothing of any.
    let more = vec![
        set(0, engine()),
        Stmt::Eval(native(WAVE, vec![local(0), int(3), int(4)], 0)),
    ];
    let f = function(&[(0, TWO)], more);
    assert_eq!(kinded_with(f.clone(), &names, on()), f);

    // Handed to a handle and to a vector: neither.
    let both = vec![
        Stmt::Eval(native(WAVE, vec![local(0), int(3)], 0)),
        Stmt::Eval(native(POINT, vec![local(0)], 0)),
    ];
    let f = function(&[(0, TWO)], both);
    assert_eq!(kinded_with(f.clone(), &names, on()), f);
}

#[test]
fn virtual_slot_results_and_parameters_type_copied_aggregates() {
    use crate::gta6::script::ir::{FunctionKey, TypeKey};
    use crate::gta6::script::project::{Param, TypeFacts};

    let owner = TypeKey(0xAA);
    let slot_fn = FunctionKey::new(7, 0x500);
    let mut project = Project::default();
    let mut facts = TypeFacts::default();
    facts.slots.insert(3, slot_fn);
    project.types.insert(owner, facts);
    project.slot_results.insert(slot_fn, Kind::Handle);
    project.slot_params.insert(
        slot_fn,
        vec![
            Param {
                kind: Kind::Unknown,
                cells: 1,
            },
            Param {
                kind: Kind::Vector,
                cells: 2,
            },
        ],
    );

    let vcall = Expr::Call {
        callee: Callee::Virtual {
            class: owner.to_string(),
            method: "Method_3".to_owned(),
            ty: owner.to_string(),
            slot: 3,
        },
        args: vec![Expr::Var(Var::Param(0)), local(2)],
        returns: Some(2),
    };
    let mut f = function(&[(0, TWO), (2, TWO)], vec![set(0, vcall)]);
    let names = Names::default();
    let cx = Context::new(&names, &project, on());
    copied_kinds(&mut f, &cx, &mut Stats::default());

    assert_eq!(kind_of(&f, Var::Local(0)), Some(Kind::Handle));
    assert_eq!(kind_of(&f, Var::Local(2)), Some(Kind::Vector));
}
