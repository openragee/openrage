//! The sample plugin guests, built once for the tests that load them.

use std::path::{Path, PathBuf};
use std::process::Command;

const WASM32: &str = "wasm32-unknown-unknown";

/// The sample guest built with `features`, into its own directory under the test binary's target directory.
pub(crate) fn built_sample(features: &str, directory: &str) -> PathBuf {
    built_plugin("or-plugin-sample", features, directory)
}

/// The plugin `package` of `plugins/` built with `features`, into its own directory under the test binary's target directory.
pub(crate) fn built_plugin(package: &str, features: &str, directory: &str) -> PathBuf {
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins");
    // ⚠ Under the test binary's own target directory (`target/debug/deps/<binary>`), never `$TEMP`:
    // it is kept between runs, so a folder there would outlive the lane that built it.
    let binary = std::env::current_exe().expect("the test binary's path");
    let target_dir = (binary.ancestors().nth(3))
        .expect("a target directory")
        .join(directory);
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut build = Command::new(cargo);
    build
        .current_dir(&plugins)
        .args(["build", "--release", "-p", package, "--target", WASM32]);
    if !features.is_empty() {
        build.args(["--features", features]);
    }
    let status = build
        .arg("--target-dir")
        .arg(&target_dir)
        .status()
        .expect("cargo runs");
    assert!(
        status.success(),
        "the plugin `{package}` did not build for {WASM32}; if the target is missing, \
         `rustup target add {WASM32}`"
    );
    target_dir
        .join(WASM32)
        .join(format!("release/{}.wasm", package.replace('-', "_")))
}
