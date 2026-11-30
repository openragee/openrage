//! A data XML body of a GTA VI archive, read through GTA VI's library where one is installed.

use std::path::Path;

use crate::state::{document_io, DocPayload, MetaDocument};

/// What text `bytes` of a GTA VI archive open as: XML through GTA VI's library where one is installed.
pub(crate) fn payload(path: &Path, bytes: Vec<u8>) -> DocPayload {
    crate::state::meta_schema();
    let Some(library) = or_io::meta::names_library().filter(|_| is_xml(&bytes)) else {
        return document_io::text_payload(path, bytes);
    };
    match or_io::meta::instance::parser::parse_typed_or_tree(library, &bytes) {
        Ok((instance, untyped)) => {
            DocPayload::Meta(MetaDocument::from_gta_vi_xml(bytes, instance, untyped))
        }
        Err(_) => document_io::text_payload(path, bytes),
    }
}

/// Whether `bytes` are XML: `<` and a name or `?` after an optional byte order mark and white space.
fn is_xml(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let start = text.iter().position(|b| !b.is_ascii_whitespace());
    match start.and_then(|at| text.get(at..at + 2)) {
        Some([b'<', next]) => *next == b'?' || *next == b'_' || next.is_ascii_alphabetic(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    /// A document no structure and no schemaless tree holds opens kept whole, named untyped, and
    /// saves as it came.
    #[test]
    fn a_document_kept_whole_opens_names_its_root_and_saves_as_it_came() {
        let xml = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<or_zq_cycle_data version=\"2\">\n  <Item name=\"a\">text</Item>\n</or_zq_cycle_data>\n"
        )
        .as_bytes()
        .to_vec();
        let library = crate::state::meta_schema();
        let (instance, untyped) =
            or_io::meta::instance::parser::parse_typed_or_tree(library, &xml).expect("it opens");
        assert_eq!(untyped.as_deref(), Some("or_zq_cycle_data"));
        // The writer itself, not the text the document keeps, writes the element back whole.
        let written = or_io::meta::write_meta(&instance).expect("it writes");
        assert_eq!(written.as_bytes(), xml.as_slice());
        let doc = super::MetaDocument::from_gta_vi_xml(xml.clone(), instance, untyped);
        assert_eq!(doc.parse_error, None);
        assert_eq!(doc.gta6_untyped_elements, 1);
        assert_eq!(doc.to_bytes().expect("it saves"), xml);
    }
}
