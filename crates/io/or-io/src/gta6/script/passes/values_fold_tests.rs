use super::*;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::names::Names;
use crate::gta6::script::passes::values;
use crate::gta6::script::Stats;

/// A listing of one function of two parameters and eight locals, written by hand, with natives to call.
const FRAME: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000010)]
    public static void func_000010(VmValue arg0, VmValue arg1) // 0x000010
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[8];
        DECLS
        BODY
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static VmValues PAIR() => Vm.Native(0x0000000000000002UL, 0x00000002U, 2);
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
            public static void USE2(VmValue p0, VmValue p1) => Vm.Native(0x0000000000000004UL, 0x00000004U, 0, p0, p1);
            public static void USE3(VmValue p0, VmValue p1, VmValue p2) => Vm.Native(0x0000000000000005UL, 0x00000005U, 0, p0, p1, p2);
        }
    }
}
"#;

/// One cell.
const V: &str = "VmValue v_000010_0 = default;";
/// Two values of several cells.
const TWO: &str = "VmValues v_000018_1 = null!; VmValues v_000020_2 = null!;";

/// The blocks of the function that declares `decls` and holds `body`.
fn read(decls: &str, body: &str) -> cfg::Function {
    let text = FRAME.replace("DECLS", decls).replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let f = listing
        .functions()
        .next()
        .expect("the listing holds a function")
        .expect("the function reads");
    cfg::lower(f).expect("the function lowers")
}

/// The blocks the values pass makes of `body`.
fn ran(decls: &str, body: &str) -> cfg::Function {
    let mut f = read(decls, body);
    values::run(&mut f, &Names::default(), &mut Stats::default());
    f
}

/// Asserts that the values pass makes of `before` the blocks `after` reads as.
fn becomes(decls: &str, before: &str, after: &str) {
    let (made, wanted) = (ran(decls, before).cfg, read(decls, after).cfg);
    assert_eq!(made, wanted, "from:\n{before}");
}

fn stays(decls: &str, body: &str) {
    becomes(decls, body, body);
}

/// The pair `PAIR()` yields, spread over two locals, read back whole through the address of the first and passed on.
const SPREAD: &str = "v_000018_1 = Native.DEMO.PAIR(); local_0 = v_000018_1[0]; local_1 = v_000018_1[1]; v_000020_2 = load_bytes(Vm.Address(locals, 0), 0x0, 16); Native.DEMO.USE3(p0, v_000020_2[0], v_000020_2[1]);";

#[test]
fn a_local_of_several_cells_stays_where_its_address_is_taken_or_it_is_read_again() {
    // The second cell is read through the address of the first.
    let through = ran(
        TWO,
        &format!("{SPREAD} Native.DEMO.USE(load_u64(Vm.Address(locals, 0), 0x8)); return;"),
    );
    let held = |f: &cfg::Function| {
        matches!(
            f.cfg.blocks[0].stmts.first(),
            Some(Stmt::Assign {
                target: Var::Local(0),
                value: Expr::Call { .. }
            })
        )
    };
    assert!(held(&through), "{:?}", through.cfg.blocks[0].stmts);
    // Passed on twice, it is a variable.
    let twice = ran(
        TWO,
        &format!("{SPREAD} Native.DEMO.USE3(p1, local_0, local_1); return;"),
    );
    assert!(held(&twice), "{:?}", twice.cfg.blocks[0].stmts);
}

/// A field worked on in place through `addr`, held in a local for that one statement, with `operand` as what it is worked with.
fn in_place(addr: &str, operand: &str) -> String {
    format!(
        "local_1 = {addr}; store_u64(local_1, 0x0, ((as_u64(load_u64(local_1, 0x0)) | as_u64({operand})))); return;"
    )
}

#[test]
fn an_address_stays_in_its_variable_where_evaluating_it_twice_may_differ() {
    // The source evaluates the address once: a call in the other operand keeps it so.
    stays(
        "",
        &in_place("byte_offset(load_u64(p0, 0x10), 96)", "Native.DEMO.GET(p1)"),
    );
    // Two calls are two calls.
    stays("", &in_place("Native.DEMO.GET(p0)", "4"));
    // Read a third time, it is a variable.
    stays(
        "",
        "local_1 = byte_offset(p0, 96); store_u64(local_1, 0x0, ((as_u64(load_u64(local_1, 0x0)) | as_u64(4)))); Native.DEMO.USE(local_1); return;",
    );
    // A load of another field is no work on the field stored.
    stays(
        "",
        "local_1 = byte_offset(p0, 96); store_u64(local_1, 0x0, ((as_u64(load_u64(local_1, 0x8)) | as_u64(4)))); return;",
    );
}

#[test]
fn a_value_stays_where_its_reader_evaluates_something_first_or_another_reads_it() {
    for body in [
        // The first argument is evaluated before the second.
        "v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE2(p1, v_000010_0); return;",
        "v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE2(v_000010_0, v_000010_0); return;",
        // The statement after the next is not the next.
        "v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE(p1); Native.DEMO.USE(v_000010_0); return;",
    ] {
        let mut f = read(V, body);
        assert!(!adjacent(&mut f), "{body}");
        assert_eq!(f.cfg, read(V, body).cfg, "{body}");
    }
}

/// One cell, and a value of two cells.
const BUILT: &str = "VmValue v_000010_0 = default; VmValues v_000020_2 = null!;";

/// A temporary of two cells given zeroes and written through its own address, `BETWEEN` first.
const BUILDS: &str = "v_000020_2 = zero_slots(2); BETWEEN store_i32(Vm.Address(v_000020_2, 0), 0x0, 5); zero_bytes(byte_offset(Vm.Address(v_000020_2, 0), 8), 8);";

/// What `GET(p0)` gives, held in a temporary before [`BUILDS`] and stored into the built value after, then `after`.
fn built(between: &str, after: &str) -> String {
    let builds = BUILDS.replace("BETWEEN", between);
    format!("v_000010_0 = Native.DEMO.GET(p0); {builds} store_i32(Vm.Address(v_000020_2, 0), 0x4, v_000010_0); {after}")
}

/// The blocks [`fold`] makes of `body`, with `escape` on or off.
fn folded(body: &str, finer: bool) -> cfg::Cfg {
    let mut f = read(BUILT, body);
    fold(&mut f, finer);
    f.cfg
}

#[test]
fn a_value_stays_before_the_writes_of_a_temporary_whose_address_someone_may_hold() {
    for body in [
        // Kept in a local before the read.
        built(
            "local_5 = Vm.Address(v_000020_2, 0);",
            "Native.DEMO.USE2(local_5, local_5); return;",
        ),
        // Handed on in a loop: the round before handed it to a callee that may still hold it.
        format!(
            "while (((as_u32(p1) == 0))) {{ {} }} return;",
            built("", "Native.DEMO.USE(Vm.Address(v_000020_2, 0));")
        ),
        // The value reads the temporary the statements write.
        built("", "return;").replace(
            "Native.DEMO.GET(p0)",
            "Native.DEMO.GET(load_i32(Vm.Address(v_000020_2, 0), 0x0))",
        ),
    ] {
        assert_eq!(folded(&body, true), read(BUILT, &body).cfg, "{body}");
    }
}

#[test]
fn a_temporary_nothing_reads_leaves_what_may_fault_evaluated_alone() {
    let f = ran(V, "v_000010_0 = load_u64(p0, 0x8); return;");
    let evaluated = matches!(
        &f.cfg.blocks[0].stmts[..],
        [Stmt::Eval(Expr::Load { offset: 8, .. })]
    );
    assert!(evaluated, "{:?}", f.cfg.blocks[0].stmts);
}

/// The loads the passes of the source level leave evaluated alone in `body`.
fn discarded(decls: &str, body: &str) -> usize {
    use crate::gta6::script::{tree, Context, Level, Options, Project};
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), Options::at(Level::Source));
    let done = crate::gta6::script::blocks_in(read(decls, body), &cx, &mut Stats::default());
    let mut found = 0;
    tree::each_simple(&done.body, &mut |simple| {
        found += usize::from(matches!(simple, Stmt::Eval(Expr::Load { .. })));
    });
    found
}

#[test]
fn a_temporary_a_later_pass_takes_into_another_is_not_left_evaluated_alone() {
    let stacks = "VmValue stack_000040_0 = default; VmValue stack_000050_0 = default;";
    // `x?.M()`: the else arm's copy of the tested value is read by nothing, and goes with the join.
    let tested = "if (((as_u64(load_u64(p0, 0x10)) != 0))) { stack_000040_0 = load_u64(p0, 0x10); Native.DEMO.USE(stack_000040_0); } else { stack_000050_0 = load_u64(p0, 0x10); } return;";
    assert_eq!(discarded(stacks, tested), 0);
    // What nothing takes is still evaluated alone once every pass has run.
    let alone = "stack_000050_0 = load_u64(p0, 0x10); return;";
    assert_eq!(discarded(stacks, alone), 1);
    // A variable whose address is handed out reads at the arm what the test just read through it.
    let handed = "Native.DEMO.USE(Vm.Address(locals, 3)); if (((as_u64(load_u64(local_3, 0x20)) != 0))) { Native.DEMO.USE(load_u64(local_3, 0x20)); } else { stack_000050_0 = load_u64(local_3, 0x20); } return;";
    assert_eq!(discarded(stacks, handed), 0);
}
