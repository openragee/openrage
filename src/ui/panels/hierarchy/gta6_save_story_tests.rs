//! A story save's player edits in the app: read into the facts, each a step of undo, and a
//! console save's file `0` opened as its story and written back as a file its cipher opens.

use std::path::PathBuf;

use or_io::gta6::save_story;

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

/// A wallet holding 120 dollars in its pocket and a BuckMe account with no pocket; the BuckMe
/// freeze on; a character; a physique below its most; one completed content; one discovery.
fn players_story() -> Vec<u8> {
    // The root names itself; the wallet 0x7B78A969, its pocket and the cash 0x7C407083 in the
    // wallet's cash slot 0xF8248DC6, then the account 0x33D93B8C, hashes written signed as the
    // game writes them.
    let inventory = "{\"$0x7a47cb05\":{\"$0xd3f59a5e\":{\"$0x789bdd41\":[{\
        \"$0xd558e4da\":{\"$data\":[4294967297,4294967298,4294967299]},\
        \"$0xabb1e011\":{\"$data\":[1,17,33,49,65]},\
        \"$0xfc8f2620\":{\"$0xb4bfeab1\":{\"$data\":[4294967297,4294967298,4294967299,4294967300,4294967301]},\
        \"$0xc5730137\":{\"$data\":[0,0,1,2,0]},\
        \"$0xbe8e255c\":{\"$data\":[1328661203,2071505257,-310404506,2084597891,869874572]},\
        \"$0x12ae4287\":{\"$data\":[-1591926528,-935663002,1490883802,-131822138,-935663002]},\
        \"$0xe3fead7a\":{\"$data\":[1,1,1,120,1]},\"$0x63b44f39\":[false,false,false,false,false]}}]}}}";
    let unlocks = "{\"$0x7a47cb05\":{\"$0x7f587594\":{\"$0xc17a88eb\":{\"$data\":[905702011,7]},\
        \"$0xd681b464\":{\"$data\":[15,9]}}}}";
    let characters = "{\"$0x24d043f2\":{\"$0x96f1a1c3\":{\"$0x45a134ec\":{\"$0x30aa3b16\":[\
        {\"$0xdba48883\":{\"$data\":\"0x87435872\"},\"$0x13964c2c\":512,\"$0x11b4931e\":10}]}}}}";
    let physique = "{\"$0x24d043f2\":{\"$0x46f14889\":{\"$0x45a134ec\":{\"$0x149f1b42\":{\
        \"$0x381bd0ae\":1,\"$0x62d12a89\":2,\"$0xd3de8c6b\":4,\"$0x98a91935\":4}}}}}";
    let completion = "{\"$0x24d043f2\":{\"$0x5299e475\":{\"$0x45a134ec\":{\"$0x7ed0c5af\":[\
        {\"$0xea0ddfb4\":{\"$data\":\"0x00000010\"},\"$0x56a4ee91\":0}]}}}}";
    let discoveries = "{\"$0x7a47cb05\":{\"$0xdbf71c51\":{\"$0x1b02caf4\":[{\"$0x53786a88\":1,\
        \"$0x872289a1\":{\"$content\":\"int_array\",\"$data\":[5]},\
        \"$0x4b621302\":{\"$content\":\"int_array\",\"$data\":[1]}}]}}}";
    story(&[
        (save_story::INVENTORY_BLOCK, inventory),
        (save_story::UNLOCKS_BLOCK, unlocks),
        (save_story::CHARACTERS_BLOCK, characters),
        (save_story::PHYSIQUE_BLOCK, physique),
        (save_story::COMPLETION_BLOCK, completion),
        (save_story::DISCOVERIES_BLOCK, discoveries),
    ])
}

fn players(state: &AppState) -> Players {
    match state.document(1).map(|d| &d.payload) {
        Some(DocPayload::Gta6Save(doc)) => doc.players.clone(),
        _ => panic!("no save is open"),
    }
}

/// The sum of the cash at each place of the first record.
fn sums(players: &Players) -> Vec<i64> {
    (players.cash[0].1.iter().flatten())
        .map(|held| held.sum)
        .collect()
}

#[test]
fn a_story_s_players_are_read_and_each_action_is_a_step_of_undo() {
    let mut state = AppState::new();
    let payload = open(&players_story()).expect("a save");
    let file = Some(PathBuf::from("SAVE01"));
    state.documents.push(Document::new(1, file, payload));
    state.active_document = Some(1);
    let opened = players(&state);
    assert_eq!(opened.cash.len(), 1, "one record holds a wallet");
    // The record holds a wallet and an account, and no savings: four places.
    assert_eq!(sums(&opened), [120, 0, 0, 0]);
    assert_eq!((opened.off_cap, opened.freeze()), (1, Some(15)));
    assert_eq!(opened.unlocks, [(905702011, 15), (7, 9)]);
    assert_eq!(
        (opened.characters[0].flags, opened.characters[0].reasons),
        (512, 10)
    );
    assert_eq!(opened.physiques[0].levels, [1, 2, 4]);
    assert_eq!(
        (opened.completions.as_slice(), opened.discoveries.as_slice()),
        (&[(0x10, 0)][..], &[(1, 1)][..])
    );

    let lucia = "$0x149f1b42".to_owned();
    let actions = [
        SaveAction::MaxCash,
        // The account has no pocket: the cash comes with it.
        SaveAction::Cash {
            record: 0,
            place: 1,
            amount: 5_000,
        },
        SaveAction::freeze(false),
        SaveAction::Unlock {
            unlock: 7,
            state: 15,
        },
        SaveAction::Flags {
            character: 0x8743_5872,
            flags: 514,
        },
        SaveAction::Physique {
            character: lucia,
            level: 0,
            value: 3,
        },
        SaveAction::MaxPhysique,
        SaveAction::Complete {
            contents: vec![0x20, 0x10],
            group: 1,
        },
        SaveAction::Discover {
            category: 1,
            name: 7,
            level: 1,
        },
    ];
    for action in &actions {
        (state.act_on_gta6_save(1, action.clone()))
            .unwrap_or_else(|why| panic!("{action:?}: {why}"));
    }
    let edited = players(&state);
    assert_eq!(sums(&edited), [20_000, 5_000, 0, 0]);
    assert_eq!(
        edited.cash[0].1[1],
        Some(players::PlaceCash {
            items: 1,
            each: 5_000,
            sum: 5_000
        })
    );
    assert_eq!(
        (edited.off_cap, edited.freeze()),
        (1, Some(9)),
        "5,000 is under the pocket's cap"
    );
    assert_eq!(edited.unlocks, [(905702011, 9), (7, 15)]);
    assert_eq!(edited.characters[0].flags, 514);
    assert_eq!(edited.physiques[0].levels, [4, 4, 4]);
    assert_eq!(edited.completions, [(0x10, 1), (0x20, 1)]);
    assert_eq!(edited.discoveries, [(1, 2)]);
    // An action that changes nothing is no step, and one on a record with no such container is refused.
    for action in [
        SaveAction::MaxPhysique,
        SaveAction::freeze(false),
        SaveAction::Discover {
            category: 1,
            name: 7,
            level: 1,
        },
    ] {
        state.act_on_gta6_save(1, action).expect("no edit");
    }
    assert!(state
        .act_on_gta6_save(
            1,
            SaveAction::Cash {
                record: 3,
                place: 1,
                amount: 1
            }
        )
        .is_err());
    assert!(state.act_on_gta6_save(2, SaveAction::MaxCash).is_err());

    // The save written opens with the edits.
    let written = match state.document(1).map(|d| &d.payload) {
        Some(DocPayload::Gta6Save(doc)) => doc.to_bytes().expect("writes"),
        _ => panic!("no save is open"),
    };
    let Ok(DocPayload::Gta6Save(again)) = open(&written) else {
        panic!("the written save does not open");
    };
    assert_eq!(again.players, edited);

    for _ in &actions {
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
    assert!(doc.act(&SaveAction::freeze(false)).is_err());
    assert!(
        doc.adopt(&bytes).is_err(),
        "a plain story has no slot to write as"
    );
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
    let frozen = doc.players.freeze().expect("the save lists the freeze") == 15;
    let mut doc = (*doc).clone();
    (doc.act(&SaveAction::freeze(!frozen)).expect("the freeze")).expect("a change");
    // The slot of the same file is the slot it had.
    let slot = doc.adopt(&file0).expect("its own file");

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
    assert_eq!(again.header().slot, slot);
    assert_eq!(
        again.header().slot,
        StorySave::open(&file0, &cipher)
            .expect("opens")
            .header()
            .slot
    );
}
