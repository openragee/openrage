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
    let summary = super::super::export::run(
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
fn an_untouched_export_imports_nothing() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let source = source(dir.path());
    let exp = dir.path().join("exp");
    exported(&source, &exp);
    let out = dir.path().join("out");
    let (report, ok) = import(
        &ask(&source, &exp, &out),
        &fixture::keys(),
        &resolver(),
        &Cancel::new(),
    )
    .expect("it imports");
    assert!(ok, "{report}");
    assert!(report.contains("Nothing to import"), "{report}");
    assert!(!report.contains("names no row"), "{report}");
    assert!(!out.exists(), "nothing was written");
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

#[test]
fn a_package_packed_from_the_export_installs_to_what_the_import_writes() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let source = source(dir.path());
    let exp = dir.path().join("exp");
    exported(&source, &exp);
    edited(&exp);
    let (keys, resolver) = (fixture::keys(), resolver());
    let out = dir.path().join("out");
    import(&ask(&source, &exp, &out), &keys, &resolver, &Cancel::new()).expect("it imports");

    let package = dir.path().join("package");
    let made = ModPackage {
        name: "zq".into(),
        version: "1".into(),
        author: String::new(),
        about: String::new(),
        files: Vec::new(),
    };
    let report = pack_from_export(
        &exp,
        &source,
        &package,
        made,
        &keys,
        &resolver,
        &Cancel::new(),
    )
    .expect("it packs");
    assert!(report.contains("with 2 row(s)"), "{report}");
    let read = ModPackage::read(&package).expect("the package reads");
    assert!(
        read.files.iter().all(|f| f.archive == "parent.rpf"),
        "{read:?}"
    );

    let install = dir.path().join("install");
    fs::create_dir_all(&install).expect("a folder");
    fs::copy(&source, install.join("parent.rpf")).expect("copied");
    or_project::gta6_mod::install(&install, &keys, &[(package, read)], &mut |_, _| true)
        .expect("it installs");
    let installed = fs::read(install.join("parent.rpf")).expect("in place");
    assert!(installed == fs::read(out.join("parent.rpf")).expect("written"));
}

#[test]
fn a_text_json_sets_adds_and_removes_labels() {
    let mut table = table();
    let json = serde_json::json!({ "0x00000101": "one", "0x00000203": "added" });
    texts_into(&mut table, json.as_object().expect("an object")).expect("taken");
    let texts: Vec<(u32, &str)> = table.texts().collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts.contains(&(0x101, "one")) && texts.contains(&(0x203, "added")));
    let wrong = serde_json::json!({ "0x00000101": ["a list"] });
    assert!(texts_into(&mut table, wrong.as_object().expect("an object")).is_err());
}

#[test]
fn a_row_owns_its_file_its_xml_or_json_and_its_folder() {
    let mut left: BTreeSet<String> = [
        "a.rpf/x.ytd/p.png",
        "a.rpf/x.ytd.json",
        "a.rpf/x.ytdz",
        "a.rpf/y",
    ]
    .map(String::from)
    .into();
    let owned = owned_files(&mut left, "a.rpf/x.ytd");
    assert_eq!(owned.len(), 2, "{owned:?}");
    assert_eq!(left.len(), 2, "{left:?}");
    assert_eq!(rel_of("a.rpf/q:z/./b"), "a.rpf/q_z/b");
    assert_eq!(numbered("a.rpf/x.#dr", 7), "a.rpf/x#7.#dr");
    assert_eq!(stem_of("a.rpf/props/prop.#dr"), "prop");
}

#[test]
fn import_needs_from_and_out_unless_a_dry_run() {
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(run(&args(&["a.rpf"])), ExitCode::from(2));
    assert_eq!(run(&args(&["a.rpf", "--from", "d"])), ExitCode::from(2));
    assert_eq!(
        run(&args(&["a.rpf", "b.rpf", "--from", "d", "--dry-run"])),
        ExitCode::from(2)
    );
}
