use super::super::tests::{function, listing};
use super::super::{first_read, of_function_read, settle, unseen};
use super::*;
use crate::gta6::script::class::Role;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::passes::{types, values};
use crate::gta6::script::project::{FieldFacts, Member, TypeFacts};
use crate::gta6::script::{Names, Stats};

fn invented(n: u64) -> TypeKey {
    TypeKey(0x0000_0001_0000_0000 | n)
}

fn object(n: u64) -> Kind {
    Kind::Object(invented(n).to_string())
}

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(1, at)
}

/// A new object of the invented type `n`, as a listing writes it.
fn new(n: u64) -> String {
    format!("Vm.NewObject(new VmType(\"{}\"))", invented(n))
}

/// A function of `params` parameters that reads each as nothing types it.
fn takes(at: u32, params: u32) -> String {
    let uses: Vec<String> = (0..params)
        .map(|n| format!("Native.DEMO.USE(p{n});"))
        .collect();
    function("void", at, params, &format!("{} return;", uses.concat()))
}

/// What the functions of `functions`, of program 1, show, each read as the indexer reads it, with nothing settled yet.
fn parts(functions: &[String]) -> Project {
    let names = Names::default();
    let mut stats = Stats::default();
    let mut project = Project::default();
    let text = listing(1, functions);
    let listing = Listing::open(&text).expect("the listing opens");
    for read in listing.functions() {
        let read = read.expect("the function reads");
        let mut f = cfg::lower(read).expect("the function lowers");
        let first = first_read(&f);
        values::run(&mut f, &names, &mut stats);
        types::run(&mut f, &names, &mut stats);
        of_function_read(&mut project, &f, first);
    }
    // As a compiled program's would: its type table is read, and holds what the test says.
    project.arguments.compiled.insert(1);
    project
}

/// Script types `n` of the objects the tests make, each a class under `base` where it has one.
fn classes(project: &mut Project, types: &[(u64, Option<u64>)]) {
    for (n, base) in types {
        let facts = TypeFacts {
            base: base.map(invented),
            ..TypeFacts::default()
        };
        project.types.insert(invented(*n), facts);
    }
}

/// The type `n` holds at `offset` a reference to an object of the type `to`.
fn field(project: &mut Project, n: u64, offset: u32, to: u64) {
    let fact = FieldFacts {
        offset,
        bytes: 8,
        kind: object(to),
    };
    project.fields.entry(invented(n)).or_default().push(fact);
}

fn solved(project: &mut Project) -> &Project {
    settle(project);
    by_calls(project);
    project
}

fn param(project: &Project, at: u32, cell: u32) -> Kind {
    let held = &project.signatures[&key(at)];
    let n = param_at(held, cell).expect("a parameter starts at the cell");
    held.params[n].kind.clone()
}

fn handed(project: &Project, at: u32) -> BTreeSet<u32> {
    project.handed.get(&key(at)).cloned().unwrap_or_default()
}

#[test]
fn a_parameter_some_way_into_which_no_read_call_shows_is_not_typed_by_the_calls() {
    let field_of = |at: u32| format!("func_{at:06X}(load_u64(local_0, 0x10));");
    let mut caller = format!("local_0 = {};", new(0xC1));
    for at in [0x10, 0x20, 0x30, 0x40, 0x50, 0x60] {
        caller.push_str(&field_of(at));
    }
    caller.push_str(" Native.DEMO.USE(Vm.Function(0x00000001U, 0x000020)); return;");
    let functions = [
        takes(0x10, 1),
        // Its reference taken: a delegate of it may be called with anything.
        takes(0x20, 1),
        // The engine runs it.
        takes(0x30, 1),
        // A slot holds it.
        takes(0x40, 1),
        // A caller whose calls were not read.
        takes(0x50, 1),
        takes(0x60, 1),
        function("void", 0x100, 0, &caller),
    ];
    let build = |functions: &[String]| {
        let mut project = parts(functions);
        classes(&mut project, &[(0xC1, None), (0xA1, None)]);
        field(&mut project, 0xC1, 0x10, 0xA1);
        project
    };
    let mut project = build(&functions);
    unseen(&mut project, 1, &[], Some(BTreeSet::from([key(0x30)])));
    let slots = TypeFacts {
        slots: BTreeMap::from([(4, key(0x40))]),
        ..TypeFacts::default()
    };
    project.types.insert(invented(0xD1), slots);
    project.calls.insert(key(0x200), vec![key(0x50)]);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    for at in [0x20, 0x30, 0x40, 0x50] {
        assert_ne!(param(project, at, 0), object(0xA1), "func_{at:06X}");
    }
    assert_eq!(param(project, 0x60, 0), object(0xA1));

    // Code no part read may call any function of the program.
    let mut any = build(&functions);
    unseen(&mut any, 1, &[], None);
    let any = solved(&mut any);
    assert_ne!(param(any, 0x10, 0), object(0xA1));
}

#[test]
fn what_a_caller_hands_on_of_a_parameter_it_changed_or_was_not_told_is_anything() {
    let typed = format!("load_u64({}, 0x10)", new(0xC1));
    let mut caller = String::new();
    for at in [0x10, 0x20, 0x30, 0x40, 0x50, 0x60] {
        caller.push_str(&format!("func_{at:06X}({typed}); "));
    }
    caller.push_str("Native.DEMO.USE(Vm.Function(0x00000001U, 0x000040)); return;");
    let functions = [
        takes(0x10, 1),
        // Assigned before it is passed on.
        function(
            "void",
            0x20,
            1,
            "p0 = Native.DEMO.GET(p0); func_000010(p0); return;",
        ),
        // Its address taken before it is passed on.
        function(
            "void",
            0x30,
            1,
            "Native.DEMO.USE(Vm.Address(parameters, 0)); func_000050(p0); return;",
        ),
        // Its reference taken: what it passes on came by a way no call shows.
        function("void", 0x40, 1, "func_000060(p0); return;"),
        takes(0x50, 1),
        takes(0x60, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x10, 0xA1);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x20, 0), object(0xA1));
    assert_eq!(param(project, 0x30, 0), object(0xA1));
    assert_ne!(param(project, 0x10, 0), object(0xA1), "assigned");
    assert_ne!(param(project, 0x50, 0), object(0xA1), "its address taken");
    assert_ne!(
        param(project, 0x60, 0),
        object(0xA1),
        "from a caller no call shows"
    );
}

/// The key of the runtime's object type, every class's line runs up to.
const OBJECT_TYPE: TypeKey = TypeKey(0x8000_0000);

/// The script class `n` of program 1 under `base`, its table holding each of `slots`.
fn class(n: u64, base: TypeKey, slots: &[(u32, u32)]) -> (TypeKey, TypeFacts) {
    let facts = TypeFacts {
        home: 1,
        base: Some(base),
        slots: slots.iter().map(|(slot, at)| (*slot, key(*at))).collect(),
        ..TypeFacts::default()
    };
    (invented(n), facts)
}

/// A call through slot 5 of the class C1 with an object of C1 and one of the type `n`.
fn through(n: u64) -> String {
    format!(
        "Virtual.type_00000001000000C1.Method_5({}, {});",
        new(0xC1),
        new(n)
    )
}

/// The functions of a line of slot 5: C1's, and C2's override of it, each taking a receiver and one cell; a call through the slot, and one naming the override, each with another type of A1's.
fn a_line(extra: &[String]) -> Vec<String> {
    let caller = format!(
        "{} func_000020({}, {}); return;",
        through(0xA2),
        new(0xC2),
        new(0xA3)
    );
    let mut functions = vec![
        takes(0x10, 2),
        takes(0x20, 2),
        function("void", 0x100, 0, &caller),
    ];
    functions.extend(extra.iter().cloned());
    functions
}

/// The types of [`a_line`]: C1 under the runtime's object type holding `slot`, C2 under C1 overriding it, and A2 and A3 under A1.
fn a_line_types(project: &mut Project, slot: u32) {
    project.types.extend([
        class(0xC1, OBJECT_TYPE, &[(slot, 0x10)]),
        class(0xC2, invented(0xC1), &[(slot, 0x20)]),
    ]);
    classes(
        project,
        &[(0xA1, None), (0xA2, Some(0xA1)), (0xA3, Some(0xA1))],
    );
    for function in [0x10, 0x20] {
        let member = Member {
            owner: invented(if function == 0x10 { 0xC1 } else { 0xC2 }),
            role: Role::Method,
            is_static: false,
            slot: Some(slot),
        };
        project.members.insert(key(function), member);
    }
}

/// Settles `project` and types its parameters by the calls, program 1 read whole where `whole`.
fn typed_with(project: &mut Project, whole: bool) {
    settle(project);
    if whole {
        project.outside.closed = vec![1];
    }
    by_calls(project);
}

#[test]
fn a_line_some_program_of_which_was_not_read_whole_takes_no_type() {
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    typed_with(&mut project, false);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
    // A type under the line's of a program not read whole may run it.
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    let (ty, mut facts) = class(0xC3, invented(0xC2), &[]);
    facts.home = 2;
    project.types.insert(ty, facts);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}

#[test]
fn a_function_of_a_program_whose_type_table_was_not_read_takes_nothing_from_its_calls() {
    let caller = format!(
        "local_0 = {}; func_000010(load_u64(local_0, 0x10)); return;",
        new(0xC1)
    );
    let functions = [takes(0x10, 1), function("void", 0x100, 0, &caller)];
    let read = |compiled: bool| {
        let mut project = parts(&functions);
        classes(&mut project, &[(0xC1, None), (0xA1, None)]);
        field(&mut project, 0xC1, 0x10, 0xA1);
        if !compiled {
            project.arguments.compiled.clear();
        }
        typed_with(&mut project, true);
        project
    };
    let project = read(false);
    assert!(handed(&project, 0x10).is_empty());
    assert_eq!(param(&project, 0x10, 0), Kind::Unknown);
    // With the table read the same call types it.
    let project = read(true);
    assert_eq!(handed(&project, 0x10), BTreeSet::from([0]));
}
