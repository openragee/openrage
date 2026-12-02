//! The water files a GTA V mount lists, each read through the mount: the reader types every
//! element and attribute the file states, and an unchanged file saves to the bytes it came as.
//!
//! The first test holds the walk and the checks on an install built here. ⚠ The second is
//! install-gated: `OPENRAGE_GAME_ROOT` names the installs, `;`-separated, and without one it
//! records its skip. A skipped suite has not passed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use or_io::container::rpf::crypto::{extract_keys, Gta5RetailCryptoProvider, RpfCryptoProvider};
use or_io::gta5::data::water::{is_water_file, CWaterData};
use or_test_support::{game_roots, skip_install, GAME_ROOT_ENV};
use or_title::{build_mounted_game, DlcCutoff, Game, GtaInstall, MountedGame};

/// The level's own water file, which every install holds.
const LEVEL_WATER: &str = "common:/data/levels/gta5/water.xml";

fn mount(root: &Path, crypto: Arc<dyn RpfCryptoProvider>) -> MountedGame {
    let install = GtaInstall {
        root: root.to_path_buf(),
    };
    build_mounted_game(&install, crypto, DlcCutoff::All).expect("the install mounts")
}

/// Every file of the mount that is named as a water file, by its path, with its bytes.
fn water_files(game: &MountedGame) -> Vec<(String, Vec<u8>)> {
    let mut paths = Vec::new();
    game.for_each_file(|logical, _, leaf| {
        if is_water_file(leaf) {
            paths.push(logical.to_string());
        }
    });
    paths
        .into_iter()
        .map(|path| {
            let bytes = (game.vfs.open(&path))
                .unwrap_or_else(|| panic!("{path}: the mount lists it and does not open it"));
            (path, bytes)
        })
        .collect()
}

/// How many water, calming and wave quads `bytes` hold, or why they do not pass.
fn checked(bytes: &[u8]) -> Result<[usize; 3], String> {
    let water = CWaterData::open(bytes).map_err(|e| e.to_string())?;
    let unnamed = water.unnamed();
    if !unnamed.is_empty() {
        return Err(format!("the reader does not type {unnamed:?}"));
    }
    let saved = water.save().map_err(|e| e.to_string())?;
    if saved != bytes {
        return Err("an unchanged file saves to other bytes".to_string());
    }
    let again = CWaterData::open(&saved).map_err(|e| format!("the save does not reopen: {e}"))?;
    if again != water || again.save().map_err(|e| e.to_string())? != saved {
        return Err("the save is not its own fixed point".to_string());
    }
    Ok([
        water.water_quads.len(),
        water.calming_quads.len(),
        water.wave_quads.len(),
    ])
}

/// The slow tier names this module: it mounts whole installs.
mod a_real_install {
    use super::*;

    #[test]
    fn every_water_file_is_typed_whole_and_saves_to_its_fixed_point() {
        let what = "every water file of a real install typed whole, at its fixed point";
        let roots: Vec<PathBuf> = game_roots()
            .into_iter()
            .filter(|root| {
                let edition = Game::detect_from_root(root);
                edition == Some(Game::GtaVLegacy) || edition == Some(Game::GtaVEnhanced)
            })
            .collect();
        if roots.is_empty() {
            skip_install(what, format_args!("no GTA V install; set {GAME_ROOT_ENV}"));
            return;
        }
        for root in roots {
            let edition = Game::detect_from_root(&root).expect("a GTA V install");
            let exe = (edition.find_executable(&root)).expect("an install has its executable");
            let keys = extract_keys(&exe, &|_| {}).expect("keys from the install's executable");
            let game = mount(
                &root,
                Arc::new(Gta5RetailCryptoProvider::new(Arc::new(keys))),
            );
            assert!(
                game.vfs.exists(LEVEL_WATER),
                "{}: no {LEVEL_WATER}",
                root.display()
            );
            let files = water_files(&game);
            assert!(
                !files.is_empty(),
                "{}: the mount lists no water file",
                root.display()
            );
            for (path, bytes) in files {
                let [water, calming, wave] = checked(&bytes)
                    .unwrap_or_else(|why| panic!("{}: {path}: {why}", root.display()));
                eprintln!(
                    "{}: {path}: {water} water, {calming} calming and {wave} wave quads",
                    root.display()
                );
                assert!(water > 0, "{}: {path}: no water quad", root.display());
            }
        }
    }

    #[test]
    fn the_seas_tuning_reads_and_a_weather_states_its_ripples() {
        let what =
            "the water tuning of a real install read typed, with the ripples of its weathers";
        let roots: Vec<PathBuf> = game_roots()
            .into_iter()
            .filter(|root| Game::detect_from_root(root) == Some(Game::GtaVLegacy))
            .collect();
        if roots.is_empty() {
            skip_install(what, format_args!("no GTA V install; set {GAME_ROOT_ENV}"));
            return;
        }
        for root in roots {
            let exe =
                (Game::GtaVLegacy.find_executable(&root)).expect("an install has its executable");
            let keys = extract_keys(&exe, &|_| {}).expect("keys from the install's executable");
            let game = mount(
                &root,
                Arc::new(Gta5RetailCryptoProvider::new(Arc::new(keys))),
            );
            let data = or_title::load_timecycle(&game.vfs);
            let tune = data.water_tune.expect("the install's water tuning reads");
            eprintln!("{}: {tune:?}", root.display());
            // The fog map is laid over a rectangle with a width and a depth, and the ripples and the glint have a size.
            assert!(tune.fog_max[0] > tune.fog_min[0] && tune.fog_max[1] > tune.fog_min[1]);
            assert!(tune.ripple_scale > 0.0 && tune.specular_falloff > 0.0);
            assert!(tune.water_color[3] > 0, "the sea has an opacity of its own");
            assert!(data
                .water
                .is_some_and(|water| !water.water_quads.is_empty()));
            let stated = |of: &or_io::gta5::data::weather::CWeatherTypeFromXmlFile| {
                (
                    of.name.clone(),
                    [of.wind_min, of.wind_max],
                    of.ripple_bumpiness,
                    [of.ripple_min_bumpiness, of.ripple_max_bumpiness],
                    of.ripple_bumpiness_wind_scale,
                    of.ocean_bumpiness,
                )
            };
            for of in &data.weather.weather_types {
                eprintln!("{:?}", stated(of));
                assert!(
                    of.ripple_min_bumpiness <= of.ripple_max_bumpiness,
                    "{}",
                    of.name
                );
            }
            // The weather a world opens under is among them, and roughens its water.
            let clear = data
                .weather
                .weather_type("CLEAR")
                .expect("the install has a clear weather");
            assert!(clear.ripple_bumpiness > 0.0 && clear.wind_max >= clear.wind_min);
        }
    }
}
