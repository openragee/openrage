//! grzyClothTool's project file is the one foreign project format the Wardrobe reads: a zip, every byte of it XORed with
//! `0x2B`, that holds a resource. It reopens as a project of sources with what could not be placed named, as a built pack does.
//!
//! ⚠ No `.gctproject` of grzyClothTool is staged here, so these hold the reader to the format as it was described to this
//! build (a zip XORed with `0x2B` holding a resource), and the files inside are made by the tests. What a real file holds
//! that this reader does not place is listed, never dropped.

mod common;

use std::io::{Cursor, Write};
use std::path::Path;

use common::{ydd, ytd};
use or_wardrobe::gctproject::{self, XOR};
use or_wardrobe::reopen::Options;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const C: &str = "mp_m_freemode_01_mp_m_demo";

/// The zip of a resource, each entry `(path, bytes, deflated)`, with every byte XORed as the project file is.
fn project_file(entries: &[(String, Vec<u8>, bool)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes, deflated) in entries {
        let method = match deflated {
            true => CompressionMethod::Deflated,
            false => CompressionMethod::Stored,
        };
        zip.start_file(
            path.as_str(),
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    let mut bytes = zip.finish().unwrap().into_inner();
    bytes.iter_mut().for_each(|b| *b ^= XOR);
    bytes
}

fn resource() -> Vec<(String, Vec<u8>, bool)> {
    let entry = |path: String, bytes: Vec<u8>, deflated| (path, bytes, deflated);
    vec![
        entry(
            "demo/fxmanifest.lua".into(),
            b"fx_version 'cerulean'
game 'gta5'
client_script 'client.lua'
"
            .to_vec(),
            true,
        ),
        entry("demo/client.lua".into(), b"print('hi')".to_vec(), true),
        entry(
            "demo/what?.txt".into(),
            b"a name no host takes".to_vec(),
            false,
        ),
        entry(
            format!("demo/stream/{C}^jbib_000_u.ydd"),
            ydd("jacket"),
            true,
        ),
        entry(
            format!("demo/stream/{C}^jbib_diff_000_a_uni.ytd"),
            ytd("a"),
            false,
        ),
        entry(
            format!("demo/stream/{C}^jbib_001_u.ydd"),
            b"this is not a drawable".to_vec(),
            false,
        ),
    ]
}

#[test]
fn a_file_that_is_not_a_gctproject_is_refused_with_the_reason_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let into = dir.path().join("reopened");

    // The bytes of a zip that were not XORed.
    let plain = {
        let mut bytes = project_file(&resource());
        bytes.iter_mut().for_each(|b| *b ^= XOR);
        bytes
    };
    let file = dir.path().join("plain.gctproject");
    std::fs::write(&file, plain).unwrap();
    let refused = gctproject::reopen(&file, &into, &Options::default()).unwrap_err();
    assert!(refused.to_string().contains("0x2B"), "{refused}");

    let empty = dir.path().join("empty.gctproject");
    std::fs::write(&empty, b"").unwrap();
    assert!(gctproject::reopen(&empty, &into, &Options::default()).is_err());
    assert!(Path::new(&into).read_dir().is_err(), "nothing was made");
}
