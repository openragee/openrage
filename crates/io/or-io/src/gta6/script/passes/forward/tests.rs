use super::*;
use crate::gta6::script::ir::Callee;
use crate::gta6::script::listing::Listing;
use crate::gta6::script::{Names, Options, Project};

/// A listing of one function of two parameters and eight locals, written by hand, with natives to call.
const FRAME: &str = r#"[VmProgram(0x00000001U)]
public static class Program_00000001
{
    [VmFunction(0x000010)]
    public static void func_000010(VmValue arg0, VmValue arg1) // 0x000010
    {
        VmValue[] parameters = new VmValue[] { arg0, arg1 };
        VmValue[] locals = new VmValue[8];
        VmValue v_000010_0 = default; VmValue v_000018_1 = default;
        BODY
        throw new global::System.InvalidOperationException("Unexpected bytecode fallthrough.");
    }

    public static class Builtins
    {
        public static class System
        {
            public static class Delegate
            {
                public static void Ctor(VmValue p0, VmValue p1, VmValue p2) => Vm.Builtin(2, 0, 0, p0, p1, p2);
            }
        }
    }
    public static class Native
    {
        public static class DEMO
        {
            public static VmValue GET(VmValue p0) => Vm.Native(0x0000000000000001UL, 0x00000001U, 1, p0)[0];
            public static void USE(VmValue p0) => Vm.Native(0x0000000000000003UL, 0x00000003U, 0, p0);
            public static void USE2(VmValue p0, VmValue p1) => Vm.Native(0x0000000000000004UL, 0x00000004U, 0, p0, p1);
        }
    }
}
"#;

/// A test of the second parameter, for a branch nothing here decides.
const TEST: &str = "if (((as_u32(p1) == 0)))";

/// The blocks of the function that holds `body`.
fn read(body: &str) -> cfg::Function {
    let text = FRAME.replace("BODY", body);
    let listing = Listing::open(&text).expect("the listing opens");
    let f = listing
        .functions()
        .next()
        .expect("the listing holds a function")
        .expect("the function reads");
    cfg::lower(f).expect("the function lowers")
}

/// What this pass alone, with `passes` on, makes of `f`.
fn ran(passes: &[Pass], mut f: cfg::Function) -> cfg::Function {
    let options = (passes.iter()).fold(Options::baseline(), |options, pass| options.with(*pass));
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    run(&mut f, &cx, &mut Stats::default());
    f
}

/// Asserts that this pass alone, with `passes` on, makes of `before` the blocks `after` reads as.
fn becomes(passes: &[Pass], before: &str, after: &str) {
    let f = ran(passes, read(before));
    assert_eq!(f.cfg, read(after).cfg, "from:\n{before}");
}

fn stays(passes: &[Pass], body: &str) {
    becomes(passes, body, body);
}

/// A constant stored at `p0 + 0x10`, `between`, and the four bytes there read back into a local.
fn back(between: &str, read: &str) -> String {
    format!("store_i32(p0, 0x10, 5); {between} local_1 = {read}; Native.DEMO.USE(local_1); return;")
}

#[test]
fn a_store_is_not_forwarded_past_what_may_write_the_field() {
    // A call may write it.
    stays(
        &[Pass::Forward, Pass::Escape],
        &back("Native.DEMO.USE(p1);", "load_i32(p0, 0x10)"),
    );
    // A store through another pointer may be a store to it.
    stays(
        &[Pass::Forward, Pass::Escape],
        &back("store_i32(p1, 0x10, 7);", "load_i32(p0, 0x10)"),
    );
    // The pointer is another pointer after an assignment.
    stays(
        &[Pass::Forward, Pass::Escape],
        "local_2 = p0; store_i32(local_2, 0x10, 5); local_2 = p1; local_1 = load_i32(local_2, 0x10); Native.DEMO.USE(local_1); return;",
    );
}

#[test]
fn a_call_in_the_test_between_a_store_and_its_load_ends_the_field() {
    let tested = |test: &str, read: &str| {
        format!(
            "store_i32(p0, 0x10, 5); if ((({test} == 0))) {{ local_1 = {read}; Native.DEMO.USE(local_1); }} return;"
        )
    };
    // The callee may write the field before the arm reads it.
    stays(
        &[Pass::Forward, Pass::Escape],
        &tested("as_u32(Native.DEMO.GET(p1))", "load_i32(p0, 0x10)"),
    );
    // A test that calls nothing leaves it.
    becomes(
        &[Pass::Forward, Pass::Escape],
        &tested("as_u32(p1)", "load_i32(p0, 0x10)"),
        &tested("as_u32(p1)", "as_i32(5)"),
    );
}

#[test]
fn a_load_in_an_arm_that_may_not_run_proves_nothing() {
    stays(
        &[Pass::DeadLoads],
        "local_1 = (((((as_i32(p1) == as_i32(5))) != Truth(0)) ? (VmValue)(load_i32(p0, 0x10)) : (VmValue)(7))); v_000010_0 = load_i32(p0, 0x8); Native.DEMO.USE(local_1); return;",
    );
}

/// A temporary of several cells, declared, zeroed as one cell and filled by `fill`.
fn cell(fill: &str) -> String {
    format!("VmValues v_000020_2 = null!;\n v_000020_2 = zero_slots(1); {fill}")
}

/// A store of `value` to the first four bytes of that temporary, through its own address.
fn filled_with(value: &str) -> String {
    format!("store_i32(Vm.Address(v_000020_2, 0), 0x0, {value});")
}

#[test]
fn a_cell_stays_memory_where_a_read_may_run_before_its_store_or_its_address_goes_elsewhere() {
    // Read before it is filled, it is still zeroes there.
    stays(
        &[Pass::Forward],
        &format!(
            "{} return;",
            cell(&format!(
                "Native.DEMO.USE(v_000020_2[0]); {} Native.DEMO.USE(v_000020_2[0]);",
                filled_with("7")
            ))
        ),
    );
    // The block that fills it is one of two ways to the read.
    stays(
        &[Pass::Forward],
        &format!(
            "VmValues v_000020_2 = null!;\n {TEST} {{ v_000020_2 = zero_slots(1); {} }} else {{ }} Native.DEMO.USE(v_000020_2[0]); return;",
            filled_with("7")
        ),
    );
    // An address handed on is memory a callee may fill.
    stays(
        &[Pass::Forward],
        &format!(
            "{} Native.DEMO.USE2(Vm.Address(v_000020_2, 0), v_000020_2[0]); return;",
            cell(&filled_with("7"))
        ),
    );
}

/// `before`, then `clear`, then `local_3` read whole.
fn cleared(before: &str, clear: &str) -> String {
    format!("{before} {clear} Native.DEMO.USE(local_3); return;")
}

/// A clear of the low four bytes of `local_3`.
const CLEAR: &str = "zero_bytes(Vm.Address(locals, 3), 4);";

#[test]
fn a_clear_of_the_low_bytes_stays_where_the_upper_bytes_may_hold_something() {
    for before in [
        // Assigned whole.
        "local_3 = p0;",
        // Stored above the fourth byte.
        "store_i32(Vm.Address(locals, 3), 0x4, p0);",
        // Stored through the address of the local below it.
        "store_u64(Vm.Address(locals, 2), 0x8, p0);",
        // Handed to a callee, which may write any of it.
        "Native.DEMO.USE(Vm.Address(locals, 3));",
    ] {
        stays(&[Pass::Forward], &cleared(before, CLEAR));
    }
}

/// An element of the array at `p0 + 0x10`, at `p1`.
const ELEMENT: &str = r#"Vm.Intrinsic("array_get_u64", 1, load_u64(p0, 0x10), p1)[0]"#;

/// The blocks of `body` with the first element `body` reads also read before it, for nothing.
fn read_before(body: &str) -> cfg::Function {
    let mut f = read(body);
    let mut found = None;
    for stmt in &f.cfg.blocks[0].stmts {
        stmt.each_expr(&mut |top| {
            top.walk(&mut |e| {
                let element = matches!(
                    e,
                    Expr::Call {
                        callee: Callee::Intrinsic { .. },
                        ..
                    }
                );
                if element && found.is_none() {
                    found = Some(e.clone());
                }
            });
        });
    }
    let element = found.expect("the body reads an element");
    f.cfg.blocks[0].stmts.insert(0, Stmt::Eval(element));
    f
}

#[test]
fn a_read_kept_for_nothing_stays_where_the_next_statement_may_fault_or_act_first() {
    for next in [
        // A call comes before the element.
        format!("Native.DEMO.USE2(Native.DEMO.GET(p1), {ELEMENT}); return;"),
        // The statement after is another, which may change what the element is.
        format!("store_u64(p0, 0x10, p1); Native.DEMO.USE({ELEMENT}); return;"),
        // In an arm that may not run.
        format!(
            "local_1 = (((((as_i32(p1) == as_i32(5))) != Truth(0)) ? (VmValue)({ELEMENT}) : (VmValue)(7))); Native.DEMO.USE(local_1); return;"
        ),
    ] {
        let f = ran(&[Pass::DeadLoads], read_before(&next));
        assert_eq!(f.cfg, read_before(&next).cfg, "{next}");
    }
}

/// [`CLEAR`], `local_3` copied, `between`, then `second`, and the copy and `local_3` read.
fn cleared_twice(between: &str, second: &str) -> String {
    format!(
        "{CLEAR} v_000010_0 = local_3; {between} {second} Native.DEMO.USE2(v_000010_0, local_3); return;"
    )
}

/// Whether [`cleared_again`] changes `body`, and the blocks it leaves.
fn again(body: &str) -> (bool, cfg::Cfg) {
    let mut f = read(body);
    let changed = cleared_again(&mut f);
    (changed, f.cfg)
}

#[test]
fn a_clear_stays_where_its_bytes_may_have_been_written_since_or_it_reaches_further() {
    for body in [
        // Written by its name.
        cleared_twice("local_3 = p0;", CLEAR),
        // Written through its own address.
        cleared_twice("store_u8(Vm.Address(locals, 3), 0x1, 7);", CLEAR),
        // Handed to a callee, which may write it.
        cleared_twice("Native.DEMO.USE(Vm.Address(locals, 3));", CLEAR),
        // Bytes the first clear did not cover.
        cleared_twice("", "zero_bytes(Vm.Address(locals, 3), 8);"),
        // The bytes of another variable.
        cleared_twice("", "zero_bytes(Vm.Address(locals, 4), 4);"),
    ] {
        assert_eq!(again(&body), (false, read(&body).cfg), "{body}");
    }
}
