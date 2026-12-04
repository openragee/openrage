//! Machine-readable loader status report (`oml-report.json`) and concise human formatter.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::manifest::{ManifestOrigin, TargetContext};
use super::order::{origin_label, ModStatus};
use super::vfs::{FileConflict, LayerCounts, VfsIndex};

/// Schema tag for `oml-report.json`.
pub const REPORT_SCHEMA_V1: &str = "openrage-loader-report/1";
/// File name written beside `oml.log` after initialization.
pub const REPORT_FILE: &str = "oml-report.json";

/// Status of one runtime hook installed by a platform/title backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookStatus {
    pub name: String,
    pub active: bool,
    pub detail: String,
}

/// Summary of one discovered mod in the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModReportEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub folder: String,
    pub status: ModStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_origin: Option<ManifestOrigin>,
    pub counts: LayerCounts,
    pub notes: Vec<String>,
}

/// Full structured report emitted by the loader or `openrage-loader check --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoaderReport {
    pub schema: String,
    pub loader_version: String,
    pub target: TargetContext,
    pub game_dir: String,
    pub used_load_order_file: bool,
    pub totals: LayerCounts,
    pub hooks: Vec<HookStatus>,
    pub mods: Vec<ModReportEntry>,
    pub conflicts: Vec<FileConflict>,
    pub diagnostics: Vec<String>,
}

impl LoaderReport {
    /// Construct a structured report from a resolved [`VfsIndex`] and runtime `hooks`.
    pub fn from_index(vfs: &VfsIndex, target: TargetContext, hooks: Vec<HookStatus>) -> Self {
        let (data, stream, files) = vfs.totals();
        let archive_patches = vfs.counts_by_mod.values().map(|c| c.archive_patches).sum();
        let mods = vfs
            .mods
            .iter()
            .map(|m| {
                let (name, version, origin) = match VfsIndex::manifest_of(m) {
                    Some((man, orig)) => (man.name.clone(), man.version.clone(), Some(orig)),
                    None => (m.folder_name.clone(), String::new(), None),
                };
                ModReportEntry {
                    id: m.id.clone(),
                    name,
                    version,
                    folder: m.folder_name.clone(),
                    status: m.status,
                    manifest_origin: origin,
                    counts: vfs.counts_by_mod.get(&m.id).copied().unwrap_or_default(),
                    notes: m.notes.clone(),
                }
            })
            .collect();

        Self {
            schema: REPORT_SCHEMA_V1.to_owned(),
            loader_version: env!("CARGO_PKG_VERSION").to_owned(),
            target,
            game_dir: vfs.game_dir.display().to_string(),
            used_load_order_file: vfs.used_load_order_file,
            totals: LayerCounts {
                data,
                stream,
                files,
                archive_patches,
            },
            hooks,
            mods,
            conflicts: vfs.conflicts.clone(),
            diagnostics: vfs.diagnostics.clone(),
        }
    }

    /// Format a readable plain-text report for `openrage-loader check`.
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        let build = self.target.build.as_deref().unwrap_or("*");
        let _ = writeln!(
            out,
            "OpenRage Mod Loader v{} — {}/{} ({})",
            self.loader_version, self.target.title, self.target.platform, build
        );
        let _ = writeln!(out, "Game folder: {}", self.game_dir);
        let _ = writeln!(
            out,
            "Load order:  {} ({} mod(s) discovered)",
            if self.used_load_order_file {
                "mods/load_order.json + alphabetical tail"
            } else {
                "alphabetical + manifest constraints"
            },
            self.mods.len()
        );
        let _ = writeln!(
            out,
            "Indexed:     {} data, {} stream, {} files, {} static archive patch(es)",
            self.totals.data, self.totals.stream, self.totals.files, self.totals.archive_patches
        );

        if !self.mods.is_empty() {
            let _ = writeln!(out, "\nMods:");
            for (idx, m) in self.mods.iter().enumerate() {
                let ver = if m.version.is_empty() {
                    String::new()
                } else {
                    format!(" v{}", m.version)
                };
                let origin = m
                    .manifest_origin
                    .map(origin_label)
                    .unwrap_or("invalid manifest");
                let _ = writeln!(
                    out,
                    "  {:>2}. [{:?}] {}{} ({origin}) — data:{} stream:{} files:{} patches:{}",
                    idx + 1,
                    m.status,
                    m.id,
                    ver,
                    m.counts.data,
                    m.counts.stream,
                    m.counts.files,
                    m.counts.archive_patches
                );
                for note in &m.notes {
                    let _ = writeln!(out, "        note: {note}");
                }
            }
        }

        if !self.conflicts.is_empty() {
            let _ = writeln!(out, "\nConflicts ({}):", self.conflicts.len());
            for c in &self.conflicts {
                let _ = writeln!(
                    out,
                    "  [{:?}] {} -> {} wins (overrode {})",
                    c.layer,
                    c.virtual_path,
                    c.winner,
                    c.overridden.join(", ")
                );
            }
        }

        if !self.diagnostics.is_empty() {
            let _ = writeln!(out, "\nDiagnostics ({}):", self.diagnostics.len());
            for d in &self.diagnostics {
                let _ = writeln!(out, "  ! {d}");
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_serializes_cleanly_to_json_and_human_text() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let game = scratch.path();
        std::fs::create_dir_all(game.join("mods/demo/stream")).expect("dir");
        std::fs::write(
            game.join("mods/demo/stream/input_icons.gfx"),
            b"GFX\x2a\x08\0\0\0",
        )
        .expect("write");

        let vfs = VfsIndex::build(game, &TargetContext::gta6_xbox());
        let report = LoaderReport::from_index(
            &vfs,
            TargetContext::gta6_xbox(),
            vec![HookStatus {
                name: "scaleform_url".to_owned(),
                active: true,
                detail: "patched".to_owned(),
            }],
        );
        let json = serde_json::to_string_pretty(&report).expect("json");
        let roundtrip: LoaderReport = serde_json::from_str(&json).expect("roundtrip");
        assert_eq!(roundtrip, report);
        let text = report.format_human();
        assert!(text.contains("demo"));
        assert!(text.contains("1 stream"));
    }
}
