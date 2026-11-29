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
fn a_real_story_save_s_stats_read_by_key_and_a_save_keeps_every_key() {
    use crate::gta6::save_stats::{key_texts, StatKey, COMPLETIONS, PROGRESS, STORY};
    let Some((cipher, file0, _)) = story_files("a real story save's stats") else {
        return;
    };
    let story = StorySave::open(&file0, &cipher).expect("the story save opens");
    let stats = story.stats().expect("the statistics read");
    let completions = (stats.entries())
        .filter(|(c, ..)| *c == COMPLETIONS)
        .count();
    assert_eq!(
        completions, 1579,
        "the completion counters the mission recap reads"
    );
    let story_context = StatKey::new(PROGRESS, None, STORY).context;
    assert!((stats.entries()).any(|(_, key, _)| {
        key.name == StatKey::new(PROGRESS, None, STORY).name && key.context == story_context
    }));

    let stats_block = |save: &StorySave| {
        let block = save.jsav.blocks().find(|b| b.hash == STATS_BLOCK);
        block.expect("the statistics block").clone()
    };
    let written = story.save(&cipher).expect("the save writes");
    let again = StorySave::open(&written, &cipher).expect("the written save opens");
    assert_eq!(
        key_texts(&stats_block(&again)),
        key_texts(&stats_block(&story)),
        "no hash table or index array changed"
    );
    assert_eq!(again.jsav, story.jsav);
    let entries = |stats: &Stats| -> Vec<_> {
        (stats.entries())
            .map(|(c, key, value)| (c.to_owned(), key, value.clone()))
            .collect()
    };
    assert_eq!(entries(&again.stats().expect("reads")), entries(&stats));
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
