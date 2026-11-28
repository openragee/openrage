//! One box finds a file anywhere in an install: each query form over a synthesised install of
//! three nested archives, the index kept between runs and the archive whose table changed read
//! again, and a GTA V install searched as before.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};

use or_io::container::rpf::crypto::{NoOpCryptoProvider, RpfCryptoProvider};
use or_io::hash::string_hash;

use super::facts::{self, kind_id, Facts};
use super::*;
use crate::state::nested_archives_survive_a_save::archive;

/// Walk the folder `root` to its end as a walk on its own thread does, and what it sent.
pub(super) fn walked(
    root: &Path,
    provider: Arc<dyn RpfCryptoProvider>,
    previous: Option<Arc<Listing>>,
    trust_time: bool,
) -> (Listing, bool) {
    let (tx, rx) = channel();
    let (progress, cancel) = (Progress::default(), AtomicBool::new(false));
    let walk = Walking {
        root,
        trust_time,
        progress: &progress,
        tx: &tx,
        cancel: &cancel,
    };
    walk_disk(&walk, provider, previous);
    drop(tx);
    let mut listing = Listing::default();
    for message in rx.iter() {
        match message {
            Message::Found(paths, facts) => {
                listing.files.extend(paths);
                listing.facts.extend(facts);
            }
            Message::Finished {
                stamps,
                warnings,
                rpf9,
            } => {
                listing.stamps = stamps;
                listing.warnings = warnings;
                listing.rpf9 = rpf9;
                return (listing, true);
            }
            Message::Replaced(replaced, changed) => return (replaced, changed),
            Message::Kept(_) => {}
        }
    }
    panic!("the walk of {} ended with no listing", root.display());
}

fn no_keys() -> Arc<dyn RpfCryptoProvider> {
    Arc::new(NoOpCryptoProvider::new())
}

const WALK: &str = "outer.rpf/mid.rpf/deep.rpf/anims/deep_walk.ycd";
const BENCH: &str = "outer.rpf/mid.rpf/props/mid_bench.ytd";
const TOP: &str = "outer.rpf/data/top.ydr";
const UNNAMED: &str = "outer.rpf/mid.rpf/deep.rpf/hash_00112233aabbccdd";

/// `outer.rpf`, holding `mid.rpf`, holding `deep.rpf`, each with a file or two of its own.
fn install() -> tempfile::TempDir {
    let deep = archive(&[
        ("anims/deep_walk.ycd", &[1u8; 100][..]),
        ("hash_00112233aabbccdd", &b"no name"[..]),
    ]);
    let mid = archive(&[
        ("props/mid_bench.ytd", &[2u8; 3000][..]),
        ("deep.rpf", deep.as_slice()),
    ]);
    let outer = archive(&[
        ("data/top.ydr", &[3u8; 10][..]),
        ("mid.rpf", mid.as_slice()),
    ]);
    let dir = tempfile::tempdir().expect("an install folder");
    std::fs::write(dir.path().join("outer.rpf"), outer).expect("outer.rpf");
    dir
}

fn index_of_install(root: &Path) -> FileIndex {
    let (listing, _) = walked(root, no_keys(), None, true);
    assert!(listing.warnings.is_empty(), "{:?}", listing.warnings);
    let mut indexed = Root::new(root.to_path_buf(), None, false, None, None, false);
    indexed.listing = Arc::new(listing);
    FileIndex {
        roots: vec![indexed],
        ..FileIndex::default()
    }
}

fn found(index: &FileIndex, query: &str) -> Vec<String> {
    let search = index.search(query, Scope::All, None, &[], 50);
    search.offers.into_iter().map(|offer| offer.path).collect()
}

fn sorted(mut paths: Vec<String>) -> Vec<String> {
    paths.sort();
    paths
}

#[test]
fn every_row_of_three_nested_archives_is_indexed_with_its_size_and_kind() {
    let root = install();
    let index = index_of_install(root.path());
    let listing = &index.roots[0].listing;
    assert_eq!(listing.facts.len(), listing.files.len());
    let facts_of = |path: &str| {
        let at = (listing.files.iter())
            .position(|file| &**file == path)
            .unwrap_or_else(|| panic!("{path} is not listed: {:?}", listing.files));
        listing.facts[at]
    };
    assert_eq!(facts_of(WALK).size(), Some(100));
    assert_eq!(facts_of(BENCH).size(), Some(3000));
    assert_eq!(facts_of(WALK).kind(), Some(DocumentKind::Ycd.info().noun));
    assert_eq!(facts_of(UNNAMED).kind(), Some(tr!("File")));
    assert!(
        facts_of("outer.rpf").size().is_some(),
        "an archive on disk has its size"
    );
}

#[test]
fn words_match_the_path_in_any_order_and_any_case() {
    let root = install();
    let index = index_of_install(root.path());
    for query in ["deep walk", "WALK deep", "anims/deep_"] {
        assert_eq!(found(&index, query), [WALK], "{query}");
    }
    assert!(found(&index, "deep walk nowhere").is_empty());
}

#[test]
fn kind_ext_size_and_in_narrow_to_what_they_name() {
    let root = install();
    let index = index_of_install(root.path());
    assert_eq!(found(&index, r#"kind:"clip dictionary""#), [WALK]);
    assert_eq!(found(&index, "kind:clip_dictionary"), [WALK]);
    assert_eq!(found(&index, "kind:drawable"), [TOP]);
    assert_eq!(found(&index, "ext:.YTD"), [BENCH]);
    assert_eq!(found(&index, "ext:ytd size:>1kb"), [BENCH]);
    assert_eq!(found(&index, "ext:ycd size:<1kb"), [WALK]);
    assert!(found(&index, "ext:ycd size:>1kb").is_empty());
    assert_eq!(
        sorted(found(&index, "in:deep")),
        sorted(vec![UNNAMED.into(), WALK.into()])
    );
    assert_eq!(found(&index, "in:deep walk"), [WALK], "a filter and a word");
    let in_mid = [UNNAMED, WALK, "outer.rpf/mid.rpf/deep.rpf", BENCH].map(String::from);
    assert_eq!(sorted(found(&index, "in:mid.rpf")), sorted(in_mid.to_vec()));
    let search = index.search("in:outer", Scope::All, None, &[], 1);
    assert_eq!(
        (search.offers.len(), search.total),
        (1, 6),
        "one shown of the six files inside outer.rpf"
    );
}

#[test]
fn a_hash_finds_a_file_by_the_start_of_the_hash_of_its_name() {
    let root = install();
    let index = index_of_install(root.path());
    let bench = format!("{:08x}", string_hash(b"mid_bench"));
    assert!(found(&index, &format!("hash:{}", &bench[..6])).contains(&BENCH.to_string()));
    assert_eq!(
        found(&index, &format!("0x{bench}")),
        [BENCH],
        "a hash typed alone"
    );
    let search = index.search(
        "hash:abc kind:nothing_has_this_kind",
        Scope::All,
        None,
        &[],
        50,
    );
    assert_eq!(search.problems, ["hash:abc", "kind:nothing has this kind"]);
    assert!(search.offers.is_empty());
}

#[test]
fn a_row_with_no_name_is_found_by_the_hash_its_table_states_and_by_its_kind() {
    let stated = 0x0123_4567_89AB_CDEF;
    let mut row = Root::new(PathBuf::from("install"), None, false, None, None, false);
    row.listing = Arc::new(Listing {
        files: ["six.rpf", "six.rpf/renamed (2)"].map(Box::from).to_vec(),
        facts: vec![
            Facts::UNKNOWN,
            Facts::new(Some(64), kind_id("drawable"), Some(stated)),
        ],
        rpf9: ["six.rpf"].map(Box::from).into_iter().collect(),
        ..Listing::default()
    });
    let index = FileIndex {
        roots: vec![row],
        ..FileIndex::default()
    };
    assert_eq!(found(&index, "hash:0123456789"), ["six.rpf/renamed (2)"]);
    assert_eq!(found(&index, "0x0123456789abcdef"), ["six.rpf/renamed (2)"]);
    assert_eq!(found(&index, "kind:drawable"), ["six.rpf/renamed (2)"]);
    assert!(
        found(&index, "kind:drawable size:>1kb").is_empty(),
        "its size is held too"
    );
    assert!(
        found(&index, "ext:ydr").is_empty(),
        "a name with no extension has none"
    );
}

#[test]
fn a_gta_v_install_is_searched_as_before() {
    let files = [
        "x64e.rpf",
        "x64e.rpf/levels/gta5/vehicles.rpf",
        "x64e.rpf/levels/gta5/vehicles.rpf/adder.yft",
        "x64e.rpf/levels/gta5/vehicles.rpf/adder.ytd",
        "x64e.rpf/levels/gta5/vehicles.rpf/adder_hi.yft",
        "x64e.rpf/levels/gta5/vehicles.rpf/ladder_01.ydr",
        "x64e.rpf/levels/gta5/vehicles.rpf/mph3_add.rel",
    ];
    let mut root = Root::new(PathBuf::from("install"), None, false, None, None, false);
    root.listing = Arc::new(Listing {
        files: files.map(Box::from).to_vec(),
        ..Listing::default()
    });
    let index = FileIndex {
        roots: vec![root],
        ..FileIndex::default()
    };
    let leaves = |query: &str| -> Vec<String> {
        (found(&index, query).iter())
            .map(|path| leaf_of(path).to_string())
            .collect()
    };
    let addr = leaves("addr");
    assert_eq!(
        addr.first().map(String::as_str),
        Some("adder.yft"),
        "{addr:?}"
    );
    let place = |leaf: &str| addr.iter().position(|l| l == leaf);
    assert!(
        place("adder_hi.yft") < place("ladder_01.ydr") && place("ladder_01.ydr").is_some(),
        "{addr:?}"
    );
    let adder = leaves("adder");
    assert_eq!(
        &adder[..3],
        ["adder.yft", "adder.ytd", "adder_hi.yft"],
        "the name itself, then a name it starts: {adder:?}"
    );
    let hash = format!("0x{:08X}", string_hash(b"ladder_01"));
    assert_eq!(leaves(&hash), ["ladder_01.ydr"]);
}

/// Write `entries` as the archive at `path`, keeping the size it had.
fn rewrite_keeping_its_size(path: &Path, entries: &[(&str, &[u8])]) {
    let before = std::fs::metadata(path).expect("the archive is there");
    let bytes = archive(entries);
    assert_eq!(
        bytes.len() as u64,
        before.len(),
        "the rewrite keeps the archive's size"
    );
    std::fs::write(path, bytes).expect("rewritten");
    let time = before.modified().expect("a time");
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .expect("opened");
    file.set_modified(time).expect("its time put back");
}

#[test]
fn the_kept_index_is_taken_and_an_archive_whose_table_changed_is_read_again() {
    let dir = tempfile::tempdir().expect("an install folder");
    let root = dir.path().to_path_buf();
    std::fs::write(root.join("a.rpf"), archive(&[("one/a.ydr", &b"aaaa"[..])])).expect("a.rpf");
    std::fs::write(root.join("b.rpf"), archive(&[("two/b.ydr", &b"bbbb"[..])])).expect("b.rpf");
    let (first, _) = walked(&root, no_keys(), None, true);

    // A row only the kept index holds shows that what was kept of an unchanged archive is taken.
    let mut kept_listing = first.clone();
    let at = (kept_listing.files.iter())
        .position(|file| &**file == "b.rpf/two/b.ydr")
        .expect("b.rpf's row");
    kept_listing.files[at] = "b.rpf/two/kept_only.ydr".into();
    let config = tempfile::tempdir().expect("a configuration folder");
    let path = kept::path_for(config.path(), &root);
    kept::save(&path, &root, false, &kept_listing).expect("kept");

    // The same size and the same time, so only the table's hash says a.rpf changed.
    rewrite_keeping_its_size(&root.join("a.rpf"), &[("one/z.ydr", &b"aaaa"[..])]);

    let mut indexed = Root::new(root.clone(), None, false, None, Some(path.clone()), false);
    indexed.start(Source::Disk(no_keys()));
    let deadline = Instant::now() + Duration::from_secs(30);
    while indexed.is_walking() {
        indexed.drain();
        assert!(Instant::now() < deadline, "the walk never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
    let files: Vec<&str> = indexed.listing.files.iter().map(|f| &**f).collect();
    assert!(
        files.contains(&"a.rpf/one/z.ydr"),
        "a.rpf was not read again: {files:?}"
    );
    assert!(!files.contains(&"a.rpf/one/a.ydr"), "{files:?}");
    assert!(
        files.contains(&"b.rpf/two/kept_only.ydr") && !files.contains(&"b.rpf/two/b.ydr"),
        "b.rpf was read again rather than taken as kept: {files:?}"
    );
    assert!(
        indexed.generation >= 2,
        "the kept index was not listed before the check"
    );

    // The index kept for the next start is the one the check left.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let kept_now = kept::load(&path, &root, false).ok();
        if kept_now.is_some_and(|l| l.files.iter().any(|f| &**f == "a.rpf/one/z.ydr")) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the checked index was never kept"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every row of the build's smallest archives keeps its size, its kind and the hash its table states.
#[test]
fn every_row_of_the_builds_smallest_archives_keeps_its_size_kind_and_hash() {
    use std::collections::HashSet;

    use or_io::container::rpf::Gta6Context;

    const WHAT: &str = "a walk of the build keeps each row's size, kind and table hash";
    const ARCHIVES: usize = 4;
    let build_root = std::env::var_os("OPENRAGE_GTA6_BUILD").map(PathBuf::from);
    let (Some(build_root), Ok(keys)) = (build_root, crate::state::rpf9_scan::rpf9_table::keys())
    else {
        or_test_support::skip_install(WHAT, "set OPENRAGE_GTA6_BUILD and OPENRAGE_GTA6_KEYS");
        return;
    };
    let provider: Arc<dyn RpfCryptoProvider> = Arc::new(Gta6Context {
        keys,
        names: crate::state::rpf9_scan::rpf9_table::resolver(),
    });
    let mut disks: Vec<(u64, PathBuf)> = std::fs::read_dir(&build_root)
        .expect("the build root lists")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rpf")))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p)))
        .collect();
    disks.sort();
    let chosen: HashSet<PathBuf> = disks.into_iter().take(ARCHIVES).map(|(_, p)| p).collect();
    let (mut rows, mut missing, mut warnings) = (0usize, Vec::new(), Vec::new());
    let _ = crawl::crawl_where(
        &build_root,
        provider,
        &mut warnings,
        &mut |path| chosen.contains(path),
        &mut |file| {
            if file.container != LOOSE {
                rows += 1;
                let read = facts::of(file, &build_root);
                if read.size().is_none() || read.kind().is_none() || read.name64().is_none() {
                    missing.push(format!("{}/{}", file.container, file.path));
                }
            }
            ControlFlow::Continue(())
        },
    );
    assert!(rows > 0, "the smallest archives list rows: {warnings:?}");
    assert!(
        missing.is_empty(),
        "{} of {rows} rows lack a fact, such as {:?}",
        missing.len(),
        &missing[..missing.len().min(5)]
    );
}
