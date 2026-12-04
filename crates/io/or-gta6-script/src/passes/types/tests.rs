use super::*;
use crate::cfg::{Block, Cfg, Function};
use crate::ir::VmType;
use crate::listing::Listing;
use crate::project::{FieldFacts, Param};
use crate::sample;
use crate::Options;
use or_io::gta5::script::natives::{NativeDb, NativeName, NativeParam};
use std::collections::BTreeMap;

fn local(n: u32) -> Expr {
    Expr::Var(Var::Local(n))
}

fn param(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn int(value: i32) -> Expr {
    Expr::Const(Const::i32(value))
}

fn cast(to: Scalar, e: Expr) -> Expr {
    Expr::cast(to, e)
}

fn as_i32(e: Expr) -> Expr {
    cast(Scalar::I32, e)
}

fn as_u32(e: Expr) -> Expr {
    cast(Scalar::U32, e)
}

fn as_f32(e: Expr) -> Expr {
    cast(Scalar::F32, e)
}

/// `l op r` as a listing's reader types it, from the casts on its operands.
fn listed(op: BinOp, l: Expr, r: Expr) -> Expr {
    Expr::binary(op, l, r)
}

/// `l op r` working at `kind`, whatever its operands say of themselves.
fn at(kind: Kind, op: BinOp, l: Expr, r: Expr) -> Expr {
    Expr::Binary {
        op,
        at: kind,
        l: Box::new(l),
        r: Box::new(r),
    }
}

fn not(e: Expr) -> Expr {
    Expr::Unary {
        op: UnOp::Not,
        e: Box::new(e),
    }
}

fn set(n: u32, value: Expr) -> Stmt {
    Stmt::Assign {
        target: Var::Local(n),
        value,
    }
}

fn load(ty: Scalar, addr: Expr, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(addr),
        offset,
    }
}

fn store(kind: StoreKind, addr: Expr, offset: u32, value: Expr) -> Stmt {
    Stmt::Store {
        kind,
        addr,
        offset,
        value,
    }
}

/// `Vm.Address(locals, n)`.
fn address(n: u32) -> Expr {
    Expr::AddrOf {
        var: Var::Local(n),
        cell: 0,
    }
}

/// A call to a function of the program, of which nothing is known.
fn call(args: Vec<Expr>) -> Expr {
    let callee = Callee::Local {
        at: 0x100,
        name: "func_000100".to_owned(),
    };
    Expr::Call {
        callee,
        args,
        returns: None,
    }
}

fn used(args: Vec<Expr>) -> Stmt {
    Stmt::Eval(call(args))
}

/// A function of one block that holds `stmts`.
fn function(stmts: Vec<Stmt>) -> Function {
    let head = Head {
        value_types: Default::default(),
        program: 0x1122_3344,
        at: 0,
        name: "func_000000".to_owned(),
        returns: Returns::Void,
        params: 4,
        locals: 8,
        vars: BTreeMap::new(),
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

fn typed_function(stmts: Vec<Stmt>, names: &Names) -> Function {
    let mut f = function(stmts);
    run(&mut f, names, &mut Stats::default());
    f
}

/// The statements the pass makes of `stmts`, no names list given.
fn typed(stmts: Vec<Stmt>) -> Vec<Stmt> {
    let mut f = typed_function(stmts, &Names::default());
    f.cfg.blocks.remove(0).stmts
}

fn kind_of(f: &Function, var: Var) -> Kind {
    f.head
        .vars
        .get(&var)
        .map_or(Kind::Unknown, |info| info.kind.clone())
}

#[test]
fn evidence_joins_to_the_wider_integer_and_disagreement_to_no_kind() {
    let is = Lat::Is;
    assert_eq!(is(Kind::Bool).join(&is(Kind::I32)), is(Kind::I32));
    assert_eq!(is(Kind::I32).join(&is(Kind::U8)), is(Kind::I32));
    assert_eq!(Lat::Int32.join(&is(Kind::U32)), is(Kind::U32));
    assert_eq!(Lat::None.join(&is(Kind::F32)), is(Kind::F32));
    assert_eq!(is(Kind::I32).join(&is(Kind::U32)), Lat::Conflict);
    assert_eq!(Lat::Int32.join(&is(Kind::F32)), Lat::Conflict);
    assert_eq!(is(Kind::I8).join(&is(Kind::U32)), Lat::Conflict);
    assert_eq!(Lat::Conflict.join(&Lat::None), Lat::Conflict);
    let object = || is(Kind::Object("type_00000000000000AA".to_owned()));
    assert_eq!(is(Kind::Pointer).join(&object()), object());
    assert_eq!(Lat::Conflict.kind(), Kind::Unknown);
    assert_eq!(Lat::Int32.kind(), Kind::I32);
}

#[test]
fn a_variable_ordered_under_both_signs_has_no_kind_and_keeps_its_casts() {
    let f = typed_function(
        vec![
            set(2, listed(BinOp::Lt, as_i32(local(0)), as_i32(param(0)))),
            set(3, listed(BinOp::Lt, as_u32(local(0)), as_u32(param(1)))),
        ],
        &Names::default(),
    );
    assert_eq!(
        f.cfg.blocks[0].stmts,
        [
            set(2, at(Kind::I32, BinOp::Lt, as_i32(local(0)), param(0))),
            set(3, at(Kind::U32, BinOp::Lt, as_u32(local(0)), param(1))),
        ]
    );
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Unknown);
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::U32);
}

#[test]
fn a_variable_that_may_be_written_through_its_address_keeps_its_cast() {
    let stmts = vec![
        set(0, listed(BinOp::Add, as_i32(param(0)), as_i32(param(1)))),
        used(vec![address(0)]),
        set(1, as_i32(local(0))),
    ];
    assert_eq!(
        typed(stmts),
        [
            set(0, at(Kind::I32, BinOp::Add, param(0), param(1))),
            used(vec![address(0)]),
            set(1, as_i32(local(0))),
        ]
    );
}

#[test]
fn a_cast_under_a_cast_no_wider_goes_and_a_narrowing_one_stays() {
    let out = typed(vec![
        set(0, as_f32(as_i32(param(0)))),
        set(1, as_i32(cast(Scalar::U8, param(1)))),
    ]);
    assert_eq!(
        out,
        [set(0, as_f32(param(0))), set(1, cast(Scalar::U8, param(1))),]
    );
}

#[test]
fn a_negated_ordering_of_floats_keeps_its_negation() {
    let less = listed(BinOp::Lt, as_f32(param(0)), as_f32(param(1)));
    let out = typed(vec![set(0, listed(BinOp::Eq, as_u32(less), int(0)))]);
    // `!(a < b)` holds for a NaN, which `a >= b` does not.
    assert_eq!(
        out,
        [set(0, not(at(Kind::F32, BinOp::Lt, param(0), param(1))))]
    );
}

#[test]
fn a_write_narrower_than_a_read_of_the_local_stays_a_write_through_its_address() {
    let stmts = vec![
        store(StoreKind::I32, address(3), 0, int(7)),
        used(vec![local(3)]),
        Stmt::ZeroBytes {
            addr: address(5),
            bytes: 4,
        },
        used(vec![local(5)]),
    ];
    // Four bytes written and eight read: an assignment would clear what the store leaves.
    assert_eq!(typed(stmts.clone()), stmts);
}

#[test]
fn an_address_that_leaves_the_function_keeps_every_access_through_it() {
    let stmts = vec![
        used(vec![address(3)]),
        store(StoreKind::U64, address(3), 0, int(7)),
        set(0, load(Scalar::I32, address(3), 0)),
    ];
    assert_eq!(typed(stmts.clone()), stmts);
}

/// A list that names `void WATCH(Ped ped, BOOL now)` and `Player GET_PLAYER()`.
fn handle_natives() -> Names {
    let takes = |ty: &str, name: &str| NativeParam {
        ty: ty.to_owned(),
        name: name.to_owned(),
    };
    let watch = NativeName {
        namespace: Some("DEMO".to_owned()),
        name: "WATCH".to_owned(),
        params: vec![takes("Ped", "ped"), takes("BOOL", "now")],
        returns: Some("void".to_owned()),
    };
    let player = NativeName {
        namespace: Some("DEMO".to_owned()),
        name: "GET_PLAYER".to_owned(),
        params: Vec::new(),
        returns: Some("Player".to_owned()),
    };
    Names {
        natives: Some(NativeDb::from_names(
            "a test's",
            [(0xB2, watch), (0xC3, player)],
        )),
        ..Names::default()
    }
}

fn demo_native(hash: u64, args: Vec<Expr>, returns: u32) -> Expr {
    let callee = Callee::Native {
        namespace: Some("DEMO".to_owned()),
        name: "DEMO".to_owned(),
        hash,
        rva: 0x0102_0304,
    };
    Expr::Call {
        callee,
        args,
        returns: Some(returns),
    }
}

#[test]
fn a_handle_handed_whole_leaves_the_parameters_after_it_read_by_the_list() {
    let watch = |args: Vec<Expr>| Stmt::Eval(demo_native(0xB2, args, 0));
    let truth = |value: bool| Expr::Const(Const::bool(value));
    let calls = || {
        vec![
            watch(vec![Expr::GuidEmpty, int(1)]),
            watch(vec![param(0), param(1), int(0)]),
            // The cells of the handle and no more: the list fits no call of other cells.
            watch(vec![Expr::GuidEmpty, int(1), int(1)]),
        ]
    };
    let names = handle_natives();
    let mut f = function(calls());
    let options = Options::baseline().with(Pass::NativeTypes);
    run_in(
        &mut f,
        &Context::new(&names, Project::empty(), options),
        &mut Stats::default(),
    );
    assert_eq!(
        f.cfg.blocks[0].stmts,
        [
            watch(vec![Expr::GuidEmpty, truth(true)]),
            watch(vec![param(0), param(1), truth(false)]),
            watch(vec![Expr::GuidEmpty, int(1), int(1)]),
        ]
    );
    // With `native-types` off the list reads a call one cell an argument, as it always did.
    let f = typed_function(calls(), &names);
    assert_eq!(
        f.cfg.blocks[0].stmts,
        [
            watch(vec![Expr::GuidEmpty, int(1)]),
            watch(vec![param(0), param(1), truth(false)]),
            watch(vec![Expr::GuidEmpty, int(1), int(1)]),
        ]
    );
}

#[test]
fn an_argument_of_cells_its_form_does_not_say_is_read_only_where_the_cells_left_say_them() {
    use crate::names::NativeSignature;
    let signature = |types: &[&str]| {
        let params = (types.iter())
            .map(|ty| NativeParam {
                ty: (*ty).to_owned(),
                name: "p0".to_owned(),
            })
            .collect();
        let native = NativeName {
            namespace: None,
            name: "DEMO".to_owned(),
            params,
            returns: Some("void".to_owned()),
        };
        NativeSignature::of(&native).expect("a typed signature")
    };
    let both = signature(&["Vector3", "int", "Vector3"]);
    let wide: HashSet<Var> = [Var::Local(8), Var::Local(9)].into_iter().collect();
    let read = |sig: &NativeSignature, args: &[Expr]| {
        kinds::native_args(sig, args, |arg| arg_cells(arg, &wide), true)
    };
    let int = Lat::Is(Kind::I32);
    // ⚠ Three cells facing a vector of two: each argument after them is a cell off its parameter.
    let three = Expr::Cells(vec![local(0), local(1), local(2)]);
    let one = || Expr::Cells(vec![local(4)]);
    assert_eq!(read(&both, &[three, local(3), one()]), None);
    // A variable of several cells is as many as the cells the others leave: three here.
    assert_eq!(read(&both, &[local(9), local(3), one()]), None);
    let first = signature(&["Vector3", "int"]);
    assert_eq!(
        read(&first, &[local(9), local(3)]),
        Some(vec![Lat::None, int.clone()])
    );
    // Two of several cells each, which the four cells left say are two each.
    assert_eq!(
        read(&both, &[local(9), local(3), local(8)]),
        Some(vec![Lat::None, int, Lat::None])
    );
}

#[test]
fn a_handle_a_list_states_of_one_cell_is_an_int_where_native_types_is_on() {
    let stmts = vec![set(0, demo_native(0xC3, Vec::new(), 1))];
    let names = handle_natives();
    let mut off = function(stmts.clone());
    run(&mut off, &names, &mut Stats::default());
    assert_eq!(kind_of(&off, Var::Local(0)), Kind::Unknown);
    let mut on = function(stmts);
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::NativeTypes);
    let cx = Context::new(&names, Project::empty(), options);
    run_in(&mut on, &cx, &mut Stats::default());
    assert_eq!(kind_of(&on, Var::Local(0)), Kind::I32);
}

#[test]
fn an_expression_nested_too_deep_leaves_its_function_as_it_was() {
    let mut deep = as_i32(param(0));
    for _ in 0..MAX_DEPTH + 8 {
        deep = Expr::Truth(Box::new(deep));
    }
    // The second statement would fold to a constant had the pass gone on.
    let stmts = vec![set(0, deep), set(1, as_i32(int(5)))];
    assert_eq!(typed(stmts.clone()), stmts);
}

#[test]
fn the_sample_listing_types_with_every_statement_kept() {
    let listing = Listing::open(sample::LISTING).expect("the sample opens");
    let mut functions = Vec::new();
    for (f, statements) in listing.functions().zip(sample::STATEMENTS) {
        let f = f.expect("the function reads");
        let mut lowered = cfg::lower(f).expect("the function lowers");
        if lowered.head.incomplete.is_none() {
            run(&mut lowered, &Names::default(), &mut Stats::default());
        }
        assert_eq!(lowered.cfg.statements(), statements);
        functions.push(lowered);
    }
    assert_eq!(functions.len(), sample::STATEMENTS.len());

    // `func_000200` counts `local_0` up to 10 and switches on what a native yields, less one.
    let counter = &functions[2];
    let result = Var::Value {
        at: 0x204,
        index: 0,
    };
    let test = at(Kind::I32, BinOp::Ge, local(0), int(10));
    let switched = at(Kind::I32, BinOp::Sub, Expr::Var(result), int(1));
    let terms = || counter.cfg.blocks.iter().map(|block| &block.term);
    assert!(
        terms().any(|term| matches!(term, Terminator::Branch { cond, .. } if *cond == test)),
        "{:?}",
        counter.cfg
    );
    assert!(
        terms().any(|term| matches!(term, Terminator::Switch { value, .. } if *value == switched)),
        "{:?}",
        counter.cfg
    );
    assert_eq!(kind_of(counter, Var::Local(0)), Kind::I32);
    assert_eq!(kind_of(counter, result), Kind::I32);
}

/// The names a listing gives three types.
const THING: &str = "type_00000000000000AA";
const OTHER: &str = "type_00000000000000BB";

/// `new T()`.
fn made(name: &str) -> Expr {
    Expr::NewObject(VmType {
        name: name.to_owned(),
        byte_size: 32,
        id: 7,
        flags: 0,
    })
}

fn object(name: &str) -> Kind {
    Kind::Object(name.to_owned())
}

/// A context with `kinds` and `signs` on over `project`.
fn kinded<'a>(names: &'a Names, project: &'a Project) -> Context<'a> {
    let options = Options::baseline().with(Pass::Kinds).with(Pass::Signs);
    Context::new(names, project, options)
}

/// A function of one block that holds `stmts`, typed with `kinds` and `signs` on and `project` at hand.
fn typed_in(stmts: Vec<Stmt>, project: &Project) -> Function {
    let mut f = function(stmts);
    let names = Names::default();
    run_in(&mut f, &kinded(&names, project), &mut Stats::default());
    f
}

/// A project in which an object of `THING` holds a float at 0x10 and a reference to an `OTHER` at 0x18.
fn laid_out() -> Project {
    let field = |offset: u32, bytes: u32, kind: Kind| FieldFacts {
        offset,
        bytes,
        kind,
    };
    let fields = vec![field(0x10, 4, Kind::F32), field(0x18, 8, object(OTHER))];
    let mut project = Project::default();
    project.fields.insert(TypeKey(0xAA), fields);
    project
}

#[test]
fn layout_evidence_that_undoes_the_kind_it_rests_on_is_not_taken() {
    // The field's `OTHER`, copied back into the base, would leave the base of no one type.
    let f = typed_in(
        vec![
            set(0, made(THING)),
            set(1, load(Scalar::U64, local(0), 0x18)),
            set(0, local(1)),
        ],
        &laid_out(),
    );
    assert_eq!(kind_of(&f, Var::Local(0)), object(THING));
    // What the copy alone says, as with no layout at hand.
    assert_eq!(kind_of(&f, Var::Local(1)), object(THING));
}

#[test]
fn a_number_read_past_its_kind_and_not_proved_widened_keeps_no_kind() {
    let ordered = |n: u32| set(n, listed(BinOp::Lt, as_i32(local(0)), int(5)));
    let loaded = || set(0, load(Scalar::U64, param(0), 8));
    // Eight bytes loaded, read as an `int` and handed on whole: an `int` would hide the other 32 bits.
    let f = typed_function(
        vec![loaded(), ordered(1), used(vec![local(0)])],
        &Names::default(),
    );
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Unknown);
    assert_eq!(f.cfg.blocks[0].stmts[1], ordered(1));

    // Read as an `int` alone, nothing sees more of the cell than an `int` holds.
    let f = typed_function(vec![loaded(), ordered(1)], &Names::default());
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::I32);
    assert_eq!(
        f.cfg.blocks[0].stmts[1],
        set(1, at(Kind::I32, BinOp::Lt, local(0), int(5)))
    );

    // Four bytes loaded widen as an `int` does: the whole cell is the `int`.
    let narrow = set(0, load(Scalar::I32, param(0), 8));
    let f = typed_function(
        vec![narrow, ordered(1), used(vec![local(0)])],
        &Names::default(),
    );
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::I32);

    // A copy of a variable that lost its kind takes a whole cell from it, and loses its own.
    let copied = vec![
        loaded(),
        set(2, local(0)),
        set(3, listed(BinOp::Lt, as_i32(local(2)), int(5))),
        used(vec![local(2)]),
        ordered(1),
    ];
    let f = typed_function(copied, &Names::default());
    assert_eq!(kind_of(&f, Var::Local(2)), Kind::Unknown);
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Unknown);
}

#[test]
fn a_callees_result_a_natives_list_alone_types_proves_no_widening() {
    let mut project = signed(0x100, vec![], Kind::I32);
    project
        .stated
        .results
        .insert(FunctionKey::new(0x1122_3344, 0x100));
    let names = Names::default();
    let mut f = function(vec![set(0, call(vec![])), set(1, as_i32(local(0)))]);
    let options = Options::baseline().with(Pass::Kinds).with(Pass::Interproc);
    run_in(
        &mut f,
        &Context::new(&names, &project, options),
        &mut Stats::default(),
    );
    assert_eq!(f.cfg.blocks[0].stmts[1], set(1, as_i32(local(0))));
}

#[test]
fn a_parameter_the_calls_type_is_sealed_as_its_kind_or_one_it_widens_into_and_never_on_a_lists_word(
) {
    let own = FunctionKey::new(0x1122_3344, 0);
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Interproc)
        .with(Pass::CallKinds);
    let typed = |kind: Kind, stated: bool, stmt: Stmt| {
        let mut project = Project::default();
        let unknown = Param {
            kind: Kind::Unknown,
            cells: 1,
        };
        // ⚠ Of as many cells as the function takes: another signature is another function's.
        let pair = Param {
            kind: Kind::Unknown,
            cells: 2,
        };
        let signature = Signature {
            params: vec![unknown, Param { kind, cells: 1 }, pair],
            returns: 0,
            result: Kind::Unknown,
        };
        project.signatures.insert(own, signature);
        project
            .handed
            .insert(own, std::collections::BTreeSet::from([1]));
        if stated {
            let cells = std::collections::BTreeSet::from([1]);
            project.stated.cells.insert(own, cells);
        }
        let mut f = function(vec![stmt]);
        run_in(
            &mut f,
            &Context::new(&names, &project, options),
            &mut Stats::default(),
        );
        f
    };
    // A byte every call widens with zeroes reads as the same `int`.
    let f = typed(Kind::U8, false, set(1, as_i32(param(1))));
    assert_eq!(f.cfg.blocks[0].stmts[0], set(1, param(1)));
    // A float every call widens as one reads as itself.
    let f = typed(Kind::F32, false, set(1, as_f32(param(1))));
    assert_eq!(f.cfg.blocks[0].stmts[0], set(1, param(1)));
    // On a natives list's word alone the cast stays: the list says nothing of the cell's upper half.
    let f = typed(Kind::U32, true, set(1, as_u32(param(1))));
    assert_eq!(f.cfg.blocks[0].stmts[0], set(1, as_u32(param(1))));
}

#[test]
fn a_parameter_every_call_of_which_the_project_proves_widens_as_a_plain_kind_is_read_as_it_without_a_cast(
) {
    let own = FunctionKey::new(0x1122_3344, 0);
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Interproc)
        .with(Pass::CallKinds);
    let typed = |handed: bool| {
        let mut project = Project::default();
        let signature = Signature {
            params: vec![
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                },
                Param {
                    kind: Kind::U32,
                    cells: 1,
                },
                Param {
                    kind: Kind::Unknown,
                    cells: 2,
                },
            ],
            returns: 0,
            result: Kind::Unknown,
        };
        project.signatures.insert(own, signature);
        if handed {
            project
                .handed
                .insert(own, std::collections::BTreeSet::from([1]));
        }
        let mut f = function(vec![set(1, as_u32(param(1)))]);
        run_in(
            &mut f,
            &Context::new(&names, &project, options),
            &mut Stats::default(),
        );
        f
    };
    let f = typed(true);
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::U32);
    assert_eq!(f.cfg.blocks[0].stmts[0], set(1, param(1)));
    // A kind the function's own reading gave the cell says nothing of how a caller widened it.
    let f = typed(false);
    assert_eq!(f.cfg.blocks[0].stmts[0], set(1, as_u32(param(1))));
}

#[test]
fn a_parameter_proved_widened_is_not_sealed_where_an_address_of_a_lower_parameter_is_handed_on() {
    let reads = |filled: bool| {
        let mut stmts = Vec::new();
        if filled {
            let low = Expr::AddrOf {
                var: Var::Param(0),
                cell: 0,
            };
            stmts.push(used(vec![low]));
        }
        stmts.push(set(1, as_i32(param(2))));
        stmts
    };
    let mut project = Project::default();
    let own = FunctionKey::new(0x1122_3344, 0);
    project
        .widened
        .insert(own, std::collections::BTreeSet::from([2]));
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Interproc)
        .with(Pass::CallKinds);
    let typed = |filled: bool| {
        let mut f = function(reads(filled));
        run_in(
            &mut f,
            &Context::new(&names, &project, options),
            &mut Stats::default(),
        );
        f
    };
    let plain = typed(false);
    assert_eq!(plain.cfg.blocks[0].stmts[0], set(1, param(2)));
    // A callee handed `&p0` may write any cell from p0 up, p2 among them.
    let filled = typed(true);
    let stmts = &filled.cfg.blocks[0].stmts;
    assert_eq!(stmts[1], set(1, as_i32(param(2))), "{stmts:?}");
}

#[test]
fn an_address_handed_on_reaches_no_local_from_the_next_one_proved_one_cell_wide() {
    let stmts = || {
        vec![
            used(vec![address(1)]),
            set(2, as_i32(param(0))),
            used(vec![as_i32(local(2)), local(1)]),
        ]
    };
    let names = Names::default();
    let run = |single: bool, options: Options| {
        let mut f = function(stmts());
        let mut info = VarInfo::new(Width::Cell);
        info.single = single;
        f.head.vars.insert(Var::Local(2), info);
        let cx = Context::new(&names, Project::empty(), options);
        run_in(&mut f, &cx, &mut Stats::default());
        f
    };
    let kinds = || Options::baseline().with(Pass::Kinds).with(Pass::Signs);
    let f = run(true, kinds());
    assert_eq!(f.cfg.blocks[0].stmts[2], used(vec![local(2), local(1)]));
    assert_eq!(kind_of(&f, Var::Local(2)), Kind::I32);

    // Not proved one cell wide, the local may be what the address reaches: the cast stays.
    let f = run(false, kinds());
    assert_eq!(
        f.cfg.blocks[0].stmts[2],
        used(vec![as_i32(local(2)), local(1)])
    );

    // With `kinds` off the frame is not read.
    let f = run(true, Options::baseline());
    assert_eq!(
        f.cfg.blocks[0].stmts[2],
        used(vec![as_i32(local(2)), local(1)])
    );
}

#[test]
fn a_parameter_every_call_hands_an_int_widened_by_its_sign_and_read_as_no_kind_is_likely_that_int()
{
    let own = FunctionKey::new(0x1122_3344, 0);
    let names = Names::default();
    let mut project = Project::default();
    project
        .widened
        .insert(own, std::collections::BTreeSet::from([1, 2]));
    let proved = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Interproc);
    let likely = proved.with(Pass::WidenedInts);
    let typed = |options: Options, stmts: Vec<Stmt>| {
        let mut f = function(stmts);
        run_in(
            &mut f,
            &Context::new(&names, &project, options),
            &mut Stats::default(),
        );
        f
    };
    // Handed on whole, and stored as four bytes: nothing reads the cell as a kind.
    let stmts = || {
        vec![
            used(vec![param(1)]),
            store(StoreKind::I32, param(0), 0x10, as_i32(param(1))),
        ]
    };
    let f = typed(likely, stmts());
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::I32);
    assert_eq!(
        f.cfg.blocks[0].stmts[1],
        store(StoreKind::I32, param(0), 0x10, param(1))
    );
    let f = typed(proved, vec![used(vec![param(1)])]);
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::Unknown);
    let f = typed(likely, vec![used(vec![param(1)])]);
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::I32);
    // A reading of the cell as a float stands: the four bytes of a float are moved alike.
    let f = typed(likely, vec![set(0, as_f32(param(1)))]);
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::F32);
    // Copied to a local the code reads through, it is a reference, which an `int` would undo.
    // Another such parameter of the function keeps its reading.
    let through = vec![
        set(0, param(1)),
        used(vec![load(Scalar::U64, local(0), 0x8)]),
        used(vec![param(2)]),
    ];
    let f = typed(likely, through);
    assert_ne!(kind_of(&f, Var::Param(1)), Kind::I32);
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Param(2)), Kind::I32);
    // Of no proof that every call widens it, nothing is read into the cell.
    let mut f = function(stmts());
    run_in(
        &mut f,
        &Context::new(&names, Project::empty(), likely),
        &mut Stats::default(),
    );
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::Unknown);
}

#[test]
fn a_narrow_byte_store_into_a_zero_upper_local_becomes_an_assignment() {
    let addr = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let mut f = function(vec![
        store(StoreKind::U8, addr, 0, param(0)),
        used(vec![local(0)]),
    ]);
    let names = Names::default();
    let cx = Context::new(
        &names,
        Project::empty(),
        Options::baseline().with(Pass::Kinds),
    );
    run_in(&mut f, &cx, &mut Stats::default());
    assert!(
        matches!(
            &f.cfg.blocks[0].stmts[0],
            Stmt::Assign {
                target: Var::Local(0),
                value: Expr::Cast { to: Scalar::U8, .. }
            }
        ),
        "{:?}",
        f.cfg.blocks[0].stmts[0]
    );
}

#[test]
fn a_zero_bytes_into_a_zero_upper_local_becomes_an_assignment() {
    let mut f = function(vec![
        store(StoreKind::U8, address(0), 0, param(0)),
        Stmt::ZeroBytes {
            addr: address(0),
            bytes: 4,
        },
        used(vec![local(0)]),
        store(StoreKind::U16, address(1), 0, param(1)),
        Stmt::ZeroBytes {
            addr: address(1),
            bytes: 1,
        },
        used(vec![local(1)]),
    ]);
    let names = Names::default();
    let cx = Context::new(
        &names,
        Project::empty(),
        Options::baseline().with(Pass::Kinds),
    );
    run_in(&mut f, &cx, &mut Stats::default());
    assert!(
        matches!(
            &f.cfg.blocks[0].stmts[1],
            Stmt::Assign {
                target: Var::Local(0),
                value: Expr::Const(c),
            } if c.bits == 0
        ),
        "{:?}",
        f.cfg.blocks[0].stmts[1]
    );
    // Zeroing 1 byte of a 2-byte zero-upper local cannot clear byte 1, so it stays a clear.
    assert_eq!(
        f.cfg.blocks[0].stmts[4],
        Stmt::ZeroBytes {
            addr: address(1),
            bytes: 1,
        }
    );
}

#[test]
fn a_narrow_zero_bytes_into_a_multi_cell_local_becomes_a_store() {
    let mut f = function(vec![
        Stmt::ZeroBytes {
            addr: address(0),
            bytes: 4,
        },
        Stmt::ZeroBytes {
            addr: address(0),
            bytes: 8,
        },
        Stmt::ZeroBytes {
            addr: address(0),
            bytes: 16,
        },
    ]);
    let mut wide = VarInfo::new(Width::Cells);
    wide.kind = Kind::Aggregate(2);
    f.head.vars.insert(Var::Local(0), wide);

    let names = Names::default();
    let cx = Context::new(
        &names,
        Project::empty(),
        Options::baseline().with(Pass::Kinds),
    );
    run_in(&mut f, &cx, &mut Stats::default());
    assert_eq!(
        f.cfg.blocks[0].stmts[0],
        store(StoreKind::I32, address(0), 0, int(0))
    );
    assert_eq!(
        f.cfg.blocks[0].stmts[1],
        store(StoreKind::U64, address(0), 0, int(0))
    );
    assert_eq!(
        f.cfg.blocks[0].stmts[2],
        Stmt::ZeroBytes {
            addr: address(0),
            bytes: 16,
        }
    );
}

#[test]
fn a_one_cell_non_enum_struct_is_typed_as_value_without_overriding_scalars_or_enums() {
    use crate::class::Role;
    use crate::project::{Member, TypeFacts};

    const SMALL_STRUCT: TypeKey = TypeKey(0x0101_0000_0000_0001);
    const AN_ENUM: TypeKey = TypeKey(0x0101_0000_0000_0002);

    let mut project = Project::default();
    project.types.insert(
        SMALL_STRUCT,
        TypeFacts {
            byte_size: 8,
            flags: STRUCT,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        AN_ENUM,
        TypeFacts {
            byte_size: 4,
            flags: 0x08,
            constants: vec![0, 1],
            ..TypeFacts::default()
        },
    );
    project.members.insert(
        FunctionKey::new(0x1122_3344, 0x200),
        Member {
            owner: SMALL_STRUCT,
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );

    let member_call = Expr::Call {
        callee: Callee::Local {
            at: 0x200,
            name: "func_000200".to_owned(),
        },
        args: vec![address(3)],
        returns: Some(0),
    };
    let mut f = function(vec![
        used(vec![local(0)]),
        set(4, listed(BinOp::Add, as_i32(local(1)), int(1))),
        used(vec![local(2)]),
        Stmt::Eval(member_call),
        set(5, listed(BinOp::Lt, as_i32(local(3)), as_i32(param(0)))),
        set(6, listed(BinOp::Lt, as_u32(local(3)), as_u32(param(1)))),
    ]);
    f.head
        .value_types
        .insert(Var::Local(0), Some((SMALL_STRUCT, 1)));
    f.head
        .value_types
        .insert(Var::Local(1), Some((SMALL_STRUCT, 1)));
    f.head.value_types.insert(Var::Local(2), Some((AN_ENUM, 1)));

    let names = Names::default();
    let cx = Context::new(&names, &project, Options::baseline().with(Pass::Kinds));
    run_in(&mut f, &cx, &mut Stats::default());

    let expected_struct = Kind::Value {
        ty: SMALL_STRUCT.to_string(),
        cells: 1,
    };
    // Lat::None -> typed as 1-cell Kind::Value.
    assert_eq!(kind_of(&f, Var::Local(0)), expected_struct);
    // Inferred scalar kind is preserved.
    assert_eq!(kind_of(&f, Var::Local(1)), Kind::I32);
    // Enums are never tagged as Kind::Value.
    assert_eq!(kind_of(&f, Var::Local(2)), Kind::Unknown);
    // Lat::Conflict + value-type member call -> typed as 1-cell Kind::Value.
    assert_eq!(kind_of(&f, Var::Local(3)), expected_struct);
}

/// A project that knows the function at `at` of the tests' program: one cell a parameter, and one cell yielded.
fn signed(at: u32, params: Vec<Kind>, result: Kind) -> Project {
    let params = params.into_iter().map(|kind| Param { kind, cells: 1 });
    let signature = Signature {
        params: params.collect(),
        returns: 1,
        result,
    };
    let mut project = Project::default();
    let key = FunctionKey::new(0x1122_3344, at);
    project.signatures.insert(key, signature);
    project
}

fn intrinsic(name: &str, args: Vec<Expr>, returns: u32) -> Expr {
    Expr::Call {
        callee: Callee::Intrinsic {
            name: name.to_owned(),
            ty: None,
            wrapper: Some(name.to_owned()),
        },
        args,
        returns: Some(returns),
    }
}

#[test]
fn managed_references_without_raw_pointer_uses_become_system_object_and_raw_pointers_stay_void_ptr()
{
    let sys_obj = object("System.Object");
    let stmts = vec![
        // Two unrelated NewObjects -> Lat::Refs with no raw deref -> System.Object.
        set(0, made(THING)),
        set(0, made(OTHER)),
        // Assigned from box<T> with no raw deref -> System.Object.
        set(1, intrinsic("box<System.Int32>", vec![int(42)], 1)),
        // Stored via StoreKind::Ref -> System.Object.
        store(StoreKind::Ref, param(0), 0x10, local(2)),
        // Tested with try_cast<T> -> System.Object.
        set(
            3,
            intrinsic(&format!("try_cast<{THING}>"), vec![param(1)], 1),
        ),
        // Raw load at offset 0 -> stays Kind::Pointer (even if also stored via StoreKind::Ref).
        store(StoreKind::Ref, param(0), 0x18, local(4)),
        set(5, load(Scalar::U64, local(4), 0)),
        // Raw address from AddrOf -> stays Kind::Pointer.
        set(6, address(7)),
        // Raw stack allocation -> stays Kind::Pointer.
        set(7, intrinsic("stack_alloc_zeroed", vec![int(16), int(8)], 1)),
    ];
    let f = typed_in(stmts.clone(), Project::empty());
    assert_eq!(kind_of(&f, Var::Local(0)), sys_obj);
    assert_eq!(kind_of(&f, Var::Local(1)), sys_obj);
    assert_eq!(kind_of(&f, Var::Local(2)), sys_obj);
    assert_eq!(kind_of(&f, Var::Param(1)), sys_obj);
    assert_eq!(kind_of(&f, Var::Local(3)), sys_obj);
    assert_eq!(kind_of(&f, Var::Param(0)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Local(4)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Local(6)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Local(7)), Kind::Pointer);

    // With `kinds` off (baseline), variables stay untyped.
    let baseline = typed_function(stmts, &Names::default());
    assert_eq!(kind_of(&baseline, Var::Local(0)), Kind::Unknown);
    assert_eq!(kind_of(&baseline, Var::Local(2)), Kind::Unknown);
}

#[test]
fn primitive_scalar_arrays_are_inferred_from_array_intrinsics_without_clobbering_ref_or_typed_arrays(
) {
    let new_obj_array = Expr::NewArray {
        ty: VmType {
            name: THING.to_owned(),
            byte_size: 8,
            id: 3,
            flags: 0,
        },
        len: Box::new(int(4)),
        wrapper: String::new(),
    };
    let stmts = vec![
        // array_get_i32 + array_set_u32 -> int[] (propagated to copy param(0)).
        set(0, param(0)),
        set(1, intrinsic("array_get_i32", vec![local(0), int(0)], 1)),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(0), int(0), int(7)],
            0,
        )),
        // array_get_i8 + array_set_u8 -> sbyte[].
        set(2, intrinsic("array_get_i8", vec![param(1), int(0)], 1)),
        Stmt::Eval(intrinsic("array_set_u8", vec![param(1), int(0), int(1)], 0)),
        // array_get_f32 -> float[].
        set(3, intrinsic("array_get_f32", vec![param(2), int(0)], 1)),
        // array_get_u64 -> NOT typed as ulong[] (may be reference array).
        set(4, intrinsic("array_get_u64", vec![param(3), int(0)], 1)),
        // Conflicting element widths -> stays untyped.
        set(5, intrinsic("array_get_i32", vec![local(6), int(0)], 1)),
        set(5, intrinsic("array_get_u8", vec![local(6), int(0)], 1)),
        // Existing concrete object array is never overwritten by array_set_u32.
        set(7, new_obj_array),
        Stmt::Eval(intrinsic(
            "array_set_u32",
            vec![local(7), int(0), int(0)],
            0,
        )),
    ];
    let f = typed_in(stmts, Project::empty());
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Array(Box::new(Kind::I32)));
    assert_eq!(kind_of(&f, Var::Param(0)), Kind::Array(Box::new(Kind::I32)));
    assert_eq!(kind_of(&f, Var::Param(1)), Kind::Array(Box::new(Kind::I8)));
    assert_eq!(kind_of(&f, Var::Param(2)), Kind::Array(Box::new(Kind::F32)));
    assert_eq!(kind_of(&f, Var::Param(3)), Kind::Unknown);
    assert_eq!(kind_of(&f, Var::Local(6)), Kind::Unknown);
    assert_eq!(
        kind_of(&f, Var::Local(7)),
        Kind::Array(Box::new(object(THING)))
    );
}

#[test]
fn new_objects_with_field_stores_do_not_become_void_ptr_and_share_common_script_base() {
    use crate::project::TypeFacts;

    const BASE: &str = "type_00000000000000CC";
    let stmts = vec![
        set(0, made(THING)),
        store(StoreKind::I32, local(0), 0x10, int(1)),
        set(0, made(OTHER)),
        store(StoreKind::I32, local(0), 0x18, int(2)),
        set(1, local(0)),
        set(2, load(Scalar::I32, local(1), 0x10)),
    ];

    // Unrelated NewObjects with field stores/loads -> System.Object (never void*).
    let unrelated = typed_in(stmts.clone(), Project::empty());
    assert_eq!(kind_of(&unrelated, Var::Local(0)), object("System.Object"));
    assert_eq!(kind_of(&unrelated, Var::Local(1)), object("System.Object"));

    // Sibling subclasses sharing a common script base class -> common base class.
    let mut project = Project::default();
    project.types.insert(TypeKey(0xCC), TypeFacts::default());
    project.types.insert(
        TypeKey(0xAA),
        TypeFacts {
            base: Some(TypeKey(0xCC)),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        TypeKey(0xBB),
        TypeFacts {
            base: Some(TypeKey(0xCC)),
            ..TypeFacts::default()
        },
    );
    let shared = typed_in(stmts, &project);
    assert_eq!(kind_of(&shared, Var::Local(0)), object(BASE));
    assert_eq!(kind_of(&shared, Var::Local(1)), object(BASE));
}

#[test]
fn variables_at_pointer_field_or_return_boundaries_stay_void_ptr() {
    let mut project = Project::default();
    project.fields.insert(
        TypeKey(0xAA),
        vec![
            FieldFacts {
                offset: 0x8,
                bytes: 8,
                kind: Kind::Pointer,
            },
            FieldFacts {
                offset: 0x10,
                bytes: 8,
                kind: object("System.Object"),
            },
        ],
    );
    let own = FunctionKey::new(0x1122_3344, 0);
    project.signatures.insert(
        own,
        Signature {
            params: vec![
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                };
                4
            ],
            returns: 1,
            result: Kind::Pointer,
        },
    );
    let mut f = function(vec![
        set(0, made(THING)),
        // Stored into `void* f_8` -> stays Kind::Pointer.
        store(StoreKind::Ref, local(0), 0x8, param(0)),
        // Stored into `object f_10` -> promoted to System.Object.
        store(StoreKind::Ref, local(0), 0x10, param(1)),
        // Loaded from `void* f_8` and also stored via Ref -> stays Kind::Pointer.
        set(1, load(Scalar::U64, local(0), 0x8)),
        store(StoreKind::Ref, local(0), 0x10, local(1)),
        // Stored via Ref and returned as `void*` -> stays Kind::Pointer.
        store(StoreKind::Ref, local(0), 0x10, param(2)),
    ]);
    f.head.returns = Returns::Cell;
    f.cfg.blocks[0].term = Terminator::Return(Some(param(2)));
    let names = Names::default();
    run_in(&mut f, &kinded(&names, &project), &mut Stats::default());

    assert_eq!(kind_of(&f, Var::Param(0)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Param(1)), object("System.Object"));
    assert_eq!(kind_of(&f, Var::Local(1)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Param(2)), Kind::Pointer);
}

#[test]
fn enumerator_variables_with_movenext_or_current_become_ienumerator() {
    let ienumerator = object("System.Collections.IEnumerator");
    let vcall = |ty: &str, method: &str, slot: u32, recv: Expr| Expr::Call {
        callee: Callee::Virtual {
            class: ty.to_owned(),
            method: method.to_owned(),
            ty: ty.to_owned(),
            slot,
        },
        args: vec![recv],
        returns: Some(1),
    };
    let mut names = Names::default();
    names
        .types
        .insert(0x8000_0053, "System.Collections.IEnumerator".to_owned());

    let mut f = function(vec![
        // Builtin IEnumerator slot (index 83, missing from BUILTIN_TYPES) -> IEnumerator.
        set(3, vcall("type_80000053", "Method_0", 0, local(0))),
        // Named MoveNext + unrelated Dispose -> IEnumerator instead of System.Object.
        set(4, vcall("type_00000000000000DD", "MoveNext", 0, local(1))),
        Stmt::Eval(vcall("type_00000000000000EE", "Dispose", 0, local(1))),
        // Concrete NewObject class calling MoveNext keeps its concrete class.
        set(2, made(THING)),
        set(5, vcall("type_80000053", "Method_0", 0, local(2))),
    ]);
    run_in(
        &mut f,
        &kinded(&names, Project::empty()),
        &mut Stats::default(),
    );

    assert_eq!(kind_of(&f, Var::Local(0)), ienumerator);
    assert_eq!(kind_of(&f, Var::Local(1)), ienumerator);
    assert_eq!(kind_of(&f, Var::Local(2)), object(THING));
}

#[test]
fn alloc_managed_and_this_copies_resist_boundary_and_raw_copy_compare_poisoning() {
    use crate::class::Role;
    use crate::project::{Member, TypeFacts};

    let mut project = Project::default();
    project.types.insert(TypeKey(0xAA), TypeFacts::default());
    project.types.insert(TypeKey(0xBB), TypeFacts::default());
    project.fields.insert(
        TypeKey(0xAA),
        vec![FieldFacts {
            offset: 0x8,
            bytes: 8,
            kind: Kind::Pointer,
        }],
    );
    let own = FunctionKey::new(0x1122_3344, 0);
    project.members.insert(
        own,
        Member {
            owner: TypeKey(0xAA),
            role: Role::Method,
            is_static: false,
            slot: None,
        },
    );
    let mut f = function(vec![
        // Allocated managed local mixed across two unrelated classes, stored into `void* f_8`,
        // copied to/from a raw pointer, and compared with a raw pointer -> stays System.Object.
        set(0, made(THING)),
        set(0, made(OTHER)),
        store(StoreKind::Ref, param(0), 0x8, local(0)),
        set(
            1,
            Expr::AddrOf {
                var: Var::Local(5),
                cell: 0,
            },
        ),
        set(
            2,
            Expr::Binary {
                op: BinOp::Eq,
                at: Kind::U64,
                l: Box::new(local(0)),
                r: Box::new(local(1)),
            },
        ),
        set(1, local(0)),
        // Copy of managed `this` (`Param(0)`) mixed with an unrelated class + field load -> stays System.Object.
        set(3, param(0)),
        set(3, made(OTHER)),
        set(4, load(Scalar::I32, local(3), 0x8)),
    ]);
    let names = Names::default();
    run_in(&mut f, &kinded(&names, &project), &mut Stats::default());

    assert_eq!(kind_of(&f, Var::Param(0)), object(THING));
    assert_eq!(kind_of(&f, Var::Local(0)), object("System.Object"));
    assert_eq!(kind_of(&f, Var::Local(1)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Local(3)), object("System.Object"));
}

#[test]
fn value_type_state_machine_movenext_reads_captured_this_field_layout() {
    use crate::class::Role;
    use crate::project::{Member, TypeFacts};

    let sm = TypeKey(0x5555);
    let outer = TypeKey(0xAA);
    let mut project = Project::default();
    project.types.insert(outer, TypeFacts::default());
    project.types.insert(
        sm,
        TypeFacts {
            flags: 0x04, // value struct (async state machine)
            byte_size: 40,
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        sm,
        vec![FieldFacts {
            offset: 0x20,
            bytes: 8,
            kind: object(THING),
        }],
    );
    project.fields.insert(
        outer,
        vec![FieldFacts {
            offset: 0x8,
            bytes: 4,
            kind: Kind::F32,
        }],
    );
    let own = FunctionKey::new(0x1122_3344, 0);
    project.members.insert(
        own,
        Member {
            owner: sm,
            role: Role::Step,
            is_static: false,
            slot: None,
        },
    );
    let mut f = function(vec![
        set(10, load(Scalar::U64, param(0), 0x20)),
        set(11, load(Scalar::U64, local(10), 0x8)),
    ]);
    let names = Names::default();
    run_in(&mut f, &kinded(&names, &project), &mut Stats::default());

    // `p0` stays a raw pointer to the value struct; `local_10` gets the captured outer class!
    assert_eq!(kind_of(&f, Var::Param(0)), Kind::Pointer);
    assert_eq!(kind_of(&f, Var::Local(10)), object(THING));
}

#[test]
fn invoke_delegate_and_delegate_combine_remove_type_as_system_delegate() {
    let delegate = object("System.Delegate");
    let combine = |a: Expr, b: Expr| Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Combine".to_owned(),
            ty: 2,
            method: 1,
        },
        args: vec![a, b],
        returns: Some(1),
    };
    let remove = |a: Expr, b: Expr| Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Remove".to_owned(),
            ty: 2,
            method: 2,
        },
        args: vec![a, b],
        returns: Some(1),
    };
    let mut f = function(vec![
        // Target of `invoke_delegate` -> System.Delegate.
        Stmt::Eval(intrinsic("invoke_delegate", vec![param(0), int(1)], 0)),
        // Args and result of `System.Delegate.Combine` / `Remove` -> System.Delegate.
        set(0, combine(param(1), param(2))),
        set(1, remove(local(0), param(3))),
        // Concrete delegate class stays concrete when invoked or passed to Combine.
        set(2, made(THING)),
        Stmt::Eval(intrinsic("invoke_delegate", vec![local(2)], 0)),
        set(2, combine(local(2), param(1))),
    ]);
    let names = Names::default();
    run_in(
        &mut f,
        &kinded(&names, Project::empty()),
        &mut Stats::default(),
    );

    assert_eq!(kind_of(&f, Var::Param(0)), delegate);
    assert_eq!(kind_of(&f, Var::Param(1)), delegate);
    assert_eq!(kind_of(&f, Var::Param(2)), delegate);
    assert_eq!(kind_of(&f, Var::Param(3)), delegate);
    assert_eq!(kind_of(&f, Var::Local(0)), delegate);
    assert_eq!(kind_of(&f, Var::Local(1)), delegate);
    assert_eq!(kind_of(&f, Var::Local(2)), object(THING));
}

#[test]
fn wide_kind_and_arg_reads_use_signatures_slot_results_and_cell_offset_alignment() {
    use crate::project::TypeFacts;

    let mut project = Project::default();
    let owner = TypeKey(0xAA);
    let local_fn = FunctionKey::new(0x1122_3344, 0x200);
    let slot_fn = FunctionKey::new(0x1122_3344, 0x300);
    let mut owner_facts = TypeFacts::default();
    owner_facts.slots.insert(5, slot_fn);
    project.types.insert(owner, owner_facts);
    project.signatures.insert(
        local_fn,
        Signature {
            params: vec![
                // Unmerged 1-cell params for a 2-cell value, followed by a typed bool param!
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                },
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                },
                Param {
                    kind: Kind::Bool,
                    cells: 1,
                },
            ],
            returns: 2,
            result: Kind::Handle,
        },
    );
    project.slot_results.insert(slot_fn, Kind::Vector);
    project.slot_params.insert(
        slot_fn,
        vec![
            Param {
                kind: Kind::Unknown,
                cells: 1,
            },
            Param {
                kind: Kind::Unknown,
                cells: 1,
            },
            Param {
                kind: Kind::Unknown,
                cells: 1,
            },
            Param {
                kind: Kind::F32,
                cells: 1,
            },
        ],
    );

    let mut f = function(vec![
        set(
            0,
            Expr::Call {
                callee: Callee::Local {
                    at: 0x200,
                    name: "func_000200".to_owned(),
                },
                args: vec![Expr::GuidEmpty, param(0)],
                returns: Some(2),
            },
        ),
        set(
            2,
            Expr::Call {
                callee: Callee::Virtual {
                    class: THING.to_owned(),
                    method: "Method_5".to_owned(),
                    ty: THING.to_owned(),
                    slot: 5,
                },
                args: vec![param(1), local(0), param(2)],
                returns: Some(2),
            },
        ),
    ]);
    f.head.vars.insert(
        Var::Local(0),
        VarInfo {
            width: Width::Cells,
            kind: Kind::Aggregate(2),
            ..VarInfo::new(Width::Cells)
        },
    );
    f.head.vars.insert(
        Var::Local(2),
        VarInfo {
            width: Width::Cells,
            kind: Kind::Aggregate(2),
            ..VarInfo::new(Width::Cells)
        },
    );
    let names = Names::default();
    run_in(&mut f, &kinded(&names, &project), &mut Stats::default());

    assert_eq!(kind_of(&f, Var::Local(0)), Kind::Handle);
    assert_eq!(kind_of(&f, Var::Local(2)), Kind::Vector);
    // Despite `Expr::GuidEmpty` (2 cells) facing two unmerged 1-cell params, `param(0)` at cell 2
    // still gets `Kind::Bool`, and `param(2)` at cell 3 of the virtual call still gets `Kind::F32`.
    assert_eq!(kind_of(&f, Var::Param(0)), Kind::Bool);
    assert_eq!(kind_of(&f, Var::Param(2)), Kind::F32);
}

#[test]
fn a_local_given_a_type_the_runtime_makes_of_a_handle_is_a_system_type() {
    let runtime = |path: &str, args: Vec<Expr>| Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 3,
            method: 1,
        },
        args,
        returns: Some(1),
    };
    let mut f = function(vec![
        set(0, runtime("System.Type.GetTypeFromHandle", vec![param(0)])),
        set(1, runtime("System.Enum.GetUnderlyingType", vec![local(0)])),
        // A member the table states no one class of types nothing.
        set(
            2,
            runtime("System.Type.GetGenericArguments", vec![local(0)]),
        ),
    ]);
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Signs)
        .with(Pass::Runtime);
    let cx = Context::new(&names, Project::empty(), options);
    run_in(&mut f, &cx, &mut Stats::default());

    assert_eq!(kind_of(&f, Var::Local(0)), object("System.Type"));
    assert_eq!(kind_of(&f, Var::Local(1)), object("System.Type"));
    assert_eq!(kind_of(&f, Var::Local(2)), Kind::Unknown);
}

#[test]
fn an_element_kept_from_an_array_of_ints_to_be_stored_back_is_an_int() {
    let get = |index: Expr| intrinsic("array_get_i32", vec![param(0), index], 1);
    let put = |index: Expr, value: Expr| {
        Stmt::Eval(intrinsic("array_set_u32", vec![param(0), index, value], 0))
    };
    // `temp = a[i]; a[i] = a[j]; a[j] = temp;`, then an element kept to be read as a float.
    let mut f = function(vec![
        set(0, get(int(1))),
        put(int(1), get(int(2))),
        put(int(2), as_u32(local(0))),
        set(1, get(int(3))),
        used(vec![as_f32(local(1))]),
    ]);
    let names = Names::default();
    run_in(
        &mut f,
        &kinded(&names, Project::empty()),
        &mut Stats::default(),
    );

    assert_eq!(kind_of(&f, Var::Param(0)), Kind::Array(Box::new(Kind::I32)));
    assert_eq!(kind_of(&f, Var::Local(0)), Kind::I32);
    assert_eq!(kind_of(&f, Var::Local(1)), Kind::F32);
}
