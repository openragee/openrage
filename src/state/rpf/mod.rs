//! RPF archive sessions, tree actions, and GTA VI RPF9 scanning.

pub(crate) mod rpf9_counted_names;
pub(crate) mod rpf9_kept;
pub(crate) mod rpf9_list;
pub mod rpf9_scan;
pub(crate) mod rpf_archive_open;
pub(crate) mod rpf_expansion;
pub(crate) mod rpf_moves;
pub(crate) mod rpf_node;
pub(crate) mod rpf_records;
pub(crate) mod rpf_session;
pub(crate) mod rpf_tree;
pub(crate) mod rpf_undo;

/// Per-`AppState` session state for GTA VI RPF9 scanning, key loading, and archive tree operations.
#[derive(Clone, Default)]
pub(crate) struct Rpf9Session {
    counted_names: rpf9_counted_names::CountedNamesCache,
    origins: rpf9_scan::OriginsCache,
    skeletons: rpf9_scan::SkeletonsCache,
    ciphered: rpf9_scan::ciphered::CipheredCache,
    keys_held: rpf9_scan::rpf9_table::gta6_keys_held::KeysHeldCache,
    table: rpf9_scan::rpf9_table::Rpf9TableCache,
    archive_save: rpf9_scan::rpf9_table::gta6_archive_save::ArchiveSaveCache,
    tree_verbs: rpf_archive_open::tree_verbs::TreeVerbsCache,
    plan_job: rpf_archive_open::tree_verbs::plan_job::PlanJobCache,
    tree_open: rpf_archive_open::tree_open::TreeOpenCache,
    tree_bind: rpf_archive_open::tree_open::bind::TreeBindCache,
}

impl std::fmt::Debug for Rpf9Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rpf9Session").finish_non_exhaustive()
    }
}
