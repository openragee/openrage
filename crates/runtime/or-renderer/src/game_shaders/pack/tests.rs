use std::collections::BTreeMap;

use or_io::gta5::shaders::spirv_pack::ShaderStageKind;
use or_io::gta5::shaders::spirv_pack::{
    Effect, Fidelity, NagaReach, Outcome, Pass, Production, Program, Reach, Reflection, Technique,
};

use super::*;

const KEY: &str = "ab12cd34";

fn manifest() -> SpirvPack {
    let mut pack = SpirvPack::new(Production {
        translator: "test".into(),
        legalizer: "test".into(),
    });
    pack.programs.insert(
        KEY.into(),
        Program {
            stage: ShaderStageKind::Pixel,
            source_bytes: 10,
            outcome: Outcome::Translated {
                spirv_bytes: 0,
                fidelity: Fidelity::Equivalent,
                lowerings: BTreeMap::new(),
                naga: NagaReach {
                    reached: Reach::MslWritten,
                    cause: None,
                },
            },
            reflection: Reflection::default(),
        },
    );
    pack.effects.push(Effect {
        name: "e".into(),
        source_path: "e.fxc".into(),
        vertex_type: 0,
        defaults: Default::default(),
        techniques: vec![Technique {
            name: "draw".into(),
            passes: vec![Pass {
                stages: BTreeMap::from([(ShaderStageKind::Pixel, KEY.to_string())]),
                states: Vec::new(),
            }],
        }],
    });
    pack
}

/// A pack folder holding `manifest` and, when given, one module for `KEY`.
fn pack_on_disk(manifest: &SpirvPack, module: Option<&[u8]>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(MANIFEST_FILE),
        serde_json::to_vec(manifest).unwrap(),
    )
    .unwrap();
    if let Some(module) = module {
        let path = dir.path().join(module_path(KEY));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, module).unwrap();
    }
    dir
}

#[test]
fn a_pack_of_another_version_is_refused_with_both_versions() {
    let mut other = manifest();
    other.schema_version = PACK_VERSION + 1;
    let dir = pack_on_disk(&other, None);
    let Err(error) = GamePack::open(dir.path()) else {
        panic!("a pack of another version opened");
    };
    assert!(matches!(
        error,
        PackError::Version { found, expected } if found == PACK_VERSION + 1 && expected == PACK_VERSION
    ));
    assert!(error
        .to_string()
        .contains(&format!("version {}", PACK_VERSION + 1)));
}

#[test]
fn a_module_that_is_missing_or_not_spirv_is_an_error_naming_its_program() {
    let dir = pack_on_disk(&manifest(), None);
    let pack = GamePack::open(dir.path()).unwrap();
    let Err(PackError::ModuleRead { key, .. }) = pack.module(KEY) else {
        panic!("a missing module read");
    };
    assert_eq!(key, KEY);

    let dir = pack_on_disk(&manifest(), Some(b"not spirv at all, not at all"));
    let pack = GamePack::open(dir.path()).unwrap();
    let Err(PackError::ModuleParse { key, message }) = pack.module(KEY) else {
        panic!("garbage read as a module");
    };
    assert_eq!(key, KEY);
    assert!(!message.is_empty());
}
