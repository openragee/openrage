//! A GTA V install's ASI plugins, the ASI loader and Script Hook V beside its executable, and the
//! plugins enabled, disabled, installed and removed through the [`InstallJournal`].
//!
//! ⚠ Nothing is run: a loader is told from the bytes of a DLL standing under a name the game loads,
//! and Script Hook V's fit from the build its version resource states against the executable's.

use std::path::{Path, PathBuf};

use or_title::game::registry;

use crate::install_journal::{InstallJournal, JournalError, StepId};

/// Where a disabled plugin is kept, under the install's `.openrage/`.
pub const DISABLED_DIR: &str = "disabled-asi";
/// The names an ASI loader is installed under beside GTA V's executable.
pub const LOADER_NAMES: &[&str] = &[
    "dinput8.dll",
    "xinput1_4.dll",
    "version.dll",
    "winmm.dll",
    "dsound.dll",
];
const SCRIPT_HOOK: &str = "ScriptHookV.dll";
/// The folders below the game folder a loader also reads plugins from.
const PLUGIN_FOLDERS: &[&str] = &["", "scripts"];
/// ⚠ A loader DLL is a few MiB; a file past this is not read for its strings.
const MOST_READ: u64 = 32 << 20;

/// What a DLL under a loader's name is, told from its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum LoaderKind {
    UltimateAsiLoader,
    /// Some other DLL that names `.asi` files, as an ASI loader does.
    AsiLoader,
    /// A DLL under a loader's name that names no `.asi` file: a system copy or another tool.
    NotAnAsiLoader,
}

/// One DLL under a loader's name beside the executable.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LoaderFile {
    pub name: String,
    pub kind: LoaderKind,
    /// The title's profile lists this name as one its game loads.
    pub known_name: bool,
}

/// Whether Script Hook V is made for the game's build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum HookFit {
    /// Its build is the game's or later.
    Matches,
    /// Made for an earlier build than the game's: it refuses to start.
    Older,
    /// A version resource could not be read from one of the two.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ScriptHook {
    pub version: Option<[u16; 4]>,
    pub game: Option<[u16; 4]>,
    pub fit: HookFit,
}

/// One `.asi` plugin, enabled in the game folder or disabled under `.openrage/disabled-asi/`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AsiPlugin {
    /// Its path relative to the game folder, with forward slashes: `x.asi` or `scripts/x.asi`.
    pub name: String,
    pub enabled: bool,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct AsiReport {
    pub loaders: Vec<LoaderFile>,
    pub script_hook: Option<ScriptHook>,
    pub plugins: Vec<AsiPlugin>,
}

impl AsiReport {
    /// A DLL that names `.asi` files stands under a name the title's game loads.
    pub fn has_loader(&self) -> bool {
        (self.loaders.iter()).any(|l| l.known_name && l.kind != LoaderKind::NotAnAsiLoader)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AsiError {
    #[error("{0:?} is not an ASI plugin: a plugin is a `.asi` file in the game folder or its `scripts` folder")]
    NotAPlugin(String),
    #[error("{0} is already enabled")]
    AlreadyEnabled(String),
    #[error("{0} is already disabled")]
    AlreadyDisabled(String),
    #[error("{0}: no such plugin, enabled or disabled")]
    NoSuchPlugin(String),
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Journal(#[from] JournalError),
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> AsiError + '_ {
    move |source| AsiError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The folder disabled plugins of `install` are kept in.
pub fn disabled_dir(install: &Path) -> PathBuf {
    install.join(".openrage").join(DISABLED_DIR)
}

/// What stands in `install`: loaders, Script Hook V and every plugin, enabled or not.
///
/// ponytail: reads the game's executable whole for its version when Script Hook V is there, tens
/// of MiB once per refresh; read only its resource section if a refresh stalls.
pub fn scan(install: &Path) -> AsiReport {
    let known: &[&str] =
        registry::detect(install).map_or(&[], |profile| profile.overlay_loaders().loader_files);
    let loaders = LOADER_NAMES
        .iter()
        .filter_map(|name| {
            let path = present(install, name)?;
            Some(LoaderFile {
                name: file_name(&path),
                kind: loader_kind(&path),
                known_name: known.iter().any(|k| k.eq_ignore_ascii_case(name)),
            })
        })
        .collect();
    let script_hook = present(install, SCRIPT_HOOK).map(|hook| {
        let version = file_version(&hook);
        let game = registry::detect(install)
            .and_then(|profile| present(install, profile.executable_name()))
            .and_then(|exe| file_version(&exe));
        let fit = match (version, game) {
            (Some(v), Some(g)) if v[2] >= g[2] => HookFit::Matches,
            (Some(_), Some(_)) => HookFit::Older,
            _ => HookFit::Unknown,
        };
        ScriptHook { version, game, fit }
    });
    let mut plugins = Vec::new();
    for (root, enabled) in [
        (install.to_path_buf(), true),
        (disabled_dir(install), false),
    ] {
        for folder in PLUGIN_FOLDERS {
            let dir = root.join(folder);
            let Ok(list) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in list.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                let is_file = entry.file_type().is_ok_and(|t| t.is_file());
                if !is_file || !is_asi(&file) {
                    continue;
                }
                let name = if folder.is_empty() {
                    file
                } else {
                    format!("{folder}/{file}")
                };
                let size = entry.metadata().map_or(0, |m| m.len());
                plugins.push(AsiPlugin {
                    name,
                    enabled,
                    size,
                });
            }
        }
    }
    plugins.sort_by_cached_key(|p| p.name.to_ascii_lowercase());
    AsiReport {
        loaders,
        script_hook,
        plugins,
    }
}

/// Move the disabled plugin `name` back into the game folder.
pub fn enable(journal: &mut InstallJournal, name: &str, label: &str) -> Result<StepId, AsiError> {
    let (on, off) = places(journal.install(), name)?;
    if on.exists() {
        return Err(AsiError::AlreadyEnabled(name.to_owned()));
    }
    if !off.exists() {
        return Err(AsiError::NoSuchPlugin(name.to_owned()));
    }
    Ok(journal.move_path(&off, &on, label)?)
}

/// Move the plugin `name` out of the game folder, into `.openrage/disabled-asi/`.
pub fn disable(journal: &mut InstallJournal, name: &str, label: &str) -> Result<StepId, AsiError> {
    let (on, off) = places(journal.install(), name)?;
    if off.exists() {
        return Err(AsiError::AlreadyDisabled(name.to_owned()));
    }
    if !on.exists() {
        return Err(AsiError::NoSuchPlugin(name.to_owned()));
    }
    Ok(journal.move_path(&on, &off, label)?)
}

/// Copy the plugin at `source` into the game folder, replacing one of its name; the source stays.
pub fn install(
    journal: &mut InstallJournal,
    source: &Path,
    label: &str,
) -> Result<StepId, AsiError> {
    let name = file_name(source);
    let (on, _) = places(journal.install(), &name)?;
    // Copied beside its place first, so the journal's step is one rename into the game folder.
    let incoming = journal
        .install()
        .join(".openrage")
        .join(crate::install_journal::JOURNAL_DIR)
        .join(format!("incoming-{name}"));
    std::fs::copy(source, &incoming).map_err(io_at(source))?;
    let stepped = if on.exists() {
        journal.replace(&on, &incoming, label)
    } else {
        journal.create(&on, &incoming, label)
    };
    if stepped.is_err() {
        let _ = std::fs::remove_file(&incoming);
    }
    Ok(stepped?)
}

/// Take the plugin `name` away, enabled or disabled, kept by the journal to put back.
pub fn remove(journal: &mut InstallJournal, name: &str, label: &str) -> Result<StepId, AsiError> {
    let (on, off) = places(journal.install(), name)?;
    let at = [on, off]
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| AsiError::NoSuchPlugin(name.to_owned()))?;
    Ok(journal.remove(&at, label)?)
}

/// The enabled and the disabled place of the plugin `name`, refused unless it names a plugin.
fn places(install: &Path, name: &str) -> Result<(PathBuf, PathBuf), AsiError> {
    let refused = || AsiError::NotAPlugin(name.to_owned());
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
    let plain = !file.is_empty()
        && !file.contains(['\\', ':'])
        && file != ".."
        && PLUGIN_FOLDERS.contains(&folder);
    if !plain || !is_asi(file) {
        return Err(refused());
    }
    let relative = Path::new(folder).join(file);
    Ok((
        install.join(&relative),
        disabled_dir(install).join(&relative),
    ))
}

fn is_asi(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("asi"))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The file in `dir` named `name` in any case.
fn present(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
        .filter(|p| p.is_file())
}

fn read_small(path: &Path) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    (size <= MOST_READ)
        .then(|| std::fs::read(path).ok())
        .flatten()
}

/// ⚠ An ASI loader names the `.asi` extension it looks for in its strings; a system DLL of the same
/// name does not. Ultimate ASI Loader also names its project.
pub fn loader_kind(path: &Path) -> LoaderKind {
    let Some(bytes) = read_small(path) else {
        return LoaderKind::NotAnAsiLoader;
    };
    let has = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle))
    };
    if has(b"Ultimate-ASI-Loader") || has(b"Ultimate ASI Loader") || has(b"ThirteenAG") {
        LoaderKind::UltimateAsiLoader
    } else if has(b".asi") || has(&utf16(".asi")) {
        LoaderKind::AsiLoader
    } else {
        LoaderKind::NotAnAsiLoader
    }
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The file version a PE's version resource states, as its four parts.
pub fn file_version(path: &Path) -> Option<[u16; 4]> {
    let bytes = std::fs::read(path).ok()?;
    version_in(&bytes)
}

/// The first `VS_FIXEDFILEINFO` in `bytes`: its signature, then a structure version of 1.0.
fn version_in(bytes: &[u8]) -> Option<[u16; 4]> {
    const SIGNATURE: [u8; 4] = 0xFEEF_04BDu32.to_le_bytes();
    const STRUCT_VERSION: [u8; 4] = 0x0001_0000u32.to_le_bytes();
    let at = bytes
        .windows(8)
        .position(|w| w[..4] == SIGNATURE && w[4..] == STRUCT_VERSION)?;
    let word = |o: usize| {
        let b = bytes.get(at + o..at + o + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (ms, ls) = (word(8)?, word(12)?);
    Some([
        (ms >> 16) as u16,
        (ms & 0xFFFF) as u16,
        (ls >> 16) as u16,
        (ls & 0xFFFF) as u16,
    ])
}

/// A version as `1.0.3889.0`.
pub fn version_text(v: [u16; 4]) -> String {
    format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_info(ms: u32, ls: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 16];
        bytes.extend(0xFEEF_04BDu32.to_le_bytes());
        bytes.extend(0x0001_0000u32.to_le_bytes());
        bytes.extend(ms.to_le_bytes());
        bytes.extend(ls.to_le_bytes());
        bytes
    }

    #[test]
    fn a_version_resource_reads_as_its_four_parts() {
        let bytes = fixed_info(1 << 16, (3889 << 16) | 2);
        assert_eq!(version_in(&bytes), Some([1, 0, 3889, 2]));
        assert_eq!(version_in(&[0u8; 64]), None);
    }

    #[test]
    fn a_plugin_is_disabled_and_enabled_through_the_journal_and_undone() {
        let dir = tempfile::tempdir().expect("scratch install");
        let root = dir.path();
        std::fs::write(root.join("a.asi"), b"plugin").expect("plugin");
        std::fs::write(root.join("dinput8.dll"), b"MZ ... loads *.asi ...").expect("loader");
        std::fs::write(root.join("version.dll"), b"MZ system").expect("other dll");

        let report = scan(root);
        assert_eq!(report.plugins.len(), 1);
        assert!(report.plugins[0].enabled);
        let kinds: Vec<_> = report
            .loaders
            .iter()
            .map(|l| (l.name.as_str(), l.kind))
            .collect();
        assert!(
            kinds.contains(&("dinput8.dll", LoaderKind::AsiLoader)),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&("version.dll", LoaderKind::NotAnAsiLoader)),
            "{kinds:?}"
        );

        let mut journal = InstallJournal::open(root).expect("journal");
        disable(&mut journal, "a.asi", "disable").expect("disable");
        assert!(!root.join("a.asi").exists());
        assert!(!scan(root).plugins[0].enabled);
        assert!(matches!(
            disable(&mut journal, "a.asi", "again"),
            Err(AsiError::AlreadyDisabled(_))
        ));
        assert!(matches!(
            enable(&mut journal, "../x.asi", "escape"),
            Err(AsiError::NotAPlugin(_))
        ));
        journal.undo_last().expect("undo");
        assert!(root.join("a.asi").is_file());
    }
}
