use super::*;
use crate::gta6::script::ir::{Expr, Kind, Stmt, Var};
use crate::gta6::script::listing::Listing;
use crate::gta6::script::{Options, Project};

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
/// A value of several cells.
const MANY: &str = "VmValues v_000018_1 = null!;";
const STACK: &str = "VmValue stack_000040_0 = default; VmValue stack_000040_1 = default; VmValue stack_000050_0 = default;";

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

fn ran(decls: &str, body: &str) -> cfg::Function {
    let mut f = read(decls, body);
    run(&mut f, &Names::default(), &mut Stats::default());
    f
}

/// Asserts that the pass makes of `before` the blocks `after` reads as.
fn becomes(decls: &str, before: &str, after: &str) {
    let (made, wanted) = (ran(decls, before).cfg, read(decls, after).cfg);
    assert_eq!(made, wanted, "from:\n{before}");
}

/// Asserts that the pass leaves `body` as it reads.
fn stays(decls: &str, body: &str) {
    becomes(decls, body, body);
}

#[test]
fn a_load_does_not_move_past_a_store() {
    stays(
        V,
        "v_000010_0 = load_i32(p0, 0x10); store_i32(p0, 0x10, 5); Native.DEMO.USE(v_000010_0); return;",
    );
}

#[test]
fn a_call_does_not_move_past_a_call() {
    stays(
        V,
        "v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE(p1); Native.DEMO.USE(v_000010_0); return;",
    );
}

#[test]
fn a_call_does_not_move_into_an_arm_that_may_not_run() {
    stays(
        V,
        "v_000010_0 = Native.DEMO.GET(p0); Native.DEMO.USE((((((as_i32(p1) == as_i32(5))) != Truth(0)) ? (VmValue)(v_000010_0) : (VmValue)(7)))); return;",
    );
}

#[test]
fn a_local_a_pointer_reaches_is_read_before_the_next_call() {
    stays(
        V,
        "Native.DEMO.USE(Vm.Address(locals, 2)); v_000010_0 = local_2; Native.DEMO.USE(p0); Native.DEMO.USE(v_000010_0); return;",
    );
    // A struct runs upward from the cell whose address is taken: the local below it is out of reach.
    becomes(
        V,
        "Native.DEMO.USE(Vm.Address(locals, 2)); v_000010_0 = local_1; Native.DEMO.USE(p0); Native.DEMO.USE(v_000010_0); return;",
        "Native.DEMO.USE(Vm.Address(locals, 2)); Native.DEMO.USE(p0); Native.DEMO.USE(local_1); return;",
    );
}

#[test]
fn an_assignment_nothing_reads_goes_and_its_call_stays() {
    becomes(
        V,
        "v_000010_0 = Native.DEMO.GET(p0); return;",
        "Native.DEMO.GET(p0); return;",
    );
    becomes(
        V,
        "v_000010_0 = ((as_i32(p0) + as_i32(1))); return;",
        "return;",
    );
}

#[test]
fn a_local_an_address_may_reach_keeps_its_assignment() {
    becomes(
        "",
        "local_1 = 7; Native.DEMO.USE(Vm.Address(locals, 2)); return;",
        "Native.DEMO.USE(Vm.Address(locals, 2)); return;",
    );
    stays(
        "",
        "local_3 = 7; Native.DEMO.USE(Vm.Address(locals, 2)); return;",
    );
}

#[test]
fn a_join_is_kept_where_what_it_carries_changes_before_it_is_read() {
    stays(
        STACK,
        "stack_000040_0 = local_0; local_0 = 5; Native.DEMO.USE(stack_000040_0); Native.DEMO.USE(local_0); return;",
    );
}

#[test]
fn a_branch_whose_arms_meet_keeps_a_condition_that_calls() {
    becomes(
        STACK,
        "if (((as_u32(Native.DEMO.GET(p0)) == 0))) { stack_000040_0 = p1; } else { stack_000040_0 = p1; } Native.DEMO.USE(stack_000040_0); return;",
        "if (((as_u32(Native.DEMO.GET(p0)) == 0))) { } else { } Native.DEMO.USE(p1); return;",
    );
}

/// The blocks [`run_in`] makes of `body` with `passes` on beside the four first.
fn ran_with(passes: &[Pass], decls: &str, body: &str) -> cfg::Function {
    let mut f = read(decls, body);
    let options = (passes.iter()).fold(Options::baseline(), |options, pass| options.with(*pass));
    let names = Names::default();
    let cx = Context::new(&names, Project::empty(), options);
    run_in(&mut f, &cx, &mut Stats::default());
    f
}

/// Asserts that the pass, with `passes` on, makes of `before` the blocks `after` reads as.
fn becomes_with(passes: &[Pass], decls: &str, before: &str, after: &str) {
    let (made, wanted) = (ran_with(passes, decls, before).cfg, read(decls, after).cfg);
    assert_eq!(made, wanted, "from:\n{before}");
}

fn stays_with(passes: &[Pass], decls: &str, body: &str) {
    let (made, wanted) = (ran_with(passes, decls, body).cfg, read(decls, body).cfg);
    assert_eq!(made, wanted, "from:\n{body}");
}

#[test]
fn a_test_of_order_between_constants_goes_one_way() {
    let test = |cond: &str| {
        format!("if ({cond}) {{ Native.DEMO.USE(1); }} else {{ Native.DEMO.USE(2); }} return;")
    };
    let (first, second) = ("Native.DEMO.USE(1); return;", "Native.DEMO.USE(2); return;");
    let ordered = &[Pass::Constants];
    becomes_with(ordered, "", &test("((as_i32(5) < as_i32(7)))"), first);
    // As `int` the first is minus one; as `uint` it is the greatest there is.
    becomes_with(
        ordered,
        "",
        &test("((as_i32(0xFFFFFFFF) < as_i32(7)))"),
        first,
    );
    becomes_with(
        ordered,
        "",
        &test("((as_u32(0xFFFFFFFF) < as_u32(7)))"),
        second,
    );
    becomes_with(
        ordered,
        "",
        &test("((as_f32(1.5f) >= as_f32(0.5f)))"),
        first,
    );
    // No number is below, above or equal to anything: `!(a < b)` holds where `a >= b` does not.
    let nan = "as_f32(float_bits(2143289344))";
    becomes_with(
        ordered,
        "",
        &test(&format!("(({nan} >= as_f32(0.5f)))")),
        second,
    );
    becomes_with(
        ordered,
        "",
        &test(&format!("!(({nan} < as_f32(0.5f)))")),
        first,
    );
    // One side a variable, the test is a test.
    stays_with(ordered, "", &test("((as_i32(p0) < as_i32(7)))"));
}

/// A branch on the first parameter whose arms hold `yes` and `no`, and `after` where they meet.
fn two_arms(yes: &str, no: &str, after: &str) -> String {
    format!("if (((as_u32(p0) != 0))) {{ {yes} }} else {{ {no} }} {after} return;")
}

/// Both readers of the first stack variable, so that it stays a variable.
const READ_TWICE: &str = "Native.DEMO.USE2(stack_000040_0, stack_000040_0);";

/// A choice between the second parameter and a constant.
const CHOSEN: &str = "(((((as_i32(p1) == as_i32(5))) != Truth(0)) ? (VmValue)(p1) : (VmValue)(7)))";

#[test]
fn arms_that_do_more_than_choose_a_value_stay_arms() {
    let stays_arms = |decls: &str, body: &str| {
        let mut f = read(decls, body);
        let before = f.cfg.clone();
        assert!(!joins::selects(&mut f), "from:\n{body}");
        assert_eq!(f.cfg, before, "from:\n{body}");
    };
    let plain = "stack_000040_0 = local_3;";
    // A local an arm gives a call's result may be the source's own `if`: the call stays a statement of that arm.
    let call = "local_1 = Native.DEMO.GET(p1);";
    let read_local = "Native.DEMO.USE2(local_1, local_1);";
    stays_arms("", &two_arms(call, "local_1 = local_3;", read_local));
    // So does a choice a local is given in one arm.
    let inner = format!("local_1 = {CHOSEN};");
    stays_arms("", &two_arms(&inner, "local_1 = local_3;", read_local));
    // An arm that holds another statement.
    let more = "Native.DEMO.USE(p1); stack_000040_0 = p1;";
    stays_arms(STACK, &two_arms(more, plain, READ_TWICE));
    // The arms assign two variables.
    let other = "stack_000050_0 = p1;";
    stays_arms(STACK, &two_arms(other, plain, READ_TWICE));
    // Two truths are the value of a condition.
    let (one, zero) = ("stack_000040_0 = 1;", "stack_000040_0 = 0;");
    stays_arms(STACK, &two_arms(one, zero, READ_TWICE));
    // Where the arms meet only tests the variable: the arms hold the parts of a condition.
    let test = "if (((as_u32(stack_000040_0) != 0))) { Native.DEMO.USE(p1); } else { }";
    stays_arms(STACK, &two_arms("stack_000040_0 = p1;", plain, test));
    // A value of several cells is no arm of a choice.
    let pair = "v_000018_1 = zero_slots(2);";
    let read_pair = "Native.DEMO.USE2(v_000018_1[0], v_000018_1[1]);";
    stays_arms(MANY, &two_arms(pair, pair, read_pair));
}

#[test]
fn a_clear_that_states_more_cells_than_the_frame_holds_makes_no_variable() {
    // ⚠ The count is the program's: a run that wide is no variable of the frame, and is never
    // walked a cell at a time.
    let body = "zero_bytes(Vm.Address(locals, 6), 0x7FFFFFF8); Native.DEMO.USE(Vm.Address(locals, 6)); return;";
    let f = ran("", body);
    let wide = |info: &VarInfo| matches!(info.kind, Kind::Aggregate(_));
    assert!(!f.head.vars.values().any(wide), "{:?}", f.head.vars);
    assert_eq!(f.cfg, read("", body).cfg);
    // The two cells the frame holds from there are one variable, cleared as one.
    let body =
        "zero_bytes(Vm.Address(locals, 6), 16); Native.DEMO.USE(Vm.Address(locals, 6)); return;";
    let f = ran("", body);
    assert!(f.head.vars.values().any(wide), "{:?}", f.head.vars);
}

#[test]
fn one_cell_read_through_the_address_of_a_variable_of_several_is_not_the_variable() {
    // The three locals are cleared and read as one value, so they are one variable. The load
    // takes two of its cells and the call one of those: by the variable's name it would take all three.
    let body = "zero_bytes(Vm.Address(locals, 0), 24); Native.DEMO.USE3(local_0, local_1, local_2); v_000018_1 = load_bytes(Vm.Address(locals, 0), 0x0, 16); Native.DEMO.USE(v_000018_1[0]); return;";
    let f = ran(MANY, body);
    let last = f.cfg.blocks.iter().flat_map(|block| &block.stmts).last();
    let Some(Stmt::Eval(Expr::Call { args, .. })) = last else {
        panic!("the last statement is the call: {last:?}");
    };
    assert!(
        args.len() == 1 && effects::one_cell(&f.head, &args[0]),
        "{args:?}"
    );
}

/// Whether any statement or terminator of `f` names `var`.
fn mentioned(f: &cfg::Function, var: Var) -> bool {
    let named = |top: &Expr| {
        let mut found = false;
        top.walk(&mut |e| found |= *e == Expr::Var(var));
        found
    };
    f.cfg.blocks.iter().any(|block| {
        let in_stmts = block.stmts.iter().any(|stmt| {
            let mut found = stmt.targets().contains(&var);
            stmt.each_expr(&mut |top| found |= named(top));
            found
        });
        in_stmts || block.term.expr().is_some_and(named)
    })
}

/// The first stack variable of [`STACK`].
const JOIN: Var = Var::Stack { at: 0x40, index: 0 };

/// A branch on the first parameter whose arms each give the first stack variable what a call gives.
const CALLED: &str = "if (((as_u32(p0) == 0))) { stack_000040_0 = Native.DEMO.GET(p0); } else { stack_000040_0 = Native.DEMO.GET(p1); }";

/// The assignments of `f` to `var`, each by its value.
fn given(f: &cfg::Function, var: Var) -> Vec<Expr> {
    let all = f.cfg.blocks.iter().flat_map(|block| &block.stmts);
    all.filter_map(|stmt| match stmt {
        Stmt::Assign { target, value } if *target == var => Some(value.clone()),
        _ => None,
    })
    .collect()
}

#[test]
fn a_join_that_takes_one_rounds_value_out_of_a_loop_stays_apart_from_it() {
    // A search: each round makes `local_1` anew, a hit hands it to the join and leaves, and the join is zero where no round hit.
    let search = |after: &str| {
        format!(
            "local_0 = 0; \
             label_000100: ; if (((as_i32(local_0) < 4))) {{ goto label_000110; }} else {{ goto label_000130; }} \
             label_000110: ; local_1 = Native.DEMO.GET(local_0); \
             if (((as_u32(Native.DEMO.GET(local_1)) != 0))) {{ goto label_000120; }} else {{ goto label_000128; }} \
             label_000120: ; stack_000040_0 = local_1; goto label_000140; \
             label_000128: ; local_0 = ((as_i32(local_0) + 1)); goto label_000100; \
             label_000130: ; stack_000040_0 = {after}; goto label_000140; \
             label_000140: ; Native.DEMO.USE(stack_000040_0); return;"
        )
    };
    let made = ran_with(&[Pass::Coalesce], STACK, &search("0"));
    assert!(mentioned(&made, JOIN), "{:?}", made.cfg);
    let local = given(&made, Var::Local(1));
    assert!(
        local.iter().all(|value| matches!(value, Expr::Call { .. })),
        "the round's own variable is given nothing but what each round makes: {local:?}"
    );
}

#[test]
fn a_join_and_a_local_whose_values_may_differ_somewhere_stay_apart() {
    let kept = |body: String| {
        let made = ran_with(&[Pass::Coalesce], STACK, &body);
        assert!(mentioned(&made, JOIN), "from:\n{body}\n{:?}", made.cfg);
    };
    // The local is read while it still holds what it had before the join.
    kept(format!("{CALLED} Native.DEMO.USE(local_1); local_1 = stack_000040_0; Native.DEMO.USE2(local_1, stack_000040_0); return;"));
    // On one path the join is read before anything gives it a value.
    kept("if (((as_u32(p0) == 0))) { stack_000040_0 = Native.DEMO.GET(p0); } else { } local_1 = stack_000040_0; Native.DEMO.USE2(local_1, stack_000040_0); return;".to_owned());
    // The local is given another value while the join's is still to be read.
    kept(format!("{CALLED} local_1 = stack_000040_0; Native.DEMO.USE(local_1); local_1 = p1; Native.DEMO.USE2(local_1, stack_000040_0); return;"));
}

#[test]
fn a_join_is_a_local_a_pointer_reaches_only_where_nothing_between_touches_memory() {
    let escape = "Native.DEMO.USE(Vm.Address(locals, 0));";
    // The address of the local below may run over the local; nothing runs between the arms and the copy.
    let quiet = format!(
        "{CALLED} local_1 = stack_000040_0; Native.DEMO.USE2(local_1, local_1); {escape} return;"
    );
    let made = ran_with(&[Pass::Coalesce], STACK, &quiet);
    assert!(!mentioned(&made, JOIN), "{:?}", made.cfg);
    assert_eq!(given(&made, Var::Local(1)).len(), 2, "{:?}", made.cfg);
    // A call made while the join is still to be copied may read the local through that address.
    let called = format!("{CALLED} Native.DEMO.USE(p1); local_1 = stack_000040_0; Native.DEMO.USE2(local_1, local_1); {escape} return;");
    assert!(mentioned(
        &ran_with(&[Pass::Coalesce], STACK, &called),
        JOIN
    ));
    // On the path where the join is never copied, the address still reaches what the local held.
    let uncopied = format!("{CALLED} if (((as_u32(p1) == 0))) {{ local_1 = stack_000040_0; Native.DEMO.USE(local_1); }} else {{ }} {escape} return;");
    assert!(mentioned(
        &ran_with(&[Pass::Coalesce], STACK, &uncopied),
        JOIN
    ));
}
