//! What a plugin can read, what it can change, and the gates a change passes
//! before it is kept.
//!
//! ⚠ A reader that tolerates what the engine does not lets a file read back
//! identically here while the game misreads it, and a plugin's author has never
//! read the format. So a patch passes the grant, the application's edit mode
//! and the pack's structural refusal, then the format's own save check on
//! the patched bytes, and a refusal at any of them
//! leaves the document byte-identical.

use or_io::desc::value::ScalarValue;
use or_io::desc::{CountSource, FieldRepr, Pack, PackField, PackType, Pointee, Scalar};
use or_plugin::Document;
use or_plugin::{host, Status, WouldBeInvalid};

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

/// A root with a counted run behind a pointer, a null child, and scalars.
fn pack() -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(PackType {
        name: "Root".into(),
        size: 0x20,
        fields: vec![
            field(
                "count",
                0x00,
                FieldRepr::Scalar(Scalar::Int(or_io::desc::IntWidth::U32)),
            ),
            field("ratio", 0x04, FieldRepr::Scalar(Scalar::F32)),
            field("skinned", 0x08, FieldRepr::Scalar(Scalar::Bool)),
            field(
                "items",
                0x10,
                FieldRepr::Ptr(Pointee::Many {
                    type_name: Some("Item".into()),
                    count: CountSource::Field("count".into()),
                    element_size: Some(8),
                }),
            ),
            field(
                "child",
                0x18,
                FieldRepr::Ptr(Pointee::One {
                    type_name: "Item".into(),
                }),
            ),
        ],
        selector: None,
    });
    pack.types.push(PackType {
        name: "Item".into(),
        size: 8,
        fields: vec![
            field(
                "id",
                0x00,
                FieldRepr::Scalar(Scalar::Int(or_io::desc::IntWidth::U32)),
            ),
            field("weight", 0x04, FieldRepr::Scalar(Scalar::F32)),
        ],
        selector: None,
    });
    pack
}

const ITEMS_AT: usize = 0x20;
const VIRTUAL_SIZE: usize = 0x40;

/// Three items at `ITEMS_AT`, a null `child`, `ratio` 2.5.
fn document() -> Vec<u8> {
    let mut bytes = vec![0u8; VIRTUAL_SIZE];
    bytes[0x00..0x04].copy_from_slice(&3u32.to_le_bytes());
    bytes[0x04..0x08].copy_from_slice(&2.5f32.to_le_bytes());
    bytes[0x08] = 1;
    bytes[0x10..0x18].copy_from_slice(&(0x5000_0000u64 + ITEMS_AT as u64).to_le_bytes());
    for index in 0..3u32 {
        let at = ITEMS_AT + index as usize * 8;
        bytes[at..at + 4].copy_from_slice(&(100 + index).to_le_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&(index as f32).to_le_bytes());
    }
    bytes
}

#[test]
fn a_refused_patch_leaves_the_document_byte_identical() {
    let pack = pack();
    let before = document();
    let mut bytes = before.clone();

    let denied = host::patch_field(
        &pack,
        &mut bytes,
        VIRTUAL_SIZE,
        host::Site::new("Root", 0, "ratio"),
        ScalarValue::F32(9.75),
        &WouldBeInvalid("a switch distance must not exceed the one before it".into()),
    )
    .expect_err("the check refused");

    assert_eq!(denied.status, Status::Refused);
    assert!(
        denied.because.contains("must not exceed"),
        "the format's own sentence reaches the user: {denied}"
    );
    assert_eq!(
        bytes, before,
        "⚠ every byte. The patch is applied so the check has something to judge \
         and undone when it refuses, and 'undone' has to mean identical — a \
         refusal that left four bytes changed is a write nobody consented to."
    );
}

/// `AcceptsAnything` throws the format's own validation away, so only tests may
/// use it.
#[test]
fn nothing_in_the_tree_accepts_any_document() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the workspace root is three above or-plugin");

    let mut callers = Vec::new();
    for dir in ["src", "crates"] {
        walk(&root.join(dir), &mut |path| {
            if path.components().any(|c| c.as_os_str() == "tests") {
                return;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                return;
            };
            for (line_number, line) in text.lines().enumerate() {
                let trimmed = line.trim_start();
                // ⚠ Naming it is not using it: a comment explaining why it
                // exists, a re-export, and the declaration itself all say the
                // word. What this is looking for is a call site.
                if trimmed.starts_with("//")
                    || trimmed.starts_with("use ")
                    || trimmed.starts_with("pub use ")
                    || trimmed.starts_with("pub struct AcceptsAnything")
                    || trimmed.starts_with("impl SaveCheck for AcceptsAnything")
                {
                    continue;
                }
                if line.contains("AcceptsAnything") {
                    callers.push(format!("{}:{}", path.display(), line_number + 1));
                }
            }
        });
    }

    assert!(
        callers.is_empty(),
        "these use `AcceptsAnything` outside a test: {callers:?}\n\n\
         It exists for a tool with no format knowledge to apply. The application \
         has the format's own save check, and a plugin writing through this instead is \
         the corruption surface the whole gate exists to prevent."
    );
}

/// A whole-document read would build a tree proportional to the file, in the
/// host's memory, at a guest's request.
#[test]
fn the_host_reads_one_field_and_never_a_document() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in ["host.rs", "runtime.rs"] {
        let text = std::fs::read_to_string(src.join(file)).expect("a module of this crate");
        // Code only: a scan that could not tell an explanation from a call would
        // forbid a comment saying why the call is absent.
        let code: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in ["read_value", "or_io::desc::read", "value::read"] {
            assert!(
                !code.contains(forbidden),
                "`src/{file}` names `{forbidden}`. A whole-document read is a host \
                 allocation proportional to the file that a guest can ask for in \
                 one call; the surface is one hop at a time so that it cannot."
            );
        }
    }
}

fn walk(dir: &std::path::Path, visit: &mut impl FnMut(&std::path::Path)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            walk(&path, visit);
        } else if path.extension().is_some_and(|e| e == "rs") {
            visit(&path);
        }
    }
}

/// The `Document` split is a type, not a flag.
#[test]
fn a_document_a_host_only_shares_cannot_be_lent_for_writing() {
    let bytes = document();
    let shared = Document::ReadOnly(&bytes);
    assert_eq!(shared.bytes().len(), VIRTUAL_SIZE);
}
