//! Mod discovery, `load_order.json` precedence, target gating, dependency validation, and
//! deterministic topological load-order resolution.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::manifest::{
    folder_mod_id, load_mod_manifest, normalize_id, ManifestOrigin, ModManifest, TargetContext,
    DISABLED_SUFFIX,
};

/// Schema tag for `<game-root>/mods/load_order.json`.
pub const LOAD_ORDER_SCHEMA_V1: &str = "openrage-load-order/1";
/// Optional explicit load-order manifest inside the `mods/` directory.
pub const LOAD_ORDER_FILE: &str = "load_order.json";

/// Disposition of a discovered mod folder after target, dependency, and conflict checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModStatus {
    /// Enabled and indexed into the active VFS overlay.
    Active,
    /// Enabled, but contains only static `archive_patches` and no runtime loose layers.
    StaticOnly,
    /// Parked by a `.disabled` folder suffix.
    Parked,
    /// Explicitly disabled in `load_order.json` or `mod.json`.
    Disabled,
    /// Skipped because declared `targets` do not match the running title/platform/build.
    SkippedTarget,
    /// Inactive because one or more `requires` dependencies are missing or inactive.
    MissingDependency,
    /// Inactive because an earlier active mod declared a mutual `conflicts` entry.
    DeclaredConflict,
    /// Refused because `mod.json` could not be parsed or validated.
    InvalidManifest,
}

/// One discovered mod folder with its resolved disposition and notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredMod {
    pub id: String,
    pub folder_name: String,
    pub dir: PathBuf,
    pub status: ModStatus,
    pub manifest: Option<ModManifest>,
    pub notes: Vec<String>,
}

/// Result of scanning `<build>/mods/` and resolving load order.
#[derive(Debug, Clone)]
pub struct ResolvedOrder {
    /// Active mods in final load order (later mods override earlier mods).
    pub active: Vec<DiscoveredMod>,
    /// Every discovered mod folder (active and inactive) for reporting.
    pub all: Vec<DiscoveredMod>,
    /// Diagnostics emitted during discovery, ordering, and validation.
    pub diagnostics: Vec<String>,
    /// Whether `<mods>/load_order.json` was loaded.
    pub used_load_order_file: bool,
}

#[derive(Debug, Deserialize)]
struct RawLoadOrder {
    #[serde(default)]
    schema: Option<String>,
    #[serde(default)]
    order: Vec<RawLoadOrderEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawLoadOrderEntry {
    Id(String),
    Record {
        id: String,
        #[serde(default = "default_true")]
        enabled: bool,
    },
}

fn default_true() -> bool {
    true
}

/// Parse `<mods>/load_order.json` into `(id -> (rank, enabled))`.
fn load_order_overrides(
    mods_dir: &Path,
    diagnostics: &mut Vec<String>,
) -> (HashMap<String, (usize, bool)>, bool) {
    let path = mods_dir.join(LOAD_ORDER_FILE);
    if !path.is_file() {
        return (HashMap::new(), false);
    }
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(why) => {
            diagnostics.push(format!("could not read {LOAD_ORDER_FILE}: {why}"));
            return (HashMap::new(), false);
        }
    };
    let text = match std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes))
    {
        Ok(t) => t,
        Err(why) => {
            diagnostics.push(format!("{LOAD_ORDER_FILE} is not valid UTF-8: {why}"));
            return (HashMap::new(), false);
        }
    };
    let parsed: RawLoadOrder = match serde_json::from_str(text) {
        Ok(p) => p,
        Err(why) => {
            diagnostics.push(format!("invalid {LOAD_ORDER_FILE}: {why}"));
            return (HashMap::new(), false);
        }
    };
    if let Some(schema) = parsed.schema.as_deref() {
        if schema != LOAD_ORDER_SCHEMA_V1 {
            diagnostics.push(format!(
                "{LOAD_ORDER_FILE} states schema {schema:?}; expected {LOAD_ORDER_SCHEMA_V1:?}"
            ));
        }
    }
    let mut map = HashMap::new();
    for (idx, entry) in parsed.order.into_iter().enumerate() {
        let (raw_id, enabled) = match entry {
            RawLoadOrderEntry::Id(id) => (id, true),
            RawLoadOrderEntry::Record { id, enabled } => (id, enabled),
        };
        let id = normalize_id(&raw_id);
        if !id.is_empty() {
            map.insert(id, (idx, enabled));
        }
    }
    (map, true)
}

/// Discover every mod under `mods_dir` and resolve a deterministic load order for `target`.
pub fn resolve_mods(mods_dir: &Path, target: &TargetContext) -> ResolvedOrder {
    let mut diagnostics = Vec::new();
    let (overrides, used_load_order_file) = load_order_overrides(mods_dir, &mut diagnostics);

    let Ok(entries) = std::fs::read_dir(mods_dir) else {
        return ResolvedOrder {
            active: Vec::new(),
            all: Vec::new(),
            diagnostics,
            used_load_order_file,
        };
    };

    // Collect subdirectories in deterministic case-insensitive folder-name order.
    let mut folders: Vec<(String, String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            Some((name.to_ascii_lowercase(), name, path))
        })
        .collect();
    folders.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut discovered = Vec::new();
    let mut seen_ids: HashMap<String, String> = HashMap::new();

    for (_key, folder_name, dir) in folders {
        let parked_by_suffix = folder_name.ends_with(DISABLED_SUFFIX);
        let fallback_id = folder_mod_id(&folder_name);

        let manifest = match load_mod_manifest(&dir, &folder_name) {
            Ok(m) => m,
            Err(why) => {
                diagnostics.push(format!("{folder_name}: {why}"));
                discovered.push(DiscoveredMod {
                    id: fallback_id,
                    folder_name,
                    dir,
                    status: ModStatus::InvalidManifest,
                    manifest: None,
                    notes: vec![why],
                });
                continue;
            }
        };

        let id = manifest.id.clone();
        if let Some(first_folder) = seen_ids.get(&id) {
            let note = format!(
                "duplicate mod id {id:?} (already claimed by folder {first_folder:?}); skipped"
            );
            diagnostics.push(format!("{folder_name}: {note}"));
            discovered.push(DiscoveredMod {
                id,
                folder_name,
                dir,
                status: ModStatus::Disabled,
                manifest: Some(manifest),
                notes: vec![note],
            });
            continue;
        }
        seen_ids.insert(id.clone(), folder_name.clone());

        // Enable/disable precedence: load_order.json > .disabled suffix > mod.json enabled.
        let (status, notes) = if let Some(&(_, false)) = overrides.get(&id) {
            (
                ModStatus::Disabled,
                vec![format!("disabled in {LOAD_ORDER_FILE}")],
            )
        } else if parked_by_suffix {
            (
                ModStatus::Parked,
                vec!["parked by .disabled suffix".to_owned()],
            )
        } else if !manifest.enabled {
            (ModStatus::Disabled, vec!["disabled in mod.json".to_owned()])
        } else if !manifest.matches_target(target) {
            (
                ModStatus::SkippedTarget,
                vec![format!(
                    "targets do not match {}/{}",
                    target.title, target.platform
                )],
            )
        } else {
            (ModStatus::Active, Vec::new())
        };

        discovered.push(DiscoveredMod {
            id,
            folder_name,
            dir,
            status,
            manifest: Some(manifest),
            notes,
        });
    }

    // Apply base rank: explicit `load_order.json` position first, then alphabetical folder order.
    let base_rank = |m: &DiscoveredMod| -> (usize, String) {
        let explicit = overrides
            .get(&m.id)
            .map(|(rank, _)| *rank)
            .unwrap_or(usize::MAX);
        (explicit, m.folder_name.to_ascii_lowercase())
    };
    discovered.sort_by_key(base_rank);

    // 1. Iteratively disable mods whose `requires` dependencies are missing or inactive.
    prune_missing_dependencies(&mut discovered, &mut diagnostics);

    // 2. Topologically sort active mods by `requires`, `load_after`, and `load_before`, preserving
    // base rank on every tie so order is completely deterministic.
    let mut active_indices: Vec<usize> = discovered
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| (m.status == ModStatus::Active).then_some(idx))
        .collect();
    topo_sort_active(&discovered, &mut active_indices, &mut diagnostics);

    // 3. Enforce declared mutual `conflicts` in resolved load order: earlier mod keeps its slot.
    let mut accepted: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut any_conflict = false;
    for &idx in &active_indices {
        let m = &mut discovered[idx];
        let Some(ref manifest) = m.manifest else {
            continue;
        };
        let mut clash: Option<String> = None;
        for (other_id, other_conflicts) in &accepted {
            if manifest.conflicts.contains(other_id) || other_conflicts.contains(&m.id) {
                clash = Some(other_id.clone());
                break;
            }
        }
        if let Some(other) = clash {
            let note = format!("declared conflict with active mod {other:?}");
            diagnostics.push(format!("{}: {note}", m.id));
            m.status = ModStatus::DeclaredConflict;
            m.notes.push(note);
            any_conflict = true;
        } else {
            accepted.insert(m.id.clone(), manifest.conflicts.clone());
        }
    }

    // 4. If a conflict disabled a mod, cascade `requires` so dependents are never left half-loaded.
    if any_conflict {
        prune_missing_dependencies(&mut discovered, &mut diagnostics);
    }

    active_indices.retain(|&idx| discovered[idx].status == ModStatus::Active);

    let active: Vec<DiscoveredMod> = active_indices
        .iter()
        .map(|&i| discovered[i].clone())
        .collect();

    // Reorder `all` so active mods appear in their resolved load order, followed by inactive mods.
    let active_set: BTreeSet<usize> = active_indices.iter().copied().collect();
    let mut all = active.clone();
    for (idx, m) in discovered.into_iter().enumerate() {
        if !active_set.contains(&idx) {
            all.push(m);
        }
    }

    ResolvedOrder {
        active,
        all,
        diagnostics,
        used_load_order_file,
    }
}

/// Repeatedly mark active mods as `MissingDependency` when any `requires` target is not active.
fn prune_missing_dependencies(discovered: &mut [DiscoveredMod], diagnostics: &mut Vec<String>) {
    loop {
        let active_ids: BTreeSet<String> = discovered
            .iter()
            .filter(|m| m.status == ModStatus::Active)
            .map(|m| m.id.clone())
            .collect();
        let mut changed = false;
        for m in discovered.iter_mut() {
            if m.status != ModStatus::Active {
                continue;
            }
            let Some(ref manifest) = m.manifest else {
                continue;
            };
            let missing: Vec<String> = manifest
                .requires
                .iter()
                .filter(|req| !active_ids.contains(*req))
                .cloned()
                .collect();
            if !missing.is_empty() {
                let note = format!("missing required mod(s): {}", missing.join(", "));
                diagnostics.push(format!("{}: {note}", m.id));
                m.status = ModStatus::MissingDependency;
                m.notes.push(note);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// Deterministic Kahn topological sort over `active_indices` with base-rank tie breaking.
fn topo_sort_active(
    discovered: &[DiscoveredMod],
    active_indices: &mut Vec<usize>,
    diagnostics: &mut Vec<String>,
) {
    let count = active_indices.len();
    if count <= 1 {
        return;
    }
    let mut id_to_pos: HashMap<&str, usize> = HashMap::with_capacity(count);
    for (pos, &disc_idx) in active_indices.iter().enumerate() {
        id_to_pos.insert(&discovered[disc_idx].id, pos);
    }

    // Edge `u -> v` means `u` loads before `v` (`v` wins over `u`).
    let mut edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); count];
    let mut indegree = vec![0usize; count];

    for (pos, &disc_idx) in active_indices.iter().enumerate() {
        let Some(ref manifest) = discovered[disc_idx].manifest else {
            continue;
        };
        for dep in manifest.requires.iter().chain(manifest.load_after.iter()) {
            if let Some(&before) = id_to_pos.get(dep.as_str()) {
                if before != pos && edges[before].insert(pos) {
                    indegree[pos] += 1;
                }
            }
        }
        for after_id in &manifest.load_before {
            if let Some(&after) = id_to_pos.get(after_id.as_str()) {
                if after != pos && edges[pos].insert(after) {
                    indegree[after] += 1;
                }
            }
        }
    }

    // `ready` is a BTreeSet of base positions so the lowest base rank always comes out first.
    let mut ready: BTreeSet<usize> = (0..count).filter(|&i| indegree[i] == 0).collect();
    let mut ordered = Vec::with_capacity(count);
    while let Some(next) = ready.pop_first() {
        ordered.push(active_indices[next]);
        for &neighbor in &edges[next] {
            indegree[neighbor] -= 1;
            if indegree[neighbor] == 0 {
                ready.insert(neighbor);
            }
        }
    }

    if ordered.len() < count {
        let mut stuck = Vec::new();
        for (pos, &deg) in indegree.iter().enumerate() {
            if deg > 0 {
                stuck.push(discovered[active_indices[pos]].id.clone());
                ordered.push(active_indices[pos]);
            }
        }
        diagnostics.push(format!(
            "load_after/load_before cycle among {}; fell back to base order for those mods",
            stuck.join(", ")
        ));
    }
    *active_indices = ordered;
}

/// Human-readable label for a manifest origin.
pub fn origin_label(origin: ManifestOrigin) -> &'static str {
    match origin {
        ManifestOrigin::ModJsonV1 => "mod.json (openrage-mod/1)",
        ManifestOrigin::LegacyGta6ModJson => "mod.json (legacy openrage-gta6-mod)",
        ManifestOrigin::LegacyLmlXml => "install.xml (legacy LML)",
        ManifestOrigin::ImplicitFolder => "folder (no manifest)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_mod(root: &Path, folder: &str, json: Option<&str>) {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).expect("dir");
        if let Some(text) = json {
            std::fs::write(dir.join("mod.json"), text).expect("write");
        }
    }

    #[test]
    fn resolves_load_order_json_dependencies_and_conflicts() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let mods = scratch.path();

        // `a-patch` loads AFTER `z-base` via `requires` even though `a-patch` sorts first.
        mk_mod(
            mods,
            "a-patch",
            Some(r#"{ "schema": "openrage-mod/1", "id": "a-patch", "requires": ["z-base"] }"#),
        );
        mk_mod(
            mods,
            "z-base",
            Some(r#"{ "schema": "openrage-mod/1", "id": "z-base" }"#),
        );
        mk_mod(
            mods,
            "broken-dep",
            Some(r#"{ "schema": "openrage-mod/1", "id": "broken-dep", "requires": ["missing"] }"#),
        );
        mk_mod(
            mods,
            "zz-clash",
            Some(r#"{ "schema": "openrage-mod/1", "id": "zz-clash", "conflicts": ["z-base"] }"#),
        );
        mk_mod(
            mods,
            "zz-clash-addon",
            Some(
                r#"{ "schema": "openrage-mod/1", "id": "zz-clash-addon", "requires": ["zz-clash"] }"#,
            ),
        );
        mk_mod(mods, "parked.disabled", None);
        mk_mod(
            mods,
            "wrong-game",
            Some(
                r#"{
                    "schema": "openrage-mod/1",
                    "id": "wrong-game",
                    "targets": [{ "title": "gta5-legacy", "platform": "windows" }]
                }"#,
            ),
        );

        let resolved = resolve_mods(mods, &TargetContext::gta6_xbox());
        let active_ids: Vec<&str> = resolved.active.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(active_ids, vec!["z-base", "a-patch"]);

        let status_of = |id: &str| resolved.all.iter().find(|m| m.id == id).map(|m| m.status);
        assert_eq!(status_of("broken-dep"), Some(ModStatus::MissingDependency));
        assert_eq!(status_of("zz-clash"), Some(ModStatus::DeclaredConflict));
        assert_eq!(
            status_of("zz-clash-addon"),
            Some(ModStatus::MissingDependency)
        );
        assert_eq!(status_of("parked"), Some(ModStatus::Parked));
        assert_eq!(status_of("wrong-game"), Some(ModStatus::SkippedTarget));
    }

    #[test]
    fn explicit_load_order_json_overrides_alphabetical_and_disables() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let mods = scratch.path();
        mk_mod(mods, "alpha", None);
        mk_mod(mods, "beta", None);
        mk_mod(mods, "gamma", None);
        std::fs::write(
            mods.join(LOAD_ORDER_FILE),
            r#"{
                "schema": "openrage-load-order/1",
                "order": [
                    "gamma",
                    { "id": "beta", "enabled": false },
                    "alpha"
                ]
            }"#,
        )
        .expect("write");

        let resolved = resolve_mods(mods, &TargetContext::any());
        assert!(resolved.used_load_order_file);
        let active_ids: Vec<&str> = resolved.active.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(active_ids, vec!["gamma", "alpha"]);
    }

    #[test]
    fn cycle_in_load_after_is_diagnosed_without_dropping_mods() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let mods = scratch.path();
        mk_mod(
            mods,
            "one",
            Some(r#"{ "schema": "openrage-mod/1", "id": "one", "load_after": ["two"] }"#),
        );
        mk_mod(
            mods,
            "two",
            Some(r#"{ "schema": "openrage-mod/1", "id": "two", "load_after": ["one"] }"#),
        );
        let resolved = resolve_mods(mods, &TargetContext::any());
        let active_ids: Vec<&str> = resolved.active.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(active_ids, vec!["one", "two"]);
        assert!(resolved.diagnostics.iter().any(|d| d.contains("cycle")));
    }
}
