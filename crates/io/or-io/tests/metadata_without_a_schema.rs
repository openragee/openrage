//! Metadata no schema declares: XML opens as the tree the file states, edits
//! and saves back as XML, and a binary `.srl` reads its frames and saves
//! byte-identical.
//!
//! ⚠ The shipped cases are install-gated: `OPENRAGE_GAME_ROOT` names the
//! installs, `;`-separated, and each install's own executable supplies the
//! keys for its `common.rpf`.

use std::path::Path;
use std::sync::Arc;

use or_io::container::rpf::crypto::{extract_keys, Gta5RetailCryptoProvider};
use or_io::container::rpf::RpfArchive;
use or_io::meta::{MetaDocument, SchemaLibrary, SourceFormat, Value};
use or_test_support::{game_roots, skip_install, GAME_ROOT_ENV};

fn open(bytes: &[u8]) -> MetaDocument {
    MetaDocument::parse(&SchemaLibrary::default(), bytes.to_vec())
        .unwrap_or_else(|e| panic!("opens with no schema: {e}"))
}

/// Every entry of the install's `common.rpf` whose path ends with one of `suffixes`.
fn shipped(root: &Path, suffixes: &[&str]) -> Vec<(String, Vec<u8>)> {
    let exe = ["GTA5_Enhanced.exe", "GTA5.exe"]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("no game executable under {}", root.display()));
    let keys = Arc::new(extract_keys(&exe, &|_| {}).expect("keys from the install's executable"));
    let archive = root.join("common.rpf");
    let opened = RpfArchive::open_with(
        &archive,
        Arc::new(Gta5RetailCryptoProvider::new(Arc::clone(&keys))),
    )
    .unwrap_or_else(|e| panic!("{}: {e}", archive.display()));
    opened
        .nodes
        .iter()
        .filter(|n| !n.is_dir())
        .filter(|n| {
            let path = n.path().to_ascii_lowercase();
            suffixes.iter().any(|s| path.ends_with(s))
        })
        .map(|node| {
            let bytes = opened
                .read_entry(node.entry_index())
                .unwrap_or_else(|e| panic!("common.rpf/{}: {e}", node.path()));
            (node.path().to_string(), bytes)
        })
        .collect()
}

#[test]
fn the_shipped_files_no_schema_declares_open_without_one() {
    let what = "images.meta and weather.xml open with no schema";
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(what, format_args!("no install root; set {GAME_ROOT_ENV}"));
        return;
    }
    for root in roots {
        let files = shipped(
            &root,
            &["levels/gta5/images.meta", "levels/gta5/weather.xml"],
        );
        assert_eq!(files.len(), 2, "{}: {files:?}", root.display());
        for (path, bytes) in files {
            let doc = MetaDocument::parse(&SchemaLibrary::default(), bytes)
                .unwrap_or_else(|e| panic!("{path}: {e}"));
            eprintln!(
                "{path}: <{}> with {} fields",
                doc.instance.type_name,
                doc.instance.fields.len()
            );
            assert!(!doc.instance.fields.is_empty(), "{path}: no fields");
            let saved = doc.to_bytes().expect("saves");
            assert_eq!(
                open(&saved).instance,
                doc.instance,
                "{path}: the saved XML reads back differently"
            );
        }
    }
}

#[test]
fn every_shipped_srl_opens_and_a_binary_one_saves_byte_identical() {
    let what = "every .srl in common.rpf opens";
    let roots = game_roots();
    if roots.is_empty() {
        skip_install(what, format_args!("no install root; set {GAME_ROOT_ENV}"));
        return;
    }
    for root in roots {
        let files = shipped(&root, &[".srl"]);
        assert!(!files.is_empty(), "{}: no .srl", root.display());
        let mut binary = 0;
        for (path, bytes) in &files {
            let doc = MetaDocument::parse(&SchemaLibrary::default(), bytes.clone())
                .unwrap_or_else(|e| panic!("{path}: {e}"));
            let frames = match doc.instance.get("Frames") {
                Some(Value::Array(frames)) => frames.len(),
                other => panic!("{path}: frames are {other:?}"),
            };
            eprintln!("{path}: {} with {frames} frames", doc.source_format.label());
            if doc.source_format == SourceFormat::Srl {
                binary += 1;
                assert!(
                    doc.to_bytes().expect("saves") == *bytes,
                    "{path}: the save differs"
                );
            }
        }
        assert!(binary > 0, "{}: no binary .srl", root.display());
    }
}
