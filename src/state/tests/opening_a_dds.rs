//! A loose `.dds` opens as a one-texture document in the texture workspace,
//! shows each stored mip, exports, takes new pixels and saves back as DDS.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_io::authoring::{FormatChoice, TextureBuildOptions};
use or_io::codec::texture::{decode_level, format_of_dds, GrcTextureFormat, RgbaImage};
use or_io::dds::{caps, caps2, header_flags, pixel_format_flags, Dds, DdsHeader};

use crate::state::textures::{self, TextureSource};
use crate::state::{AppState, DocPayload, DocumentId, LoadingState};

/// Each level's one solid colour, as RGB565 and as the RGBA it decodes to.
const LEVELS: [(u16, [u8; 4]); 4] = [
    (0xF800, [255, 0, 0, 255]),
    (0x07E0, [0, 255, 0, 255]),
    (0x001F, [0, 0, 255, 255]),
    (0xFFFF, [255, 255, 255, 255]),
];

/// An 8x8 DXT1 with its four mips, each a different solid colour.
fn eight_by_eight_dxt1() -> Dds {
    let mut data = Vec::new();
    for (level, (colour, _)) in LEVELS.iter().enumerate() {
        let blocks = if level == 0 { 4 } else { 1 };
        for _ in 0..blocks {
            data.extend_from_slice(&colour.to_le_bytes());
            data.extend_from_slice(&[0; 6]);
        }
    }
    let mut header = DdsHeader {
        flags: header_flags::CAPS
            | header_flags::HEIGHT
            | header_flags::WIDTH
            | header_flags::PIXELFORMAT
            | header_flags::MIPMAPCOUNT,
        width: 8,
        height: 8,
        mip_map_count: LEVELS.len() as u32,
        caps: caps::TEXTURE | caps::COMPLEX | caps::MIPMAP,
        ..DdsHeader::default()
    };
    header.pixel_format.flags = pixel_format_flags::FOURCC;
    header.pixel_format.four_cc = u32::from_le_bytes(*b"DXT1");
    Dds {
        header,
        dxt10: None,
        data,
    }
}

fn open(state: &mut AppState, path: PathBuf) -> DocumentId {
    state.load_file(path.clone());
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() && Instant::now() < deadline {
        state.poll_load_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(state.loading, LoadingState::Idle),
        "{}: {}",
        path.display(),
        state.error_dialog.message
    );
    state
        .active_document
        .expect("the file opened as a document")
}

fn saved_as(state: &mut AppState, path: &Path) -> Vec<u8> {
    assert!(state.save_active_document_as(path.to_path_buf()));
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.save_receiver.is_some() && Instant::now() < deadline {
        state.poll_save_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::read(path).expect("the save wrote the file")
}

fn first_pixel(image: &RgbaImage) -> [u8; 4] {
    image.data[..4].try_into().expect("a pixel")
}

#[test]
fn a_replaced_dds_saves_back_as_dds() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = dir.path().join("paint.dds");
    eight_by_eight_dxt1().save(&path).expect("written");
    let mut state = AppState::new();
    let doc = open(&mut state, path);

    let mut image = RgbaImage::new(16, 16);
    for y in 0..16 {
        for x in 0..16 {
            image.set_pixel(x, y, [0, 0, 255, 128]);
        }
    }
    assert!(state.texture_dictionary_is_editable(doc, TextureSource::Document));
    state
        .import_texture_over(
            doc,
            TextureSource::Document,
            "paint",
            &image,
            FormatChoice::Fixed(GrcTextureFormat::DXT5),
            &TextureBuildOptions {
                srgb: false,
                ..TextureBuildOptions::default()
            },
        )
        .expect("the replace path takes a .dds");

    let saved = Dds::from_bytes(&saved_as(&mut state, &dir.path().join("saved.dds")))
        .expect("the save is a DDS");
    assert_eq!((saved.header.width, saved.header.height), (16, 16));
    assert_eq!(
        format_of_dds(&saved).expect("a format"),
        (GrcTextureFormat::DXT5, false)
    );
    assert_eq!(saved.header.mip_map_count, 5);
    let reopened = DocPayload::Dds(
        crate::state::dds_document::open("saved", &saved).expect("the save reopens"),
    );
    let texture = textures::texture_at(&reopened, TextureSource::Document, "saved")
        .expect("the reopened texture");
    let top = decode_level(&texture, 0).expect("decodes");
    assert_eq!(first_pixel(&top)[2], 255);
}

#[test]
fn a_cube_map_is_refused_rather_than_cut_to_one_face() {
    let mut cube = eight_by_eight_dxt1();
    cube.header.caps2 = caps2::CUBEMAP;
    let error = crate::state::dds_document::open("sky", &cube).unwrap_err();
    assert!(error.contains("cube"), "unhelpful: {error}");
}
