use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use or_io::container::rpf::crypto::{NoOpCryptoProvider, RpfCryptoProvider};
use or_io::container::RpfBuilder;
use or_io::gta5::text::Gxt2;
use or_io::gta5::File as _;
use or_io::hash::string_hash;

use super::*;

fn install() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("common").join("data")).unwrap();
    std::fs::write(
        root.join("common").join("data").join("weapons.meta"),
        b"<Item><Name>WIDGET_RAILGUN</Name></Item>",
    )
    .unwrap();
    let mut text = Gxt2::new();
    text.insert_key("HELLO_LABEL", "Railgun ready");
    let mut archive = RpfBuilder::default();
    (archive.insert_with("data/names.nametable", b"ALPHA\0BRAVO\0", false)).unwrap();
    (archive.insert_with("data/global.gxt2", text.to_bytes().unwrap(), false)).unwrap();
    archive.save(root.join("klingon_text.rpf")).unwrap();
    dir
}

fn built(root: &Path, out: &Path, previous: Option<&SearchIndex>) -> Summary {
    let provider: Arc<dyn RpfCryptoProvider> = Arc::new(NoOpCryptoProvider::new());
    let progress = BuildProgress::default();
    let stop = AtomicBool::new(false);
    let options = BuildOptions::default();
    build(root, out, provider, options, previous, &progress, &stop).expect("it builds")
}

fn ask<'a>(index: &SearchIndex, text: &'a str, kinds: &'a [Kind]) -> Vec<Hit> {
    let query = Query {
        text,
        kinds,
        lang: None,
        limit: 100,
    };
    index.search(&query).expect("it answers")
}

#[test]
fn an_index_finds_text_names_game_text_and_hashes_and_an_update_carries_them_unopened() {
    let dir = install();
    let config = tempfile::tempdir().expect("tempdir");
    let out = index_path(config.path(), dir.path());

    let first = built(dir.path(), &out, None);
    assert_eq!((first.sources, first.carried), (2, 0), "{first:?}");
    let index = SearchIndex::open(&out).expect("it opens");

    let text = ask(&index, "railgun", &[Kind::Text]);
    assert_eq!(text.len(), 1, "{text:?}");
    assert_eq!(text[0].path, "common/data/weapons.meta");
    assert_eq!(text[0].offsets, vec![19]);

    let game = ask(&index, "railgun", &[Kind::GameText]);
    assert_eq!(game.len(), 1, "{game:?}");
    assert_eq!(game[0].tree_path(), "klingon_text.rpf/data/global.gxt2");
    assert_eq!(game[0].lang.as_deref(), Some("klingon"));
    assert!(game[0].snippet.contains("Railgun ready"), "{game:?}");

    let bravo = format!("0x{:08X}", string_hash(b"BRAVO"));
    let hashed = ask(&index, &bravo, &[Kind::Hash]);
    assert_eq!(hashed.len(), 1, "{hashed:?}");
    assert_eq!(hashed[0].path, "data/names.nametable");
    assert_eq!(hashed[0].snippet, "BRAVO");
    let signed = (string_hash(b"global.gxt2") as i32).to_string();
    let by_name = ask(&index, &signed, &[Kind::Hash]);
    assert!(
        by_name.iter().any(|h| h.path == "data/global.gxt2"),
        "{by_name:?}"
    );

    let names = ask(&index, "names", &[Kind::Name]);
    assert_eq!(names.len(), 1, "{names:?}");
    assert_eq!(names[0].container, "klingon_text.rpf");

    let again = built(dir.path(), &out, Some(&index));
    assert_eq!((again.sources, again.carried), (2, 2), "{again:?}");
    assert_eq!(again.records, index.records());
    let index = SearchIndex::open(&out).expect("it opens");
    assert_eq!(ask(&index, "railgun", &[]).len(), 2);
    assert_eq!(ask(&index, &bravo, &[Kind::Hash]).len(), 1);
}
