//! A project opened with its sources, and a pack built from one.

use crate::state::workbench::AssetRow;
use crate::state::{AppState, Prefs};
use or_project::{
    build_all, BatchBuilt, BuildOptions, Container, Cook, Module, Output, OutputKind, Project,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HANDLING: &[u8] = b"<?xml version=\"1.0\"?>\n<CHandlingDataMgr/>\n";

/// The pack file a build of two jackets and a handling file wrote as `kind`: a `dlc.rpf`, or the `.oiv` package.
pub(crate) fn a_built_pack(root: &Path, kind: OutputKind) -> PathBuf {
    // ⚠ The project is a folder of its own: a build is refused into the project's folder or inside it.
    let dir = &root.join("source");
    let pack = dir.join("source_pack");
    or_wardrobe::edit::create(&pack, "demo").unwrap();
    let drop = dir.join("drop");
    std::fs::create_dir_all(&drop).unwrap();
    let c = "mp_m_freemode_01_mp_m_demo";
    for n in 0..2 {
        let tag = format!("jacket{n}");
        let ydd = format!("{c}^jbib_00{n}_u.ydd");
        let ytd = format!("{c}^jbib_diff_00{n}_a_uni.ytd");
        std::fs::write(drop.join(ydd), or_source::sample::drawables_of(&tag)).unwrap();
        std::fs::write(drop.join(ytd), or_source::sample::textures_of(&tag)).unwrap();
    }
    or_wardrobe::edit::add_clothes(&pack, &[drop]).unwrap();
    // A file a clothing pack does not read, registered under a type, which a reopened project keeps under `files/`.
    let extension = if kind == OutputKind::OivPackage {
        "oiv"
    } else {
        "rpf"
    };
    let handling = dir.join("data/handling.meta");
    std::fs::create_dir_all(handling.parent().unwrap()).unwrap();
    std::fs::write(&handling, HANDLING).unwrap();
    let mut files = Module::files("files");
    files
        .set_file_type("data/handling.meta", Some("HANDLING_FILE"))
        .unwrap();
    let container = Container {
        modules: vec![Module::clothing("wardrobe", "source_pack"), files],
        outputs: vec![Output::of(kind, "out", "demo", &["wardrobe", "files"])],
    };
    let file = dir.join("demo.openrage-proj");
    Project::create(&file, &container, &[handling]).unwrap();
    let plans = or_wardrobe::plans(&Project::load(&file).unwrap(), "out").unwrap();
    let out = root.join("built");
    let cook = |source: &Path, scratch: &Path| {
        or_source::cook::cook_source(source, scratch).map_err(or_source::cook::sentences)
    };
    let BatchBuilt {
        built,
        error: stopped,
    } = build_all(
        &plans,
        &out,
        &BuildOptions::default().with_cook(&cook as &Cook),
    );
    assert!(stopped.is_none(), "{stopped:?}");
    std::fs::read_dir(&built[0].folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == extension))
        .unwrap_or_else(|| panic!("no .{extension} in {}", built[0].folder.display()))
}

pub(crate) fn write(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

pub(crate) fn png(path: &Path, shade: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([shade, 0, 0, 255]))
        .save(path)
        .unwrap();
}

/// A textures source `logo.textures.src` in `folder` holding one image, which compiles as a new texture.
fn source(folder: &Path) -> PathBuf {
    let dir = folder.join("logo.textures.src");
    write(
        &dir.join("asset.json"),
        br#"{
  "created_with": "openrage test",
  "format": "openrage-source",
  "id": "7c1e2b0a-5d1f-4e7a-9b3c-2a6f0d8e4c11",
  "kind": "textures",
  "name": "logo",
  "notes": "",
  "origin": { "from_game": false, "how": "authored" },
  "platform": "win64",
  "schema": 1,
  "target": "gen8"
}
"#,
    );
    write(&dir.join("textures.json"), b"{ \"textures\": [] }\n");
    png(&dir.join("textures/logo.png"), 40);
    dir
}

/// A project of two scripts, a missing file and a source folder, with one build, opened in a state.
pub(crate) fn opened(dir: &Path) -> (AppState, PathBuf) {
    let folder = dir.join("police_pack");
    write(&folder.join("client.lua"), b"print('hello')");
    write(
        &folder.join("data/vehicles.meta"),
        b"<CVehicleModelInfo__InitDataList/>",
    );
    source(&folder);
    let mut container = Container::default();
    container
        .outputs
        .push(Output::fivem_resource("fivem", "police_pack", &["files"]));
    let file = folder.join("police_pack.openrage-proj");
    Project::create(
        &file,
        &container,
        &[
            folder.join("client.lua"),
            folder.join("data/vehicles.meta"),
            folder.join("missing_hat.ydd"),
        ],
    )
    .expect("a new project");
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state.load_project_from(file.clone());
    (state, file)
}

/// Polls the workbench until `done`, which a worker's answer makes true.
pub(crate) fn until(state: &mut AppState, what: &str, done: impl Fn(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        state.poll_workbench();
        if done(state) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn row<'a>(state: &'a AppState, name: &str) -> &'a AssetRow {
    state
        .workbench
        .rows()
        .iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no asset named {name}: {:?}", state.workbench.rows()))
}
