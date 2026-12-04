use super::super::tests::{function, listing};
use super::super::{
    first_read, of_function_read, settle, state_natives, stated_places, switched, unseen,
};
use super::*;
use crate::class::Role;
use crate::ir::Const;
use crate::listing::Listing;
use crate::passes::{types, values};
use crate::project::{FieldFacts, Member, Signature, TypeFacts};
use crate::{Names, Options, Pass, Stats};
use or_io::gta5::script::natives::{NativeDb, NativeName, NativeParam};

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

fn result(project: &Project, at: u32) -> Kind {
    project.signatures[&key(at)].result.clone()
}

/// A cast of what a native hands back to the invented type `n`.
fn cast(n: u64) -> String {
    format!(
        "Vm.Intrinsic(\"cast<{}>\", 1, Native.DEMO.GET(1))[0]",
        invented(n)
    )
}

#[test]
fn a_result_every_return_of_which_is_an_object_of_one_line_of_types_or_null_is_of_their_nearest_type(
) {
    let either = format!(
        "if (((as_u64(p0) == 0))) {{ return 0UL; }} if (((as_u64(p0) == 1))) {{ return {}; }} return {};",
        cast(0xA2),
        cast(0xA3)
    );
    let loaded = "return load_u64(p0, 0x10);";
    let caller = format!(
        "func_000080({}); local_0 = func_000040({}); func_000090(local_0); func_000090(local_0); return;",
        new(0xA2),
        new(0xC1)
    );
    let functions = [
        function("VmValue", 0x10, 1, &either),
        function("VmValue", 0x20, 1, loaded),
        function("VmValue", 0x30, 1, "return p0;"),
        // What a function hands back of another's result is that result, in the same round.
        function("VmValue", 0x40, 1, "return func_000020(p0);"),
        function("VmValue", 0x50, 0, "return Native.DEMO.GET(1);"),
        function(
            "VmValue",
            0x60,
            1,
            &format!(
                "if (((as_u64(p0) == 0))) {{ return 5; }} return {};",
                cast(0xA2)
            ),
        ),
        // A parameter no call hands anything is handed nothing.
        function("VmValue", 0x70, 1, "return p0;"),
        function("VmValue", 0x80, 1, "return p0;"),
        takes(0x90, 1),
        function("void", 0x100, 0, &caller),
    ];
    let mut project = parts(&functions);
    classes(
        &mut project,
        &[
            (0xC1, None),
            (0xA1, None),
            (0xA2, Some(0xA1)),
            (0xA3, Some(0xA1)),
        ],
    );
    field(&mut project, 0xC1, 0x10, 0xA2);
    let member = Member {
        owner: invented(0xC1),
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project.members.insert(key(0x30), member.clone());
    project.members.insert(key(0x20), member);
    let project = solved(&mut project);
    assert_eq!(result(project, 0x10), object(0xA1));
    assert_eq!(result(project, 0x20), object(0xA2));
    assert_eq!(result(project, 0x30), object(0xC1));
    assert_eq!(result(project, 0x40), object(0xA2));
    assert_eq!(result(project, 0x80), object(0xA2));
    for at in [0x10, 0x20, 0x30, 0x40, 0x80] {
        assert!(project.returned.contains(&key(at)), "{at:#X}");
    }
    // A native's result, a constant other than null, and what nothing hands are of no type.
    for at in [0x50, 0x60, 0x70] {
        assert!(!matches!(result(project, at), Kind::Object(_)), "{at:#X}");
        assert!(!project.returned.contains(&key(at)), "{at:#X}");
    }
    // A typed result types what it is handed to.
    assert_eq!(param(project, 0x90, 0), object(0xA2));
}

#[test]
fn a_field_read_through_a_typed_result_is_of_its_type_once_a_round_before_has_typed_the_result() {
    let caller = "local_0 = func_000020(); func_000010(load_u64(local_0, 0x10)); func_000010(load_u64(local_0, 0x10)); return;";
    let functions = [
        takes(0x10, 1),
        function("VmValue", 0x20, 0, &format!("return {};", cast(0xC1))),
        function("void", 0x100, 0, caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    field(&mut project, 0xC1, 0x10, 0xA1);
    settle(&mut project);
    // Before the fields stand, the result alone.
    by_calls_before_fields(&mut project);
    assert_eq!(result(&project, 0x20), object(0xC1));
    assert_eq!(param(&project, 0x10, 0), Kind::Unknown);
    by_calls(&mut project);
    assert_eq!(result(&project, 0x20), object(0xC1));
    assert_eq!(param(&project, 0x10, 0), object(0xA1));
    assert!(project.arguments.rounds() >= 2);
}

#[test]
fn a_result_some_return_of_which_may_be_anything_or_of_a_function_not_read_is_of_no_type() {
    // A `return` of a local whose address is handed out, or of a variable no assignment of
    // which is read, may be anything.
    let reached = format!(
        "local_0 = {}; Native.DEMO.USE(Vm.Address(locals, 0)); return local_0;",
        cast(0xA1)
    );
    let functions = [
        function("VmValue", 0x10, 0, &reached),
        function("VmValue", 0x20, 0, "return func_000030();"),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xA1, None)]);
    // A function no part read: its signature alone.
    let unread = Signature {
        params: Vec::new(),
        returns: 1,
        result: Kind::Unknown,
    };
    project.signatures.insert(key(0x30), unread);
    let project = solved(&mut project);
    assert_eq!(result(project, 0x10), Kind::Unknown);
    assert_eq!(result(project, 0x20), Kind::Unknown);
    assert!(project.returned.is_empty());
}

/// The functions of a line of slot `slot`, each returning a cast to its own type, a function handing on what a call through the slot hands back, and a caller handing that on.
fn returning_line(slot: u32) -> Vec<String> {
    let through = format!("return Virtual.type_00000001000000C1.Method_{slot}(p0, p1);");
    // Each slot the tests return through is declared to hand back one cell.
    assert!(matches!(slot, 3 | 6));
    let caller = format!(
        "local_0 = func_000030({}, 0UL); func_000040(local_0); func_000040(local_0); return;",
        new(0xC1)
    );
    vec![
        function("VmValue", 0x10, 2, &format!("return {};", cast(0xA2))),
        function("VmValue", 0x20, 2, &format!("return {};", cast(0xA3))),
        function("VmValue", 0x30, 2, &through),
        takes(0x40, 1),
        function("void", 0x100, 0, &caller),
    ]
}

#[test]
fn a_call_through_a_slot_whose_kept_line_hands_back_objects_hands_back_their_nearest_type() {
    let mut project = parts(&returning_line(6));
    a_line_types(&mut project, 6);
    typed_with(&mut project, true);
    assert_eq!(result(&project, 0x30), object(0xA1));
    assert_eq!(param(&project, 0x40, 0), object(0xA1));
    for at in [0x10, 0x20] {
        assert_eq!(project.slot_results.get(&key(at)), Some(&object(0xA1)));
    }
    // A line some program of which was not read whole, or one in a slot the runtime may fill.
    for (slot, whole) in [(6, false), (3, true)] {
        let mut project = parts(&returning_line(slot));
        a_line_types(&mut project, slot);
        typed_with(&mut project, whole);
        assert!(!matches!(result(&project, 0x30), Kind::Object(_)), "{slot}");
        assert!(!project.slot_results.contains_key(&key(0x10)), "{slot}");
    }
    // A function of the line that hands back what may be anything.
    let mut functions = returning_line(6);
    functions[1] = function("VmValue", 0x20, 2, "return Native.DEMO.GET(1);");
    let mut project = parts(&functions);
    a_line_types(&mut project, 6);
    typed_with(&mut project, true);
    assert!(!matches!(result(&project, 0x30), Kind::Object(_)));
    assert!(!project.slot_results.contains_key(&key(0x10)));
}

#[test]
fn a_typing_again_takes_back_what_the_one_before_gave_a_result_and_a_line() {
    let mut functions = returning_line(6);
    functions.push(function("VmValue", 0x50, 1, "return load_u64(p0, 0x10);"));
    let mut project = parts(&functions);
    a_line_types(&mut project, 6);
    field(&mut project, 0xC1, 0x10, 0xA2);
    let member = Member {
        owner: invented(0xC1),
        role: Role::Method,
        is_static: false,
        slot: None,
    };
    project.members.insert(key(0x50), member);
    typed_with(&mut project, true);
    assert_eq!(result(&project, 0x50), object(0xA2));
    assert_eq!(project.slot_results.get(&key(0x10)), Some(&object(0xA1)));
    // The same facts type the same again.
    let once = project.clone();
    by_calls(&mut project);
    assert_eq!(project.signatures, once.signatures);
    assert_eq!(project.slot_results, once.slot_results);
    // Where the facts no longer say so, what the typing before gave is taken back.
    if let Some(fields) = project.fields.get_mut(&invented(0xC1)) {
        fields
            .iter_mut()
            .for_each(|field| field.kind = Kind::Pointer);
    }
    if let Some(facts) = project.types.get_mut(&invented(0xA3)) {
        facts.base = None;
    }
    by_calls(&mut project);
    assert_eq!(result(&project, 0x50), Kind::Unknown);
    assert!(!project.returned.contains(&key(0x50)));
    assert!(!project.slot_results.contains_key(&key(0x10)));
    assert!(!project.slot_results.contains_key(&key(0x20)));
}

#[test]
fn a_parameter_every_call_hands_a_value_of_one_plain_kind_is_of_that_kind() {
    let caller = [
        // An operator's `int`, beside a constant it holds.
        "func_000010(((as_i32(p0) + as_i32(1)))); func_000010(7);",
        // A cell widened as a `uint`'s is none an `int` widens to.
        "func_000020(((as_i32(p0) + as_i32(1)))); func_000020(as_u32(p1));",
        // Constants alone are of no kind.
        "func_000030(5); func_000030(-3);",
        // A parameter passed on as it came is what its calls hand it.
        "func_000040(((as_i32(p1) * as_i32(2))));",
        // Four bytes loaded are widened by their sign, which says nothing of what they are.
        "func_000060(load_i32(p1, 0x8)); func_000060(-1);",
        // A truth and a float are each a kind.
        "func_000070(((as_i32(p0) < as_i32(3)))); func_000080(((as_f32(p1) * as_f32(2.5f))));",
        // A parameter every call widens as an `int`, of no kind itself, hands one on.
        "func_0000B0(3); func_0000B0(4); func_0000C0(((as_i32(p0) + as_i32(2))));",
        "return;",
    ]
    .concat();
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        takes(0x30, 1),
        function("void", 0x40, 1, "func_000050(p0); return;"),
        takes(0x50, 1),
        takes(0x60, 1),
        takes(0x70, 1),
        takes(0x80, 1),
        function("void", 0xB0, 1, "func_0000C0(p0); return;"),
        takes(0xC0, 1),
        function("void", 0x100, 2, &caller),
    ];
    let mut project = parts(&functions);
    let project = solved(&mut project);
    assert_eq!(param(project, 0xB0, 0), Kind::Unknown);
    assert_eq!(param(project, 0xC0, 0), Kind::I32);
    assert_eq!(param(project, 0x10, 0), Kind::I32);
    assert_eq!(handed(project, 0x10), BTreeSet::from([0]));
    assert_eq!(param(project, 0x20, 0), Kind::Unknown);
    assert_eq!(param(project, 0x30, 0), Kind::Unknown);
    assert!(handed(project, 0x30).is_empty());
    assert_eq!(param(project, 0x40, 0), Kind::I32);
    assert_eq!(param(project, 0x50, 0), Kind::I32);
    assert_eq!(param(project, 0x60, 0), Kind::Unknown);
    assert!(handed(project, 0x60).is_empty());
    assert_eq!(param(project, 0x70, 0), Kind::Bool);
    assert_eq!(param(project, 0x80, 0), Kind::F32);
}

#[test]
fn a_constant_a_plain_kind_does_not_hold_or_a_value_of_no_kind_leaves_the_parameter_untyped() {
    let caller = [
        // A truth is zero or one: a two is none.
        "func_000010(((as_i32(p0) < as_i32(3)))); func_000010(2);",
        // A whole cell of eight bytes may be anything.
        "func_000020(((as_i32(p0) + as_i32(1)))); func_000020(load_u64(p1, 0x8));",
        // A parameter passed on holds what its own calls hand it, here what may be anything.
        "func_000030(((as_i32(p0) + as_i32(1)))); func_000040(p1);",
        // One of a function no call reaches is handed nothing, which a run of it does not know.
        "func_000060(((as_i32(p0) + as_i32(1))));",
        "return;",
    ]
    .concat();
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        takes(0x30, 1),
        function("void", 0x40, 1, "func_000030(p0); return;"),
        function("void", 0x50, 1, "func_000060(p0); return;"),
        takes(0x60, 1),
        function("void", 0x100, 2, &caller),
        function(
            "void",
            0x110,
            0,
            "func_000100(0, Native.DEMO.GET(1)); return;",
        ),
    ];
    let mut project = parts(&functions);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), Kind::Unknown);
    assert_eq!(param(project, 0x20, 0), Kind::Unknown);
    assert_eq!(param(project, 0x30, 0), Kind::Unknown);
    assert_eq!(param(project, 0x60, 0), Kind::Unknown);
}

#[test]
fn a_result_every_return_of_which_hands_back_one_plain_kind_is_of_it_and_so_is_one_handed_on() {
    let functions = [
        // A parameter every call hands an `int`, and a constant an `int` holds.
        function(
            "VmValue",
            0x10,
            2,
            "if (((as_i32(p1) == 0))) { return p0; } return 4;",
        ),
        function("VmValue", 0x20, 1, "return func_000010(p0, 0);"),
        // A return of a whole cell may be anything.
        function(
            "VmValue",
            0x30,
            1,
            "if (((as_i32(p0) == 0))) { return load_u64(p0, 0x8); } return ((as_i32(p0) + as_i32(1)));",
        ),
        // A float's bits widened by their sign are no float's cell; widened by zeroes they are.
        function(
            "VmValue",
            0x40,
            1,
            "if (((as_i32(p0) == 0))) { return 0xFFFFFFFFBF800000; } return ((as_f32(load_i32(p0, 0x8)) * as_f32(2.5f)));",
        ),
        function(
            "VmValue",
            0x50,
            1,
            "if (((as_i32(p0) == 0))) { return 0xBF800000; } return ((as_f32(load_i32(p0, 0x8)) * as_f32(2.5f)));",
        ),
        function(
            "void",
            0x100,
            1,
            "Native.DEMO.USE(func_000020(((as_i32(p0) + as_i32(1))))); Native.DEMO.USE(func_000030(p0)); Native.DEMO.USE(func_000040(p0)); Native.DEMO.USE(func_000050(p0)); return;",
        ),
    ];
    let mut project = parts(&functions);
    let project = solved(&mut project);
    let result = |at: u32| project.signatures[&key(at)].result.clone();
    assert_eq!(result(0x10), Kind::I32);
    assert!(project.returned.contains(&key(0x10)));
    assert_eq!(result(0x20), Kind::I32);
    assert_eq!(result(0x30), Kind::Unknown);
    assert_eq!(result(0x40), Kind::Unknown);
    assert_eq!(result(0x50), Kind::F32);
}

/// The key the code calls `Native.DEMO.GET` by, as the listing of `functions` reads it.
fn native_of(functions: &[String]) -> u64 {
    let text = listing(1, functions);
    let listing = Listing::open(&text).expect("the listing opens");
    let mut found = None;
    for read in listing.functions() {
        let f = cfg::lower(read.expect("the function reads")).expect("the function lowers");
        for block in &f.cfg.blocks {
            for stmt in &block.stmts {
                stmt.each_expr(&mut |top| {
                    top.walk(&mut |e| {
                        if let Expr::Call {
                            callee: callee @ Callee::Native { name, .. },
                            ..
                        } = e
                        {
                            if name.ends_with("GET") {
                                found = found.or(native_key(callee));
                            }
                        }
                    })
                });
            }
        }
    }
    found.expect("the code calls a native")
}

#[test]
fn a_result_a_natives_list_states_types_what_it_is_handed_to_apart_from_what_the_code_proves() {
    let caller = [
        "local_0 = Native.DEMO.GET(1); func_000010(local_0);",
        "func_000020(local_0); func_000020(((as_i32(p0) + as_i32(1))));",
        "return;",
    ]
    .concat();
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function("void", 0x100, 1, &caller),
    ];
    let native = native_of(&functions);
    let typed = |stated: Option<(Kind, u32)>| {
        let mut project = parts(&functions);
        project
            .natives_stated
            .extend(stated.map(|stated| (native, stated)));
        settle(&mut project);
        by_calls(&mut project);
        project
    };
    let project = typed(Some((Kind::I32, 1)));
    assert_eq!(param(&project, 0x10, 0), Kind::I32);
    assert_eq!(param(&project, 0x20, 0), Kind::I32);
    let stated =
        |at: u32| (project.stated.cells.get(&key(at))).is_some_and(|cells| cells.contains(&0));
    assert!(stated(0x10) && stated(0x20));
    // The list's word proves nothing a run may hold, nor a widening the types pass takes.
    assert!(project.widened_cells(&key(0x10)).is_empty());
    // A call that fills other cells than the list says is no call of what it states.
    let project = typed(Some((Kind::I32, 2)));
    assert_eq!(param(&project, 0x10, 0), Kind::Unknown);
    // With no list the native's result may be anything, and nothing rests on a list.
    let project = typed(None);
    assert_eq!(param(&project, 0x10, 0), Kind::Unknown);
    assert_eq!(param(&project, 0x20, 0), Kind::Unknown);
    assert!(project.stated.is_empty());
}

#[test]
fn a_call_through_a_slot_hands_a_plain_kind_only_where_the_type_it_names_holds_a_function_of_the_line(
) {
    let call = |ty: u64| {
        format!(
            "return Virtual.type_00000001000000{ty:02X}.Method_6({}, 0);",
            new(0xC1)
        )
    };
    let functions = [
        function(
            "VmValue",
            0x10,
            2,
            "return ((as_i32(load_i32(p0, 0x8)) + as_i32(1)));",
        ),
        function(
            "VmValue",
            0x20,
            2,
            "return ((as_i32(load_i32(p0, 0xC)) + as_i32(2)));",
        ),
        function("VmValue", 0x30, 0, &call(0xC1)),
        // D1 holds no function in the slot: a call through it runs one a type under it holds.
        function("VmValue", 0x40, 0, &call(0xD1)),
    ];
    let mut project = parts(&functions);
    a_line_types(&mut project, 6);
    project
        .types
        .insert(invented(0xD1), class(0xD1, OBJECT_TYPE, &[]).1);
    if let Some(facts) = project.types.get_mut(&invented(0xC1)) {
        facts.base = Some(invented(0xD1));
    }
    typed_with(&mut project, true);
    let result = |at: u32| project.signatures[&key(at)].result.clone();
    assert_eq!(result(0x10), Kind::I32);
    assert_eq!(project.slot_results.get(&key(0x20)), Some(&Kind::I32));
    assert_eq!(result(0x30), Kind::I32);
    assert_eq!(result(0x40), Kind::Unknown);
}

#[test]
fn what_a_call_through_a_slot_of_a_type_holding_no_function_of_the_line_hands_on_is_of_no_plain_kind(
) {
    // The line hands back what its calls hand it, so the round types what it yields.
    let call = |ty: u64, add: u32| {
        format!(
            "Virtual.type_00000001000000{ty:02X}.Method_6({}, ((as_i32(p0) + as_i32({add}))))",
            new(0xC1)
        )
    };
    let functions = [
        function("VmValue", 0x10, 2, "return p1;"),
        function("VmValue", 0x20, 2, "return p1;"),
        takes(0x50, 1),
        takes(0x80, 1),
        function(
            "void",
            0x60,
            1,
            &format!("func_000050({}); return;", call(0xC1, 2)),
        ),
        // D1, over C1, holds no function in the slot: what the call runs is a function a type under it holds.
        function(
            "void",
            0x70,
            1,
            &format!("func_000080({}); return;", call(0xD1, 3)),
        ),
    ];
    let mut project = parts(&functions);
    a_line_types(&mut project, 6);
    project
        .types
        .insert(invented(0xD1), class(0xD1, OBJECT_TYPE, &[]).1);
    if let Some(facts) = project.types.get_mut(&invented(0xC1)) {
        facts.base = Some(invented(0xD1));
    }
    typed_with(&mut project, true);
    assert_eq!(project.slot_results.get(&key(0x10)), Some(&Kind::I32));
    assert_eq!(param(&project, 0x50, 0), Kind::I32);
    // ⚠ No function D1 holds is the line's: what the call yields is held to no function there.
    assert_eq!(param(&project, 0x80, 0), Kind::Unknown);
}

#[test]
fn a_line_of_slots_some_program_of_which_was_not_read_whole_yields_no_plain_kind() {
    let functions = |other: &str| {
        vec![
            function("VmValue", 0x10, 2, "return load_i32(p0, 0x8);"),
            function("VmValue", 0x20, 2, other),
        ]
    };
    // A type under the line's, of a program not read whole, may hold another function of it.
    let mut project = parts(&functions("return load_i32(p0, 0xC);"));
    a_line_types(&mut project, 5);
    let (ty, mut facts) = class(0xC3, invented(0xC2), &[]);
    facts.home = 2;
    project.types.insert(ty, facts);
    typed_with(&mut project, true);
    assert_eq!(project.slot_results.get(&key(0x10)), None);
    assert_eq!(project.slot_results.get(&key(0x20)), None);
    assert!(project.slots_typed.is_empty());
}

#[test]
#[ignore = "says what every call hands the cells OPENRAGE_EXPLAIN names (program:at:cell, comma-separated), over the compiled programs of OPENRAGE_GTA6_SCRIPTS; run by name"]
fn explains_what_the_calls_hand_a_parameter_cell() {
    let (Some(dir), Ok(asked)) = (
        std::env::var_os("OPENRAGE_GTA6_SCRIPTS"),
        std::env::var("OPENRAGE_EXPLAIN"),
    ) else {
        return;
    };
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .expect("the folder reads")
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    let _ = spoilers();
    let parts = crate::project::index::parts(&paths);
    let mut project =
        crate::project::index::merge(parts.into_iter().filter_map(Result::ok).collect());
    let mut spoiled: Vec<(String, usize)> = spoilers().into_iter().collect();
    spoiled.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for (what, n) in spoiled.iter().take(40) {
        eprintln!("EXPLAIN: an argument read as what may be anything: {what}: {n}");
    }
    by_calls(&mut project);
    for one in asked.split(',') {
        let mut parts = one.split(':').map(|part| u32::from_str_radix(part, 16));
        let (Some(Ok(program)), Some(Ok(at)), Some(Ok(cell))) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        for line in explain(&project, FunctionKey::new(program, at), cell) {
            eprintln!("EXPLAIN: {line}");
        }
    }
}

#[test]
fn a_constant_is_a_bound_of_its_bits_whatever_kind_its_reader_gave_it() {
    let head = Head {
        value_types: Default::default(),
        program: 1,
        at: 0x10,
        name: "func_000010".to_owned(),
        returns: Returns::Void,
        params: 0,
        locals: 0,
        vars: BTreeMap::new(),
        incomplete: None,
    };
    let constant = |bits: u64, kind: Kind| plain(&head, &Expr::Const(Const { bits, kind }));
    assert_eq!(constant(7, Kind::I32), Some(Source::Number(7, true)));
    assert_eq!(constant(7, Kind::Unknown), Some(Source::Number(7, true)));
    assert_eq!(
        constant(0x3F80_0000, Kind::Pointer),
        Some(Source::Number(0x3F80_0000, false))
    );
    assert_eq!(constant(1, Kind::Bool), Some(Source::Is(Plain::Bool)));
}

#[test]
fn a_load_or_a_cast_says_how_its_cell_is_widened_and_no_kind() {
    let caller = [
        // A float's four bytes are loaded as an `int`'s are: the callee reads them as a float.
        "func_000010(load_i32(p1, 0x10));",
        // A truth's byte is loaded as a byte's is.
        "func_000020(load_u8(p1, 0x2C));",
        "func_000030(as_i32(p1));",
        // Beside a value proved of a kind, a cell widened as that kind's is of it.
        "func_000040(load_i32(p1, 0x8)); func_000040(((as_i32(p0) + as_i32(1))));",
        "func_000050(load_u8(p1, 0x8)); func_000050(((as_i32(p0) + as_i32(1))));",
        // One widened otherwise is not.
        "func_000060(load_i32(p1, 0x8)); func_000060(((as_f32(p0) * as_f32(2.5f))));",
        "func_000070(load_u8(p1, 0x8)); func_000070(((as_i32(p0) < as_i32(3))));",
        "func_000080(as_u32(p1)); func_000080(((as_i32(p0) + as_i32(1))));",
        // A bit operation is of either sign, whichever its casts name.
        "func_000090(((as_u32(p0) | as_u32(8))));",
        "return;",
    ]
    .concat();
    let functions = [
        function(
            "void",
            0x10,
            1,
            "if ((!((as_f32(p0) <= as_f32(0xFFFFFFFFC47A0000))))) { return; } return;",
        ),
        takes(0x20, 1),
        takes(0x30, 1),
        takes(0x40, 1),
        takes(0x50, 1),
        takes(0x60, 1),
        takes(0x70, 1),
        takes(0x80, 1),
        takes(0x90, 1),
        function("void", 0x100, 2, &caller),
    ];
    let mut project = parts(&functions);
    let project = solved(&mut project);
    assert_ne!(param(project, 0x10, 0), Kind::I32);
    assert!(handed(project, 0x10).is_empty());
    // The calls' own reading takes the float for the cell's kind, which no round does.
    assert_ne!(param(project, 0x60, 0), Kind::I32);
    assert!(handed(project, 0x60).is_empty());
    for at in [0x20, 0x30, 0x70, 0x80, 0x90] {
        assert_eq!(param(project, at, 0), Kind::Unknown, "func_{at:06X}");
        assert!(handed(project, at).is_empty(), "func_{at:06X}");
    }
    assert_eq!(param(project, 0x40, 0), Kind::I32);
    assert_eq!(param(project, 0x50, 0), Kind::I32);
}

/// A call through slot 6 of C1 with an object of C1 and an `int` the caller's code makes.
fn through_six() -> String {
    format!(
        "Native.DEMO.USE(Virtual.type_00000001000000C1.Method_6({}, ((as_i32(p0) + as_i32(1))))); return;",
        new(0xC1)
    )
}

#[test]
fn a_cell_of_a_line_a_function_of_which_reads_as_a_reference_takes_no_plain_kind() {
    let typed = |other: String| {
        let functions = [
            takes(0x10, 2),
            other,
            function("void", 0x100, 1, &through_six()),
        ];
        let mut project = parts(&functions);
        a_line_types(&mut project, 6);
        typed_with(&mut project, true);
        project
    };
    let project = typed(takes(0x20, 2));
    assert_eq!(param(&project, 0x10, 1), Kind::I32);
    assert_eq!(param(&project, 0x20, 1), Kind::I32);
    // The override dereferences the cell: what every call hands it is no reference's, so no kind.
    let project = typed(function("VmValue", 0x20, 2, "return load_u64(p1, 0x8);"));
    assert_eq!(param(&project, 0x20, 1), Kind::Pointer);
    assert_ne!(param(&project, 0x10, 1), Kind::I32);
    assert!(handed(&project, 0x10).is_empty() && handed(&project, 0x20).is_empty());
}

#[test]
fn a_pass_switched_off_takes_back_the_plain_kinds_the_rounds_gave_and_what_rests_on_a_list() {
    let caller = format!(
        "local_0 = Native.DEMO.GET(1); func_000030(((as_i32(p0) + as_i32(1)))); func_000040(local_0); func_000050({}); {}",
        new(0xA1),
        through_six()
    );
    let functions = [
        function("VmValue", 0x10, 2, "return p1;"),
        function("VmValue", 0x20, 2, "return p1;"),
        takes(0x30, 1),
        takes(0x40, 1),
        takes(0x50, 1),
        function("void", 0x100, 1, &caller),
    ];
    let native = native_of(&functions);
    let typed = || {
        let mut project = parts(&functions);
        a_line_types(&mut project, 6);
        project.natives_stated.insert(native, (Kind::I32, 1));
        typed_with(&mut project, true);
        project
    };
    let all = Options::baseline()
        .with(Pass::Interproc)
        .with(Pass::CallKinds)
        .with(Pass::NativeTypes);
    let mut project = typed();
    // A line's cell and result, a cell, a result, a cell on a list's word and an object.
    assert_eq!(param(&project, 0x20, 1), Kind::I32);
    assert_eq!(project.signatures[&key(0x10)].result, Kind::I32);
    assert_eq!(project.slot_results.get(&key(0x20)), Some(&Kind::I32));
    assert_eq!(project.slots_typed, BTreeSet::from([key(0x10), key(0x20)]));
    assert_eq!(param(&project, 0x30, 0), Kind::I32);
    assert_eq!(param(&project, 0x40, 0), Kind::I32);
    assert_eq!(param(&project, 0x50, 0), object(0xA1));
    let before = project.clone();
    switched(&mut project, &all);
    assert_eq!(project, before);

    // With `native-types` off what rests on the list's word goes, and what the code proves stays.
    let mut project = typed();
    switched(
        &mut project,
        &Options::baseline()
            .with(Pass::Interproc)
            .with(Pass::CallKinds),
    );
    assert_eq!(param(&project, 0x40, 0), Kind::Unknown);
    assert!(handed(&project, 0x40).is_empty() && project.stated.is_empty());
    assert_eq!(param(&project, 0x30, 0), Kind::I32);
    assert_eq!(project.slot_results.get(&key(0x20)), Some(&Kind::I32));

    // With `interproc` off every plain kind goes, and objects stay.
    let mut project = typed();
    switched(&mut project, &Options::baseline().with(Pass::NativeTypes));
    for (at, cell) in [(0x10, 1), (0x20, 1), (0x30, 0), (0x40, 0)] {
        assert_eq!(param(&project, at, cell), Kind::Unknown, "func_{at:06X}");
        assert!(handed(&project, at).is_empty(), "func_{at:06X}");
    }
    assert_eq!(project.signatures[&key(0x10)].result, Kind::Unknown);
    assert!(project.returned.is_empty());
    assert_eq!(project.slot_results.get(&key(0x20)), None);
    assert!(project.slots_typed.is_empty() && project.stated.is_empty());
    assert_eq!(param(&project, 0x50, 0), object(0xA1));
}

#[test]
fn what_a_natives_list_states_of_a_result_is_its_word_wherever_the_value_is_handed_on() {
    let caller = "local_0 = Native.DEMO.GET(1); func_000010(local_0); return;";
    let functions = [
        function("void", 0x10, 1, "func_000020(p0); return;"),
        takes(0x20, 1),
        function("void", 0x100, 0, caller),
    ];
    let native = native_of(&functions);
    let listed = |returns: &str| NativeName {
        namespace: Some("DEMO".to_owned()),
        name: "GET".to_owned(),
        params: vec![NativeParam {
            ty: "int".to_owned(),
            name: "x".to_owned(),
        }],
        returns: Some(returns.to_owned()),
    };
    let names = Names {
        natives: Some(NativeDb::from_names("a test's", [(native, listed("int"))])),
        ..Names::default()
    };
    let mut project = parts(&functions);
    state_natives(&mut project, &names);
    assert_eq!(project.natives_stated.get(&native), Some(&(Kind::I32, 1)));
    settle(&mut project);
    by_calls(&mut project);
    assert_eq!(param(&project, 0x10, 0), Kind::I32);
    assert_eq!(param(&project, 0x20, 0), Kind::I32);
    let stated =
        |at: u32| (project.stated.cells.get(&key(at))).is_some_and(|cells| cells.contains(&0));
    assert!(stated(0x10));
    // Handed on, the list's word is still the list's word: no proof a run may hold.
    assert!(stated(0x20));
    assert!(project.widened_cells(&key(0x20)).is_empty());
    // The header names each place the list's word typed, where `native-types` is on.
    let on = Options::baseline().with(Pass::NativeTypes);
    let said = stated_places(&project, &names, &on, 1).expect("the places");
    assert_eq!(said, ["func_000010 p0", "func_000020 p0"]);
    assert_eq!(
        stated_places(&project, &names, &Options::baseline(), 1),
        None
    );
    // A result of two cells the list states is no plain kind.
    let names = Names {
        natives: Some(NativeDb::from_names(
            "a test's",
            [(native, listed("Vector3"))],
        )),
        ..Names::default()
    };
    let mut project = parts(&functions);
    state_natives(&mut project, &names);
    assert!(project.natives_stated.is_empty());
}

#[test]
fn a_cell_its_own_function_assigns_takes_no_plain_kind_from_the_calls() {
    let caller = [
        "func_000010(((as_i32(p0) + as_i32(1))), 0);",
        "func_000020(((as_i32(p0) + as_i32(1))));",
        "return;",
    ]
    .concat();
    let functions = [
        // Past its assignment the cell holds a native's result, which no call hands it.
        function(
            "void",
            0x10,
            2,
            "if (((as_i32(p1) == 0))) { p0 = Native.DEMO.GET(1); } Native.DEMO.USE(p0); return;",
        ),
        takes(0x20, 1),
        function("void", 0x100, 1, &caller),
    ];
    let mut project = parts(&functions);
    let project = solved(&mut project);
    assert_ne!(param(project, 0x10, 0), Kind::I32);
    assert!(handed(project, 0x10).is_empty());
    assert_eq!(param(project, 0x20, 0), Kind::I32);
}

#[test]
fn a_cell_every_way_into_which_is_an_int_widened_by_its_sign_is_proved_widened_through_a_line_too()
{
    let caller = format!(
        "Native.DEMO.USE(Virtual.type_00000001000000C1.Method_6({}, load_i32(p0, 0x8))); return;",
        new(0xC1)
    );
    let functions = [
        takes(0x10, 2),
        takes(0x20, 2),
        function("void", 0x100, 1, &caller),
    ];
    let mut project = parts(&functions);
    a_line_types(&mut project, 6);
    typed_with(&mut project, true);
    let widened = |project: &Project, at: u32| {
        (project.widened.get(&key(at))).is_some_and(|cells| cells.contains(&1))
    };
    // Four bytes loaded say how the cell is widened, and no kind.
    assert!(widened(&project, 0x10) && widened(&project, 0x20));
    assert_eq!(param(&project, 0x10, 1), Kind::Unknown);
    let added = BTreeMap::from([
        (key(0x10), BTreeSet::from([1])),
        (key(0x20), BTreeSet::from([1])),
    ]);
    assert_eq!(project.widened_by_calls, added);
    // A typing again takes back what the one before added, then adds it again.
    let before = project.clone();
    by_calls(&mut project);
    assert_eq!(project.widened, before.widened);
    // With `interproc` off it goes.
    switched(&mut project, &Options::baseline().with(Pass::NativeTypes));
    assert!(!widened(&project, 0x10) && !widened(&project, 0x20));
    assert!(project.widened_by_calls.is_empty());
}

#[test]
fn a_result_of_no_kind_carries_its_proved_width_into_result_and_slot_widths() {
    let caller = format!(
        "local_0 = Virtual.type_00000001000000C1.Method_6({}, 0); func_000030(local_0); func_000030(local_0); local_1 = func_000050(p0); func_000040(local_1); func_000040(local_1); func_000060(load_i32(p0, 0x8)); return;",
        new(0xC1)
    );
    let functions = [
        // A line of slots, and a function, each of whose results is four bytes loaded.
        function("VmValue", 0x10, 2, "return load_i32(p0, 0x8);"),
        function("VmValue", 0x20, 2, "return load_i32(p0, 0xC);"),
        takes(0x30, 1),
        takes(0x40, 1),
        function("VmValue", 0x50, 1, "return load_i32(p0, 0x10);"),
        takes(0x60, 1),
        function("void", 0x100, 1, &caller),
    ];
    let mut project = parts(&functions);
    a_line_types(&mut project, 6);
    typed_with(&mut project, true);
    let widened =
        |p: &Project, at: u32| (p.widened_by_calls.get(&key(at))).is_some_and(|c| c.contains(&0));
    // Result and slot widths carry proved 32-bit widening without giving the head a false return type.
    assert_eq!(project.slot_widths.get(&key(0x10)), Some(&Kind::I32));
    assert_eq!(project.slot_widths.get(&key(0x20)), Some(&Kind::I32));
    assert_eq!(project.result_widths.get(&key(0x50)), Some(&Kind::I32));
    assert!(widened(&project, 0x30) && widened(&project, 0x40));
    // Four bytes the caller loads itself are widened as an `int`'s.
    assert!(
        widened(&project, 0x60)
            || (project.widened.get(&key(0x60))).is_some_and(|c| c.contains(&0))
    );
    // With `interproc` off, proved widths clear cleanly.
    switched(&mut project, &Options::default().without(Pass::Interproc));
    assert!(project.slot_widths.is_empty());
    assert!(project.result_widths.is_empty());
}

#[test]
fn a_closed_interface_slot_or_low_slot_line_carries_its_proved_width() {
    let functions = [
        function("VmValue", 0x10, 2, "return load_i32(p0, 0x8);"),
        function("VmValue", 0x20, 2, "return load_i32(p0, 0xC);"),
    ];
    let mut project = parts(&functions);
    let iface = TypeKey(0x0000_0001_0000_00D0);
    project.types.insert(
        iface,
        TypeFacts {
            home: 1,
            flags: 0x2_0000,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        TypeKey(0x0000_0001_0000_00D1),
        TypeFacts {
            home: 1,
            slots: BTreeMap::from([(0, key(0x10))]),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        TypeKey(0x0000_0001_0000_00D2),
        TypeFacts {
            home: 1,
            slots: BTreeMap::from([(0, key(0x20))]),
            ..TypeFacts::default()
        },
    );
    project
        .implemented
        .entry(iface)
        .or_default()
        .insert(0, BTreeSet::from([key(0x10), key(0x20)]));
    project.outside.closed = vec![1];
    typed_with(&mut project, true);
    assert_eq!(project.slot_width(iface, 0), Some(&Kind::I32));
    assert_eq!(
        project.slot_width(TypeKey(0x0000_0001_0000_00D1), 0),
        Some(&Kind::I32)
    );
}

/// What `functions` of program 1 show the layouts and the rounds, settled, then read again with the project as an export reads every program, `READINGS` times.
fn read_jointly(functions: &[String], types: &[(u64, u32)]) -> (Project, Vec<cfg::Function>) {
    read_built(functions, types, None, false)
}

/// [`read_jointly`], with what a natives list states of a native's result, and where `unread` an entry of the install that did not read, as an export builds a project.
fn read_built(
    functions: &[String],
    types: &[(u64, u32)],
    stated: Option<(u64, Kind)>,
    unread: bool,
) -> (Project, Vec<cfg::Function>) {
    use crate::project::{index, layouts};
    let names = Names::default();
    let mut stats = Stats::default();
    let mut project = Project::default();
    let text = listing(1, functions);
    let listing = Listing::open(&text).expect("the listing opens");
    let mut lowered = Vec::new();
    for read in listing.functions() {
        let mut f = cfg::lower(read.expect("the function reads")).expect("the function lowers");
        lowered.push(f.clone());
        let first = first_read(&f);
        values::run(&mut f, &names, &mut stats);
        types::run(&mut f, &names, &mut stats);
        of_function_read(&mut project, &f, first);
        layouts::of_function(&mut project, &f);
    }
    project.arguments.compiled.insert(1);
    for (n, byte_size) in types {
        let facts = TypeFacts {
            byte_size: *byte_size,
            ..TypeFacts::default()
        };
        project.types.insert(invented(*n), facts);
    }
    if unread {
        let mut entry = index::unread_entry(&[1]);
        super::super::absorb(&mut project, &mut entry);
        layouts::absorb(&mut project, &mut entry);
        crate::project::outside::absorb(&mut project, &mut entry);
    }
    layouts::settle(&mut project);
    settle(&mut project);
    project
        .natives_stated
        .extend(stated.map(|(native, kind)| (native, (kind, 1))));
    by_calls(&mut project);
    for _ in 0..index::READINGS {
        project = read_again(project, &lowered);
    }
    (project, lowered)
}

/// `project` refined by one more reading of the lowered `functions` with it, each run through the passes with the project as an export's reading runs it.
fn read_again(mut project: Project, functions: &[cfg::Function]) -> Project {
    use crate::passes::interproc;
    use crate::project::{index, layouts};
    use crate::Context;
    let names = Names::default();
    let mut stats = Stats::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Interproc)
        .with(Pass::CallKinds);
    let mut part = Project::default();
    {
        let reading = index::for_reading(&project);
        let cx = Context::new(&names, &reading, options);
        for f in functions {
            let mut f = f.clone();
            values::run_in(&mut f, &cx, &mut stats);
            interproc::run(&mut f, &cx, &mut stats);
            types::run_in(&mut f, &cx, &mut stats);
            layouts::of_typed_function(&mut part, &f, &reading);
        }
    }
    index::refine(&mut project, vec![part]);
    project
}

#[test]
fn the_fields_and_the_rounds_read_together_reach_a_fixpoint_and_neither_takes_back_what_the_other_gave(
) {
    // `0xC1`'s field at 0x10 is stored only a new `0xA2`, through a parameter only the calls type, and
    // that field types what `func_000020` is handed through it; `func_000010` is handed an `int` the
    // code proves, `func_000030` four bytes loaded.
    let maker = format!(
        "local_0 = {}; func_000050(local_0); func_000040(local_0); return;",
        new(0xC1)
    );
    let store = format!("store_ref(p0, 0x10, {}); return;", new(0xA2));
    let reader = "func_000020(load_u64(p0, 0x10)); Native.DEMO.USE(load_i32(load_u64(p0, 0x10), 0x8)); return;";
    let caller =
        "func_000010(((as_i32(p0) + as_i32(1)))); func_000030(p0, load_i32(p1, 0x8)); return;";
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        takes(0x30, 2),
        function("void", 0x40, 1, reader),
        function("void", 0x50, 1, &store),
        function("void", 0x90, 0, &maker),
        function("void", 0x100, 2, caller),
    ];
    let (project, lowered) = read_jointly(&functions, &[(0xC1, 0x20), (0xA2, 0x18)]);
    let field = project.field(invented(0xC1), 0x10).map(|f| f.kind.clone());
    assert_eq!(field, Some(object(0xA2)));
    // The field the layouts typed types the parameter, and the parameter the field's reads.
    assert_eq!(param(&project, 0x20, 0), object(0xA2));
    assert_eq!(param(&project, 0x40, 0), object(0xC1));
    assert_eq!(param(&project, 0x50, 0), object(0xC1));
    assert_eq!(param(&project, 0x10, 0), Kind::I32);
    let widened = project.widened.get(&key(0x30));
    assert!(widened.is_some_and(|cells| cells.contains(&1)));
    // A refining with no reading, and a further reading, change nothing either gave.
    let mut again = project.clone();
    crate::project::index::refine(&mut again, Vec::new());
    let again = read_again(again, &lowered);
    assert_eq!(again.fields, project.fields);
    assert_eq!(again.signatures, project.signatures);
    assert_eq!(again.handed, project.handed);
    assert_eq!(again.returned, project.returned);
    assert_eq!(again.widened, project.widened);
    assert_eq!(again.widened_by_calls, project.widened_by_calls);
}

#[test]
fn a_field_stored_only_what_a_natives_list_states_is_of_no_kind_and_a_project_is_typed_as_though_none_was(
) {
    use crate::project::index;
    let caller = format!(
        "local_0 = {}; local_1 = Native.DEMO.GET(1); func_000040(local_0, local_1); return;",
        new(0xC1)
    );
    let functions = [
        function("void", 0x40, 2, "store_i32(p0, 0x8, p1); return;"),
        function("void", 0x200, 0, &caller),
    ];
    let native = native_of(&functions);
    let field = |p: &Project| p.field(invented(0xC1), 0x8).map(|f| f.kind.clone());
    let (none, _) = read_built(&functions, &[(0xC1, 0x20)], None, false);
    let (listed, _) = read_built(
        &functions,
        &[(0xC1, 0x20)],
        Some((native, Kind::I32)),
        false,
    );
    // The parameter is the list's word, graded so; the field it is stored in is no word of it.
    assert_eq!(param(&listed, 0x40, 1), Kind::I32);
    assert!(listed.stated.cells.contains_key(&key(0x40)));
    assert_eq!(field(&listed), field(&none));
    let mut off = listed.clone();
    switched(&mut off, &Options::default().without(Pass::NativeTypes));
    let back = index::load(&index::save(&off).expect("it saves")).expect("it loads");
    assert_eq!(field(&back), field(&none));
}

#[test]
fn an_entry_that_did_not_read_leaves_typed_nothing_every_call_typed_and_no_pass_off_types_it_again()
{
    use crate::project::index;
    let maker = format!(
        "local_0 = {}; store_ref(local_0, 0x10, {}); func_000040(((as_i32(p0) + as_i32(3)))); return;",
        new(0xC1),
        new(0xC2)
    );
    let functions = [
        function("void", 0x40, 1, "Native.DEMO.USE(p0); return;"),
        function("void", 0x200, 1, &maker),
    ];
    let types = [(0xC1, 0x20), (0xC2, 0x20)];
    let (read, _) = read_built(&functions, &types, None, false);
    assert_eq!(param(&read, 0x40, 0), Kind::I32, "typed by its one call");
    // Code no part read may call it with anything.
    let (mut unread, _) = read_built(&functions, &types, None, true);
    assert_eq!(param(&unread, 0x40, 0), Kind::Unknown);
    assert!(handed(&unread, 0x40).is_empty());
    index::left_unread(&mut unread);
    assert_eq!(param(&unread, 0x40, 0), Kind::Unknown);
    // ⚠ What a pass switched off took back stays taken back once the project is told of the entry.
    let mut off = read.clone();
    assert!(!off.rows.flows.is_empty());
    switched(&mut off, &Options::default().without(Pass::Interproc));
    assert_eq!(param(&off, 0x40, 0), Kind::Unknown);
    index::left_unread(&mut off);
    assert_eq!(param(&off, 0x40, 0), Kind::Unknown);
}

#[test]
fn a_stated_field_from_natives_is_graded_in_stated_fields_and_reverts_with_native_types_off() {
    use crate::project::{index, layouts};
    let caller = format!(
        "local_0 = {}; local_1 = Native.DEMO.GET(1); func_000040(local_0, local_1); return;",
        new(0xC1)
    );
    let functions = [
        function("void", 0x40, 2, "store_i32(p0, 0x8, p1); return;"),
        function("void", 0x200, 0, &caller),
    ];
    let native = native_of(&functions);
    let field = |p: &Project| p.field(invented(0xC1), 0x8).map(|f| f.kind.clone());
    let (mut listed, lowered) = read_built(
        &functions,
        &[(0xC1, 0x20)],
        Some((native, Kind::U32)),
        false,
    );
    let reading = index::for_reading(&listed);
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Kinds)
        .with(Pass::Interproc)
        .with(Pass::CallKinds);
    let cx = crate::Context::new(&names, &reading, options);
    let mut part = Project::default();
    for f in &lowered {
        let mut f = f.clone();
        let mut stats = Stats::default();
        values::run_in(&mut f, &cx, &mut stats);
        crate::passes::interproc::run(&mut f, &cx, &mut stats);
        types::run_in(&mut f, &cx, &mut stats);
        layouts::of_typed_function_stated(&mut part, &f, &reading, &listed, &names);
    }
    drop(reading);
    index::refine(&mut listed, vec![part]);
    assert_eq!(field(&listed), Some(Kind::U32));
    assert!(listed
        .stated
        .fields
        .get(&invented(0xC1))
        .is_some_and(|offs| offs.contains(&8)));
    let mut off = listed.clone();
    switched(&mut off, &Options::default().without(Pass::NativeTypes));
    assert_eq!(field(&off), Some(Kind::Unknown));
    assert!(off.stated.fields.is_empty());
}

#[test]
fn a_function_only_bound_as_an_instance_delegate_closes_cell_0_and_keeps_cell_1_blind() {
    use crate::cfg::{Block, Cfg, Function, Terminator};
    use crate::ir::{Callee, Expr, Head, Returns, Stmt, Var, VmType};

    const BUILTIN: u32 = 0x8000_0000;
    const DELEGATE: u32 = 2;
    let del_ty = VmType {
        name: TypeKey(u64::from(BUILTIN | DELEGATE)).to_string(),
        byte_size: 48,
        id: BUILTIN | DELEGATE,
        flags: 0,
    };
    let cls_ty = VmType {
        name: invented(1).to_string(),
        byte_size: 24,
        id: 1,
        flags: 0,
    };
    let ctor = Callee::Builtin {
        path: format!("type_{:08X}.Method_0", BUILTIN | DELEGATE),
        ty: DELEGATE,
        method: 0,
    };
    let mk_fn = |at: u32, params: u32, stmts: Vec<Stmt>| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Void,
            params,
            locals: 2,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts,
                term: Terminator::Return(None),
            }],
        },
    };
    let bind_fn = |at: u32, target_stmts: Vec<Stmt>, target: Expr, bound_at: u32| {
        let mut stmts = target_stmts;
        stmts.push(Stmt::Assign {
            target: Var::Local(0),
            value: Expr::NewObject(del_ty.clone()),
        });
        stmts.push(Stmt::Eval(Expr::Call {
            callee: ctor.clone(),
            args: vec![
                Expr::Var(Var::Local(0)),
                target,
                Expr::FunctionRef {
                    program: 1,
                    at: bound_at,
                },
            ],
            returns: None,
        }));
        mk_fn(at, 0, stmts)
    };
    let run = |fns: &[Function]| -> Project {
        let mut project = Project::default();
        classes(&mut project, &[(1, None)]);
        project.arguments.compiled.insert(1);
        for f in fns {
            let first = first_read(f);
            of_function_read(&mut project, f, first);
        }
        solved(&mut project);
        project
    };

    // Instance delegate: target is `new invented(1)`, bound function takes `(p0, p1)`.
    // Also has a direct call passing `new invented(1)` and `42`: cell 0 is proved `invented(1)`,
    // while cell 1 stays blind (`Unknown`) because delegate invocations supply p1 externally.
    let target = mk_fn(0x100, 2, vec![]);
    let binder = bind_fn(
        0x200,
        vec![Stmt::Assign {
            target: Var::Local(1),
            value: Expr::NewObject(cls_ty.clone()),
        }],
        Expr::Var(Var::Local(1)),
        0x100,
    );
    let direct = mk_fn(
        0x300,
        0,
        vec![Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                at: 0x100,
                name: "func_000100".to_owned(),
            },
            args: vec![Expr::NewObject(cls_ty.clone()), Expr::Const(Const::i32(42))],
            returns: None,
        })],
    );
    let ok = run(&[target.clone(), binder.clone(), direct.clone()]);
    assert_eq!(param(&ok, 0x100, 0), object(1));
    assert_eq!(param(&ok, 0x100, 1), Kind::Unknown);

    // Static delegate (`target = null`): must NOT close cell 0!
    let static_binder = bind_fn(0x210, vec![], Expr::Const(Const::i32(0)), 0x100);
    let static_case = run(&[target.clone(), static_binder, direct.clone()]);
    assert_eq!(param(&static_case, 0x100, 0), Kind::Unknown);

    // Raw FunctionRef outside a delegate bind: must NOT close cell 0!
    let raw_ref = mk_fn(
        0x220,
        0,
        vec![Stmt::Assign {
            target: Var::Local(0),
            value: Expr::FunctionRef {
                program: 1,
                at: 0x100,
            },
        }],
    );
    let raw_case = run(&[target, binder, raw_ref, direct]);
    assert_eq!(param(&raw_case, 0x100, 0), Kind::Unknown);
}

#[test]
fn a_flagged_function_ref_is_masked_to_its_24_bit_offset() {
    use crate::cfg::{Block, Cfg, Function};
    use crate::ir::VmType;

    const BUILTIN: u32 = 0x8000_0000;
    const DELEGATE: u32 = 2;
    const FLAGGED: u32 = 0x100 | 0x0100_0000;
    let del_ty = VmType {
        name: TypeKey(u64::from(BUILTIN | DELEGATE)).to_string(),
        byte_size: 48,
        id: BUILTIN | DELEGATE,
        flags: 0,
    };
    let cls_ty = VmType {
        name: invented(1).to_string(),
        byte_size: 24,
        id: 1,
        flags: 0,
    };
    let ctor = Callee::Builtin {
        path: format!("type_{:08X}.Method_0", BUILTIN | DELEGATE),
        ty: DELEGATE,
        method: 0,
    };
    let mk_fn = |at: u32, params: u32, stmts: Vec<Stmt>| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Void,
            params,
            locals: 2,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts,
                term: Terminator::Return(None),
            }],
        },
    };
    let run = |fns: &[Function]| -> Project {
        let mut project = Project::default();
        classes(&mut project, &[(1, None)]);
        project.arguments.compiled.insert(1);
        for f in fns {
            let first = first_read(f);
            of_function_read(&mut project, f, first);
        }
        solved(&mut project);
        project
    };

    let target = mk_fn(0x100, 2, vec![]);
    let binder = mk_fn(
        0x200,
        0,
        vec![
            Stmt::Assign {
                target: Var::Local(1),
                value: Expr::NewObject(cls_ty.clone()),
            },
            Stmt::Assign {
                target: Var::Local(0),
                value: Expr::NewObject(del_ty),
            },
            Stmt::Eval(Expr::Call {
                callee: ctor,
                args: vec![
                    Expr::Var(Var::Local(0)),
                    Expr::Var(Var::Local(1)),
                    Expr::FunctionRef {
                        program: 1,
                        at: FLAGGED,
                    },
                ],
                returns: None,
            }),
        ],
    );
    let direct = mk_fn(
        0x300,
        0,
        vec![Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                at: 0x100,
                name: "func_000100".to_owned(),
            },
            args: vec![Expr::NewObject(cls_ty), Expr::Const(Const::i32(42))],
            returns: None,
        })],
    );
    let ok = run(&[target.clone(), binder.clone(), direct.clone()]);
    assert_eq!(param(&ok, 0x100, 0), object(1));
    assert_eq!(param(&ok, 0x100, 1), Kind::Unknown);

    // Raw flagged FunctionRef outside a delegate bind marks 0x100 raw-taken and leaves cell 0 open.
    let raw_ref = mk_fn(
        0x220,
        0,
        vec![Stmt::Assign {
            target: Var::Local(0),
            value: Expr::FunctionRef {
                program: 1,
                at: FLAGGED,
            },
        }],
    );
    let raw_case = run(&[target, binder, raw_ref, direct]);
    assert_eq!(param(&raw_case, 0x100, 0), Kind::Unknown);
}

#[test]
fn a_proved_script_object_global_or_static_propagates_to_callees_while_untyped_globals_do_not() {
    use crate::cfg::{Block, Cfg, Function};

    let mk_fn = |at: u32, params: u32, stmts: Vec<Stmt>| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Void,
            params,
            locals: 1,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts,
                term: Terminator::Return(None),
            }],
        },
    };
    let call_with = |at: u32, arg: Expr| {
        Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                at,
                name: format!("func_{at:06X}"),
            },
            args: vec![arg],
            returns: None,
        })
    };
    let global_var = |offset: u32, statics: bool| {
        Expr::Var(Var::Global {
            program: 1,
            offset,
            statics,
        })
    };

    let caller = mk_fn(
        0x100,
        0,
        vec![
            call_with(0x10, global_var(0x10, false)),
            call_with(0x20, global_var(0x20, true)),
            call_with(
                0x30,
                Expr::Load {
                    ty: Scalar::U64,
                    addr: Box::new(global_var(0x10, false)),
                    offset: 0x18,
                },
            ),
            call_with(0x40, global_var(0x40, false)),
            call_with(0x50, global_var(0x50, false)),
        ],
    );
    let fns = [
        mk_fn(0x10, 1, vec![]),
        mk_fn(0x20, 1, vec![]),
        mk_fn(0x30, 1, vec![]),
        mk_fn(0x40, 1, vec![]),
        mk_fn(0x50, 1, vec![]),
        caller,
    ];
    let mut project = Project::default();
    classes(&mut project, &[(1, None), (2, None)]);
    field(&mut project, 1, 0x18, 2);
    let info = project.programs.entry(1).or_default();
    info.program = 1;
    info.globals.insert(0x10, object(1));
    info.globals.insert(0x50, Kind::Pointer);
    info.statics.insert(0x20, object(2));
    project.arguments.compiled.insert(1);
    for f in &fns {
        let first = first_read(f);
        of_function_read(&mut project, f, first);
    }
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(1));
    assert_eq!(param(project, 0x20, 0), object(2));
    assert_eq!(param(project, 0x30, 0), object(2));
    assert_eq!(param(project, 0x40, 0), Kind::Unknown);
    assert_eq!(param(project, 0x50, 0), Kind::Unknown);
}

#[test]
fn builtin_virtual_call_does_not_poison_unrelated_object_rooted_slot_and_taints_derived() {
    use crate::cfg::{Block, Cfg, Function};

    const BUILTIN_BASE: TypeKey = TypeKey(0x8000_0005);
    let vcall = |ty: TypeKey, slot: u32, recv: Expr| Expr::Call {
        callee: Callee::Virtual {
            class: ty.to_string(),
            method: format!("Method_{slot}"),
            ty: ty.to_string(),
            slot,
        },
        args: vec![recv],
        returns: Some(1),
    };
    let ret_one = |at: u32| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Cell,
            params: 1,
            locals: 0,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts: vec![],
                term: Terminator::Return(Some(Expr::Const(Const::i32(1)))),
            }],
        },
    };
    let caller = Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at: 0x100,
            name: "func_000100".to_owned(),
            returns: Returns::Void,
            params: 3,
            locals: 0,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts: vec![
                    Stmt::Eval(Expr::Truth(Box::new(vcall(
                        invented(1),
                        5,
                        Expr::Var(Var::Param(0)),
                    )))),
                    Stmt::Eval(Expr::Truth(Box::new(vcall(
                        invented(2),
                        5,
                        Expr::Var(Var::Param(1)),
                    )))),
                    Stmt::Eval(Expr::Call {
                        callee: Callee::Native {
                            namespace: None,
                            name: "USE".to_owned(),
                            hash: 1,
                            rva: 0,
                        },
                        args: vec![vcall(BUILTIN_BASE, 5, Expr::Var(Var::Param(2)))],
                        returns: None,
                    }),
                ],
                term: Terminator::Return(None),
            }],
        },
    };
    let mut project = Project::default();
    project.types.insert(
        invented(1),
        TypeFacts {
            base: Some(OBJECT),
            slots: BTreeMap::from([(5, key(0x10))]),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        invented(2),
        TypeFacts {
            base: Some(BUILTIN_BASE),
            slots: BTreeMap::from([(5, key(0x20))]),
            ..TypeFacts::default()
        },
    );
    for f in [ret_one(0x10), ret_one(0x20), caller] {
        let first = first_read(&f);
        of_function_read(&mut project, &f, first);
    }
    settle(&mut project);
    assert_eq!(project.signatures[&key(0x10)].result, Kind::Bool);
    assert_eq!(project.signatures[&key(0x20)].result, Kind::Unknown);
}

#[test]
fn truths_resolves_script_interface_slot_and_reruns_agreed_for_constant_overrides() {
    use crate::cfg::{Block, Cfg, Function};

    let ret_expr = |at: u32, params: u32, expr: Expr| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Cell,
            params,
            locals: 0,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts: vec![],
                term: Terminator::Return(Some(expr)),
            }],
        },
    };
    let iface_call = Expr::Call {
        callee: Callee::Virtual {
            class: invented(10).to_string(),
            method: "Method_0".to_owned(),
            ty: invented(10).to_string(),
            slot: 0,
        },
        args: vec![Expr::Var(Var::Param(0))],
        returns: Some(1),
    };
    let fns = [
        ret_expr(0x10, 2, Expr::Truth(Box::new(Expr::Var(Var::Param(1))))),
        ret_expr(0x20, 2, Expr::Const(Const::i32(0))),
        ret_expr(0x30, 1, iface_call),
        ret_expr(0x40, 1, Expr::Const(Const::i32(1))),
    ];
    let mut project = Project::default();
    project.types.insert(invented(10), TypeFacts::default());
    project.implemented.insert(
        invented(10),
        BTreeMap::from([(0, BTreeSet::from([key(0x10), key(0x20)]))]),
    );
    project.types.insert(
        invented(20),
        TypeFacts {
            base: Some(OBJECT),
            slots: BTreeMap::from([(4, key(0x30))]),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        invented(21),
        TypeFacts {
            base: Some(invented(20)),
            slots: BTreeMap::from([(4, key(0x40))]),
            ..TypeFacts::default()
        },
    );
    for f in &fns {
        let first = first_read(f);
        of_function_read(&mut project, f, first);
    }
    settle(&mut project);
    for at in [0x10, 0x20, 0x30, 0x40] {
        assert_eq!(
            project.signatures[&key(at)].result,
            Kind::Bool,
            "func_{at:06X}"
        );
    }
    assert_eq!(project.slot_result(invented(20), 4), Some(&Kind::Bool));
}

#[test]
fn switched_reverts_one_byte_stated_bool_field_to_u8() {
    let mut project = Project::default();
    project.fields.insert(
        invented(1),
        vec![
            FieldFacts {
                offset: 8,
                bytes: 1,
                kind: Kind::Bool,
            },
            FieldFacts {
                offset: 12,
                bytes: 4,
                kind: Kind::U32,
            },
        ],
    );
    project
        .stated
        .fields
        .insert(invented(1), BTreeSet::from([8, 12]));
    switched(&mut project, &Options::default().without(Pass::NativeTypes));
    let fields = &project.fields[&invented(1)];
    assert_eq!(fields[0].kind, Kind::U8);
    assert_eq!(fields[1].kind, Kind::Unknown);
    assert!(project.stated.fields.is_empty());
}

#[test]
fn intra_block_reaching_values_type_multi_assigned_locals_without_leaking_across_blocks_or_escapes()
{
    let caller = format!(
        "local_0 = {}; func_000010(local_0); \
         local_0 = {}; func_000020(local_0); \
         local_0 = Native.DEMO.GET(1); func_000030(local_0); \
         if (((as_i32(p0) == 0))) {{ local_1 = {}; }} else {{ local_1 = Native.DEMO.GET(1); }} \
         func_000040(local_1); \
         local_2 = {}; Native.DEMO.USE(Vm.Address(locals, 2)); func_000050(local_2); \
         return;",
        new(0xA1),
        new(0xA2),
        new(0xA1),
        new(0xA1),
    );
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        takes(0x30, 1),
        takes(0x40, 1),
        takes(0x50, 1),
        function("void", 0x100, 1, &caller),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xA1, None), (0xA2, None)]);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    assert_eq!(param(project, 0x20, 0), object(0xA2));
    assert_eq!(param(project, 0x30, 0), Kind::Unknown);
    assert_eq!(param(project, 0x40, 0), Kind::Unknown);
    assert_eq!(param(project, 0x50, 0), Kind::Unknown);
}

#[test]
fn box_at_and_zero_bytes_do_not_lower_lowest_local_while_zero_bytes_clears_its_target_cell() {
    use crate::cfg::{Block, Cfg, Function};
    use crate::ir::VmType;

    let make = |n: u64| {
        Expr::NewObject(VmType {
            name: invented(n).to_string(),
            byte_size: 24,
            id: 7,
            flags: 0x22,
        })
    };
    let call_local = |at: u32, arg: Expr| {
        Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                at,
                name: format!("func_{at:06X}"),
            },
            args: vec![arg],
            returns: Some(0),
        })
    };
    let callee_fn = |at: u32| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Void,
            params: 1,
            locals: 0,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts: vec![Stmt::Eval(Expr::Call {
                    callee: Callee::Native {
                        namespace: Some("DEMO".to_owned()),
                        name: "USE".to_owned(),
                        hash: 1,
                        rva: 0,
                    },
                    args: vec![Expr::Var(Var::Param(0))],
                    returns: Some(0),
                })],
                term: Terminator::Return(None),
            }],
        },
    };
    let box_call = Expr::Call {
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
    };
    let caller = Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at: 0x100,
            name: "func_000100".to_owned(),
            returns: Returns::Void,
            params: 0,
            locals: 4,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![
                Block {
                    at: None,
                    stmts: vec![
                        // `box_at(&local_0)` is read-only: neither `local_0` nor higher `local_1` is poisoned.
                        Stmt::Assign {
                            target: Var::Local(0),
                            value: make(0xA1),
                        },
                        Stmt::Assign {
                            target: Var::Local(1),
                            value: make(0xA2),
                        },
                        Stmt::Eval(box_call),
                        call_local(0x10, Expr::Var(Var::Local(0))),
                        // `ZeroBytes(&local_0, 8)` clears `local_0` itself, but does NOT poison `local_1`.
                        Stmt::ZeroBytes {
                            addr: Expr::AddrOf {
                                var: Var::Local(0),
                                cell: 0,
                            },
                            bytes: 8,
                        },
                        call_local(0x20, Expr::Var(Var::Local(1))),
                        call_local(0x30, Expr::Var(Var::Local(0))),
                        // Re-assigning `local_0` after `ZeroBytes` propagates cleanly in the same block.
                        Stmt::Assign {
                            target: Var::Local(0),
                            value: make(0xA1),
                        },
                        call_local(0x40, Expr::Var(Var::Local(0))),
                    ],
                    term: Terminator::Jump(1),
                },
                Block {
                    at: None,
                    stmts: vec![
                        // Cross-block read of `local_1`: proves `local_1` remained sealed function-wide.
                        call_local(0x50, Expr::Var(Var::Local(1))),
                    ],
                    term: Terminator::Return(None),
                },
            ],
        },
    };
    let mut project = Project::default();
    let fns = [
        callee_fn(0x10),
        callee_fn(0x20),
        callee_fn(0x30),
        callee_fn(0x40),
        callee_fn(0x50),
        caller,
    ];
    for f in &fns {
        let first = first_read(f);
        of_function_read(&mut project, f, first);
    }
    project.arguments.compiled.insert(1);
    classes(&mut project, &[(0xA1, None), (0xA2, None)]);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), object(0xA1));
    assert_eq!(param(project, 0x20, 0), object(0xA2));
    assert_eq!(param(project, 0x30, 0), Kind::Unknown);
    assert_eq!(param(project, 0x40, 0), object(0xA1));
    assert_eq!(param(project, 0x50, 0), object(0xA2));
}

#[test]
fn multi_cell_caller_args_merge_empty_stubs_and_virtual_slot_families() {
    use crate::cfg::{Block, Cfg, Function, Terminator};
    use crate::ir::{BinOp, Callee, Expr, Head, Returns, Scalar, Stmt, Var, VmType};

    let make_fn = |at: u32, params: u32, stmts: Vec<Stmt>| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Void,
            params,
            locals: 4,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg {
            blocks: vec![Block {
                at: None,
                stmts,
                term: Terminator::Return(None),
            }],
        },
    };
    let new_obj = |n: u64| {
        let ty = invented(n);
        Expr::NewObject(VmType {
            name: ty.to_string(),
            byte_size: 16,
            flags: 0,
            id: 0,
        })
    };
    let call_local = |at: u32, args: Vec<Expr>| {
        Stmt::Eval(Expr::Call {
            callee: Callee::Local {
                name: format!("func_{at:06X}"),
                at,
            },
            returns: Some(0),
            args,
        })
    };
    let call_virtual = |ty_n: u64, slot: u32, args: Vec<Expr>| {
        let ty_name = invented(ty_n).to_string();
        Stmt::Eval(Expr::Call {
            callee: Callee::Virtual {
                class: ty_name.clone(),
                method: format!("Method_{slot}"),
                ty: ty_name,
                slot,
            },
            returns: Some(0),
            args,
        })
    };

    // 0x10 (base stub) & 0x18 (derived stub) fill slot 5: take 3 cells (receiver + 2-cell Handle).
    let vbase = make_fn(0x10, 3, vec![]);
    let vderived = make_fn(0x18, 3, vec![]);

    // 0x20: standalone empty helper taking 2 cells, called exclusively with a 2-cell Vector3.
    let helper_vec = make_fn(0x20, 2, vec![]);

    // 0x30: standalone helper called with BOTH a 2-cell GuidEmpty AND two separate 1-cell ints -> must NOT merge!
    let mixed_callers = make_fn(0x30, 2, vec![]);

    // 0x40: standalone helper called with 2-cell GuidEmpty, but body reads p0 as i32 -> must NOT merge!
    let scalar_body = make_fn(
        0x40,
        2,
        vec![Stmt::Assign {
            target: Var::Local(0),
            value: Expr::Binary {
                op: BinOp::Add,
                at: Kind::I32,
                l: Box::new(Expr::cast(Scalar::I32, Expr::Var(Var::Param(0)))),
                r: Box::new(Expr::Const(Const::i32(1))),
            },
        }],
    );

    // 0x50 (base stub) & 0x58 (derived comparing p1..p3 as Guid handle in body) fill slot 6:
    // even with zero callers, base stub unifies with derived's body-grouped 2-cell Handle!
    let vbase_unify = make_fn(0x50, 3, vec![]);
    let vderived_unify = make_fn(
        0x58,
        3,
        vec![Stmt::Eval(Expr::Call {
            callee: Callee::Builtin {
                ty: 3,
                method: 1,
                path: "System.Guid.op_Equality".to_owned(),
            },
            returns: Some(1),
            args: vec![
                Expr::Var(Var::Param(1)),
                Expr::Var(Var::Param(2)),
                Expr::Var(Var::Param(1)),
                Expr::Var(Var::Param(2)),
            ],
        })],
    );

    let caller = make_fn(
        0x100,
        0,
        vec![
            call_virtual(0xC1, 5, vec![new_obj(0xC1), Expr::GuidEmpty]),
            call_local(
                0x20,
                vec![Expr::Vector3(Box::new([
                    Expr::Const(Const::i32(0)),
                    Expr::Const(Const::i32(0)),
                    Expr::Const(Const::i32(0)),
                ]))],
            ),
            call_local(0x30, vec![Expr::GuidEmpty]),
            call_local(
                0x30,
                vec![Expr::Const(Const::i32(1)), Expr::Const(Const::i32(2))],
            ),
            call_local(0x40, vec![Expr::GuidEmpty]),
        ],
    );

    let mut project = Project::default();
    let fns = [
        vbase,
        vderived,
        helper_vec,
        mixed_callers,
        scalar_body,
        vbase_unify,
        vderived_unify,
        caller,
    ];
    for f in &fns {
        let first = first_read(f);
        of_function_read(&mut project, f, first);
    }
    project.arguments.compiled.insert(1);
    project.types.insert(
        invented(0xC1),
        TypeFacts {
            base: Some(OBJECT),
            slots: BTreeMap::from([(5, key(0x10)), (6, key(0x50))]),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        invented(0xC2),
        TypeFacts {
            base: Some(invented(0xC1)),
            slots: BTreeMap::from([(5, key(0x18)), (6, key(0x58))]),
            ..TypeFacts::default()
        },
    );
    let project = solved(&mut project);

    // Virtual slot 5: both base stub (0x10) and derived stub (0x18) merged cells [1..3] -> Handle, and slot_params agrees.
    for at in [0x10, 0x18] {
        let sig = &project.signatures[&key(at)];
        assert_eq!(sig.params.len(), 2, "func_{at:06X}: {:?}", sig.params);
        assert_eq!(sig.params[0].cells, 1);
        assert_eq!(
            sig.params[1],
            Param {
                kind: Kind::Handle,
                cells: 2,
            }
        );
    }
    assert_eq!(
        project.slot_parameters(invented(0xC1), 5).map(|p| &p[1]),
        Some(&Param {
            kind: Kind::Handle,
            cells: 2,
        })
    );

    // Standalone helper 0x20 merged cells [0..2] -> Vector.
    assert_eq!(
        project.signatures[&key(0x20)].params,
        vec![Param {
            kind: Kind::Vector,
            cells: 2,
        }]
    );

    // Mixed 2-cell + 1-cell callers (0x30) must NOT merge.
    assert_eq!(project.signatures[&key(0x30)].params.len(), 2);
    assert!(project.signatures[&key(0x30)]
        .params
        .iter()
        .all(|p| p.cells == 1));

    // Callee accessing sub-cell as scalar (0x40) must NOT merge.
    assert_eq!(project.signatures[&key(0x40)].params.len(), 2);
    assert!(project.signatures[&key(0x40)]
        .params
        .iter()
        .all(|p| p.cells == 1));

    // Virtual slot 6: empty base stub (0x50) unified with derived's body-grouped Handle (0x58).
    for at in [0x50, 0x58] {
        let sig = &project.signatures[&key(at)];
        assert_eq!(sig.params.len(), 2, "func_{at:06X}: {:?}", sig.params);
        assert_eq!(
            sig.params[1],
            Param {
                kind: Kind::Handle,
                cells: 2,
            }
        );
    }
    assert_eq!(
        project.slot_parameters(invented(0xC1), 6).map(|p| &p[1]),
        Some(&Param {
            kind: Kind::Handle,
            cells: 2,
        })
    );
}

/// `count` functions from `from` on, each handing the function at `callee` an object of `class` it makes.
fn makers(callee: u32, class: u64, from: u32, count: u32) -> Vec<String> {
    (0..count)
        .map(|i| {
            let body = format!("func_{callee:06X}({}); return;", new(class));
            function("void", from + i * 0x10, 0, &body)
        })
        .collect()
}

/// The likely kind `project` holds of parameter cell `cell` of the function at `at`.
fn likely(project: &Project, at: u32, cell: u32) -> Option<Kind> {
    let held = project.likely.get(&key(at))?.get(&cell)?;
    Some(held.kind.clone())
}

#[test]
fn a_cell_most_callers_hand_objects_and_one_hands_anything_is_likely_of_their_nearest_type() {
    let functions = [
        takes(0x10, 1),
        function(
            "void",
            0x100,
            0,
            &format!("func_000010({}); return;", new(0xC1)),
        ),
        function(
            "void",
            0x110,
            0,
            &format!("func_000010({}); return;", new(0xC2)),
        ),
        // What a native hands back may be anything: no proof is left of the cell.
        function("void", 0x120, 0, "func_000010(Native.DEMO.GET(0)); return;"),
    ];
    let mut functions = functions.to_vec();
    functions.extend(makers(0x10, 0xC1, 0x200, 3));
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xC2, Some(0xC1))]);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), Kind::Pointer);
    assert!(handed(project, 0x10).is_empty());
    assert_eq!(likely(project, 0x10, 0), Some(object(0xC1)));

    // The reading is written with the likely readings on, and taken back with them off.
    let mut on = project.clone();
    switched(&mut on, &Options::default());
    assert_eq!(param(&on, 0x10, 0), object(0xC1));
    assert!(handed(&on, 0x10).is_empty(), "no proof");
    switched(&mut on, &Options::default().without(Pass::LikelyParams));
    assert_eq!(param(&on, 0x10, 0), Kind::Pointer);
    switched(&mut on, &Options::default());
    assert_eq!(param(&on, 0x10, 0), object(0xC1));
    // A typing of the calls starts from what the signatures prove.
    by_calls(&mut on);
    assert_eq!(param(&on, 0x10, 0), Kind::Pointer);
    assert_eq!(likely(&on, 0x10, 0), Some(object(0xC1)));
}

#[test]
fn a_cell_handed_a_plain_value_or_mostly_anything_has_no_likely_type() {
    let made = |at: u32| format!("func_{at:06X}({}); return;", new(0xC1));
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        takes(0x30, 1),
        function("void", 0x100, 0, &made(0x10)),
        // A number other than zero is no reference.
        function("void", 0x110, 0, "func_000010(5); return;"),
        function("void", 0x120, 0, &made(0x20)),
        // Two functions hand what may be anything, one an object.
        function("void", 0x130, 0, "func_000020(Native.DEMO.GET(0)); return;"),
        function("void", 0x140, 0, "func_000020(Native.DEMO.GET(1)); return;"),
        function("void", 0x150, 0, &made(0x30)),
        // The bytes of an `int`, loaded, are no reference either.
        function("void", 0x160, 1, "func_000030(load_i32(p0, 0x8)); return;"),
    ];
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None)]);
    let project = solved(&mut project);
    for at in [0x10, 0x20, 0x30] {
        assert_eq!(likely(project, at, 0), None, "func_{at:06X}");
    }
}

#[test]
fn a_likely_type_is_handed_on_with_a_parameter_passed_on_as_it_came() {
    let functions = [
        function("void", 0x10, 1, "func_000020(p0); return;"),
        takes(0x20, 1),
        function(
            "void",
            0x100,
            0,
            &format!("func_000010({}); return;", new(0xC1)),
        ),
        function("void", 0x110, 0, "func_000010(Native.DEMO.GET(0)); return;"),
    ];
    let mut functions = functions.to_vec();
    functions.extend(makers(0x10, 0xC1, 0x200, 3));
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None)]);
    let project = solved(&mut project);
    assert_eq!(likely(project, 0x10, 0), Some(object(0xC1)));
    assert_eq!(likely(project, 0x20, 0), Some(object(0xC1)));
    assert_eq!(param(project, 0x20, 0), Kind::Pointer);
}

#[test]
fn a_function_code_no_part_read_may_call_takes_a_likely_type_and_one_a_reference_is_taken_to_none()
{
    let made = |at: u32| format!("func_{at:06X}({}); return;", new(0xC1));
    let functions = [
        takes(0x10, 1),
        takes(0x20, 1),
        function("void", 0x100, 0, &made(0x10)),
        function("void", 0x110, 0, &made(0x10)),
        function("void", 0x120, 0, &made(0x20)),
        function("void", 0x130, 0, &made(0x20)),
        // A delegate of it may be called with anything.
        function(
            "void",
            0x140,
            0,
            "Native.DEMO.USE(Vm.Function(0x00000001U, 0x000020)); return;",
        ),
    ];
    let mut functions = functions.to_vec();
    functions.extend(makers(0x10, 0xC1, 0x200, 2));
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None)]);
    // Code no part read names the first: one more caller that may hand it anything.
    unseen(&mut project, 1, &[], Some(BTreeSet::from([key(0x10)])));
    let project = solved(&mut project);
    assert_eq!(param(project, 0x10, 0), Kind::Unknown);
    assert_eq!(likely(project, 0x10, 0), Some(object(0xC1)));
    assert_eq!(likely(project, 0x20, 0), None);
}

#[test]
fn a_cell_handed_arrays_of_one_kind_is_likely_an_array_of_it() {
    let functions = [
        takes(0x10, 1),
        function("void", 0x100, 1, "func_000010(load_u64(p0, 0x10)); return;"),
        function("void", 0x110, 0, "func_000010(Native.DEMO.GET(0)); return;"),
        function(
            "void",
            0x120,
            0,
            &format!("func_000100({}); return;", new(0xC1)),
        ),
    ];
    let mut functions = functions.to_vec();
    for at in [0x200, 0x210, 0x220] {
        let body = "func_000010(load_u64(p0, 0x10)); return;";
        functions.push(function("void", at, 1, body));
        functions.extend(makers(at, 0xC1, at + 0x100, 1));
    }
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None), (0xA1, None)]);
    let held = FieldFacts {
        offset: 0x10,
        bytes: 8,
        kind: Kind::Array(Box::new(object(0xA1))),
    };
    project.fields.entry(invented(0xC1)).or_default().push(held);
    let project = solved(&mut project);
    assert_eq!(param(project, 0x100, 0), object(0xC1));
    assert_eq!(
        likely(project, 0x10, 0),
        Some(Kind::Array(Box::new(object(0xA1))))
    );
}

#[test]
fn a_cell_is_likely_of_a_type_where_four_times_as_many_functions_hand_objects_as_hand_anything() {
    let any = |callee: u32, at: u32| {
        let body = format!("func_{callee:06X}(Native.DEMO.GET(0)); return;");
        function("void", at, 0, &body)
    };
    let mut functions = vec![takes(0x10, 1), takes(0x20, 1)];
    for (count, callee, from) in [(8, 0x10, 0x1000), (7, 0x20, 0x2000)] {
        functions.extend(makers(callee, 0xC1, from, count));
        functions.extend((0..2).map(|i| any(callee, from + 0x800 + i * 0x10)));
    }
    let mut project = parts(&functions);
    classes(&mut project, &[(0xC1, None)]);
    let project = solved(&mut project);
    assert_eq!(likely(project, 0x10, 0), Some(object(0xC1)));
    assert_eq!(likely(project, 0x20, 0), None);
}
