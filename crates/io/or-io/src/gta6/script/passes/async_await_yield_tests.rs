use super::super::{run, untangle, Machine};
use super::*;
use crate::gta6::script::class::Role;
use crate::gta6::script::exec::{agree, Limits};
use crate::gta6::script::ir::{FunctionKey, Kind, TypeKey};
use crate::gta6::script::listing::Listing;
use crate::gta6::script::project::{reach, Member, Param, Signature, TypeFacts};
use crate::gta6::script::{
    blocks_in, print, reparse, Context, Names, Options, Pass, Project, Stats,
};

/// A listing of one function of one parameter that hands back a cell, written by hand.
const FRAME: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000100)]
    public static VmValue func_000100(VmValue arg0) // 0x000100
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[8];
        BODY
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000400)]
    public static void func_000400(VmValue arg0) // 0x000400
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[1];
        store_u64(p0, 0x0, 7);
        return;
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000500)]
    public static VmValue func_000500(VmValue arg0) // 0x000500
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[1];
        return load_u64(p0, 0x0);
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
            public static void FILL(VmValue p0) => Vm.Native(0x0000000000000004UL, 0x00000004U, 0, p0);
            public static VmValue FILLED(VmValue p0) => Vm.Native(0x0000000000000005UL, 0x00000005U, 1, p0)[0];
        }
    }
}
"#;

/// An enumerator over the cells `GET` gives for 0 up to the count at 0x18: the index at 0x20, the value at 0x10.
const COUNTED: &str = "
        local_0 = load_i32(p0, 0x8);
        if (((as_i32(local_0) != 0))) { goto label_000110; } else { goto label_000140; }
        label_000110: ;
        if (((as_i32(local_0) != as_i32(1)))) { goto label_000120; } else { goto label_000130; }
        label_000120: ;
        return 0;
        label_000130: ;
        store_i32(p0, 0x8, (-1));
        increment_i32(p0, 0x20);
        goto label_000150;
        label_000140: ;
        store_i32(p0, 0x8, (-1));
        store_i32(p0, 0x20, 0);
        goto label_000150;
        label_000150: ;
        if (((as_i32(load_i32(p0, 0x20)) < as_i32(load_i32(p0, 0x18))))) { goto label_000160; } else { goto label_000170; }
        label_000160: ;
        store_ref(p0, 0x10, Native.DEMO.GET(load_i32(p0, 0x20)));
        store_i32(p0, 0x8, 1);
        return 1;
        label_000170: ;
        return 0;";

/// Two values one after the other by a switch over the state, the last state going on to the end.
const SWITCHED: &str = "
        switch (as_i32(load_i32(p0, 0x8))) { case 0: goto label_000110; case 1: goto label_000120; case 2: goto label_000130; default: goto label_000140; }
        label_000110: ;
        store_i32(p0, 0x8, (-1));
        store_i32(p0, 0xC, 7);
        store_i32(p0, 0x8, 1);
        return 1;
        label_000120: ;
        store_i32(p0, 0x8, (-1));
        store_i32(p0, 0xC, 9);
        store_i32(p0, 0x8, 2);
        return 1;
        label_000130: ;
        store_i32(p0, 0x8, (-1));
        return 0;
        label_000140: ;
        return 0;";

/// The blocks of the function that holds `body`, as the reader and the lowering leave them.
fn step(body: &str) -> cfg::Function {
    let text = FRAME.replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let read = listing.functions().next().expect("a function");
    cfg::lower(read.expect("the function reads")).expect("the function lowers")
}

fn on() -> Options {
    Options::baseline().with(Pass::Iterators)
}

/// The type of the object `func_000100` is a method of, and the interface it implements.
const ENUMERATOR: TypeKey = TypeKey(0x7);
const INTERFACE: TypeKey = TypeKey(0x54);

/// What the project says of the listing: `func_000100` a method of an object that implements [`INTERFACE`], and `func_000400` filling the cell its parameter points at, as `func_000500` reads it.
fn project() -> Project {
    let mut project = Project::default();
    let at = FunctionKey::new(1, 0x100);
    let member = Member {
        owner: ENUMERATOR,
        role: Role::Method,
        is_static: false,
        slot: Some(5),
    };
    project.members.insert(at, member);
    let facts = TypeFacts {
        home: 1,
        interfaces: vec![INTERFACE],
        ..TypeFacts::default()
    };
    project.types.insert(ENUMERATOR, facts);
    let one = Param {
        kind: Kind::Unknown,
        cells: 1,
    };
    for (at, mode) in [(0x400, reach::Mode::Out), (0x500, reach::Mode::In)] {
        let key = FunctionKey::new(1, at);
        let signature = Signature {
            params: vec![one.clone()],
            ..Signature::default()
        };
        project.signatures.insert(key, signature);
        let held = reach::Reach {
            bytes: 8,
            mode: Some(mode),
            covered: if mode == reach::Mode::Out { 8 } else { 0 },
            dies: true,
            ..reach::Reach::default()
        };
        project.reach.insert(key, [(0, held)].into_iter().collect());
    }
    project
}

/// Names that call [`INTERFACE`] the runtime's enumerator.
fn names() -> Names {
    let mut names = Names::default();
    names
        .types
        .insert(INTERFACE.0, "System.Collections.IEnumerator".to_owned());
    names
}

/// `untangle` over the function that holds `body` with the passes `options` asks: the blocks before, the blocks after, and what was taken out.
fn untangled(body: &str, options: Options) -> (cfg::Function, cfg::Function, Option<Machine>) {
    untangled_in(body, options, &project(), &names())
}

fn untangled_in(
    body: &str,
    options: Options,
    project: &Project,
    names: &Names,
) -> (cfg::Function, cfg::Function, Option<Machine>) {
    let read = step(body);
    let mut f = read.clone();
    let cx = Context::new(names, project, options);
    let machine = untangle(&mut f, &cx, &mut Stats::default());
    (read, f, machine)
}

/// The body once `run` has put the pieces back, the blocks written in their order.
fn put_back(f: cfg::Function, machine: Machine) -> tree::Function {
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), on());
    let mut flat = cfg::flat(f);
    run(&mut flat, machine, &cx, &mut Stats::default());
    flat
}

/// The yields of a body: `yield return` and `yield break`, by count.
fn yields(body: &[tree::Stmt]) -> (usize, usize) {
    let (mut returned, mut broken) = (0, 0);
    tree::each_sugar(body, &mut |sugar| {
        if let Sugar::Yield { .. } = sugar {
            match breaks(sugar) {
                true => broken += 1,
                false => returned += 1,
            }
        }
    });
    (returned, broken)
}

/// Asserts that the function put back from `body` runs as the function read did.
fn runs_as_read(read: &cfg::Function, flat: &tree::Function) {
    let back = cfg::lower(flat.clone()).expect("the body lowers");
    let agreed = agree(&back, read, Limits::CORPUS, Project::empty()).expect("the two agree");
    assert!(!agreed.skipped, "the oracle ran nothing");
}

/// The source level's text of the function that holds `body`, and whether it reads back.
fn source(body: &str, options: Options) -> (String, bool) {
    let names = names();
    let project = project();
    let options = Options {
        level: crate::gta6::script::Level::Source,
        ..options
    };
    let cx = Context::new(&names, &project, options);
    let done = blocks_in(step(body), &cx, &mut Stats::default());
    let mut text = String::new();
    print::function_in(&mut text, &done, &cx);
    let agrees = reparse::agrees_source_named(&done, &text, options, &project, &names);
    (text, agrees.is_ok())
}

#[test]
fn an_enumerator_over_a_count_is_one_yield_in_a_loop_and_runs_as_it_did() {
    let (read, f, machine) = untangled(COUNTED, on());
    let machine = machine.expect("the enumerator is proved");
    let flat = put_back(f, machine);
    // The dispatch's `return 0` is the enumerator's own; the end of the body is where the source ends.
    assert_eq!(yields(&flat.body), (1, 0), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
}

#[test]
fn an_enumerator_by_a_switch_yields_each_value_and_breaks_at_the_end() {
    let (read, f, machine) = untangled(SWITCHED, on());
    let machine = machine.expect("the enumerator is proved");
    let flat = put_back(f, machine);
    assert_eq!(yields(&flat.body), (2, 0), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
}

#[test]
fn an_enumerator_is_written_with_yield_and_reads_back() {
    let (text, agrees) = source(COUNTED, Options::default());
    assert!(text.contains("yield return DEMO.GET("), "{text}");
    assert!(
        !text.contains("f_8") && !text.contains("return 0;"),
        "{text}"
    );
    // The state the dispatch reads is named by no code written, and declared by none.
    assert!(!text.contains("local_0"), "{text}");
    assert!(agrees, "{text}");
    let (text, agrees) = source(SWITCHED, Options::default());
    assert!(
        text.contains("yield return 7;") && text.contains("yield return 9;"),
        "{text}"
    );
    assert!(agrees, "{text}");
}

#[test]
fn without_iterators_an_enumerator_is_left_as_it_is() {
    let (read, f, machine) = untangled(COUNTED, Options::baseline().with(Pass::Await));
    assert!(machine.is_none());
    assert_eq!(f, read);
    let (text, _) = source(COUNTED, Options::default().without(Pass::Iterators));
    assert!(!text.contains("yield"), "{text}");
}

#[test]
fn a_way_out_that_hands_back_more_than_a_yield_or_false_leaves_the_enumerator() {
    // `return 2;` is neither.
    let body = COUNTED.replacen(
        "label_000170: ;\n        return 0;",
        "label_000170: ;\n        return 2;",
        1,
    );
    let (read, f, machine) = untangled(&body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn the_state_read_where_the_body_goes_on_leaves_the_enumerator() {
    let body = COUNTED.replacen(
        "store_i32(p0, 0x20, 0);",
        "store_i32(p0, 0x20, 0);\n        Native.DEMO.USE(load_i32(p0, 0x8));",
        1,
    );
    let (read, f, machine) = untangled(&body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_variable_of_the_frame_read_after_a_yield_leaves_the_enumerator() {
    // `local_3` is set before the yield and read where the next call goes on, where it is empty.
    let body = COUNTED
        .replacen(
            "store_ref(p0, 0x10, Native.DEMO.GET(load_i32(p0, 0x20)));",
            "local_3 = Native.DEMO.GET(load_i32(p0, 0x20));\n        store_ref(p0, 0x10, local_3);",
            1,
        )
        .replacen(
            "increment_i32(p0, 0x20);",
            "increment_i32(p0, 0x20);\n        Native.DEMO.USE(local_3);",
            1,
        );
    let (read, f, machine) = untangled(&body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_yield_of_a_state_no_dispatch_names_leaves_the_enumerator() {
    let body = COUNTED.replacen("store_i32(p0, 0x8, 1);", "store_i32(p0, 0x8, 2);", 1);
    let (read, f, machine) = untangled(&body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn false_handed_back_through_a_variable_is_a_yield_break() {
    let body = COUNTED
        .replacen(
            "label_000120: ;\n        return 0;",
            "label_000120: ;\n        local_2 = 0;\n        goto label_000180;",
            1,
        )
        .replacen(
            "label_000170: ;\n        return 0;",
            "label_000170: ;\n        local_2 = 0;\n        goto label_000180;\n        label_000180: ;\n        return local_2;",
            1,
        );
    let (read, f, machine) = untangled(&body, on());
    let flat = put_back(f, machine.expect("the enumerator is proved"));
    assert_eq!(yields(&flat.body), (1, 0), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
}

#[test]
fn false_kept_before_more_work_and_handed_back_through_a_variable_is_a_yield_break() {
    // `local_2 = 0; USE(..); return local_2;`: what is handed back is set before the block's last work.
    let body = COUNTED
        .replacen(
            "label_000170: ;\n        return 0;",
            "label_000170: ;\n        local_2 = 0;\n        Native.DEMO.USE(load_u64(p0, 0x30));\n        goto label_000180;\n        label_000180: ;\n        return local_2;",
            1,
        );
    let (read, f, machine) = untangled(&body, on());
    let flat = put_back(f, machine.expect("the enumerator is proved"));
    assert_eq!(yields(&flat.body), (1, 0), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
}

#[test]
fn false_handed_back_before_the_end_is_a_yield_break() {
    // `if (GET(0) == 0) return 0;` in the loop leaves before the end of the body.
    let body = COUNTED
        .replacen(
            "label_000160: ;\n",
            "label_000160: ;\n        if (((as_u32(Native.DEMO.GET(0)) == 0))) { goto label_000168; } else { goto label_000165; }\n        label_000165: ;\n",
            1,
        )
        .replacen(
            "label_000170: ;",
            "label_000168: ;\n        return 0;\n        label_000170: ;",
            1,
        );
    let (read, f, machine) = untangled(&body, on());
    let flat = put_back(f, machine.expect("the enumerator is proved"));
    assert_eq!(yields(&flat.body), (1, 1), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
    let (text, agrees) = source(&body, Options::default());
    assert!(text.contains("yield break;"), "{text}");
    assert!(agrees, "{text}");
}

#[test]
fn a_variable_a_call_is_handed_to_fill_before_each_read_holds_nothing_across_a_yield() {
    // `func_000400(out local_3)` before the value is kept: the project proves it writes local_3 whole first.
    let filled = COUNTED.replacen(
        "store_ref(p0, 0x10, Native.DEMO.GET(load_i32(p0, 0x20)));",
        "func_000400(Vm.Address(locals, 3));\n        store_ref(p0, 0x10, local_3);",
        1,
    );
    let (read, f, machine) = untangled(&filled, on());
    let flat = put_back(f, machine.expect("the enumerator is proved"));
    assert_eq!(yields(&flat.body), (1, 0), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
    // ⚠ A native, or a function nothing proves, may read through the address what local_3 held.
    let native = filled.replacen(
        "func_000400(Vm.Address(locals, 3));",
        "Native.DEMO.FILL(Vm.Address(locals, 3));",
        1,
    );
    let (read, f, machine) = untangled(&native, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
    // Under `filled-locals`, the likely reading: what a variable of the frame held before a yield
    // is read by no one, as the compiler keeps in a field every variable that lives across one.
    let (read, f, machine) = untangled(&native, on().with(Pass::FilledLocals));
    let flat = put_back(f, machine.expect("the enumerator is read"));
    runs_as_read(&read, &flat);
    let (text, agrees) = source(&native, Options::default());
    assert!(text.contains("yield return"), "{text}");
    assert!(agrees, "{text}");
    let said = crate::gta6::script::print::filled_said(&Options::default());
    assert!(said.iter().any(|said| said.contains("what x held")));
    // The exact profile leaves it out, and the header says nothing of it.
    let exact = Options::default().profiled(crate::gta6::script::Profile::Exact);
    let (text, _) = source(&native, exact);
    assert!(!text.contains("yield"), "{text}");
    assert!(crate::gta6::script::print::filled_said(&exact).is_empty());
    let unproved = untangled_in(
        &filled,
        on(),
        &{
            let mut project = project();
            project.reach.clear();
            project
        },
        &names(),
    );
    assert!(unproved.2.is_none());
    // Stored into through its address as well, the variable may hold what the call reads.
    let stored = filled.replacen(
        "func_000400(Vm.Address(locals, 3));",
        "func_000400(Vm.Address(locals, 3));\n        store_i32(Vm.Address(locals, 3), 0x4, 5);",
        1,
    );
    let (read, f, machine) = untangled(&stored, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_variable_a_call_reads_through_its_address_after_a_yield_leaves_the_enumerator() {
    // State 0 fills local_3 and yields 5; state 1 hands local_3 to a function that reads it: a
    // resumed call reads a frame that holds 0, the one body the 7 written before the yield.
    let body = "
        local_0 = load_i32(p0, 0x8);
        if (((as_i32(local_0) != 0))) { goto label_000110; } else { goto label_000140; }
        label_000110: ;
        if (((as_i32(local_0) != as_i32(1)))) { goto label_000120; } else { goto label_000130; }
        label_000120: ;
        return 0;
        label_000130: ;
        store_i32(p0, 0x8, (-1));
        local_4 = func_000500(Vm.Address(locals, 3));
        store_u64(p0, 0x18, local_4);
        return 0;
        label_000140: ;
        store_i32(p0, 0x8, (-1));
        func_000400(Vm.Address(locals, 3));
        store_u64(p0, 0x10, 5);
        store_i32(p0, 0x8, 1);
        return 1;";
    let (read, f, machine) = untangled(body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_field_the_entry_reads_that_the_body_writes_before_a_yield_leaves_the_enumerator() {
    // The entry reads 0x20 into local_1 at every call; state 0 writes 0x20 before it yields local_1:
    // a resumed call reads the 9, the one body the value read before.
    let body = "
        local_0 = load_i32(p0, 0x8);
        local_1 = load_u64(p0, 0x20);
        if (((as_i32(local_0) != 0))) { goto label_000110; } else { goto label_000140; }
        label_000110: ;
        if (((as_i32(local_0) != as_i32(1)))) { goto label_000120; } else { goto label_000130; }
        label_000120: ;
        return 0;
        label_000130: ;
        store_i32(p0, 0x8, (-1));
        store_u64(p0, 0x18, local_1);
        return 0;
        label_000140: ;
        store_i32(p0, 0x8, (-1));
        store_u64(p0, 0x20, 9);
        store_u64(p0, 0x10, local_1);
        store_i32(p0, 0x8, 1);
        return 1;";
    let (read, f, machine) = untangled(body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
    // Where nothing writes 0x20, what the entry reads is the same at every call.
    let steady = body.replacen("store_u64(p0, 0x20, 9);", "store_u64(p0, 0x28, 9);", 1);
    let (read, f, machine) = untangled(&steady, on());
    let flat = put_back(f, machine.expect("the enumerator is proved"));
    runs_as_read(&read, &flat);
}

#[test]
fn a_body_that_reads_the_field_it_yields_through_leaves_the_enumerator() {
    // `while (current < 30) { current += 3; yield; }`: `yield return current + 3` would drop the field.
    let body = "
        local_0 = load_i32(p0, 0x8);
        if (((as_i32(local_0) != 0))) { goto label_000110; } else { goto label_000140; }
        label_000110: ;
        if (((as_i32(local_0) != as_i32(1)))) { goto label_000120; } else { goto label_000130; }
        label_000120: ;
        return 0;
        label_000130: ;
        store_i32(p0, 0x8, (-1));
        goto label_000150;
        label_000140: ;
        store_i32(p0, 0x8, (-1));
        goto label_000150;
        label_000150: ;
        if (((as_i32(load_i32(p0, 0x10)) < as_i32(30)))) { goto label_000160; } else { goto label_000170; }
        label_000160: ;
        store_i32(p0, 0x10, (as_i32(load_i32(p0, 0x10)) + as_i32(3)));
        store_i32(p0, 0x8, 1);
        return 1;
        label_000170: ;
        return 0;";
    let (read, f, machine) = untangled(body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
    // The test alone reading it is as much a read.
    let tested = COUNTED.replacen(
        "label_000160: ;\n",
        "label_000160: ;\n        Native.DEMO.USE(load_u64(p0, 0x10));\n",
        1,
    );
    let (read, f, machine) = untangled(&tested, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_function_no_enumerator_holds_is_no_moves_next() {
    // A function of no class, or of a class that implements no enumerator, is left as it is.
    let (read, f, machine) = untangled_in(COUNTED, on(), Project::empty(), &names());
    assert!(machine.is_none());
    assert_eq!(f, read);
    let (read, f, machine) = untangled_in(COUNTED, on(), &project(), &Names::default());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_test_of_the_state_against_a_constant_past_an_int_is_no_dispatch() {
    // `state == 0x1_0000_0000` is never true of a state 0 to n: no test of state 0.
    let body = COUNTED.replacen(
        "if (((as_i32(local_0) != 0)))",
        "if (((as_i64(local_0) != 4294967296)))",
        1,
    );
    assert_ne!(body, COUNTED);
    let (read, f, machine) = untangled(&body, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

/// [`COUNTED`] inside a `try`: the state -3 stored as the loop is entered and where each later call goes on, the cleanup run with -1 on the way out.
fn guarded() -> String {
    COUNTED
        .replacen(
            "store_i32(p0, 0x20, 0);\n        goto label_000150;",
            "store_i32(p0, 0x20, 0);\n        store_i32(p0, 0x8, (-3));\n        goto label_000150;",
            1,
        )
        .replacen(
            "label_000130: ;\n        store_i32(p0, 0x8, (-1));",
            "label_000130: ;\n        store_i32(p0, 0x8, (-3));",
            1,
        )
        .replacen(
            "label_000170: ;\n        return 0;",
            "label_000170: ;\n        store_i32(p0, 0x8, (-1));\n        Native.DEMO.USE(load_u64(p0, 0x30));\n        return 0;",
            1,
        )
}

#[test]
fn the_states_of_a_try_go_out_of_sight_and_its_cleanup_stays() {
    let body = guarded();
    assert_eq!(body.matches("(-3)").count(), 2, "{body}");
    let (read, f, machine) = untangled(&body, on());
    let flat = put_back(f, machine.expect("the enumerator is proved"));
    assert_eq!(yields(&flat.body), (1, 0), "{:#?}", flat.body);
    runs_as_read(&read, &flat);
    let (text, agrees) = source(&body, Options::default());
    assert!(
        !text.contains("f_8") && text.contains("DEMO.USE("),
        "{text}"
    );
    assert!(agrees, "{text}");
    // A first call that starts in a `try` state is no first call the protocol knows.
    let started = body.replacen(
        "label_000140: ;\n        store_i32(p0, 0x8, (-1));",
        "label_000140: ;\n        store_i32(p0, 0x8, (-3));",
        1,
    );
    let (read, f, machine) = untangled(&started, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}

#[test]
fn a_variable_a_test_hands_a_native_may_hold_what_it_held_across_a_yield() {
    // `if (FILLED(&local_3) != 0) yield return local_3;`: nothing proves what the native does
    // through the address, so it may read what local_3 held before the yield.
    let filled = COUNTED.replacen(
        "store_ref(p0, 0x10, Native.DEMO.GET(load_i32(p0, 0x20)));",
        "if (((as_u32(Native.DEMO.FILLED(Vm.Address(locals, 3))) != 0))) { goto label_000162; } else { goto label_000170; }\n        label_000162: ;\n        store_ref(p0, 0x10, local_3);",
        1,
    );
    let (read, f, machine) = untangled(&filled, on());
    assert!(machine.is_none());
    assert_eq!(f, read);
}
