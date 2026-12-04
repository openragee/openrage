//! A GTA VI texture pack saves over its own file through a file beside it, leaves another tab's
//! edits of that file to ask first, and a save stopped before its rename leaves the file as it was.

use or_io::codec::texture::{decode_level, RgbaImage};

use crate::state::tests::support::ttpf::{open, pack, save_as, written, SIDE};
use crate::state::textures::TextureSource as Source;
use crate::state::{AppState, DocPayload};

fn blue() -> RgbaImage {
    RgbaImage {
        width: SIDE.0,
        height: SIDE.1,
        data: [0, 0, 0xFF, 0xFF].repeat((SIDE.0 * SIDE.1) as usize),
        is_srgb: false,
    }
}

#[test]
fn a_pack_saved_over_its_own_file_streams_through_a_file_beside_it_and_reads_its_replacement_back()
{
    let dir = tempfile::tempdir().expect("a scratch directory");
    let source = written(dir.path(), &pack(0xF800));
    std::fs::create_dir(dir.path().join("sub")).expect("a sub folder");
    let same_file = dir.path().join("sub").join("..").join("textures.ttpf");
    let mut state = AppState::new();
    let doc = open(&mut state, source.clone());
    let name = match &state.document(doc).expect("open").payload {
        DocPayload::Ttpf(ttpf) => ttpf.name(0),
        _ => panic!("a .ttpf payload"),
    };
    let options = or_io::authoring::TextureBuildOptions::default();
    let choice = or_io::authoring::FormatChoice::Automatic;
    (state.import_texture_over(doc, Source::Document, &name, &blue(), choice, &options))
        .expect("the pack's texture is replaced");
    assert!(
        save_as(&mut state, doc, &same_file),
        "{}",
        state.error_dialog.message
    );

    let saved = or_io::gta6::TexturePack::open(&source).expect("the saved pack opens");
    let decoded = decode_level(&saved.texture(0).expect("reads"), 0).expect("decodes");
    assert!(decoded
        .data
        .chunks(4)
        .all(|pixel| pixel == [0, 0, 0xFF, 0xFF]));
    assert!(!dir.path().join("textures.ttpf.tmp").exists());
    let reopened = match &state.document(doc).expect("still open").payload {
        DocPayload::Ttpf(ttpf) => ttpf.pack.clone(),
        _ => panic!("a .ttpf payload"),
    };
    assert_eq!(
        reopened.rows, saved.rows,
        "the document reads the rows the save wrote"
    );
    let shown = decode_level(&reopened.texture(0).expect("reads"), 0).expect("decodes");
    assert_eq!(shown.data, decoded.data);
}

#[test]
fn a_pack_saved_over_another_tab_s_file_leaves_that_tab_s_edits_to_ask_first() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let target = written(dir.path(), &pack(0xF800));
    let other = dir.path().join("other.ttpf");
    std::fs::write(&other, pack(0x07E0)).expect("written");
    let mut state = AppState::new();
    let edited = open(&mut state, target.clone());
    let name = match &state.document(edited).expect("open").payload {
        DocPayload::Ttpf(ttpf) => ttpf.name(0),
        _ => panic!("a .ttpf payload"),
    };
    let options = or_io::authoring::TextureBuildOptions::default();
    let choice = or_io::authoring::FormatChoice::Automatic;
    (state.import_texture_over(edited, Source::Document, &name, &blue(), choice, &options))
        .expect("the pack's texture is replaced");
    let saved = open(&mut state, other);
    assert!(
        save_as(&mut state, saved, &target),
        "{}",
        state.error_dialog.message
    );
    assert!(
        state.document(edited).expect("open").dirty,
        "its replacement is kept"
    );
    assert!(state.prompts.reload_conflicts.iter().any(|p| p == &target));
}

#[test]
fn a_pack_save_stopped_before_its_rename_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let source = written(dir.path(), &pack(0xF800));
    let ttpf = crate::state::ttpf_document::TtpfDocument::open(&source).expect("opens");
    let cancel = or_job::Cancel::new();
    cancel.set();
    let stopped =
        crate::state::ttpf_document::saved(&ttpf, &source, &cancel, crate::state::DocumentId(0), 0);
    assert!(matches!(stopped, crate::state::SaveResult::Stopped));
    assert!(std::fs::read(&source).expect("read") == pack(0xF800));
    assert!(!dir.path().join("textures.ttpf.tmp").exists());
}
