use super::*;
use crate::gta6::script::cfg::{Block, Cfg, Terminator};
use crate::gta6::script::ir::{StoreKind, VarInfo, Width};
use crate::gta6::script::project::Signature;
use crate::gta6::script::{Names, Options};
use std::collections::BTreeMap;

const PROGRAM: u32 = 7;
/// A builtin type: the base of a class that derives from no script type.
const OBJECT: TypeKey = TypeKey(0x8000_0000);
const T1: TypeKey = TypeKey(0x11 << 40);
const T2: TypeKey = TypeKey(0x22 << 40);
const T3: TypeKey = TypeKey(0x33 << 40);
const T4: TypeKey = TypeKey(0x44 << 40);
const T5: TypeKey = TypeKey(0x55 << 40);

/// A type as a listing states it where an object of it is made.
fn vm_type(key: TypeKey, flags: u32) -> VmType {
    VmType {
        name: key.to_string(),
        byte_size: 24,
        id: 1,
        flags,
    }
}

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(PROGRAM, at)
}

fn head(at: u32, params: u32, returns: Returns) -> Head {
    Head {
        value_types: Default::default(),
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns,
        params,
        locals: 1,
        vars: BTreeMap::new(),
        incomplete: None,
    }
}

/// A function of two parameters whose one block holds `stmts`.
fn blocks(at: u32, returns: Returns, stmts: Vec<ir::Stmt>) -> cfg::Function {
    let block = Block {
        at: None,
        stmts,
        term: Terminator::Return(None),
    };
    cfg::Function {
        head: head(at, 2, returns),
        cfg: Cfg {
            blocks: vec![block],
        },
    }
}

fn function(at: u32, params: u32, body: Vec<Stmt>) -> tree::Function {
    tree::Function {
        head: head(at, params, Returns::Void),
        body,
    }
}

fn temp(n: u32) -> Var {
    Var::Value { at: n, index: 0 }
}

fn value(var: Var) -> Expr {
    Expr::Var(var)
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn make(target: Var, ty: &VmType) -> ir::Stmt {
    ir::Stmt::Assign {
        target,
        value: Expr::NewObject(ty.clone()),
    }
}

/// A store of the second parameter to four bytes at `offset` of the first.
fn writes(offset: u32) -> ir::Stmt {
    ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: p(0),
        offset,
        value: p(1),
    }
}

/// A function that only hands `first` and its second parameter to the function at `to`.
fn hands_on(at: u32, to: u32, first: Expr) -> cfg::Function {
    let handed = ir::Stmt::Eval(call(to, vec![first, p(1)]));
    blocks(at, Returns::Void, vec![handed])
}

/// A class of `PROGRAM` whose objects hold `byte_size` bytes after their header.
fn sized(base: TypeKey, byte_size: u32, slots: &[(u32, u32)]) -> TypeFacts {
    TypeFacts {
        byte_size,
        ..facts(Some(base), slots)
    }
}

/// What a project that states `types`, and the builtin type no script type is under, settles on from the code of `functions`.
fn settled(types: &[(TypeKey, TypeFacts)], functions: &[cfg::Function]) -> Project {
    let mut project = Project::default();
    project.types.insert(OBJECT, TypeFacts::default());
    project.types.extend(types.iter().cloned());
    for f in functions {
        of_function(&mut project, f);
    }
    settle(&mut project);
    project
}

/// A call of the program's own function at `at`.
fn call(at: u32, args: Vec<Expr>) -> Expr {
    let callee = Callee::Local {
        at,
        name: format!("func_{at:06X}"),
    };
    Expr::Call {
        callee,
        args,
        returns: None,
    }
}

/// A call of slot `slot` as the type `ty` declares it.
fn virtual_call(ty: TypeKey, slot: u32, args: Vec<Expr>) -> Expr {
    let callee = Callee::Virtual {
        class: ty.to_string(),
        method: format!("Method_{slot}"),
        ty: ty.to_string(),
        slot,
    };
    Expr::Call {
        callee,
        args,
        returns: None,
    }
}

fn eval(e: Expr) -> Stmt {
    Stmt::Simple(ir::Stmt::Eval(e))
}

fn method(owner: TypeKey, slot: Option<u32>) -> Member {
    Member {
        slot,
        ..provisional(owner, Role::Method)
    }
}

/// A type of `PROGRAM` with the functions at `slots` in its table.
fn facts(base: Option<TypeKey>, slots: &[(u32, u32)]) -> TypeFacts {
    TypeFacts {
        base,
        home: PROGRAM,
        slots: slots.iter().map(|&(slot, at)| (slot, key(at))).collect(),
        ..TypeFacts::default()
    }
}

/// `body` as `run` leaves it in a function of `PROGRAM`.
fn ran(body: &[Stmt], project: &Project, options: Options) -> Vec<Stmt> {
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    let mut f = function(0x100, 2, body.to_vec());
    run(&mut f, &cx, &mut Stats::default());
    f.body
}

fn unit_of(project: &Project, functions: Vec<tree::Function>, options: Options) -> Unit {
    let names = Names::default();
    let cx = Context::new(&names, project, options);
    unit(PROGRAM, Vec::new(), functions, &cx)
}

#[test]
fn a_function_bound_only_to_closure_objects_of_one_type_is_that_closures_lambda() {
    // A function that makes an object of `closure`, fills it and binds the function at 0x400 to
    // it by a method of builtin type `of`.
    let binds_by = |closure: &VmType, of: u32, then: Vec<ir::Stmt>| {
        let captured = ir::Stmt::Store {
            kind: StoreKind::Ref,
            addr: value(Var::Local(0)),
            offset: 8,
            value: p(0),
        };
        let target = Expr::cast(Scalar::U64, value(Var::Local(0)));
        let mut stmts = vec![make(Var::Local(0), closure), captured];
        stmts.extend(bind(temp(2), of, target, 0x400));
        stmts.extend(then);
        blocks(0x100, Returns::Void, stmts)
    };
    let binds = |closure: &VmType, then: Vec<ir::Stmt>| binds_by(closure, DELEGATE, then);
    let closure = vm_type(T1, GENERATED);
    let lambda = provisional(T1, Role::Lambda);

    // A lambda may return a value, which a constructor may not.
    let body = blocks(0x400, Returns::Cell, Vec::new());
    assert_eq!(
        said_of(&[binds(&closure, Vec::new()), body.clone()], 0x400),
        Some(lambda.clone())
    );

    // ⚠ No name says what binds: a method of another builtin type than the object made binds nothing.
    let other = binds_by(&closure, DELEGATE + 1, Vec::new());
    assert_eq!(said_of(&[other], 0x400), None);
    // A type the compiler did not make is no closure.
    let plain = vm_type(T1, 0);
    assert_eq!(said_of(&[binds(&plain, Vec::new())], 0x400), None);
    // The variable bound may hold something other than the object made where it is bound.
    let reassigned = ir::Stmt::Assign {
        target: Var::Local(0),
        value: p(1),
    };
    let mut before = binds(&closure, Vec::new());
    if let Some(block) = before.cfg.blocks.first_mut() {
        block.stmts.insert(2, reassigned.clone());
    }
    assert_eq!(said_of(&[before], 0x400), None);
    // Assigned again after it is bound, in its block it held the object made where it was.
    let after = binds(&closure, vec![reassigned]);
    assert_eq!(
        said_of(&[after.clone(), body.clone()], 0x400),
        Some(lambda.clone())
    );
    // ⚠ Not where a call handed an address, or a variable that may hold one, or a store through
    // one, may write it between the making and the binding, once an address of it, or of a
    // variable below it, is taken anywhere.
    let lower = |var: u32| {
        ir::Stmt::Eval(call(
            0x500,
            vec![Expr::AddrOf {
                var: Var::Local(var),
                cell: 0,
            }],
        ))
    };
    let mut reached = after.clone();
    if let Some(block) = reached.cfg.blocks.first_mut() {
        block.stmts.push(lower(0));
    }
    assert_eq!(
        said_of(&[reached, body.clone()], 0x400),
        Some(lambda.clone())
    );
    let ran = ir::Stmt::Eval(call(0x510, vec![value(Var::Local(3))]));
    let through = ir::Stmt::Store {
        kind: StoreKind::U64,
        addr: value(Var::Local(3)),
        offset: 0,
        value: p(1),
    };
    for between in [ran, through, lower(0)] {
        let mut written = after.clone();
        if let Some(block) = written.cfg.blocks.first_mut() {
            block.stmts.insert(0, lower(0));
            block.stmts.insert(2, between.clone());
        }
        assert_eq!(said_of(&[written, body.clone()], 0x400), None);
    }
    // A call handed only values, where no address of the function's was handed or stored
    // before, may write through none.
    let valued = |handed_before: bool| {
        let mut valued = after.clone();
        if let Some(block) = valued.cfg.blocks.first_mut() {
            block
                .stmts
                .insert(1, ir::Stmt::Eval(call(0x510, vec![p(1)])));
            match handed_before {
                true => block.stmts.insert(0, lower(0)),
                false => block.stmts.push(lower(0)),
            }
        }
        valued
    };
    assert_eq!(
        said_of(&[valued(false), body.clone()], 0x400),
        Some(lambda.clone())
    );
    // ⚠ One handed before may have been kept, and any call may write through it.
    assert_eq!(said_of(&[valued(true), body.clone()], 0x400), None);
    // An address of a variable below it taken before the making, with nothing run between the
    // making and the binding that may write through it.
    let mut before_made = after.clone();
    if let Some(block) = before_made.cfg.blocks.first_mut() {
        block.stmts.insert(0, lower(0));
    }
    assert_eq!(
        said_of(&[before_made, body.clone()], 0x400),
        Some(lambda.clone())
    );
    // A box only reads what stands at the address it is given.
    let boxed = ir::Stmt::Eval(Expr::Call {
        callee: Callee::Intrinsic {
            name: "box_at".to_owned(),
            ty: None,
            wrapper: None,
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(0),
            cell: 0,
        }],
        returns: Some(1),
    });
    let mut read = after;
    if let Some(block) = read.cfg.blocks.first_mut() {
        block.stmts.push(boxed);
    }
    assert_eq!(said_of(&[read, body.clone()], 0x400), Some(lambda.clone()));
    // A copy of the variable holds the object it holds.
    let copied = {
        let captured = ir::Stmt::Store {
            kind: StoreKind::Ref,
            addr: value(Var::Local(0)),
            offset: 8,
            value: p(0),
        };
        let copy = ir::Stmt::Assign {
            target: Var::Local(1),
            value: value(Var::Local(0)),
        };
        let other = ir::Stmt::Assign {
            target: Var::Local(1),
            value: p(1),
        };
        let mut stmts = vec![other, make(Var::Local(0), &closure), captured, copy];
        stmts.extend(bind(temp(2), DELEGATE, value(Var::Local(1)), 0x400));
        blocks(0x100, Returns::Void, stmts)
    };
    assert_eq!(
        said_of(&[copied, body.clone()], 0x400),
        Some(lambda.clone())
    );
    // The function is also called like any other, and handed the first parameter of a function no type claims.
    for first in [p(1), p(0)] {
        let called = ir::Stmt::Eval(call(0x400, vec![first]));
        assert_eq!(said_of(&[binds(&closure, vec![called])], 0x400), None);
    }
    // It is bound to closure objects of two types.
    let second = vm_type(T2, GENERATED);
    let both = [binds(&closure, Vec::new()), binds(&second, Vec::new())];
    assert_eq!(said_of(&both, 0x400), None);
}

#[test]
fn parts_say_the_same_of_a_function_whatever_order_they_arrive_in() {
    // One program's part: an object of `ty` made and the function at 0x200 run on it.
    let part = |ty: TypeKey| {
        let run = ir::Stmt::Eval(call(0x200, vec![value(temp(1))]));
        let stmts = vec![make(temp(1), &vm_type(ty, 0)), run];
        let mut project = Project::default();
        of_function(&mut project, &blocks(0x100, Returns::Void, stmts));
        project
    };
    let merged = |types: &[TypeKey]| {
        let mut project = Project::default();
        for ty in types {
            absorb(&mut project, &mut part(*ty));
        }
        settle(&mut project);
        project.members.get(&key(0x200)).cloned()
    };

    assert_eq!(merged(&[T1, T1]), Some(provisional(T1, Role::Constructor)));
    // A second type in any one part is final, wherever that part comes.
    for order in [[T1, T1, T2], [T1, T2, T1], [T2, T1, T1]] {
        assert_eq!(merged(&order), None, "{order:?}");
    }
}

#[test]
fn a_slot_of_a_type_nothing_states_reads_as_a_method_only_on_an_object_of_that_type() {
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::default());
    let slot = virtual_call(T1, 0, vec![Expr::cast(Scalar::U64, p(1))]);
    // The call as `run` leaves it where the receiver is known to hold `kind`.
    let on = |kind: Kind| {
        let mut f = function(0x100, 2, vec![eval(slot.clone())]);
        let info = VarInfo {
            width: Width::Cell,
            kind,
            name: None,
            single: false,
        };
        f.head.vars.insert(Var::Param(1), info);
        run(&mut f, &cx, &mut Stats::default());
        f.body
    };

    let read = eval(Expr::sugar(ExprSugar::Method, slot.clone()));
    assert_eq!(on(Kind::Object(T1.to_string())), [read]);
    assert_eq!(on(Kind::Object(T2.to_string())), [eval(slot.clone())]);
    assert_eq!(on(Kind::Unknown), [eval(slot.clone())]);
}

#[test]
fn a_local_an_earlier_locals_address_reaches_no_byte_of_is_constructed_in_one_new() {
    let mut project = Project::default();
    project
        .members
        .insert(key(0x200), provisional(T1, Role::Constructor));
    let options = Options::default().without(Pass::Receivers);
    let object = Var::Local(3);
    let made = make(object, &vm_type(T1, 0));
    let ctor = ir::Stmt::Eval(call(0x200, vec![value(object), p(0)]));
    // A statement before the two that hands `first` to the function at 0x500.
    let after = |first: Expr| {
        vec![
            eval(call(0x500, vec![first])),
            Stmt::Simple(made.clone()),
            Stmt::Simple(ctor.clone()),
        ]
    };
    let address = Expr::AddrOf {
        var: Var::Local(1),
        cell: 0,
    };
    let read = |ty: Scalar, offset: u32| Expr::Load {
        ty,
        addr: Box::new(address.clone()),
        offset,
    };

    // The read is of bytes 16 to 20, which are local 2's; local 3 is bytes 24 to 32.
    let body = after(read(Scalar::I32, 8));
    let parts = vec![made.clone(), ctor.clone()];
    let kind = Group::Construct;
    let group = Stmt::Sugar(Box::new(Sugar::Group { kind, parts }));
    let done = ran(&body, &project, options);
    assert_eq!(done, [body[0].clone(), group]);
    assert_eq!(tree::desugar(done), body);
    // A read that reaches local 3, and the address handed on, leave the two statements.
    for first in [read(Scalar::I64, 16), address.clone()] {
        let left = after(first.clone());
        assert_eq!(ran(&left, &project, options), left, "{first:?}");
    }
    // The address handed to a function the project says touches its eight bytes alone and keeps nothing.
    let mut bounded = project.clone();
    let param = crate::gta6::script::project::Param {
        kind: Kind::Pointer,
        cells: 1,
    };
    let signature = Signature {
        params: vec![param],
        returns: 0,
        result: Kind::Unknown,
    };
    bounded.signatures.insert(key(0x500), signature);
    let first = crate::gta6::script::project::reach::Reach {
        bytes: 8,
        dies: true,
        ..Default::default()
    };
    bounded
        .reach
        .insert(key(0x500), BTreeMap::from([(0, first)]));
    let handed = after(address.clone());
    let parts = vec![made.clone(), ctor.clone()];
    let group = Stmt::Sugar(Box::new(Sugar::Group { kind, parts }));
    assert_eq!(ran(&handed, &bounded, options), [handed[0].clone(), group]);
}

#[test]
fn a_construction_in_the_outermost_list_an_address_taken_only_after_it_may_reach_is_one_new() {
    let mut project = Project::default();
    project
        .members
        .insert(key(0x200), provisional(T1, Role::Constructor));
    let options = Options::default().without(Pass::Receivers);
    let object = Var::Local(3);
    let making = make(object, &vm_type(T1, 0));
    let running = ir::Stmt::Eval(call(0x200, vec![value(object), p(0)]));
    let made = Stmt::Simple(making.clone());
    let ctor = Stmt::Simple(running.clone());
    // An earlier local's address handed to a function nothing bounds: it may reach local 3.
    let address = Expr::AddrOf {
        var: Var::Local(1),
        cell: 0,
    };
    let handed = eval(call(0x500, vec![address.clone()]));
    let kind = Group::Construct;
    let parts = vec![making, running];
    let group = Stmt::Sugar(Box::new(Sugar::Group { kind, parts }));

    let body = vec![made.clone(), ctor.clone(), handed.clone()];
    let done = ran(&body, &project, options);
    assert_eq!(done, [group, handed.clone()]);
    assert_eq!(tree::desugar(done), body);
    let off = options.without(Pass::Constructors);
    assert_eq!(ran(&body, &project, off), body);

    let label = tree::Label::Block(1);
    let cond = p(1);
    let with_it = vec![value(object), address.clone()];
    let by_the_call = Stmt::Simple(ir::Stmt::Eval(call(0x200, with_it)));
    for left in [
        // The address taken before, or handed to the constructor itself.
        vec![handed.clone(), made.clone(), ctor.clone()],
        vec![made.clone(), by_the_call],
        // A jump or a label may run the address's statement before the two.
        vec![
            made.clone(),
            ctor.clone(),
            handed.clone(),
            Stmt::Goto(label),
        ],
        vec![
            Stmt::Label(label),
            made.clone(),
            ctor.clone(),
            handed.clone(),
        ],
        // A loop may run the two again after the address; a list inside one is not looked at.
        vec![Stmt::While {
            cond: cond.clone(),
            body: vec![made.clone(), ctor.clone(), handed.clone()],
        }],
        vec![
            Stmt::If {
                cond: cond.clone(),
                then: vec![made.clone(), ctor.clone()],
                els: Vec::new(),
            },
            handed.clone(),
        ],
    ] {
        assert_eq!(ran(&left, &project, options), left, "{left:?}");
    }
}

/// A program of two classes, a closure, a struct and a free function, and what a project proves of them.
fn program() -> (Project, Vec<tree::Function>) {
    let mut project = Project::default();
    project.types.insert(T1, facts(Some(OBJECT), &[(4, 0x100)]));
    project.types.insert(T2, facts(Some(T1), &[(4, 0x200)]));
    let closure = TypeFacts {
        flags: GENERATED,
        ..facts(Some(OBJECT), &[])
    };
    project.types.insert(T3, closure);
    // A struct of the program that only states a field, and a type another program states.
    let of_struct = TypeFacts {
        flags: STRUCT,
        ..facts(None, &[])
    };
    project.types.insert(T4, of_struct);
    let elsewhere = TypeFacts {
        home: PROGRAM + 1,
        ..facts(None, &[])
    };
    project.types.insert(T5, elsewhere);
    let field = FieldFacts {
        offset: 8,
        bytes: 4,
        kind: Kind::I32,
    };
    for ty in [T1, T4, T5] {
        project.fields.insert(ty, vec![field.clone()]);
    }
    project.members.insert(key(0x100), method(T1, Some(4)));
    project.members.insert(key(0x110), method(T1, None));
    project.members.insert(key(0x120), method(T1, None));
    project.members.insert(key(0x200), method(T2, Some(4)));
    let lambda = provisional(T3, Role::Lambda);
    project.members.insert(key(0x400), lambda);
    // A note the gathering left, which no settling took away.
    project.members.insert(key(0x500), disputed());

    let makes = Stmt::Simple(make(temp(1), &vm_type(T3, GENERATED)));
    let load = Expr::Load {
        ty: Scalar::I32,
        addr: Box::new(p(0)),
        offset: 8,
    };
    let functions = vec![
        function(0x100, 1, vec![makes]),
        function(0x110, 1, vec![Stmt::Return(Some(load))]),
        function(0x120, 2, vec![stores(8)]),
        function(0x200, 1, Vec::new()),
        function(0x400, 1, Vec::new()),
        function(0x500, 1, Vec::new()),
    ];
    (project, functions)
}

/// A setter's one statement: the second parameter stored to four bytes at `offset` of the first.
fn stores(offset: u32) -> Stmt {
    Stmt::Simple(ir::Stmt::Store {
        kind: StoreKind::I32,
        addr: p(0),
        offset,
        value: p(1),
    })
}

#[test]
fn nesting_stops_at_what_is_not_proved() {
    let nested = |functions: Vec<tree::Function>| {
        let (project, _) = program();
        let done = unit_of(&project, functions, Options::default());
        done.classes[0].nested.len()
    };
    let (_, functions) = program();
    assert_eq!(nested(functions.clone()), 1);
    // A method of a second class makes the closure's objects too.
    let mut shared = functions.clone();
    shared[3].body = functions[0].body.clone();
    assert_eq!(nested(shared), 0);
}

#[test]
fn what_two_parts_gathered_of_receivers_is_settled_together() {
    let types = [(T1, sized(OBJECT, 24, &[(4, 0x100), (5, 0x110)]))];
    // One part holds the function and one member that hands it its receiver, the other a second member.
    let part = |functions: &[cfg::Function]| {
        let mut project = Project::default();
        for f in functions {
            of_function(&mut project, f);
        }
        project
    };
    let works = blocks(0x200, Returns::Void, vec![writes(8)]);
    let merged = |second: cfg::Function| {
        let mut project = Project::default();
        project.types.insert(OBJECT, TypeFacts::default());
        project.types.extend(types.iter().cloned());
        let first = [hands_on(0x100, 0x200, p(0)), works.clone()];
        for mut part in [part(&first), part(&[second])] {
            absorb(&mut project, &mut part);
        }
        settle(&mut project);
        project.members.get(&key(0x200)).cloned()
    };

    assert_eq!(merged(hands_on(0x110, 0x200, p(0))), Some(method(T1, None)));
    // What the second part saw refuses it, whichever part holds the function itself.
    assert_eq!(merged(hands_on(0x300, 0x200, p(0))), None);
    assert_eq!(merged(hands_on(0x110, 0x200, p(1))), None);
}

#[test]
fn a_reference_whatever_its_flags_and_a_first_parameter_of_several_cells_prove_no_member() {
    let types = [(T1, sized(OBJECT, 24, &[(4, 0x100)]))];
    let works = blocks(0x200, Returns::Void, vec![writes(8)]);
    let said = |functions: &[cfg::Function]| {
        let project = settled(&types, functions);
        project.members.get(&key(0x200)).cloned()
    };
    let handed = hands_on(0x100, 0x200, p(0));
    assert_eq!(
        said(&[handed.clone(), works.clone()]),
        Some(method(T1, None))
    );

    // The top byte of a reference holds its flags.
    let flagged = ir::Stmt::Assign {
        target: Var::Local(0),
        value: Expr::FunctionRef {
            program: PROGRAM,
            at: 0x200 | 0x0100_0000,
        },
    };
    let refers = blocks(0x300, Returns::Void, vec![flagged]);
    assert_eq!(said(&[handed.clone(), works.clone(), refers]), None);
    // Its first parameter is a value of two cells.
    let mut wide = works;
    let info = VarInfo {
        width: Width::Cells,
        kind: Kind::Unknown,
        name: None,
        single: false,
    };
    wide.head.vars.insert(Var::Param(0), info);
    assert_eq!(said(&[handed, wide]), None);
}

#[test]
fn a_call_of_an_accessor_on_its_receiver_reads_as_the_use_of_its_property() {
    let builtin = |path: &str, args: Vec<Expr>, returns: u32| Expr::Call {
        callee: Callee::Builtin {
            path: path.to_owned(),
            ty: 3,
            method: 1,
        },
        args,
        returns: Some(returns),
    };
    let get = builtin("Example.Thing.get_Zorp", vec![p(1)], 1);
    let set = builtin("Example.Thing.set_Zorp", vec![p(1), p(0)], 0);
    let as_property = |e: Expr| Expr::sugar(ExprSugar::Property, e);
    let taken = |value: Expr| {
        Stmt::Simple(ir::Stmt::Assign {
            target: Var::Local(0),
            value,
        })
    };
    let empty = Project::empty();

    // A getter whose value is taken or dropped, and a setter that is a statement of its own.
    let body = vec![taken(get.clone()), eval(get.clone()), eval(set.clone())];
    let done = ran(&body, empty, Options::default());
    let read = vec![
        taken(as_property(get.clone())),
        eval(as_property(get.clone())),
        eval(as_property(set.clone())),
    ];
    assert_eq!(done, read);
    // The readings come off again, and none is made with the name off.
    assert_eq!(tree::desugar(done), body);
    let off = Options::default().without(Pass::Properties);
    assert_eq!(ran(&body, empty, off), body);
    // A setter whose value is taken, accessors of other shapes, and a value's getter handed an
    // address inside a variable.
    let place = Expr::AddrOf {
        var: Var::Local(1),
        cell: 1,
    };
    for left in [
        taken(builtin("Example.Thing.get_Zorp", vec![place], 1)),
        Stmt::Return(Some(set)),
        eval(builtin("Example.Thing.set_Zorp", vec![p(1), p(0), p(0)], 0)),
        taken(builtin("Example.Thing.get_Zorp", vec![p(1), p(0)], 1)),
        taken(builtin("Example.Thing.get_Zorp", vec![p(1)], 0)),
    ] {
        assert_eq!(
            ran(std::slice::from_ref(&left), empty, Options::default()),
            [left]
        );
    }

    // A script's function, by the user's name and on a receiver it is proved a method of, is the
    // use of its property as much; one not proved a method is called by its name.
    let mut project = Project::default();
    project.types.insert(T1, facts(Some(OBJECT), &[]));
    project.members.insert(key(0x300), method(T1, None));
    let yields = Signature {
        returns: 1,
        ..Signature::default()
    };
    project.signatures.insert(key(0x300), yields);
    let mut names = Names::default();
    names.functions.insert(key(0x300), "get_Zorp".to_owned());
    let cx = Context::new(&names, &project, Options::default());
    let mut got = call(0x300, vec![p(0)]);
    if let Expr::Call { returns, .. } = &mut got {
        *returns = Some(1);
    }
    let mut f = function(0x100, 2, vec![Stmt::Return(Some(got.clone()))]);
    run(&mut f, &cx, &mut Stats::default());
    let as_property = Expr::sugar(ExprSugar::Property, got.clone());
    assert_eq!(f.body, [Stmt::Return(Some(as_property))]);
    let unnamed = ran(
        &[Stmt::Return(Some(got.clone()))],
        &project,
        Options::default(),
    );
    let as_method = Expr::sugar(ExprSugar::Method, got.clone());
    assert_eq!(unnamed, [Stmt::Return(Some(as_method))]);
    project.members.clear();
    let cx = Context::new(&names, &project, Options::default());
    let mut f = function(0x100, 2, vec![Stmt::Return(Some(got.clone()))]);
    run(&mut f, &cx, &mut Stats::default());
    assert_eq!(f.body, [Stmt::Return(Some(got))]);
}

#[test]
fn a_slot_a_list_names_as_one_of_both_accessors_of_a_property_is_declared_a_method_and_its_calls_read_as_the_property(
) {
    // ⚠ Declared as a property, a getter and its setter would be two members of one name, and the
    // setter's body could hold a local written as its `value`.
    let mut project = Project::default();
    // T2 is a class, and T3 one made from it; the functions at 0x110 and 0x120 fill T2's slots 3 and 4.
    project.types.insert(T2, facts(Some(OBJECT), &[]));
    project.types.insert(T3, facts(Some(T2), &[]));
    project.members.insert(key(0x110), method(T2, Some(3)));
    project.members.insert(key(0x120), method(T2, Some(4)));
    let through = |slot: u32, args: Vec<Expr>, returns: u32| Expr::Call {
        callee: Callee::Virtual {
            class: T3.to_string(),
            method: format!("Method_{slot}"),
            ty: T3.to_string(),
            slot,
        },
        args,
        returns: Some(returns),
    };
    let get = through(3, vec![p(1)], 1);
    let set = through(4, vec![p(1), p(0)], 0);
    let taken = |value: Expr| {
        Stmt::Simple(ir::Stmt::Assign {
            target: Var::Local(0),
            value,
        })
    };
    let body = vec![taken(get.clone()), eval(set.clone())];
    let read = |names: &Names, options: Options| {
        let cx = Context::new(names, &project, options);
        let mut f = function(0x100, 2, body.clone());
        run(&mut f, &cx, &mut Stats::default());
        f.body
    };
    let getter = tree::Function {
        head: head(0x110, 1, Returns::Cell),
        body: Vec::new(),
    };
    let functions = vec![getter, function(0x120, 2, Vec::new())];
    let roles = |names: &Names, options: Options| {
        let cx = Context::new(names, &project, options);
        let done = unit(PROGRAM, Vec::new(), functions.clone(), &cx);
        methods(&done.classes[0])
    };
    let as_method = |e: Expr| Expr::sugar(ExprSugar::Method, e);

    let mut names = Names::default();
    names.methods.insert((T2, 3), "get_Zorp".to_owned());
    names.methods.insert((T2, 4), "set_Zorp".to_owned());
    let as_property = |e: Expr| Expr::sugar(ExprSugar::Property, e);
    let used = vec![
        taken(as_property(get.clone())),
        eval(as_property(set.clone())),
    ];
    let calls = vec![taken(as_method(get.clone())), eval(as_method(set.clone()))];
    let plain = [(0x110, Role::Method, false), (0x120, Role::Method, false)];
    assert_eq!(read(&names, Options::default()), used);
    let off = Options::default().without(Pass::Properties);
    assert_eq!(read(&names, off), calls);
    for options in [Options::default(), off] {
        assert_eq!(roles(&names, options), plain);
    }
}

#[test]
fn a_function_bound_in_another_block_to_what_every_way_there_left_a_closure_object_is_its_lambda() {
    let closure = vm_type(T1, GENERATED);
    let block = |stmts: Vec<ir::Stmt>, term: Terminator| Block {
        at: None,
        stmts,
        term,
    };
    let other = ir::Stmt::Assign {
        target: Var::Local(0),
        value: p(1),
    };
    let bound = || bind(temp(2), DELEGATE, value(Var::Local(0)), 0x400).to_vec();
    // The object made in the first block, bound in the block one branch goes to; the other
    // branch, which binds nothing, assigns the variable something else.
    let binder = |joined: bool| {
        let branch = Terminator::Branch {
            cond: p(1),
            then: 1,
            els: 2,
        };
        let mut blocks = vec![block(vec![make(Var::Local(0), &closure)], branch)];
        match joined {
            false => {
                blocks.push(block(bound(), Terminator::Return(None)));
                blocks.push(block(vec![other.clone()], Terminator::Return(None)));
            }
            // ⚠ Both branches go on to the binding, one with the variable assigned again.
            true => {
                blocks.push(block(vec![other.clone()], Terminator::Jump(3)));
                blocks.push(block(Vec::new(), Terminator::Jump(3)));
                blocks.push(block(bound(), Terminator::Return(None)));
            }
        }
        cfg::Function {
            head: head(0x100, 2, Returns::Void),
            cfg: Cfg { blocks },
        }
    };
    let body = blocks(0x400, Returns::Cell, Vec::new());
    let lambda = provisional(T1, Role::Lambda);
    assert_eq!(said_of(&[binder(false), body.clone()], 0x400), Some(lambda));
    assert_eq!(said_of(&[binder(true), body], 0x400), None);
}

#[test]
fn a_call_in_a_branchs_test_handed_the_bound_variables_address_disputes_the_lambda() {
    let closure = vm_type(T1, GENERATED);
    let handed = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    // The object made, then a branch on a call handed its variable's address, then the binding.
    let binder = |cond: Expr| {
        let made = Block {
            at: None,
            stmts: vec![make(Var::Local(0), &closure)],
            term: Terminator::Branch {
                cond,
                then: 1,
                els: 2,
            },
        };
        let bound = Block {
            at: None,
            stmts: bind(temp(2), DELEGATE, value(Var::Local(0)), 0x400).to_vec(),
            term: Terminator::Return(None),
        };
        let other = Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(None),
        };
        cfg::Function {
            head: head(0x100, 2, Returns::Void),
            cfg: Cfg {
                blocks: vec![made, bound, other],
            },
        }
    };
    let body = blocks(0x400, Returns::Cell, Vec::new());
    let lambda = provisional(T1, Role::Lambda);
    assert_eq!(said_of(&[binder(p(1)), body.clone()], 0x400), Some(lambda));
    // ⚠ The call may write another object into local_0 through its address.
    assert_eq!(
        said_of(&[binder(call(0x500, vec![handed])), body], 0x400),
        None
    );
}

#[test]
fn a_variable_a_lower_variables_address_reaches_is_not_trusted_by_its_every_assignment_past_a_call()
{
    let closure = vm_type(T1, GENERATED);
    let handed = Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    };
    let bound = || bind(temp(2), DELEGATE, value(Var::Local(1)), 0x400);
    let called = ir::Stmt::Eval(call(0x500, vec![handed]));
    let body = blocks(0x400, Returns::Cell, Vec::new());
    let lambda = provisional(T1, Role::Lambda);
    // local_1, assigned only the object, made after the call: it holds the object.
    let mut after = vec![called.clone(), make(Var::Local(1), &closure)];
    after.extend(bound());
    let after = blocks(0x100, Returns::Void, after);
    assert_eq!(said_of(&[after, body.clone()], 0x400), Some(lambda.clone()));
    // ⚠ Made before a call handed &local_0, which by the reach rule may write local_1.
    let mut before = vec![make(Var::Local(1), &closure), called.clone()];
    before.extend(bound());
    let before = blocks(0x100, Returns::Void, before);
    assert_eq!(said_of(&[before, body.clone()], 0x400), None);
    // A variable assigned what takes no address holds none: a call handed it writes nothing of
    // the function's, but one handed a variable assigned an address may.
    let kept = |value: Expr| {
        let assigned = ir::Stmt::Assign {
            target: Var::Local(2),
            value,
        };
        let handed = ir::Stmt::Eval(call(0x700, vec![Expr::Var(Var::Local(2))]));
        let mut stmts = vec![make(Var::Local(1), &closure), assigned, handed];
        stmts.extend(bound());
        stmts.push(called.clone());
        blocks(0x100, Returns::Void, stmts)
    };
    let fresh = kept(call(0x600, vec![p(1)]));
    assert_eq!(said_of(&[fresh, body.clone()], 0x400), Some(lambda));
    let address = kept(Expr::AddrOf {
        var: Var::Local(0),
        cell: 0,
    });
    assert_eq!(said_of(&[address, body], 0x400), None);
}

/// The index of the builtin type the delegates of these tests are objects of.
const DELEGATE: u32 = 2;

/// A delegate made into `held`, then bound to `target` and the function at `at` by a method of builtin type `of`.
// The call is spelled as a compiled program spells it: by the two numbers, with no name.
fn bind(held: Var, of: u32, target: Expr, at: u32) -> [ir::Stmt; 2] {
    let ctor = Callee::Builtin {
        path: format!("type_{:08X}.Method_0", BUILTIN | of),
        ty: of,
        method: 0,
    };
    let bound = Expr::FunctionRef {
        program: PROGRAM,
        at,
    };
    let bind = Expr::Call {
        callee: ctor,
        args: vec![value(held), target, bound],
        returns: None,
    };
    [make(held, &builtin_type(DELEGATE)), ir::Stmt::Eval(bind)]
}

/// A builtin type as a program with no names list spells it where an object of it is made.
fn builtin_type(index: u32) -> VmType {
    let id = BUILTIN | index;
    VmType {
        name: TypeKey(u64::from(id)).to_string(),
        byte_size: 48,
        id,
        flags: 0,
    }
}

/// What a project settles on for the function at `at` from the code of `functions` alone.
fn said_of(functions: &[cfg::Function], at: u32) -> Option<Member> {
    let mut project = Project::default();
    for f in functions {
        of_function(&mut project, f);
    }
    settle(&mut project);
    project.members.get(&key(at)).cloned()
}

/// Each method of a class: its offset, its role and whether it overrides.
fn methods(class: &Class) -> Vec<(u32, Role, bool)> {
    let method = |m: &Method| (m.function.head.at, m.role, m.overrides);
    class.methods.iter().map(method).collect()
}

#[test]
fn a_struct_helper_handed_this_by_its_struct_methods_attaches_and_rewrites_calls_on_this() {
    let mut project = Project::default();
    let struct_ty = TypeFacts {
        byte_size: 0x28,
        flags: STRUCT,
        home: PROGRAM,
        slots: BTreeMap::from([(8, key(0x100))]),
        ..TypeFacts::default()
    };
    project.types.insert(T1, struct_ty);

    // Slot method 0x100 on struct T1 calls helper 0x200 passing `this` (p0) and p1.
    let slot_fn = blocks(
        0x100,
        Returns::Void,
        vec![ir::Stmt::Eval(call(0x200, vec![p(0), p(1)]))],
    );
    // Helper 0x200 writes offset 0x20 (within 0x28 struct byte_size, no header).
    let helper_fn = blocks(
        0x200,
        Returns::Void,
        vec![ir::Stmt::Store {
            kind: StoreKind::I32,
            addr: p(0),
            offset: 0x20,
            value: p(1),
        }],
    );
    of_function(&mut project, &slot_fn);
    of_function(&mut project, &helper_fn);
    settle(&mut project);
    assert_eq!(
        project.members.get(&key(0x200)),
        Some(&provisional(T1, Role::Method))
    );

    // Inside slot method 0x100 of the same struct, `func_000200(this, p1)` becomes `this.func_000200(p1)`.
    let names = Names::default();
    let cx = Context::new(&names, &project, Options::default());
    let mut tree_fn = tree::Function {
        head: head(0x100, 2, Returns::Void),
        body: vec![Stmt::Simple(ir::Stmt::Eval(call(0x200, vec![p(0), p(1)])))],
    };
    let mut stats = Stats::default();
    run(&mut tree_fn, &cx, &mut stats);
    assert_eq!(
        tree_fn.body,
        vec![Stmt::Simple(ir::Stmt::Eval(Expr::sugar(
            ExprSugar::Method,
            call(0x200, vec![p(0), p(1)]),
        )))]
    );

    // A helper reaching past `byte_size` does not attach to the struct.
    let mut too_big = project.clone();
    too_big.members.clear();
    too_big.classes_state = None;
    let oob_helper = blocks(
        0x210,
        Returns::Void,
        vec![ir::Stmt::Store {
            kind: StoreKind::I32,
            addr: p(0),
            offset: 0x28,
            value: p(1),
        }],
    );
    let slot_oob = blocks(
        0x100,
        Returns::Void,
        vec![ir::Stmt::Eval(call(0x210, vec![p(0), p(1)]))],
    );
    of_function(&mut too_big, &slot_oob);
    of_function(&mut too_big, &oob_helper);
    settle(&mut too_big);
    assert_eq!(too_big.members.get(&key(0x210)), None);
}

#[test]
fn closed_generic_struct_and_own_closed_generic_class_declare_while_open_and_foreign_block() {
    const T6: TypeKey = TypeKey(0x66 << 40);
    const GEN_DEF: TypeKey = TypeKey(0x77 << 40);
    // Closed generic struct homed in PROGRAM (parameters == 0, generic.is_some()).
    let closed_struct = TypeFacts {
        byte_size: 0x28,
        flags: STRUCT,
        home: PROGRAM,
        generic: Some((GEN_DEF, vec![T4])),
        slots: BTreeMap::from([(8, key(0x100))]),
        ..TypeFacts::default()
    };
    // Closed generic class homed in PROGRAM.
    let closed_class = TypeFacts {
        generic: Some((GEN_DEF, vec![T4])),
        ..sized(OBJECT, 24, &[(4, 0x110)])
    };
    // Open generic class homed in PROGRAM (parameters > 0).
    let open_class = TypeFacts {
        parameters: 1,
        ..sized(OBJECT, 24, &[(4, 0x120)])
    };
    // Open generic struct homed in PROGRAM (parameters > 0).
    let open_struct = TypeFacts {
        byte_size: 0x28,
        flags: STRUCT,
        home: PROGRAM,
        parameters: 1,
        slots: BTreeMap::from([(8, key(0x130))]),
        ..TypeFacts::default()
    };
    // Foreign closed generic base (home != PROGRAM, generic.is_some()), derived by an own class.
    let foreign_base = TypeFacts {
        byte_size: 24,
        base: Some(OBJECT),
        home: PROGRAM + 1,
        generic: Some((GEN_DEF, vec![T4])),
        ..TypeFacts::default()
    };
    let derived_from_foreign = sized(T5, 24, &[(4, 0x140)]);

    let types = [
        (T1, closed_struct),
        (T2, closed_class),
        (T3, open_class),
        (T4, open_struct),
        (T5, foreign_base),
        (T6, derived_from_foreign),
    ];
    let functions = [
        hands_on(0x100, 0x200, p(0)),
        blocks(0x200, Returns::Void, vec![writes(0x20)]),
        hands_on(0x110, 0x210, p(0)),
        blocks(0x210, Returns::Void, vec![writes(8)]),
        hands_on(0x120, 0x220, p(0)),
        blocks(0x220, Returns::Void, vec![writes(8)]),
        hands_on(0x130, 0x230, p(0)),
        blocks(0x230, Returns::Void, vec![writes(0x20)]),
        hands_on(0x140, 0x240, p(0)),
        blocks(0x240, Returns::Void, vec![writes(8)]),
    ];
    let project = settled(&types, &functions);
    assert_eq!(project.members.get(&key(0x200)), Some(&method(T1, None)));
    assert_eq!(project.members.get(&key(0x210)), Some(&method(T2, None)));
    assert_eq!(project.members.get(&key(0x220)), None);
    assert_eq!(project.members.get(&key(0x230)), None);
    assert_eq!(project.members.get(&key(0x240)), None);
}

#[test]
fn a_regular_method_called_on_new_object_demotes_from_constructor_instead_of_dropping() {
    use crate::gta6::script::project::Param;

    let types = [(T1, sized(OBJECT, 24, &[])), (T2, sized(OBJECT, 24, &[]))];
    let t1_vm = vm_type(T1, 0);

    // 1. Value-returning function called right after `NewObject(T1)` demotes to `Role::Method`
    // regardless of the order the functions arrive in.
    let alloc_call = blocks(
        0x100,
        Returns::Void,
        vec![
            make(temp(1), &t1_vm),
            ir::Stmt::Eval(call(0x200, vec![value(temp(1)), p(1)])),
        ],
    );
    let returning_method = blocks(0x200, Returns::Cell, vec![writes(8)]);
    for order in [
        [alloc_call.clone(), returning_method.clone()],
        [returning_method.clone(), alloc_call.clone()],
    ] {
        let project = settled(&types, &order);
        assert_eq!(project.members.get(&key(0x200)), Some(&method(T1, None)));
    }

    // 2. Void function called both right after `NewObject(T1)` and with a local variable typed as
    // T1 demotes from constructor to a T1 method; an unrelated local type still leaves it free.
    let void_method = blocks(0x200, Returns::Void, vec![writes(8)]);
    let local_call = hands_on(0x110, 0x200, Expr::Var(Var::Local(0)));
    let settle_typed = |param_ty: TypeKey| {
        let mut project = Project::default();
        project.types.insert(OBJECT, TypeFacts::default());
        project.types.extend(types.iter().cloned());
        project.signatures.insert(
            key(0x200),
            Signature {
                params: vec![
                    Param {
                        kind: Kind::Object(param_ty.to_string()),
                        cells: 1,
                    },
                    Param {
                        kind: Kind::Unknown,
                        cells: 1,
                    },
                ],
                returns: 0,
                result: Kind::Unknown,
            },
        );
        of_function(&mut project, &alloc_call);
        of_function(&mut project, &local_call);
        of_function(&mut project, &void_method);
        settle(&mut project);
        project.members.get(&key(0x200)).cloned()
    };
    assert_eq!(settle_typed(T1), Some(method(T1, None)));
    assert_eq!(settle_typed(T2), None);

    // 3. Call with explicit `returns: Some(1)` directly on `NewObject(T1)` yields `Role::Method`.
    let non_void_eval = blocks(
        0x120,
        Returns::Void,
        vec![ir::Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                at: 0x200,
                name: "func_000200".to_owned(),
            },
            args: vec![Expr::NewObject(t1_vm), p(1)],
            returns: Some(1),
        })],
    );
    let project = settled(&types, &[non_void_eval, void_method]);
    assert_eq!(project.members.get(&key(0x200)), Some(&method(T1, None)));
}

#[test]
fn interface_slot_on_property_wrapped_virtual_call_reads_as_method() {
    let mut project = Project::default();
    project.types.insert(OBJECT, TypeFacts::default());
    // T1 is an interface (no base); T2 is a class whose slot 4 returns T1.
    project.types.insert(T1, facts(None, &[]));
    project.types.insert(T2, sized(OBJECT, 24, &[(4, 0x150)]));
    project
        .slot_results
        .insert(key(0x150), Kind::Object(T1.to_string()));

    let prop_call = Expr::sugar(ExprSugar::Property, virtual_call(T2, 4, vec![p(1)]));
    let iface_call = virtual_call(T1, 0, vec![prop_call]);
    let done = ran(
        &[eval(iface_call.clone())],
        &project,
        Options::default().without(Pass::Properties),
    );
    let expected = virtual_call(
        T1,
        0,
        vec![Expr::sugar(
            ExprSugar::Property,
            Expr::sugar(ExprSugar::Method, virtual_call(T2, 4, vec![p(1)])),
        )],
    );
    assert_eq!(done, [eval(Expr::sugar(ExprSugar::Method, expected))]);
}

#[test]
fn primary_indexer_survives_duplicate_explicit_interface_indexer_and_multi_cell_indexers() {
    use crate::gta6::script::ir::{VarInfo, Width};
    use crate::gta6::script::project::{Param, Signature};
    use crate::gta6::script::Names;

    let iface_generic = TypeKey(0x9001);
    let iface_nongeneric = TypeKey(0x9002);
    let mut project = Project::default();
    let mut names = Names::default();

    // 1. Class implementing both a primary `get_Item`/`set_Item` (IList<T>, slots 10/11) and a
    //    duplicate explicit interface `get_Item`/`set_Item` (IList, slots 20/21) with the same
    //    `int` index type: the primary pair becomes `this[int]`, while the duplicate stays methods.
    project.types.insert(OBJECT, TypeFacts::default());
    project.types.insert(iface_generic, facts(None, &[]));
    project.types.insert(iface_nongeneric, facts(None, &[]));
    project.types.insert(
        T1,
        sized(
            OBJECT,
            24,
            &[(10, 0x100), (11, 0x200), (20, 0x300), (21, 0x400)],
        ),
    );
    project
        .interface_slots
        .insert(T1, vec![(10, iface_generic), (20, iface_nongeneric)]);
    for (slot, at, name, returns, params) in [
        (10, 0x100, "get_Item", Returns::Cell, 2u32),
        (11, 0x200, "set_Item", Returns::Void, 3u32),
        (20, 0x300, "get_Item", Returns::Cell, 2u32),
        (21, 0x400, "set_Item", Returns::Void, 3u32),
    ] {
        project.members.insert(key(at), method(T1, Some(slot)));
        names.methods.insert((T1, slot), name.to_owned());
        let mut sig_params = vec![
            Param {
                kind: Kind::Unknown,
                cells: 1
            };
            params as usize
        ];
        sig_params[1].kind = Kind::I32;
        project.signatures.insert(
            key(at),
            Signature {
                params: sig_params,
                returns: u32::from(returns != Returns::Void),
                result: Kind::Unknown,
            },
        );
    }
    let make_fn = |at: u32, params: u32, returns: Returns, vars: Vec<(Var, VarInfo)>| {
        let mut f = tree::Function {
            head: Head {
                value_types: BTreeMap::new(),
                program: PROGRAM,
                at,
                name: format!("func_{at:06X}"),
                returns,
                params,
                locals: 0,
                vars: vars.into_iter().collect(),
                incomplete: None,
            },
            body: Vec::new(),
        };
        if returns != Returns::Void {
            f.body.push(tree::Stmt::Return(Some(Expr::Const(
                crate::gta6::script::ir::Const::i32(0),
            ))));
        }
        f
    };
    let i32_info = VarInfo {
        kind: Kind::I32,
        ..VarInfo::new(Width::Cell)
    };
    let fns = vec![
        make_fn(
            0x100,
            2,
            Returns::Cell,
            vec![(Var::Param(1), i32_info.clone())],
        ),
        make_fn(
            0x200,
            3,
            Returns::Void,
            vec![(Var::Param(1), i32_info.clone())],
        ),
        make_fn(
            0x300,
            2,
            Returns::Cell,
            vec![(Var::Param(1), i32_info.clone())],
        ),
        make_fn(
            0x400,
            3,
            Returns::Void,
            vec![(Var::Param(1), i32_info.clone())],
        ),
    ];
    let cx = Context::new(
        &names,
        &project,
        Options::at(crate::gta6::script::Level::Source),
    );
    let built = unit(PROGRAM, Vec::new(), fns, &cx);
    let class = built
        .classes
        .iter()
        .find(|c| c.key == T1)
        .expect("class T1");
    let roles: Vec<Role> = class.methods.iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        [Role::Getter, Role::Setter, Role::Method, Role::Method]
    );
    assert_eq!(indexer_pairs(&class.methods, &project), vec![(0, Some(1))]);

    // 2. Multi-cell index/value types: `List<Vector3>` (`set_Item` has 4 cells) and
    //    `Dictionary<Handle, int>` (`get_Item` has 3 cells, `set_Item` has 4 cells).
    let mut multi_project = Project::default();
    let mut multi_names = Names::default();
    multi_project.types.insert(OBJECT, TypeFacts::default());
    multi_project.types.insert(
        T2,
        sized(
            OBJECT,
            24,
            &[(1, 0x500), (2, 0x600), (3, 0x700), (4, 0x800)],
        ),
    );
    for (slot, at, name) in [
        (1, 0x500, "get_Item"),
        (2, 0x600, "set_Item"),
        (3, 0x700, "get_Item"),
        (4, 0x800, "set_Item"),
    ] {
        multi_project
            .members
            .insert(key(at), method(T2, Some(slot)));
        multi_names.methods.insert((T2, slot), name.to_owned());
    }
    multi_project.signatures.insert(
        key(0x500),
        Signature {
            params: vec![
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                },
                Param {
                    kind: Kind::I32,
                    cells: 1,
                },
            ],
            returns: 2,
            result: Kind::Vector,
        },
    );
    multi_project.signatures.insert(
        key(0x700),
        Signature {
            params: vec![
                Param {
                    kind: Kind::Unknown,
                    cells: 1,
                },
                Param {
                    kind: Kind::Handle,
                    cells: 2,
                },
            ],
            returns: 1,
            result: Kind::I32,
        },
    );
    let vec_info = VarInfo {
        kind: Kind::Vector,
        ..VarInfo::new(Width::Cells)
    };
    let handle_info = VarInfo {
        kind: Kind::Handle,
        ..VarInfo::new(Width::Cells)
    };
    let multi_fns = vec![
        // List<Vector3>.get_Item(this, int) -> Vector3
        make_fn(
            0x500,
            2,
            Returns::Cells,
            vec![(Var::Param(1), i32_info.clone())],
        ),
        // List<Vector3>.set_Item(this, int, Vector3) -> void (4 param cells)
        make_fn(
            0x600,
            4,
            Returns::Void,
            vec![(Var::Param(1), i32_info.clone()), (Var::Param(2), vec_info)],
        ),
        // Dictionary<Handle, int>.get_Item(this, Handle) -> int (3 param cells)
        make_fn(
            0x700,
            3,
            Returns::Cell,
            vec![(Var::Param(1), handle_info.clone())],
        ),
        // Dictionary<Handle, int>.set_Item(this, Handle, int) -> void (4 param cells)
        make_fn(
            0x800,
            4,
            Returns::Void,
            vec![(Var::Param(1), handle_info), (Var::Param(3), i32_info)],
        ),
    ];
    let cx2 = Context::new(
        &multi_names,
        &multi_project,
        Options::at(crate::gta6::script::Level::Source),
    );
    let built2 = unit(PROGRAM, Vec::new(), multi_fns, &cx2);
    let class2 = built2
        .classes
        .iter()
        .find(|c| c.key == T2)
        .expect("class T2");
    let roles2: Vec<Role> = class2.methods.iter().map(|m| m.role).collect();
    assert_eq!(
        roles2,
        [Role::Getter, Role::Setter, Role::Getter, Role::Setter]
    );
    assert_eq!(
        indexer_pairs(&class2.methods, &multi_project),
        vec![(0, Some(1)), (2, Some(3))]
    );
}
