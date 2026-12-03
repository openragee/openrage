//! A GTA VI metadata document's hash values no table names, named by the vocabulary harvested
//! from the archives and marked as from the text, which may be a collision; the tree and what it
//! saves are never changed.

use or_io::meta::binary::hash_index::default_hash_index;
use or_io::meta::binary::{ContainerLayout, MetaLayout};
use or_io::meta::instance::HashedString;

use crate::state::gta6::install::InstallSession;

/// Whether `layout` is GTA VI's table form, P-form or headerless resource.
pub fn meta_names_from_the_text(layout: Option<&MetaLayout>) -> bool {
    match layout.map(|l| &l.container) {
        Some(ContainerLayout::Pso(p)) => p.is_table_form() || p.is_gta_vi(),
        Some(ContainerLayout::Rbm(r)) => r.seal.is_none(),
        _ => false,
    }
}

/// The name the vocabulary holds alone for `hash`, marked as from the text.
pub(crate) fn hash_text_name(install: &InstallSession, hash: u32) -> Option<String> {
    let name = crate::state::gta6_names::name32(install, hash)?;
    Some(tr!("{name} (from the text)", name = name))
}

/// The marked vocabulary name of a hash value no table names.
pub(crate) fn meta_text_name(install: &InstallSession, value: &HashedString) -> Option<String> {
    match value.raw.is_empty() && value.hash != 0 {
        true => hash_text_name(install, value.hash),
        false => None,
    }
}

/// `hash`'s name in the tables, else its marked vocabulary name, else `hash_XXXXXXXX`.
pub(crate) fn hash_name_or_text(install: &InstallSession, hash: u32) -> String {
    let index = default_hash_index();
    match index.lookup(hash) {
        Some(name) => name.to_string(),
        None => hash_text_name(install, hash).unwrap_or_else(|| index.name_or_literal(hash)),
    }
}

/// `xml` as the Text panel shows it: a GTA VI form's named hash values each take a comment, the
/// document's own string first, and a 64-bit value one of its own strings hashes to takes one too.
pub(super) fn shown_xml(
    install: &InstallSession,
    xml: String,
    layout: Option<&MetaLayout>,
    strings: &super::gta6_meta_strings::DocumentStrings,
) -> String {
    let vocabulary = meta_names_from_the_text(layout);
    if !(vocabulary || strings.has_names()) {
        return xml;
    }
    let named = with_text_names(&xml, |hash| {
        (strings.name(hash).map(str::to_owned))
            .or_else(|| vocabulary.then(|| hash_text_name(install, hash)).flatten())
    });
    with_wide_names(&named, |hash| strings.name64(hash).map(str::to_owned))
}

const WIDE: &str = " value=\"";

/// The number a ` value="` attribute's text states and the length through its `"/>`, where the text
/// is all digits and closes the element.
fn wide_value(rest: &str) -> Option<(u64, usize)> {
    let end = rest.find('"')?;
    let digits = &rest[..end];
    let value: u64 = (digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()?;
    rest[end..].starts_with("\"/>").then_some((value, end + 3))
}

/// `xml` with `<!-- name -->` after each `value="N"/>` element whose number `name` names; a reader
/// skips a comment, so the text parses to the same tree.
fn with_wide_names(xml: &str, name: impl Fn(u64) -> Option<String>) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find(WIDE) {
        let (head, tail) = rest.split_at(at + WIDE.len());
        out.push_str(head);
        rest = tail;
        let Some((value, len)) = wide_value(rest) else {
            continue;
        };
        out.push_str(&rest[..len]);
        rest = &rest[len..];
        push_comment(&mut out, name(value));
    }
    out.push_str(rest);
    out
}

/// `<!-- said -->` onto `out`, where there is something to say; a comment holds no `--`.
fn push_comment(out: &mut String, said: Option<String>) {
    if let Some(said) = said.filter(|said| !said.contains("--")) {
        out.push_str("<!-- ");
        out.push_str(&said);
        out.push_str(" -->");
    }
}

/// `rest` past the `<!-- name -->` comment it starts with, else `rest`.
fn past_comment(rest: &str) -> &str {
    (rest.strip_prefix("<!-- "))
        .and_then(|stripped| {
            stripped
                .find(" -->")
                .map(|end| &stripped[end + " -->".len()..])
        })
        .unwrap_or(rest)
}

/// The inverse of [`with_wide_names`].
fn without_wide_names(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find(WIDE) {
        let (head, tail) = rest.split_at(at + WIDE.len());
        out.push_str(head);
        rest = tail;
        if let Some((_, len)) = wide_value(rest) {
            out.push_str(&rest[..len]);
            rest = past_comment(&rest[len..]);
        }
    }
    out.push_str(rest);
    out
}

/// `xml` with `<!-- name -->` after each element text `hash_XXXXXXXX` that `name` names; a
/// reader skips a comment, so the text parses to the same tree.
fn with_text_names(xml: &str, name: impl Fn(u32) -> Option<String>) -> String {
    const LITERAL: &str = ">hash_";
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find(LITERAL) {
        let (head, tail) = rest.split_at(at + LITERAL.len());
        out.push_str(head);
        rest = tail;
        let digits = (rest.get(..8)).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
        let closed = digits.filter(|_| rest.as_bytes().get(8) == Some(&b'<'));
        let Some(hash) = closed.and_then(|d| u32::from_str_radix(d, 16).ok()) else {
            continue;
        };
        out.push_str(&rest[..8]);
        rest = &rest[8..];
        push_comment(&mut out, name(hash));
    }
    out.push_str(rest);
    out
}

/// The inverse of [`with_text_names`] and [`with_wide_names`]: the `<!-- name -->` comments they
/// insert removed, so the bytes are the deterministic document the CLI writes.
pub(super) fn without_text_names(xml: &str) -> String {
    const LITERAL: &str = ">hash_";
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(at) = rest.find(LITERAL) {
        let (head, tail) = rest.split_at(at + LITERAL.len());
        out.push_str(head);
        rest = tail;
        let digits = (rest.get(..8)).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
        if digits.is_none() || rest.as_bytes().get(8) != Some(&b'<') {
            continue;
        }
        out.push_str(&rest[..8]);
        rest = past_comment(&rest[8..]);
    }
    out.push_str(rest);
    without_wide_names(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(hash: u32) -> Option<String> {
        match hash {
            0x0000_00AB => Some("zq_crate (from the text)".to_string()),
            0x0000_00CD => Some("zq--odd".to_string()),
            _ => None,
        }
    }

    #[test]
    fn the_saved_xml_is_the_comment_free_document_whatever_the_vocabulary_shows() {
        let xml = concat!(
            "<Root>\n  <a>hash_000000AB</a>\n  <b>hash_000000EF</b>",
            "\n  <c>hash_000000ab_x</c>\n</Root>\n"
        );
        // Whether or not the vocabulary names a hash, the saved bytes are the same document.
        let shown = with_text_names(xml, named);
        assert_ne!(shown, xml, "the Text panel shows the comment");
        assert_eq!(without_text_names(&shown), xml, "the save drops it");
        assert_eq!(
            without_text_names(xml),
            xml,
            "a document with no comment is untouched"
        );
    }
}
