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
    untangled_with(
        body,
        8,
        Options::baseline()
            .with(Pass::Await)
            .with(Pass::AsyncLocals),
    )
}

/// [`untangled`] in a frame of `locals` cells, with the passes `options` asks.
fn untangled_with(
    body: &str,
    locals: usize,
    options: Options,
) -> (cfg::Function, cfg::Function, Option<Machine>) {
    let text = FRAME
        .replace("new VmValue[8]", &format!("new VmValue[{locals}]"))
        .replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let read = listing.functions().next().expect("a function");
    let read = cfg::lower(read.expect("the function reads")).expect("the function lowers");
    let mut f = read.clone();
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    let machine = untangle(&mut f, &cx, &mut Stats::default());
    (read, f, machine)
}

/// [`untangled`] with a project in which `func_000100` is a method of a machine whose type declares a field of eight bytes at each of `fields`.
fn untangled_in(body: &str, fields: &[u32], more: &[Pass]) -> Option<Machine> {
    use crate::gta6::script::class::Role;
    use crate::gta6::script::ir::TypeKey;
    use crate::gta6::script::project::{FieldFacts, Member};
    let mut project = Project::default();
    let owner = TypeKey(7);
    let member = Member {
        owner,
        role: Role::Method,
        is_static: false,
        slot: Some(0),
    };
    project.members.insert(FunctionKey::new(1, 0x100), member);
    let declared = (fields.iter())
        .map(|offset| FieldFacts {
            offset: *offset,
            bytes: 8,
            kind: Kind::Unknown,
        })
        .collect();
    project.fields.insert(owner, declared);
    let mut f = step(body);
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Await)
        .with(Pass::AsyncLocals);
    let options = more
        .iter()
        .fold(options, |options, pass| options.with(*pass));
    let cx = Context::new(&names, &project, options);
    untangle(&mut f, &cx, &mut Stats::default())
}

/// The body once `run` has put the pieces back, with nothing between but the blocks written in their order, and the blocks that body lowers to.
fn put_back(f: cfg::Function, machine: Machine) -> (tree::Function, cfg::Function) {
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Await)
        .with(Pass::AsyncLocals);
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
    // ⚠ The entry reads the field again at a resumed call: what the body writes there before the
    // await is what a resumed call reads, where the one body holds what was read first.
    let written = "store_u64(p0, 0x18, 9); local_2 = Native.DEMO.GET(local_1);";
    left(&in_line().replace(taken, written).replace(used, again));
    let handed = "Native.DEMO.USE(byte_offset(p0, 0x18)); local_2 = Native.DEMO.GET(local_1);";
    left(&in_line().replace(taken, handed).replace(used, again));
    // A field's address handed to a call reaches that field alone, where the machine's type declares it.
    let farther = in_line().replace(
        "local_1 = load_u64(p0, 0x18);",
        "local_1 = load_u64(p0, 0x28);",
    );
    let field = "Native.DEMO.USE(byte_offset(p0, 0x18)); local_2 = Native.DEMO.GET(local_1);";
    let by_field = farther.replace(taken, field).replace(used, again);
    assert!(untangled_in(&by_field, &[0x18, 0x20, 0x28], &[]).is_some());
    assert!(untangled_in(&by_field, &[], &[]).is_none());
    // A read through an address worked out from another writes nothing.
    let nested = "Native.DEMO.USE(load_u64(byte_offset(byte_offset(p0, 0x20), 0x8), 0x0)); local_2 = Native.DEMO.GET(local_1);";
    assert!(untangled_in(
        &farther.replace(taken, nested).replace(used, again),
        &[],
        &[]
    )
    .is_some());
    // Under `field-refs`, a field no type declares ends where the next the function reaches starts: the awaiter's at 0x20.
    assert!(untangled_in(&by_field, &[], &[Pass::FieldRefs]).is_some());
    // An address into the builder reaches the builder alone.
    let builder = "Native.DEMO.USE(byte_offset(p0, 0x8)); local_2 = Native.DEMO.GET(local_1);";
    let (.., machine) = untangled(&in_line().replace(taken, builder).replace(used, again));
    assert!(machine.is_some());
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
    // ⚠ A class nested in the machine holds a lambda's body: it stays written, where the machine stood.
    let mut holding = machine(ClassKind::StateMachine, handing.clone());
    let mut lambda = handing.clone();
    lambda.head.at = 0x640;
    let closure = Class {
        key: TypeKey(0x0FED_CBA9_8765_4321),
        kind: ClassKind::Closure,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: vec![method(lambda, Role::Lambda)],
        nested: Vec::new(),
    };
    holding.nested.push(closure.clone());
    let held = unit(vec![holding], kick());
    let mut written = held.clone();
    let nowhere = |_: u32| false;
    let unnamed = |_: TypeKey| false;
    assert_eq!(
        kick::hide_reached(&mut written, &steps, &nowhere, &unnamed, true),
        1
    );
    assert_eq!(written.classes, vec![closure]);
    // Without `async-locals` such a machine stays, the class in it.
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

/// A step whose entry's test of the state leads to a test of it again, after code a first call runs: an await in a block the entry may not jump into.
const AGAIN: &str = "
        local_0 = load_i32(p0, 0x0);
        local_1 = load_u64(p0, 0x18);
        if (((as_u32(local_0) == 0))) { goto label_000108; } else { goto label_000104; }
        label_000104: ;
        Native.DEMO.USE(local_1);
        goto label_000108;
        label_000108: ;
        if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000110; }
        label_000110: ;
        local_2 = Native.DEMO.GET(local_1);
        if (((as_u32(Builtins.Demo.Task.Done(local_2)) != 0))) { goto label_0001A0; } else { goto label_000120; }
        label_000120: ;";

#[test]
fn a_test_of_the_state_again_after_what_a_first_call_runs_leads_a_resumed_call_to_its_await() {
    let body = [AGAIN, IN_LINE, REST].concat();
    let (read, f, machine) = untangled(&body);
    let machine = machine.expect("the machine is proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    assert_eq!(written_gotos(&flat.body), 0, "{:#?}", flat.body);
    // What a first call runs before the second test stays in sight.
    assert!(stated(&flat.body).contains("USE"), "{:#?}", flat.body);
    // Written back, the step does what it did: a resumed call goes to its await, a first one runs on.
    let held = crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    );
    assert!(held.is_ok(), "{held:?}");
    // ⚠ A second test of another state is no way to the first one's await.
    let other = body.replacen(
        "if (((as_u32(local_0) == 0))) { goto label_000180; }",
        "if (((as_i32(local_0) == as_i32(1)))) { goto label_000180; }",
        1,
    );
    left(&other);
}

#[test]
fn a_suspend_path_that_goes_to_the_return_the_end_goes_to_is_one_too() {
    // The suspend path and the end both jump to one block that only returns.
    let suspend = IN_LINE.replace(
        "Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);\n        return;",
        "Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);\n        goto label_0001F0;",
    );
    let end = REST.replace(
        "Builtins.Demo.Task.Finish(load_u64(byte_offset(p0, 0x8), 0x8));\n        return;",
        "Builtins.Demo.Task.Finish(load_u64(byte_offset(p0, 0x8), 0x8));\n        goto label_0001F0;\n        label_0001F0: ;\n        return;",
    );
    assert_ne!(suspend, IN_LINE);
    assert_ne!(end, REST);
    let body = [HEAD, &suspend, &end].concat();
    let (read, f, machine) = untangled(&body);
    let machine = machine.expect("the machine is proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    let held = crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    );
    assert!(held.is_ok_and(|held| !held.skipped));
}

/// What follows the await with the guard of a cleanup a `finally` runs only where the machine is not suspending.
fn guarded_rest() -> String {
    let rest = REST.replace(
        "Native.DEMO.USE(local_2);\n        store_i32(p0, 0x0, (-2));",
        "Native.DEMO.USE(local_2);
        if (((as_i32(local_0) < as_i32(0)))) { goto label_0001B0; } else { goto label_0001B8; }
        label_0001B0: ;
        Native.DEMO.USE(local_1);
        goto label_0001B8;
        label_0001B8: ;
        store_i32(p0, 0x0, (-2));",
    );
    assert_ne!(rest, REST);
    rest
}

#[test]
fn a_test_of_the_state_the_one_body_takes_one_way_goes_out_of_sight_and_runs_as_it_did() {
    let body = [HEAD, IN_LINE, &guarded_rest()].concat();
    let (read, f, machine) = untangled(&body);
    let machine = machine.expect("the machine is proved");
    let hidden_label = machine.pieces.iter().any(|piece| {
        matches!(piece, tree::Stmt::Sugar(sugar)
            if matches!(&**sugar, Sugar::Hidden(stmts) if matches!(stmts.as_slice(), [tree::Stmt::Label(_)])))
    });
    assert!(hidden_label, "{:#?}", machine.pieces);
    // What stays in sight reads no state: the cleanup runs.
    for block in &f.cfg.blocks {
        if let Some(cond) = block.term.expr() {
            let mut state = false;
            cond.walk(&mut |e| state |= matches!(e, Expr::Var(Var::Local(0))));
            assert!(!state, "{:#?}", block);
        }
    }
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    let held = crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    );
    assert!(held.is_ok_and(|held| !held.skipped));
}

#[test]
fn a_test_of_the_state_that_goes_both_ways_in_the_one_body_leaves_the_machine() {
    // The state the suspend path stores is kept by the resume point: after the await the state may be 0.
    let rest = guarded_rest().replace("        local_0 = (-1);\n", "");
    let body = [HEAD, IN_LINE, &rest].concat();
    let (_, _, machine) = untangled(&body);
    assert!(machine.is_none());
}

#[test]
fn a_suspend_path_that_leaves_through_a_cleanup_its_state_skips_returns_where_it_stands() {
    // The suspend path stores state 0 and goes through the guard of a cleanup that runs only where the state is below 0.
    let suspend = IN_LINE.replace(
        "Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);\n        return;",
        "Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);\n        goto label_0001F0;",
    );
    let end = REST.to_owned()
        + "
        label_0001F0: ;
        if (((as_i32(local_0) < as_i32(0)))) { goto label_000200; } else { goto label_000210; }
        label_000200: ;
        Native.DEMO.USE(local_1);
        goto label_000210;
        label_000210: ;
        return;";
    assert_ne!(suspend, IN_LINE);
    let body = [HEAD, &suspend, &end].concat();
    let (read, f, machine) = untangled(&body);
    let machine = machine.expect("the machine is proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    let held = crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    );
    assert!(held.is_ok_and(|held| !held.skipped));
}

#[test]
fn a_suspend_path_through_a_cleanup_its_state_runs_is_no_suspend_path() {
    let suspend = IN_LINE.replace(
        "Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);\n        return;",
        "Builtins.Demo.Task.Wait(local_4, local_2, 0, 0, 0);\n        goto label_0001F0;",
    );
    let end = REST.to_owned()
        + "
        label_0001F0: ;
        if (((as_i32(local_0) >= as_i32(0)))) { goto label_000200; } else { goto label_000210; }
        label_000200: ;
        Native.DEMO.USE(local_1);
        goto label_000210;
        label_000210: ;
        return;";
    let body = [HEAD, &suspend, &end].concat();
    let (_, _, machine) = untangled(&body);
    assert!(machine.is_none());
}

/// A step whose await in a loop awaits the task of a call made in line, on a machine in `local_4`.
fn started_in_a_loop(after_await: &str) -> String {
    let head = "
        local_0 = load_i32(p0, 0x0);
        local_1 = load_u64(p0, 0x18);
        if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000110; }
        label_000110: ;
        zero_bytes(byte_offset(Vm.Address(locals, 4), 0x8), 16);
        store_ref(Vm.Address(locals, 4), 0x18, local_1);
        store_i32(Vm.Address(locals, 4), 0x0, (-1));
        func_000400(Vm.Address(locals, 4));
        local_2 = load_u64(byte_offset(Vm.Address(locals, 4), 0x8), 0x8);
        if (((as_u32(Builtins.Demo.Task.Done(local_2)) != 0))) { goto label_0001A0; } else { goto label_000120; }
        label_000120: ;";
    let rest = REST.replace(
        "Native.DEMO.USE(local_2);",
        &format!(
            "Native.DEMO.USE(local_2);{after_await}
        if (((as_u32(Native.DEMO.GET(local_1)) != 0))) {{ goto label_000110; }} else {{ goto label_0001B0; }}
        label_0001B0: ;"
        ),
    );
    assert_ne!(rest, REST);
    [head, THROUGH, &rest].concat()
}

#[test]
fn the_machine_of_a_call_made_in_line_in_a_loop_around_an_await_is_set_up_again_each_time() {
    // The builder cleared by a clear of its bytes, or by a store of nothing into them.
    let cleared = "zero_bytes(byte_offset(Vm.Address(locals, 4), 0x8), 16);";
    let stored = "store_bytes(Vm.Address(locals, 4), 0x8, 16, new VmValues(0, 0));";
    // The task read by a getter handed the builder, as a call of another program's runtime reads it.
    let loaded = "local_2 = load_u64(byte_offset(Vm.Address(locals, 4), 0x8), 0x8);";
    let got = "local_2 = func_000500(byte_offset(Vm.Address(locals, 4), 0x8));";
    for body in [
        started_in_a_loop(""),
        started_in_a_loop("").replace(cleared, stored),
        started_in_a_loop("").replace(loaded, got),
    ] {
        let (read, f, machine) = untangled(&body);
        let (flat, back) = put_back(f, machine.expect("the machine is proved"));
        assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
        assert!(same(&read.cfg, &back.cfg), "{:#?}", back.cfg);
    }
}

#[test]
fn a_machine_of_a_call_made_in_line_read_after_the_await_leaves_the_machine() {
    let read = " Native.DEMO.USE(load_u64(Vm.Address(locals, 4), 0x18));";
    let (_, _, machine) = untangled(&started_in_a_loop(read));
    assert!(machine.is_none());
}

#[path = "async_await_hide_tests.rs"]
mod hide;

#[path = "async_await_hoist_tests.rs"]
mod hoisting;

#[path = "async_await_calls_tests.rs"]
mod calling;

#[test]
fn a_field_of_a_call_made_in_line_stored_outside_its_set_up_leaves_the_machine() {
    // f_20 of the machine in local_4 is written once on a first call's way into the loop, never by
    // the set-up: a resumed call's fresh frame holds 0 there where the one body holds 7.
    let body = started_in_a_loop("").replacen(
        "if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000110; }",
        "if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000108; }
        label_000108: ;
        store_i32(Vm.Address(locals, 4), 0x20, 7);
        goto label_000110;",
        1,
    );
    assert_ne!(body, started_in_a_loop(""));
    let options = Options::baseline()
        .with(Pass::Await)
        .with(Pass::AsyncLocals);
    let (_, _, machine) = untangled_with(&body, 16, options);
    assert!(machine.is_none());
    let (_, _, machine) = untangled_with(&started_in_a_loop(""), 16, options);
    assert!(machine.is_some());
}

#[test]
fn a_test_of_the_state_again_a_loop_back_reaches_with_the_state_kept_leaves_the_machine() {
    // The resume point leaves local_0 at 0, and the code after the await jumps back to the second
    // test: a resumed call there goes to the resume point again, where the one body goes on.
    let rest = REST.replace("        local_0 = (-1);\n", "").replace(
        "Native.DEMO.USE(local_2);",
        "Native.DEMO.USE(local_2);
        if (((as_u32(Native.DEMO.GET(local_1)) != 0))) { goto label_000108; } else { goto label_0001B0; }
        label_0001B0: ;",
    );
    assert_ne!(rest, REST);
    let (_, _, machine) = untangled(&[AGAIN, IN_LINE, &rest].concat());
    assert!(machine.is_none());
    // Where the resume point sets the state running, the loop back is a first call's way on.
    let running = REST.replace(
        "Native.DEMO.USE(local_2);",
        "Native.DEMO.USE(local_2);
        if (((as_u32(Native.DEMO.GET(local_1)) != 0))) { goto label_000108; } else { goto label_0001B0; }
        label_0001B0: ;",
    );
    let body = [AGAIN, IN_LINE, &running].concat();
    let (read, f, machine) = untangled(&body);
    let (_, back) = put_back(f, machine.expect("the machine is proved"));
    let held = crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    );
    assert!(held.is_ok_and(|held| !held.skipped));
}

#[test]
fn a_test_of_a_narrowed_state_is_worked_out_as_the_code_works_it() {
    // Where the state is running, (-1) cut to a byte is 255: the test holds or fails as the code works it.
    for (cond, holds) in [
        ("as_i32(as_u8(local_0)) == as_i32(255)", true),
        ("as_i32(as_i8(local_0)) < as_i32(0)", true),
        ("as_i32(as_u16(local_0)) == as_i32(65535)", true),
        ("as_i32(as_u8(local_0)) != as_i32(255)", false),
        ("as_i32(local_0) >= as_i32(0)", false),
        ("as_i32(local_0) < as_i32(0)", true),
    ] {
        let rest = REST.replace(
            "Native.DEMO.USE(local_2);\n        store_i32(p0, 0x0, (-2));",
            &format!(
                "Native.DEMO.USE(local_2);
        if ((({cond}))) {{ goto label_0001B0; }} else {{ goto label_0001B8; }}
        label_0001B0: ;
        Native.DEMO.USE(local_2);
        goto label_0001B8;
        label_0001B8: ;
        Native.DEMO.USE(local_1);
        store_i32(p0, 0x0, (-2));"
            ),
        );
        assert_ne!(rest, REST);
        let mut f = step(&[HEAD, IN_LINE, &rest].concat());
        let reach = Reach {
            state: state_read(&f.cfg.blocks[ENTRY].stmts, Reach::STEP).map(|(_, var)| var),
            ..Reach::STEP
        };
        let leave = Terminator::Return(None);
        kick::returned(&mut f.cfg.blocks, &leave);
        guard::past(&mut f.cfg.blocks, reach, &leave);
        let none = frame::Known {
            fills: &|_, _| false,
            fields: BTreeMap::new(),
            likely: false,
        };
        let plan = proved(&f.cfg, reach, None, &leave, true, &none).expect("the machine is proved");
        let [guard] = plan.guards.as_slice() else {
            panic!("{cond}: {:?}", plan.guards);
        };
        let Terminator::Branch { then, .. } = &f.cfg.blocks[guard.at].term else {
            panic!("{cond}: no test");
        };
        assert_eq!(guard.keep == *then, holds, "{cond}");
    }
}

#[test]
fn without_async_locals_the_shapes_it_reads_are_left() {
    let options = Options::baseline().with(Pass::Await);
    let guarded = [HEAD, IN_LINE, &guarded_rest()].concat();
    let again = [AGAIN, IN_LINE, REST].concat();
    for body in [guarded, again] {
        assert!(untangled(&body).2.is_some());
        assert!(untangled_with(&body, 8, options).2.is_none());
    }
    assert!(untangled_with(&started_in_a_loop(""), 8, options)
        .2
        .is_none());
}

/// The step function of `FRAME` with its machine proved, and the kick-off that holds `body`, each as its blocks written in their order.
fn two(body: &str) -> Vec<tree::Function> {
    let (_, f, machine) = untangled(&in_line());
    let (step, _) = put_back(f, machine.expect("the machine is proved"));
    vec![step, cfg::flat(kick_off(body))]
}

/// The resume point, a result taken from the awaiter, and an end that completes the task through a function of the scripts.
const HANDED: &str = "
        label_000180: ;
        local_2 = load_u64(p0, 0x20);
        zero_bytes(byte_offset(p0, 0x20), 8);
        local_0 = (-1);
        store_i32(p0, 0x0, (-1));
        goto label_0001A0;
        label_0001A0: ;
        local_3 = Native.DEMO.GET(local_2);
        store_i32(p0, 0x0, (-2));
        store_ref(p0, 0x20, 0);
        func_000400(byte_offset(p0, 0x8), local_3);
        return;";

/// A kick-off that calls its step function, the function of `FRAME`.
const CALLS: &str = "
        zero_bytes(byte_offset(Vm.Address(locals, 0), 0x8), 16);
        store_ref(Vm.Address(locals, 0), 0x18, p1);
        store_i32(Vm.Address(locals, 0), 0x0, (-1));
        local_7 = Vm.Address(locals, 0);
        func_000100(local_7);
        return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);";

#[test]
fn a_state_machine_with_two_different_awaiter_types_is_untangled() {
    let body = "
        local_0 = load_i32(p0, 0x0);
        local_1 = load_u64(p0, 0x18);
        if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000108; }
        label_000108: ;
        if (((as_u32(local_0) == 1))) { goto label_000280; } else { goto label_000110; }
        label_000110: ;
        local_2 = Native.DEMO.GET(local_1);
        if (((as_u32(Builtins.Demo.Task.Done(local_2)) != 0))) { goto label_0001A0; } else { goto label_000120; }
        label_000120: ;
        local_0 = 0;
        store_i32(p0, 0x0, 0);
        store_ref(p0, 0x20, local_2);
        func_000300(byte_offset(p0, 0x8), Vm.Address(locals, 2), p0);
        return;
        label_000180: ;
        local_2 = load_u64(p0, 0x20);
        zero_bytes(byte_offset(p0, 0x20), 8);
        local_0 = (-1);
        store_i32(p0, 0x0, (-1));
        goto label_0001A0;
        label_0001A0: ;
        Native.DEMO.USE(local_2);
        local_3 = Native.DEMO.GET(local_1);
        if (((as_u32(Builtins.Demo.Task.Done2(local_3)) != 0))) { goto label_0002A0; } else { goto label_000220; }
        label_000220: ;
        local_0 = 1;
        store_i32(p0, 0x0, 1);
        store_ref(p0, 0x28, local_3);
        func_000301(byte_offset(p0, 0x8), Vm.Address(locals, 3), p0);
        return;
        label_000280: ;
        local_3 = load_u64(p0, 0x28);
        zero_bytes(byte_offset(p0, 0x28), 8);
        local_0 = (-1);
        store_i32(p0, 0x0, (-1));
        goto label_0002A0;
        label_0002A0: ;
        Native.DEMO.USE(local_3);
        store_i32(p0, 0x0, (-2));
        store_ref(p0, 0x20, 0);
        store_ref(p0, 0x28, 0);
        func_000400(byte_offset(p0, 0x8));
        return;";
    let text = FRAME
        .replace(
            "public static VmValue Done(VmValue p0) => Vm.Builtin(7, 1, 1, p0)[0];",
            "public static VmValue Done(VmValue p0) => Vm.Builtin(7, 1, 1, p0)[0];\n                public static VmValue Done2(VmValue p0) => Vm.Builtin(8, 1, 1, p0)[0];",
        )
        .replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let read = cfg::lower(
        listing
            .functions()
            .next()
            .expect("a function")
            .expect("reads"),
    )
    .expect("lowers");
    let mut f = read.clone();
    let names = Names::default();
    let options = Options::baseline()
        .with(Pass::Await)
        .with(Pass::AsyncLocals);
    let cx = Context::new(&names, Project::empty(), options);
    let machine = untangle(&mut f, &cx, &mut Stats::default()).expect("multi-awaiter proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 2, "{:#?}", flat.body);
    assert_eq!(written_gotos(&flat.body), 0, "{:#?}", flat.body);
    assert!(same(&read.cfg, &back.cfg), "{:#?}", back.cfg);
}

#[test]
fn a_multi_cell_awaiter_field_is_untangled() {
    let body = "
        local_0 = load_i32(p0, 0x0);
        local_1 = load_u64(p0, 0x18);
        if (((as_u32(local_0) == 0))) { goto label_000180; } else { goto label_000110; }
        label_000110: ;
        local_2 = load_bytes(p0, 0x30, 16);
        if (((as_u32(Builtins.Demo.Task.Done(Vm.Address(locals, 2))) != 0))) { goto label_0001A0; } else { goto label_000120; }
        label_000120: ;
        local_0 = 0;
        store_i32(p0, 0x0, 0);
        store_bytes(p0, 0x20, 16, local_2);
        func_000300(byte_offset(p0, 0x8), Vm.Address(locals, 2), p0);
        return;
        label_000180: ;
        local_2 = load_bytes(p0, 0x20, 16);
        zero_bytes(byte_offset(p0, 0x20), 16);
        local_0 = (-1);
        store_i32(p0, 0x0, (-1));
        goto label_0001A0;
        label_0001A0: ;
        Native.DEMO.USE(Vm.Address(locals, 2));
        store_i32(p0, 0x0, (-2));
        store_bytes(p0, 0x20, 16, new VmValues(0, 0));
        func_000400(byte_offset(p0, 0x8));
        return;";
    let (read, f, machine) = untangled(body);
    let machine = machine.expect("16-byte awaiter proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    assert_eq!(written_gotos(&flat.body), 0, "{:#?}", flat.body);
    assert!(same(&read.cfg, &back.cfg), "{:#?}", back.cfg);
}

#[test]
fn a_kick_off_with_constant_field_init_and_asked_builder_is_untangled() {
    let with_const = IN_PLACE.replace(
        "store_i32(Vm.Address(locals, 0), 0x20, p1);",
        "store_i32(Vm.Address(locals, 0), 0x20, p1);\n        store_i32(Vm.Address(locals, 0), 0x24, 5);",
    );
    let (read, f, machine) = kicked(&with_const);
    let machine = machine.expect("kick-off with constant field init proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    // The constant field initializer stays in sight so hoisting turns it into a local init.
    assert!(
        stated(&flat.body).contains("offset: 36"),
        "{:#?}",
        flat.body
    );
    assert!(crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    )
    .is_ok_and(|held| !held.skipped));
    // An inline kick-off returning its task via a builder getter (`asked_of_builder`) is untangled too.
    let asked = IN_PLACE.replace(
        "return load_u64(byte_offset(Vm.Address(locals, 0), 0x8), 0x8);",
        "return func_000500(byte_offset(Vm.Address(locals, 0), 0x8));",
    );
    assert_ne!(asked, IN_PLACE);
    let (read, f, machine) = kicked(&asked);
    let machine = machine.expect("inline kick-off with asked_of_builder proved");
    let (flat, back) = put_back(f, machine);
    assert_eq!(awaits(&flat.body), 1, "{:#?}", flat.body);
    assert!(crate::gta6::script::exec::agree(
        &back,
        &read,
        crate::gta6::script::exec::Limits::CORPUS,
        Project::empty(),
    )
    .is_ok_and(|held| !held.skipped));
}
