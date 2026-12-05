//! A bad plugin does not take the editor down, and cannot reach what it was not
//! granted.
//!
//! Guests are WAT here, so what is executed is readable beside the assertion.

use or_io::desc::{FieldRepr, IntWidth, Pack, PackField, PackType, Scalar};
use or_plugin::{
    AcceptsAnything, AlwaysWritable, Capability, Grants, HostError, Limits, Runtime, Subject,
};

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("the fixture must be valid WAT")
}

/// A pack with one type of three fields, so `field_count` has an answer that is
/// not zero or one.
fn pack() -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(PackType {
        name: "Root".into(),
        size: 0x10,
        fields: ["a", "b", "c"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| PackField {
                name: name.into(),
                offset: i * 4,
                repr: FieldRepr::Scalar(Scalar::Int(IntWidth::U32)),
                space: None,
                bits: Vec::new(),
                note: None,
            })
            .collect(),
        selector: None,
    });
    pack
}

const DOCUMENT: &[u8] = &[0u8; 0x10];

fn subject(pack: &Pack) -> Subject<'_> {
    Subject::reading(pack, "Root", DOCUMENT, DOCUMENT.len())
}

/// A guest that reads the field count and drops it, with the memory the answer
/// is written into.
const READS_THE_COUNT: &str = r#"(module
     (import "openrage" "field_count" (func $count (param i32 i32 i32) (result i32)))
     (memory (export "memory") 1)
     (data (i32.const 0) "Root")
     (func (export "go") (drop (call $count (i32.const 0) (i32.const 4) (i32.const 8)))))"#;

/// A guest that tries to change `a`. The encoded value is a `u32` of 7 — tag
/// `0x01` and sixteen little-endian bytes, which is what [`or_plugin::encode`]
/// produces for an integer.
const WRITES_A_FIELD: &str = r#"(module
     (import "openrage" "patch_field"
       (func $patch (param i32 i32 i32 i32 i32 i32 i32) (result i32)))
     (memory (export "memory") 1)
     (data (i32.const 0) "Root")
     (data (i32.const 8) "a")
     (data (i32.const 16) "\01\07\00\00\00\00\00\00\00\00\00\00\00\00\00\00\00")
     (func (export "go")
       (drop (call $patch (i32.const 0) (i32.const 4) (i32.const 0)
                          (i32.const 8) (i32.const 1)
                          (i32.const 16) (i32.const 17)))))"#;

#[test]
fn a_guest_that_traps_does_not_take_the_host_with_it() {
    let pack = pack();
    let runtime = Runtime::new(Limits::default());

    // `unreachable` is what `panic!` compiles to in WASM.
    let guest = wasm(r#"(module (func (export "go") unreachable))"#);

    let outcome = runtime.run(
        &guest,
        "go",
        subject(&pack),
        Grants::default(),
        AlwaysWritable,
        &AcceptsAnything,
    );

    let error = outcome.expect_err(
        "a guest executing `unreachable` must fail. If this ever succeeds, the trap \
         is being swallowed and a broken plugin looks like a working one.",
    );
    assert!(
        matches!(error, HostError::Guest(_)),
        "a trap is a guest failure, not a host one: {error:?}"
    );
    assert!(
        error.to_string().contains("unreachable"),
        "the reason must reach the user — a plugin that 'failed' with no cause is \
         unreportable: {error}"
    );

    // The host is intact: the same runtime runs a well-behaved guest after.
    let good = wasm(READS_THE_COUNT);
    let after = runtime
        .run(
            &good,
            "go",
            subject(&pack),
            Grants::default(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect("the host survived the trap and still runs guests");
    assert!(!after.touched);
}

#[test]
fn a_guest_cannot_crash_the_host_by_any_of_the_usual_means() {
    let pack = pack();
    let runtime = Runtime::new(Limits::default());

    let misbehaviours: Vec<(&str, &str)> = vec![
        (
            "an explicit trap",
            r#"(module (func (export "go") unreachable))"#,
        ),
        (
            "division by zero",
            r#"(module (func (export "go") (drop (i32.div_s (i32.const 1) (i32.const 0)))))"#,
        ),
        (
            "an out-of-bounds store",
            r#"(module (memory 1) (func (export "go") (i32.store (i32.const 1000000) (i32.const 1))))"#,
        ),
        (
            "unbounded recursion",
            r#"(module (func $f (export "go") (call $f)))"#,
        ),
    ];

    for (what, wat) in misbehaviours {
        let error = runtime
            .run(
                &wasm(wat),
                "go",
                subject(&pack),
                Grants::default(),
                AlwaysWritable,
                &AcceptsAnything,
            )
            .expect_err(&format!("{what} must fail rather than succeed"));
        assert!(
            matches!(error, HostError::Guest(_)),
            "{what} must arrive as a guest failure: {error:?}"
        );
        eprintln!("=== {what}: {error} ===");
    }

    let good = wasm(r#"(module (func (export "go")))"#);
    runtime
        .run(
            &good,
            "go",
            subject(&pack),
            Grants::none(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect("four misbehaving guests later, the host still runs one");
}

/// A plugin is shipped compiled: WAT text is refused, so the host carries no text parser.
#[test]
fn wat_text_is_not_a_module() {
    let pack = pack();
    let error = Runtime::new(Limits::default())
        .run(
            br#"(module (func (export "go")))"#,
            "go",
            subject(&pack),
            Grants::none(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect_err("WAT text must be refused rather than compiled");
    assert!(
        matches!(error, HostError::NotAModule(_)),
        "WAT text must arrive as not a module: {error:?}"
    );
}

/// Trap isolation does not cover a guest that hangs; fuel does.
#[test]
fn a_guest_that_spins_is_stopped_rather_than_waited_for() {
    let pack = pack();
    let runtime = Runtime::new(Limits {
        fuel: Some(100_000),
        ..Limits::default()
    });

    let spinner = wasm(r#"(module (func (export "go") (loop br 0)))"#);
    let started = std::time::Instant::now();
    let error = runtime
        .run(
            &spinner,
            "go",
            subject(&pack),
            Grants::default(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect_err("an unbounded loop must be stopped");
    let took = started.elapsed();

    eprintln!("\n=== a spinning guest was stopped in {took:?}: {error} ===");
    assert!(
        took < std::time::Duration::from_secs(5),
        "it took {took:?}, which is not a bound — a guest that freezes the editor \
         for five seconds has defeated the purpose even though it did not crash it"
    );
    assert!(
        error.to_string().contains("fuel"),
        "the reason must say it ran out of budget rather than that it failed, \
         because the two need different answers from a user: {error}"
    );
}

/// The guest fails at instantiation, enforced by WebAssembly's import resolution
/// rather than by a check inside a registered function.
#[test]
fn an_ungranted_capability_has_no_function_to_call() {
    let pack = pack();
    let runtime = Runtime::new(Limits::default());

    // A guest that wants to edit, with only the default grant.
    let editor = wasm(WRITES_A_FIELD);

    let error = runtime
        .run(
            &editor,
            "go",
            subject(&pack),
            Grants::default(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect_err("the default grant does not buy `patch_field`");

    match error {
        HostError::Unresolved { import, needs } => {
            assert_eq!(import, "patch_field");
            assert_eq!(
                needs,
                Some(Capability::EditOpenDocument),
                "⚠ the refusal must name the capability, so a host can offer the \
                 grant rather than a stack trace"
            );
        }
        other => panic!(
            "an ungranted capability must be an unresolved import, not {other:?}. If \
             it ever becomes a runtime refusal, the function is being registered \
             regardless of the grant — which is the shape this design exists to \
             avoid."
        ),
    }

    // The same guest, granted and on a document its host can lend, links and runs.
    let granted = Grants::default().granting(Capability::EditOpenDocument);
    let mut bytes = DOCUMENT.to_vec();
    let outcome = runtime
        .run(
            &editor,
            "go",
            Subject::editing(&pack, "Root", &mut bytes, DOCUMENT.len()),
            granted,
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect("granted, it links");
    assert!(outcome.touched, "and it did the thing it asked to do");
    assert_eq!(
        u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
        7,
        "and the change reached the document"
    );
}

#[test]
fn a_guest_cannot_grow_linear_memory_past_its_page_limit() {
    let pack = pack();
    let limits = Limits {
        memory_pages: 2,
        ..Limits::default()
    };
    let runtime = Runtime::new(limits);

    // Declaring more initial pages than `memory_pages` is refused at instantiation.
    let too_big = wasm(r#"(module (memory 4) (func (export "go")))"#);
    let err = runtime
        .run(
            &too_big,
            "go",
            subject(&pack),
            Grants::default(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect_err("initial memory past memory_pages must be refused");
    assert!(matches!(err, HostError::Guest(_)), "{err:?}");

    // Growing past `memory_pages` at runtime returns -1 (so trapping on `-1` fires).
    let grower = wasm(
        r#"(module
             (memory 1)
             (func (export "go")
               (if (i32.eq (memory.grow (i32.const 3)) (i32.const -1))
                 (then unreachable))))"#,
    );
    let err = runtime
        .run(
            &grower,
            "go",
            subject(&pack),
            Grants::default(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect_err("memory.grow past memory_pages must return -1");
    assert!(matches!(err, HostError::Guest(_)), "{err:?}");
}
