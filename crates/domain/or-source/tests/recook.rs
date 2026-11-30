//! Saving a file inside a source recooks that one asset into a shadow output, and nothing else.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use or_io::codec::texture::GrcTextureFormat;
use or_source::asset::Source;
use or_source::cook::{Cooker, Recook};

/// A project folder holding a source and, beside it, the shadow folder a build reads.
struct Project {
    root: tempfile::TempDir,
    a: PathBuf,
    id_a: String,
}

impl Project {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let spec = |name| vec![Spec::new(name, GrcTextureFormat::DXT5, ramp(32, 32, 1))];
        let a = extract(root.path(), "a", &legacy_dictionary(&spec("bark")));
        let id = |dir: &Path| Source::open(dir).unwrap().manifest.id;
        Self {
            id_a: id(&a),
            a,
            root,
        }
    }

    fn shadow(&self) -> PathBuf {
        self.root.path().join("build").join("shadow")
    }

    fn output_of_a(&self) -> PathBuf {
        self.shadow().join(&self.id_a).join("a.ytd")
    }

    fn cooker(&self) -> Cooker {
        Cooker::new(self.shadow())
    }
}

fn problems(event: Recook) -> Vec<or_source::Problem> {
    match event {
        Recook::Failed { problems, .. } => problems,
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn a_header_that_is_hostile_fails_as_data_and_the_previous_output_stays() {
    let project = Project::new();
    let mut cooker = project.cooker();
    assert!(matches!(
        cooker.recook(&project.a.join("asset.json")),
        Recook::Cooked { .. }
    ));
    let good = fs::read(project.output_of_a()).unwrap();

    let dds = project.a.join("textures/bark.dds");
    let whole = fs::read(&dds).unwrap();
    for (width, height, mips) in [(0x7FFF_FFFFu32, 0x7FFF_FFFFu32, 1u32), (32, 32, u32::MAX)] {
        let mut hostile = whole.clone();
        hostile[12..16].copy_from_slice(&height.to_le_bytes());
        hostile[16..20].copy_from_slice(&width.to_le_bytes());
        hostile[28..32].copy_from_slice(&mips.to_le_bytes());
        fs::write(&dds, &hostile).unwrap();
        let listed = problems(cooker.recook(&dds));
        assert_eq!(listed[0].file.as_deref(), Some("textures/bark.dds"));
        assert_eq!(listed[0].texture.as_deref(), Some("bark"));
        assert_eq!(fs::read(project.output_of_a()).unwrap(), good);
    }
}
