//! `rpf9 import` and `gta6 mod pack --from-export` over a synthesised archive of a plain file, a
//! texture dictionary and a text table, exported, edited and taken back.

use std::io::Cursor;

use or_io::codec::texture::{encode_png, RgbaImage};
use or_io::container::rpf::gta6_container_write::{build, platform_of, Rpf9IndexKey, Rpf9NewBody};
use or_io::container::rpf::Rpf9Form;
use or_io::gta6::headerless::{write_dictionary, DictionaryModel, ModelTexture};
use or_io::gta6::text::TextEntry;

use super::fixture::{self, Body as Made};
use super::*;

const NOTE: &str = "zq/note.txt";
const PAINT: &str = "zq/paint.ytd";
const TEXTS: &str = "zq/texts.gxt2";

fn resolver() -> NameResolver {
    let mut resolver = NameResolver::new();
    for name in [NOTE, PAINT, TEXTS] {
        resolver.insert(name_hash64(name.as_bytes()), name);
    }
    resolver
}

/// Bytes no DEFLATE level shrinks much.
fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut x = 0x9E37_79B9u32 ^ seed;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect()
}

/// A dictionary of one 64x64 BC1 texture of one level, "zq_paint", its blocks noise, loose.
fn paint() -> Vec<u8> {
    let paint =
        ModelTexture::tiled("zq_paint", 64, 64, 71, &[noise(16 * 16 * 8, 7)]).expect("it tiles");
    let model = DictionaryModel {
        textures: vec![paint],
        capacity: 1,
    };
    let sections = write_dictionary(&model).expect("planned");
    write_rpf9_resource(&sections).expect("a loose resource")
}

fn table() -> TextTable {
    let text = |key: u32, slot: u8, text: &str| TextEntry {
        key,
        group: 0,
        slot,
        item: TextItem::Text(text.to_string()),
    };
    TextTable {
        groups: 1,
        entries: vec![text(0x101, 0, "q7Xk2Pw9rT"), text(0x102, 1, "Lm3Zp8Qv1Y")],
    }
}

/// A text table of two labels, loose.
fn texts() -> Vec<u8> {
    let sections = Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: table().to_section().expect("written"),
        physical: Vec::new(),
    };
    write_rpf9_resource(&sections).expect("a loose resource")
}

/// `game/parent.rpf` under `dir`: a chunked plain file and two resources under 20-byte rows.
fn source(dir: &Path) -> PathBuf {
    let keys = fixture::keys();
    let like = fixture::archive(&[("zq/like.bin", Made::Raw(vec![1; 16]))]);
    let mount = Gta6Mount::open_root(&mut Cursor::new(&like[..]), &keys).expect("it opens");
    let key = Rpf9IndexKey::of(&mount.archive.toc).expect("its key");
    let platform = platform_of(&mount.archive.toc).expect("its platform");
    let entries = vec![
        (
            NOTE.to_owned(),
            Rpf9NewBody::Chunked(b"zq plain note ".repeat(64)),
        ),
        (
            PAINT.to_owned(),
            Rpf9NewBody::Resource {
                type_code: 0x05,
                loose: paint(),
            },
        ),
        (
            TEXTS.to_owned(),
            Rpf9NewBody::Resource {
                type_code: 0x6F,
                loose: texts(),
            },
        ),
    ];
    let plan = build(&entries, platform, &key, &keys).expect("built");
    let mut bytes = Vec::new();
    plan.write_to(&mut Cursor::new(Vec::<u8>::new()), &mut bytes)
        .expect("written");
    let folder = dir.join("game");
    fs::create_dir_all(&folder).expect("a folder");
    let path = folder.join("parent.rpf");
    fs::write(&path, bytes).expect("written");
    path
}

fn exported(source: &Path, out: &Path) {
    let roots = roots_of(source, None).expect("one root");
    let ask = BulkExport {
        out: out.to_path_buf(),
        open: true,
        jobs: 1,
        ..BulkExport::default()
    };
    let summary = or_gta6_interchange::bulk::run(
        &roots,
        &ask,
        &fixture::keys(),
        &resolver(),
        &Cancel::new(),
        &Progress::new(),
    )
    .expect("the export runs");
    assert_eq!(summary.total().failed, 0, "{summary:?}");
    assert_eq!(summary.total().converted, 2, "{summary:?}");
}

/// The picture and the text an edit changes in an export at `exp`.
fn edited(exp: &Path) {
    let picture = exp.join("parent.rpf/zq/paint.ytd/zq_paint.png");
    assert!(
        picture.is_file(),
        "the export wrote the texture as a picture"
    );
    let green = RgbaImage {
        width: 64,
        height: 64,
        data: [10u8, 200, 10, 255].repeat(64 * 64),
        is_srgb: false,
    };
    fs::write(&picture, encode_png(&green).expect("a PNG")).expect("written");
    let at = exp.join("parent.rpf/zq/texts.gxt2.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(&at).expect("the export wrote JSON")).expect("JSON");
    json["0x00000101"] = serde_json::json!("aaaaaaaaaa");
    fs::write(&at, serde_json::to_vec_pretty(&json).expect("JSON")).expect("written");
}

fn ask<'a>(source: &'a Path, from: &'a Path, out: &'a Path) -> Import<'a> {
    Import {
        source,
        from,
        out: Some(out),
        dry_run: false,
        skip_unfit: false,
        quiet: true,
    }
}

/// The body of the row `name` of the archive at `path`, as a patch takes it.
fn body_of(path: &Path, name: &str) -> (Option<Rpf9ScanFind>, Vec<u8>) {
    let keys = fixture::keys();
    let mut file = File::open(path).expect("opened");
    let mount = Gta6Mount::open_root(&mut file, &keys).expect("it opens");
    let entry = (mount.archive.entries.iter())
        .find(|e| e.name64 == name_hash64(name.as_bytes()))
        .cloned()
        .expect("the row");
    read_row(&mut file, &mount, &entry, &keys).expect("it reads")
}

#[test]
fn a_file_of_no_row_fails_the_import_and_is_named() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let source = source(dir.path());
    let exp = dir.path().join("exp");
    exported(&source, &exp);
    fs::write(exp.join("parent.rpf/zq/stray.bin"), b"no row").expect("written");
    let out = dir.path().join("out");
    let (report, ok) = import(
        &ask(&source, &exp, &out),
        &fixture::keys(),
        &resolver(),
        &Cancel::new(),
    )
    .expect("it imports");
    assert!(!ok, "a file left out fails the import: {report}");
    assert!(report.contains("stray.bin: names no row"), "{report}");
}

#[test]
fn a_changed_picture_and_text_import_as_exactly_their_two_rows() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let source = source(dir.path());
    let exp = dir.path().join("exp");
    exported(&source, &exp);
    edited(&exp);
    let out = dir.path().join("out");
    let (report, ok) = import(
        &ask(&source, &exp, &out),
        &fixture::keys(),
        &resolver(),
        &Cancel::new(),
    )
    .expect("it imports");
    assert!(ok, "{report}");
    assert!(
        report.contains("2 row(s) changed: 2 fit in place"),
        "{report}"
    );
    assert!(report.contains(super::super::patch::PATCHED), "{report}");

    let copy = out.join("parent.rpf");
    let len = |p: &Path| fs::metadata(p).expect("there").len();
    assert_eq!(len(&copy), len(&source), "a patched copy keeps its length");
    assert_eq!(body_of(&copy, NOTE), body_of(&source, NOTE), "untouched");
    assert_ne!(body_of(&copy, PAINT).1, body_of(&source, PAINT).1);
    let (find, body) = body_of(&copy, TEXTS);
    let sections = sections_of(find.as_ref(), &body).expect("a resource");
    let (table, _) = read_text(&sections.virtual_section).expect("a text table");
    let text = table.find(0x101).map(|e| e.item.clone());
    assert_eq!(text, Some(TextItem::Text("aaaaaaaaaa".into())));
    let kept = table.find(0x102).map(|e| e.item.clone());
    assert_eq!(kept, Some(TextItem::Text("Lm3Zp8Qv1Y".into())));
}
