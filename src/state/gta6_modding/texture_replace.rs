//! A picture chosen for or dropped on a texture of an open GTA VI pack replaces it through the
//! pack's rows, one stored through the BCPack coder too: the tests of that path.
#![cfg(test)]

use or_io::authoring::{FormatChoice, TextureBuildOptions};
use or_io::codec::texture::{decode_level, RgbaImage};
use or_io::gta6::ttpf::KIND_ZLIB;

use crate::state::opening_a_ttpf::{open, pack_of, save_as, written, SIDE};
use crate::state::textures::TextureSource;
use crate::state::{AppState, DocPayload};

const BLUE: [u8; 4] = [0, 0, 0xFF, 0xFF];
/// BC1 at the pack's measured format code.
const BC1: u16 = 0x238;

fn blue() -> RgbaImage {
    RgbaImage {
        width: SIDE.0,
        height: SIDE.1,
        data: BLUE.repeat((SIDE.0 * SIDE.1) as usize),
        is_srgb: false,
    }
}

#[test]
fn a_picture_replaces_a_bcpack_coded_texture_of_an_open_pack_and_saves_it_in_zlib_rows() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    // Stored through the coder's BC1 mode in a stream no table reads, which a replacement never
    // reads.
    let source = written(dir.path(), &pack_of(&[(BC1, 1, vec![0x31; 0x200])]));
    let mut state = AppState::new();
    let doc = open(&mut state, source);
    let Some(DocPayload::Ttpf(ttpf)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a .ttpf payload");
    };
    let name = ttpf.name(0);
    let (auto, options) = (FormatChoice::Automatic, TextureBuildOptions::default());
    let at = TextureSource::Document;
    let edit = (state.import_texture_over(doc, at, &name, &blue(), auto, &options))
        .expect("the coded texture is replaced");
    assert!(edit.describe().contains(&name), "{}", edit.describe());

    let saved = dir.path().join("saved.ttpf");
    assert!(
        save_as(&mut state, doc, &saved),
        "{}",
        state.error_dialog_message
    );
    let reopened = or_io::gta6::TexturePack::open(&saved).expect("the saved pack opens");
    let rows = reopened.rows_of(0).expect("its rows");
    assert!(
        reopened.rows[rows].iter().all(|row| row.kind == KIND_ZLIB),
        "the texture's rows are zlib streams"
    );
    let texture = reopened
        .texture(0)
        .expect("reads with no table of the coder");
    let decoded = decode_level(&texture, 0).expect("decodes");
    assert!(
        decoded.data.chunks(4).all(|pixel| pixel == BLUE),
        "the picture's pixels, which BC1 holds exactly"
    );
}
