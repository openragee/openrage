use super::*;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::{Names, Options, Project};

// ---- what the tests build with ------------------------------------------------------------

/// A listing of one function of one parameter, written by hand, around the runtime methods a state machine calls.
// The methods carry names no runtime has: the pass must know them by where they stand.
const FRAME: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000100)]
    public static void func_000100(VmValue arg0) // 0x000100
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[8];
        BODY
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Builtins
    {
        public static class Demo
        {
            public static class Task
            {
                public static VmValue Done(VmValue p0) => Vm.Builtin(7, 1, 1, p0)[0];
                public static VmValue Finished() => Vm.Builtin(7, 2, 1)[0];
                public static void Finish(VmValue p0) => Vm.Builtin(7, 3, 0, p0);
                public static void Wait(VmValue p0, VmValue p1, VmValue p2, VmValue p3, VmValue p4) => Vm.Builtin(7, 4, 0, p0, p1, p2, p3, p4);
            }
        }
    }
    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
        }
    }
}
"#;

/// A step function of one await: the dispatch, the awaiter taken and tested.
const HEAD: &str = "
        local_0 = load_i32(p0, 0x0);
        local_1 = load_u64(p0, 0x18);
        if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000110; }
        label_000110: ;
        local_2 = Native.DEMO.GET(local_1);
        if (((as_u32(Builtins.Demo.Task.Done(local_2)) != 0))) { goto label_0001A0; } else { goto label_000120; }
        label_000120: ;";

/// The suspend path with the first suspension made in line.
const IN_LINE: &str = "
        local_0 = 0;
        store_i32(p0, 0x0, 0);
        store_ref(p0, 0x20, local_2);
        local_4 = byte_offset(p0, 0x8);
        if (((as_u64(load_u64(local_4, 0x8)) != 0))) { goto label_000160; } else { goto label_000140; }
        label_000140: ;
        store_ref(local_4, 0x8, Vm.NewObject(new VmType(\"made_task\")));
        local_5 = Vm.TypedIntrinsic(\"box_at\", new VmType(\"type_0123456789ABCDEF\", 40, 77U, 0x00100006U), p0);
        store_ref(byte_offset(byte_offset(local_5, 8), 0x8), 0x0, local_5);
        store_ref(local_4, 0x0, local_5);
        goto label_000160;
        label_000160: ;
        Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);
        return;";

/// The suspend path that hands control back through a function of the scripts.
const THROUGH: &str = "
        local_0 = 0;
        store_i32(p0, 0x0, 0);
        store_ref(p0, 0x20, local_2);
        func_000300(byte_offset(p0, 0x8), Vm.Address(locals, 2), p0);
        return;";

/// The resume point, what follows the await, and the end of a machine with no result.
const REST: &str = "
        label_000180: ;
        local_2 = load_u64(p0, 0x20);
        zero_bytes(byte_offset(p0, 0x20), 8);
        local_0 = (-1);
        store_i32(p0, 0x0, (-1));
        goto label_0001A0;
        label_0001A0: ;
        Native.DEMO.USE(local_2);
        store_i32(p0, 0x0, (-2));
        store_ref(p0, 0x20, 0);
        if (((as_u64(load_u64(byte_offset(p0, 0x8), 0x8)) != 0))) { goto label_0001E0; } else { goto label_0001C0; }
        label_0001C0: ;
        store_ref(byte_offset(p0, 0x8), 0x8, Builtins.Demo.Task.Finished());
        return;
        label_0001E0: ;
        Builtins.Demo.Task.Finish(load_u64(byte_offset(p0, 0x8), 0x8));
        return;";

fn in_line() -> String {
    [HEAD, IN_LINE, REST].concat()
}

/// The blocks of the function that holds `body`, as the reader and the lowering leave them.
fn step(body: &str) -> cfg::Function {
    let text = FRAME.replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let read = listing.functions().next().expect("a function");
    cfg::lower(read.expect("the function reads")).expect("the function lowers")
}

/// `untangle` over the function that holds `body`: the blocks before, the blocks after, and what was taken out.
fn untangled(body: &str) -> (cfg::Function, cfg::Function, Option<Machine>) {
    let read = step(body);
    let mut f = read.clone();
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let machine = untangle(&mut f, &cx, &mut Stats::default());
    (read, f, machine)
}

/// The body once `run` has put the pieces back, with nothing between but the blocks written in their order, and the blocks that body lowers to.
fn put_back(f: cfg::Function, machine: Machine) -> (tree::Function, cfg::Function) {
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let mut flat = cfg::flat(f);
    run(&mut flat, machine, &cx, &mut Stats::default());
    let back = cfg::lower(flat.clone()).expect("the body lowers");
    (flat, back)
}

/// Whether two graphs of blocks are one: the same statements and the same tests along every path from the entry.
fn same(a: &Cfg, b: &Cfg) -> bool {
    let shape = |term: &Terminator| {
        let mut term = term.clone();
        term.retarget(|_| ENTRY);
        term
    };
    let mut paired: BTreeMap<BlockId, BlockId> = BTreeMap::new();
    let mut work = vec![(ENTRY, ENTRY)];
    while let Some((x, y)) = work.pop() {
        match paired.insert(x, y) {
            Some(was) if was == y => continue,
            Some(_) => return false,
            None => {}
        }
        let (one, two) = (&a.blocks[x], &b.blocks[y]);
        let (next, other) = (one.term.successors(), two.term.successors());
        if one.stmts != two.stmts
            || shape(&one.term) != shape(&two.term)
            || next.len() != other.len()
        {
            return false;
        }
        work.extend(next.into_iter().zip(other));
    }
    paired.len() == a.blocks.len() && a.blocks.len() == b.blocks.len()
}

/// The awaits a body holds at its top.
fn awaits(body: &[tree::Stmt]) -> usize {
    let awaited = |stmt: &&tree::Stmt| match stmt {
        tree::Stmt::Sugar(sugar) => matches!(&**sugar, Sugar::Await { .. }),
        _ => false,
    };
    body.iter().filter(awaited).count()
}

/// What each await of a body holds as the statements that take its awaiter, as they print for a failure.
fn takings(body: &[tree::Stmt]) -> Vec<String> {
    let mut found = Vec::new();
    tree::each_sugar(body, &mut |sugar| {
        if let Sugar::Await { before, .. } = sugar {
            found.push(format!("{before:?}"));
        }
    });
    found
}

/// The `goto` statements the readable form writes: those a source construct holds are not written.
fn written_gotos(body: &[tree::Stmt]) -> usize {
    body.iter()
        .map(|stmt| match stmt {
            tree::Stmt::Goto(_) => 1,
            tree::Stmt::If { then, els, .. } => written_gotos(then) + written_gotos(els),
            tree::Stmt::While { body, .. }
            | tree::Stmt::DoWhile { body, .. }
            | tree::Stmt::For { body, .. } => written_gotos(body),
            tree::Stmt::Switch { cases, .. } => {
                cases.iter().map(|case| written_gotos(&case.body)).sum()
            }
            _ => 0,
        })
        .sum()
}

/// Asserts that the function that holds `body` is left as it was read.
fn left(body: &str) {
    let (read, f, machine) = untangled(body);
    assert!(machine.is_none(), "taken apart:\n{body}");
    assert_eq!(f, read, "the blocks changed:\n{body}");
}

// ---- a machine that is proved ---------------------------------------------------------------

#[test]
fn a_machine_is_taken_apart_and_runs_as_it_did_once_put_back() {
    let (read, f, machine) = untangled(&in_line());
    let machine = machine.expect("the machine is proved");
    // What is left: the entry, the block that awaits and what follows the await.
    assert_eq!(f.cfg.blocks.len(), 3, "{:#?}", f.cfg);
    // Taken out: the read of the state, the dispatch, the await and the end.
    assert_eq!(machine.pieces.len(), 4);

    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    assert_eq!(written_gotos(&flat.body), 0, "{:#?}", flat.body);
    // Written back, the pieces are the step function's own blocks.
    assert!(same(&read.cfg, &back.cfg), "{:#?}", back.cfg);
}

// ---- machines that are left -----------------------------------------------------------------

#[test]
fn the_machines_address_handed_on_leaves_the_machine() {
    left(&in_line().replace("Native.DEMO.USE(local_2);", "Native.DEMO.USE(p0);"));
    // Through a copy of it too.
    let copied = "local_6 = p0; Native.DEMO.USE(local_6);";
    left(&in_line().replace("Native.DEMO.USE(local_2);", copied));
}

#[test]
fn a_resume_point_reached_from_elsewhere_leaves_the_machine() {
    let entered = "local_2 = Native.DEMO.GET(local_1);
        if (((as_u32(local_2) == 0))) { goto label_000180; } else { goto label_000118; }
        label_000118: ;";
    left(&in_line().replace("local_2 = Native.DEMO.GET(local_1);", entered));
}

#[test]
fn a_frame_variable_set_before_an_await_and_read_after_it_leaves_the_machine() {
    let taken = "local_2 = Native.DEMO.GET(local_1);";
    let before = "local_3 = Native.DEMO.GET(9); local_2 = Native.DEMO.GET(local_1);";
    let used = "Native.DEMO.USE(local_2);";
    // ⚠ A resumed call has a new frame: `local_3` is zero there, and the one body would hold it.
    let after = "Native.DEMO.USE(local_2); Native.DEMO.USE(local_3);";
    left(&in_line().replace(taken, before).replace(used, after));
    // What the entry read is read again at a resumed call, unless something else sets it too.
    let again = "Native.DEMO.USE(local_2); Native.DEMO.USE(local_1);";
    let (.., machine) = untangled(&in_line().replace(used, again));
    assert!(machine.is_some());
    let reset = "local_1 = 5; local_2 = Native.DEMO.GET(local_1);";
    left(&in_line().replace(taken, reset).replace(used, again));
    // Set again after the await before it is read, it crosses no await.
    let set = "local_3 = Native.DEMO.GET(8); Native.DEMO.USE(local_2); Native.DEMO.USE(local_3);";
    let (.., machine) = untangled(&in_line().replace(taken, before).replace(used, set));
    assert!(machine.is_some());
    // ⚠ What is written through its address before the await is no more held after it than what is assigned.
    let stored = "store_i32(Vm.Address(locals, 3), 0x0, 9); local_2 = Native.DEMO.GET(local_1);";
    left(&in_line().replace(taken, stored).replace(used, after));
    // Written through its address only after the await, a variable holds nothing across it.
    let later = "store_i32(Vm.Address(locals, 3), 0x0, 9); Native.DEMO.USE(local_2); Native.DEMO.USE(local_3);";
    let (.., machine) = untangled(&in_line().replace(used, later));
    assert!(machine.is_some());
    // ⚠ Its address handed on before the await, whatever took it may have written it.
    let handed = "Native.DEMO.USE(Vm.Address(locals, 3)); local_2 = Native.DEMO.GET(local_1);";
    left(&in_line().replace(taken, handed).replace(used, after));
    // Cleared after the await, a variable is what a new frame holds, whatever was written before.
    let cleared =
        "zero_bytes(Vm.Address(locals, 3), 8); Native.DEMO.USE(local_2); Native.DEMO.USE(local_3);";
    let (.., machine) = untangled(&in_line().replace(taken, stored).replace(used, cleared));
    assert!(machine.is_some());
    // ⚠ The awaiter is the variable the suspend path kept: another one it is taken back into is not.
    let other = in_line()
        .replace(
            "local_2 = load_u64(p0, 0x20);",
            "local_6 = load_u64(p0, 0x20);",
        )
        .replace(used, "Native.DEMO.USE(local_6);");
    left(&other);
}

// ---- what an await and an end hand on ----------------------------------------------------------

/// The statements a body states at its top, outside every source construct, as they print for a failure.
fn stated(body: &[tree::Stmt]) -> String {
    let simples: Vec<&Stmt> = body
        .iter()
        .filter_map(|stmt| match stmt {
            tree::Stmt::Simple(simple) => Some(simple),
            _ => None,
        })
        .collect();
    format!("{simples:?}")
}

/// The body of the function that holds `body`, its machine proved and put back.
fn rebuilt(body: &str) -> (cfg::Function, tree::Function, cfg::Function) {
    let (read, f, machine) = untangled(body);
    let (flat, back) = put_back(f, machine.expect("the machine is proved"));
    (read, flat, back)
}

// ---- a kick-off --------------------------------------------------------------------------------

/// A listing of one function of two parameters that hands back a cell: the form of a kick-off.
const KICK: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000200)]
    public static VmValue func_000200(VmValue arg0, VmValue arg1) // 0x000200
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[16];
        BODY
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Builtins
    {
        public static class Demo
        {
            public static class Task
            {
                public static VmValue Done(VmValue p0) => Vm.Builtin(7, 1, 1, p0)[0];
                public static VmValue Finished() => Vm.Builtin(7, 2, 1)[0];
                public static void Finish(VmValue p0) => Vm.Builtin(7, 3, 0, p0);
            }
        }
    }
    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
        }
    }
}
"#;

/// A kick-off that runs its step function's code in line: the machine in `local_0`, its address in `local_7`.
const IN_PLACE: &str = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p0);
        store_i32(Vm.Address(locals, 0), 0x20, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        local_7 = Vm.Address(locals, 0);
        local_8 = load_i32(local_7, 0x0);
        local_9 = load_u64(local_7, 0x18);
        if (((as_u32(local_8) == 0))) { goto label_000280; } else { goto label_000210; }
        label_000210: ;
        local_10 = Native.DEMO.GET(local_9);
        if (((as_u32(Builtins.Demo.Task.Done(local_10)) != 0))) { goto label_0002A0; } else { goto label_000220; }
        label_000220: ;
        local_8 = 0;
        store_i32(local_7, 0x0, 0);
        store_ref(local_7, 0x28, local_10);
        func_000300(byte_offset(local_7, 0x8), Vm.Address(locals, 10), local_7);
        goto label_0002F0;
        label_000280: ;
        local_10 = load_u64(local_7, 0x28);
        zero_bytes(byte_offset(local_7, 0x28), 8);
        local_8 = (-1);
        store_i32(local_7, 0x0, (-1));
        goto label_0002A0;
        label_0002A0: ;
        Native.DEMO.USE(local_10);
        store_i32(local_7, 0x0, (-2));
        if (((as_u64(load_u64(byte_offset(local_7, 0x8), 0x8)) != 0))) { goto label_0002E0; } else { goto label_0002C0; }
        label_0002C0: ;
        store_ref(byte_offset(local_7, 0x8), 0x8, Builtins.Demo.Task.Finished());
        goto label_0002F0;
        label_0002E0: ;
        Builtins.Demo.Task.Finish(load_u64(byte_offset(local_7, 0x8), 0x8));
        goto label_0002F0;
        label_0002F0: ;
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";

/// The blocks of the kick-off that holds `body`.
fn kick_off(body: &str) -> cfg::Function {
    let text = KICK.replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let read = listing.functions().next().expect("a function");
    cfg::lower(read.expect("the function reads")).expect("the function lowers")
}

/// `untangle` over the kick-off that holds `body`: the blocks before, the blocks after, and what was taken out.
fn kicked(body: &str) -> (cfg::Function, cfg::Function, Option<Machine>) {
    let read = kick_off(body);
    let mut f = read.clone();
    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let machine = untangle(&mut f, &cx, &mut Stats::default());
    (read, f, machine)
}

/// Asserts that the kick-off that holds `body` is left as it was read.
fn left_kicked(body: &str) {
    let (read, f, machine) = kicked(body);
    assert!(machine.is_none(), "taken apart:\n{body}");
    assert_eq!(f, read, "the blocks changed:\n{body}");
}

#[test]
fn a_kick_off_whose_start_does_more_than_make_the_machine_is_left() {
    let kept = "local_7 = Vm.Address(locals, 0);";
    // ⚠ A call before the machine runs would go out of sight with what makes the machine.
    let called = "Native.DEMO.USE(p1); local_7 = Vm.Address(locals, 0);";
    left_kicked(&IN_PLACE.replace(kept, called));
    // A field filled from anything but a parameter is no parameter of the method.
    let filled = "store_ref(Vm.Address(locals, 0), 0x18, p0);";
    let other = "store_ref(Vm.Address(locals, 0), 0x18, local_11);";
    left_kicked(&IN_PLACE.replace(filled, other));
    // The state must start as running, once.
    let runs = "store_i32(Vm.Address(locals, 0), 0x0, (-1));";
    left_kicked(&IN_PLACE.replace(runs, ""));
    left_kicked(&IN_PLACE.replace(runs, "store_i32(Vm.Address(locals, 0), 0x0, 0);"));
    // ⚠ The variable that holds the machine's address is written as the address: given another value later, it would not be that.
    let used = "Native.DEMO.USE(local_10);";
    let again = "Native.DEMO.USE(local_10); local_7 = Vm.Address(locals, 0);";
    left_kicked(&IN_PLACE.replace(used, again));
    // So would it not be once a clear of an earlier local has run over it.
    let cleared = "Native.DEMO.USE(local_10); zero_bytes(Vm.Address(locals, 6), 16);";
    left_kicked(&IN_PLACE.replace(used, cleared));
    // ⚠ A variable a hidden statement set may not be read where its value cannot be seen.
    let also =
        "local_6 = byte_offset(Vm.Address(locals, 0), 0x8); local_7 = Vm.Address(locals, 0);";
    let (.., machine) = kicked(&IN_PLACE.replace(kept, also));
    assert!(machine.is_some());
    let read = "Native.DEMO.USE(local_10); Native.DEMO.USE(local_6);";
    left_kicked(&IN_PLACE.replace(kept, also).replace(used, read));
    // A way out that hands back anything but the builder's task is no kick-off's.
    let task = "return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";
    left_kicked(&IN_PLACE.replace(task, "return load_u64(Vm.Address(locals, 0), 0x18);"));
}

// ---- a kick-off as the passes leave it ------------------------------------------------------

/// One program of three functions: the step function of `FRAME`, a function of two parameters, and a kick-off.
const PROGRAM: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000100)]
    public static void func_000100(VmValue arg0) // 0x000100
    {
        VmValue[] parameters = new VmValue[] { arg0 };
        VmValue[] locals = new VmValue[8];
        STEP
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000600)]
    public static void func_000600(VmValue arg0, VmValue arg1) // 0x000600
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[0];
        START
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    [VmFunction(0x000700)]
    public static VmValue func_000700(VmValue arg0, VmValue arg1) // 0x000700
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[16];
        KICK
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Builtins
    {
        public static class Demo
        {
            public static class Task
            {
                public static VmValue Done(VmValue p0) => Vm.Builtin(7, 1, 1, p0)[0];
                public static VmValue Finished() => Vm.Builtin(7, 2, 1)[0];
                public static void Finish(VmValue p0) => Vm.Builtin(7, 3, 0, p0);
                public static void Wait(VmValue p0, VmValue p1, VmValue p2, VmValue p3, VmValue p4) => Vm.Builtin(7, 4, 0, p0, p1, p2, p3, p4);
            }
        }
    }
    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
        }
    }
}
"#;

/// A kick-off that hands its step function the address of its machine in place, as the passes leave it where no variable is left to hold it.
const HANDS: &str = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        func_000100(Vm.Address(locals, 0));
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";

/// A start function: it calls the step function with the machine's address, its second parameter, and does nothing else.
const STARTS: &str = "
        func_000100(p1);
        return;";

/// The call of the start function a kick-off makes in the place of its call of the step function: the builder's address, then the machine's.
const START_CALL: &str =
    "func_000600(byte_offset(Vm.Address(locals, 0), 0x8), Vm.Address(locals, 0));";

/// The functions of `PROGRAM` with `start` and `kick` for bodies, each through the passes `options` asks.
fn program(start: &str, kick: &str, options: Options) -> Vec<tree::Function> {
    let text = PROGRAM
        .replace("STEP", &in_line())
        .replace("START", start)
        .replace("KICK", kick);
    let listing = Listing::open(&text).expect("the listing opens");
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    let mut done = Vec::new();
    for read in listing.functions() {
        let read = read.expect("the function reads");
        let finished = crate::gta6::script::function_in(read, &cx, &mut Stats::default());
        done.push(finished.expect("the passes run"));
    }
    done
}

// ---- an await of the task made before it ---------------------------------------------------------

#[test]
fn an_await_takes_the_statement_that_makes_its_task_and_runs_as_it_did() {
    // The suspend path keeps the awaiter in the machine and hands it, or its address, to the
    // runtime: those are the compiler's own uses of it.
    for body in [in_line(), [HEAD, THROUGH, REST].concat()] {
        let (read, flat, back) = rebuilt(&body);
        assert!(!stated(&flat.body).contains("GET"), "{:#?}", flat.body);
        let taken = takings(&flat.body);
        assert_eq!(taken.len(), 1, "{taken:?}");
        assert!(taken[0].contains("GET"), "{taken:?}");
        assert!(same(&read.cfg, &back.cfg), "{:#?}", back.cfg);
    }
    // ⚠ A task the method reads again after the await is a variable of the method: it stays where it is made.
    let end = "store_i32(p0, 0x0, (-2));";
    let again = in_line().replace(end, "Native.DEMO.USE(local_2); store_i32(p0, 0x0, (-2));");
    let (read, flat, back) = rebuilt(&again);
    assert!(stated(&flat.body).contains("GET"), "{:#?}", flat.body);
    assert_eq!(takings(&flat.body), ["[]"]);
    assert!(same(&read.cfg, &back.cfg), "{:#?}", back.cfg);
}

// ---- a machine read into its kick-off is not written --------------------------------------------

#[test]
fn a_state_machine_whose_step_function_is_read_into_its_kick_off_is_not_written() {
    use crate::gta6::script::class::{Class, ClassKind, Method, Role, Unit};
    use crate::gta6::script::ir::TypeKey;

    let names = Names::default();
    let options = Options::baseline().with(Pass::Await);
    let cx = Context::new(&names, Project::empty(), options);
    let done = program(STARTS, HANDS, options);
    let (functions, steps) = joined_steps(done.clone(), &cx);
    assert_eq!(steps, BTreeSet::from([0x100]));
    assert_eq!(functions, joined(done.clone(), &cx));

    let method = |function: tree::Function, role: Role| Method {
        function,
        role,
        is_static: false,
        is_async: false,
        slot: Some(1),
        overrides: false,
    };
    // What the compiler writes beside the step function: the builder handed the machine.
    let mut handing = done[1].clone();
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
    let machine = |kind: ClassKind, other: tree::Function| Class {
        key: TypeKey(0x0123_4567_89AB_CDEF),
        kind,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![
            method(functions[0].clone(), Role::Step),
            method(other, Role::Method),
        ],
        nested: Vec::new(),
    };
    let unit = |classes: Vec<Class>, free: Vec<tree::Function>| {
        let mut unit = Unit::flat(1, Vec::new(), free);
        unit.classes = classes;
        unit
    };
    let kick = || vec![functions[2].clone()];

    let mut written = unit(
        vec![machine(ClassKind::StateMachine, handing.clone())],
        kick(),
    );
    assert_eq!(hide_machines(&mut written, &steps), 1);
    assert!(written.classes.is_empty());
    assert_eq!(written.functions.len(), 1);
    // Nested in the class whose method it is, it goes from there.
    let mut outer = machine(ClassKind::Class, handing.clone());
    outer.methods.clear();
    outer
        .nested
        .push(machine(ClassKind::StateMachine, handing.clone()));
    let mut written = unit(vec![outer], kick());
    assert_eq!(hide_machines(&mut written, &steps), 1);
    assert_eq!(written.classes.len(), 1);
    assert!(written.classes[0].nested.is_empty());

    // Kept: where a function of the program names the step function, here one that does more than start it.
    let mut free = kick();
    let mut calling = functions[1].clone();
    calling
        .body
        .insert(0, tree::Stmt::Simple(Stmt::Eval(Expr::Var(Var::Param(0)))));
    free.push(calling);
    let held = unit(
        vec![machine(ClassKind::StateMachine, handing.clone())],
        free,
    );
    let mut written = held.clone();
    assert_eq!(hide_machines(&mut written, &steps), 0);
    assert_eq!(written, held);
    // Where no step function was read into its kick-off.
    let held = unit(
        vec![machine(ClassKind::StateMachine, handing.clone())],
        kick(),
    );
    let mut written = held.clone();
    assert_eq!(hide_machines(&mut written, &BTreeSet::new()), 0);
    assert_eq!(written, held);
    // ⚠ Where another method holds more than the compiler writes: it would be written nowhere.
    let mut more = handing.clone();
    more.body
        .insert(0, tree::Stmt::Simple(Stmt::Eval(Expr::Var(Var::Param(1)))));
    let held = unit(vec![machine(ClassKind::StateMachine, more)], kick());
    let mut written = held.clone();
    assert_eq!(hide_machines(&mut written, &steps), 0);
    assert_eq!(written, held);
    // ⚠ Where a class is nested in the machine: a lambda's body would be written nowhere.
    let mut holding = machine(ClassKind::StateMachine, handing.clone());
    holding
        .nested
        .push(machine(ClassKind::Closure, handing.clone()));
    let held = unit(vec![holding], kick());
    let mut written = held.clone();
    assert_eq!(hide_machines(&mut written, &steps), 0);
    assert_eq!(written, held);
    // ⚠ Where a function written outside the machine names its type: it would be declared nowhere.
    let mut naming = kick();
    let typed = crate::gta6::script::ir::VarInfo {
        width: crate::gta6::script::ir::Width::Cell,
        kind: crate::gta6::script::ir::Kind::Object(TypeKey(0x0123_4567_89AB_CDEF).to_string()),
        name: None,
        single: false,
    };
    naming[0].head.vars.insert(Var::Local(0), typed);
    naming[0]
        .body
        .insert(0, tree::Stmt::Simple(Stmt::Eval(Expr::Var(Var::Local(0)))));
    let held = unit(
        vec![machine(ClassKind::StateMachine, handing.clone())],
        naming,
    );
    let mut written = held.clone();
    assert_eq!(hide_machines(&mut written, &steps), 0);
    assert_eq!(written, held);
    // Where the class is no state machine.
    let held = unit(vec![machine(ClassKind::Struct, handing)], kick());
    let mut written = held.clone();
    assert_eq!(hide_machines(&mut written, &steps), 0);
    assert_eq!(written, held);
}

#[path = "async_await_hide_tests.rs"]
mod hide;
