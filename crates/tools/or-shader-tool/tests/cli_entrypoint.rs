//! Clean-checkout CLI entrypoint tests for `or-shader-tool`.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_or-shader-tool"))
}

#[test]
fn help_succeeds_and_lists_subcommands() {
    let out = bin().arg("--help").output().expect("run or-shader-tool");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for cmd in ["defs", "pack-identity", "bake-pack", "backend-check"] {
        assert!(
            combined.contains(cmd),
            "usage should mention {cmd}: {combined}"
        );
    }
}

#[test]
fn missing_or_unknown_subcommand_exits_nonzero() {
    let empty = bin().output().expect("run with no args");
    assert!(!empty.status.success());

    let unknown = bin()
        .arg("not-a-real-subcommand")
        .output()
        .expect("run unknown command");
    assert!(!unknown.status.success());
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("Unknown command"),
        "expected unknown command message"
    );

    let defs_missing = bin().arg("defs").output().expect("run defs without sub");
    assert!(!defs_missing.status.success());

    let defs_unknown = bin()
        .args(["defs", "bogus"])
        .output()
        .expect("run defs bogus");
    assert!(!defs_unknown.status.success());
}

#[test]
fn pack_identity_respects_native_front_feature() {
    let out = bin()
        .arg("pack-identity")
        .output()
        .expect("run pack-identity");
    if cfg!(feature = "native-front") {
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("pack-identity emits valid JSON");
        assert!(
            parsed.is_object(),
            "expected JSON object from pack-identity, got {parsed}"
        );
    } else {
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("native-front"),
            "stderr should explain missing native-front feature"
        );
    }
}
