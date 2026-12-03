//! OpenRage Mod Standard (`openrage-mod/1`) manifest parsing with `openrage-gta6-mod` and LML
//! `install.xml` interoperability, plus implicit zero-config mod folders.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Canonical schema tag for an OpenRage Mod Standard v1 manifest.
pub const MOD_SCHEMA_V1: &str = "openrage-mod/1";
/// Legacy schema tag written by `openrage-cli gta6 mod pack`.
pub const LEGACY_GTA6_FORMAT: &str = "openrage-gta6-mod";
/// Primary manifest file name inside a mod folder.
pub const MANIFEST_JSON: &str = "mod.json";
/// Legacy Lenny's Mod Loader manifest file name recognized for interoperability.
pub const LEGACY_LML_XML: &str = "install.xml";
/// Folder suffix that parks a mod out of the active load order.
pub const DISABLED_SUFFIX: &str = ".disabled";

/// The target game, host/console platform, and optional build string being loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetContext {
    pub title: String,
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
}

impl TargetContext {
    /// Target context for the GTA VI Xbox Series 1.0.2.1 runtime loader.
    pub fn gta6_xbox() -> Self {
        Self {
            title: "gta6".to_owned(),
            platform: "xbox-series".to_owned(),
            build: Some("1.0.2.1".to_owned()),
        }
    }

    /// Wildcard target context matching every mod regardless of declared targets.
    pub fn any() -> Self {
        Self {
            title: "*".to_owned(),
            platform: "*".to_owned(),
            build: None,
        }
    }
}

/// One title/platform/build target rule declared in `mod.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetSpec {
    #[serde(default = "wildcard")]
    pub title: String,
    #[serde(default = "wildcard")]
    pub platform: String,
    #[serde(default)]
    pub builds: Vec<String>,
}

impl TargetSpec {
    /// Whether this target rule admits `ctx`.
    pub fn matches(&self, ctx: &TargetContext) -> bool {
        let title_ok =
            self.title == "*" || ctx.title == "*" || self.title.eq_ignore_ascii_case(&ctx.title);
        let platform_ok = self.platform == "*"
            || ctx.platform == "*"
            || self.platform.eq_ignore_ascii_case(&ctx.platform);
        let build_ok = self.builds.is_empty()
            || ctx.build.as_deref().is_none_or(|b| {
                self.builds
                    .iter()
                    .any(|want| want == "*" || want.eq_ignore_ascii_case(b))
            });
        title_ok && platform_ok && build_ok
    }
}

fn wildcard() -> String {
    "*".to_owned()
}

/// Relative folder names inside a mod directory for each virtual file layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountConfig {
    #[serde(default = "default_data_mount")]
    pub data: String,
    #[serde(default = "default_stream_mount")]
    pub stream: String,
    #[serde(default = "default_files_mount")]
    pub files: String,
}

impl Default for MountConfig {
    fn default() -> Self {
        Self {
            data: default_data_mount(),
            stream: default_stream_mount(),
            files: default_files_mount(),
        }
    }
}

fn default_data_mount() -> String {
    "data".to_owned()
}
fn default_stream_mount() -> String {
    "stream".to_owned()
}
fn default_files_mount() -> String {
    "files".to_owned()
}
fn default_true() -> bool {
    true
}

/// An explicit virtual-path replacement declared in `mod.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplicitReplacement {
    /// Virtual path prefixed by `data/`, `stream/`, or `files/`.
    #[serde(rename = "virtual")]
    pub virtual_path: String,
    /// File path relative to the mod root folder.
    pub source: String,
}

/// A static archive-row patch entry for offline patched-copy application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivePatch {
    pub archive: String,
    pub row: Vec<String>,
    pub body: String,
}

/// Where a mod's metadata originated on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestOrigin {
    ModJsonV1,
    LegacyGta6ModJson,
    LegacyLmlXml,
    ImplicitFolder,
}

/// Normalized manifest for one mod folder under `<game-root>/mods/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub authors: Vec<String>,
    pub description: String,
    pub license: String,
    pub enabled: bool,
    pub targets: Vec<TargetSpec>,
    pub requires: Vec<String>,
    pub conflicts: Vec<String>,
    pub load_after: Vec<String>,
    pub load_before: Vec<String>,
    pub mounts: MountConfig,
    pub replacements: Vec<ExplicitReplacement>,
    pub archive_patches: Vec<ArchivePatch>,
    pub origin: ManifestOrigin,
}

impl ModManifest {
    /// Whether `ctx` satisfies this mod's declared `targets` (empty targets match everything).
    pub fn matches_target(&self, ctx: &TargetContext) -> bool {
        self.targets.is_empty() || self.targets.iter().any(|t| t.matches(ctx))
    }

    /// Whether this mod carries static archive patches only (no runtime loose layers).
    pub fn has_archive_patches(&self) -> bool {
        !self.archive_patches.is_empty()
    }
}

/// Raw JSON schema accepted for `mod.json` (both `openrage-mod/1` and `openrage-gta6-mod`).
#[derive(Debug, Deserialize)]
struct RawModJson {
    #[serde(default)]
    schema: Option<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    authors: Vec<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    license: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    targets: Vec<TargetSpec>,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    conflicts: Vec<String>,
    #[serde(default)]
    load_after: Vec<String>,
    #[serde(default)]
    load_before: Vec<String>,
    #[serde(default)]
    mounts: MountConfig,
    #[serde(default)]
    replacements: Vec<ExplicitReplacement>,
    #[serde(default)]
    archive_patches: Vec<ArchivePatch>,
    /// Legacy `openrage-gta6-mod` row-patch array (`files`).
    #[serde(default)]
    files: Vec<ArchivePatch>,
}

/// Canonical mod identifier derived from a folder name (stripping `.disabled`, lowercased).
pub fn folder_mod_id(folder_name: &str) -> String {
    let base = folder_name
        .strip_suffix(DISABLED_SUFFIX)
        .unwrap_or(folder_name);
    normalize_id(base)
}

/// Normalize a mod identifier to trimmed ASCII lowercase.
pub fn normalize_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// Validate a safe relative path inside a mod folder (no `..`, no leading slash, no drive prefix).
pub fn sanitize_mod_relative_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.contains('\0') {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return None;
    }
    let mut parts = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        parts.push(seg);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Load a mod's manifest from `mod_dir` (`mod.json`, else `install.xml`, else implicit folder).
///
/// # Errors
///
/// Refused when a present `mod.json` is unreadable, malformed JSON, declares an unsupported
/// schema version, or contains unsafe mount/replacement paths.
pub fn load_mod_manifest(mod_dir: &Path, folder_name: &str) -> Result<ModManifest, String> {
    let fallback_id = folder_mod_id(folder_name);
    let fallback_name = folder_name
        .strip_suffix(DISABLED_SUFFIX)
        .unwrap_or(folder_name)
        .to_owned();

    let json_path = mod_dir.join(MANIFEST_JSON);
    if json_path.is_file() {
        let bytes = std::fs::read(&json_path)
            .map_err(|e| format!("could not read {MANIFEST_JSON}: {e}"))?;
        let text = std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes))
            .map_err(|e| format!("{MANIFEST_JSON} is not valid UTF-8: {e}"))?;
        return parse_mod_json(text, &fallback_id, &fallback_name);
    }

    let xml_path = mod_dir.join(LEGACY_LML_XML);
    if xml_path.is_file() {
        let bytes = std::fs::read(&xml_path)
            .map_err(|e| format!("could not read {LEGACY_LML_XML}: {e}"))?;
        let text =
            String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes));
        return Ok(parse_lml_xml_metadata(&text, &fallback_id, &fallback_name));
    }

    Ok(ModManifest {
        id: fallback_id,
        name: fallback_name,
        version: String::new(),
        authors: Vec::new(),
        description: String::new(),
        license: String::new(),
        enabled: true,
        targets: Vec::new(),
        requires: Vec::new(),
        conflicts: Vec::new(),
        load_after: Vec::new(),
        load_before: Vec::new(),
        mounts: MountConfig::default(),
        replacements: Vec::new(),
        archive_patches: Vec::new(),
        origin: ManifestOrigin::ImplicitFolder,
    })
}

/// Parse a `mod.json` document supporting both `openrage-mod/1` and legacy `openrage-gta6-mod`.
///
/// # Errors
///
/// Refused when JSON is invalid, `schema`/`format` names an unknown version, or paths escape
/// the mod directory.
pub fn parse_mod_json(
    text: &str,
    fallback_id: &str,
    fallback_name: &str,
) -> Result<ModManifest, String> {
    let raw: RawModJson =
        serde_json::from_str(text).map_err(|e| format!("invalid {MANIFEST_JSON}: {e}"))?;

    let origin = match (raw.schema.as_deref(), raw.format.as_deref()) {
        (Some(MOD_SCHEMA_V1), _) => ManifestOrigin::ModJsonV1,
        (Some(other), _) => {
            return Err(format!(
                "unsupported mod.json schema {other:?}; expected {MOD_SCHEMA_V1:?}"
            ));
        }
        (None, Some(LEGACY_GTA6_FORMAT)) => ManifestOrigin::LegacyGta6ModJson,
        (None, Some(other)) => {
            return Err(format!(
                "unsupported mod.json format {other:?}; expected {MOD_SCHEMA_V1:?} or {LEGACY_GTA6_FORMAT:?}"
            ));
        }
        (None, None) => ManifestOrigin::ModJsonV1,
    };

    let id = raw
        .id
        .as_deref()
        .map(normalize_id)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| normalize_id(fallback_id));
    if !is_valid_mod_id(&id) {
        return Err(format!(
            "invalid mod id {id:?}: use ASCII letters, digits, '-', '_' or '.'"
        ));
    }

    let name = raw
        .name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());

    let mut authors = raw.authors;
    if let Some(single) = raw
        .author
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        if !authors.iter().any(|a| a.eq_ignore_ascii_case(&single)) {
            authors.push(single);
        }
    }

    let description = raw
        .description
        .or(raw.about)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();

    let mounts = validate_mounts(raw.mounts)?;
    for rep in &raw.replacements {
        if sanitize_mod_relative_path(&rep.source).is_none() {
            return Err(format!(
                "replacement source {:?} leaves the mod folder or is invalid",
                rep.source
            ));
        }
        if sanitize_mod_relative_path(&rep.virtual_path).is_none() {
            return Err(format!(
                "replacement virtual path {:?} is invalid",
                rep.virtual_path
            ));
        }
    }

    let mut archive_patches = raw.archive_patches;
    archive_patches.extend(raw.files);
    for patch in &archive_patches {
        if sanitize_mod_relative_path(&patch.body).is_none() {
            return Err(format!(
                "archive_patches body {:?} leaves the mod folder or is invalid",
                patch.body
            ));
        }
    }

    Ok(ModManifest {
        id,
        name,
        version: raw.version.unwrap_or_default().trim().to_owned(),
        authors,
        description,
        license: raw.license.unwrap_or_default().trim().to_owned(),
        enabled: raw.enabled,
        targets: raw.targets,
        requires: normalize_id_list(raw.requires),
        conflicts: normalize_id_list(raw.conflicts),
        load_after: normalize_id_list(raw.load_after),
        load_before: normalize_id_list(raw.load_before),
        mounts,
        replacements: raw.replacements,
        archive_patches,
        origin,
    })
}

fn validate_mounts(mounts: MountConfig) -> Result<MountConfig, String> {
    let data = sanitize_mod_relative_path(&mounts.data)
        .ok_or_else(|| format!("invalid mounts.data path {:?}", mounts.data))?;
    let stream = sanitize_mod_relative_path(&mounts.stream)
        .ok_or_else(|| format!("invalid mounts.stream path {:?}", mounts.stream))?;
    let files = sanitize_mod_relative_path(&mounts.files)
        .ok_or_else(|| format!("invalid mounts.files path {:?}", mounts.files))?;
    Ok(MountConfig {
        data,
        stream,
        files,
    })
}

fn normalize_id_list(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let id = normalize_id(&item);
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn is_valid_mod_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && !matches!(id, "." | "..")
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b' '))
}

/// Extract basic metadata and static `FileReplacement` entries from a legacy LML `install.xml`.
fn parse_lml_xml_metadata(xml: &str, fallback_id: &str, fallback_name: &str) -> ModManifest {
    let name = extract_xml_tag(xml, "Name")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_name.to_owned());
    let author = extract_xml_tag(xml, "Author").unwrap_or_default();
    let version = extract_xml_tag(xml, "Version").unwrap_or_default();
    let authors = if author.is_empty() {
        Vec::new()
    } else {
        vec![author]
    };

    let mut archive_patches = Vec::new();
    let mut cursor = xml;
    while let Some(start) = cursor.find("<FileReplacement>") {
        let rest = &cursor[start + "<FileReplacement>".len()..];
        let Some(end) = rest.find("</FileReplacement>") else {
            break;
        };
        let block = &rest[..end];
        if let (Some(game_path), Some(file_path)) = (
            extract_xml_tag(block, "GamePath"),
            extract_xml_tag(block, "FilePath"),
        ) {
            let norm_game = game_path.replace('\\', "/");
            if let Some(pos) = norm_game.to_ascii_lowercase().find(".rpf/") {
                let archive = norm_game[..pos + 4].to_owned();
                let row: Vec<String> = norm_game[pos + 5..]
                    .split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                if let Some(body) = sanitize_mod_relative_path(&file_path) {
                    if !row.is_empty() {
                        archive_patches.push(ArchivePatch { archive, row, body });
                    }
                }
            }
        }
        cursor = &rest[end + "</FileReplacement>".len()..];
    }

    ModManifest {
        id: normalize_id(fallback_id),
        name,
        version,
        authors,
        description: String::new(),
        license: String::new(),
        enabled: true,
        targets: Vec::new(),
        requires: Vec::new(),
        conflicts: Vec::new(),
        load_after: Vec::new(),
        load_before: Vec::new(),
        mounts: MountConfig::default(),
        replacements: Vec::new(),
        archive_patches,
        origin: ManifestOrigin::LegacyLmlXml,
    }
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openrage_mod_v1_manifest() {
        let json = r#"{
            "schema": "openrage-mod/1",
            "id": "DualSense-Prompts",
            "name": "DualSense Prompts",
            "version": "1.2.0",
            "authors": ["Alice"],
            "description": "CC0 PlayStation button glyphs",
            "license": "CC0-1.0",
            "targets": [{ "title": "gta6", "platform": "xbox-series", "builds": ["1.0.2.1"] }],
            "requires": ["Core-UI"],
            "load_after": ["Base-HUD"],
            "replacements": [
                { "virtual": "stream/input_icons.gfx", "source": "custom/icons.gfx" }
            ]
        }"#;
        let m = parse_mod_json(json, "fallback", "Fallback").expect("valid v1 manifest");
        assert_eq!(m.origin, ManifestOrigin::ModJsonV1);
        assert_eq!(m.id, "dualsense-prompts");
        assert_eq!(m.name, "DualSense Prompts");
        assert_eq!(m.version, "1.2.0");
        assert_eq!(m.requires, vec!["core-ui"]);
        assert_eq!(m.load_after, vec!["base-hud"]);
        assert!(m.matches_target(&TargetContext::gta6_xbox()));
        assert!(!m.matches_target(&TargetContext {
            title: "gta5-legacy".to_owned(),
            platform: "windows".to_owned(),
            build: None,
        }));
    }

    #[test]
    fn parses_legacy_openrage_gta6_mod_manifest() {
        let json = r#"{
            "format": "openrage-gta6-mod",
            "name": "my-mod",
            "version": "1.0",
            "author": "someone",
            "about": "patched row",
            "files": [
                { "archive": "data.rpf", "row": ["hash_0123456789abcdef"], "body": "bodies/a.bin" }
            ]
        }"#;
        let m = parse_mod_json(json, "my-mod", "my-mod").expect("valid legacy manifest");
        assert_eq!(m.origin, ManifestOrigin::LegacyGta6ModJson);
        assert_eq!(m.authors, vec!["someone"]);
        assert_eq!(m.description, "patched row");
        assert_eq!(m.archive_patches.len(), 1);
    }

    #[test]
    fn refuses_unknown_schema_and_traversal_paths() {
        let bad_schema = r#"{ "schema": "openrage-mod/99" }"#;
        assert!(parse_mod_json(bad_schema, "a", "A").is_err());

        let bad_mount = r#"{ "schema": "openrage-mod/1", "mounts": { "data": "../escape" } }"#;
        assert!(parse_mod_json(bad_mount, "a", "A").is_err());

        let bad_rep = r#"{
            "schema": "openrage-mod/1",
            "replacements": [{ "virtual": "stream/a.gfx", "source": "../../secret.gfx" }]
        }"#;
        assert!(parse_mod_json(bad_rep, "a", "A").is_err());
    }

    #[test]
    fn parses_legacy_lml_xml_and_implicit_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let lml = dir.path().join("legacy-lml");
        std::fs::create_dir_all(&lml).expect("dir");
        std::fs::write(
            lml.join("install.xml"),
            "<EasyInstall><Name>Mandy</Name><Author>Owner</Author><Version>0.1</Version>\
             <Resources><Resource><FileReplacement>\
             <GamePath>data.rpf/data/x.meta</GamePath><FilePath>bodies/x.meta</FilePath>\
             </FileReplacement></Resource></Resources></EasyInstall>",
        )
        .expect("write");
        let parsed = load_mod_manifest(&lml, "legacy-lml").expect("lml loads");
        assert_eq!(parsed.origin, ManifestOrigin::LegacyLmlXml);
        assert_eq!(parsed.name, "Mandy");
        assert_eq!(parsed.authors, vec!["Owner"]);
        assert_eq!(parsed.archive_patches.len(), 1);

        let implicit = dir.path().join("dropin");
        std::fs::create_dir_all(&implicit).expect("dir");
        let parsed = load_mod_manifest(&implicit, "dropin").expect("implicit loads");
        assert_eq!(parsed.origin, ManifestOrigin::ImplicitFolder);
        assert_eq!(parsed.id, "dropin");
    }
}
