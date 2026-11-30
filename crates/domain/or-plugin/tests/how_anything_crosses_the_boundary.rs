//! What crossing the boundary costs, and what it refuses.
//!
//! A status is not an answer: a `-1` refusal from a function whose success is a
//! field count makes "you may not ask" and "there are no fields" the same bits.
//! Every guest here checks the status it got against a named
//! [`Status`](or_plugin::Status) and traps on anything else, so the
//! distinctions are asserted from the side that has to act on them.
//!
//! ⚠ A host-side allocation or stack overflow happens inside a host call, where
//! WebAssembly's isolation is not in the loop; the decoder's caps bound both.

use or_io::desc::{
    FieldRepr, IntWidth, Pack, PackEnum, PackField, PackType, PackVariant, Pointee, Scalar, Value,
};
use or_plugin::abi::{self, tag, CodecError, Status, MAX_DEPTH, MAX_ENCODED};
use or_plugin::{
    AcceptsAnything, AlwaysWritable, Capability, Grants, Limits, Runtime, Session, Subject,
};

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("the fixture must be valid WAT")
}

fn field(name: &str, offset: usize, repr: FieldRepr) -> PackField {
    PackField {
        name: name.into(),
        offset,
        repr,
        space: None,
        bits: Vec::new(),
        note: None,
    }
}

/// A root type with one field of each shape the boundary has an answer for, and
/// one it does not.
fn pack() -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.enums.push(PackEnum {
        name: "BoundType".into(),
        width: IntWidth::U32,
        variants: vec![PackVariant {
            name: "Geometry".into(),
            value: 4,
            note: None,
        }],
    });
    pack.types.push(PackType {
        name: "Root".into(),
        size: 0x20,
        fields: vec![
            field("count", 0x00, FieldRepr::Scalar(Scalar::Int(IntWidth::U32))),
            field("ratio", 0x04, FieldRepr::Scalar(Scalar::F32)),
            field("skinned", 0x08, FieldRepr::Scalar(Scalar::Bool)),
            field(
                "bound_type",
                0x0C,
                FieldRepr::Enum {
                    type_name: "BoundType".into(),
                    width: IntWidth::U32,
                },
            ),
            // Not a scalar, so the boundary refuses it rather than approximating
            // it.
            field(
                "elsewhere",
                0x10,
                FieldRepr::Ptr(Pointee::One {
                    type_name: "Root".into(),
                }),
            ),
        ],
        selector: None,
    });
    pack
}

/// `count` = 7, `ratio` = 2.5, `skinned` = 1, `bound_type` = 4.
fn document() -> Vec<u8> {
    let mut bytes = vec![0u8; 0x20];
    bytes[0x00..0x04].copy_from_slice(&7u32.to_le_bytes());
    bytes[0x04..0x08].copy_from_slice(&2.5f32.to_le_bytes());
    bytes[0x08] = 1;
    bytes[0x0C..0x10].copy_from_slice(&4u32.to_le_bytes());
    bytes
}

fn run(
    guest: &str,
    pack: &Pack,
    document: &[u8],
) -> Result<or_plugin::Outcome, or_plugin::HostError> {
    Runtime::new(Limits::default()).run(
        &wasm(guest),
        "go",
        Subject::reading(pack, "Root", document, document.len()),
        Grants::default(),
        AlwaysWritable,
        &AcceptsAnything,
    )
}

/// The guest owns the buffer, the host writes into it, and the guest decodes
/// the tag and the payload itself.
#[test]
fn a_name_crosses_in_and_a_described_value_crosses_out() {
    // "Root" at 0, "ratio" at 8; length slot at 32; the answer at 40.
    let guest = format!(
        r#"(module
             (import "openrage" "field_value"
               (func $value (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)))
             (memory (export "memory") 1)
             (data (i32.const 0) "Root")
             (data (i32.const 8) "ratio")
             (func (export "go")
               (if (i32.ne
                     (call $value (i32.const 0) (i32.const 4) (i32.const 0)
                                  (i32.const 8) (i32.const 5)
                                  (i32.const 40) (i32.const 64) (i32.const 32))
                     (i32.const {ok}))
                 (then unreachable))
               ;; five bytes: one tag and a little-endian f32
               (if (i32.ne (i32.load (i32.const 32)) (i32.const 5)) (then unreachable))
               (if (i32.ne (i32.load8_u (i32.const 40)) (i32.const {f32_tag})) (then unreachable))
               (if (f32.ne (f32.load (i32.const 41)) (f32.const 2.5)) (then unreachable))))"#,
        ok = Status::Ok.code(),
        f32_tag = tag::F32,
    );

    let outcome = run(&guest, &pack(), &document()).expect(
        "the guest decoded 2.5 out of the buffer it lent the host. A trap here means \
         the encoding is not what the document says it is.",
    );
    assert!(
        outcome.failures.is_empty(),
        "nothing was refused: {:?}",
        outcome.failures
    );
}

/// The host writes into guest memory at an address the guest chose, so the
/// bounds check is the host's and the failure has to be one the guest can read.
#[test]
fn a_call_aimed_outside_the_guests_memory_is_refused_rather_than_obeyed() {
    let guest = format!(
        r#"(module
             (import "openrage" "field_count" (func $count (param i32 i32 i32) (result i32)))
             (memory (export "memory") 1)
             (data (i32.const 0) "Root")
             (func (export "go")
               (if (i32.ne (call $count (i32.const 0) (i32.const 4) (i32.const 1000000))
                           (i32.const {bad}))
                 (then unreachable))
               (if (i32.ne (call $count (i32.const 0) (i32.const 4) (i32.const -4))
                           (i32.const {bad}))
                 (then unreachable))
               ;; ⚠ and a name the guest pointed outside its own memory, which is
               ;; the other direction across the same boundary
               (if (i32.ne (call $count (i32.const 1000000) (i32.const 4) (i32.const 8))
                           (i32.const {bad}))
                 (then unreachable))))"#,
        bad = Status::BadArgument.code(),
    );
    run(&guest, &pack(), &document())
        .expect("an out-of-range destination is a refusal the guest reads, not a host panic");
}

/// ⚠ The decoder runs on the host's stack inside a host call, so without the
/// cap a hostile guest's nesting crashes the host; WebAssembly does not prevent
/// it.
#[test]
fn a_value_nested_past_the_depth_cap_is_refused_rather_than_overflowing() {
    let deep = 10_000;
    let mut bytes = Vec::new();
    for _ in 0..deep {
        bytes.push(tag::ARRAY);
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.push(0);
    }
    bytes.push(tag::BOOL);
    bytes.push(1);

    assert_eq!(abi::decode(&bytes), Err(CodecError::TooDeep));

    // And the encoder has the same bound, so the host cannot build one either.
    let mut tree = Value::boolean(true);
    for _ in 0..(MAX_DEPTH + 2) {
        tree = Value::Array {
            elements: vec![tree],
            capacity: None,
        };
    }
    assert_eq!(abi::encode(&tree), Err(CodecError::TooDeep));
}

/// A decoder that trusted the count would reserve four billion `Value`s for
/// nine bytes — a host out-of-memory a guest can ask for. The reservation is
/// capped by what is left to read.
#[test]
fn a_declared_count_does_not_allocate_before_the_bytes_are_there() {
    for tag in [tag::ARRAY, tag::STRUCT] {
        let mut bytes = vec![tag];
        if tag == tag::STRUCT {
            bytes.extend_from_slice(&0u32.to_le_bytes());
        }
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        if tag == abi::tag::ARRAY {
            bytes.push(0);
        }

        let started = std::time::Instant::now();
        let refused = abi::decode(&bytes).expect_err("there are no elements to read");
        assert!(
            matches!(refused, CodecError::Truncated { .. }),
            "{refused:?}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "a count of four billion took {:?} to refuse, which means something \
             sized itself from the count",
            started.elapsed()
        );
    }
}

#[test]
fn an_answer_larger_than_the_cap_is_refused_rather_than_built() {
    let huge = Value::Bytes(vec![0u8; MAX_ENCODED + 1]);
    assert_eq!(abi::encode(&huge), Err(CodecError::TooLarge));
    assert_eq!(CodecError::TooLarge.status(), Status::TooLarge);

    let fits = Value::Bytes(vec![0u8; MAX_ENCODED - 5]);
    assert!(
        abi::encode(&fits).is_ok(),
        "one under the cap still crosses"
    );
}

/// A refusal that says "update OpenRage" or "rebuild the plugin" is only actionable if the versions it
/// refused against are written where the author reads, so the document and the constants must not
/// drift apart.
#[test]
fn the_document_a_plugin_author_reads_states_the_versions_the_host_implements() {
    let doc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/reference/Plugin_ABI.md"),
    )
    .expect("docs/reference/Plugin_ABI.md is the author-facing half of this ABI");

    assert!(
        doc.contains(&format!("ABI version {}", or_plugin::ABI_VERSION)),
        "the document must state `ABI version {}`, which is the newest the host implements",
        or_plugin::ABI_VERSION
    );
    assert!(
        doc.contains("an older plugin still loads"),
        "and it must say the policy out loud: a version number with no stated \
         policy reads as a promise"
    );
    assert!(
        doc.contains(&format!("`OLDEST_ABI` ({})", or_plugin::OLDEST_ABI))
            && doc.contains(&format!("`ABI_VERSION` ({})", or_plugin::ABI_VERSION)),
        "and the oldest version the host still runs, beside the newest"
    );
    // ⚠ A capability a newer version added is named with the version that added it, or an author
    // cannot tell what a manifest of the older one may want.
    for capability in Capability::ALL.into_iter().filter(|c| c.since() > 0) {
        let key = format!("`{}`", capability.key());
        let line = doc
            .lines()
            .find(|line| line.starts_with('|') && line.contains(&key))
            .unwrap_or_else(|| panic!("{key} is in no table of the document"));
        assert!(
            line.contains(&format!("(ABI {})", capability.since())),
            "{key} is added by version {} and its row does not say so: {line}",
            capability.since()
        );
    }

    for status in Status::ALL {
        assert!(
            doc.contains(status.key()),
            "`{}` is a status a guest can receive and the document does not name it",
            status.key()
        );
    }

    // ⚠ A function a plugin author can import is named, with the key of the
    // capability that buys it, or the document describes a smaller host.
    for name in Runtime::functions_for(&Grants::trusted_with_everything()) {
        assert!(
            doc.contains(&format!("`{name}`")),
            "`{name}` is a host function and the document does not name it"
        );
        let capability = Runtime::capability_for(name).expect("every function has a capability");
        assert!(
            doc.contains(&format!("`{}`", capability.key())),
            "`{}` buys `{name}` and the document does not name its key",
            capability.key()
        );
    }
    for name in Session::functions_for(&Grants::trusted_with_everything()) {
        assert!(
            doc.contains(&format!("`{name}`")),
            "`{name}` is a host function of a session and the document does not name it"
        );
        let capability = Session::capability_for(name).expect("every function has a capability");
        assert!(
            doc.contains(&format!("`{}`", capability.key())),
            "`{}` buys `{name}` and the document does not name its key",
            capability.key()
        );
    }
    for name in or_plugin::extension::functions_for(&Grants::trusted_with_everything()) {
        assert!(
            doc.contains(&format!("`{name}`")),
            "`{name}` is a host function of a plugin that extends a build and the document does not name it"
        );
        let capability =
            or_plugin::extension::capability_for(name).expect("every function has a capability");
        assert!(
            doc.contains(&format!("`{}`", capability.key())),
            "`{}` buys `{name}` and the document does not name its key",
            capability.key()
        );
    }
    for export in [or_plugin::extension::VALIDATE, or_plugin::extension::EMIT] {
        assert!(
            doc.contains(&format!("`{export}`")),
            "`{export}` is an export of a plugin that extends a build and the document does not name it"
        );
    }
    for export in ["register", "draw_panel", "run_command", "picked"] {
        assert!(
            doc.contains(&format!("`{export}`")),
            "`{export}` is an export a session calls and the document does not name it"
        );
    }
}
