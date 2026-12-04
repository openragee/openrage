//! The natives lists a user downloads: where they are kept, and the fetch made only on their request.

use std::path::{Path, PathBuf};

use or_io::gta5::script::natives::NativeDbSet;
#[cfg(feature = "download-natives")]
use or_io::gta5::script::natives::{DownloadedFile, NativeDb, DOWNLOAD_MANIFEST};

/// What `script download-natives` fetches: `(repository, branch, path, crossmap)`.
///
/// ⚠ The names are alloc8or's, keyed by each native's first hash, and the
/// crossmap carries them to the hashes version 12 scripts call; that pair
/// names the most of what retail scripts call (R63). None of it is bundled.
#[cfg(feature = "download-natives")]
const NATIVES_UPSTREAM: [(&str, &str, &str, bool); 3] = [
    (
        "alloc8or/gta5-nativedb-data",
        "master",
        "natives.json",
        false,
    ),
    (
        "alloc8or/gta5-nativedb-data",
        "master",
        "natives_gen9.json",
        false,
    ),
    ("CSY0N/GTA-V-Crossmaps", "main", "Enhanced Crossmap.h", true),
];

/// Where `script download-natives` writes, under the configuration directory the app also uses.
pub fn natives_dir(config_root: &Path) -> PathBuf {
    config_root.join("natives")
}

/// The lists a download left in `dir`, or none when nothing was downloaded.
pub fn downloaded_natives(dir: &Path) -> Result<NativeDbSet, String> {
    NativeDbSet::from_download(dir)
        .map(Option::unwrap_or_default)
        .map_err(|e| format!("the downloaded natives in {}: {e}", dir.display()))
}

/// Fetch every [`NATIVES_UPSTREAM`] file at its branch's current commit into `dir`, recording the commits.
///
/// ⚠ Only on the user's request: every caller is a command or a button the
/// user chose, and no test calls it. Nothing is written unless every file
/// arrives and reads.
#[cfg(feature = "download-natives")]
pub fn download_natives(dir: &Path) -> Result<Vec<DownloadedFile>, String> {
    let agent = ureq::Agent::config_builder()
        .user_agent(concat!("openrage/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let mut fetched = Vec::new();
    for (repo, branch, path, crossmap) in NATIVES_UPSTREAM {
        let url = format!("https://api.github.com/repos/{repo}/commits/{branch}");
        let commit = agent
            .get(&url)
            .header("Accept", "application/vnd.github.sha")
            .call()
            .and_then(|mut r| r.body_mut().read_to_string())
            .map_err(|e| format!("{url}: {e}"))?
            .trim()
            .to_owned();
        if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{url} answered `{commit}`, which is not a commit"));
        }
        let url = format!(
            "https://raw.githubusercontent.com/{repo}/{commit}/{}",
            path.replace(' ', "%20")
        );
        let bytes = agent
            .get(&url)
            .call()
            .and_then(|mut r| r.body_mut().read_to_vec())
            .map_err(|e| format!("{url}: {e}"))?;
        let file = DownloadedFile {
            file: path.rsplit('/').next().unwrap_or(path).to_owned(),
            repo: repo.to_owned(),
            path: path.to_owned(),
            commit,
            crossmap,
        };
        let reads = if crossmap {
            NativeDb::default()
                .cross_map(&file.label(), &bytes)
                .map(drop)
        } else {
            NativeDb::parse(file.label(), &bytes).map(drop)
        };
        reads.map_err(|e| format!("{url}: {e}"))?;
        fetched.push((file, bytes));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    for (file, bytes) in &fetched {
        let at = dir.join(&file.file);
        std::fs::write(&at, bytes).map_err(|e| format!("write {}: {e}", at.display()))?;
    }
    let files: Vec<DownloadedFile> = fetched.into_iter().map(|(file, _)| file).collect();
    let manifest = serde_json::to_vec_pretty(&files).map_err(|e| e.to_string())?;
    let at = dir.join(DOWNLOAD_MANIFEST);
    std::fs::write(&at, manifest).map_err(|e| format!("write {}: {e}", at.display()))?;
    Ok(files)
}
