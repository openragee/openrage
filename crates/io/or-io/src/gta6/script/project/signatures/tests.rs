use super::*;
use crate::gta6::script::ir::TypeKey;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::passes::{types, values};
use crate::gta6::script::program::{EntryRow, FunctionRow};
use crate::gta6::script::project::TypeFacts;
use crate::gta6::script::Stats;

/// What the listings of these tests call through, declared as a listing declares it.
const DECLARATIONS: &str = r#"
    public static class Builtins
    {
        public static class System
        {
            public static class Guid
            {
                public static VmValue op_Equality(VmValue p0, VmValue p1, VmValue p2, VmValue p3) => Vm.Builtin(3, 1, 1, p0, p1, p2, p3)[0];
            }
        }
    }
    public static class Imports
    {
        public static class other
        {
            public static VmValue func_000040(VmValue p0) => Vm.Script(0x00000002U, 0x000040, 1, p0)[0];
        }
    }
    public static class Virtual
    {
        public static class type_00000001000000C1
        {
            public static VmValue Method_3(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000C1", 3, 1, p0, p1)[0];
            public static void Method_2(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000C1", 2, 0, p0, p1);
            public static void Method_5(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000C1", 5, 0, p0, p1);
            public static VmValue Method_6(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000C1", 6, 1, p0, p1)[0];
        }
        public static class type_00000001000000D1
        {
            public static VmValue Method_3(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000D1", 3, 1, p0, p1)[0];
            public static void Method_5(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000D1", 5, 0, p0, p1);
            public static VmValue Method_6(VmValue p0, VmValue p1) => Vm.Virtual("type_00000001000000D1", 6, 1, p0, p1)[0];
        }
    }
    public static class Native
    {
        public static class DEMO
        {
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
            public static VmValue ASK(VmValue p0) => Vm.Native(0x0000000000000005UL, 0x00000005U, 1, p0)[0];
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000006UL, 0x00000006U, 1, p0)[0];
        }
    }
}
"#;

/// A listing of the program `program`, written by hand, that holds `functions`.
pub(crate) fn listing(program: u32, functions: &[String]) -> String {
    let head =
        format!("[VmProgram(0x{program:08X}U)]\npublic static class Program_{program:08X}\n{{\n");
    [head, functions.concat(), DECLARATIONS.to_owned()].concat()
}

/// One function of such a listing: `ty func_<at>` of `params` parameters and four locals, which runs `body`.
pub(crate) fn function(ty: &str, at: u32, params: u32, body: &str) -> String {
    let args: Vec<String> = (0..params).map(|n| format!("arg{n}")).collect();
    let typed: Vec<String> = args.iter().map(|arg| format!("VmValue {arg}")).collect();
    let lines = [
        format!("    [VmFunction(0x{at:06X})]"),
        format!("    public static {ty} func_{at:06X}({}) // 0x{at:06X}", typed.join(", ")),
        "    {".to_owned(),
        format!("        VmValue[] parameters = new VmValue[] {{ {} }};", args.join(", ")),
        "        VmValue[] locals = new VmValue[4];".to_owned(),
        "        VmValue v_000001_0 = default; VmValues v_000002_1 = null!;".to_owned(),
        format!("        {body}"),
        "        throw new global::System.InvalidOperationException(\"Unexpected bytecode fallthrough.\");".to_owned(),
        "    }".to_owned(),
        String::new(),
    ];
    lines.join("\n")
}

/// What the functions of the listings show, each read as the indexer reads it, with nothing carried along the calls yet.
fn parts_of(listings: &[String]) -> Project {
    let names = Names::default();
    let mut stats = Stats::default();
    let mut project = Project::default();
    for text in listings {
        let listing = Listing::open(text).expect("the listing opens");
        for read in listing.functions() {
            let read = read.expect("the function reads");
            let mut f = cfg::lower(read).expect("the function lowers");
            let first = first_read(&f);
            values::run(&mut f, &names, &mut stats);
            types::run(&mut f, &names, &mut stats);
            of_function_read(&mut project, &f, first);
        }
    }
    project
}

fn project_of(listings: &[String]) -> Project {
    let mut project = parts_of(listings);
    settle(&mut project);
    project
}

fn key(at: u32) -> FunctionKey {
    FunctionKey::new(1, at)
}

fn result(project: &Project, at: u32) -> Kind {
    project.signatures[&key(at)].result.clone()
}

#[test]
fn what_a_signature_waited_on_and_lost_proves_nothing() {
    let lost = Param {
        kind: Kind::Value {
            ty: "not what was put".to_owned(),
            cells: 0,
        },
        cells: 0,
    };
    let waiting = Signature {
        params: vec![lost],
        returns: 1,
        result: Kind::Bool,
    };
    let mut project = Project::default();
    project.signatures.insert(key(0x10), waiting);
    settle(&mut project);
    let held = &project.signatures[&key(0x10)];
    assert_eq!((held.params.len(), &held.result), (0, &Kind::Unknown));
}

#[test]
fn a_compiled_program_states_the_cells_of_each_function() {
    let row = |at, params, returns| FunctionRow {
        at,
        params,
        returns,
        ..FunctionRow::default()
    };
    let program = Program {
        program: 7,
        code: vec![0; 64],
        functions: vec![
            row(0x10, 2, 3),
            row(0x20, MAX_PARAMS + 1, 0),
            row(0x30, 63, 0),
        ],
        ..Program::default()
    };
    let mut project = Project::default();
    of_program(&mut project, &program);
    let held = &project.signatures[&FunctionKey::new(7, 0x10)];
    assert_eq!((held.params.len(), held.returns), (2, 3));
    assert!(held.params.iter().all(|param| param.cells == 1));
    // More parameter cells than a function has, and more in all than the code has bytes: not believed.
    assert!(!project.signatures.contains_key(&FunctionKey::new(7, 0x20)));
    assert!(!project.signatures.contains_key(&FunctionKey::new(7, 0x30)));
}

#[test]
fn a_function_the_engine_runs_has_a_caller_no_code_shows() {
    let program = Program {
        program: 1,
        code: vec![0; 64],
        entries: vec![EntryRow { name: 9, at: 0x10 }],
        main: Some(0x20),
        ..Program::default()
    };
    let functions = [
        function("void", 0x10, 1, "return;"),
        function("void", 0x20, 1, "return;"),
        function("void", 0x30, 1, "return;"),
        function(
            "void",
            0x40,
            0,
            "func_000010(1); func_000020(2); func_000030(3); return;",
        ),
    ];
    let mut project = parts_of(&[listing(1, &functions)]);
    of_program(&mut project, &program);
    let marks = BTreeSet::from([key(0x10), key(0x20)]);
    assert_eq!(project.unseen, marks);
    settle(&mut project);
    let cells = |at: u32| project.widened.get(&key(at)).cloned().unwrap_or_default();
    assert!(cells(0x10).is_empty() && cells(0x20).is_empty());
    assert_eq!(cells(0x30), BTreeSet::from([0]));
}

const FLAG: &str = "if (((as_u32(p0) == 0))) { return 0; } return 1;";
const TAKES: &str = "Native.DEMO.USE(p0); return;";

/// The kind of the parameter that starts at cell `cell` of the function at `at`.
fn param(project: &Project, at: u32, cell: u32) -> Kind {
    let held = &project.signatures[&key(at)];
    let n = param_at(held, cell).expect("a parameter starts there");
    held.params[n].kind.clone()
}

#[test]
fn readings_of_one_result_join_to_the_widest_or_to_none() {
    use Usage::{Int, Mixed, Truth, Unsaid, F32, I32, U32};
    assert_eq!(Unsaid.join(Truth), Truth);
    assert_eq!(Truth.join(Int), Int);
    assert_eq!(Int.join(U32), U32);
    assert_eq!(I32.join(Truth), I32);
    assert_eq!(I32.join(U32), Mixed);
    assert_eq!(Mixed.join(Truth), Mixed);
    assert_eq!(F32.join(Truth), F32);
    // 32 bits compared as an integer are no float.
    assert_eq!(F32.join(Int), Mixed);

    let bits = |cell: u64| Found {
        lo: (cell as i64).min(0),
        hi: (cell as i64).max(0),
        ..Found::default()
    };
    assert_eq!(Truth.kind(&bits(1)), Some(Kind::Bool));
    assert_eq!(Truth.kind(&bits(2)), None);
    // 32 bits of either sign may count or may name: no kind is stated on that.
    assert_eq!(Int.kind(&bits(1)), None);
    assert_eq!(I32.kind(&bits(2)), Some(Kind::I32));
    assert_eq!(I32.kind(&bits(0xF000_0000)), None);
    assert_eq!(U32.kind(&bits(0xF000_0000)), Some(Kind::U32));
    assert_eq!(Unsaid.kind(&bits(1)), None);
    // An integer among floats is said by `odd`, which a float's bits leave unset.
    assert_eq!(F32.kind(&bits(0x3F00_0000)), Some(Kind::F32));
    let five = Found {
        odd: true,
        ..bits(5)
    };
    assert_eq!(F32.kind(&five), None);
}

/// A type that fills slot 3 with the function at `at`, under `base`.
fn fills(base: Option<TypeKey>, at: u32) -> TypeFacts {
    TypeFacts {
        base,
        slots: BTreeMap::from([(3, key(at))]),
        ..TypeFacts::default()
    }
}

#[test]
fn the_functions_of_one_slot_share_what_they_agree_on() {
    let ordered = "return ((as_f32(p1) < as_f32(2.5f)));";
    let functions = [
        function("VmValue", 0x10, 2, ordered),
        function("VmValue", 0x20, 2, "return 0;"),
        function("VmValue", 0x30, 2, ordered),
        function("VmValue", 0x40, 2, "return p1;"),
        function("VmValue", 0x50, 2, "return 0;"),
        function("VmValue", 0x60, 2, ordered),
        function("VmValue", 0x70, 2, "return 1;"),
    ];
    let mut project = parts_of(&[listing(1, &functions)]);
    let ty = |n: u64| TypeKey(0x0000_0001_0000_0000 | n);
    project.types.insert(ty(1), fills(None, 0x10));
    project.types.insert(ty(2), fills(Some(ty(1)), 0x20));
    project.types.insert(ty(3), fills(None, 0x30));
    project.types.insert(ty(4), fills(Some(ty(3)), 0x40));
    project.types.insert(ty(5), fills(Some(ty(4)), 0x50));
    let both = BTreeSet::from([key(0x60), key(0x70)]);
    let slots = BTreeMap::from([(0, both)]);
    project.implemented.insert(ty(6), slots);
    settle(&mut project);

    // The override returns zero alone, and the method it overrides a truth.
    assert_eq!(result(&project, 0x10), Kind::Bool);
    assert_eq!(result(&project, 0x20), Kind::Bool);
    // It reads no parameter, and the method it overrides reads its second as a `float`.
    assert_eq!(param(&project, 0x10, 1), Kind::F32);
    assert_eq!(param(&project, 0x20, 1), Kind::F32);
    // One of the line returns what nothing knows: the line agrees on nothing, and each keeps its own.
    assert_eq!(result(&project, 0x30), Kind::Bool);
    assert_eq!(result(&project, 0x40), Kind::Unknown);
    assert_eq!(result(&project, 0x50), Kind::Unknown);
    // Two types fill one slot of an interface.
    assert_eq!(result(&project, 0x60), Kind::Bool);
    assert_eq!(result(&project, 0x70), Kind::Bool);

    // A call through the slot yields a truth where the whole line proves one, whichever type the object is.
    let slot = |n: u64| project.slot_result(ty(n), 3).cloned();
    assert_eq!((slot(1), slot(2)), (Some(Kind::Bool), Some(Kind::Bool)));
    assert_eq!((slot(3), slot(4), slot(5)), (None, None, None));
    let held = |at: u32| project.slot_results.get(&key(at)).cloned();
    assert_eq!(
        (held(0x60), held(0x70)),
        (Some(Kind::Bool), Some(Kind::Bool))
    );
}

#[test]
fn a_parameter_changed_before_it_is_passed_on_and_an_argument_of_unsaid_cells_prove_nothing() {
    let functions = [
        function("void", 0x10, 1, "Native.DEMO.USE(p0); return;"),
        // The caller's parameter is an `int` by its own callers, and is passed on as it came.
        function("void", 0x20, 1, "func_000010(p0); return;"),
        function(
            "void",
            0x30,
            0,
            "func_000020(4); func_000040(4); func_000060(4); return;",
        ),
        // Assigned before it is passed on: what goes on is no longer what came.
        function(
            "void",
            0x40,
            1,
            "p0 = Native.DEMO.GET(1); func_000050(p0); return;",
        ),
        function("void", 0x50, 1, "Native.DEMO.USE(p0); return;"),
        // Its address taken: a store through it changes it the same.
        function(
            "void",
            0x60,
            1,
            "Native.DEMO.USE(Vm.Address(parameters, 0)); func_000070(p0); return;",
        ),
        function("void", 0x70, 1, "Native.DEMO.USE(p0); return;"),
        // The result of a call that states no cells is the last argument: no cell after it says so.
        function("VmValue", 0x80, 1, "return Native.DEMO.GET(p0);"),
        function("void", 0x90, 0, "func_0000A0(3, func_000080(1)); return;"),
        function(
            "void",
            0xA0,
            2,
            "Native.DEMO.USE(p0); Native.DEMO.USE(p1); return;",
        ),
        // Another call passes a constant where that result lands.
        function("void", 0xB0, 0, "func_0000A0(3, 9); return;"),
    ];
    let project = project_of(&[listing(1, &functions)]);
    let cells = |at: u32| project.widened.get(&key(at)).cloned().unwrap_or_default();
    assert_eq!(cells(0x20), BTreeSet::from([0]));
    assert_eq!(cells(0x10), BTreeSet::from([0]));
    assert!(cells(0x50).is_empty(), "a parameter assigned in its caller");
    assert!(
        cells(0x70).is_empty(),
        "a parameter whose address its caller takes"
    );
    assert!(
        !cells(0xA0).contains(&1),
        "the cell a call's result lands in is proved nothing, whatever another call passes there"
    );
}

/// The key of the invented type `n` of program 1, as a call through a slot names it.
fn invented(n: u64) -> TypeKey {
    TypeKey(0x0000_0001_0000_0000 | n)
}

/// A call of the function at `at` with a new object of the invented type `n`.
fn given_object(at: u32, n: u64) -> String {
    format!(
        "func_{at:06X}(Vm.NewObject(new VmType(\"{}\")));",
        invented(n)
    )
}

#[test]
fn a_parameter_some_call_hands_what_may_be_anything_is_of_no_one_objects_type() {
    let or_made = format!(
        "if (((as_u64(p0) == 0))) {{ p0 = Vm.NewObject(new VmType(\"{}\")); }} {TAKES}",
        invented(0xA2)
    );
    let copied = format!(
        "local_0 = p0; if (((as_u64(local_0) == 0))) {{ local_0 = Vm.NewObject(new VmType(\"{}\")); }} Native.DEMO.USE(local_0); return;",
        invented(0xA2)
    );
    let caller = [
        given_object(0x10, 0xA2),
        // What a native hands back, through a function whose result is of no kind.
        "func_000010(func_000040(1UL));".to_owned(),
        given_object(0x20, 0xA2),
        given_object(0x60, 0xA2),
        given_object(0x70, 0xA3),
        given_object(0x80, 0xA3),
        "return;".to_owned(),
    ];
    let functions = [
        function("void", 0x10, 1, TAKES),
        // Passes on what it assigned its parameter, not what its callers hand it.
        function(
            "void",
            0x20,
            1,
            "p0 = func_000040(p0); func_000050(p0); return;",
        ),
        function("VmValue", 0x40, 1, "return Native.DEMO.GET(p0);"),
        function("void", 0x50, 1, TAKES),
        function("void", 0x60, 1, TAKES),
        // Given an object of another type, and one of its own where it is given none.
        function("void", 0x70, 1, &or_made),
        // Copied into a variable that holds an object of its own where it is given none.
        function("void", 0x80, 1, &copied),
        function("void", 0x100, 0, &caller.join(" ")),
    ];
    let mut project = parts_of(&[listing(1, &functions)]);
    project.types.insert(invented(0xA2), TypeFacts::default());
    project.types.insert(invented(0xA3), TypeFacts::default());
    settle(&mut project);

    let object = Kind::Object(invented(0xA2).to_string());
    assert_eq!(param(&project, 0x60, 0), object);
    assert_ne!(param(&project, 0x10, 0), object);
    assert_ne!(param(&project, 0x50, 0), object);
    assert_ne!(param(&project, 0x70, 0), object);
    assert_ne!(param(&project, 0x80, 0), object);
}

#[test]
fn a_parameter_past_one_whose_address_is_taken_is_not_what_its_callers_handed() {
    let functions = [
        function("void", 0x10, 1, "return;"),
        function(
            "void",
            0x20,
            2,
            "Native.DEMO.USE(Vm.Address(parameters, 0)); func_000010(p1); return;",
        ),
        function("void", 0x30, 0, "func_000020(1, 2); return;"),
    ];
    let project = project_of(&[listing(1, &functions)]);
    let cells = |at: u32| project.widened.get(&key(at)).cloned().unwrap_or_default();
    assert_eq!(cells(0x20), BTreeSet::from([0, 1]));
    assert!(cells(0x10).is_empty());
}

#[test]
fn a_slot_or_a_native_code_no_part_read_calls_is_read_as_anything_there() {
    let tested = "if (((as_u32(Virtual.type_00000001000000C1.Method_3(p0, p1)) != 0))) { Native.DEMO.USE(1); } return;";
    let asks = "if (((as_u32(Native.DEMO.ASK(p0)) != 0))) { Native.DEMO.USE(1); } return;";
    let line = |calls: Option<(BTreeSet<u32>, BTreeSet<u64>)>| {
        let functions = [
            function("VmValue", 0x10, 2, FLAG),
            function("void", 0x30, 2, tested),
            function("void", 0x40, 2, asks),
        ];
        let mut project = parts_of(&[listing(1, &functions)]);
        project.types.insert(invented(0xC1), fills(None, 0x10));
        if let Some(calls) = calls {
            unseen_calls(&mut project, Some(calls));
        }
        settle(&mut project);
        project
    };
    let read = line(None);
    assert_eq!(result(&read, 0x10), Kind::Bool);
    assert!(read.native_truths.contains(&5), "{:?}", read.native_truths);
    // A call through slot 3 and a call of the native, in code that did not lift.
    let unread = line(Some((BTreeSet::from([3]), BTreeSet::from([5]))));
    assert_eq!(result(&unread, 0x10), Kind::Unknown);
    assert!(!unread.native_truths.contains(&5));
    // Code whose instructions were not read may call anything.
    let mut blind = parts_of(&[listing(
        1,
        &[
            function("VmValue", 0x10, 2, FLAG),
            function("void", 0x30, 2, tested),
            function("void", 0x40, 2, asks),
        ],
    )]);
    blind.types.insert(invented(0xC1), fills(None, 0x10));
    unseen(&mut blind, 2, &[], None);
    settle(&mut blind);
    assert_eq!(result(&blind, 0x10), Kind::Unknown);
    assert!(blind.native_truths.is_empty());
}

#[test]
fn what_a_function_whose_signature_is_not_kept_calls_is_read_as_anything() {
    let tests = "if (((as_u32(func_000010(p0, p1)) == 0))) { return; } if (((as_u32(Native.DEMO.ASK(p0)) != 0))) { return; } return;";
    let reads = "Native.DEMO.USE(((as_i32(func_000010(p0, p1)) + as_i32(1)))); Native.DEMO.USE(Native.DEMO.ASK(p0));";
    let with = |returns: &str| {
        let functions = [
            function("VmValue", 0x10, 2, FLAG),
            function("void", 0x30, 2, tests),
            function("VmValues", 0x40, 2, &format!("{reads} {returns}")),
        ];
        project_of(&[listing(1, &functions)])
    };
    // Its returns state its cells: what it reads is counted.
    let counted = with("return new VmValues(1, 2);");
    assert_eq!(result(&counted, 0x10), Kind::I32);
    assert!(!counted.native_truths.contains(&5));
    // They state two counts, so it keeps no signature, and no read of it is counted.
    let lost = with(
        "if (((as_u32(p0) == 0))) { return new VmValues(1, 2); } return new VmValues(1, 2, 3);",
    );
    assert!(!lost.signatures.contains_key(&key(0x40)));
    assert_eq!(result(&lost, 0x10), Kind::Unknown);
    assert!(!lost.native_truths.contains(&5));
}

#[test]
fn multi_cell_returns_infer_result_kind_and_propagate_through_calls_and_slots() {
    use crate::gta6::script::cfg::{Block, Cfg, Function, Terminator};
    use crate::gta6::script::ir::{Callee, Const, Expr, Head, Returns, Stmt, Var, VarInfo, Width};
    use crate::gta6::script::project::{FieldFacts, Project, TypeFacts};

    let kvp_ty = invented(0xE1);
    let base_enum = invented(0xE2);
    let derived_enum = invented(0xE3);
    let kvp_kind = Kind::Value {
        ty: kvp_ty.to_string(),
        cells: 2,
    };

    let make_fn = |at: u32, params: u32, blocks: Vec<Block>| Function {
        head: Head {
            value_types: Default::default(),
            program: 1,
            at,
            name: format!("func_{at:06X}"),
            returns: Returns::Cells,
            params,
            locals: 4,
            vars: BTreeMap::new(),
            incomplete: None,
        },
        cfg: Cfg { blocks },
    };

    // 0x10: returns Vector3 (2 cells).
    let f_vec = make_fn(
        0x10,
        0,
        vec![Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::Vector3(Box::new([
                Expr::Const(Const::f32(1.0)),
                Expr::Const(Const::f32(2.0)),
                Expr::Const(Const::f32(3.0)),
            ])))),
        }],
    );

    // 0x20: returns GuidEmpty on one path and ZeroSlots(2) on another -> Kind::Handle.
    let f_handle = make_fn(
        0x20,
        1,
        vec![
            Block {
                at: None,
                stmts: Vec::new(),
                term: Terminator::Branch {
                    cond: Expr::Var(Var::Param(0)),
                    then: 1,
                    els: 2,
                },
            },
            Block {
                at: None,
                stmts: Vec::new(),
                term: Terminator::Return(Some(Expr::GuidEmpty)),
            },
            Block {
                at: None,
                stmts: Vec::new(),
                term: Terminator::Return(Some(Expr::ZeroSlots(2))),
            },
        ],
    );

    // 0x30: forwards 0x20's multi-cell return through an aggregate local -> inherits Kind::Handle.
    let mut f_forward = make_fn(
        0x30,
        1,
        vec![Block {
            at: None,
            stmts: vec![Stmt::Assign {
                target: Var::Local(0),
                value: Expr::Call {
                    callee: Callee::Local {
                        at: 0x20,
                        name: "func_000020".to_owned(),
                    },
                    args: vec![Expr::Var(Var::Param(0))],
                    returns: Some(2),
                },
            }],
            term: Terminator::Return(Some(Expr::Var(Var::Local(0)))),
        }],
    );
    let mut agg_var = VarInfo::new(Width::Cells);
    agg_var.kind = Kind::Aggregate(2);
    f_forward.head.vars.insert(Var::Local(0), agg_var);

    // 0x38: directly forwards 0x20 with unspecified call return count (wide + live).
    let f_direct_forward = make_fn(
        0x38,
        1,
        vec![Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::Call {
                callee: Callee::Local {
                    at: 0x20,
                    name: "func_000020".to_owned(),
                },
                args: vec![Expr::Var(Var::Param(0))],
                returns: None,
            })),
        }],
    );

    // 0x40: returns LoadBytes(&local_0, 0, 16) where local_0 is Kind::Value { kvp, cells: 2 }.
    let mut f_struct = make_fn(
        0x40,
        0,
        vec![Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::LoadBytes {
                addr: Box::new(Expr::AddrOf {
                    var: Var::Local(0),
                    cell: 0,
                }),
                offset: 0,
                bytes: 16,
            })),
        }],
    );
    let mut kvp_var = VarInfo::new(Width::Cells);
    kvp_var.kind = kvp_kind.clone();
    f_struct.head.vars.insert(Var::Local(0), kvp_var);

    // 0x50 (base stub) and 0x60 (derived `get_Current`) share virtual slot 4:
    // base returns ZeroSlots(2), derived loads the 16-byte KVP field at offset 0x10 of `this`.
    let f_base_cur = make_fn(
        0x50,
        1,
        vec![Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::ZeroSlots(2))),
        }],
    );
    let f_derived_cur = make_fn(
        0x60,
        1,
        vec![Block {
            at: None,
            stmts: Vec::new(),
            term: Terminator::Return(Some(Expr::LoadBytes {
                addr: Box::new(Expr::Var(Var::Param(0))),
                offset: 0x10,
                bytes: 16,
            })),
        }],
    );

    // 0x70: conflicting Vector3 vs GuidEmpty -> stays Kind::Unknown.
    let f_conflict = make_fn(
        0x70,
        1,
        vec![
            Block {
                at: None,
                stmts: Vec::new(),
                term: Terminator::Branch {
                    cond: Expr::Var(Var::Param(0)),
                    then: 1,
                    els: 2,
                },
            },
            Block {
                at: None,
                stmts: Vec::new(),
                term: Terminator::Return(Some(Expr::Vector3(Box::new([
                    Expr::Const(Const::f32(0.0)),
                    Expr::Const(Const::f32(0.0)),
                    Expr::Const(Const::f32(0.0)),
                ])))),
            },
            Block {
                at: None,
                stmts: Vec::new(),
                term: Terminator::Return(Some(Expr::GuidEmpty)),
            },
        ],
    );

    let mut project = Project::default();
    project.types.insert(
        base_enum,
        TypeFacts {
            base: None,
            slots: BTreeMap::from([(4, key(0x50))]),
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        derived_enum,
        TypeFacts {
            base: Some(base_enum),
            byte_size: 32,
            flags: 0x04,
            slots: BTreeMap::from([(4, key(0x60))]),
            ..TypeFacts::default()
        },
    );
    project.fields.insert(
        derived_enum,
        vec![FieldFacts {
            offset: 0x10,
            bytes: 16,
            kind: kvp_kind.clone(),
        }],
    );

    for f in [
        &f_vec,
        &f_handle,
        &f_forward,
        &f_direct_forward,
        &f_struct,
        &f_base_cur,
        &f_derived_cur,
        &f_conflict,
    ] {
        of_function(&mut project, f);
    }
    settle(&mut project);

    assert_eq!(result(&project, 0x10), Kind::Vector);
    assert_eq!(result(&project, 0x20), Kind::Handle);
    assert_eq!(result(&project, 0x30), Kind::Handle);
    assert_eq!(result(&project, 0x38), Kind::Handle);
    assert_eq!(result(&project, 0x40), kvp_kind);
    assert_eq!(result(&project, 0x50), kvp_kind);
    assert_eq!(result(&project, 0x60), kvp_kind);
    assert_eq!(result(&project, 0x70), Kind::Unknown);
    assert_eq!(project.slot_result(base_enum, 4), Some(&kvp_kind));
    assert_eq!(project.slot_result(derived_enum, 4), Some(&kvp_kind));
}

#[test]
fn overridden_unifies_agreed_numeric_slot_parameters_and_leaves_conflicts_unknown() {
    let functions = [
        // Slot family 1: empty base stub + override reading p1 as `int`.
        function("void", 0x10, 2, "return;"),
        function(
            "void",
            0x20,
            2,
            "if (((as_i32(p1) < as_i32(5)))) { Native.DEMO.USE(1); } return;",
        ),
        // Slot family 2: empty base stub + override reading p1 as `uint`.
        function("void", 0x30, 2, "return;"),
        function(
            "void",
            0x40,
            2,
            "if (((as_u32(p1) < as_u32(5)))) { Native.DEMO.USE(1); } return;",
        ),
        // Slot family 3: empty base stub + two overrides disagreeing (`int` vs `uint`).
        function("void", 0x50, 2, "return;"),
        function(
            "void",
            0x60,
            2,
            "if (((as_i32(p1) < as_i32(5)))) { Native.DEMO.USE(1); } return;",
        ),
        function(
            "void",
            0x70,
            2,
            "if (((as_u32(p1) < as_u32(5)))) { Native.DEMO.USE(1); } return;",
        ),
    ];
    let mut project = parts_of(&[listing(1, &functions)]);
    project.types.insert(invented(0xF1), fills(None, 0x10));
    project
        .types
        .insert(invented(0xF2), fills(Some(invented(0xF1)), 0x20));
    project.types.insert(invented(0xF3), fills(None, 0x30));
    project
        .types
        .insert(invented(0xF4), fills(Some(invented(0xF3)), 0x40));
    project.types.insert(invented(0xF5), fills(None, 0x50));
    project
        .types
        .insert(invented(0xF6), fills(Some(invented(0xF5)), 0x60));
    project
        .types
        .insert(invented(0xF7), fills(Some(invented(0xF5)), 0x70));
    settle(&mut project);

    // Agreed `int` propagates to the empty base stub.
    assert_eq!(param(&project, 0x10, 1), Kind::I32);
    assert_eq!(param(&project, 0x20, 1), Kind::I32);
    // Agreed `uint` propagates to the empty base stub.
    assert_eq!(param(&project, 0x30, 1), Kind::U32);
    assert_eq!(param(&project, 0x40, 1), Kind::U32);
    // Disagreement (`int` vs `uint`) leaves the base stub `Unknown` and each override intact.
    assert_eq!(param(&project, 0x50, 1), Kind::Unknown);
    assert_eq!(param(&project, 0x60, 1), Kind::I32);
    assert_eq!(param(&project, 0x70, 1), Kind::U32);
}
