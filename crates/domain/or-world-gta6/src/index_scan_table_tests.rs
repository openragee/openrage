//! Install-gated: the rows an archive of a build gives by its tables are the rows a scan of every
//! byte of it gives.

use std::collections::BTreeSet;
use std::path::PathBuf;

use or_io::container::rpf::{GtaViKeys, GTA6_SNAPSHOT_ENV};
use or_job::Cancel;

use super::super::rows::Rows;
use super::super::scan::scan_archive;
use super::scan_by_table;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
/// The archive of a build that holds its level.
const LEVEL: &str = "levels.rpf";

/// What `a` holds that `b` does not, and the other way, as counts with one of each.
fn apart<T: Ord + Copy + std::fmt::Debug>(a: &[T], b: &[T]) -> String {
    let (a, b): (BTreeSet<T>, BTreeSet<T>) =
        (a.iter().copied().collect(), b.iter().copied().collect());
    let (only_a, only_b): (Vec<&T>, Vec<&T>) =
        (a.difference(&b).collect(), b.difference(&a).collect());
    format!(
        "{} only by the tables (as {:?}), {} only by the scan (as {:?})",
        only_a.len(),
        only_a.first(),
        only_b.len(),
        only_b.first()
    )
}

#[test]
fn an_archive_read_by_its_tables_gives_the_rows_a_scan_of_every_byte_gives() {
    let what = "the rows of a GTA VI archive by its tables against its scan";
    let env_path = |var: &str| (std::env::var_os(var).map(PathBuf::from)).filter(|p| p.exists());
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        or_test_support::skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return;
    };
    let path = build.join(LEVEL);
    if !path.is_file() {
        or_test_support::skip_install(what, format_args!("{BUILD_ENV} holds no {LEVEL}"));
        return;
    }
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let cancel = Cancel::new();
    let by_table = scan_by_table(&path, &keys, &cancel, &|_| {})
        .expect("the tables open and place the maps")
        .expect("not cancelled");
    let by_scan =
        (scan_archive(&path, &cancel, &|_| {}).expect("the scan reads")).expect("not cancelled");
    let (mut table, mut scan) = (Rows::of(by_table), Rows::of(by_scan));
    assert!(!table.maps.is_empty(), "the level holds maps");
    for rows in [&mut table, &mut scan] {
        rows.maps.sort_by_key(|map| map.row.offset);
        rows.models.sort_unstable();
        rows.interiors.sort_unstable();
        rows.keys.sort_unstable();
        rows.types.sort_unstable();
        rows.words.sort_unstable();
    }
    let offsets =
        |rows: &Rows| -> Vec<u64> { rows.maps.iter().map(|map| map.row.offset).collect() };
    assert_eq!(
        offsets(&table),
        offsets(&scan),
        "the maps: {}",
        apart(&offsets(&table), &offsets(&scan))
    );
    assert!(
        table.maps == scan.maps,
        "a map's row, parents or archive differs"
    );
    assert!(
        table.models == scan.models,
        "the models: {}",
        apart(&table.models, &scan.models)
    );
    assert!(table.keys == scan.keys, "the dictionaries' codes differ");
    assert!(
        table.types == scan.types,
        "the map-types bodies: {}",
        apart(&table.types, &scan.types)
    );
    assert!(
        table.interiors == scan.interiors,
        "the interiors: {}",
        apart(&table.interiors, &scan.interiors)
    );
    assert!(
        table.words == scan.words,
        "the group words: {}",
        apart(&table.words, &scan.words)
    );
    assert_eq!(
        table.archetypes.len(),
        scan.archetypes.len(),
        "the archetypes"
    );
    assert!(
        table.archetypes == scan.archetypes,
        "an archetype differs, or their order"
    );
    assert!(
        table.lights == scan.lights,
        "the lights differ, or their order"
    );
    assert!(
        table.slod == scan.slod,
        "the far stand-ins' claims differ, or their order"
    );
    assert_eq!(table.unread, scan.unread, "the bodies that did not read");
}
