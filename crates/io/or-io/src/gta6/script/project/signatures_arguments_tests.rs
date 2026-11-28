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
