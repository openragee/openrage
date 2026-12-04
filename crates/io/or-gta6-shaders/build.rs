use std::path::Path;

include!("fingerprint.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=fingerprint.rs");
    // The native front end's own sources: a translation kept on disk is of the build that wrote it.
    println!("cargo:rerun-if-changed=src/rdna");
    println!(
        "cargo:rustc-env=OR_RDNA_FINGERPRINT={:016x}",
        tree_fingerprint(Path::new("src/rdna"))
    );
}
