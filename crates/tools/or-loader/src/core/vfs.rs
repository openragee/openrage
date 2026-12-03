//! Indexed virtual file system (VFS) overlay for OpenRage Mod Standard (`openrage-mod/1`)
//! layers: `data/` (archive path), `stream/` (named streamed asset), and `files/` (disk/DirectStorage).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::manifest::{sanitize_mod_relative_path, ManifestOrigin, ModManifest, TargetContext};
use super::order::{resolve_mods, DiscoveredMod, ModStatus, ResolvedOrder};

/// Maximum directory nesting depth walked when indexing a mod layer (prevents symlink loops).
const MAX_WALK_DEPTH: usize = 32;

/// One of the three runtime overlay layers defined by the OpenRage Mod Standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VfsLayer {
    /// Path-addressed archive files (`<device>/<path>`), e.g. `.meta`, `.xml`, `.zmt`, `.gxt2`.
    Data,
    /// Named streamed binary assets (`<name>.<ext>`), e.g. `.gfx`, `.ydr`, `.ytd`, `.ycd`, `.awc`.
    Stream,
    /// On-disk / DirectStorage loose files (`<relpath>`), e.g. `.ttpf`, `.bk2`, patched `.rpf`.
    Files,
}

/// Winning file target for one virtual path in the overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsTarget {
    pub mod_id: String,
    pub order_rank: usize,
    pub host_path: PathBuf,
    /// Forward-slash path relative to `<game-root>`, e.g. `mods/dualsense/files/data/ttdb/ui/platform.ttpf`.
    pub game_rel_path: String,
}

/// A file-level conflict where two or more active mods provide the same virtual path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileConflict {
    pub layer: VfsLayer,
    pub virtual_path: String,
    pub winner: String,
    pub overridden: Vec<String>,
}

/// Per-mod indexed file counts across runtime layers and static archive patches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerCounts {
    pub data: usize,
    pub stream: usize,
    pub files: usize,
    pub archive_patches: usize,
}

/// Immutable O(1)-lookup overlay built from `<game-root>/mods/`.
#[derive(Debug, Clone)]
pub struct VfsIndex {
    pub game_dir: PathBuf,
    pub mods_dir: PathBuf,
    pub mods: Vec<DiscoveredMod>,
    pub counts_by_mod: HashMap<String, LayerCounts>,
    pub conflicts: Vec<FileConflict>,
    pub diagnostics: Vec<String>,
    pub used_load_order_file: bool,
    data: HashMap<String, VfsTarget>,
    stream_exact: HashMap<String, VfsTarget>,
    stream_by_stem: HashMap<(String, String), VfsTarget>,
    files: HashMap<String, VfsTarget>,
}

impl VfsIndex {
    /// Build a complete VFS index from `<game_dir>/mods/` for `target`.
    pub fn build(game_dir: &Path, target: &TargetContext) -> Self {
        let mods_dir = game_dir.join("mods");
        Self::build_from_mods_dir(game_dir, &mods_dir, target)
    }

    /// Build a VFS index from an explicit `mods_dir` under `game_dir` for `target`.
    pub fn build_from_mods_dir(game_dir: &Path, mods_dir: &Path, target: &TargetContext) -> Self {
        let ResolvedOrder {
            active,
            mut all,
            mut diagnostics,
            used_load_order_file,
        } = resolve_mods(mods_dir, target);

        let mut data = HashMap::new();
        let mut stream_exact = HashMap::new();
        let mut stream_by_stem = HashMap::new();
        let mut files = HashMap::new();
        let mut counts_by_mod: HashMap<String, LayerCounts> = HashMap::new();
        let mut history: HashMap<(VfsLayer, String), Vec<String>> = HashMap::new();

        for (rank, m) in active.iter().enumerate() {
            let Some(ref manifest) = m.manifest else {
                continue;
            };
            let mut counts = LayerCounts {
                archive_patches: manifest.archive_patches.len(),
                ..LayerCounts::default()
            };

            let folder_prefix = format!("mods/{}", m.folder_name);

            // 1. Walk mounted layer directories (`data/`, `stream/`, `files/`).
            let data_root = m.dir.join(&manifest.mounts.data);
            if data_root.is_dir() {
                for rel in walk_files(&data_root) {
                    let key = rel.to_ascii_lowercase();
                    let target = VfsTarget {
                        mod_id: m.id.clone(),
                        order_rank: rank,
                        host_path: data_root.join(&rel),
                        game_rel_path: format!("{folder_prefix}/{}/{rel}", manifest.mounts.data),
                    };
                    insert_entry(VfsLayer::Data, &key, target, &mut data, &mut history);
                    counts.data += 1;
                }
            }

            let stream_root = m.dir.join(&manifest.mounts.stream);
            if stream_root.is_dir() {
                for rel in walk_files(&stream_root) {
                    let key = rel.to_ascii_lowercase();
                    let target = VfsTarget {
                        mod_id: m.id.clone(),
                        order_rank: rank,
                        host_path: stream_root.join(&rel),
                        game_rel_path: format!("{folder_prefix}/{}/{rel}", manifest.mounts.stream),
                    };
                    insert_stream_entry(
                        &key,
                        target,
                        &mut stream_exact,
                        &mut stream_by_stem,
                        &mut history,
                    );
                    counts.stream += 1;
                }
            }

            let files_root = m.dir.join(&manifest.mounts.files);
            if files_root.is_dir() {
                for rel in walk_files(&files_root) {
                    let key = rel.to_ascii_lowercase();
                    let target = VfsTarget {
                        mod_id: m.id.clone(),
                        order_rank: rank,
                        host_path: files_root.join(&rel),
                        game_rel_path: format!("{folder_prefix}/{}/{rel}", manifest.mounts.files),
                    };
                    insert_entry(VfsLayer::Files, &key, target, &mut files, &mut history);
                    counts.files += 1;
                }
            }

            // 2. Apply explicit `replacements` from `mod.json`.
            for rep in &manifest.replacements {
                let Some(src_rel) = sanitize_mod_relative_path(&rep.source) else {
                    continue;
                };
                let host_path = m.dir.join(&src_rel);
                if !host_path.is_file() {
                    diagnostics.push(format!(
                        "{}: replacement source {:?} does not exist",
                        m.id, rep.source
                    ));
                    continue;
                }
                let Some(virt) = sanitize_mod_relative_path(&rep.virtual_path) else {
                    continue;
                };
                let virt_lower = virt.to_ascii_lowercase();
                let target = VfsTarget {
                    mod_id: m.id.clone(),
                    order_rank: rank,
                    host_path,
                    game_rel_path: format!("{folder_prefix}/{src_rel}"),
                };
                if let Some(rest) = virt_lower.strip_prefix("data/") {
                    insert_entry(VfsLayer::Data, rest, target, &mut data, &mut history);
                    counts.data += 1;
                } else if let Some(rest) = virt_lower.strip_prefix("stream/") {
                    insert_stream_entry(
                        rest,
                        target,
                        &mut stream_exact,
                        &mut stream_by_stem,
                        &mut history,
                    );
                    counts.stream += 1;
                } else if let Some(rest) = virt_lower.strip_prefix("files/") {
                    insert_entry(VfsLayer::Files, rest, target, &mut files, &mut history);
                    counts.files += 1;
                } else {
                    diagnostics.push(format!(
                        "{}: replacement virtual path {:?} must begin with data/, stream/, or files/",
                        m.id, rep.virtual_path
                    ));
                }
            }

            counts_by_mod.insert(m.id.clone(), counts);
        }

        // Annotate mods that have static archive patches only (no runtime loose files).
        for m in &mut all {
            if m.status == ModStatus::Active {
                let counts = counts_by_mod.get(&m.id).copied().unwrap_or_default();
                if counts.data == 0
                    && counts.stream == 0
                    && counts.files == 0
                    && counts.archive_patches > 0
                {
                    m.status = ModStatus::StaticOnly;
                    m.notes.push(
                        "contains static archive patches only; apply with openrage-cli".to_owned(),
                    );
                }
            } else if let Some(ref manifest) = m.manifest {
                counts_by_mod.entry(m.id.clone()).or_insert(LayerCounts {
                    archive_patches: manifest.archive_patches.len(),
                    ..LayerCounts::default()
                });
            }
        }

        // Collect all multi-mod conflicts in deterministic order.
        let mut conflicts: Vec<FileConflict> = history
            .into_iter()
            .filter_map(|((layer, virtual_path), mut writers)| {
                writers.dedup();
                if writers.len() < 2 {
                    return None;
                }
                let winner = writers.pop()?;
                Some(FileConflict {
                    layer,
                    virtual_path,
                    winner,
                    overridden: writers,
                })
            })
            .collect();
        conflicts.sort_by(|a, b| a.virtual_path.cmp(&b.virtual_path));

        Self {
            game_dir: game_dir.to_path_buf(),
            mods_dir: mods_dir.to_path_buf(),
            mods: all,
            counts_by_mod,
            conflicts,
            diagnostics,
            used_load_order_file,
            data,
            stream_exact,
            stream_by_stem,
            files,
        }
    }

    /// Resolve a packfile path such as `common:/data/x.meta` against the `data/` layer.
    pub fn resolve_data(&self, engine_path: &str) -> Option<&VfsTarget> {
        let key = normalize_data_key(engine_path)?;
        self.data.get(&key)
    }

    /// Resolve a streamed asset by optional subpath, lowercase stem, and lowercase extension.
    ///
    /// When both an exact subpath match and a flat stem match exist, the mod later in load order
    /// wins; within the same mod, the exact subpath match wins.
    pub fn resolve_stream(
        &self,
        subpath_without_ext: Option<&str>,
        stem: &str,
        ext: &str,
    ) -> Option<&VfsTarget> {
        let exact = subpath_without_ext
            .map(|sub| format!("{sub}.{ext}"))
            .and_then(|k| self.stream_exact.get(&k));
        let flat = self.stream_by_stem.get(&(stem.to_owned(), ext.to_owned()));
        match (exact, flat) {
            (Some(e), Some(f)) => {
                if f.order_rank > e.order_rank {
                    Some(f)
                } else {
                    Some(e)
                }
            }
            (Some(e), None) => Some(e),
            (None, Some(f)) => Some(f),
            (None, None) => None,
        }
    }

    /// Resolve a game-root-relative disk/DirectStorage path (lowercase, `/`-separated) in `files/`.
    pub fn resolve_disk_file(&self, normalized_rel: &str) -> Option<&VfsTarget> {
        self.files.get(normalized_rel)
    }

    /// Total indexed files across `(data, stream, files)`.
    pub fn totals(&self) -> (usize, usize, usize) {
        (self.data.len(), self.stream_exact.len(), self.files.len())
    }

    /// Whether any active mod provides at least one `data/` entry.
    pub fn has_data(&self) -> bool {
        !self.data.is_empty()
    }

    /// Whether any active mod provides at least one `stream/` entry.
    pub fn has_stream(&self) -> bool {
        !self.stream_exact.is_empty()
    }

    /// Whether any active mod provides at least one `files/` entry.
    pub fn has_disk_files(&self) -> bool {
        !self.files.is_empty()
    }

    /// Count of active runtime mods (`ModStatus::Active`).
    pub fn active_count(&self) -> usize {
        self.mods
            .iter()
            .filter(|m| m.status == ModStatus::Active)
            .count()
    }

    /// Count of parked/disabled/inactive mods.
    pub fn inactive_count(&self) -> usize {
        self.mods.len().saturating_sub(self.active_count())
    }

    /// Names of active runtime mods in resolved load order.
    pub fn active_names(&self) -> Vec<&str> {
        self.mods
            .iter()
            .filter(|m| m.status == ModStatus::Active)
            .map(|m| m.id.as_str())
            .collect()
    }

    /// Manifest metadata helper for reporting.
    pub fn manifest_of(m: &DiscoveredMod) -> Option<(&ModManifest, ManifestOrigin)> {
        m.manifest.as_ref().map(|man| (man, man.origin))
    }
}

/// Normalize an engine packfile path (`common:/data/x.meta`) into a `data/` index key (`common/data/x.meta`).
pub fn normalize_data_key(engine_path: &str) -> Option<String> {
    if !engine_path.contains(['/', '\\']) || engine_path.len() > 512 || engine_path.contains('\0') {
        return None;
    }
    let cleaned = engine_path.replace('\\', "/").replace(':', "");
    let mut parts = Vec::new();
    for seg in cleaned.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return None;
        }
        parts.push(seg.to_ascii_lowercase());
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn insert_entry(
    layer: VfsLayer,
    key: &str,
    target: VfsTarget,
    map: &mut HashMap<String, VfsTarget>,
    history: &mut HashMap<(VfsLayer, String), Vec<String>>,
) {
    history
        .entry((layer, key.to_owned()))
        .or_default()
        .push(target.mod_id.clone());
    map.insert(key.to_owned(), target);
}

fn insert_stream_entry(
    rel_lower: &str,
    target: VfsTarget,
    exact: &mut HashMap<String, VfsTarget>,
    by_stem: &mut HashMap<(String, String), VfsTarget>,
    history: &mut HashMap<(VfsLayer, String), Vec<String>>,
) {
    if let Some(stem_ext) = split_stem_and_ext(rel_lower) {
        let stem_key = format!("{}.{}", stem_ext.0, stem_ext.1);
        if let Some(prev) = by_stem.get(&stem_ext) {
            if prev.mod_id != target.mod_id {
                let list = history
                    .entry((VfsLayer::Stream, stem_key.clone()))
                    .or_default();
                if list.is_empty() {
                    list.push(prev.mod_id.clone());
                }
                list.push(target.mod_id.clone());
            }
        }
        if stem_key != rel_lower {
            history
                .entry((VfsLayer::Stream, rel_lower.to_owned()))
                .or_default()
                .push(target.mod_id.clone());
        } else {
            let list = history.entry((VfsLayer::Stream, stem_key)).or_default();
            if list.last().map(String::as_str) != Some(target.mod_id.as_str()) {
                list.push(target.mod_id.clone());
            }
        }
        by_stem.insert(stem_ext, target.clone());
    } else {
        history
            .entry((VfsLayer::Stream, rel_lower.to_owned()))
            .or_default()
            .push(target.mod_id.clone());
    }
    exact.insert(rel_lower.to_owned(), target);
}

fn split_stem_and_ext(rel_lower: &str) -> Option<(String, String)> {
    let file_name = rel_lower.rsplit('/').next()?;
    let (stem, ext) = file_name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| (stem.to_owned(), ext.to_owned()))
}

/// Recursively list relative forward-slash file paths under `root` in deterministic sorted order.
fn walk_files(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    walk_recursive(root, root, 0, &mut out);
    out.sort();
    out
}

fn walk_recursive(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > MAX_WALK_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk_recursive(root, &path, depth + 1, out);
        } else if meta.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                if !rel_str.is_empty() {
                    out.push(rel_str);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("dir");
        std::fs::write(&p, bytes).expect("write");
    }

    #[test]
    fn indexes_data_stream_files_explicit_replacements_and_conflicts() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let game = scratch.path();

        put(
            game,
            "mods/a-base/data/common/data/weather.xml",
            b"base-weather",
        );
        put(game, "mods/a-base/stream/input_icons.gfx", b"base-icons");
        put(game, "mods/a-base/stream/ui/panel.gfx", b"nested-a");
        put(
            game,
            "mods/a-base/files/data/ttdb/ui/platform.ttpf",
            b"base-ttpf",
        );

        put(
            game,
            "mods/b-override/data/common/data/weather.xml",
            b"new-weather",
        );
        put(game, "mods/b-override/stream/panel.gfx", b"flat-b-wins");
        put(
            game,
            "mods/b-override/custom/dualsense.gfx",
            b"explicit-icons",
        );
        put(
            game,
            "mods/b-override/mod.json",
            br#"{
                "schema": "openrage-mod/1",
                "id": "b-override",
                "replacements": [
                    { "virtual": "stream/input_icons.gfx", "source": "custom/dualsense.gfx" }
                ]
            }"#,
        );

        put(
            game,
            "mods/c-static/mod.json",
            br#"{
                "format": "openrage-gta6-mod",
                "name": "c-static",
                "files": [{ "archive": "data.rpf", "row": ["a"], "body": "b.bin" }]
            }"#,
        );

        let vfs = VfsIndex::build(game, &TargetContext::gta6_xbox());
        assert_eq!(vfs.active_names(), vec!["a-base", "b-override"]);

        let weather = vfs
            .resolve_data("common:/data/WEATHER.xml")
            .expect("weather");
        assert_eq!(weather.mod_id, "b-override");
        assert_eq!(
            std::fs::read(&weather.host_path).expect("read"),
            b"new-weather"
        );

        let icons = vfs
            .resolve_stream(None, "input_icons", "gfx")
            .expect("explicit icons");
        assert_eq!(icons.mod_id, "b-override");
        assert_eq!(
            std::fs::read(&icons.host_path).expect("read"),
            b"explicit-icons"
        );

        // Mod B overrides Mod A's nested `ui/panel.gfx` with flat `panel.gfx` because B loads later.
        let panel = vfs
            .resolve_stream(Some("ui/panel"), "panel", "gfx")
            .expect("panel");
        assert_eq!(panel.mod_id, "b-override");

        let ttpf = vfs
            .resolve_disk_file("data/ttdb/ui/platform.ttpf")
            .expect("platform.ttpf");
        assert_eq!(ttpf.mod_id, "a-base");
        assert_eq!(
            ttpf.game_rel_path,
            "mods/a-base/files/data/ttdb/ui/platform.ttpf"
        );

        // Static-only mod is classified cleanly as StaticOnly.
        let static_mod = vfs
            .mods
            .iter()
            .find(|m| m.id == "c-static")
            .expect("c-static listed");
        assert_eq!(static_mod.status, ModStatus::StaticOnly);

        // All three conflicts (weather.xml, input_icons.gfx, panel.gfx) are recorded.
        assert!(vfs.conflicts.iter().any(|c| c.layer == VfsLayer::Data
            && c.virtual_path == "common/data/weather.xml"
            && c.winner == "b-override"));
        assert!(vfs.conflicts.iter().any(|c| c.layer == VfsLayer::Stream
            && c.virtual_path == "input_icons.gfx"
            && c.winner == "b-override"));
        assert!(vfs.conflicts.iter().any(|c| c.layer == VfsLayer::Stream
            && c.virtual_path == "panel.gfx"
            && c.winner == "b-override"));
    }
}
