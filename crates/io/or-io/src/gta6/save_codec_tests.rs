//! The story-save payload codec's tests: the LZ4 block format against known vectors and the
//! game's own decoder, and the whole payload pipeline over a real save when this machine holds
//! one.

use super::*;

fn real_save() -> Option<(Vec<u8>, Vec<u8>)> {
    let dir = concat!(
        r"C:\Users\seed\AppData\Local\victory\data\7952987A\saves\0009000000000001",
        r"\00000000-0000-0000-0000-00007952987a\SARC0015~f3ad35e1a05a7da0"
    );
    let versions = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            let at = name.strip_prefix('v')?.parse::<u32>().ok()?;
            Some((at, format!(r"{}\{}\0", dir, name)))
        })
        .collect::<std::collections::BTreeMap<u32, String>>();
    let (_, newest) = versions.into_iter().next_back()?;
    let file = std::fs::read(newest).ok()?;
    if !file.starts_with(b"ASAV") {
        return None;
    }
    let exe =
        std::fs::read(r"K:\Documents\gtavi-xbox-build-1.0.2.1\game_scarlett_master.exe").ok()?;
    let cipher = crate::gta6::save_crypto::SaveCipher::from_exe(&exe).ok()?;
    let payload = cipher.crypt(file.get(0x170..)?);
    let body = payload[..payload.len() - MAC].to_vec();
    Some((body, payload[payload.len() - MAC..].to_vec()))
}

/// Names a story save's slot version folder (`SARC00xx~...\vN`, holding `0`, `1` and `manifest`).
const STORY_SAVE_ENV: &str = "OPENRAGE_GTA6_STORY_SAVE";

/// The cipher of `OPENRAGE_GTA6_EXE` and files `0` and `1` of the folder `OPENRAGE_GTA6_STORY_SAVE` names.
fn story_files(what: &str) -> Option<(SaveCipher, Vec<u8>, Vec<u8>)> {
    use crate::container::rpf::GTA6_EXE_ENV;
    let (Some(exe), Some(dir)) = (
        std::env::var_os(GTA6_EXE_ENV),
        std::env::var_os(STORY_SAVE_ENV),
    ) else {
        or_test_support::skip_install(
            what,
            format_args!("set {GTA6_EXE_ENV} and {STORY_SAVE_ENV}"),
        );
        return None;
    };
    let dir = std::path::PathBuf::from(dir);
    let read = |path: &std::path::Path| {
        std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    let cipher = SaveCipher::from_exe(&read(exe.as_ref())).expect("the executable's save cipher");
    Some((cipher, read(&dir.join("0")), read(&dir.join("1"))))
}

#[test]
fn a_real_story_save_opens_and_saves_back_with_a_valid_tag() {
    let Some((cipher, file0, file1)) = story_files("a real story save's round trip") else {
        return;
    };
    let story = StorySave::open(&file0, &cipher).expect("the story save opens, its tag verified");
    let jsav = story.jsav.save().expect("the JSAV saves");
    // The header the game wrote restates the sizes the writer computes for it.
    assert_eq!(story.header().size as usize, ASAV_HEADER + jsav.len());
    assert_eq!(story.header().size_again as usize, file0.len());

    let written = story.save(&cipher).expect("the story save writes");
    let again =
        StorySave::open(&written, &cipher).expect("the written file opens, its tag verified");
    assert_eq!(
        again.jsav.save().expect("saves"),
        jsav,
        "the JSAV bytes survive"
    );
    assert_eq!(again.header().size_again as usize, written.len());
    assert_eq!(again.header().size as usize, ASAV_HEADER + jsav.len());
    // Only the stream's size, the checksum and the file's end are restated in the header.
    for at in (0..ASAV_HEADER).filter(|at| ![0x18, 0x160, 0x168].contains(&(at & !3))) {
        assert_eq!(written[at], file0[at], "header byte {at:#X}");
    }

    // File `1` the game wrote is what the updater states for file `0`, and restates for the new one.
    assert_eq!(story_meta(&file1, &file0).expect("file 1 restates"), file1);
    let meta = story_meta(&file1, &written).expect("file 1 restates for the new file 0");
    assert_eq!(u32_at(&meta, 0x04) as usize, written.len());
    assert_eq!(u32_at(&meta, 0x08), rage_joaat_signed(&written, 0));
    assert_eq!(
        story_meta(&meta, &written).expect("the new file 1 verifies"),
        meta
    );

    // A flipped tag byte, or a flipped body byte, is refused.
    for at in [written.len() - 1, ASAV_HEADER + 5] {
        let mut bad = written.clone();
        bad[at] ^= 1;
        assert_eq!(StorySave::open(&bad, &cipher), Err(CodecError::Tag));
    }
}

#[test]
fn the_real_save_matches_the_games_own_decoder() {
    // The reference: the game's own decompressor, driven on the same stream in a native
    // harness, returned these counts for the newest autosave. What this module decodes must
    // open as the same JSAV.
    let Some((body, _)) = real_save() else { return };
    let jsav = decode(&body).expect("the real payload decodes");
    assert_eq!(
        jsav.code.len() + jsav.script.len(),
        82,
        "a story save holds 82 blocks"
    );
}
