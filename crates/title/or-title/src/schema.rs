//! Where the editor and the CLI find the metadata schema snapshot: the
//! variable, then the user's configuration directory, then, from a source
//! tree only, the shared store beside the checkout.

use std::path::{Path, PathBuf};

/// Names a snapshot file, or `none` to run with no schema.
pub const SCHEMA_ENV: &str = "OPENRAGE_SCHEMA";

/// The snapshot's file name in the user's configuration directory, beside
/// the keys cache.
pub const CONFIG_SNAPSHOT: &str = "schema_snapshot.bin";

/// The corpus directory the shared store lives in.
pub const STORE_DIR: &str = "openrage-corpus";

/// The shared store's file, under [`STORE_DIR`].
///
/// ⚠ `v3` is `or_io::meta::snapshot_discovery::SNAPSHOT_FORMAT`: a snapshot is
/// `bincode` of the type model, so each shape keeps its own directory and a
/// regenerated file never breaks a tree still on the older shape.
pub const STORE_FILE: &str = "or-meta/v3/schema_snapshot.bin";

/// Names GTA VI's snapshot file, which is read for its names beside the first.
pub const GTA6_SCHEMA_ENV: &str = "OPENRAGE_GTA6_SCHEMA";

/// GTA VI's snapshot in the user's configuration directory.
pub const GTA6_CONFIG_SNAPSHOT: &str = "gta6_schema_snapshot.bin";

/// GTA VI's snapshot in the shared store, of the same shape as [`STORE_FILE`].
pub const GTA6_STORE_FILE: &str = "or-meta/v3/gta6_schema_snapshot.bin";

/// ⚠ A word, not an empty value: PowerShell deletes a variable assigned `""`,
/// so an empty-string convention would silently mean "unset".
pub const NO_SCHEMA: &[&str] = &["none", "off"];

pub fn asks_for_no_schema(value: &str) -> bool {
    NO_SCHEMA.contains(&value.trim().to_ascii_lowercase().as_str())
}

/// Where the store's file goes in a corpus directory.
pub fn store_file(corpus: &Path) -> PathBuf {
    corpus.join(STORE_FILE)
}

/// The source tree this binary was built from, while it is still on disk.
///
/// ⚠ A compile-time path rather than the executable's location: the
/// self-hosted runner builds into a target directory outside the checkout.
pub fn source_tree() -> Option<&'static Path> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("Cargo.toml").is_file().then_some(dir)
}

/// The nearest corpus directory above `source_tree`.
///
/// ⚠ Every ancestor, not the checkout's parent: a lane two levels below the
/// organisation folder would otherwise name `openrage-lanes/openrage-corpus`.
pub fn corpus_above(source_tree: &Path) -> Option<PathBuf> {
    source_tree
        .ancestors()
        .map(|dir| dir.join(STORE_DIR))
        .find(|dir| dir.is_dir())
}

/// Every path a snapshot may come from, in the order they are tried; empty
/// when `named` asks for none.
pub fn candidates(
    named: Option<&str>,
    config_dir: Option<&Path>,
    source_tree: Option<&Path>,
) -> Vec<PathBuf> {
    if named.is_some_and(asks_for_no_schema) {
        return Vec::new();
    }
    let mut paths = Vec::new();
    paths.extend(
        named
            .filter(|v| !v.trim().is_empty())
            .map(|v| PathBuf::from(v.trim())),
    );
    paths.extend(config_dir.map(|dir| dir.join(CONFIG_SNAPSHOT)));
    if let Some(tree) = source_tree {
        paths.extend(tree.ancestors().map(|dir| store_file(&dir.join(STORE_DIR))));
    }
    paths
}

/// The snapshot to install, given the user's configuration directory.
pub fn find_snapshot(config_dir: Option<&Path>) -> Option<PathBuf> {
    let named = std::env::var(SCHEMA_ENV).ok();
    candidates(named.as_deref(), config_dir, source_tree())
        .into_iter()
        .find(|p| p.is_file())
}

/// GTA VI's snapshot to install for its names; none where [`SCHEMA_ENV`] asks for no schema.
pub fn find_gta6_snapshot(config_dir: Option<&Path>) -> Option<PathBuf> {
    if std::env::var(SCHEMA_ENV).is_ok_and(|v| asks_for_no_schema(&v)) {
        return None;
    }
    let named = std::env::var(GTA6_SCHEMA_ENV).ok();
    gta6_candidates(named.as_deref(), config_dir, source_tree())
        .into_iter()
        .find(|p| p.is_file())
}

fn gta6_candidates(
    named: Option<&str>,
    config_dir: Option<&Path>,
    source_tree: Option<&Path>,
) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = (named.map(str::trim).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .into_iter()
        .collect();
    paths.extend(config_dir.map(|dir| dir.join(GTA6_CONFIG_SNAPSHOT)));
    if let Some(corpus) = source_tree.and_then(corpus_above) {
        paths.push(corpus.join(GTA6_STORE_FILE));
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gta_vi_s_snapshot_is_named_then_configured_and_never_the_first_title_s() {
        let config = PathBuf::from("C:/cfg");
        let paths = gta6_candidates(Some(" D:/x/six.bin "), Some(&config), None);
        assert_eq!(
            paths,
            vec![
                PathBuf::from("D:/x/six.bin"),
                config.join(GTA6_CONFIG_SNAPSHOT)
            ]
        );
        assert_ne!(GTA6_CONFIG_SNAPSHOT, CONFIG_SNAPSHOT);
        assert_ne!(GTA6_STORE_FILE, STORE_FILE);
        assert_eq!(
            Path::new(GTA6_STORE_FILE).parent(),
            Path::new(STORE_FILE).parent(),
            "one shape, one directory"
        );
    }
}
