#![cfg(feature = "gta6")]

use or_io::container::rpf::NameResolver;
use or_io::gta6::hash::name_hash64;
use std::{fs, path::Path};

fn table(dir: &Path, names: &[&str]) {
    fs::write(
        dir.join("resolved-names.tsv"),
        names
            .iter()
            .map(|n| format!("0x{:016x}\t{n}\n", name_hash64(n.as_bytes())))
            .collect::<String>(),
    )
    .expect("write table");
}

#[test]
fn cache_merges_preserve_rows_and_reject_invalid_names_before_writing() {
    let dir = tempfile::tempdir().expect("scratch");
    let original = "existing/path.meta";
    table(dir.path(), &[original]);
    let n = "discovered/model.ydr";
    assert_eq!(
        NameResolver::cache_names(dir.path(), [(name_hash64(n.as_bytes()), n)]).expect("cache"),
        1
    );
    assert_eq!(
        NameResolver::cache_names(dir.path(), [(name_hash64(n.as_bytes()), n)]).expect("repeat"),
        0
    );
    let file = dir.path().join("resolved-names.tsv");
    let before = fs::read(&file).expect("before");
    assert!(
        NameResolver::cache_names(dir.path(), [(name_hash64(b"something_else"), "invalid")])
            .is_err()
    );
    assert_eq!(fs::read(&file).expect("after"), before);
    assert!(!dir.path().join(".resolved-names.tsv.tmp").exists());
    let names = NameResolver::load_with_sources(Some(dir.path()), None);
    for n in [original, n] {
        assert_eq!(names.lookup(name_hash64(n.as_bytes())), Some(n));
    }
}

#[test]
fn concurrent_cache_writers_keep_each_others_matches() {
    let dir = tempfile::tempdir().expect("scratch");
    let writers: Vec<_> = (0..8)
        .map(|i| {
            let path = dir.path().to_path_buf();
            std::thread::spawn(move || {
                let name = format!("thread_{i}/model.ytd");
                NameResolver::cache_names(&path, [(name_hash64(name.as_bytes()), name.as_str())])
                    .expect("merge");
            })
        })
        .collect();
    for writer in writers {
        writer.join().expect("writer");
    }
    let names = NameResolver::load(dir.path());
    for i in 0..8 {
        let name = format!("thread_{i}/model.ytd");
        assert_eq!(
            names.lookup(name_hash64(name.as_bytes())),
            Some(name.as_str())
        );
    }
    let text = fs::read_to_string(dir.path().join("resolved-names.tsv")).expect("cache");
    let hashes: Vec<u64> = text
        .lines()
        .map(|l| {
            u64::from_str_radix(
                l.split_once('\t').expect("row").0.trim_start_matches("0x"),
                16,
            )
            .expect("hex")
        })
        .collect();
    assert!(hashes.windows(2).all(|w| w[0] < w[1]));
}
