//! A story save's player edits in the app: read into the facts, each a step of undo, and a
//! console save's file `0` opened as its story and written back as a file its cipher opens.

use std::path::PathBuf;

use super::*;
use crate::state::save_destination::restate_story_meta;

/// A story save of the code blocks `blocks`, laid out by hand.
fn story(blocks: &[(u32, &str)]) -> Vec<u8> {
    let start = (16 + 20 * blocks.len()).next_multiple_of(16);
    let mut bytes = b"JSAV".to_vec();
    for word in [3u32, blocks.len() as u32, 0] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    let mut at = start;
    for (hash, text) in blocks {
        for word in [*hash, 1, 0, at as u32, text.len() as u32] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        at += text.len();
    }
    bytes.resize(start, 0);
    for (_, text) in blocks {
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes.resize(bytes.len().next_multiple_of(16), 0);
    bytes
}

/// A wallet holding 120 dollars in its pocket, the BuckMe freeze on, and a physique below its most.
fn players_story() -> Vec<u8> {
    // The root names itself; the wallet 0x7B78A969, its pocket and the cash 0x7C407083 in the
    // wallet's cash slot 0xF8248DC6, hashes written signed as the game writes them.
    let inventory = "{\"$0x7a47cb05\":{\"$0xd3f59a5e\":{\"$0x789bdd41\":[{\
        \"$0xd558e4da\":{\"$data\":[4294967297,4294967298,4294967299]},\
        \"$0xabb1e011\":{\"$data\":[1,17,33,49]},\
        \"$0xfc8f2620\":{\"$0xb4bfeab1\":{\"$data\":[4294967297,4294967298,4294967299,4294967300]},\
        \"$0xc5730137\":{\"$data\":[0,0,1,2]},\
        \"$0xbe8e255c\":{\"$data\":[1328661203,2071505257,-310404506,2084597891]},\
        \"$0x12ae4287\":{\"$data\":[-1591926528,-935663002,1490883802,-131822138]},\
        \"$0xe3fead7a\":{\"$data\":[1,1,1,120]},\"$0x63b44f39\":[false,false,false,false]}}]}}}";
    let unlocks = "{\"$0x7a47cb05\":{\"$0x7f587594\":{\"$0xc17a88eb\":{\"$data\":[905702011]},\
        \"$0xd681b464\":{\"$data\":[15]}}}}";
    let physique = "{\"$0x24d043f2\":{\"$0x46f14889\":{\"$0x45a134ec\":{\"$0x149f1b42\":{\
        \"$0x381bd0ae\":1,\"$0x62d12a89\":2,\"$0xd3de8c6b\":4,\"$0x98a91935\":4}}}}}";
    story(&[
        (save_story::INVENTORY_BLOCK, inventory),
        (save_story::UNLOCKS_BLOCK, unlocks),
        (save_story::PHYSIQUE_BLOCK, physique),
    ])
}

fn players(state: &AppState) -> Players {
    match state.document(1).map(|d| &d.payload) {
        Some(DocPayload::Gta6Save(doc)) => doc.players.clone(),
        _ => panic!("no save is open"),
    }
}

#[test]
fn a_story_s_players_are_read_and_each_action_is_a_step_of_undo() {
    let mut state = AppState::new();
    let payload = open(&players_story()).expect("a save");
    state
        .documents
        .push(Document::new(1, Some(PathBuf::from("SAVE01")), payload));
    state.active_document = Some(1);
    let opened = Players {
        cash: vec![(0, 120, 0, 0)],
        off_cap: 1,
        freeze: Some(15),
        physique: true,
    };
    assert_eq!(players(&state), opened);

    state
        .act_on_gta6_save(1, SaveAction::MaxCash)
        .expect("cash");
    state
        .act_on_gta6_save(1, SaveAction::Freeze(false))
        .expect("the freeze");
    state
        .act_on_gta6_save(1, SaveAction::MaxPhysique)
        .expect("the physique");
    let edited = Players {
        cash: vec![(0, 20_000, 0, 0)],
        off_cap: 0,
        freeze: Some(9),
        physique: true,
    };
    assert_eq!(players(&state), edited);
    // An action that changes nothing is no step.
    state
        .act_on_gta6_save(1, SaveAction::MaxCash)
        .expect("no edit");
    state
        .act_on_gta6_save(1, SaveAction::MaxPhysique)
        .expect("no edit");
    assert!(state.act_on_gta6_save(2, SaveAction::MaxCash).is_err());

    // The save written opens with the edits, and holds the physique at its most.
    let written = match state.document(1).map(|d| &d.payload) {
        Some(DocPayload::Gta6Save(doc)) => doc.to_bytes().expect("writes"),
        _ => panic!("no save is open"),
    };
    let Ok(DocPayload::Gta6Save(again)) = open(&written) else {
        panic!("the written save does not open");
    };
    assert_eq!(again.players, edited);
    assert!(String::from_utf8_lossy(&written).contains("\"$0x381bd0ae\":4,\"$0x62d12a89\":4"));

    for _ in 0..3 {
        assert!(state.undo().is_some());
    }
    assert_eq!(players(&state), opened);
    assert!(state.undo().is_none());
}

#[test]
fn a_save_with_no_player_block_offers_no_action_and_refuses_one() {
    let bytes = story(&[(0xAA, "{\"$0x00000001\":{\"$0x000000aa\":{}}}")]);
    let Ok(DocPayload::Gta6Save(doc)) = open(&bytes) else {
        panic!("the save does not open");
    };
    assert_eq!(doc.players, Players::default());
    let mut doc = (*doc).clone();
    assert!(doc.act(SaveAction::Freeze(false)).is_err());
    assert!(!is_sealed(&DocPayload::Gta6Save(Arc::new(doc))));
}

/// An ASAV file of kind 2 holding `payload`, with a valid checksum.
fn record(payload: &[u8]) -> Vec<u8> {
    let header = save::AsavHeader {
        kind: 2,
        word_0c: 1,
        word_10: 0,
        payload_offset: save::ASAV_HEADER as u32,
        stored_size: 0,
        size: 0,
        time: 0,
        title: "Story".to_owned(),
        slot: "SARC0006".to_owned(),
        checksum: 0,
        word_164: 0,
        size_again: 0,
    };
    let payload = payload.to_vec();
    (save::Asav { header, payload }.save()).expect("the record writes")
}

#[test]
fn file_1_is_restated_for_a_file_0_written_beside_it_and_left_alone_anywhere_else() {
    use or_io::gta6::save_codec::{meta_checksum, META};
    let dir = tempfile::tempdir().expect("a folder");
    let (file0, file1) = (dir.path().join("0"), dir.path().join("1"));
    let mut meta = vec![0u8; META + 4];
    let checksum = meta_checksum(meta[..META].try_into().expect("META bytes"));
    meta[0x0C..0x10].copy_from_slice(&checksum.to_le_bytes());
    std::fs::write(&file1, &meta).expect("file 1");

    // A file of another name, and a file 0 with no file 1 beside it, change nothing.
    let bytes = record(b"{\"a\":1}");
    restate_story_meta(&dir.path().join("copy"), &bytes).expect("left alone");
    assert_eq!(std::fs::read(&file1).expect("file 1"), meta);
    let alone = tempfile::tempdir().expect("a folder");
    restate_story_meta(&alone.path().join("0"), &bytes).expect("left alone");

    restate_story_meta(&file0, &bytes).expect("restated");
    let restated = std::fs::read(&file1).expect("file 1");
    let word = |at: usize| u32::from_le_bytes(restated[at..at + 4].try_into().expect("a word"));
    assert_eq!(word(0x04) as usize, bytes.len(), "file 0's length");
    assert_eq!(
        word(0x0C),
        meta_checksum(restated[..META].try_into().expect("META bytes")),
        "file 1's own checksum"
    );
    assert_ne!(restated, meta);

    // A file 1 whose checksum does not hold is refused, and stays as it was.
    std::fs::write(&file1, vec![1u8; META]).expect("file 1");
    assert!(restate_story_meta(&file0, &bytes).is_err());
    assert_eq!(std::fs::read(&file1).expect("file 1"), vec![1u8; META]);
}

#[test]
fn a_console_story_save_opens_as_its_story_and_writes_back_a_file_its_cipher_opens() {
    use or_io::container::rpf::GTA6_EXE_ENV;
    const STORY_SAVE_ENV: &str = "OPENRAGE_GTA6_STORY_SAVE";
    let (Some(exe), Some(dir)) = (
        std::env::var_os(GTA6_EXE_ENV),
        std::env::var_os(STORY_SAVE_ENV),
    ) else {
        or_test_support::skip_install(
            "a console story save in the app",
            format_args!("set {GTA6_EXE_ENV} and {STORY_SAVE_ENV}"),
        );
        return;
    };
    let file0 = std::fs::read(PathBuf::from(dir).join("0")).expect("file 0");
    let Ok(payload @ DocPayload::Gta6Save(_)) = open(&file0) else {
        panic!("the story save does not open");
    };
    assert!(is_sealed(&payload));
    let DocPayload::Gta6Save(doc) = payload else {
        unreachable!()
    };
    let frozen = doc.players.freeze.expect("the save lists the freeze") == 15;
    let mut doc = (*doc).clone();
    (doc.act(SaveAction::Freeze(!frozen)).expect("the freeze")).expect("a change");

    let written = doc.to_bytes().expect("writes");
    let cipher =
        SaveCipher::from_exe(&std::fs::read(exe).expect("the executable")).expect("a cipher");
    let again = StorySave::open(&written, &cipher).expect("the tag holds");
    let block = (again.jsav.blocks())
        .find(|block| block.hash == save_story::UNLOCKS_BLOCK)
        .expect("the unlocks");
    let state = [save_story::LOCKED, save_story::UNLOCKED][usize::from(!frozen)];
    assert_eq!(
        save_story::unlock_state(block, save_story::BUCKME_FROZEN),
        Ok(Some(i64::from(state)))
    );
    assert_eq!(
        again.header().slot,
        StorySave::open(&file0, &cipher)
            .expect("opens")
            .header()
            .slot
    );
}
