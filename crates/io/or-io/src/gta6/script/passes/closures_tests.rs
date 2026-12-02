use super::*;
use crate::gta6::script::ir::{Const, Head, Returns, StoreKind, VmType};
use crate::gta6::script::ir::{TypeKey, VarInfo, Width};
use crate::gta6::script::{Names, Options, Project};

const PROGRAM: u32 = 0x1122_3344;
/// The index the made-up runtime of these tests gives its delegate type.
const DELEGATE: u32 = 2;
/// A class with fields that holds references, as a listing flags one.
const CLASS: u32 = 0x22;

fn head() -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at: 0x40,
        name: "func_000040".to_owned(),
        returns: Returns::Void,
        params: 2,
        locals: 4,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

fn delegate_type() -> VmType {
    VmType {
        name: "Delegate".to_owned(),
        byte_size: 48,
        id: BUILTIN | DELEGATE,
        flags: 0x2000,
    }
}

/// A class of the program's own with the flag word given.
fn class(flags: u32) -> VmType {
    VmType {
        name: "type_00000000000000C1".to_owned(),
        byte_size: 24,
        id: 7,
        flags,
    }
}

fn var(v: Var) -> Expr {
    Expr::Var(v)
}

fn global(offset: u32) -> Var {
    Var::Global {
        program: PROGRAM,
        offset,
        statics: false,
    }
}

fn function(at: u32) -> Expr {
    Expr::FunctionRef {
        program: PROGRAM,
        at,
    }
}

fn assign(target: Var, value: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Assign { target, value })
}

fn eval(e: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(e))
}

/// A call of the function at `at` of the program itself.
fn call(at: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Local {
            at,
            name: format!("func_{at:06X}"),
        },
        args,
        returns: Some(0),
    }
}

/// The constructor call of the builtin type `ty`, given the object, a target and a function.
fn bind(ty: u32, object: Var, target: Expr, function: Expr) -> ir::Stmt {
    ir::Stmt::Eval(Expr::Call {
        callee: Callee::Builtin {
            path: "Delegate.Ctor".to_owned(),
            ty,
            method: 0,
        },
        args: vec![var(object), target, function],
        returns: Some(0),
    })
}

fn made_delegate(held: Var) -> ir::Stmt {
    ir::Stmt::Assign {
        target: held,
        value: Expr::NewObject(delegate_type()),
    }
}

/// `held = new Delegate(); Ctor(held, target, function);`
fn pair(held: Var, target: Expr, function: Expr) -> Vec<Stmt> {
    vec![
        Stmt::Simple(made_delegate(held)),
        Stmt::Simple(bind(DELEGATE, held, target, function)),
    ]
}

/// A closure object of a class with the flag word given, made in `held` and bound to the function at 0x300.
fn closure(held: Var, flags: u32) -> Vec<Stmt> {
    let mut body = vec![
        assign(held, Expr::NewObject(class(flags))),
        Stmt::Simple(ir::Stmt::Store {
            kind: StoreKind::I32,
            addr: var(held),
            offset: 0x10,
            value: var(Var::Param(1)),
        }),
    ];
    body.extend(pair(Var::Local(3), var(held), function(0x300)));
    body
}

/// `if (cache != 0) { join = cache; } else { made }`, as a value made on first use is kept.
fn lazily(cache: Var, kept: Vec<Stmt>, made: Vec<Stmt>) -> Vec<Stmt> {
    let tested = Expr::cast(Scalar::U64, var(cache));
    vec![Stmt::If {
        cond: Expr::binary(BinOp::Ne, tested, Expr::Const(Const::i32(0))),
        then: kept,
        els: made,
    }]
}

const JOIN: Var = Var::Stack { at: 0x50, index: 0 };
const HOLDER: u32 = 0x60;
const CACHE: u32 = 0x68;

/// The arm that makes a delegate bound to `target` and `function`, keeps it in the global at `kept` and copies it on.
fn made_arm(target: Expr, function: Expr, kept: u32) -> Vec<Stmt> {
    let d = Var::Value { at: 0x44, index: 0 };
    let dead = Var::Stack { at: 0x40, index: 0 };
    let mut arm = vec![assign(dead, var(global(CACHE)))];
    arm.extend(pair(d, target, function));
    arm.push(assign(global(kept), Expr::cast(Scalar::U64, var(d))));
    arm.push(assign(JOIN, var(d)));
    arm
}

fn kept_arm() -> Vec<Stmt> {
    vec![assign(JOIN, var(global(CACHE)))]
}

fn holder() -> Expr {
    Expr::cast(Scalar::U64, var(global(HOLDER)))
}

fn rewritten(body: Vec<Stmt>, passes: &[Pass]) -> (Vec<Stmt>, Found) {
    let names = Names::default();
    let options = passes
        .iter()
        .fold(Options::baseline(), |options, pass| options.with(*pass));
    let mut f = tree::Function { head: head(), body };
    let found = rewrite(&mut f, &Context::new(&names, Project::empty(), options));
    (f.body, found)
}

fn groups(body: &[Stmt]) -> Vec<Group> {
    body.iter()
        .filter_map(|stmt| match stmt {
            Stmt::Sugar(sugar) => match &**sugar {
                Sugar::Group { kind, .. } => Some(*kind),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn a_delegate_made_and_bound_is_one_group_that_lowers_to_the_two_statements() {
    let d = Var::Local(0);
    let mut body = pair(d, var(Var::Param(0)), function(0x300));
    body.push(assign(Var::Local(1), var(d)));
    let (done, found) = rewritten(body.clone(), &[Pass::Delegates]);
    assert_eq!(
        found,
        Found {
            delegates: 1,
            lambdas: 0,
            cached: 0,
            ..Found::default()
        }
    );
    assert_eq!(done.len(), 2, "{done:?}");
    assert_eq!(groups(&done), vec![Group::Delegate]);
    assert_eq!(tree::desugar(done), body);
}

#[test]
fn a_function_bound_to_anything_but_a_proved_closure_object_stays_a_reference() {
    let c = Var::Local(0);
    let twice = {
        let mut body = closure(c, GENERATED | CLASS);
        body.insert(1, assign(c, var(Var::Param(0))));
        body
    };
    let exposed = {
        let mut body = closure(c, GENERATED | CLASS);
        body.insert(1, eval(call(0x100, vec![Expr::AddrOf { var: c, cell: 0 }])));
        body
    };
    let late = {
        let slot = Expr::VirtualFunctionRef {
            receiver: Box::new(var(c)),
            ty: class(CLASS),
            slot: 3,
        };
        let mut body = vec![assign(c, Expr::NewObject(class(GENERATED | CLASS)))];
        body.extend(pair(Var::Local(3), var(c), slot));
        body
    };
    let elsewhere = {
        let mut body = vec![assign(c, Expr::NewObject(class(GENERATED | CLASS)))];
        body.extend(pair(Var::Local(3), var(Var::Local(1)), function(0x300)));
        body
    };
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        ("a class someone wrote", closure(c, CLASS)),
        ("a value type", closure(c, GENERATED | 0x04)),
        (
            "a parameter, which held a value before",
            closure(Var::Param(0), GENERATED | CLASS),
        ),
        ("a variable assigned twice", twice),
        ("a variable whose address is taken", exposed),
        ("a virtual slot, which is no function of a program", late),
        ("another object than the closure", elsewhere),
    ];
    for (what, body) in cases {
        let (done, found) = rewritten(body.clone(), &[Pass::Lambdas]);
        assert_eq!(found, Found::default(), "{what}");
        assert_eq!(done, body, "{what}");
    }
}

#[test]
fn a_cache_that_is_not_the_compilers_own_form_leaves_the_function_a_reference() {
    let cache = global(CACHE);
    let plain = || made_arm(holder(), function(0x400), CACHE);
    let more = |mut arm: Vec<Stmt>| {
        arm.push(eval(call(0x100, vec![])));
        arm
    };
    let foreign = Expr::FunctionRef {
        program: PROGRAM + 1,
        at: 0x400,
    };
    let above = vec![Stmt::If {
        cond: Expr::binary(BinOp::Gt, var(cache), Expr::Const(Const::i32(0))),
        then: kept_arm(),
        els: plain(),
    }];
    let calls = |mut arm: Vec<Stmt>| {
        arm.insert(0, assign(Var::Local(2), call(0x100, vec![])));
        arm
    };
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "another statement where it is made",
            lazily(cache, kept_arm(), more(plain())),
        ),
        (
            "a value carried that is a call's",
            lazily(cache, calls(kept_arm()), plain()),
        ),
        (
            "another statement where it is kept",
            lazily(cache, more(kept_arm()), plain()),
        ),
        (
            "kept in another global than the one tested",
            lazily(cache, kept_arm(), made_arm(holder(), function(0x400), 0x70)),
        ),
        (
            "bound to no global",
            lazily(
                cache,
                kept_arm(),
                made_arm(var(Var::Param(0)), function(0x400), CACHE),
            ),
        ),
        (
            "bound to the cache itself",
            lazily(
                cache,
                kept_arm(),
                made_arm(var(cache), function(0x400), CACHE),
            ),
        ),
        (
            "a function of another program",
            lazily(cache, kept_arm(), made_arm(holder(), foreign, CACHE)),
        ),
        (
            "made where the global is not null",
            lazily(cache, plain(), kept_arm()),
        ),
        ("a test that is no test against null", above),
    ];
    for (what, body) in cases {
        let (done, found) = rewritten(body.clone(), &[Pass::Lambdas]);
        assert_eq!(found, Found::default(), "{what}");
        assert_eq!(done, body, "{what}");
    }
}

const P0: Var = Var::Param(0);
const P1: Var = Var::Param(1);
const CUR: Var = Var::Local(0);
const OLD: Var = Var::Local(1);
/// The names a list gives three methods of the made-up runtime of these tests.
const COMBINE: &str = "Demo.Delegate.Combine";
const EXCHANGE: &str = "Demo.Cells.CompareExchange";

/// A call of a method of the made-up runtime, under the name given.
fn builtin_call(path: &str, method: u32, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 9,
            method,
        },
        args,
        returns: Some(1),
    }
}

/// The reference a field of an object holds.
fn field(object: Var, offset: u32) -> Expr {
    Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(var(object)),
        offset,
    }
}

fn field_address(object: Var, offset: i32) -> Expr {
    Expr::ByteOffset {
        addr: Box::new(var(object)),
        offset: Box::new(Expr::Const(Const::i32(offset))),
    }
}

fn differ(a: Var, b: Var) -> Expr {
    Expr::binary(
        BinOp::Ne,
        Expr::cast(Scalar::I64, var(a)),
        Expr::cast(Scalar::I64, var(b)),
    )
}

/// The pieces of an event's loop over `CUR` and `OLD`, each of which a test may change.
struct Subscribed {
    read: Expr,
    place: Expr,
    held: Expr,
    handler: Expr,
    comparand: Expr,
    join: &'static str,
    exchange: &'static str,
    test: Expr,
}

/// `CUR = p0.f; do { OLD = CUR; CUR = Exchange(&p0.f, Combine(OLD, p1), OLD); } while (CUR != OLD);`
fn subscribed() -> Subscribed {
    Subscribed {
        read: field(P0, 0x30),
        place: field_address(P0, 0x30),
        held: var(OLD),
        handler: var(P1),
        comparand: var(OLD),
        join: COMBINE,
        exchange: EXCHANGE,
        test: differ(CUR, OLD),
    }
}

impl Subscribed {
    fn body(self) -> Vec<Stmt> {
        let joined = builtin_call(self.join, 5, vec![self.held, self.handler]);
        let swap = builtin_call(self.exchange, 1, vec![self.place, joined, self.comparand]);
        vec![
            assign(CUR, self.read),
            Stmt::DoWhile {
                body: vec![assign(OLD, var(CUR)), assign(CUR, swap)],
                cond: self.test,
            },
        ]
    }
}

#[test]
fn a_loop_that_is_not_an_events_whole_form_stays_a_loop() {
    let handler = Var::Local(2);
    let exposed = {
        let mut body = Subscribed {
            handler: var(handler),
            ..subscribed()
        }
        .body();
        let address = Expr::AddrOf {
            var: handler,
            cell: 0,
        };
        body.insert(0, eval(call(0x100, vec![address])));
        body
    };
    let between = {
        let mut body = subscribed().body();
        if let Some(Stmt::DoWhile { body: round, .. }) = body.get_mut(1) {
            round.insert(1, eval(call(0x100, vec![])));
        }
        body
    };
    let stale = {
        // The next round would start from what the first read, whatever the exchange returned.
        let result = Var::Local(3);
        let joined = builtin_call(COMBINE, 5, vec![var(OLD), var(P1)]);
        let swap = builtin_call(EXCHANGE, 1, vec![field_address(P0, 0x30), joined, var(OLD)]);
        vec![
            assign(CUR, field(P0, 0x30)),
            Stmt::DoWhile {
                body: vec![assign(OLD, var(CUR)), assign(result, swap)],
                cond: differ(result, OLD),
            },
        ]
    };
    let same = Expr::binary(
        BinOp::Eq,
        Expr::cast(Scalar::I64, var(CUR)),
        Expr::cast(Scalar::I64, var(OLD)),
    );
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        (
            "another field read than exchanged",
            Subscribed {
                read: field(P0, 0x38),
                ..subscribed()
            }
            .body(),
        ),
        (
            "another object read than exchanged",
            Subscribed {
                read: field(Var::Local(2), 0x30),
                ..subscribed()
            }
            .body(),
        ),
        (
            "a handler that is a call, which the loop makes each round",
            Subscribed {
                handler: call(0x100, vec![]),
                ..subscribed()
            }
            .body(),
        ),
        ("a handler whose address is handed out", exposed),
        (
            "the handler joined to something else than what was read",
            Subscribed {
                held: var(P1),
                ..subscribed()
            }
            .body(),
        ),
        (
            "exchanged against something else than what was read",
            Subscribed {
                comparand: var(P1),
                ..subscribed()
            }
            .body(),
        ),
        (
            "a test that is no difference",
            Subscribed {
                test: same,
                ..subscribed()
            }
            .body(),
        ),
        ("a call between the copy and the exchange", between),
        ("a round that does not start from the exchange", stale),
        (
            "a join no list names",
            Subscribed {
                join: "type_80000009.Method_5",
                ..subscribed()
            }
            .body(),
        ),
        (
            "an exchange no list names",
            Subscribed {
                exchange: "type_80000009.Method_1",
                ..subscribed()
            }
            .body(),
        ),
        (
            "a join of another type than the delegate's",
            Subscribed {
                join: "Demo.Cells.Combine",
                ..subscribed()
            }
            .body(),
        ),
    ];
    for (what, body) in cases {
        let (done, found) = rewritten(body.clone(), &[Pass::Events]);
        assert_eq!(found, Found::default(), "{what}");
        assert_eq!(done, body, "{what}");
    }
    // And the whole form stays a loop where the name is off.
    let body = subscribed().body();
    let (done, found) = rewritten(body.clone(), &[Pass::Lambdas, Pass::Delegates]);
    assert_eq!(found, Found::default());
    assert_eq!(done, body);
}

/// A function of two parameters, the first its closure object, with the body given.
fn lambda_body(returns: Returns, body: Vec<Stmt>) -> tree::Function {
    let head = Head { returns, ..head() };
    tree::Function { head, body }
}

#[test]
fn a_body_that_is_long_or_writes_its_closure_object_is_not_written_in_place() {
    let step = || eval(call(0x100, vec![var(P1)]));
    let long: Vec<Stmt> = (0..=BLOCK).map(|_| step()).collect();
    let rebound = vec![assign(P0, var(P1)), step()];
    let address = Expr::AddrOf { var: P0, cell: 0 };
    let exposed = vec![eval(call(0x100, vec![address]))];
    let jumps = vec![
        Stmt::Label(tree::Label::At(0x90)),
        step(),
        step(),
        Stmt::Goto(tree::Label::At(0x90)),
    ];
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        ("more statements than a block holds", long),
        ("the closure object assigned", rebound),
        ("the closure object's address handed out", exposed),
        ("a jump", jumps),
    ];
    for (what, body) in cases {
        assert_eq!(inline(&lambda_body(Returns::Void, body)), None, "{what}");
    }
    let mut free = lambda_body(Returns::Void, vec![step()]);
    free.head.params = 0;
    assert_eq!(inline(&free), None, "no parameter for a closure object");
    let mut unread = lambda_body(Returns::Void, vec![step()]);
    unread.head.incomplete = Some("not read".to_owned());
    assert_eq!(inline(&unread), None, "a body the listing does not hold");
}

#[test]
fn a_body_may_be_written_in_place_where_it_is_bound_once_outside_every_loop() {
    let bound = |body: Vec<Stmt>| {
        let (body, _) = rewritten(body, &[Pass::Lambdas, Pass::Delegates]);
        inlinable(&tree::Function { head: head(), body })
    };
    let c = Var::Local(0);
    assert_eq!(
        bound(closure(c, GENERATED | CLASS)),
        BTreeSet::from([0x300])
    );
    // A lambda that captures nothing is bound to a holder, which no loop makes anew.
    assert_eq!(bound(kept_form(CACHE, 0x400)), BTreeSet::from([0x400]));

    let twice = {
        let mut body = closure(c, GENERATED | CLASS);
        body.extend(pair(Var::Local(2), var(c), function(0x300)));
        body
    };
    // Made each round of a loop, in a variable declared in its body: each round its own.
    let looped = vec![Stmt::While {
        cond: var(P1),
        body: closure(c, GENERATED | CLASS),
    }];
    assert_eq!(bound(looped.clone()), BTreeSet::from([0x300]));
    // ⚠ Its variable read after the loop is one variable over every round.
    let mut read_after = looped;
    read_after.push(Stmt::Simple(ir::Stmt::Eval(var(c))));
    let label = tree::Label::At(0x90);
    // `label: c = new C(); .. goto label;` makes the object again each time it jumps back.
    let jumped_back = {
        let mut body = vec![Stmt::Label(label)];
        body.extend(closure(c, GENERATED | CLASS));
        body.push(Stmt::If {
            cond: var(P1),
            then: vec![Stmt::Goto(label)],
            els: Vec::new(),
        });
        body
    };
    let nowhere = {
        let mut body = closure(c, GENERATED | CLASS);
        body.push(Stmt::Goto(tree::Label::At(0x94)));
        body
    };
    let in_construct = {
        let mut body = closure(c, GENERATED | CLASS);
        body.push(Stmt::Sugar(Box::new(Sugar::Hidden(vec![
            Stmt::Label(label),
            Stmt::Goto(label),
        ]))));
        body
    };
    let cases: Vec<(&str, Vec<Stmt>)> = vec![
        ("bound at two places", twice),
        (
            "a closure object made each round of a loop, read after it",
            read_after,
        ),
        ("a jump back, which closes a loop", jumped_back),
        ("a jump to a label no statement shows", nowhere),
        ("a jump inside a construct", in_construct),
    ];
    for (what, body) in cases {
        assert_eq!(bound(body), BTreeSet::new(), "{what}");
    }

    // A jump forward over the binding, or out of an arm to after it, closes no loop.
    let forward = {
        let mut body = vec![Stmt::If {
            cond: var(P1),
            then: vec![Stmt::Goto(label)],
            els: Vec::new(),
        }];
        body.extend(closure(c, GENERATED | CLASS));
        body.push(Stmt::Label(label));
        body.push(eval(call(0x100, vec![var(P1)])));
        body
    };
    assert_eq!(bound(forward), BTreeSet::from([0x300]));
}

/// `function` at `at` of two parameters with `body`.
fn function_at(at: u32, body: Vec<Stmt>) -> tree::Function {
    tree::Function {
        head: Head {
            at,
            name: format!("func_{at:06X}"),
            ..head()
        },
        body,
    }
}

/// A unit of one function, at 0x40, that makes a closure object in `local_0` and binds the lambda at 0x300 to it `times` times, and of the closure class of that lambda, which keeps a field of its object in a `local_0` of its own, `named` where given.
fn renaming_unit(times: usize, named: Option<&str>) -> Unit {
    let object = Var::Local(0);
    let mut body = vec![assign(object, Expr::NewObject(class(GENERATED)))];
    for _ in 0..times {
        let lambda = Expr::sugar(ExprSugar::Lambda, function(0x300));
        body.push(Stmt::Sugar(Box::new(Sugar::Group {
            kind: Group::Delegate,
            parts: vec![
                made_delegate(Var::Local(1)),
                bind(DELEGATE, Var::Local(1), var(object), lambda),
            ],
        })));
        body.push(eval(call(0x90, vec![var(Var::Local(1))])));
    }
    let field = Expr::Load {
        ty: Scalar::U64,
        addr: Box::new(var(Var::Param(0))),
        offset: 8,
    };
    let mut lambda = function_at(
        0x300,
        vec![
            assign(Var::Local(0), field),
            eval(call(0x80, vec![var(Var::Local(0)), var(Var::Param(1))])),
        ],
    );
    let info = VarInfo {
        name: named.map(str::to_owned),
        ..VarInfo::new(Width::Cell)
    };
    lambda.head.vars.insert(Var::Local(0), info);
    let mut unit = Unit::flat(PROGRAM, Vec::new(), vec![function_at(0x40, body)]);
    unit.classes.push(Class {
        key: TypeKey(0xC1),
        kind: ClassKind::Closure,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![Method {
            role: Role::Lambda,
            is_static: false,
            ..Method::free(lambda)
        }],
        nested: Vec::new(),
    });
    unit
}

/// The name the lambda of a [`renaming_unit`] gives its `local_0`, and whether its binder writes it in place.
fn renamed_and_sited(unit: &Unit, options: Options) -> (Option<String>, bool) {
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    let mut unit = unit.clone();
    renamed_in_place(&mut unit, &cx);
    let lambda = &unit.classes[0].methods[0].function;
    let name = lambda
        .head
        .vars
        .get(&Var::Local(0))
        .and_then(|info| info.name.clone());
    let mut bodies = print::Lambdas::new();
    bodies.insert(0x300, lambda);
    let sited = print::bound_in_place(&unit.functions[0].function, &bodies, &cx);
    (name, sited.contains(&0x300))
}

#[test]
fn a_lambdas_variable_is_not_renamed_to_a_name_its_binder_already_has() {
    let mut unit = renaming_unit(1, None);
    let taken = VarInfo {
        name: Some("local_0_000300".to_owned()),
        ..VarInfo::new(Width::Cell)
    };
    let binder = &mut unit.functions[0].function;
    binder.head.vars.insert(Var::Local(3), taken);
    binder.body.push(eval(call(0x91, vec![var(Var::Local(3))])));
    assert_eq!(renamed_and_sited(&unit, Options::default()), (None, false));
}

#[test]
fn a_lambdas_own_variable_named_as_the_object_a_lambda_binds_it_to_is_renamed_as_well() {
    let mut unit = renaming_unit(1, None);
    let binder = unit.functions.remove(0);
    unit.classes.push(Class {
        key: TypeKey(0xC2),
        kind: ClassKind::Closure,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![Method {
            role: Role::Lambda,
            is_static: false,
            ..binder
        }],
        nested: Vec::new(),
    });
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    renamed_in_place(&mut unit, &cx);
    let lambda = &unit.classes[0].methods[0].function;
    let name = lambda
        .head
        .vars
        .get(&Var::Local(0))
        .and_then(|info| info.name.clone());
    assert_eq!(name.as_deref(), Some("local_0_000300"));
}

#[test]
fn only_a_label_the_inlined_calls_hid_is_a_label_passed() {
    let label = tree::Label::Block(7);
    let hid = Stmt::Sugar(Box::new(Sugar::Hidden(vec![Stmt::Label(label)])));
    // A hidden label of no inlined call, such as an `await`'s, is no jump this can place.
    assert!(!forward_only(&[Stmt::Goto(label), hid.clone()]));
    let call = Stmt::Sugar(Box::new(Sugar::Inlined {
        test: None,
        helper: vec![Stmt::Goto(label)],
        rest: Vec::new(),
        end: label,
        number: 1,
        stop: None,
        returns: Vec::new(),
    }));
    assert!(forward_only(&[call, hid]));
}

#[test]
fn a_cached_instance_delegate_folds_to_field_coalesce_and_reads_back() {
    use crate::gta6::script::reparse;
    let d = Var::Local(2);
    let join = Var::Local(3);
    let load = field(P0, 0x28);
    let store = Stmt::Simple(ir::Stmt::Store {
        kind: StoreKind::Ref,
        addr: var(P0),
        offset: 0x28,
        value: var(d),
    });
    let mut made_arm = pair(d, var(P0), function(0x400));
    made_arm.push(store);
    made_arm.push(assign(join, var(d)));
    let kept_arm = vec![assign(join, load.clone())];
    let body = vec![Stmt::If {
        cond: Expr::binary(BinOp::Eq, load, Expr::Const(Const::i32(0))),
        then: made_arm,
        els: kept_arm,
    }];
    let (done, found) = rewritten(body, &[Pass::Lambdas, Pass::Delegates]);
    assert_eq!(found.kept, 1, "{found:?}");
    assert_eq!(found.cached, 0, "instance method is not a global lambda");
    let f = tree::Function {
        head: head(),
        body: done,
    };
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let mut text = String::new();
    print::function_in(&mut text, &f, &cx);
    assert!(
        text.contains("local_3 = p0.f_28 ??= p0.func_000400;"),
        "{text}"
    );
    reparse::agrees_source(&f, &text, cx.options, false)
        .expect("cached instance delegate reads back");
}

#[test]
fn a_lambda_body_with_forward_only_jumps_inlines_and_reads_back() {
    use crate::gta6::script::reparse;

    let label = tree::Label::At(0x90);
    let forward_body = vec![
        Stmt::If {
            cond: var(P1),
            then: vec![Stmt::Goto(label)],
            els: Vec::new(),
        },
        eval(call(0x100, vec![var(P1)])),
        Stmt::Label(label),
        eval(call(0x101, vec![var(P1)])),
    ];
    let mut lambda = lambda_body(Returns::Void, forward_body);
    lambda.head.at = 0x300;
    lambda.head.name = "func_000300".to_owned();
    assert!(matches!(inline(&lambda), Some(Inline::Block(_))));

    // Round-trip the inlined block lambda with forward `goto`/label through print + reparse.
    let c = Var::Local(0);
    let d = Var::Local(1);
    let binder_body = vec![
        assign(c, Expr::NewObject(class(GENERATED | CLASS))),
        Stmt::Sugar(Box::new(Sugar::Group {
            kind: Group::Delegate,
            parts: vec![
                made_delegate(d),
                bind(
                    DELEGATE,
                    d,
                    var(c),
                    Expr::sugar(ExprSugar::Lambda, function(0x300)),
                ),
            ],
        })),
        eval(call(0x90, vec![var(d)])),
    ];
    let binder = tree::Function {
        head: head(),
        body: binder_body,
    };
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let mut lambdas = print::Lambdas::new();
    lambdas.insert(0x300, &lambda);
    let sited = print::bound_in_place(&binder, &lambdas, &cx);
    assert!(sited.contains(&0x300));
    let mut text = String::new();
    print::method_in(
        &mut text,
        &Method::free(binder.clone()),
        None,
        0,
        &cx,
        &lambdas,
    );
    assert!(
        text.contains("goto label_000090;") && text.contains("label_000090: ;"),
        "{text}"
    );
    assert_eq!(
        reparse::agrees_source_binding(
            &binder, &text, cx.options, cx.project, &lambdas, &sited, &names,
        ),
        Ok(()),
        "{text}"
    );

    // ⚠ A `Sugar::Tail` is refused because `reparse::Held::lambda` does not apply tail-exit rewrites.
    let tail_body = vec![
        Stmt::If {
            cond: var(P1),
            then: vec![Stmt::Goto(label)],
            els: Vec::new(),
        },
        Stmt::Sugar(Box::new(Sugar::Tail {
            tail: vec![eval(call(0x100, vec![var(P1)])), Stmt::Return(None)],
            end: label,
            number: 1,
            fallen: true,
        })),
    ];
    assert_eq!(inline(&lambda_body(Returns::Void, tail_body)), None);

    // ⚠ A switch with a `goto` to a case-head label (`goto case`) is also refused.
    let case_label = tree::Label::At(0xA0);
    let switch_body = vec![Stmt::Switch {
        value: var(P1),
        cases: vec![
            tree::Case {
                labels: vec![Some(1)],
                body: vec![Stmt::Goto(case_label)],
            },
            tree::Case {
                labels: vec![Some(2)],
                body: vec![
                    Stmt::Label(case_label),
                    eval(call(0x100, vec![var(P1)])),
                    Stmt::Break,
                ],
            },
        ],
    }];
    assert_eq!(inline(&lambda_body(Returns::Void, switch_body)), None);
}

/// `if (cache != 0) { JOIN = cache; } else { d = holder.function; cache = d; JOIN = d; }`
fn kept_form(cache: u32, bound: u32) -> Vec<Stmt> {
    let taken = vec![assign(JOIN, var(global(cache)))];
    let made = making(cache, bound, delegate_of(bound), Some(JOIN));
    lazily(global(cache), taken, made)
}

/// The variable the delegate that binds the function at `bound` is made in.
fn delegate_of(bound: u32) -> Var {
    Var::Value {
        at: bound,
        index: 0,
    }
}

/// `d = new Delegate(); Ctor(d, holder, function); cache = d;`, then the copy to where the arms meet.
fn making(cache: u32, bound: u32, d: Var, join: Option<Var>) -> Vec<Stmt> {
    let mut arm = pair(d, holder(), function(bound));
    arm.push(assign(global(cache), var(d)));
    arm.extend(join.map(|join| assign(join, var(d))));
    arm
}
