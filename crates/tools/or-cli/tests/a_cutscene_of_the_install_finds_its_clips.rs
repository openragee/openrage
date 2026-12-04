//! A cutscene of a real install, read from its archive, finds its camera's clip in its first
//! section's clip dictionary and a cast member's clip in one of its sections.

use std::collections::BTreeMap;
use std::sync::Arc;

use or_anim::cutscene::{clip_key, Cutscene};
use or_title::vfs::{build_mounted_game, DlcCutoff};
use or_title::GtaInstall;

const WHAT: &str = "a_cutscene_of_the_install_finds_its_clips";

#[test]
fn a_cutscene_of_the_install_finds_its_clips() {
    let roots = or_test_support::game_roots();
    let Some(root) = roots.first() else {
        or_test_support::skip_install(
            WHAT,
            format_args!("set {} to an install root", or_test_support::GAME_ROOT_ENV),
        );
        return;
    };
    let exe = or_title::Game::detect_from_root(root).and_then(|game| game.find_executable(root));
    let Some(exe) = exe else {
        or_test_support::skip_install(WHAT, "no executable, so no keys");
        return;
    };
    let Ok(keys) = or_io::container::rpf::crypto::extract_keys(&exe, &|_| {}) else {
        or_test_support::skip_install(WHAT, "key extraction failed");
        return;
    };
    let crypto: Arc<dyn or_io::container::rpf::crypto::RpfCryptoProvider> =
        Arc::new(or_io::container::rpf::crypto::Gta5RetailCryptoProvider::new(Arc::new(keys)));
    let game = build_mounted_game(
        &GtaInstall { root: root.clone() },
        crypto,
        DlcCutoff::BaseGame,
    )
    .expect("the install mounts");

    // Each `.cut` by its folder and name, and each clip dictionary by the same.
    let mut cuts: BTreeMap<String, String> = BTreeMap::new();
    let mut dictionaries: BTreeMap<String, String> = BTreeMap::new();
    game.for_each_file(|logical, _container, leaf| {
        let lower = logical.to_ascii_lowercase();
        if leaf.to_ascii_lowercase().ends_with(".cut") {
            cuts.insert(
                lower.trim_end_matches(".cut").to_string(),
                logical.to_string(),
            );
        } else if leaf.to_ascii_lowercase().ends_with(".ycd") {
            dictionaries.insert(
                lower.trim_end_matches(".ycd").to_string(),
                logical.to_string(),
            );
        }
    });
    let Some((stem, cut_path)) = cuts
        .iter()
        .find(|(stem, _)| dictionaries.contains_key(&format!("{stem}-0")))
    else {
        or_test_support::skip_install(WHAT, "no .cut stands beside its first section's .ycd");
        return;
    };
    let bytes = game.vfs.open(cut_path).expect("the .cut reads");
    let document = or_io::meta::MetaDocument::parse(or_io::meta::default_library(), bytes)
        .expect("the .cut decodes");
    let cut = Cutscene::from_meta(&document.instance).expect("it is a cutscene");

    let sections: Vec<Option<or_io::gta5::CrClipDictionary>> = (0..cut.sections().len())
        .map(|at| {
            let path = dictionaries.get(&format!("{stem}-{at}"))?;
            match or_io::from_bytes_as(&game.vfs.open(path)?, "ycd") {
                Ok(or_io::Asset::Clips(dictionary)) => Some(dictionary),
                _ => None,
            }
        })
        .collect();
    let first = sections[0]
        .as_ref()
        .expect("the first section's dictionary reads");
    let camera = cut
        .camera()
        .and_then(|c| c.anim_base)
        .expect("a camera with a clip");
    assert!(
        or_anim::clip::clip(first, clip_key(camera, 0)).is_some(),
        "{cut_path}: the camera's clip is not in its first section"
    );
    let posed = cut.cast().filter_map(|o| o.anim_base).any(|base| {
        (sections.iter().enumerate()).any(|(at, dictionary)| {
            dictionary
                .as_ref()
                .is_some_and(|d| or_anim::clip::clip(d, clip_key(base, at)).is_some())
        })
    });
    assert!(posed, "{cut_path}: no cast member's clip is in any section");
}
