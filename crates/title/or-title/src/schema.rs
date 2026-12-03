//! Where the editor and the CLI find and install the metadata host: mined
//! parser names, GTA VI's names snapshot, and the default schema snapshot
//! (the variable, then the user's configuration directory, then, from a source
//! tree only, the shared store beside the checkout).

use std::path::{Path, PathBuf};
use std::sync::Once;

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

/// The subfolder under the user's configuration directory holding GTA VI's mined names table.
pub const MINED_NAMES_DIR: &str = "gta6_names";

/// Where the mined parser-names table sits under `config_dir`.
pub fn mined_names_path(config_dir: &Path) -> PathBuf {
    config_dir
        .join(MINED_NAMES_DIR)
        .join(or_io::meta::binary::ragepar_names::RESOLVED_NAMES_FILE)
}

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

/// Initialise the metadata host once per process, in the fixed order its
/// singletons require:
///
/// 1. Register the mined parser-names file via
///    [`or_io::meta::binary::ragepar_names::load_from`] before anything can
///    resolve [`or_io::meta::binary::ragepar_names::installed`] or build the
///    default hash index.
/// 2. Discover and install GTA VI's names snapshot via
///    [`or_io::meta::install_names_snapshot`].
/// 3. Discover and install the default schema snapshot via
///    [`or_io::meta::install_snapshot`].
///
/// `config_dir` is evaluated only on the first call, so repeat lookups (such as
/// per-frame UI calls) allocate nothing.
pub fn init_meta_host(
    config_dir: impl FnOnce() -> Option<PathBuf>,
) -> &'static or_io::meta::SchemaLibrary {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let config = config_dir();
        let mined = config.as_deref().map(mined_names_path);
        install_meta_host(config.as_deref(), mined.as_deref());
    });
    or_io::meta::default_library()
}

fn install_meta_host(config_dir: Option<&Path>, mined_names_file: Option<&Path>) {
    if let Some(path) = mined_names_file {
        or_io::meta::binary::ragepar_names::load_from(path);
    }
    if let Some(path) = find_gta6_snapshot(config_dir) {
        if let Err(error) = or_io::meta::install_names_snapshot(&path) {
            tracing::warn!(
                path = %path.display(),
                %error,
                "GTA VI's schema snapshot is unusable"
            );
        }
    }
    let Some(path) = find_snapshot(config_dir) else {
        tracing::info!("no metadata schema snapshot found; field names read as hashes");
        return;
    };
    if let Err(error) = or_io::meta::install_snapshot(&path) {
        tracing::warn!(
            path = %path.display(),
            %error,
            "the schema snapshot is unusable; field names read as hashes"
        );
    }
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

    #[test]
    fn mined_names_path_lives_under_gta6_names_folder() {
        let config = PathBuf::from("C:/cfg");
        assert_eq!(
            mined_names_path(&config),
            config
                .join(MINED_NAMES_DIR)
                .join(or_io::meta::binary::ragepar_names::RESOLVED_NAMES_FILE)
        );
    }

    #[test]
    fn init_meta_host_registers_mined_names_and_snapshots_in_order_once() {
        use or_io::meta::binary::hash_index::{default_hash_index, title_names};
        use or_io::meta::schema::{SchemaLibrary, StructDef};

        let dir = tempfile::tempdir().expect("scratch config dir");
        let mined_name = "or_title_meta_host_test_name";
        let mined_hash = or_io::string_hash(mined_name.as_bytes());
        let mined_file = mined_names_path(dir.path());
        std::fs::create_dir_all(mined_file.parent().expect("parent")).expect("create dir");
        std::fs::write(&mined_file, format!("0x{mined_hash:08x}\t{mined_name}\n"))
            .expect("write mined names");

        let make_lib = |struct_name: &str| {
            let mut lib = SchemaLibrary::new();
            lib.insert_struct(StructDef {
                name: struct_name.to_string(),
                base: None,
                abstract_: false,
                simple: true,
                fields: Vec::new(),
                source_path: String::new(),
            });
            or_io::meta::encode_snapshot(&lib).expect("encode snapshot")
        };
        std::fs::write(
            dir.path().join(CONFIG_SNAPSHOT),
            make_lib("OrTitleTestDefaultStruct"),
        )
        .expect("write default snapshot");
        std::fs::write(
            dir.path().join(GTA6_CONFIG_SNAPSHOT),
            make_lib("OrTitleTestGta6Struct"),
        )
        .expect("write gta6 snapshot");

        let first = init_meta_host(|| Some(dir.path().to_path_buf()));
        let second = init_meta_host(|| panic!("meta host bootstrap must run only once"));
        assert!(std::ptr::eq(first, second));

        assert_eq!(
            default_hash_index().lookup(mined_hash),
            Some(mined_name),
            "mined parser names must be registered before the hash index is built"
        );

        let schema_env_unset = std::env::var(SCHEMA_ENV)
            .map(|v| v.trim().is_empty())
            .unwrap_or(true);
        let gta6_env_unset = std::env::var(GTA6_SCHEMA_ENV)
            .map(|v| v.trim().is_empty())
            .unwrap_or(true);
        if schema_env_unset {
            assert!(first.structs.contains_key("OrTitleTestDefaultStruct"));
            if gta6_env_unset {
                assert!(or_io::meta::names_library()
                    .is_some_and(|l| l.structs.contains_key("OrTitleTestGta6Struct")));
                let _guard = title_names();
                let idx = default_hash_index();
                assert_eq!(
                    idx.lookup(or_io::literal_string_hash(b"OrTitleTestGta6Struct")),
                    Some("OrTitleTestGta6Struct")
                );
                assert_eq!(
                    idx.lookup(or_io::literal_string_hash(b"OrTitleTestDefaultStruct")),
                    Some("OrTitleTestDefaultStruct")
                );
                assert_eq!(idx.lookup(mined_hash), Some(mined_name));
            }
        }
    }
}
