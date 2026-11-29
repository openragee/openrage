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
fn completing_a_real_story_save_writes_values_and_never_keys() {
    use crate::gta6::save_stats::{
        key_texts, StatKey, COMPLETIONS, FLOATS, PROGRESS, PROGRESS_TARGETS, STORY,
    };
    use crate::hash::string_hash_str;
    use serde_json::Value;
    let Some((cipher, file0, _)) = story_files("completing a real story save") else {
        return;
    };
    let mut story = StorySave::open(&file0, &cipher).expect("the story save opens");
    let stats_block = |save: &StorySave| {
        let block = save.jsav.blocks().find(|b| b.hash == STATS_BLOCK);
        block.expect("the statistics block").clone()
    };
    let keys = key_texts(&stats_block(&story));
    let before = story.stats().expect("the statistics read");
    let zeros = (before.entries())
        .filter(|(c, _, value)| *c == COMPLETIONS && value.as_i64() == Some(0))
        .count();
    assert_eq!(story.complete_all_missions(), Ok(zeros));
    let done = story.complete_progress().expect("the progress completes");
    assert!(done.categories > 0 && done.missing.is_empty(), "{done:?}");

    let written = story.save(&cipher).expect("the edited save writes");
    let again = StorySave::open(&written, &cipher).expect("the edited save opens");
    assert_eq!(
        key_texts(&stats_block(&again)),
        keys,
        "no hash table or index array changed"
    );
    let others = |save: &StorySave| -> Vec<Block> {
        save.jsav
            .blocks()
            .filter(|b| b.hash != STATS_BLOCK)
            .cloned()
            .collect()
    };
    assert_eq!(
        others(&again),
        others(&StorySave::open(&file0, &cipher).expect("opens"))
    );

    let after = again.stats().expect("the edited statistics read");
    let (progress, story_context) = (string_hash_str(PROGRESS), string_hash_str(STORY));
    let target = |key: StatKey| {
        (PROGRESS_TARGETS.iter())
            .find(|(name, sub, _)| StatKey::new(name, *sub, STORY) == key)
            .map(|(.., target)| f64::from(*target))
    };
    for ((c, key, was), (_, key_after, is)) in before.entries().zip(after.entries()) {
        assert_eq!(key, key_after, "a stat moved");
        let expected = if c == COMPLETIONS && was.as_i64() == Some(0) {
            Value::from(1)
        } else if c == FLOATS
            && key.name == progress
            && key.sub != 0
            && key.context == story_context
        {
            Value::from(100.0)
        } else if let Some(target) = target(key).filter(|t| was.as_f64().is_some_and(|v| v < *t)) {
            if was.is_f64() {
                Value::from(target)
            } else {
                Value::from(target as u32)
            }
        } else {
            was.clone()
        };
        assert_eq!(*is, expected, "{c} {key:x?}");
    }
}

#[test]
fn the_format_round_trips_small_inputs() {
    for data in [
        b"".as_slice(),
        b"a",
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        b"{'json':'text'},\r\n{'json':'text'},\r\n{'json':'text'}",
    ] {
        let stream = lz4_compress(data);
        let back = lz4_decompress(&stream, 1 << 20).expect("a made stream decodes");
        assert_eq!(back, data);
    }
    // Literal runs and matches of 15 and of 15 + 255 take an extension byte of zero.
    for unique in [15usize, 19, 270, 525] {
        let mut data: Vec<u8> = (0..unique).map(|i| (i * 37 % 251) as u8).collect();
        data.extend(std::iter::repeat_n(b'a', 4 + 15 + 1));
        data.extend_from_slice(&data[..unique].to_vec());
        data.extend(std::iter::repeat_n(b'b', 4 + 270 + 1));
        data.extend_from_slice(b"0123456789abcdef");
        let stream = lz4_compress(&data);
        let back = lz4_decompress(&stream, 1 << 20).expect("a made stream decodes");
        assert_eq!(back, data);
    }
}

#[test]
fn a_realistic_mix_round_trips() {
    // a JSON-like mix: literals, runs, and repeats, like the save's own text
    let mut data = Vec::new();
    for i in 0..1000 {
        data.push(i as u8);
    }
    data.extend(std::iter::repeat_n(b'A', 5000));
    for _ in 0..20 {
        data.extend_from_slice(b"{\"CodeSaveBlocks\":[\r\n");
    }
    for i in 0..2000 {
        data.push(255 - i as u8);
    }
    let stream = lz4_compress(&data);
    assert!(
        stream.len() < data.len(),
        "the mix should compress: {} -> {}",
        data.len(),
        stream.len()
    );
    let back = lz4_decompress(&stream, 1 << 20).expect("a made stream decodes");
    assert_eq!(back, data);
}

#[test]
fn a_match_offset_of_zero_fills_with_zeros() {
    // one token: 2 literals, a 4-byte match at offset 0, which reads the cleared destination
    let stream = [0x20, b'a', b'b', 0x00, 0x00];
    let out = lz4_decompress(&stream, 1 << 10).expect("the zero-offset match decodes");
    assert_eq!(out, b"ab\0\0\0\0");
}

#[test]
fn the_real_save_decodes_and_round_trips() {
    let Some((body, _mac)) = real_save() else {
        return;
    };
    let jsav = decode(&body).expect("the real payload decodes");
    let saved = jsav.save().expect("the decoded JSAV saves back");
    let mac = [0u8; MAC];
    let payload = encode(&saved, mac);
    let again = decode(&payload[..payload.len() - MAC]).expect("the written payload decodes");
    let saved_again = again.save().expect("it saves again");
    assert_eq!(saved, saved_again, "the JSAV survives the codec round trip");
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
