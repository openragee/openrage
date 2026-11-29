//! The indexer a session takes its world's index through, which counts the archives read towards the progress a person sees.

use std::sync::atomic::{AtomicU64, Ordering};

use or_job::Progress;
use or_world::contract::{WorldError, WorldIndexer};
use or_world::kept::Section;
use or_world::model::{Index, MapId, PlacementRow};

/// An indexer that counts the archives read towards a progress.
pub(super) struct Counted<'a> {
    of: &'a dyn WorldIndexer,
    progress: &'a Progress,
    archives: u64,
    read: AtomicU64,
}

impl<'a> Counted<'a> {
    /// `of`, counting towards `progress` out of `archives`.
    pub(super) fn over(of: &'a dyn WorldIndexer, progress: &'a Progress, archives: u64) -> Self {
        Self {
            of,
            progress,
            archives,
            read: AtomicU64::new(0),
        }
    }
}

impl WorldIndexer for Counted<'_> {
    fn rules(&self) -> u32 {
        self.of.rules()
    }

    fn rows(&self, archive: usize, out: &mut Section) -> Result<(), WorldError> {
        let rows = self.of.rows(archive, out);
        let read = self.read.fetch_add(1, Ordering::Relaxed) + 1;
        self.progress.reached(read, self.archives);
        rows
    }

    fn whole(&self, archives: &[Section], out: &mut Section) -> Result<(), WorldError> {
        self.of.whole(archives, out)
    }

    fn link(&self, archives: &[Section], whole: &Section) -> Result<Index, WorldError> {
        self.of.link(archives, whole)
    }

    fn placements(
        &self,
        index: &Index,
        map: MapId,
        out: &mut Vec<PlacementRow>,
    ) -> Result<(), WorldError> {
        self.of.placements(index, map, out)
    }
}
