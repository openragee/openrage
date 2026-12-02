use std::collections::BTreeMap;

use or_io::gta5::shaders::spirv_pack::ShaderStageKind;
use or_io::gta5::shaders::spirv_pack::{
    Fidelity, NagaReach, Outcome, Production, Program, Reach, Reflection, PACK_VERSION,
};

use super::*;

fn identity() -> Identity {
    Identity {
        translator: "dxbc-spirv abc".into(),
        legalizer: "0123".into(),
        pack_version: PACK_VERSION,
    }
}

fn program(outcome: Outcome) -> Program {
    Program {
        stage: ShaderStageKind::Vertex,
        source_bytes: 1,
        outcome,
        reflection: Reflection::default(),
    }
}

fn translated() -> Outcome {
    Outcome::Translated {
        spirv_bytes: 4,
        fidelity: Fidelity::Equivalent,
        lowerings: BTreeMap::new(),
        naga: NagaReach {
            reached: Reach::MslWritten,
            cause: None,
        },
    }
}

/// A pack written by `identity()` from the build `fingerprint`, with `translated_programs` programs translated and one refused.
fn pack(fingerprint: &str, translated_programs: usize) -> SpirvPack {
    let mut pack = SpirvPack::new(Production {
        translator: identity().translator,
        legalizer: identity().legalizer,
    });
    pack.source_build_hash = fingerprint.into();
    for i in 0..translated_programs {
        pack.programs.insert(format!("t{i}"), program(translated()));
    }
    pack.programs.insert(
        "refused".into(),
        program(Outcome::Refused {
            reason: "no".into(),
        }),
    );
    pack
}

fn write(root: &Path, pack: &SpirvPack) {
    std::fs::create_dir_all(root).expect("a folder");
    std::fs::write(
        root.join(MANIFEST_FILE),
        serde_json::to_vec(pack).expect("it serialises"),
    )
    .expect("the manifest is written");
}

#[test]
fn a_pack_is_current_only_when_who_wrote_it_and_what_it_was_made_from_are_what_they_are_now() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let root = dir.path();
    assert_eq!(
        current_pack(root, &identity(), "build"),
        None,
        "no manifest"
    );

    write(root, &pack("build", 3));
    assert_eq!(current_pack(root, &identity(), "build"), Some(3));

    for (why, other) in [
        (
            "another translator",
            Identity {
                translator: "other".into(),
                ..identity()
            },
        ),
        (
            "another legalizer",
            Identity {
                legalizer: "other".into(),
                ..identity()
            },
        ),
        (
            "another pack version",
            Identity {
                pack_version: PACK_VERSION + 1,
                ..identity()
            },
        ),
    ] {
        assert_eq!(current_pack(root, &other, "build"), None, "{why}");
    }
    assert_eq!(
        current_pack(root, &identity(), "a patched build"),
        None,
        "another build of the game"
    );

    write(root, &pack("build", 0));
    assert_eq!(
        current_pack(root, &identity(), "build"),
        None,
        "nothing translated"
    );

    std::fs::write(root.join(MANIFEST_FILE), b"not json").expect("a file");
    assert_eq!(
        current_pack(root, &identity(), "build"),
        None,
        "a manifest that does not read"
    );
}

/// A folder that is an install of the game whose executable is `executable`, of `bytes` bytes.
fn install(dir: &Path, name: &str, executables: &[&str], bytes: usize) -> PathBuf {
    let root = dir.join(name);
    std::fs::create_dir_all(&root).expect("a folder");
    for executable in executables {
        std::fs::write(root.join(executable), vec![0u8; bytes]).expect("an executable");
    }
    root
}

#[test]
fn a_pack_is_kept_by_game_and_by_the_build_of_its_executable() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let base = dir.path().join("shader-pack");
    let legacy = install(dir.path(), "legacy", &["GTA5.exe"], 3);
    let patched = install(dir.path(), "patched", &["GTA5.exe"], 5);
    // An Enhanced install ships both executables
    let enhanced = install(
        dir.path(),
        "enhanced",
        &["GTA5.exe", "GTA5_Enhanced.exe"],
        3,
    );
    let game = |root: &Path| {
        or_title::game::Game::detect_from_root(root)
            .expect("a game is told")
            .asset_slug()
    };
    assert_ne!(game(&legacy), game(&enhanced));

    let of_legacy = pack_folder(&base, &legacy);
    assert_eq!(
        of_legacy,
        base.join(game(&legacy)).join(install_fingerprint(&legacy))
    );
    let of_patched = pack_folder(&base, &patched);
    assert_eq!(of_patched.parent(), of_legacy.parent(), "one game");
    assert_ne!(of_patched, of_legacy, "two builds of it");
    let of_enhanced = pack_folder(&base, &enhanced);
    assert_eq!(
        of_enhanced,
        base.join(game(&enhanced))
            .join(install_fingerprint(&enhanced))
    );
    assert_ne!(of_enhanced.parent(), of_legacy.parent(), "two games");

    let nothing = pack_folder(&base, &dir.path().join("no install"));
    assert_eq!(nothing, base.join("unknown-game").join("unknown-build"));
}

#[test]
fn the_one_folder_that_served_the_machine_is_ignored() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let base = dir.path().join("shader-pack");
    let legacy = install(dir.path(), "legacy", &["GTA5.exe"], 3);
    let fingerprint = install_fingerprint(&legacy);
    // The pack an earlier editor baked, current in every way but where it is
    let old = base.join("game");
    write(&old, &pack(&fingerprint, 3));
    assert_eq!(current_pack(&old, &identity(), &fingerprint), Some(3));

    let mut controller = GamePackController::at(base.clone(), false);
    assert_eq!(translated_in(controller.root()), None, "no install yet");
    controller.aim_at(&legacy);
    assert_eq!(controller.root(), pack_folder(&base, &legacy));
    assert!(!controller.root().starts_with(&old));
    assert_eq!(
        current_pack(controller.root(), &identity(), &fingerprint),
        None,
        "the old folder is not read"
    );

    write(&pack_folder(&base, &legacy), &pack(&fingerprint, 2));
    assert_eq!(
        current_pack(controller.root(), &identity(), &fingerprint),
        Some(2)
    );
    assert_eq!(
        translated_in(&old),
        Some(3),
        "and the old folder is left as it was"
    );

    let named = base.join("named");
    let mut owners = GamePackController::at(named.clone(), true);
    owners.aim_at(&legacy);
    assert_eq!(
        owners.root(),
        named,
        "a pack the owner named stays the pack"
    );
}

/// A stand-in for the helper: a script that says what its arguments ask of it.
#[cfg(unix)]
mod with_a_helper {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use super::*;

    fn helper(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("helper.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("a script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("it is made to run");
        path
    }

    const WHO: &str = r#"{"event":"identity","translator":"dxbc-spirv abc","legalizer":"0123","pack_version":PACK}"#;

    fn who() -> String {
        WHO.replace("PACK", &PACK_VERSION.to_string())
    }

    /// The script of a helper that bakes: it says who it is, and for `bake-pack` runs `on_bake`.
    fn baking(dir: &Path, on_bake: &str) -> PathBuf {
        helper(
            dir,
            &format!(
                "if [ \"$1\" = pack-identity ]; then echo '{}'; exit 0; fi\n{on_bake}",
                who()
            ),
        )
    }

    /// Poll until the controller says something other than progress, or fail.
    fn until_it_ends(controller: &mut GamePackController) -> Vec<GamePackEvent> {
        let until = Instant::now() + Duration::from_secs(20);
        let mut told = Vec::new();
        while Instant::now() < until {
            if let Some(event) = controller.poll() {
                let ended = event != GamePackEvent::Progress;
                told.push(event);
                if ended {
                    return told;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the bake did not end: {told:?}");
    }

    #[test]
    fn a_stopped_bake_ends_at_once_and_leaves_the_pack_missing() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let script = baking(dir.path(), "echo '{\"event\":\"reading\"}'\nexec sleep 60");
        let mut controller = GamePackController::at(dir.path().join("pack"), false);
        controller.start_with(Some(script), dir.path(), false);
        assert!(controller.is_baking());
        controller.cancel();
        assert!(controller.job().is_some_and(|j| j.stopping));
        let started = Instant::now();
        let told = until_it_ends(&mut controller);
        assert_eq!(told.last(), Some(&GamePackEvent::Stopped));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the helper was killed, not waited for"
        );
        assert_eq!(controller.status(), &GamePackStatus::Missing);
    }

    #[test]
    fn a_pack_the_owner_named_is_read_and_never_baked_over() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let root = dir.path().join("pack");
        write(&root, &pack("anything", 4));
        let script = baking(dir.path(), "echo 'must not run' >&2; exit 1");
        let mut controller = GamePackController::at(root, true);
        assert_eq!(controller.start_with(Some(script), dir.path(), true), None);
        assert!(!controller.is_baking());
        assert_eq!(
            controller.status(),
            &GamePackStatus::Ready { translated: 4 }
        );
        let empty = GamePackController::at(dir.path().join("none"), true)
            .status()
            .clone();
        assert_eq!(empty, GamePackStatus::Missing);
    }
}
