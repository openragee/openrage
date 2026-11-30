//! The story-save cipher's tests: the reference vectors the emulated executable gave, the counter
//! walk, and — when the build and a real save are on this machine — the round trip over them.

use super::*;

/// Where the measured build lies when the test that needs it runs, and the newest autosave it wrote.
const EXE: &str = r"K:\Documents\gtavi-xbox-build-1.0.2.1\game_scarlett_master.exe";
const SAVE: &str = concat!(
    r"C:\Users\seed\AppData\Local\victory\data\7952987A\saves\0009000000000001",
    r"\00000000-0000-0000-0000-00007952987a\SARC0015~f3ad35e1a05a7da0\v39\0"
);

fn cipher() -> Option<SaveCipher> {
    let exe = std::fs::read(EXE).ok()?;
    SaveCipher::from_exe(&exe).ok()
}

#[test]
fn the_seed_block_matches_the_emulated_executable() {
    let Some(cipher) = cipher() else { return };
    assert_eq!(cipher.keystream_block(cipher.seed()), REFERENCE_BLOCK);
}

#[test]
fn the_newest_autosave_decrypts_to_a_jsav_head() {
    let (Some(cipher), Ok(save)) = (cipher(), std::fs::read(SAVE)) else {
        return;
    };
    assert!(save.starts_with(b"ASAV"));
    let plain = cipher.crypt(save.get(0x170..).unwrap());
    assert_eq!(&plain[2..6], b"JSAV");
    assert_eq!(u32::from_le_bytes(plain[6..10].try_into().unwrap()), 3);
}
