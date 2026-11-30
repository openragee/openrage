//! Any resource folder is read as a server would read it: a sound one reports nothing, each rule fires on a folder built to break it and on
//! no other, a manifest this cannot read costs notes, a file an asset escrow locks is counted and not opened, the text and the JSON state
//! the same findings, and a path that leaves the resource is not followed.
//!
//! Every folder is built by hand in a scratch directory: the map and the type file from a schema written here, the dictionaries from nothing.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use common::{legacy_ytd, write};
use or_io::decl::{File, Gen8};
use or_io::gta5::{GtaDrawable, PgDictionary};
use or_io::meta::instance::HashedString;
use or_io::meta::{build_library, canonical, write_meta_binary, BinaryFormat, MetaInstance, Value};
use or_project::content::rule::Severity;
use or_project::resource::{
    check, Install, Options, Report, ESCROW_MARKER, FILE_MEMORY_LIMIT, RULES,
};

const PSC: &str = r#"<?xml version="1.0"?>
<ParserSchema>
  <structdef type="CEntityDef">
    <string name="archetypeName" type="atHashString"/>
    <u32 name="flags"/>
    <u32 name="guid"/>
    <Vector3 name="position"/>
    <Vector4 name="rotation"/>
    <float name="scaleXY"/>
    <float name="scaleZ"/>
    <s32 name="parentIndex"/>
    <float name="lodDist"/>
    <float name="childLodDist"/>
    <u32 name="numChildren"/>
    <s32 name="ambientOcclusionMultiplier"/>
    <s32 name="artificialAmbientOcclusion"/>
    <u32 name="tintValue"/>
  </structdef>
  <structdef type="CMapData">
    <string name="name" type="atHashString"/>
    <string name="parent" type="atHashString"/>
    <u32 name="flags"/>
    <u32 name="contentFlags"/>
    <Vector3 name="streamingExtentsMin"/>
    <Vector3 name="streamingExtentsMax"/>
    <Vector3 name="entitiesExtentsMin"/>
    <Vector3 name="entitiesExtentsMax"/>
    <array name="entities" type="atArray"><pointer type="CEntityDef" policy="owner"/></array>
  </structdef>
  <structdef type="CBaseArchetypeDef">
    <float name="lodDist"/>
    <u32 name="flags"/>
    <u32 name="specialAttribute"/>
    <Vector3 name="bbMin"/>
    <Vector3 name="bbMax"/>
    <Vector3 name="bsCentre"/>
    <float name="bsRadius"/>
    <float name="hdTextureDist"/>
    <string name="name" type="atHashString"/>
    <string name="textureDictionary" type="atHashString"/>
    <string name="clipDictionary" type="atHashString"/>
    <string name="drawableDictionary" type="atHashString"/>
    <string name="physicsDictionary" type="atHashString"/>
    <string name="assetName" type="atHashString"/>
  </structdef>
  <structdef type="CMloArchetypeDef" base="CBaseArchetypeDef">
    <u32 name="mloFlags"/>
    <array name="entities" type="atArray"><pointer type="CEntityDef" policy="owner"/></array>
  </structdef>
  <structdef type="CMapTypes">
    <string name="name" type="atHashString"/>
    <array name="archetypes" type="atArray"><pointer type="CBaseArchetypeDef" policy="owner"/></array>
    <array name="dependencies" type="atArray"><string type="atHashString"/></array>
  </structdef>
</ParserSchema>"#;

fn encode(root: &MetaInstance) -> Vec<u8> {
    let library = build_library([("inline.psc", PSC.as_bytes())]).expect("the schema parses");
    let layout =
        canonical::layout_for(&library, root, BinaryFormat::Rbm, None).expect("the file lays out");
    write_meta_binary(BinaryFormat::Rbm, Some(&layout), root).expect("the file encodes")
}

fn hash(name: &str) -> Value {
    Value::Hash(match name {
        "" => HashedString::from_hash(0),
        name => HashedString::new(name),
    })
}

/// A `.ymap` that places one entity of each archetype named.
fn map_file(name: &str, places: &[&str]) -> Vec<u8> {
    encode(&map_root(name, places))
}

/// The root of a map that places one entity of each archetype named.
fn map_root(name: &str, places: &[&str]) -> MetaInstance {
    let entity = |archetype: &&str| {
        let mut inst = MetaInstance::new("CEntityDef");
        inst.set("archetypeName", hash(archetype));
        inst.set("flags", Value::UInt(32));
        inst.set("guid", Value::UInt(1));
        inst.set("position", Value::Vec3([1.0, 2.0, 3.0]));
        inst.set("rotation", Value::Vec4([0.0, 0.0, 0.0, 1.0]));
        inst.set("scaleXY", Value::Float(1.0));
        inst.set("scaleZ", Value::Float(1.0));
        inst.set("parentIndex", Value::Int(-1));
        inst.set("lodDist", Value::Float(100.0));
        inst.set("childLodDist", Value::Float(0.0));
        inst.set("numChildren", Value::UInt(0));
        inst.set("ambientOcclusionMultiplier", Value::Int(255));
        inst.set("artificialAmbientOcclusion", Value::Int(255));
        inst.set("tintValue", Value::UInt(0));
        Value::Pointer(Some(Box::new(inst)))
    };
    let mut root = MetaInstance::new("CMapData");
    root.set("name", hash(name));
    root.set("parent", hash(""));
    root.set("flags", Value::UInt(0));
    root.set("contentFlags", Value::UInt(65));
    for extent in ["streamingExtentsMin", "entitiesExtentsMin"] {
        root.set(extent, Value::Vec3([0.0; 3]));
    }
    for extent in ["streamingExtentsMax", "entitiesExtentsMax"] {
        root.set(extent, Value::Vec3([10.0; 3]));
    }
    root.set(
        "entities",
        Value::Array(places.iter().map(entity).collect()),
    );
    root
}

/// One archetype of a type file made here.
#[derive(Clone, Copy)]
struct Archetype {
    name: &'static str,
    /// The asset it names; empty for an archetype that names none, whose asset is its own name.
    asset: &'static str,
    drawable_dictionary: &'static str,
    texture_dictionary: &'static str,
    interior: bool,
}

/// A `.ytyp` that declares `archetypes`.
fn types_file(name: &str, archetypes: &[Archetype]) -> Vec<u8> {
    let archetype = |a: &Archetype| {
        let class = if a.interior {
            "CMloArchetypeDef"
        } else {
            "CBaseArchetypeDef"
        };
        let mut inst = MetaInstance::new(class);
        inst.set("lodDist", Value::Float(100.0));
        inst.set("flags", Value::UInt(0));
        inst.set("specialAttribute", Value::UInt(0));
        inst.set("bbMin", Value::Vec3([-1.0; 3]));
        inst.set("bbMax", Value::Vec3([1.0; 3]));
        inst.set("bsCentre", Value::Vec3([0.0; 3]));
        inst.set("bsRadius", Value::Float(2.0));
        inst.set("hdTextureDist", Value::Float(5.0));
        inst.set("name", hash(a.name));
        inst.set("textureDictionary", hash(a.texture_dictionary));
        inst.set("clipDictionary", hash(""));
        inst.set("drawableDictionary", hash(a.drawable_dictionary));
        inst.set("physicsDictionary", hash(""));
        inst.set("assetName", hash(a.asset));
        if a.interior {
            inst.set("mloFlags", Value::UInt(0));
            inst.set("entities", Value::Array(Vec::new()));
        }
        Value::Pointer(Some(Box::new(inst)))
    };
    let mut root = MetaInstance::new("CMapTypes");
    root.set("name", hash(name));
    root.set(
        "archetypes",
        Value::Array(archetypes.iter().map(archetype).collect()),
    );
    root.set("dependencies", Value::Array(Vec::new()));
    encode(&root)
}

/// A drawable dictionary that holds no drawable, which is a model file by its name.
fn empty_ydd() -> Vec<u8> {
    PgDictionary::<GtaDrawable<Gen8>>::default()
        .to_bytes()
        .expect("an empty dictionary saves")
}

const MANIFEST: &str = "-- the yard\n\
fx_version 'cerulean'\n\
game 'gta5'\n\
this_is_a_map 'yes'\n\
\n\
files {\n\
\x20 'data/props.meta',\n\
\x20 \"data/**/*.xml\",\n\
}\n\
\n\
data_file 'DLC_ITYP_REQUEST' 'stream/props.ytyp'\n\
data_file 'AUDIO_GAMEDATA' 'audio/yard_game.dat'\n\
data_file 'AUDIO_WAVEPACK' 'audio/sfx'\n";

/// The archetypes of the sound resource: a prop in a drawable dictionary, a prop that is its own model, and an interior.
const DECLARED: [Archetype; 3] = [
    Archetype {
        name: "yard_crate",
        asset: "yard_crate",
        drawable_dictionary: "yard_props",
        texture_dictionary: "yard_txd",
        interior: false,
    },
    Archetype {
        name: "yard_gate",
        asset: "",
        drawable_dictionary: "",
        texture_dictionary: "yard_txd",
        interior: false,
    },
    Archetype {
        name: "yard_office",
        asset: "yard_office",
        drawable_dictionary: "",
        texture_dictionary: "",
        interior: true,
    },
];

/// A resource nothing is wrong with: a manifest, the files it names, and a map, a type file, two models and a texture dictionary under `stream/`.
fn sound(folder: &Path) {
    write(&folder.join("fxmanifest.lua"), MANIFEST.as_bytes());
    write(&folder.join("data/props.meta"), b"<CExtraData/>\n");
    write(&folder.join("audio/yard_game.dat151.rel"), b"\0\0\0\0");
    write(&folder.join("audio/sfx/yard.awc"), b"\0\0\0\0");
    write(
        &folder.join("stream/props.ytyp"),
        &types_file("props", &DECLARED),
    );
    write(&folder.join("stream/models/yard_props.ydd"), &empty_ydd());
    write(&folder.join("stream/models/yard_gate.ydd"), &empty_ydd());
    write(
        &folder.join("stream/models/yard_txd.ytd"),
        &legacy_ytd("yard_wood"),
    );
    write(
        &folder.join("stream/maps/yard.ymap"),
        &map_file("yard", &["yard_crate", "yard_gate", "yard_office"]),
    );
}

/// An install that knows the names it is given, each as an archetype, a model and a texture dictionary.
#[derive(Default)]
struct Knows(Vec<&'static str>);

impl Knows {
    fn has(&self, name: u32) -> bool {
        (self.0.iter()).any(|known| or_io::string_hash(known.as_bytes()) == name)
    }
}

impl Install for Knows {
    fn declares_archetype(&self, name: u32) -> bool {
        self.has(name)
    }
    fn holds_model(&self, name: u32) -> bool {
        self.has(name)
    }
    fn holds_texture_dictionary(&self, name: u32) -> bool {
        self.has(name)
    }
}

fn read(folder: &Path) -> Report {
    check(folder, &Options::default())
}

fn codes(report: &Report) -> BTreeSet<&'static str> {
    report.findings.iter().map(|f| f.code).collect()
}

fn replace_in_manifest(folder: &Path, from: &str, to: &str) {
    let at = folder.join("fxmanifest.lua");
    let text = std::fs::read_to_string(&at).unwrap();
    assert!(text.contains(from), "the manifest has no {from:?}");
    std::fs::write(at, text.replace(from, to)).unwrap();
}

/// What is not a texture dictionary, a model or a map: the bytes a reader of any streamed type refuses.
const REFUSED: &[u8] = b"\0\0\0\0these bytes are no resource a reader opens";

/// A folder built to break one rule.
struct Case {
    code: &'static str,
    /// Whether an install is asked, one that knows nothing.
    asked: bool,
    /// The ceiling stated for the memory of one file.
    file_memory: Option<u64>,
    breaks: fn(&Path),
}

const fn case(code: &'static str, breaks: fn(&Path)) -> Case {
    Case {
        code,
        asked: false,
        file_memory: None,
        breaks,
    }
}

fn no_model(folder: &Path) {
    std::fs::remove_file(folder.join("stream/models/yard_props.ydd")).unwrap();
}

fn stray_entity(folder: &Path) {
    write(
        &folder.join("stream/maps/yard.ymap"),
        &map_file("yard", &["yard_crate", "nobody_declares_this"]),
    );
}

fn no_textures(folder: &Path) {
    std::fs::remove_file(folder.join("stream/models/yard_txd.ytd")).unwrap();
}

const CASES: &[Case] = &[
    case("manifest-missing", |folder| {
        std::fs::remove_file(folder.join("fxmanifest.lua")).unwrap();
    }),
    case("version-missing", |folder| {
        replace_in_manifest(folder, "fx_version 'cerulean'\n", "");
    }),
    case("manifest-line-unread", |folder| {
        replace_in_manifest(
            folder,
            "game 'gta5'\n",
            "game 'gta5'\nlocal built = os.time()\n",
        );
    }),
    case("path-escapes", |folder| {
        replace_in_manifest(folder, "'data/props.meta'", "'../elsewhere/props.meta'");
    }),
    case("file-missing", |folder| {
        std::fs::remove_file(folder.join("data/props.meta")).unwrap();
    }),
    case("file-twice", |folder| {
        std::fs::copy(
            folder.join("stream/models/yard_txd.ytd"),
            folder.join("stream/maps/YARD_TXD.ytd"),
        )
        .unwrap();
    }),
    case("file-not-streamed", |folder| {
        write(
            &folder.join("stream/models/readme.txt"),
            b"how to install\n",
        );
        // A type the tree has a reader for and a server does not stream is not opened either.
        write(&folder.join("stream/models/loose.dds"), REFUSED);
    }),
    case("file-locked", |folder| {
        let mut locked = ESCROW_MARKER.to_vec();
        locked.extend_from_slice(REFUSED);
        write(&folder.join("stream/models/yard_sealed.ytd"), &locked);
    }),
    case("file-unreadable", |folder| {
        write(&folder.join("stream/models/yard_broken.ytd"), REFUSED);
    }),
    Case {
        file_memory: Some(1),
        ..case("file-oversized", |_| {})
    },
    case("map-not-declared", |folder| {
        replace_in_manifest(folder, "this_is_a_map 'yes'\n", "");
    }),
    Case {
        asked: true,
        ..case("model-missing", no_model)
    },
    case("archetype-without-model", no_model),
    Case {
        asked: true,
        ..case("archetype-missing", stray_entity)
    },
    case("archetype-undeclared", stray_entity),
    Case {
        asked: true,
        ..case("texture-dictionary-missing", no_textures)
    },
    case("texture-dictionary-elsewhere", no_textures),
];

/// The rules that fail a check and the ones that are notes, said here and not read from the table: a row that changes its severity is seen.
const ERRORS: [&str; 4] = [
    "manifest-missing",
    "version-missing",
    "file-missing",
    "file-unreadable",
];
const NOTES: [&str; 6] = [
    "manifest-line-unread",
    "file-locked",
    "archetype-without-model",
    "archetype-undeclared",
    "texture-dictionary-missing",
    "texture-dictionary-elsewhere",
];

#[test]
fn each_rule_fires_on_the_folder_built_to_break_it_and_on_no_other() {
    for rule in RULES {
        let stated = match rule.code {
            code if ERRORS.contains(&code) => Severity::Error,
            code if NOTES.contains(&code) => Severity::Info,
            _ => Severity::Warning,
        };
        assert_eq!(rule.severity, stated, "`{}`", rule.code);
        let cases: Vec<&Case> = CASES.iter().filter(|c| c.code == rule.code).collect();
        let [case] = cases.as_slice() else {
            panic!(
                "the rule `{}` has {} folders built to break it, and needs one",
                rule.code,
                cases.len()
            );
        };
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("yard");
        sound(&folder);
        (case.breaks)(&folder);
        let nothing = Knows::default();
        let limits: BTreeMap<String, u64> = (case.file_memory.iter())
            .map(|max| (FILE_MEMORY_LIMIT.to_string(), *max))
            .collect();
        let report = check(
            &folder,
            &Options {
                limits,
                install: case.asked.then_some(&nothing as &dyn Install),
            },
        );

        assert_eq!(
            codes(&report),
            BTreeSet::from([rule.code]),
            "the folder built to break `{}`: {:#?}",
            rule.code,
            report.findings
        );
        for finding in &report.findings {
            assert_eq!(finding.severity, rule.severity, "{finding:?}");
            assert!(!finding.message.is_empty(), "{finding:?}");
        }
        assert_eq!(
            report.has_error(),
            rule.severity == Severity::Error,
            "`{}` fails a check exactly when it is an error",
            rule.code
        );
    }
    for case in CASES {
        assert!(
            RULES.iter().any(|r| r.code == case.code),
            "a folder is built to break `{}`, which is no rule",
            case.code
        );
    }
}

#[test]
fn a_locked_file_is_counted_named_and_not_opened() {
    let dir = tempfile::tempdir().unwrap();
    sound(dir.path());
    let mut locked = ESCROW_MARKER.to_vec();
    locked.extend_from_slice(REFUSED);
    write(&dir.path().join("stream/models/yard_sealed.ytd"), &locked);
    write(&dir.path().join("stream/models/yard_sealed.ydd"), &locked);
    let report = read(dir.path());

    assert_eq!(report.locked, 2);
    assert_eq!((report.streamed, report.opened), (7, 5));
    assert!(!report.has_error());
    let named: Vec<(&str, Option<&str>, Severity)> = (report.findings.iter())
        .map(|f| (f.code, f.file.as_deref(), f.severity))
        .collect();
    assert_eq!(
        named,
        [
            (
                "file-locked",
                Some("stream/models/yard_sealed.ydd"),
                Severity::Info
            ),
            (
                "file-locked",
                Some("stream/models/yard_sealed.ytd"),
                Severity::Info
            ),
        ]
    );

    // The bytes after the marker are ones the reader refuses: had the file been opened, this is what it would have said.
    write(&dir.path().join("stream/models/yard_sealed.ytd"), REFUSED);
    let report = read(dir.path());
    assert_eq!(report.locked, 1);
    assert!(report.has_error());
    assert!(
        (report.findings.iter()).any(|f| f.code == "file-unreadable"
            && f.file.as_deref() == Some("stream/models/yard_sealed.ytd")),
        "{:#?}",
        report.findings
    );
}
