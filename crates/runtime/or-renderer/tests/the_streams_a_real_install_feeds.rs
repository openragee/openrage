//! Over a real install at fixed cameras: whether each mesh a selection draws feeds, from its own
//! bytes as the store holds them, every input the vertex programs of its effect's G-buffer and
//! cascade techniques read, what the others lack, and what the store rewrites as it uploads.
//!
//! ⚠ Needs an install and a baked pack: without either the test records a skip and has checked
//! nothing. It reads every map of the install where no index of it is kept under the build's
//! scratch folder, which is why the suite is in the slow tier.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use or_io::container::rpf::crypto::{extract_keys, Gta5RetailCryptoProvider, RpfCryptoProvider};
use or_io::gta5::shaders::spirv_pack::{SpirvPack, MANIFEST_FILE};
use or_renderer::game_shaders::gta5::{effect_of, materials, streams};
use or_renderer::game_shaders::store::{admits, converted, Lack, StoreError};
use or_title::vfs::{build_mounted_game_with, DlcCutoff, MountOptions};
use or_title::GtaInstall;
use or_world::contract::{WorldInstall, WorldSpec};
use or_world::driver::Driver;
use or_world::kept;
use or_world::model::{AssetKey, ElementFormat, Moment, Semantic, Switched};
use or_world::streaming::NodeState;
use or_world_gta5::{Gta5World, BOX, ENHANCED, LEGACY, TITLE};

/// The cameras `or-world-gta5`'s install suite asks every install about.
const CAMERAS: [Vec3; 8] = [
    Vec3::new(0.0, 0.0, 72.0),
    Vec3::new(-75.0, -820.0, 326.0),
    Vec3::new(-1040.0, -2740.0, 20.0),
    Vec3::new(1700.0, 3250.0, 41.0),
    Vec3::new(-1100.0, 4900.0, 220.0),
    Vec3::new(2500.0, -400.0, 95.0),
    Vec3::new(130.0, 6600.0, 32.0),
    Vec3::new(-3000.0, 30.0, 10.0),
];

const WHAT: &str = "every_mesh_drawn_at_fixed_cameras_feeds_its_effects_programs_or_is_listed";
const PACK: &str = "OPENRAGE_GAME_PACK";

/// What the cameras came to, summed.
#[derive(Default)]
struct Fed {
    meshes: usize,
    /// Meshes no shader of their group draws, and those whose effect the pack does not name.
    unshaded: usize,
    no_effect: usize,
    /// Meshes whose effect has none of the world's G-buffer and cascade techniques.
    no_technique: usize,
    /// Meshes with every stream the programs of those techniques read, and the programs matched for them.
    whole: usize,
    programs: usize,
    /// Meshes that lack a stream, by what they lack and why.
    lacking: BTreeMap<BTreeSet<(Option<Semantic>, Lack)>, usize>,
    /// Meshes of a skinned model, and those of them with every stream.
    skinned: [usize; 2],
    /// Elements the store rewrites as it uploads, and their values, by the encoding the file states.
    rewritten: BTreeMap<ElementFormat, [u64; 2]>,
    /// Elements by the encoding the file states, whatever reads them.
    elements: BTreeMap<ElementFormat, u64>,
    /// Meshes the store refuses, by why.
    refused: BTreeMap<String, usize>,
    /// The vertex layouts met, each once.
    layouts: BTreeSet<Vec<(Semantic, ElementFormat, u32)>>,
}

#[test]
fn every_mesh_drawn_at_fixed_cameras_feeds_its_effects_programs_or_is_listed() {
    let roots = or_test_support::game_roots();
    let Some(root) = roots.first() else {
        let variable = or_test_support::GAME_ROOT_ENV;
        or_test_support::skip_install(WHAT, format_args!("set {variable} to an install root"));
        return;
    };
    let Some(pack) = std::env::var_os(PACK).map(PathBuf::from) else {
        or_test_support::skip_install(WHAT, format_args!("{PACK} names no pack"));
        return;
    };
    let game = or_title::Game::detect_from_root(root).expect("a game in the folder");
    let exe = game.find_executable(root).expect("its executable");
    let id = [LEGACY, ENHANCED]
        .into_iter()
        .find(|id| id.0 == game.profile().id())
        .expect("an install of GTA V");
    let text = std::fs::read_to_string(pack.join(MANIFEST_FILE)).expect("the pack's manifest");
    let pack: SpirvPack = serde_json::from_str(&text).expect("a manifest");
    let root = std::fs::canonicalize(root).expect("the install's folder");
    let world = Arc::new(Gta5World::over(mounted(&root, &exe), root.clone()));
    let spec = WorldSpec::of(id, &root);
    let config = Path::new(env!("CARGO_TARGET_TMPDIR")).join("the-streams-a-real-install-feeds");
    let file = kept::file_for(&config, TITLE, &spec);
    let install: &dyn WorldInstall = &*world;
    let (index, report) = kept::refresh(TITLE, &spec, install, &file).expect("the index builds");
    assert!(report.not_kept.is_none(), "{:?}", report.not_kept);
    let index = Arc::new(index);
    let at = Moment::noon(u64::from(or_io::string_hash(b"EXTRASUNNY")));
    let mut fed = Fed::default();
    for eye in CAMERAS {
        let as_install: Arc<dyn WorldInstall> = world.clone();
        let mut driver = Driver::new(as_install, Arc::clone(&index));
        let view = (driver.policy()).view(eye, Vec3::ZERO, std::f32::consts::FRAC_PI_4);
        driver.stream(&view, &at, &Switched::default(), None, usize::MAX);
        let selected = driver.select(&view, &at, &|_: AssetKey| NodeState::Ready);
        let asks: Vec<AssetKey> = (selected.instances.models.iter().copied())
            .filter(|ask| *ask != BOX)
            .collect();
        let mut outcomes = Vec::new();
        world.read_models(&index, &asks, &mut outcomes);
        for model in outcomes.iter().filter_map(|o| o.model.as_ref().ok()) {
            let record = materials(model).expect("GTA V's record");
            for (lod, level) in model.lods.iter().enumerate() {
                for (at, mesh) in level.meshes.iter().enumerate() {
                    fed.meshes += 1;
                    for element in &mesh.layout.elements {
                        *fed.elements.entry(element.format).or_default() += 1;
                        if converted(element.format).is_some() {
                            let counted = fed.rewritten.entry(element.format).or_default();
                            counted[0] += 1;
                            counted[1] += mesh.vertex_count() as u64;
                        }
                    }
                    (fed.layouts).insert(
                        (mesh.layout.elements.iter())
                            .map(|e| (e.semantic, e.format, e.offset))
                            .collect(),
                    );
                    if let Err(why) = admits(&mesh.layout, mesh.vertices.len()) {
                        let why = match why {
                            StoreError::Stride(_) => "a vertex that is no multiple of four bytes",
                            _ => "another reason",
                        };
                        *fed.refused.entry(why.to_owned()).or_default() += 1;
                    }
                    let Some((material, drawn_by)) = record.of_mesh(lod, at) else {
                        fed.unshaded += 1;
                        continue;
                    };
                    let Some(effect) = effect_of(&pack, material) else {
                        fed.no_effect += 1;
                        continue;
                    };
                    let read = streams(&pack, effect, drawn_by, &mesh.layout);
                    if read.programs == 0 {
                        fed.no_technique += 1;
                        continue;
                    }
                    fed.programs += read.programs;
                    fed.skinned[0] += usize::from(drawn_by.skinned);
                    match read.lacking.is_empty() {
                        true => {
                            fed.whole += 1;
                            fed.skinned[1] += usize::from(drawn_by.skinned);
                        }
                        false => *fed.lacking.entry(read.lacking).or_default() += 1,
                    }
                }
            }
        }
    }
    let lacking: usize = fed.lacking.values().sum();
    println!(
        "{}: of {} meshes at the {} cameras, {} have every stream the {} vertex programs of their effect's G-buffer and cascade techniques read and {lacking} lack one; {} are drawn by an effect with none of those techniques, {} by an effect the pack does not name and {} by no shader",
        id.0,
        fed.meshes,
        CAMERAS.len(),
        fed.whole,
        fed.programs,
        fed.no_technique,
        fed.no_effect,
        fed.unshaded,
    );
    println!(
        "  of {} meshes of a skinned model with such a technique, {} have every stream",
        fed.skinned[0], fed.skinned[1]
    );
    for (lacks, meshes) in &fed.lacking {
        println!("  {meshes} lack {lacks:?}");
    }
    println!(
        "  {} vertex layouts; elements by the encoding their file states: {:?}",
        fed.layouts.len(),
        fed.elements
    );
    println!(
        "  rewritten as they are uploaded, elements and values by encoding: {:?}; meshes the store refuses: {:?}",
        fed.rewritten, fed.refused
    );
    // The measure is of something, and what is listed is listed with what it lacks.
    assert!(fed.meshes > 0 && fed.whole > 0 && fed.programs > 0);
    assert_eq!(
        fed.whole + lacking + fed.no_technique + fed.no_effect + fed.unshaded,
        fed.meshes
    );
    assert!((fed.lacking.keys()).all(|lacks| !lacks.is_empty()));
    // A share: a matching that fed nothing would list every mesh, and one that read no signature would list none.
    assert!(
        fed.whole * 2 > fed.meshes - fed.no_technique,
        "{} of {} meshes with such a technique have every stream",
        fed.whole,
        fed.meshes - fed.no_technique
    );
}

/// The install at `root` mounted with every pack, with the keys of `exe`.
fn mounted(root: &Path, exe: &Path) -> or_title::MountedGame {
    let keys = extract_keys(exe, &|_| {}).expect("the keys of the executable");
    let crypto: Arc<dyn RpfCryptoProvider> =
        Arc::new(Gta5RetailCryptoProvider::new(Arc::new(keys)));
    let install = GtaInstall {
        root: root.to_path_buf(),
    };
    let options = MountOptions::install_only();
    build_mounted_game_with(&install, crypto, DlcCutoff::All, options).expect("the install mounts")
}
