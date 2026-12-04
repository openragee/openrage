//! The Statistics panel counts the app's other long-lived CPU state on a line each: the name
//! index, the file index, search results, an archive tree and its tables of contents, the undo
//! histories, the simulation and what Uses and Placed by read.
//!
//! ⚠ Each test grows one structure through the app's own API and reads the figure through the
//! panel's `readings`, so a structure left out of the sum fails here rather than in a profiler.

use std::sync::Arc;

use or_io::container::RpfArchive;

use crate::state::rpf_session::RpfEditSession;
use crate::state::tests::support::archives::archive;
use crate::state::{ArchiveSource, RpfNodeBacking};

/// An archive of `n` drawables, each in a folder of its own.
fn archive_of(n: usize) -> Vec<u8> {
    let names: Vec<String> = (0..n)
        .map(|i| format!("props/set_{i:04}/prop.ydr"))
        .collect();
    let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    archive(&entries)
}

fn nested_session(n: usize) -> (RpfEditSession, Arc<RpfArchive>, Arc<RpfArchive>) {
    let mid = archive_of(n);
    let outer = archive(&[("top.ydr", b"x"), ("mid.rpf", &mid)]);
    let opened = RpfArchive::from_bytes(outer).expect("the outer archive opens");
    let mut session = RpfEditSession::from_archive(opened).expect("a session");
    let Some(RpfNodeBacking::ArchiveDir { archive_id }) =
        session.node(session.root_id()).map(|root| &root.backing)
    else {
        unreachable!("the root of an archive's tree is the archive");
    };
    let outer = Arc::clone(&session.archive(*archive_id).expect("its slot").archive);
    let row = (session.all_nodes().into_iter())
        .find(|&id| session.node(id).is_some_and(|n| n.name == "mid.rpf"))
        .expect("the nested archive's row");
    let Some(RpfNodeBacking::Archive {
        source:
            ArchiveSource::Nested {
                parent_entry_index,
                opened,
                ..
            },
        ..
    }) = session.node_mut(row).map(|n| &mut n.backing)
    else {
        unreachable!("a nested archive's row");
    };
    let device = or_title::vfs::ArchiveDevice::new(Arc::clone(&outer));
    let mid = device.open_nested(*parent_entry_index).expect("mid opens");
    *opened = Some(Arc::clone(&mid));
    (session, outer, mid)
}

#[test]
fn a_nested_archive_counts_from_the_listing_of_its_parent() {
    let (session, outer, mid) = nested_session(300);
    assert!(
        mid.table_bytes() > 300 * 16,
        "the nested archive lists 300 files"
    );
    assert_eq!(
        session.table_bytes(&mut Default::default()),
        outer.table_bytes() + mid.table_bytes(),
        "the archive in a slot and the one its listing opened, each once"
    );
}
