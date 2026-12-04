//! Small resources built in memory or staged on disk, and the loads that open them.

use crate::state::document::RpfNodeId;
use crate::state::{AppState, DocPayload, Document, DocumentId, LoadingState, ResourceImage};
use or_io::authoring::TextureBuildOptions;
use or_io::codec::texture::{GrcTextureFormat, RgbaImage};
use or_io::container::resource::Rsc7;
use or_io::decl::File;
use or_io::gta5::gen8::GrcTexture;
use or_io::gta5::texture_dict::gen8::PROCESSED;
use or_io::gta5::PgDictionary;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A Legacy drawable whose resource image is all zeros, at `path`.
pub(crate) fn drawable(state: &mut AppState, path: &str) -> DocumentId {
    let format = or_io::gta5::formats::format("ydr").expect(".ydr is declared");
    let version = or_io::container::resource::ResourceType::Ydr
        .read_versions()
        .into_iter()
        .find(|v| format.target_of_version(*v) == Ok(or_io::Generation::Gen8))
        .expect("a Legacy .ydr version");
    let seal = Rsc7::invent_single_chunk_seal(version, 0x4000).expect("a seal");
    let data = vec![0; seal.total_size() as usize];
    let image = ResourceImage {
        virtual_size: data.len(),
        data,
        seal,
    };
    let id = state.alloc_doc_id();
    let payload = DocPayload::Resource(or_io::Asset::Drawable(Default::default()));
    let doc = Document::new(id, Some(path.into()), payload).with_resource(Some(Arc::new(image)));
    state.documents.push(doc);
    state.active_document = Some(id);
    id
}

/// The `n`th field of `doc`'s described grid that takes a float, with its label.
pub(crate) fn float_field(
    state: &AppState,
    doc: DocumentId,
    n: usize,
) -> (String, or_editor::Edit) {
    let doc = state.document(doc).expect("open");
    let (pack, root) = crate::state::described_root(doc).expect("a drawable is described");
    let image = doc.resource.as_ref().expect("an image");
    let summary = or_editor::Summary::of(&pack, &root, image.view(), 0).expect("a summary");
    summary
        .rows
        .iter()
        .filter_map(|row| Some((row.label.clone(), row.edit?)))
        .filter(|(_, edit)| matches!(edit.kind, or_editor::EditKind::F32))
        .nth(n)
        .expect("the grid offers that many floats")
}

/// A `.ytd` of one texture of `width` by `height` that stores one mip.
pub(crate) fn ytd(name: &str, width: u32, height: u32) -> Vec<u8> {
    let mut image = RgbaImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            image.set_pixel(x, y, [(x * 3 % 256) as u8, (y * 5 % 256) as u8, 90, 255]);
        }
    }
    let mut texture = GrcTexture {
        name: name.to_string(),
        resource_type_and_conversion_flags: PROCESSED,
        ..Default::default()
    };
    let options = TextureBuildOptions {
        mip_levels: Some(1),
        allow_npot: true,
        ..TextureBuildOptions::default()
    };
    texture
        .set_pixels(GrcTextureFormat::DXT1, &image, &options)
        .unwrap();
    let mut dictionary = PgDictionary::<GrcTexture>::default();
    dictionary.insert(texture);
    dictionary.to_bytes().unwrap()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(120);
    while !done() {
        assert!(Instant::now() < deadline, "{what} did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn with_keys(root: &Path) -> AppState {
    let mut state = AppState::default();
    state.keys.start_extraction(root.join("GTA5.exe"));
    wait_until("the key extraction", || state.keys.poll().is_some());
    assert!(
        state.keys.has_keys(),
        "no keys: {:?}",
        state.keys.extraction.last_error
    );
    state
}

/// The node `path` names under the game root, each archive on the way expanded as the tree does.
pub(crate) fn node_at(state: &mut AppState, game: DocumentId, path: &str) -> RpfNodeId {
    let mut node = match &state.document(game).expect("the game root").payload {
        DocPayload::Rpf(rpf) => rpf.session.root_id(),
        _ => unreachable!("the game root is an archive document"),
    };
    for name in path.split('/') {
        state.request_expand(game, node);
        wait_until("the tree's expansion", || {
            state.poll_expansions();
            !state.bg.expander.is_in_flight(game, node)
        });
        let DocPayload::Rpf(rpf) = &state.document(game).expect("the game root").payload else {
            unreachable!("the game root is an archive document");
        };
        node = rpf
            .session
            .children_of(node)
            .into_iter()
            .find(|id| {
                rpf.session
                    .node(*id)
                    .is_some_and(|n| n.name.eq_ignore_ascii_case(name))
            })
            .unwrap_or_else(|| panic!("{path}: the tree has no {name}"));
    }
    node
}

/// The document a finished load left active, or the error it reported.
pub(crate) fn finish_load(state: &mut AppState) -> Result<DocumentId, String> {
    wait_until("the load", || {
        state.poll_load_result();
        state.io_queue.load_receiver.is_none()
    });
    match &state.loading {
        LoadingState::Error(message) => Err(message.clone()),
        _ => Ok(state.active_document.expect("the load left a document")),
    }
}
