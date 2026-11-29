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
fn a_field_the_layouts_type_read_through_an_object_made_types_the_parameter_it_is_handed() {
    let caller = format!(
        "local_0 = {}; func_000010(load_u64(local_0, 0x10)); func_000010(0UL); func_000020(load_u64(local_0, 0x18)); return;",
        new(0xC1)
    );
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(
        &mut project,
        &[(0xC1, None), (0xA1, None), (0xA2, Some(0xA1))],
    );
    field(&mut project, 0xC1, 0x10, 0xA2);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(0xA2));
    assert_eq!(handed(project, 0x10), BTreeSet::from([0]));
    // A field the layouts do not type is what may be anything.
    assert_eq!(param(project, 0x20, 0), Kind::Unknown);
    assert!(handed(project, 0x20).is_empty());
}

#[test]
fn the_receiver_of_a_member_and_what_it_holds_type_the_parameters_they_are_handed() {
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function(
            "void",
            0x30,
            1,
            "func_000010(p0); func_000020(load_u64(p0, 0x18)); return;",
        ),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x18, 0xA1);
    let member = Member {
        owner: invented(0xC1),
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project.members.insert(key(0x30), member.clone());
    let typed = solved(&mut project);
    assert_eq!(param(typed, 0x10, 0), object(0xC1));
    assert_eq!(param(typed, 0x20, 0), object(0xA1));

    // A static member takes no receiver.
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x18, 0xA1);
    let still = Member {
        is_static: true,
        ..member
    };
    project.members.insert(key(0x30), still);
    let typed = solved(&mut project);
    assert_ne!(param(typed, 0x10, 0), object(0xC1));
    assert!(handed(typed, 0x10).is_empty() && handed(typed, 0x20).is_empty());
}

#[test]
fn a_parameter_passed_on_as_it_came_is_what_its_own_calls_hand_it() {
    let caller = format!(
        "local_0 = {}; func_000020(load_u64(local_0, 0x10)); func_000030(load_u64(local_0, 0x10)); return;",
        new(0xC1)
    );
    let functions = [
        takes(0x10, 1),
        function("void", 0x20, 1, "func_000010(p0); return;"),
        // Calls itself with what it was handed, and passes it on.
        function(
            "void",
            0x30,
            1,
            "if (((as_u64(p0) == 0))) { return; } func_000030(p0); func_000040(p0); return;",
        ),
        takes(0x40, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x10, 0xA1);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x20, 0), object(0xA1));
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    assert_eq!(param(project, 0x30, 0), object(0xA1));
    assert_eq!(param(project, 0x40, 0), object(0xA1));
}

#[test]
fn a_field_read_through_a_parameter_is_of_its_type_once_a_round_before_has_typed_the_parameter() {
    let caller = format!(
        "local_0 = {}; func_000020(load_u64(local_0, 0x8)); return;",
        new(0xC1)
    );
    let functions = [
        takes(0x10, 1),
        function("void", 0x20, 1, "func_000010(load_u64(p0, 0x10)); return;"),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xC2, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x8, 0xC2);
    field(&mut project, 0xC2, 0x10, 0xA1);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x20, 0), object(0xC2));
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    // One round types the first, a second the field through it, and a third types no more.
    assert_eq!(project.arguments.rounds(), 3);
}

#[test]
fn objects_of_two_types_type_a_parameter_as_the_nearest_type_both_are_and_null_as_nothing() {
    let caller = format!(
        "func_000010({}); func_000010({}); func_000010(0UL); func_000020({}); func_000020({}); return;",
        new(0xA2),
        new(0xA3),
        new(0xA2),
        new(0xB1)
    );
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(
        &mut project,
        &[
            (0xA1, None),
            (0xA2, Some(0xA1)),
            (0xA3, Some(0xA1)),
            (0xB1, None),
        ],
    );
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    assert_ne!(param(project, 0x20, 0), object(0xA2));
    assert!(handed(project, 0x20).is_empty());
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

#[test]
fn a_cell_a_call_hands_part_of_a_value_of_several_cells_or_nothing_is_anything() {
    let a = format!("load_u64({}, 0x10)", new(0xC1));
    let caller = format!(
        "func_000010({a}, {a}); func_000010(load_bytes(Vm.Address(locals, 0), 0, 16)); func_000020({a}, {a}); func_000020({a}); func_000030(3, {a}); func_000030({a}, func_000040(1)); return;"
    );
    let functions = [
        takes(0x10, 2),
        takes(0x20, 2),
        takes(0x30, 2),
        function("VmValue", 0x40, 1, "return Native.DEMO.GET(p0);"),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x10, 0xA1);
    let project = solved(&mut project);
    assert_ne!(
        param(project, 0x10, 0),
        object(0xA1),
        "a value of two cells"
    );
    assert_ne!(
        param(project, 0x10, 1),
        object(0xA1),
        "a value of two cells"
    );
    assert_eq!(param(project, 0x20, 0), object(0xA1));
    assert_ne!(
        param(project, 0x20, 1),
        object(0xA1),
        "a call that hands one cell"
    );
    // An argument whose cells are not said: no cell of the callee is what any call says.
    assert_ne!(param(project, 0x30, 1), object(0xA1), "cells not said");
}

#[test]
fn a_typing_again_with_other_fields_starts_from_what_the_calls_alone_hand() {
    let caller = format!(
        "local_0 = {}; func_000010(load_u64(local_0, 0x10)); return;",
        new(0xC1)
    );
    let functions = [takes(0x10, 1), function("void", 0x100, 0, &caller)];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None), (0xA2, None)]);
    field(&mut project, 0xC1, 0x10, 0xA1);
    settle(&mut project);
    by_calls(&mut project);
    assert_eq!(param(&project, 0x10, 0), object(0xA1));
    by_calls(&mut project);
    assert_eq!(param(&project, 0x10, 0), object(0xA1));
    // The fields settled again: the cell is what they now say, or nothing.
    project.fields.clear();
    field(&mut project, 0xC1, 0x10, 0xA2);
    by_calls(&mut project);
    assert_eq!(param(&project, 0x10, 0), object(0xA2));
    project.fields.clear();
    by_calls(&mut project);
    assert_eq!(param(&project, 0x10, 0), Kind::Unknown);
    assert!(project.handed.is_empty());
}

#[test]
fn a_field_of_a_value_type_or_of_a_type_the_project_does_not_hold_types_nothing() {
    let caller = format!(
        "func_000010(load_u64({c}, 0x10)); func_000020(load_u64({c}, 0x18)); func_000030({}); return;",
        new(0xE1),
        c = new(0xC1)
    );
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        takes(0x30, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    let value = TypeFacts {
        flags: 0x4,
        ..TypeFacts::default()
    };
    project.types.insert(invented(0xB1), value);
    field(&mut project, 0xC1, 0x10, 0xB1);
    field(&mut project, 0xC1, 0x18, 0xF1);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), Kind::Unknown);
    assert_eq!(param(project, 0x20, 0), Kind::Unknown);
    assert!(handed(project, 0x30).is_empty());
}

#[test]
fn a_cast_to_a_type_and_an_element_of_an_array_the_layouts_type_type_the_parameters_they_are_handed(
) {
    let cast = format!(
        "Vm.Intrinsic(\"cast<{}>\", 1, Native.DEMO.GET(1))[0]",
        invented(0xA1)
    );
    let element = format!(
        "Vm.Intrinsic(\"array_get_u64\", 1, load_u64({}, 0x10), 0)[0]",
        new(0xC1)
    );
    let caller = format!("func_000010({cast}); func_000020({element}); return;");
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    let array = FieldFacts {
        offset: 0x10,
        bytes: 8,
        kind: Kind::Array(Box::new(object(0xA1))),
    };
    project
        .fields
        .entry(invented(0xC1))
        .or_default()
        .push(array);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    assert_eq!(param(project, 0x20, 0), object(0xA1));
}

#[test]
fn before_the_fields_are_settled_again_only_cells_no_field_is_read_for_are_typed() {
    let cast = format!(
        "Vm.Intrinsic(\"cast<{}>\", 1, Native.DEMO.GET(1))[0]",
        invented(0xC1)
    );
    let caller = format!(
        "local_0 = {cast}; func_000010(local_0); func_000020(load_u64(local_0, 0x10)); return;"
    );
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x10, 0xA1);
    settle(&mut project);
    by_calls_before_fields(&mut project);
    assert_eq!(handed(&project, 0x10), BTreeSet::from([0]));
    assert_eq!(param(&project, 0x20, 0), Kind::Unknown);
    by_calls(&mut project);
    assert_eq!(param(&project, 0x10, 0), object(0xC1));
    assert_eq!(param(&project, 0x20, 0), object(0xA1));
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
fn a_line_of_slots_takes_the_nearest_type_every_call_through_the_slot_and_by_name_hands_it() {
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    // Each function of the line takes what any call of the line hands: A2 through the slot, A3
    // by name, so A1, in the base's function and in the override alike.
    assert_eq!(param(&project, 0x10, 1), object(0xA1));
    assert_eq!(param(&project, 0x20, 1), object(0xA1));
    assert_eq!(handed(&project, 0x10), BTreeSet::from([1]));
    assert_eq!(handed(&project, 0x20), BTreeSet::from([1]));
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
fn a_line_in_a_slot_of_the_runtimes_object_type_takes_no_type() {
    let caller = format!(
        "Virtual.type_00000001000000C1.Method_2({}, {}); return;",
        new(0xC1),
        new(0xA2)
    );
    let functions = [
        takes(0x10, 2),
        takes(0x20, 2),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    a_line_types(&mut project, 2);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}

#[test]
fn a_line_of_a_class_not_under_the_runtimes_object_type_alone_takes_no_type() {
    for base in [None, Some(TypeKey(0x8000_0014))] {
        let mut project = parts(&a_line(&[]));
        a_line_types(&mut project, 5);
        if let Some(facts) = project.types.get_mut(&invented(0xC1)) {
            facts.base = base;
        }
        typed_with(&mut project, true);
        assert!(handed(&project, 0x10).is_empty(), "{base:?}");
        assert!(handed(&project, 0x20).is_empty(), "{base:?}");
    }
}

#[test]
fn a_line_a_function_of_which_fills_a_slot_of_an_interface_of_the_runtime_takes_no_type() {
    // An interface of the runtime's, and one the project does not hold, which may be one.
    for interface in [TypeKey(0x8000_0050), invented(0xB9)] {
        let mut project = parts(&a_line(&[]));
        a_line_types(&mut project, 5);
        let slots = BTreeMap::from([(0, BTreeSet::from([key(0x20)]))]);
        project.implemented.insert(interface, slots);
        typed_with(&mut project, true);
        assert!(handed(&project, 0x10).is_empty(), "{interface}");
        assert!(handed(&project, 0x20).is_empty(), "{interface}");
    }
    // A script's interface is called through by script code alone.
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    classes(&mut project, &[(0xB9, None)]);
    let slots = BTreeMap::from([(0, BTreeSet::from([key(0x20)]))]);
    project.implemented.insert(invented(0xB9), slots);
    typed_with(&mut project, true);
    assert_eq!(param(&project, 0x10, 1), object(0xA1));
    assert_eq!(param(&project, 0x20, 1), object(0xA1));
}

#[test]
fn a_line_a_delegate_of_whose_slot_or_a_reference_to_a_function_of_which_is_taken_takes_no_type() {
    let delegate = format!(
        "Native.DEMO.USE(Vm.VirtualFunction({}, new VmType(\"{}\"), 5)); return;",
        new(0xC2),
        invented(0xC2)
    );
    let mut project = parts(&a_line(&[function("void", 0x200, 0, &delegate)]));
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
    // So does one a reference to a function of which is taken.
    let taken = "Native.DEMO.USE(Vm.Function(0x00000001U, 0x000020)); return;";
    let mut project = parts(&a_line(&[function("void", 0x200, 0, taken)]));
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}

#[test]
fn a_line_code_no_part_read_or_no_table_may_call_through_takes_no_type() {
    // Code no part read calls through slots of that number.
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    project.unseen_slots.insert(5);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
    // Through a type it names: what that slot of the type may run.
    for (through, typed) in [(invented(0xC2), false), (invented(0xD1), true)] {
        let mut project = parts(&a_line(&[]));
        a_line_types(&mut project, 5);
        project.types.extend([class(0xD1, OBJECT_TYPE, &[])]);
        project.unseen_slots.insert(5);
        super::super::unseen_through(&mut project, BTreeSet::from([(Some(through), 5)]));
        typed_with(&mut project, true);
        assert_eq!(handed(&project, 0x20).is_empty(), !typed, "{through}");
    }
    // A call through a type the project does not hold, in a slot of that number.
    let unknown = format!(
        "Virtual.type_00000001000000D1.Method_5({}, {}); return;",
        new(0xC2),
        new(0xB1)
    );
    let mut project = parts(&a_line(&[function("void", 0x200, 0, &unknown)]));
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}

#[test]
fn a_line_whose_functions_take_other_cells_or_a_call_of_which_hands_fewer_takes_no_type() {
    let mut functions = a_line(&[]);
    functions[1] = takes(0x20, 3);
    let mut project = parts(&functions);
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
    let fewer = format!("func_000010({}); return;", new(0xC1));
    let mut project = parts(&a_line(&[function("void", 0x200, 0, &fewer)]));
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}

#[test]
fn a_line_a_table_holds_a_function_of_where_the_project_keeps_no_slot_takes_no_type() {
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    let held = (invented(0xE1), 5, key(0x20));
    project.arguments.foreign.insert(held);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
    // One a base of the type holds there is reached through the base.
    let mut project = parts(&a_line(&[]));
    a_line_types(&mut project, 5);
    let (ty, facts) = class(0xE2, invented(0xC2), &[]);
    project.types.insert(ty, facts);
    project.arguments.foreign.insert((ty, 5, key(0x20)));
    typed_with(&mut project, true);
    assert_eq!(param(&project, 0x20, 1), object(0xA1));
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

#[test]
fn a_function_a_table_holds_that_no_line_keeps_takes_nothing_from_the_calls_that_name_it() {
    let caller = format!("func_000010({}); return;", new(0xA2));
    let functions = [takes(0x10, 1), function("void", 0x100, 0, &caller)];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xA1, None), (0xA2, Some(0xA1))]);
    project.arguments.tabled.insert(key(0x10));
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty());
    assert_eq!(param(&project, 0x10, 0), Kind::Unknown);
}

#[test]
fn what_a_function_of_a_line_passes_on_of_its_parameter_is_what_the_line_is_handed() {
    let mut functions = a_line(&[takes(0x40, 1)]);
    functions[0] = function("void", 0x10, 2, "func_000040(p1); return;");
    let mut project = parts(&functions);
    a_line_types(&mut project, 5);
    typed_with(&mut project, true);
    assert_eq!(param(&project, 0x10, 1), object(0xA1));
    assert_eq!(param(&project, 0x40, 0), object(0xA1));
}

#[test]
fn a_call_through_a_class_nothing_of_whose_line_holds_the_slot_runs_no_line_but_where_a_base_is_not_held(
) {
    let through = format!(
        "Virtual.type_00000001000000D1.Method_5({}, {}); return;",
        new(0xC2),
        new(0xB1)
    );
    // Every base of D1 is held, and none holds the slot: the call runs nothing of the line.
    let mut project = parts(&a_line(&[function("void", 0x200, 0, &through)]));
    a_line_types(&mut project, 5);
    project.types.extend([class(0xD1, OBJECT_TYPE, &[])]);
    typed_with(&mut project, true);
    assert_eq!(param(&project, 0x10, 1), object(0xA1));
    // A base of D1 the project does not hold may hold it.
    let mut project = parts(&a_line(&[function("void", 0x200, 0, &through)]));
    a_line_types(&mut project, 5);
    project.types.extend([class(0xD1, invented(0xE9), &[])]);
    typed_with(&mut project, true);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}
