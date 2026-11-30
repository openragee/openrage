use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::cfg::{Block, Cfg, Function};
use crate::gta6::script::ir::VmType;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::project::FieldFacts;
use crate::gta6::script::sample;
use crate::gta6::script::Options;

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
        .with(Pass::Interproc);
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
