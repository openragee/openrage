//! One file of every kind the app opens, taken from the corpus.

use std::path::PathBuf;

/// The smallest staged file of each extension the app opens, per target, from the shared and the metadata corpus.
pub(crate) fn one_file_of_every_kind() -> Vec<PathBuf> {
    let meta = or_test_support::owned_corpus_origin(
        "or-meta",
        env!("CARGO_MANIFEST_DIR"),
        "OPENRAGE_META_CORPUS",
        "binary",
    );
    let size = |path: &PathBuf| std::fs::metadata(path).map_or(u64::MAX, |m| m.len());
    let mut files = Vec::new();
    for ext in crate::state::kinds::openable_extensions() {
        for corpus in [
            or_test_support::Corpus::new(env!("CARGO_MANIFEST_DIR"), ext),
            or_test_support::Corpus::with_root(meta.path(), ext),
        ] {
            for target in or_test_support::KNOWN_TARGETS {
                files.extend(
                    corpus
                        .clone()
                        .target(target)
                        .find()
                        .into_iter()
                        .min_by_key(size),
                );
            }
        }
    }
    files
}
