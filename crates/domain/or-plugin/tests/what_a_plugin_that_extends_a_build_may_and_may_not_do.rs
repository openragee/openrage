//! A validator and an emitter get a plan in and give findings and files out, and reach nothing else.
//!
//! The guests are WAT written beside the assertion. Each refusal here is a case in which the host
//! would otherwise keep what a guest handed it without having looked.

use or_plugin::extension::{self, MAX_PLAN};
use or_plugin::{Capability, Grants, HostError, Limits, Status};

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("the fixture must be valid WAT")
}

fn granting(capabilities: &[Capability]) -> Grants {
    capabilities
        .iter()
        .fold(Grants::none(), |grants, c| grants.granting(*c))
}

/// `bytes` as a WAT data segment at `at`.
fn data(at: usize, bytes: &[u8]) -> String {
    let escaped: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
    format!("(data (i32.const {at}) \"{escaped}\")")
}

const IMPORTS: &str = r#"
  (import "openrage" "plan_size" (func $plan_size (param i32) (result i32)))
  (import "openrage" "read_plan" (func $read_plan (param i32 i32 i32) (result i32)))
  (import "openrage" "report" (func $report (param i32 i32 i32 i32 i32 i32 i32) (result i32)))
  (import "openrage" "add_file" (func $add_file (param i32 i32 i32 i32) (result i32)))
"#;

const READ_PLAN: &str =
    r#"(import "openrage" "read_plan" (func $read_plan (param i32 i32 i32) (result i32)))"#;

fn reading_reporting_and_adding() -> Grants {
    granting(&[
        Capability::ReadPlan,
        Capability::ReportFindings,
        Capability::AddFiles,
    ])
}

/// A validator that reads the whole plan into memory at 1024 and reports it back as the message.
fn echo_validator() -> Vec<u8> {
    wasm(&format!(
        r#"(module {IMPORTS}
  (memory (export "memory") 2)
  {code}
  (func (export "validate")
    (drop (call $plan_size (i32.const 16)))
    (if (i32.ne (call $read_plan (i32.const 0) (i32.const 1024) (i32.load (i32.const 16))) (i32.const 0))
      (then unreachable))
    (if (i32.ne (call $report (i32.const 64) (i32.const 10) (i32.const 2) (i32.const 0) (i32.const 0)
                              (i32.const 1024) (i32.load (i32.const 16))) (i32.const 0))
      (then unreachable))))"#,
        code = data(64, b"pack.empty")
    ))
}

#[test]
fn a_plugin_that_extends_a_build_gets_neither_a_document_nor_a_write_gate() {
    let extending = [
        Capability::ReadPlan,
        Capability::ReadPack,
        Capability::ReportFindings,
        Capability::SuggestFixes,
        Capability::AddFiles,
    ];
    for capability in extending {
        assert!(capability.extends_a_build());
        assert!(
            !capability.writes(),
            "{capability:?} adds to a plan or suggests a change, which is written only when the user builds or accepts it"
        );
        assert!(!capability.adds_to_the_editor());
    }
    for capability in Capability::ALL {
        if !extending.contains(&capability) {
            assert!(
                !capability.extends_a_build(),
                "{capability:?} is not one of the five"
            );
        }
    }
}

#[test]
fn a_plan_over_the_most_a_guest_is_handed_is_not_run() {
    let plan = vec![b' '; MAX_PLAN + 1];
    let refused = extension::validate(
        &echo_validator(),
        &reading_reporting_and_adding(),
        Limits::default(),
        &plan,
    )
    .expect_err("the plan is too large");
    assert!(matches!(&refused, HostError::Guest(why) if why.contains("at most")));
}

#[test]
fn a_read_past_the_end_of_the_plan_writes_nothing_and_says_so() {
    let reader = wasm(&format!(
        r#"(module {READ_PLAN}
  (memory (export "memory") 1)
  (func (export "validate")
    (i32.store8 (i32.const 100) (i32.const 77))
    (drop (call $read_plan (i32.const 2) (i32.const 100) (i32.const 5)))
    (if (i32.ne (i32.load8_u (i32.const 100)) (i32.const 77)) (then unreachable))))"#
    ));
    let found = extension::validate(
        &reader,
        &granting(&[Capability::ReadPlan]),
        Limits::default(),
        b"abcd",
    )
    .expect("the guest ran to its end, so the buffer was left as it was");
    assert_eq!(found.failures.len(), 1);
    assert_eq!(found.failures[0].status, Status::BadArgument);
    assert_eq!(found.failures[0].function, "read_plan");
}

#[test]
fn a_guest_that_traps_or_spins_hands_over_nothing() {
    let trapping = wasm(&format!(
        r#"(module {IMPORTS}
  (memory (export "memory") 1)
  {a}{m}
  (func (export "validate")
    (drop (call $report (i32.const 0) (i32.const 1) (i32.const 2)
                        (i32.const 0) (i32.const 0) (i32.const 8) (i32.const 1)))
    unreachable))"#,
        a = data(0, b"a"),
        m = data(8, b"m"),
    ));
    let trapped = extension::validate(
        &trapping,
        &reading_reporting_and_adding(),
        Limits::default(),
        b"{}",
    )
    .expect_err("a trap ends the run");
    assert!(matches!(trapped, HostError::Guest(_)), "{trapped}");

    let spinning = wasm(&format!(
        r#"(module {IMPORTS}
  (memory (export "memory") 1)
  (func (export "validate") (loop $forever (br $forever))))"#
    ));
    let stopped = extension::validate(
        &spinning,
        &reading_reporting_and_adding(),
        Limits {
            fuel: Some(50_000),
            ..Limits::default()
        },
        b"{}",
    )
    .expect_err("fuel ends a spin");
    assert!(matches!(stopped, HostError::Guest(_)), "{stopped}");
}
