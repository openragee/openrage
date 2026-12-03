use std::collections::BTreeSet;

use super::super::write_unit;
use super::*;
use crate::gta6::script::class::{Class, ClassKind, Field, Method, Role, Unit};
use crate::gta6::script::exec::{agree, Limits};
use crate::gta6::script::ir::{FunctionKey, Kind, TypeKey};
use crate::gta6::script::project::ProgramInfo;
use crate::gta6::script::{print, Context, Names, Options, Pass, Project};

/// A function that makes the machine of `FRAME`'s step function in a local, calls the step function and hands back the builder's task, after other work: no kick-off.
const CALLER: &str = "
        Native.DEMO.USE(p0);
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";

/// The type of the machine, and its fields past the builder.
const MACHINE: TypeKey = TypeKey(0x0123_4567_89AB_CDEF);

fn fields() -> Vec<Field> {
    [0x18, 0x20]
        .into_iter()
        .map(|offset| Field {
            offset,
            bytes: 8,
            kind: Kind::Unknown,
            is_static: false,
        })
        .collect()
}

fn member(function: tree::Function, role: Role) -> Method {
    Method {
        function,
        role,
        is_static: false,
        is_async: false,
        slot: Some(1),
        overrides: false,
    }
}

/// The unit of `PROGRAM` with `caller` for the kick-off's body: the step function in its machine beside what the compiler writes there, the start function and the caller free.
fn unit_of(caller: &str, options: Options) -> Unit {
    let done = program(STARTS, caller, options);
    let mut other = done[1].clone();
    other.head.at = 0x610;
    other.body = vec![
        tree::Stmt::Simple(Stmt::Store {
            kind: StoreKind::U64,
            addr: Expr::Var(Var::Param(0)),
            offset: 0x8,
            value: Expr::Var(Var::Param(1)),
        }),
        tree::Stmt::Return(None),
    ];
    let machine = Class {
        key: MACHINE,
        kind: ClassKind::StateMachine,
        base: None,
        interfaces: Vec::new(),
        fields: fields(),
        methods: vec![
            member(done[0].clone(), Role::Step),
            member(other, Role::Method),
        ],
        nested: Vec::new(),
    };
    let mut unit = Unit::flat(1, Vec::new(), vec![done[1].clone(), done[2].clone()]);
    unit.classes = vec![machine];
    unit
}

/// A project that holds the program and nothing else: nothing outside it names any of it.
fn alone() -> Project {
    let mut project = Project::default();
    let info = ProgramInfo {
        program: 1,
        ..ProgramInfo::default()
    };
    project.programs.insert(1, info);
    project
}

fn runs_as(a: &tree::Function, b: &tree::Function) -> bool {
    let a = cfg::lower(a.clone()).expect("the function lowers");
    let b = cfg::lower(b.clone()).expect("the function lowers");
    // ⚠ A pair the oracle does not run proves nothing.
    agree(&a, &b, Limits::CORPUS, Project::empty()).is_ok_and(|held| !held.skipped)
}

#[test]
fn a_kick_off_written_in_line_is_the_call_of_the_method_its_step_function_is_written_as() {
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let held = unit_of(CALLER, options);
    let mut unit = held.clone();
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    // The machine and the start function are no longer written; the step function is the method.
    assert!(unit.classes.is_empty(), "{:#?}", unit.classes);
    let ats: Vec<u32> = unit.functions.iter().map(|m| m.function.head.at).collect();
    assert_eq!(ats, [0x100, 0x700]);
    assert!(unit.functions[0].is_async);
    assert_eq!(unit.functions[0].function.head.params, 1);
    // Each written back does what the function it was made of did.
    assert_eq!(made.len(), 2);
    for w in &made {
        let back = w.back().expect("it goes back");
        assert!(runs_as(&back, &w.original), "{}", w.original.head.name);
    }
    // The method reads its parameter where the step read the field, and its call is a call of it.
    let file: String = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default())
        .into_iter()
        .map(|file| file.text)
        .collect();
    assert!(file.contains("async Task func_000100(Cell p0)"), "{file}");
    let mut text = String::new();
    print::function_in(&mut text, &unit.functions[0].function, &cx);
    assert!(!text.contains("f_18"), "{text}");
    let mut text = String::new();
    print::function_in(&mut text, &unit.functions[1].function, &cx);
    assert!(text.contains("return func_000100(p1);"), "{text}");
    assert!(
        !text.contains("f_18") && !text.contains("(&local_0)"),
        "{text}"
    );
    for w in &made {
        let mut text = String::new();
        print::function_in(&mut text, &w.whole, &cx);
        let read = crate::gta6::script::reparse::agrees_source_with(
            &w.whole, &text, options, false, &project,
        );
        assert_eq!(read, Ok(()), "{text}");
    }

    // ⚠ Called besides with the machine's address in sight, the step function stays where it was.
    let twice = CALLER.replace(
        "Native.DEMO.USE(p0);",
        "Native.DEMO.USE(p0);\n        func_000100(p0);",
    );
    let held = unit_of(&twice, options);
    let mut unit = held.clone();
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert!(made.iter().all(|w| w.original.head.at != 0x100));
    assert_eq!(unit.classes.len(), 1);
    // ⚠ So it does where another program may call it.
    let held = unit_of(CALLER, options);
    let mut unit = held.clone();
    let open = Context::new(&names, Project::empty(), options);
    write_unit(&mut unit, &BTreeSet::new(), &open);
    assert_eq!(unit, held);
    // Switched off by its name, nothing is written otherwise.
    let off = Context::new(&names, &project, options.without(Pass::AsyncLocals));
    let mut unit = held.clone();
    assert!(write_unit(&mut unit, &BTreeSet::new(), &off).is_empty());
    assert_eq!(unit, held);
}

/// The caller of `CALLER` in a program of its own, `program`, its call of the step function made by import of program 1.
fn caller_elsewhere(unit: &Unit, program: u32) -> tree::Function {
    let mut caller = unit
        .functions
        .iter()
        .find(|m| m.function.head.at == 0x700)
        .expect("the caller")
        .function
        .clone();
    caller.head.program = program;
    let mut body = std::mem::take(&mut caller.body);
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![&mut body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            tree::own_exprs_mut(stmt, &mut |top| {
                top.walk_mut(&mut |e| {
                    if let Expr::Call { callee, .. } = e {
                        if matches!(callee, Callee::Local { at: 0x100, .. }) {
                            *callee = Callee::Import {
                                module: "home".to_owned(),
                                name: "func_000100".to_owned(),
                                program: 1,
                                at: 0x100,
                            };
                        }
                    }
                });
            });
            work.extend(tree::nested_mut(stmt));
        }
    }
    caller.body = body;
    caller
}

#[test]
fn a_kick_off_another_program_wrote_in_line_is_the_call_of_the_method_both_agree_on() {
    use crate::gta6::script::passes::async_await::{across, agreed};
    use crate::gta6::script::project::{ImportInfo, ProgramInfo};

    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    // Program 3 imports program 1, where the step function is; every way in to 1 was read.
    let mut project = Project::default();
    project.programs.insert(
        1,
        ProgramInfo {
            program: 1,
            ..ProgramInfo::default()
        },
    );
    let mut caller_info = ProgramInfo {
        program: 3,
        ..ProgramInfo::default()
    };
    caller_info.imports.push(ImportInfo {
        program: 1,
        first: 0,
        end: 0,
    });
    project.programs.insert(3, caller_info);
    project.outside.closed = vec![1, 3];
    let held = unit_of(CALLER, options);
    let mut home = held.clone();
    home.functions.retain(|m| m.function.head.at != 0x700);
    let caller = caller_elsewhere(&held, 3);
    let mut other = Unit::flat(3, Vec::new(), vec![caller.clone()]);
    other.program = 3;

    let cx = Context::new(&names, &project, options);
    let shown = vec![
        across(&mut home.clone(), &BTreeSet::new(), None, &cx),
        across(&mut other.clone(), &BTreeSet::new(), None, &cx),
    ];
    assert_eq!(
        shown[0].steps.get(&0x100).map(|c| c.params.clone()),
        Some(None),
        "{:#?}",
        shown[0]
    );
    let key = FunctionKey::new(1, 0x100);
    let seen = shown[1].named.get(&key).map(|c| {
        (c.sites.iter())
            .map(|seen| (seen.fields.clone(), seen.reads, seen.handed))
            .collect::<Vec<_>>()
    });
    assert_eq!(seen, Some(vec![(Some(vec![0x18]), true, false)]));
    let table = agreed(&shown, 0, &project);
    let method = table.get(&key).expect("the method is agreed on");
    assert_eq!(
        (method.params.clone(), method.reads, method.unseen),
        (vec![0x18], true, true)
    );
    // ⚠ A program that showed nothing, or one with a function that did not lift, may call it otherwise.
    assert!(agreed(&shown, 1, &project).is_empty());
    let mut blind = shown.clone();
    blind[1].blind = true;
    assert!(agreed(&blind, 0, &project).is_empty());
    // One whose instructions were read bars only what they name.
    blind[1].unlifted = Some(BTreeSet::new());
    assert!(agreed(&blind, 0, &project).contains_key(&key));
    blind[1].unlifted = Some(BTreeSet::from([key]));
    assert!(agreed(&blind, 0, &project).is_empty());

    let mut written = project.clone();
    written.outside.asyncs.methods = table.clone();
    let cx = Context::new(&names, &written, options);
    let mut unit = home.clone();
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert!(unit.classes.is_empty(), "{:#?}", unit.classes);
    assert!(unit
        .functions
        .iter()
        .any(|m| m.function.head.at == 0x100 && m.is_async));
    let mut unit = other.clone();
    let made_there = write_unit(&mut unit, &BTreeSet::new(), &cx);
    let mut text = String::new();
    print::function_in(&mut text, &unit.functions[0].function, &cx);
    assert!(
        text.contains("func_000100(p1)") && !text.contains("(&local_0)"),
        "{text}"
    );
    for w in made.iter().chain(&made_there) {
        let back = w.back().expect("it goes back");
        assert!(runs_as(&back, &w.original), "{}", w.original.head.name);
    }

    // ⚠ A call of it the other program makes otherwise leaves it as it is everywhere.
    let mut twice = caller.clone();
    let call = Expr::Call {
        callee: Callee::Import {
            module: "home".to_owned(),
            name: "func_000100".to_owned(),
            program: 1,
            at: 0x100,
        },
        args: vec![Expr::Var(Var::Param(0))],
        returns: Some(0),
    };
    twice.body.insert(0, tree::Stmt::Simple(Stmt::Eval(call)));
    let mut other = Unit::flat(3, Vec::new(), vec![twice]);
    other.program = 3;
    let cx = Context::new(&names, &project, options);
    let shown = vec![
        across(&mut home.clone(), &BTreeSet::new(), None, &cx),
        across(&mut other, &BTreeSet::new(), None, &cx),
    ];
    assert!(agreed(&shown, 0, &project).is_empty());
}

/// A kick-off that only makes the machine of `FRAME`'s step function from its two parameters, calls the step function and hands back the builder's task.
const STUB: &str = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_ref(Vm.Address(locals, 0), 0x28, p0);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";

#[test]
fn a_call_another_program_wrote_in_line_of_a_step_read_into_its_kick_off_is_the_call_of_the_kick_off(
) {
    use crate::gta6::script::passes::async_await::{across, agreed, joined_steps};
    use crate::gta6::script::project::{ImportInfo, ProgramInfo};

    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let mut project = Project::default();
    project.programs.insert(
        1,
        ProgramInfo {
            program: 1,
            ..ProgramInfo::default()
        },
    );
    let mut caller_info = ProgramInfo {
        program: 3,
        ..ProgramInfo::default()
    };
    caller_info.imports.push(ImportInfo {
        program: 1,
        first: 0,
        end: 0,
    });
    project.programs.insert(3, caller_info);
    project.outside.closed = vec![1, 3];
    let cx = Context::new(&names, &project, options);
    // Program 1: the kick-off read with its step function as one method.
    let held = unit_of(STUB, options);
    let mut read: Vec<tree::Function> = vec![held.classes[0].methods[0].function.clone()];
    read.extend(held.functions.iter().map(|m| m.function.clone()));
    let (functions, steps) = joined_steps(read, &cx);
    assert!(
        steps.contains(&0x100),
        "the kick-off is read with its step function"
    );
    let mut home = held.clone();
    for method in &mut home.functions {
        if let Some(whole) = functions
            .iter()
            .find(|f| f.head.at == method.function.head.at)
        {
            method.function = whole.clone();
            method.is_async |= method.function.head.at == 0x700;
        }
    }
    // Program 3: the same set-up in line, calling the step function by import.
    let caller = caller_elsewhere(&held, 3);
    let mut other = Unit::flat(3, Vec::new(), vec![caller.clone()]);
    other.program = 3;

    let shown = vec![
        across(&mut home.clone(), &steps, None, &cx),
        across(&mut other.clone(), &BTreeSet::new(), None, &cx),
    ];
    let kicked = shown[0]
        .kicks
        .get(&0x100)
        .expect("the step is read into its kick-off");
    assert_eq!(
        (kicked.kick, kicked.order.clone()),
        (0x700, vec![0x28, 0x18])
    );
    let table = agreed(&shown, 0, &project);
    let key = FunctionKey::new(1, 0x100);
    let method = table.get(&key).expect("the kick-off's call is agreed on");
    assert_eq!(method.kick, Some(FunctionKey::new(1, 0x700)));

    let mut written = project.clone();
    written.outside.asyncs.methods = table.clone();
    let cx = Context::new(&names, &written, options);
    let mut unit = other.clone();
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    let mut text = String::new();
    print::function_in(&mut text, &unit.functions[0].function, &cx);
    assert!(
        text.contains("func_000700(p0, p1)") && !text.contains("(&local_0)"),
        "{text}"
    );
    for w in &made {
        let back = w.back().expect("it goes back");
        assert!(runs_as(&back, &w.original), "{}", w.original.head.name);
    }
    // The home writes the machine nowhere: what reached it is the kick-off's call now.
    let mut unit = home.clone();
    write_unit(&mut unit, &steps, &cx);
    assert!(unit.classes.is_empty(), "{:#?}", unit.classes);

    // ⚠ A call that copies into other fields than the kick-off is no call of it.
    let mut twice = caller.clone();
    let copies =
        |stmt: &tree::Stmt| matches!(stmt, tree::Stmt::Simple(Stmt::Store { offset: 0x28, .. }));
    twice.body.retain(|stmt| !copies(stmt));
    assert_ne!(twice, caller);
    let mut other = Unit::flat(3, Vec::new(), vec![twice]);
    other.program = 3;
    let cx = Context::new(&names, &project, options);
    let shown = vec![
        across(&mut home.clone(), &steps, None, &cx),
        across(&mut other, &BTreeSet::new(), None, &cx),
    ];
    let table = agreed(&shown, 0, &project);
    assert!(table.values().all(|m| m.kick.is_none()), "{table:#?}");
}

/// The unit of `PROGRAM` with `step` for the step function's body and `caller` for the kick-off's.
fn unit_with(step: &str, caller: &str, options: Options) -> Unit {
    let text = PROGRAM
        .replace("STEP", step)
        .replace("START", STARTS)
        .replace("KICK", caller);
    let listing = crate::gta6::script::listing::Listing::open(&text).expect("the listing opens");
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    let mut done = Vec::new();
    for read in listing.functions() {
        let read = read.expect("the function reads");
        let finished = crate::gta6::script::function_in(read, &cx, &mut Stats::default());
        done.push(finished.expect("the passes run"));
    }
    let mut unit = unit_of(CALLER, options);
    unit.classes[0].methods[0].function = done[0].clone();
    for method in &mut unit.functions {
        if method.function.head.at == 0x700 {
            method.function = done[2].clone();
        }
    }
    unit
}

/// The text of every function of `unit`.
fn texts(unit: &Unit, cx: &Context<'_>) -> String {
    let mut all = String::new();
    for method in &unit.functions {
        print::function_in(&mut all, &method.function, cx);
    }
    all
}

#[test]
fn a_call_handed_after_a_variable_the_step_may_write_through_is_left_where_it_is_worked_out() {
    // The set-up hands the step the address of local_1 in f_18, through which the step writes 9;
    // the statement after the call reads local_1 before the task.
    let step = in_line().replacen(
        "local_2 = Native.DEMO.GET(local_1);",
        "store_i32(local_1, 0x0, 9);\n        local_2 = Native.DEMO.GET(local_1);",
        1,
    );
    assert_ne!(step, in_line());
    let caller = "
        local_1 = p1;
        zero_bytes(byte_offset(Vm.Address(locals, 2), 0x8), 16);
        store_ref(Vm.Address(locals, 2), 0x18, Vm.Address(locals, 1));
        store_i32(Vm.Address(locals, 2), 0x0, (-1));
        func_000100(Vm.Address(locals, 2));
        func_000800(local_1, load_u64(byte_offset(Vm.Address(locals, 2), 0x8), 0x8));
        return p0;";
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut unit = unit_with(&step, caller, options);
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    // ⚠ local_1 is read after the step ran: the call is no argument written after it.
    let text = texts(&unit, &cx);
    assert!(
        !text.contains("func_000800(local_1, func_000100("),
        "{text}"
    );
    for w in &made {
        assert!(
            runs_as(&w.back().expect("back"), &w.original),
            "{}",
            w.original.head.name
        );
    }
    // The same with a variable no address reaches is the call written in place.
    let steady = caller.replace(
        "func_000800(local_1, load_u64(",
        "func_000800(p0, load_u64(",
    );
    assert_ne!(steady, caller);
    let mut unit = unit_with(&step, &steady, options);
    write_unit(&mut unit, &BTreeSet::new(), &cx);
    let text = texts(&unit, &cx);
    assert!(text.contains("func_000800(p0, func_000100("), "{text}");
    // So is a local where only the address of a machine made in line is taken below it.
    let below = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        Native.DEMO.USE(load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8));
        local_6 = Native.DEMO.GET(p1);
        zero_bytes(byte_offset(Vm.Address(locals, 8), 0x8), 16);
        store_ref(Vm.Address(locals, 8), 0x18, p1);
        store_i32(Vm.Address(locals, 8), 0x0, (-1));
        func_000100(Vm.Address(locals, 8));
        func_000800(local_6, load_u64(byte_offset(Vm.Address(locals, 8), 0x8), 0x8));
        return p0;";
    let mut unit = unit_with(&in_line(), below, options);
    write_unit(&mut unit, &BTreeSet::new(), &cx);
    let mut in_place = false;
    for method in &unit.functions {
        tree::each_expr(&method.function.body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::Call {
                    callee: Callee::Local { at: 0x800, .. },
                    args,
                    ..
                } = e
                {
                    in_place |= matches!(
                        args.as_slice(),
                        [
                            Expr::Var(Var::Local(_)),
                            Expr::Call {
                                callee: Callee::Local { at: 0x100, .. },
                                ..
                            }
                        ]
                    );
                }
            });
        });
    }
    assert!(in_place, "{}", texts(&unit, &cx));
}

#[test]
fn a_step_that_reads_a_field_no_call_copies_before_writing_it_is_not_written_as_its_method() {
    // The step reads f_28 before it writes it: a second call on the same machine finds 7 there.
    let step = in_line().replacen(
        "local_2 = Native.DEMO.GET(local_1);",
        "Native.DEMO.USE(load_u64(p0, 0x28));\n        store_ref(p0, 0x28, 7);\n        local_2 = Native.DEMO.GET(local_1);",
        1,
    );
    let caller = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        Native.DEMO.USE(load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8));
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut unit = unit_with(&step, caller, options);
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert!(
        made.iter().all(|w| w.original.head.at != 0x100),
        "{}",
        texts(&unit, &cx)
    );
    assert_eq!(unit.classes.len(), 1);
    // Written before it is read, the field is a variable of the method.
    let first = step.replacen(
        "Native.DEMO.USE(load_u64(p0, 0x28));\n        store_ref(p0, 0x28, 7);",
        "store_ref(p0, 0x28, 7);\n        Native.DEMO.USE(load_u64(p0, 0x28));",
        1,
    );
    assert_ne!(first, step);
    let mut unit = unit_with(&first, caller, options);
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert!(
        made.iter().any(|w| w.original.head.at == 0x100),
        "{}",
        texts(&unit, &cx)
    );
}

#[test]
fn a_narrow_field_each_call_copies_into_is_read_in_the_method_as_the_field_reads_it() {
    let step = in_line().replace(
        "local_1 = load_u64(p0, 0x18);",
        "local_1 = load_u8(p0, 0x18);",
    );
    let caller = CALLER.replace(
        "store_ref(Vm.Address(locals, 0), 0x18, p1);",
        "store_u8(Vm.Address(locals, 0), 0x18, p1);",
    );
    assert_ne!(caller, CALLER);
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut unit = unit_with(&step, &caller, options);
    // The machine's field of one byte, as the program states it.
    unit.classes[0].fields[0].bytes = 1;
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    let method = made
        .iter()
        .find(|w| w.original.head.at == 0x100)
        .expect("the step is written as its method");
    // The parameter holds the cell the caller hands: the method reads the byte the field kept.
    let mut text = String::new();
    print::function_in(&mut text, &method.whole, &cx);
    assert!(
        text.contains("byte local_1;") && text.contains("local_1 = p0;"),
        "{text}"
    );
    // With every cast written, the byte is read by its cast.
    let cast = Context::new(&names, &project, options.without(Pass::ImpliedCasts));
    let mut text = String::new();
    print::function_in(&mut text, &method.whole, &cast);
    assert!(text.contains("(byte)p0"), "{text}");
    for w in &made {
        assert!(
            runs_as(&w.back().expect("back"), &w.original),
            "{}",
            w.original.head.name
        );
    }
}

#[test]
fn a_method_whose_machine_hands_its_builder_a_result_returns_that_result() {
    let step = [HEAD, IN_LINE, HANDED].concat();
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut unit = unit_with(&step, CALLER, options);
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    let method = made
        .iter()
        .find(|w| w.original.head.at == 0x100)
        .expect("the step is written as its method");
    let file: String = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default())
        .into_iter()
        .map(|file| file.text)
        .collect();
    assert!(file.contains("async Task<"), "{file}");
    // The call that hands the builder the result is the method's `return` of it.
    assert!(!file.contains("func_000400("), "{file}");
    let mut text = String::new();
    print::function_in(&mut text, &method.whole, &cx);
    assert!(text.contains("return get;"), "{text}");
    let read = crate::gta6::script::reparse::agrees_source_with(
        &method.whole,
        &text,
        options,
        false,
        &project,
    );
    assert_eq!(read, Ok(()), "{text}");
    for w in &made {
        assert!(
            runs_as(&w.back().expect("back"), &w.original),
            "{}",
            w.original.head.name
        );
    }
    // ⚠ A `return` of another value than the call hands gives no function back.
    let mut wrong = method.clone();
    let mut work: Vec<&mut Vec<tree::Stmt>> = vec![&mut wrong.whole.body];
    while let Some(list) = work.pop() {
        for stmt in list.iter_mut() {
            if let tree::Stmt::Return(Some(value)) = stmt {
                if !matches!(value, Expr::Load { .. }) {
                    *value = Expr::Var(Var::Param(0));
                }
            }
            work.extend(tree::nested_mut(stmt));
        }
    }
    assert_ne!(wrong, *method);
    assert!(wrong.back().is_none());
}

/// The step function whose code `IN_PLACE` runs in line on its machine, as the step reads it through its parameter.
const TWIN: &str = "
        local_0 = load_i32(p0, 0x0);
        local_1 = load_u64(p0, 0x18);
        if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000110; }
        label_000110: ;
        local_2 = Native.DEMO.GET(local_1);
        if (((as_u32(Builtins.Demo.Task.Done(local_2)) != 0))) { goto label_0001A0; } else { goto label_000120; }
        label_000120: ;
        local_0 = 0;
        store_i32(p0, 0x0, 0);
        store_ref(p0, 0x28, local_2);
        func_000300(byte_offset(p0, 0x8), Vm.Address(locals, 2), p0);
        return;
        label_000180: ;
        local_2 = load_u64(p0, 0x28);
        zero_bytes(byte_offset(p0, 0x28), 8);
        local_0 = (-1);
        store_i32(p0, 0x0, (-1));
        goto label_0001A0;
        label_0001A0: ;
        Native.DEMO.USE(local_2);
        store_i32(p0, 0x0, (-2));
        if (((as_u64(load_u64(byte_offset(p0, 0x8), 0x8)) != 0))) { goto label_0001E0; } else { goto label_0001C0; }
        label_0001C0: ;
        store_ref(byte_offset(p0, 0x8), 0x8, Builtins.Demo.Task.Finished());
        return;
        label_0001E0: ;
        Builtins.Demo.Task.Finish(load_u64(byte_offset(p0, 0x8), 0x8));
        return;";

/// The function the awaits of `TWIN` and `IN_PLACE` hand control back through: it boxes the machine.
fn boxing(like: &crate::gta6::script::ir::Head) -> Method {
    let boxed = Expr::Call {
        callee: Callee::Intrinsic {
            name: "box_at".to_owned(),
            ty: Some(crate::gta6::script::ir::VmType {
                name: "type_0123456789ABCDEF".to_owned(),
                byte_size: 48,
                id: 77,
                flags: 0x0010_0006,
            }),
            wrapper: None,
        },
        args: vec![Expr::Var(Var::Param(2))],
        returns: Some(1),
    };
    let mut head = like.clone();
    head.at = 0x300;
    head.name = "func_000300".to_owned();
    head.params = 3;
    head.locals = 0;
    head.returns = crate::gta6::script::ir::Returns::Void;
    head.vars.clear();
    head.value_types.clear();
    Method::free(tree::Function {
        head,
        body: vec![
            tree::Stmt::Simple(Stmt::Eval(boxed)),
            tree::Stmt::Return(None),
        ],
    })
}

#[test]
fn a_step_whose_code_a_kick_off_runs_in_line_word_for_word_is_not_written_again() {
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let held = |step: &str| {
        let mut unit = unit_with(step, IN_PLACE, options);
        // No start function: only the runtime calls the step, on a resumed await.
        unit.functions.retain(|m| m.function.head.at != 0x600);
        let like = unit.functions[0].function.head.clone();
        unit.functions.push(boxing(&like));
        unit.classes[0].fields.push(Field {
            offset: 0x28,
            bytes: 8,
            kind: Kind::Unknown,
            is_static: false,
        });
        unit
    };
    let mut unit = held(TWIN);
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert!(unit.classes.is_empty(), "{:#?}", unit.classes);
    let kick = made
        .iter()
        .find(|w| w.original.head.at == 0x700)
        .expect("the kick-off is written");
    assert!(runs_as(&kick.back().expect("back"), &kick.original));
    // ⚠ A step that runs other code than its kick-off stays where it was.
    let other = TWIN.replace("Native.DEMO.USE(local_2);", "Native.DEMO.USE(local_1);");
    assert_ne!(other, TWIN);
    let mut unit = held(&other);
    write_unit(&mut unit, &BTreeSet::new(), &cx);
    assert_eq!(unit.classes.len(), 1);
}

/// A function that is no kick-off and makes the machine `STUB` makes, in line, before handing back its task.
const MAKES: &str = "
        Native.DEMO.USE(p0);
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_ref(Vm.Address(locals, 0), 0x28, p0);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";

#[test]
fn a_call_its_own_program_makes_in_line_of_a_step_read_into_its_kick_off_is_the_call_of_the_kick_off(
) {
    use crate::gta6::script::passes::async_await::joined_steps;

    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let held = unit_of(STUB, options);
    let mut read: Vec<tree::Function> = vec![held.classes[0].methods[0].function.clone()];
    read.extend(held.functions.iter().map(|m| m.function.clone()));
    let (functions, steps) = joined_steps(read, &cx);
    assert!(
        steps.contains(&0x100),
        "the kick-off is read with its step function"
    );
    let mut home = held.clone();
    for method in &mut home.functions {
        if let Some(whole) = functions
            .iter()
            .find(|f| f.head.at == method.function.head.at)
        {
            method.function = whole.clone();
            method.is_async |= method.function.head.at == 0x700;
        }
    }
    let mut caller = unit_of(MAKES, options)
        .functions
        .iter()
        .find(|m| m.function.head.at == 0x700)
        .expect("the caller")
        .clone();
    caller.function.head.at = 0x800;
    caller.function.head.name = "func_000800".to_owned();
    home.functions.push(caller);
    let before = home.clone();
    let made = write_unit(&mut home, &steps, &cx);
    assert!(home.classes.is_empty(), "{:#?}", home.classes);
    let text = texts(&home, &cx);
    assert!(text.contains("return func_000700(p0, p1);"), "{text}");
    for w in &made {
        assert!(
            runs_as(&w.back().expect("back"), &w.original),
            "{}",
            w.original.head.name
        );
    }
    // ⚠ A call that copies other fields than the kick-off is no call of it: the machine stays.
    let mut home = before.clone();
    let one = MAKES.replace("        store_ref(Vm.Address(locals, 0), 0x28, p0);\n", "");
    assert_ne!(one, MAKES);
    let mut caller = unit_of(&one, options)
        .functions
        .iter()
        .find(|m| m.function.head.at == 0x700)
        .expect("the caller")
        .clone();
    caller.function.head.at = 0x800;
    caller.function.head.name = "func_000800".to_owned();
    home.functions.retain(|m| m.function.head.at != 0x800);
    home.functions.push(caller);
    write_unit(&mut home, &steps, &cx);
    assert_eq!(home.classes.len(), 1);
}

#[test]
fn a_machine_is_named_by_what_is_written_and_not_by_what_code_holds_unwritten() {
    use super::super::calls::printed;
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let machine = Class {
        key: MACHINE,
        kind: ClassKind::StateMachine,
        base: None,
        interfaces: Vec::new(),
        fields: fields(),
        methods: Vec::new(),
        nested: Vec::new(),
    };
    let mut unit = Unit::flat(1, Vec::new(), Vec::new());
    unit.classes = vec![machine.clone()];
    // The machine alone: nothing outside it writes its name.
    assert!(!printed(&unit, MACHINE, &cx));
    // A field of another class declared of the machine's type is written with its name.
    let held = Class {
        key: TypeKey(0x0FED_CBA9_8765_4321),
        kind: ClassKind::Class,
        fields: vec![Field {
            offset: 0x8,
            bytes: 0x30,
            kind: Kind::Value {
                ty: "type_0123456789ABCDEF".to_owned(),
                cells: 6,
            },
            is_static: false,
        }],
        ..machine.clone()
    };
    unit.classes.push(held);
    assert!(printed(&unit, MACHINE, &cx));
    // A function that declares a variable of the type writes its name.
    unit.classes.truncate(1);
    let mut head = crate::gta6::script::ir::Head {
        program: 1,
        at: 0x300,
        name: "func_000300".to_owned(),
        returns: crate::gta6::script::ir::Returns::Void,
        params: 0,
        locals: 8,
        vars: Default::default(),
        incomplete: None,
        value_types: Default::default(),
    };
    head.vars.insert(
        Var::Local(2),
        crate::gta6::script::ir::VarInfo {
            width: crate::gta6::script::ir::Width::Cells,
            kind: Kind::Value {
                ty: "type_0123456789ABCDEF".to_owned(),
                cells: 6,
            },
            name: None,
            single: false,
        },
    );
    let body = vec![tree::Stmt::Simple(Stmt::Eval(Expr::Call {
        callee: Callee::Local {
            at: 0x400,
            name: "func_000400".to_owned(),
        },
        args: vec![Expr::AddrOf {
            var: Var::Local(2),
            cell: 0,
        }],
        returns: Some(0),
    }))];
    let mut bare = head.clone();
    bare.vars.clear();
    unit.functions
        .push(Method::free(tree::Function { head, body }));
    assert!(printed(&unit, MACHINE, &cx));
    // A function whose head the project proves hands back the type writes its name, its body none.
    unit.functions.clear();
    unit.functions.push(Method::free(tree::Function {
        head: bare,
        body: Vec::new(),
    }));
    assert!(!printed(&unit, MACHINE, &cx));
    let mut headed = alone();
    let made = crate::gta6::script::project::Signature {
        returns: 1,
        result: Kind::Object("type_0123456789ABCDEF".to_owned()),
        ..Default::default()
    };
    headed.signatures.insert(FunctionKey::new(1, 0x300), made);
    let cx = Context::new(&names, &headed, options);
    assert!(printed(&unit, MACHINE, &cx));
}

#[test]
fn an_enumerator_no_other_program_names_is_unseen() {
    use crate::gta6::script::passes::async_await::{iterators_unseen, Across};
    let project = alone();
    let home = Across {
        program: 1,
        iterators: [(MACHINE, BTreeSet::from([0x100, 0x200]))]
            .into_iter()
            .collect(),
        ..Across::default()
    };
    let other = Across {
        program: 2,
        ..Across::default()
    };
    let shown = |other: Across| vec![home.clone(), other];
    assert_eq!(
        iterators_unseen(&shown(other.clone()), 0, &project),
        vec![(MACHINE, 1)]
    );
    // Another program's text names the type.
    let mut naming = other.clone();
    naming.types.insert(MACHINE);
    assert!(iterators_unseen(&shown(naming), 0, &project).is_empty());
    // Another program's code names a method of it.
    let mut calling = other.clone();
    calling
        .named
        .insert(FunctionKey::new(1, 0x200), Default::default());
    assert!(iterators_unseen(&shown(calling), 0, &project).is_empty());
    // A program that showed nothing may name anything.
    assert!(iterators_unseen(&shown(other.clone()), 1, &project).is_empty());
    // A head another program writes with the type, from what the project proves its function hands back.
    let mut headed = project.clone();
    let made = crate::gta6::script::project::Signature {
        returns: 1,
        result: Kind::Object(MACHINE.to_string()),
        ..Default::default()
    };
    headed
        .signatures
        .insert(FunctionKey::new(2, 0x300), made.clone());
    assert!(iterators_unseen(&shown(other.clone()), 0, &headed).is_empty());
    // The home's own heads are its business: its makers are written with another head.
    let mut own = project.clone();
    own.signatures.insert(FunctionKey::new(1, 0x300), made);
    assert_eq!(
        iterators_unseen(&shown(other.clone()), 0, &own),
        vec![(MACHINE, 1)]
    );
    // A function that did not lift and makes the object names the type, in another program or its own.
    let mut blind = other.clone();
    blind.blind = true;
    blind.unlifted = Some(BTreeSet::new());
    blind.unlifted_types.insert(MACHINE);
    assert!(iterators_unseen(&shown(blind), 0, &project).is_empty());
    let mut home_blind = home.clone();
    home_blind.blind = true;
    home_blind.unlifted = Some(BTreeSet::new());
    home_blind.unlifted_types.insert(MACHINE);
    assert!(iterators_unseen(&[home_blind, other], 0, &project).is_empty());
}

#[test]
fn a_parameter_the_kick_off_reads_nowhere_is_handed_zero_by_a_call_made_in_line() {
    use crate::gta6::script::passes::async_await::joined_steps;

    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let copy_of_p0 = "        store_ref(Vm.Address(locals, 0), 0x28, p0);\n";
    // The kick-off copies `p1` alone and reads `p0` nowhere; the call made in line copies `p1` alone too.
    let written_of = |stub: &str| {
        let held = unit_of(stub, options);
        let mut read: Vec<tree::Function> = vec![held.classes[0].methods[0].function.clone()];
        read.extend(held.functions.iter().map(|m| m.function.clone()));
        let (functions, steps) = joined_steps(read, &cx);
        let mut home = held.clone();
        for method in &mut home.functions {
            if let Some(whole) = functions
                .iter()
                .find(|f| f.head.at == method.function.head.at)
            {
                method.function = whole.clone();
                method.is_async |= method.function.head.at == 0x700;
            }
        }
        let makes = MAKES
            .replace("        Native.DEMO.USE(p0);\n", "")
            .replace(copy_of_p0, "");
        let mut caller = unit_of(&makes, options)
            .functions
            .iter()
            .find(|m| m.function.head.at == 0x700)
            .expect("the caller")
            .clone();
        caller.function.head.at = 0x800;
        caller.function.head.name = "func_000800".to_owned();
        home.functions.push(caller);
        let made = write_unit(&mut home, &steps, &cx);
        (made, home)
    };
    let stub = STUB.replace(copy_of_p0, "");
    assert_ne!(stub, STUB);
    let (made, home) = written_of(&stub);
    assert!(home.classes.is_empty(), "{:#?}", home.classes);
    let text = texts(&home, &cx);
    assert!(text.contains("return func_000700(0, p1);"), "{text}");
    for w in &made {
        assert!(
            runs_as(&w.back().expect("back"), &w.original),
            "{}",
            w.original.head.name
        );
    }
    // ⚠ A kick-off that reads the parameter it copies nowhere is handed what the call cannot say: no call of it is written.
    let reads = stub.replacen(
        "        return load_u64(",
        "        Native.DEMO.USE(p0);\n        return load_u64(",
        1,
    );
    assert_ne!(reads, stub);
    let (_, home) = written_of(&reads);
    let text = texts(&home, &cx);
    assert!(!text.contains("func_000700(0, p1)"), "{text}");
}

/// What a function makes, in line, of the machine of `FRAME`'s step function in `local_12`, its field at 0x18 copied from that of the machine in `local_0`, before it uses the task.
const FROM_FIELD: &str = "
        zero_bytes(byte_offset(Vm.Address(locals, 12), 0x8), 16);
        store_ref(Vm.Address(locals, 12), 0x18, load_u64(Vm.Address(locals, 0), 0x18));
        store_ref(Vm.Address(locals, 12), 0x28, p0);
        store_i32(Vm.Address(locals, 12), 0x0, (-1));
        func_000100(Vm.Address(locals, 12));
        Native.DEMO.USE(load_u64(byte_offset(Vm.Address(locals, 12), 0x8), 0x8));
        return 0;";

#[test]
fn a_method_that_holds_its_machine_in_a_local_and_copies_a_field_of_it_into_a_call_made_in_line_goes_back(
) {
    use crate::gta6::script::passes::async_await::joined_steps;

    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let held = unit_of(STUB, options);
    let mut read: Vec<tree::Function> = vec![held.classes[0].methods[0].function.clone()];
    read.extend(held.functions.iter().map(|m| m.function.clone()));
    let (functions, steps) = joined_steps(read, &cx);
    let mut home = held.clone();
    for method in &mut home.functions {
        if let Some(whole) = functions
            .iter()
            .find(|f| f.head.at == method.function.head.at)
        {
            method.function = whole.clone();
            method.is_async |= method.function.head.at == 0x700;
        }
    }
    let block = unit_of(FROM_FIELD, options)
        .functions
        .iter()
        .find(|m| m.function.head.at == 0x700)
        .expect("the block")
        .function
        .clone();
    // The kick-off read with its step also makes that step's machine in line from its own, the
    // copy of its field read as the fields pass reads one of a type the project declares.
    let mut made_in_line = block.body.clone();
    made_in_line.pop();
    for stmt in &mut made_in_line {
        if let tree::Stmt::Simple(Stmt::Store { value, .. }) = stmt {
            if matches!(value, Expr::Load { offset: 0x18, .. }) {
                let load = std::mem::replace(value, Expr::GuidEmpty);
                *value = Expr::Sugar {
                    kind: crate::gta6::script::ir::ExprSugar::Field { owner: MACHINE },
                    e: Box::new(load),
                };
            }
        }
    }
    let kick = (home.functions.iter_mut())
        .find(|m| m.function.head.at == 0x700)
        .expect("the kick-off");
    let at = (kick.function.body.iter())
        .position(|stmt| matches!(stmt, tree::Stmt::Simple(Stmt::Store { offset: 0x28, .. })))
        .expect("the copy of p0 into the machine");
    for (n, stmt) in made_in_line.into_iter().enumerate() {
        kick.function.body.insert(at + 1 + n, stmt);
    }
    let made = write_unit(&mut home, &steps, &cx);
    let text = texts(&home, &cx);
    // The call made in line is the call of the method, handed the field's variable.
    assert!(text.contains("DEMO.USE(func_000700(p0, p1));"), "{text}");
    for w in &made {
        assert!(
            runs_as(&w.back().expect("back"), &w.original),
            "{}",
            w.original.head.name
        );
    }
}

#[test]
fn a_fresh_single_use_caller_dissolves_a_step_with_an_unset_field() {
    let step = in_line().replacen(
        "local_2 = Native.DEMO.GET(local_1);",
        "Native.DEMO.USE(load_u64(p0, 0x28));\n        store_ref(p0, 0x28, 7);\n        local_2 = Native.DEMO.GET(local_1);",
        1,
    );
    let caller = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";
    let names = Names::default();
    let options = Options::at(crate::gta6::script::Level::Source);
    let project = alone();
    let cx = Context::new(&names, &project, options);
    let mut unit = unit_with(&step, caller, options);
    let made = write_unit(&mut unit, &BTreeSet::new(), &cx);
    let method = made
        .iter()
        .find(|w| w.original.head.at == 0x100)
        .expect("fresh single-use caller dissolves step with unset field");
    assert!(unit.classes.is_empty());
    assert!(runs_as(&method.back().expect("back"), &method.original));
    let mut text = String::new();
    print::function_in(&mut text, &method.whole, &cx);
    crate::gta6::script::reparse::agrees_source_named(
        &method.whole,
        &text,
        options,
        &project,
        &names,
    )
    .expect("zero-initialized method reparses");
}
