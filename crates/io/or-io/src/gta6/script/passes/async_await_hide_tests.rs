use super::super::kick::{hide_reached, names_in};
use super::super::{hide_machines_in, joined_steps};
use super::*;
use crate::gta6::script::class::{Class, ClassKind, Method, Role, Unit};
use crate::gta6::script::ir::TypeKey;
use crate::gta6::script::project::ProgramInfo;
use crate::gta6::script::{Context, Names, Options, Pass, Project};

/// The type of the machine the tests write, the owner `grouped` gives a store.
const MACHINE: TypeKey = TypeKey(0x0123_4567_89AB_CDEF);

fn method(function: tree::Function, role: Role) -> Method {
    Method {
        function,
        role,
        is_static: false,
        is_async: false,
        slot: Some(1),
        overrides: false,
    }
}

/// What the compiler writes beside the step function, in the head of `like`: the builder handed the machine.
fn handing(like: &tree::Function) -> tree::Function {
    let mut handing = like.clone();
    handing.head.at = 0x610;
    handing.body = vec![
        tree::Stmt::Simple(Stmt::Store {
            kind: StoreKind::U64,
            addr: Expr::Var(Var::Param(0)),
            offset: 0x8,
            value: Expr::Var(Var::Param(1)),
        }),
        tree::Stmt::Return(None),
    ];
    handing
}

/// The machine of `MACHINE`: its step function and the compiler's method beside it.
fn machine(step: tree::Function, other: tree::Function) -> Class {
    Class {
        key: MACHINE,
        kind: ClassKind::StateMachine,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![method(step, Role::Step), method(other, Role::Method)],
        nested: Vec::new(),
    }
}

fn unit(classes: Vec<Class>, free: Vec<tree::Function>) -> Unit {
    let mut unit = Unit::flat(1, Vec::new(), free);
    unit.classes = classes;
    unit
}

/// The step function, the start function and the kick-off of a method that starts its machine through a start function, joined.
fn started_program() -> (
    BTreeSet<u32>,
    tree::Function,
    tree::Function,
    tree::Function,
) {
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let kick = HANDS.replace("func_000100(Vm.Address(locals, 0));", START_CALL);
    let (functions, steps) = joined_steps(program(STARTS, &kick, options), &cx);
    let (step, start, kick) = (
        functions[0].clone(),
        functions[1].clone(),
        functions[2].clone(),
    );
    (steps, step, start, kick)
}

#[test]
fn a_machine_another_program_may_reach_stays_written_and_so_does_its_start_function() {
    let (steps, step, start, kick) = started_program();
    let other = handing(&start);
    let held = unit(
        vec![machine(step.clone(), other.clone())],
        vec![start.clone(), kick.clone()],
    );
    let nowhere = |_: u32| false;
    let unnamed = |_: TypeKey| false;
    // Reached by no other program, the machine and its start function go.
    let mut written = held.clone();
    assert_eq!(
        hide_reached(&mut written, &steps, &nowhere, &unnamed, false),
        1
    );
    assert_eq!(written.functions.len(), 1);
    assert_eq!(written.functions[0].function, kick);

    // ⚠ Its step function, its other method or its start function reached from outside keeps it.
    for at in [step.head.at, other.head.at, start.head.at] {
        let reached = move |of: u32| of == at;
        let mut written = held.clone();
        assert_eq!(
            hide_reached(&mut written, &steps, &reached, &unnamed, false),
            0,
            "{at:#x}"
        );
        assert_eq!(written, held);
    }
    // ⚠ So does its type named outside.
    let named = |key: TypeKey| key == MACHINE;
    let mut written = held.clone();
    assert_eq!(
        hide_reached(&mut written, &steps, &nowhere, &named, false),
        0
    );
    assert_eq!(written, held);
    // Another type named outside is none of the machine's.
    let elsewhere = |key: TypeKey| key != MACHINE;
    let mut written = held.clone();
    assert_eq!(
        hide_reached(&mut written, &steps, &nowhere, &elsewhere, false),
        1
    );
}

#[test]
fn a_machine_of_a_program_the_project_holds_and_nothing_imports_is_not_written() {
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let (functions, steps) = joined_steps(program(STARTS, HANDS, options), &cx);
    let (step, other) = (functions[0].clone(), handing(&functions[1]));
    let held = unit(vec![machine(step, other)], vec![functions[2].clone()]);
    let mut alone = Project::default();
    let info = ProgramInfo {
        program: held.program,
        ..ProgramInfo::default()
    };
    alone.programs.insert(held.program, info);
    let mut written = held.clone();
    assert_eq!(hide_machines_in(&mut written, &steps, &alone, false), 1);
    assert!(written.classes.is_empty());
    // ⚠ A program the project does not hold may be imported by any: its machines stay.
    let mut written = held.clone();
    assert_eq!(
        hide_machines_in(&mut written, &steps, Project::empty(), false),
        0
    );
    assert_eq!(written, held);
}

#[test]
fn a_reference_whose_top_byte_holds_flags_counts_as_a_use_of_the_function_at_its_offset() {
    let body = vec![tree::Stmt::Simple(Stmt::Eval(Expr::FunctionRef {
        program: 1,
        at: 0x4000_0080,
    }))];
    let mut named = std::collections::BTreeMap::new();
    names_in(&body, 1, &mut named);
    assert_eq!(named, std::collections::BTreeMap::from([(0x80, 1)]));
}
