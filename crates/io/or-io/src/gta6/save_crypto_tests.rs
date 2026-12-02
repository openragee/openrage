//! The story-save cipher's tests: the reference vectors the emulated executable gave, the counter
//! walk, and — when the build and a real save are named — the round trip over them.

use std::path::{Path, PathBuf};

use super::*;
use crate::container::rpf::GTA6_EXE_ENV;

/// Names a story save's slot version folder (`SARC00xx~...\vN`, holding `0`, `1` and `manifest`).
const STORY_SAVE_ENV: &str = "OPENRAGE_GTA6_STORY_SAVE";

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The save cipher of the executable `OPENRAGE_GTA6_EXE` names.
fn cipher(what: &str) -> Option<SaveCipher> {
    let Some(exe) = std::env::var_os(GTA6_EXE_ENV) else {
        or_test_support::skip_install(what, format_args!("set {GTA6_EXE_ENV}"));
        return None;
    };
    Some(SaveCipher::from_exe(&read(exe.as_ref())).expect("the executable's save cipher"))
}

/// The cipher, and the version folder `OPENRAGE_GTA6_STORY_SAVE` names.
fn story_save(what: &str) -> Option<(SaveCipher, PathBuf)> {
    let Some(dir) = std::env::var_os(STORY_SAVE_ENV) else {
        or_test_support::skip_install(what, format_args!("set {STORY_SAVE_ENV}"));
        return None;
    };
    Some((cipher(what)?, PathBuf::from(dir)))
}

#[test]
fn the_seed_block_matches_the_emulated_executable() {
    let Some(cipher) = cipher("the save cipher's seed block") else {
        return;
    };
    assert_eq!(cipher.keystream_block(cipher.seed()), REFERENCE_BLOCK);
}

#[test]
fn the_newest_autosave_decrypts_to_a_jsav_head() {
    let Some((cipher, dir)) = story_save("a real story save's JSAV head") else {
        return;
    };
    let save = read(&dir.join("0"));
    assert!(save.starts_with(b"ASAV"));
    let plain = cipher.crypt(save.get(0x170..).unwrap());
    assert_eq!(&plain[2..6], b"JSAV");
    assert_eq!(u32::from_le_bytes(plain[6..10].try_into().unwrap()), 3);
}
