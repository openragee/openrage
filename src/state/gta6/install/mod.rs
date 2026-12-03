pub(crate) mod gta6_first_entry;
pub(crate) mod gta6_install_harvest;
pub(crate) mod gta6_install_scan;
pub(crate) mod gta6_key_words;
pub(crate) mod gta6_learned_names;
pub(crate) mod gta6_name_pool;
pub(crate) mod gta6_names;
pub(crate) mod gta6_object_trees;
pub(crate) mod gta6_small;
pub(crate) mod gta_vi;

#[derive(Clone, Default)]
pub(crate) struct InstallSession {
    pub(crate) first_entry: gta6_first_entry::FirstEntryState,
    pub(crate) install_scan: gta6_install_scan::InstallScanState,
    pub(crate) key_words: gta6_key_words::KeyWordsState,
    pub(crate) learned_names: gta6_learned_names::LearnedNamesState,
    pub(crate) names: gta6_names::NamesState,
}

impl std::fmt::Debug for InstallSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstallSession").finish_non_exhaustive()
    }
}
