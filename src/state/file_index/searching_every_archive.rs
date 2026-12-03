//! One box finds a file anywhere in an install: each query form over a synthesised install of
//! three nested archives, the index kept between runs and the archive whose table changed read
//! again, and a GTA V install searched as before.

use std::path::PathBuf;
use std::sync::Arc;

use or_io::container::rpf::crypto::RpfCryptoProvider;

use super::facts;
use super::*;

/// Every row of the build's smallest archives keeps its size, its kind and the hash its table states.
#[test]
fn every_row_of_the_builds_smallest_archives_keeps_its_size_kind_and_hash() {
    use std::collections::HashSet;

    use or_io::container::rpf::Gta6Context;

    const WHAT: &str = "a walk of the build keeps each row's size, kind and table hash";
    const ARCHIVES: usize = 4;
    let build_root = std::env::var_os("OPENRAGE_GTA6_BUILD").map(PathBuf::from);
    let rpf9 = crate::state::rpf::Rpf9Session::default();
    let (Some(build_root), Ok(keys)) =
        (build_root, crate::state::rpf9_scan::rpf9_table::keys(&rpf9))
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
