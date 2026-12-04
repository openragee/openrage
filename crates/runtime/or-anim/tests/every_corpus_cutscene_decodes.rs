//! Every `.cut` of the corpus reads as a cutscene, and one staged with its first section's clips finds its camera's clip there.

use or_anim::cutscene::{clip_key, Cutscene};
use or_io::meta::MetaDocument;

const WHAT: &str = "every_corpus_cutscene_decodes";

/// The name a corpus file stands for: the corpus prefixes a file's archive with `__`.
fn stem(path: &std::path::Path) -> String {
    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().to_lowercase());
    name.rsplit("__").next().unwrap_or(&name).to_string()
}

#[test]
fn every_corpus_cutscene_decodes_and_finds_its_camera_clip() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let Some(cuts) = or_test_support::Corpus::new(manifest, "cut")
        .all_targets()
        .find_or_skip(WHAT)
    else {
        return;
    };
    let clips = or_test_support::Corpus::new(manifest, "ycd")
        .all_targets()
        .find();
    let mut paired = 0;
    for path in &cuts {
        let bytes = std::fs::read(path).expect("the corpus file reads");
        let document = MetaDocument::parse(or_io::meta::default_library(), bytes)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let cut = Cutscene::from_meta(&document.instance)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(cut.duration > 0.0, "{}: no duration", path.display());
        assert!(!cut.objects.is_empty(), "{}: no objects", path.display());
        let sections = cut.sections();
        assert!(
            sections.windows(2).all(|w| w[0] < w[1]) && sections.iter().all(|s| *s < cut.duration),
            "{}: sections {sections:?} past {}",
            path.display(),
            cut.duration
        );
        let camera = cut
            .camera()
            .and_then(|c| c.anim_base)
            .unwrap_or_else(|| panic!("{}: no camera clip base", path.display()));

        let first = format!("{}-0.ycd", stem(path));
        let staged = clips.iter().find(|clip| {
            clip.file_name()
                .is_some_and(|n| n.to_string_lossy().to_lowercase().ends_with(&first))
        });
        if let Some(staged) = staged {
            let Ok(or_io::Asset::Clips(dictionary)) = or_io::open(staged) else {
                panic!("{}: not a clip dictionary", staged.display());
            };
            assert!(
                or_anim::clip::clip(&dictionary, clip_key(camera, 0)).is_some(),
                "{}: the camera's clip is not in its first section",
                path.display()
            );
            paired += 1;
        }
    }
    if paired == 0 {
        or_test_support::skip_corpus(
            WHAT,
            "no .cut is staged beside its first section's .ycd, so no clip was looked for",
        );
    }
}
