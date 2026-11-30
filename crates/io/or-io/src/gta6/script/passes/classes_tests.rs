use std::collections::BTreeMap;

use super::*;
use crate::gta6::script::cfg::{Block, Cfg, Terminator};
use crate::gta6::script::ir::{StoreKind, VarInfo, Width};
use crate::gta6::script::project::Signature;
use crate::gta6::script::{Names, Options};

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
