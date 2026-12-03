//! Nothing the create-new menu offers refuses when it is clicked.
//!
//! The menu does not have its own opinion. `kinds::creatable()` asks
//! [`why_not_authorable`](super::document_io::why_not_authorable), which reports
//! the error of the same `author_blank` that `empty_file_bytes_for_kind` runs, so
//! the two cannot drift. ⚠ Asking only whether a handler exists —
//! `handler_for(resource, Gen8).is_some()` — says nothing of whether the click
//! succeeds.

use crate::state::document_io::empty_file_bytes_for_kind;
use crate::state::kinds;
use crate::state::DocumentKind;

/// Every enabled row is attempted for real.
#[test]
fn nothing_offered_would_refuse_if_clicked() {
    let offered: Vec<DocumentKind> = kinds::creatable()
        .into_iter()
        .filter(|row| row.available())
        .map(|row| row.info.kind)
        .collect();
    assert!(
        !offered.is_empty(),
        "the menu offers nothing at all, so the query has stopped working"
    );

    for kind in &offered {
        let outcome = empty_file_bytes_for_kind(*kind);
        let bytes = outcome.unwrap_or_else(|e| {
            panic!(
                "the menu offers .{} and authoring one fails: {e}\n\n\
                 This is the defect R28 and R29 both describe. The menu and the \
                 attempt must ask `why_not_authorable`, not two different \
                 questions.",
                kind.extension()
            )
        });
        assert!(
            !bytes.is_empty(),
            ".{} authored to zero bytes",
            kind.extension()
        );
    }
    eprintln!("\n=== {} row(s) offered ===", offered.len());
}

/// Shown and disabled, not hidden: a greyed row carries its reason, where a vanished one teaches nothing.
#[test]
fn an_unavailable_row_is_still_listed_with_its_reason() {
    let rows = kinds::creatable();

    let unavailable: Vec<&kinds::Creatable> = rows.iter().filter(|r| !r.available()).collect();
    assert!(
        !unavailable.is_empty(),
        "`.fxc` is read-only, so a row must be unavailable; none is, so the \
         verdict has stopped being asked"
    );
    for row in unavailable {
        assert!(
            row.unavailable.as_deref().is_some_and(|r| r.len() > 20),
            ".{}: an unavailable row needs a sentence, not a flag — it is rendered \
             as hover text on a disabled button",
            row.info.kind.extension()
        );
    }

    // And the menu renders them that way rather than filtering them out.
    let menu = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/panels/hierarchy/mod.rs"),
    )
    .expect("hierarchy/mod.rs");
    assert!(
        menu.contains("add_enabled(row.available()") && menu.contains("on_disabled_hover_text"),
        "the menu must disable and explain rather than skip. A `filter` here would \
         satisfy every assertion above and still teach the user nothing."
    );
}
