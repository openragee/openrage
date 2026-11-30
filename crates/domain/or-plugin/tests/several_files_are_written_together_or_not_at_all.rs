//! `write_files` keeps several files of the project as one set: every file or none of them, one call
//! to the embedder's check for the whole set, and a sentence for the guest that says nothing was
//! written. The guests are WAT written beside the assertion. The host never writes a file: what it
//! keeps is handed to the embedder as `Outcome::transaction`, to apply as one step.

use std::cell::RefCell;

use or_io::desc::Pack;
use or_plugin::{
    AcceptsAnything, AlwaysWritable, Capability, FileWrite, Grants, HostError, Limits, Runtime,
    SaveCheck, Status, Subject, Transaction,
};

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("the fixture must be valid WAT")
}

/// `bytes` as a WAT data segment at `at`.
fn data(at: usize, bytes: &[u8]) -> String {
    let escaped: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
    format!("(data (i32.const {at}) \"{escaped}\")")
}

fn writing() -> Grants {
    Grants::none().granting(Capability::WriteFiles)
}

fn set(files: &[(&str, &[u8])]) -> Transaction {
    Transaction {
        files: files
            .iter()
            .map(|(path, bytes)| FileWrite {
                path: (*path).into(),
                bytes: bytes.to_vec(),
            })
            .collect(),
    }
}

const IMPORT: &str = r#"(import "openrage" "write_files" (func $write_files (param i32 i32 i32 i32 i32) (result i32)))"#;

/// A guest whose `go` calls `write_files` once with `set`, and the sentence slot at 8192.
fn writer(set: &Transaction, calls: usize) -> Vec<u8> {
    let bytes = set.encode();
    let call = format!(
        "(drop (call $write_files (i32.const 0) (i32.const {}) (i32.const 8192) (i32.const 512) (i32.const 8704)))",
        bytes.len()
    );
    wasm(&format!(
        r#"(module {IMPORT}
  (memory (export "memory") 2)
  {data}
  (func (export "go") {calls}))"#,
        data = data(0, &bytes),
        calls = call.repeat(calls)
    ))
}

fn pack() -> Pack {
    Pack::new("probe", "gen8")
}

fn run(
    guest: &[u8],
    grants: Grants,
    gate: impl or_plugin::WriteGate,
    check: &dyn SaveCheck,
) -> Result<or_plugin::Outcome, HostError> {
    let pack = pack();
    Runtime::new(Limits::default()).run(
        guest,
        "go",
        Subject::describing(&pack, "Root"),
        grants,
        gate,
        check,
    )
}

/// An embedder that refuses a set holding a file whose bytes are `bad`, and says which, remembering every set it was asked about.
struct RefusesBad {
    asked: RefCell<Vec<Vec<String>>>,
}

impl RefusesBad {
    fn new() -> Self {
        Self {
            asked: RefCell::new(Vec::new()),
        }
    }
}

impl SaveCheck for RefusesBad {
    fn why_the_document_would_be_invalid(&self, _document: &[u8]) -> Option<String> {
        None
    }

    fn why_the_file_would_be_invalid(&self, _file: &[u8]) -> Option<String> {
        None
    }

    fn why_the_files_would_be_invalid(&self, files: &[(&str, &[u8])]) -> Option<String> {
        self.asked
            .borrow_mut()
            .push(files.iter().map(|(path, _)| (*path).to_string()).collect());
        files
            .iter()
            .find(|(_, bytes)| *bytes == b"bad")
            .map(|(path, _)| format!("`{path}` does not read back"))
    }
}

#[test]
fn three_files_with_the_third_failing_write_none_and_the_guest_is_told_so() {
    let three = set(&[("a.txt", b"1"), ("b.txt", b"2"), ("c.txt", b"bad")]);
    let check = RefusesBad::new();

    let outcome = run(&writer(&three, 1), writing(), AlwaysWritable, &check).expect("it runs");

    assert_eq!(
        outcome.transaction, None,
        "a refused set keeps none of its files"
    );
    let [failure] = outcome.failures.as_slice() else {
        panic!("one refusal expected: {:?}", outcome.failures);
    };
    assert_eq!(
        (failure.function, failure.status),
        ("write_files", Status::Refused)
    );
    let said = failure.because.as_deref().expect("a sentence");
    assert!(
        said.contains("no file was written") && said.contains("`c.txt` does not read back"),
        "{said}"
    );
}

#[test]
fn a_path_that_leaves_the_project_or_names_a_file_twice_keeps_nothing() {
    for bad in [
        set(&[("ok.txt", b"1"), ("../outside.txt", b"2")]),
        set(&[("/rooted.txt", b"1")]),
        set(&[("C:/drive.txt", b"1")]),
        set(&[("a/B.txt", b"1"), ("A/b.txt", b"2")]),
        set(&[]),
    ] {
        let outcome = run(
            &writer(&bad, 1),
            writing(),
            AlwaysWritable,
            &AcceptsAnything,
        )
        .expect("it runs");
        assert_eq!(outcome.transaction, None, "{bad:?}");
        assert_eq!(outcome.failures[0].status, Status::Refused, "{bad:?}");
    }
}

#[test]
fn a_run_that_traps_after_the_set_was_kept_hands_the_embedder_nothing() {
    let bytes = set(&[("a.txt", b"1")]).encode();
    let guest = wasm(&format!(
        r#"(module {IMPORT}
  (memory (export "memory") 2)
  {set}
  (func (export "go")
    (drop (call $write_files (i32.const 0) (i32.const {len}) (i32.const 8192) (i32.const 64) (i32.const 8704)))
    unreachable))"#,
        set = data(0, &bytes),
        len = bytes.len()
    ));

    let ran = run(&guest, writing(), AlwaysWritable, &AcceptsAnything);

    assert!(
        matches!(ran, Err(HostError::Guest(_))),
        "a trap returns no outcome, so no file is applied: {ran:?}"
    );
}
