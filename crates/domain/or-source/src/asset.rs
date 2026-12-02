//! `asset.json`: the file every source folder holds, and how a folder is recognised as a source.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use or_io::Generation;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::json::canonical;
use crate::Problem;

/// The `format` every `asset.json` states.
pub const FORMAT: &str = "openrage-source";
/// The layout of `asset.json` this build writes and the newest it reads.
pub const SCHEMA: u32 = 1;
/// The marker file inside every source folder.
pub const MANIFEST: &str = "asset.json";

/// The compiler kind of a source folder, stored in `asset.json`'s `kind` field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceKind {
    Textures,
    Drawable,
    Drawables,
    Fragment,
    Metadata,
    Particles,
    Bounds,
    Paths,
    /// A kind a newer build wrote: carried without loss, and refused by compilers.
    Unknown(String),
}

impl SourceKind {
    /// The lowercase word stored in `asset.json` and the `<name>.<kind>.src` folder name.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Textures => crate::textures::KIND,
            Self::Drawable => crate::models::DRAWABLE,
            Self::Drawables => crate::models::DRAWABLES,
            Self::Fragment => crate::fragment::KIND,
            Self::Metadata => crate::metadata::KIND,
            Self::Particles => crate::particles::KIND,
            Self::Bounds => crate::bounds::KIND,
            Self::Paths => crate::paths::KIND,
            Self::Unknown(other) => other.as_str(),
        }
    }

    /// Parse a kind word, keeping any unrecognised word in [`Self::Unknown`].
    pub fn from_word(word: &str) -> Self {
        match word {
            crate::textures::KIND => Self::Textures,
            crate::models::DRAWABLE => Self::Drawable,
            crate::models::DRAWABLES => Self::Drawables,
            crate::fragment::KIND => Self::Fragment,
            crate::metadata::KIND => Self::Metadata,
            crate::particles::KIND => Self::Particles,
            crate::bounds::KIND => Self::Bounds,
            crate::paths::KIND => Self::Paths,
            other => Self::Unknown(other.to_string()),
        }
    }

    /// Whether this kind cooks to a model (a drawable, drawable dictionary, or fragment).
    pub fn is_model(&self) -> bool {
        matches!(self, Self::Drawable | Self::Drawables | Self::Fragment)
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for SourceKind {
    fn from(word: &str) -> Self {
        Self::from_word(word)
    }
}

impl From<String> for SourceKind {
    fn from(word: String) -> Self {
        match word.as_str() {
            crate::textures::KIND => Self::Textures,
            crate::models::DRAWABLE => Self::Drawable,
            crate::models::DRAWABLES => Self::Drawables,
            crate::fragment::KIND => Self::Fragment,
            crate::metadata::KIND => Self::Metadata,
            crate::particles::KIND => Self::Particles,
            crate::bounds::KIND => Self::Bounds,
            crate::paths::KIND => Self::Paths,
            _ => Self::Unknown(word),
        }
    }
}

impl Serialize for SourceKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SourceKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = String::deserialize(deserializer)?;
        Ok(Self::from(word))
    }
}

/// The contents of `asset.json`; nothing in it changes when the payload does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(title = "asset.json")]
pub struct AssetManifest {
    #[schemars(extend("const" = "openrage-source"))]
    pub format: String,
    pub schema: u32,
    /// A word with no platform letter that chooses the compiler, such as `textures`.
    #[schemars(with = "String")]
    pub kind: SourceKind,
    /// Made once and never changed, so a rename or a move breaks no reference to the asset.
    pub id: String,
    /// One plain file name: the folder is `<name>.<kind>.src` and the cook writes `<name>.ytd`.
    pub name: String,
    /// The slug of the RSC7 layout the asset compiles to, such as `gen8`.
    #[serde(deserialize_with = "edition")]
    #[schemars(with = "String")]
    pub target: Generation,
    #[serde(default = "win64")]
    pub platform: String,
    pub origin: Origin,
    pub created_with: String,
    #[serde(default)]
    pub notes: String,
    /// Who made the asset and on what terms it may be used, which a build can list in a credits file; nothing compiles from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<Credit>,
    /// Keys a later build wrote, such as a model's `compile`: carried, never dropped.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Where an asset's content came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Origin {
    pub how: How,
    /// True when the content is the game's, which a build leaves out while it is still the game's file and a repository does not keep by default.
    pub from_game: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtual_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_build: Option<String>,
    /// The SHA-256 of the compiled original, to tell that the game's file changed after an update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The SHA-256 of what the cook of this source made when the game's file was imported, which a build takes for the game's file as `sha256` is, because a cook writes OpenRage's form of a file and not the game's bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooked_sha256: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Who made an asset, where it was found and on what terms it may be used: what a credits file says of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Credit {
    /// Who made it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Where it was found: a page, a shop, or the pack it was taken from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// The terms it may be used on: the name of a licence such as `CC-BY-4.0`, or a sentence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence: String,
}

impl Credit {
    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Extracted,
    Authored,
    Imported,
}

fn win64() -> String {
    "win64".to_string()
}

/// A `target` that names Legacy's or Enhanced's layout by its slug; any other is refused in the words of the editions.
fn edition<'de, D: Deserializer<'de>>(d: D) -> Result<Generation, D::Error> {
    let slug = String::deserialize(d)?;
    let refused = format!("target {slug:?} is neither Legacy nor Enhanced");
    [Generation::Gen8, Generation::Gen9]
        .into_iter()
        .find(|g| g.slug() == slug)
        .ok_or_else(|| serde::de::Error::custom(refused))
}

impl AssetManifest {
    /// A manifest for a new asset, with an id of its own.
    pub fn new(
        kind: impl Into<SourceKind>,
        name: &str,
        target: Generation,
        origin: Origin,
    ) -> Result<Self, Problem> {
        if let Some(bad) = unsafe_file_name(name) {
            return Err(Problem::new(format!("name: {bad}")).in_file(MANIFEST));
        }
        Ok(Self {
            format: FORMAT.to_string(),
            schema: SCHEMA,
            kind: kind.into(),
            id: new_id()?,
            name: name.to_string(),
            target,
            platform: win64(),
            origin,
            created_with: format!("openrage {}", env!("CARGO_PKG_VERSION")),
            notes: String::new(),
            credit: None,
            extra: BTreeMap::new(),
        })
    }

    /// The manifest `text` holds; refused when its header is not this format's or is newer than this build reads, or when it compiles for a platform or a target this build does not write.
    pub fn parse(text: &str) -> Result<Self, Problem> {
        Self::read(text).map_err(|why| Problem::new(why).in_file(MANIFEST))
    }

    fn read(text: &str) -> Result<Self, String> {
        // The header is judged before the shape: a newer schema may have reshaped every other field.
        #[derive(Deserialize)]
        struct Header {
            format: Option<String>,
            schema: Option<u64>,
        }
        let header: Header = serde_json::from_str(text).map_err(|e| e.to_string())?;
        match header.format.as_deref() {
            Some(FORMAT) => {}
            Some(other) => return Err(format!("format is {other:?}, not {FORMAT:?}")),
            None => return Err(format!("format is missing, and a source states {FORMAT:?}")),
        }
        match header.schema {
            Some(schema) if (1..=u64::from(SCHEMA)).contains(&schema) => {}
            Some(schema) => {
                return Err(format!(
                    "schema {schema} is not one this build reads (1 to {SCHEMA})"
                ))
            }
            None => return Err("schema is missing".to_string()),
        }
        let manifest: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        // All three become path components of what a build or an import writes, and a source is a file anyone can edit or clone.
        for (field, value) in [("id", &manifest.id), ("name", &manifest.name)] {
            if let Some(bad) = unsafe_file_name(value) {
                return Err(format!("{field}: {bad}"));
            }
        }
        if !is_kind_word(manifest.kind.as_str()) {
            return Err(format!(
                "kind: {:?} is not a lowercase word, which is what the folder `<name>.<kind>.src` spells",
                manifest.kind.as_str()
            ));
        }
        if manifest.platform != "win64" {
            return Err(format!(
                "platform {:?} is not one this build compiles for; only win64 is",
                manifest.platform
            ));
        }
        Ok(manifest)
    }

    /// The canonical text of the manifest.
    pub fn to_text(&self) -> String {
        // A struct of strings, numbers and JSON values always serialises.
        canonical(self).unwrap_or_default()
    }

    /// The text a recook digest hashes: the manifest as it is without its notes and its credit, which no compile reads.
    pub fn digest_text(&self) -> String {
        Self {
            notes: String::new(),
            credit: None,
            ..self.clone()
        }
        .to_text()
    }
}

/// A source folder: the directory and the manifest its header decided it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub dir: PathBuf,
    pub manifest: AssetManifest,
}

impl Source {
    /// The source in `dir`, recognised by its marker file and its header; the folder's own name does not decide.
    pub fn open(dir: &Path) -> Result<Self, Problem> {
        let marker = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&marker).map_err(|e| {
            Problem::new(format!("{} is not an OpenRage source: {e}", dir.display()))
                .in_file(MANIFEST)
        })?;
        let manifest = AssetManifest::parse(&text).map_err(|why| {
            Problem::new(format!(
                "{} is not an OpenRage source: {}",
                dir.display(),
                why.message
            ))
            .in_file(MANIFEST)
        })?;
        if let Some(fixed) = fixed_file(&manifest.kind) {
            if !dir.join(fixed).is_file() {
                return Err(Problem::new(format!(
                    "a {} source holds a {fixed}, and {} has none",
                    manifest.kind,
                    dir.display()
                ))
                .in_file(fixed));
            }
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            manifest,
        })
    }

    /// Writes `asset.json` into the folder.
    pub fn write_manifest(&self) -> Result<(), Problem> {
        std::fs::write(self.dir.join(MANIFEST), self.manifest.to_text())
            .map_err(|e| Problem::new(format!("cannot write: {e}")).in_file(MANIFEST))
    }

    /// Writes `asset.json` and rewrites every other JSON file of the folder canonically, touching only a file whose text changes.
    ///
    /// ⚠ Every file is read and parsed before any is written, so a file that is no JSON stops the
    /// save with nothing changed, and a source nobody edited is saved without changing a byte.
    pub fn save(&self) -> Result<(), Problem> {
        let mut texts = vec![(self.dir.join(MANIFEST), self.manifest.to_text())];
        let mut folders = vec![self.dir.clone()];
        while let Some(folder) = folders.pop() {
            let cannot =
                |e: std::io::Error| Problem::new(format!("cannot read {}: {e}", folder.display()));
            for entry in std::fs::read_dir(&folder).map_err(cannot)?.flatten() {
                let path = entry.path();
                let hidden = entry.file_name().to_string_lossy().starts_with('.');
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() && !hidden => folders.push(path),
                    Ok(kind) if kind.is_file() && is_json(&path) && path != texts[0].0 => {
                        let shown = path.strip_prefix(&self.dir).map_or_else(
                            |_| path.display().to_string(),
                            |p| p.to_string_lossy().replace('\\', "/"),
                        );
                        let read = std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|text| {
                                serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())
                            })
                            .and_then(|value| canonical(&value).map_err(|e| e.to_string()));
                        texts.push((path, read.map_err(|why| Problem::new(why).in_file(shown))?));
                    }
                    _ => {}
                }
            }
        }
        for (path, text) in texts {
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
                std::fs::write(&path, text).map_err(|e| {
                    Problem::new(format!("cannot write: {e}")).in_file(path.display().to_string())
                })?;
            }
        }
        Ok(())
    }
}

fn is_json(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
}

/// States who made the source in `dir` and on what terms it may be used; an empty credit takes the statement away.
///
/// Nothing else of the folder is touched, and nothing compiles from it, so a recook has nothing to do.
pub fn set_credit(dir: &Path, credit: Credit) -> Result<(), Problem> {
    let mut source = Source::open(dir)?;
    source.manifest.credit = (!credit.is_empty()).then_some(credit);
    source.write_manifest()
}

/// Gives the source in `dir`, which is a copy of another, an id of its own, and returns it.
pub fn reid(dir: &Path) -> Result<String, Problem> {
    let mut source = Source::open(dir)?;
    source.manifest.id = new_id()?;
    source.write_manifest()?;
    Ok(source.manifest.id)
}

/// The file besides `asset.json` that a source of `kind` always holds, for the kinds this build knows.
fn fixed_file(kind: &SourceKind) -> Option<&'static str> {
    match kind {
        SourceKind::Textures => Some(crate::textures::RULES),
        SourceKind::Metadata => Some(crate::metadata::XML),
        SourceKind::Particles => Some(crate::particles::RULES),
        SourceKind::Bounds => Some(crate::bounds::RULES),
        SourceKind::Paths => Some(crate::paths::RULES),
        SourceKind::Drawable | SourceKind::Drawables | SourceKind::Fragment => {
            crate::models::fixed_file(kind.as_str())
        }
        SourceKind::Unknown(_) => None,
    }
}

/// Why `name` cannot be one file's or folder's name: a separator, `.` or `..`, a control or reserved character, a trailing dot or space, or a Windows device name.
pub fn unsafe_file_name(name: &str) -> Option<String> {
    let bad = name.is_empty()
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c));
    if bad {
        return Some(format!(
            "{name:?} cannot be the name of a file in a source folder"
        ));
    }
    is_device_name(name).then(|| {
        format!("{name:?} is a device name on Windows, so it cannot be the name of a file in a source folder")
    })
}

/// Whether Windows takes `name` for a device and not a file: `CON`, `PRN`, `AUX`, `NUL`, `COM1` to `COM9` and `LPT1` to `LPT9`, whatever follows a dot.
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}

/// The folder a `kind` asset called `name` lives in.
pub fn folder_name(name: &str, kind: &str) -> String {
    format!("{name}.{kind}.src")
}

/// The name and the kind a folder called `folder` states, when it is spelled `<name>.<kind>.src`.
pub fn parse_folder_name(folder: &str) -> Option<(&str, &str)> {
    let (name, kind) = folder.strip_suffix(".src")?.rsplit_once('.')?;
    (is_kind_word(kind) && !name.is_empty()).then_some((name, kind))
}

/// Whether `kind` is a word of lowercase letters, which is the only thing a folder name can spell as a kind.
fn is_kind_word(kind: &str) -> bool {
    !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase())
}

/// A random version 4 UUID in its 36-character lowercase spelling.
pub fn new_id() -> Result<String, Problem> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|e| Problem::new(format!("no randomness for a new id: {e}")))?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex = hex(&bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

/// The SHA-256 of `bytes` as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why `text` is refused.
    fn refused(text: &str) -> String {
        AssetManifest::parse(text).unwrap_err().message
    }
    /// The same file as the writer must spell it: keys sorted at every level, two-space indent, LF, one final newline.
    const CANONICAL: &str = "{
  \"compile\": {
    \"base\": \"9f2c…\",
    \"mode\": \"edit\"
  },
  \"created_with\": \"openrage 0.1.0\",
  \"format\": \"openrage-source\",
  \"id\": \"7c1e2b0a-5d1f-4e7a-9b3c-2a6f0d8e4c11\",
  \"kind\": \"drawables\",
  \"name\": \"jbib_012_u\",
  \"notes\": \"\",
  \"origin\": {
    \"from_game\": true,
    \"game_build\": \"…\",
    \"how\": \"extracted\",
    \"sha256\": \"9f2c…\",
    \"virtual_path\": \"x64v.rpf/…/jbib_012_u.ydd\"
  },
  \"platform\": \"win64\",
  \"schema\": 1,
  \"target\": \"gen8\"
}
";

    #[test]
    fn a_header_this_build_does_not_read_is_refused_and_says_why() {
        let with = |edit: &dyn Fn(&str) -> String| edit(CANONICAL);
        let wrong_format = with(&|t| t.replace("openrage-source", "something-else"));
        let newer = with(&|t| t.replace("\"schema\": 1", "\"schema\": 2"));
        let no_id = with(&|t| t.replace("7c1e2b0a-5d1f-4e7a-9b3c-2a6f0d8e4c11", ""));
        assert!(refused(&wrong_format).contains("something-else"));
        assert!(refused(&newer).contains("schema 2"));
        assert!(refused(&no_id).contains("id"));
        assert!(AssetManifest::parse("{}").is_err());
    }

    #[test]
    fn a_platform_or_a_target_this_build_does_not_compile_for_is_refused_by_the_parser() {
        let with = |key: &str, value: &str| {
            let mut manifest: Value = serde_json::from_str(CANONICAL).unwrap();
            manifest[key] = value.into();
            manifest.to_string()
        };
        let why = refused(&with("platform", "xbox360"));
        assert!(why.contains("xbox360") && why.contains("win64"), "{why}");
        let why = refused(&with("target", "gen7"));
        assert!(why.contains("Legacy") && why.contains("Enhanced"), "{why}");
        let enhanced = AssetManifest::parse(&with("target", "gen9")).unwrap();
        assert_eq!(enhanced.target, Generation::Gen9);
        assert!(enhanced.to_text().contains("\"target\": \"gen9\""));
    }

    #[test]
    fn an_id_or_a_name_that_is_a_path_is_refused_by_the_parser_and_by_new() {
        let hostile = [
            r"..\..\x", "../x", "a/b", r"C:\x", "/etc", "..", ".", "", "x ",
        ];
        for key in ["id", "name"] {
            for value in hostile {
                let mut manifest: Value = serde_json::from_str(CANONICAL).unwrap();
                manifest[key] = value.into();
                let why = refused(&manifest.to_string());
                assert!(why.contains(&format!("{key}: ")), "{key} {value:?}: {why}");
            }
        }
        let origin = Origin {
            how: How::Authored,
            from_game: false,
            virtual_path: None,
            game_build: None,
            sha256: None,
            cooked_sha256: None,
            extra: BTreeMap::new(),
        };
        for name in hostile {
            let problem =
                AssetManifest::new("textures", name, Generation::Gen8, origin.clone()).unwrap_err();
            assert!(problem.message.contains("name: "), "{name:?}: {problem}");
        }
        assert!(AssetManifest::new("textures", "jbib_012_u.v2", Generation::Gen8, origin).is_ok());
    }
}
