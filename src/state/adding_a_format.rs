//! What does it actually cost to add a format?
//!
//! [What a format costs the app](../../docs/reference/Crate_Reference.md#what-a-format-costs-the-app) sets a gate, and it is
//! the same shape as the one the title reorganization set: *a format
//! registered at runtime is fully usable in the editor, with no lines added to
//! `src/`*. That claim is the definition of done for the whole section, and
//! this file is what checks it — by declaring a format here, touching nothing
//! else, and seeing how far it gets.
//!
//! It is modelled directly on
//! [`crates/title/or-title/tests/adding_a_title.rs`](../../crates/title/or-title/tests/adding_a_title.rs),
//! which does the same for titles and is the standing proof that adding one
//! costs what it claims.
//!
//! # Why this is in `src/` and not in `tests/`
//!
//! `adding_a_title.rs` is an integration test because `or-title` is a library.
//! The `openrage` package has **no library target** — it is two binaries — so
//! an integration test cannot reach `DocumentKind`, `DocPayload` or
//! `document_io` at all. The suite therefore has to be a `#[cfg(test)]` module
//! compiled into the binary, and the claim it checks is about *production*
//! lines: registering a format must not add an arm, a variant or a row to any
//! file under `src/`. The test proving that is still a test.
//!
//! It lives under `state/` rather than at the crate root because
//! [`super::document_io`] is private to `crate::state`, and opening a document
//! is one of the rungs.
//!
//! # The ladder
//!
//! [`Rung`] is the ordered list of things that have to work, and
//! [`first_missing_rung`] walks it. Stating the gate as a ladder rather than
//! one assertion is what makes a partial result useful: "it stops at
//! [`Rung::Named`]" is a measurement, and "the test fails" is not.
//!
//! # It was red on purpose, and it is green now
//!
//! [`a_synthetic_format_is_fully_usable`] is the gate, and it reaches the top
//! rung. While it did not, it was `#[ignore]`d with the rung named in the
//! ignore message and a second test pinned that rung green, so the day the
//! gap closed was a red test rather than a discovery. Both are gone; the pair
//! is worth copying for the next gate that lands before the thing it gates.

use std::sync::Once;

use or_io::container::resource::ResourceType;
use or_io::Generation;

use super::format_handlers::{self as formats, FormatHandler, FormatId, Tier};
use super::{capabilities, kinds, payload_handlers, DocPayload, DocumentKind};

const EXTENSION: &str = "orsynthetic";

/// ⚠ **The builtin extension the synthetic registration replaces, and it has
/// to keep it.** A handler registered over a builtin `FormatId` replaces its
/// whole row, extensions included, so listing only [`EXTENSION`] takes
/// `.ypm` out of the live registry for the rest of the process — and
/// `from_path`, the Open dialog and `openable_extensions` all read it from
/// there.
const BUILTIN_EXTENSION: &str = "ypm";

/// ⚠ The stand-in has to be a resource type the editor does **not** name a
/// kind for, or registering over it collides with a builtin. `Ypm` is a
/// registered resource a retail install ships zero of.
const RESOURCE: ResourceType = ResourceType::Ypm;

#[derive(Debug, PartialEq, Eq)]
struct SyntheticDocument {
    byte_count: usize,
}

fn register_synthetic_format() -> FormatId {
    static REGISTER: Once = Once::new();
    let id = FormatId::new(RESOURCE, Generation::Gen8);
    REGISTER.call_once(|| {
        formats::register_at(
            Tier::Preferred,
            FormatHandler {
                id,
                extensions: &[BUILTIN_EXTENSION, EXTENSION],
            },
        );

        payload_handlers::register_at(
            Tier::Preferred,
            payload_handlers::PayloadHandler {
                id,
                parse: |_path, data| {
                    Ok(DocPayload::Registered {
                        format: FormatId::new(RESOURCE, Generation::Gen8),
                        data: std::sync::Arc::new(SyntheticDocument {
                            byte_count: data.len(),
                        }),
                    })
                },
                serialize: |payload, _| {
                    let DocPayload::Registered { data, .. } = payload else {
                        return Err("the synthetic writer was handed another payload".to_string());
                    };
                    let doc = data
                        .downcast_ref::<SyntheticDocument>()
                        .ok_or_else(|| "not a synthetic document".to_string())?;
                    Ok((vec![0u8; doc.byte_count], Vec::new()))
                },
                // ⚠ Non-zero: an empty document that serializes
                // to no bytes is a format the create menu offers and cannot
                // author, which `nothing_offered_would_refuse_if_clicked`
                // refuses.
                empty: || DocPayload::Registered {
                    format: FormatId::new(RESOURCE, Generation::Gen8),
                    data: std::sync::Arc::new(SyntheticDocument { byte_count: 1 }),
                },
            },
        );

        capabilities::register_at(
            Tier::Preferred,
            capabilities::FormatCapabilities {
                selection_summary: Some(synthetic_summary),
                ..capabilities::FormatCapabilities::none(DocumentKind::Registered(RESOURCE))
            },
        );
    });
    id
}

fn synthetic_summary(payload: &DocPayload, _selection: u64) -> String {
    let DocPayload::Registered { data, .. } = payload else {
        return String::new();
    };
    match data.downcast_ref::<SyntheticDocument>() {
        Some(doc) => format!("{} bytes, read by a registered reader", doc.byte_count),
        None => String::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rung {
    Detected,
    Named,
    Opens,
    Described,
}

impl Rung {
    fn what_it_buys(self) -> &'static str {
        match self {
            Rung::Detected => "the file is identified at all",
            Rung::Named => "the Open dialog offers it and a path resolves to a document kind",
            Rung::Opens => "the bytes parse into a document",
            Rung::Described => "a panel can ask what to draw for it",
        }
    }
}

fn first_missing_rung() -> Option<Rung> {
    let probe = std::path::PathBuf::from(format!("probe.{EXTENSION}"));

    match formats::by_extension(EXTENSION).first() {
        Some(found) if found.id.resource == RESOURCE => {}
        _ => return Some(Rung::Detected),
    }

    let Some(kind) = DocumentKind::from_path(&probe) else {
        return Some(Rung::Named);
    };
    if !kinds::openable_extensions().contains(&EXTENSION) {
        return Some(Rung::Named);
    }

    let crypto: std::sync::Arc<dyn or_io::container::RpfCryptoProvider> =
        std::sync::Arc::new(or_io::container::NoOpCryptoProvider::new());
    match super::document_io::parse_payload(&probe, kind, &[], crypto) {
        Ok(payload) if payload.kind() == kind => {}
        _ => return Some(Rung::Opens),
    }

    if capabilities::for_kind(kind).is_none() {
        return Some(Rung::Described);
    }

    None
}

#[test]
fn a_synthetic_format_is_fully_usable() {
    register_synthetic_format();

    if let Some(rung) = first_missing_rung() {
        panic!(
            "a format registered at runtime stops at {rung:?} — {}",
            rung.what_it_buys()
        );
    }
}
