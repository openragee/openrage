//! `openrage-cli update`, and the editor's updater: the newest release on GitHub, the package of this
//! system, its checksum, and the files of an install replaced with the previous ones kept as `*.old`.
//!
//! ⚠ Package names are the ones `cargo xtask dist` writes: a change there is a change here.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use or_job::{Cancel, Progress};
use sha2::{Digest, Sha256};

/// The version of this build, which every release is compared with.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// The releases of the project, newest first, drafts left out by the API for anyone but its owners.
const RELEASES: &str = "https://api.github.com/repos/openragee/openrage/releases?per_page=30";

/// The file beside the downloads that lists the `*.old` files the next start deletes.
const LEFTOVERS: &str = "leftovers.txt";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("{url}: {why}")]
    Network { url: String, why: String },
    #[error("the list of releases does not read: {0}")]
    Answer(String),
    #[error("the release has no package for this system ({os} {arch})")]
    NoPackage { os: String, arch: String },
    #[error("the release has no checksum for {0}")]
    NoChecksum(String),
    #[error("the checksum file of {name} does not read as one")]
    ChecksumFile { name: String },
    #[error("{name} does not match its checksum: refused, nothing was replaced")]
    Checksum { name: String },
    #[error("{0} did not unpack")]
    Unpack(String),
    #[error("stopped before anything was replaced")]
    Stopped,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// One file of a release.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// A published release, as this updater uses it.
#[derive(Debug, Clone)]
pub struct Release {
    pub tag: String,
    pub version: semver::Version,
    /// The release's page, with its notes.
    pub notes_url: String,
    pub assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Listed {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// Why an install is updated by hand, from the release page, and never replaced in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manual {
    /// A `.dmg` install: the app bundle is the user's to replace.
    MacOs,
    /// A `.deb` or another system package, which its package manager owns.
    SystemPackage,
    /// A build from source, under a cargo target folder.
    DevBuild,
    /// The executable is not where a package puts it.
    Layout,
    /// The install folder cannot be written.
    NotWritable,
    /// The release has no package for this system.
    NoPackage,
}

impl Manual {
    pub fn why(self) -> &'static str {
        match self {
            Self::MacOs => "a macOS install is replaced from the release's .dmg",
            Self::SystemPackage => "a system package is updated by its package manager",
            Self::DevBuild => "a build from source is updated by building it again",
            Self::Layout => "this executable is not where a release package puts it",
            Self::NotWritable => "the install folder cannot be written",
            Self::NoPackage => "the release has no package this updater installs for this system",
        }
    }
}

/// `tag` as a version, with or without its `v`.
pub fn parse_tag(tag: &str) -> Option<semver::Version> {
    semver::Version::parse(tag.trim().strip_prefix('v').unwrap_or(tag.trim())).ok()
}

/// Whether `version` comes after `current`; never when `current` is no version.
pub fn is_newer(version: &semver::Version, current: &str) -> bool {
    parse_tag(current).is_some_and(|current| *version > current)
}

/// The newest release the API's answer `json` lists, pre-releases only when `include_pre`.
pub fn newest_of(json: &str, include_pre: bool) -> Result<Option<Release>, UpdateError> {
    let listed: Vec<Listed> =
        serde_json::from_str(json).map_err(|e| UpdateError::Answer(e.to_string()))?;
    Ok(listed
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = parse_tag(&r.tag_name)?;
            if !include_pre && (r.prerelease || !version.pre.is_empty()) {
                return None;
            }
            Some(Release {
                tag: r.tag_name,
                version,
                notes_url: r.html_url,
                assets: r.assets,
            })
        })
        .max_by(|a, b| a.version.cmp(&b.version)))
}

/// The package `cargo xtask dist` makes for `os` and `arch`, and its `.sha256`; none for a system it makes no archive for.
pub fn package_for<'a>(
    assets: &'a [Asset],
    os: &str,
    arch: &str,
) -> Option<(&'a Asset, Option<&'a Asset>)> {
    let suffix = match (os, arch) {
        ("windows", "x86_64") => "-windows-x64.zip".to_owned(),
        ("linux", "x86_64" | "aarch64") => format!("-linux-{arch}.tar.gz"),
        _ => return None,
    };
    // ⚠ `openrage-mod-loader-<version>-windows-x64.zip` ends the same: the version must follow `openrage-`.
    let package = assets.iter().find(|a| {
        a.name.ends_with(&suffix)
            && a.name
                .strip_prefix("openrage-")
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    })?;
    let sum_name = format!("{}.sha256", package.name);
    Some((package, assets.iter().find(|a| a.name == sum_name)))
}

/// The SHA-256 a `.sha256` file states for `name`, lower case; refused when it names another file.
pub fn parse_sha256(text: &str, name: &str) -> Result<String, UpdateError> {
    let mut words = text.split_whitespace();
    let sum = words.next().unwrap_or_default().to_ascii_lowercase();
    let named = words.next().map(|n| n.trim_start_matches('*'));
    let hex = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex || named.is_some_and(|n| n != name) {
        return Err(UpdateError::ChecksumFile {
            name: name.to_owned(),
        });
    }
    Ok(sum)
}

/// `Err` naming `name` when what was downloaded does not hash to what its checksum file states.
pub fn verify(name: &str, expected: &str, actual: &str) -> Result<(), UpdateError> {
    if expected.eq_ignore_ascii_case(actual) {
        Ok(())
    } else {
        Err(UpdateError::Checksum {
            name: name.to_owned(),
        })
    }
}

/// Whether `dir` is a cargo output folder rather than an unpacked package.
fn is_dev_build(dir: &Path) -> bool {
    let names: Vec<_> = dir.components().map(|c| c.as_os_str()).collect();
    dir.join("deps").is_dir()
        || dir.join(".fingerprint").is_dir()
        || names
            .windows(2)
            .any(|w| w[0] == "target" && (w[1] == "debug" || w[1] == "release"))
}

/// The folder a package unpacks over for the executable `exe` on `os`, or why it is updated by hand.
pub fn install_root(exe: &Path, os: &str) -> Result<PathBuf, Manual> {
    let dir = exe.parent().ok_or(Manual::Layout)?;
    if os == "macos" {
        return Err(Manual::MacOs);
    }
    if is_dev_build(dir) {
        return Err(Manual::DevBuild);
    }
    let root = match os {
        "windows" => dir.to_path_buf(),
        "linux" => {
            if dir.starts_with("/usr") || dir.starts_with("/opt") {
                return Err(Manual::SystemPackage);
            }
            if dir.file_name().is_none_or(|n| n != "bin") {
                return Err(Manual::Layout);
            }
            dir.parent().ok_or(Manual::Layout)?.to_path_buf()
        }
        _ => return Err(Manual::NoPackage),
    };
    let probe = dir.join(".openrage-update-probe");
    std::fs::write(&probe, b"").map_err(|_| Manual::NotWritable)?;
    let _ = std::fs::remove_file(&probe);
    Ok(root)
}

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!("openrage/", env!("CARGO_PKG_VERSION")))
        .timeout_global(timeout)
        .build()
        .new_agent()
}

fn network(url: &str) -> impl FnOnce(ureq::Error) -> UpdateError + '_ {
    move |e| UpdateError::Network {
        url: url.to_owned(),
        why: e.to_string(),
    }
}

/// The newest release on GitHub, pre-releases only when `include_pre`.
///
/// ⚠ Only on the user's request or their daily check: no test calls it.
pub fn newest_release(include_pre: bool) -> Result<Option<Release>, UpdateError> {
    let json = agent(Some(Duration::from_secs(30)))
        .get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(network(RELEASES))?;
    newest_of(&json, include_pre)
}

/// Write `url` to `to`, reporting bytes against `size`; the SHA-256 of what arrived.
fn download(
    url: &str,
    to: &Path,
    size: u64,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<String, UpdateError> {
    let mut response = agent(None).get(url).call().map_err(network(url))?;
    let mut reader = response.body_mut().as_reader();
    let mut file = std::fs::File::create(to)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        if cancel.is_set() {
            return Err(UpdateError::Stopped);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        done += n as u64;
        progress.reached(done, size.max(done));
    }
    file.flush()?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn unpack(archive: &Path, into: &Path) -> Result<(), UpdateError> {
    let name = archive.display().to_string();
    #[cfg(windows)]
    {
        let file = std::fs::File::open(archive)?;
        zip::ZipArchive::new(file)
            .and_then(|mut zip| zip.extract(into))
            .map_err(|e| UpdateError::Unpack(format!("{name}: {e}")))
    }
    #[cfg(not(windows))]
    {
        let status = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(archive)
            .arg("-C")
            .arg(into)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(UpdateError::Unpack(format!("{name}: tar {status}")))
        }
    }
}

/// Every file under `from`, each with where it goes under `to`.
fn pairs(from: &Path, to: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            pairs(&entry.path(), &dest, out)?;
        } else {
            out.push((entry.path(), dest));
        }
    }
    Ok(())
}

fn old_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".old");
    PathBuf::from(name)
}

/// Put each source over its destination, the file that was there renamed to `*.old`; on a failure every file is put back. The `*.old` files made.
///
/// ⚠ Renamed, never deleted: a running executable can be renamed on Windows but not overwritten,
/// and the previous version stays whole until the next start removes it.
pub fn replace_files(pairs: &[(PathBuf, PathBuf)]) -> std::io::Result<Vec<PathBuf>> {
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (from, to) in pairs {
        match place(from, to) {
            Ok(old) => done.push((to.clone(), old)),
            Err(e) => {
                for (to, old) in done.iter().rev() {
                    let _ = std::fs::remove_file(to);
                    if let Some(old) = old {
                        let _ = std::fs::rename(old, to);
                    }
                }
                return Err(e);
            }
        }
    }
    Ok(done.into_iter().filter_map(|(_, old)| old).collect())
}

fn place(from: &Path, to: &Path) -> std::io::Result<Option<PathBuf>> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let old = if to.exists() {
        let old = old_name(to);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(to, &old)?;
        Some(old)
    } else {
        None
    };
    // ⚠ Copied, not renamed: the downloads folder can be on another drive than the install.
    if let Err(e) = std::fs::copy(from, to) {
        if let Some(old) = &old {
            let _ = std::fs::rename(old, to);
        }
        return Err(e);
    }
    Ok(old)
}

/// Delete the `*.old` files an earlier update left, as listed in `updates_dir`; one still in use stays listed.
pub fn sweep_leftovers(updates_dir: &Path) {
    let list = updates_dir.join(LEFTOVERS);
    let Ok(text) = std::fs::read_to_string(&list) else {
        return;
    };
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty())
        .filter(|line| {
            let path = Path::new(line);
            let _ = std::fs::remove_file(path);
            path.exists()
        })
        .collect();
    let written = if kept.is_empty() {
        std::fs::remove_file(&list)
    } else {
        std::fs::write(&list, kept.join("\n"))
    };
    if let Err(e) = written {
        tracing::warn!(path = %list.display(), error = %e, "the list of old files was not updated");
    }
}

/// Download this system's package of `release` into `updates_dir`, check it, and unpack it over `root`.
///
/// ⚠ Nothing under `root` changes until the package has arrived whole and matched its checksum.
pub fn install(
    release: &Release,
    root: &Path,
    updates_dir: &Path,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<(), UpdateError> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let (package, sum) =
        package_for(&release.assets, os, arch).ok_or_else(|| UpdateError::NoPackage {
            os: os.to_owned(),
            arch: arch.to_owned(),
        })?;
    let sum = sum.ok_or_else(|| UpdateError::NoChecksum(package.name.clone()))?;
    let staging = updates_dir.join("download");
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    std::fs::create_dir_all(&staging)?;

    let url = &sum.browser_download_url;
    let text = agent(Some(Duration::from_secs(30)))
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(network(url))?;
    let expected = parse_sha256(&text, &package.name)?;
    progress.now_on(package.name.clone());
    let archive = staging.join(&package.name);
    let actual = download(
        &package.browser_download_url,
        &archive,
        package.size,
        cancel,
        progress,
    )?;
    verify(&package.name, &expected, &actual)?;

    let unpacked = staging.join("unpacked");
    std::fs::create_dir_all(&unpacked)?;
    unpack(&archive, &unpacked)?;
    let folder = std::fs::read_dir(&unpacked)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .ok_or_else(|| UpdateError::Unpack(package.name.clone()))?;
    if cancel.is_set() {
        return Err(UpdateError::Stopped);
    }

    let mut moves = Vec::new();
    if os == "linux" {
        // As the package's `install.sh` copies it: `bin/` and `share/`, never its licences into the prefix.
        for part in ["bin", "share"] {
            if folder.join(part).is_dir() {
                pairs(&folder.join(part), &root.join(part), &mut moves)?;
            }
        }
    } else {
        pairs(&folder, root, &mut moves)?;
    }
    let olds = replace_files(&moves)?;
    let list = updates_dir.join(LEFTOVERS);
    let mut listed = std::fs::read_to_string(&list).unwrap_or_default();
    for old in &olds {
        listed.push_str(&old.to_string_lossy());
        listed.push('\n');
    }
    std::fs::write(&list, listed)?;
    if let Err(e) = std::fs::remove_dir_all(&staging) {
        tracing::warn!(path = %staging.display(), error = %e, "the downloaded package was not removed");
    }
    Ok(())
}

/// Where the downloads and the list of old files live.
fn updates_dir() -> Option<PathBuf> {
    or_title::config::config_dir().map(|dir| dir.join("updates"))
}

pub fn run(args: &[String]) -> ExitCode {
    let (mut check, mut pre) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--check" => check = true,
            "--pre" => pre = true,
            "-h" | "--help" => {
                eprintln!("Usage: openrage-cli update [--check] [--pre]");
                eprintln!("  --check  say whether a newer release exists, and its package, and change nothing");
                eprintln!("  --pre    count pre-releases too");
                return ExitCode::SUCCESS;
            }
            other => return super::usage_error(&format!("update: unknown argument `{other}`")),
        }
    }
    let Some(dir) = updates_dir() else {
        eprintln!("Error: no configuration directory; set OPENRAGE_CONFIG_DIR");
        return ExitCode::from(1);
    };
    sweep_leftovers(&dir);
    let release = match newest_release(pre) {
        Ok(Some(release)) => release,
        Ok(None) => {
            println!("Current: {CURRENT}\nNo release is published.");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("Error: {e}");
            return ExitCode::from(1);
        }
    };
    println!("Current: {CURRENT}");
    println!("Latest:  {} ({})", release.tag, release.notes_url);
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    match package_for(&release.assets, os, arch) {
        Some((package, _)) => println!("Package: {}", package.name),
        None => println!("Package: none for {os} {arch}"),
    }
    if !is_newer(&release.version, CURRENT) {
        println!("Up to date.");
        return ExitCode::SUCCESS;
    }
    if check {
        return ExitCode::SUCCESS;
    }
    let root = std::env::current_exe()
        .map_err(|_| Manual::Layout)
        .and_then(|exe| install_root(&exe, os));
    let root = match root {
        Ok(root) => root,
        Err(manual) => {
            eprintln!(
                "Not updated: {}. Get it from {}",
                manual.why(),
                release.notes_url
            );
            return ExitCode::from(1);
        }
    };
    eprintln!("Downloading and installing into {}…", root.display());
    match install(&release, &root, &dir, &Cancel::new(), &Progress::new()) {
        Ok(()) => {
            println!(
                "Installed OpenRage {}. The previous files are kept as *.old until the next update or editor start.",
                release.version
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> Asset {
        Asset {
            name: name.to_owned(),
            browser_download_url: format!("https://example.invalid/{name}"),
            size: 1,
        }
    }

    #[test]
    fn versions_order_as_semver_with_or_without_a_v() {
        let v = |t: &str| parse_tag(t).expect(t);
        assert!(is_newer(&v("v0.3.0"), "0.2.0"));
        assert!(!is_newer(&v("0.2.0"), "0.2.0"));
        assert!(
            !is_newer(&v("v0.3.0-beta.1"), "0.3.0"),
            "a pre-release comes before its release"
        );
        assert!(is_newer(&v("0.3.0-beta.2"), "0.3.0-beta.1"));
        assert!(is_newer(&v("0.3.0-beta"), "0.3.0-alpha"));
        assert!(
            is_newer(&v("0.10.0"), "0.9.9"),
            "compared as numbers, not text"
        );
        assert!(!is_newer(&v("9.0.0"), "not a version"));
    }

    #[test]
    fn the_newest_release_skips_drafts_and_pre_releases_unless_asked() {
        let json = r#"[
            {"tag_name":"v0.4.0-beta.1","html_url":"b","prerelease":true,"assets":[]},
            {"tag_name":"v0.5.0","html_url":"d","draft":true,"assets":[]},
            {"tag_name":"v0.3.0","html_url":"r","assets":[]},
            {"tag_name":"nightly","html_url":"n","assets":[]}
        ]"#;
        let stable = newest_of(json, false).expect("reads").expect("one");
        assert_eq!(stable.tag, "v0.3.0");
        let pre = newest_of(json, true).expect("reads").expect("one");
        assert_eq!(pre.tag, "v0.4.0-beta.1");
        assert!(newest_of("{}", false).is_err(), "an object is no list");
    }

    #[test]
    fn the_package_of_each_system_is_chosen_by_the_names_dist_writes() {
        let assets: Vec<Asset> = [
            "openrage-mod-loader-0.3.0-windows-x64.zip",
            "openrage-mod-loader-0.3.0-windows-x64.zip.sha256",
            "openrage-0.3.0-windows-x64.zip",
            "openrage-0.3.0-windows-x64.zip.sha256",
            "openrage-0.3.0-linux-x86_64.tar.gz",
            "openrage-0.3.0-linux-x86_64.tar.gz.sha256",
            "openrage_0.3.0_amd64.deb",
            "OpenRage-0.3.0-macos.dmg",
        ]
        .map(asset)
        .to_vec();
        let (pkg, sum) = package_for(&assets, "windows", "x86_64").expect("windows");
        assert_eq!(pkg.name, "openrage-0.3.0-windows-x64.zip");
        assert_eq!(
            sum.map(|s| s.name.as_str()),
            Some("openrage-0.3.0-windows-x64.zip.sha256")
        );
        let (pkg, _) = package_for(&assets, "linux", "x86_64").expect("linux");
        assert_eq!(pkg.name, "openrage-0.3.0-linux-x86_64.tar.gz");
        assert!(
            package_for(&assets, "linux", "aarch64").is_none(),
            "no arm64 tarball listed"
        );
        assert!(
            package_for(&assets, "macos", "aarch64").is_none(),
            "a .dmg is not installed"
        );
        assert!(package_for(&assets, "windows", "aarch64").is_none());
    }

    #[test]
    fn a_checksum_file_reads_and_a_mismatch_is_refused_by_name() {
        let sum = "AB".repeat(32);
        let name = "openrage-0.3.0-windows-x64.zip";
        assert_eq!(
            parse_sha256(&format!("{sum}  {name}\n"), name).expect("reads"),
            sum.to_ascii_lowercase()
        );
        assert!(
            parse_sha256(&format!("{sum} *{name}"), name).is_ok(),
            "binary-mode star"
        );
        assert!(
            parse_sha256(&format!("{sum}  other.zip"), name).is_err(),
            "another file's"
        );
        assert!(parse_sha256("abc  x", name).is_err(), "too short");
        assert!(verify(name, &sum, &sum.to_ascii_lowercase()).is_ok());
        let refused = verify(name, &sum, &"cd".repeat(32)).expect_err("a mismatch");
        assert!(refused.to_string().contains(name), "{refused}");
    }

    #[test]
    fn a_dev_build_or_a_mac_is_updated_by_hand() {
        let scratch = tempfile::tempdir().expect("scratch");
        let dev = scratch.path().join("target").join("release");
        std::fs::create_dir_all(&dev).expect("dev");
        assert_eq!(
            install_root(&dev.join("openrage.exe"), "windows"),
            Err(Manual::DevBuild)
        );
        let custom = scratch.path().join("elsewhere").join("debug");
        std::fs::create_dir_all(custom.join("deps")).expect("custom target");
        assert_eq!(
            install_root(&custom.join("openrage.exe"), "windows"),
            Err(Manual::DevBuild)
        );
        let unpacked = scratch.path().join("openrage-0.2.0-windows-x64");
        std::fs::create_dir_all(&unpacked).expect("package");
        assert_eq!(
            install_root(&unpacked.join("openrage.exe"), "windows"),
            Ok(unpacked.clone())
        );
        assert_eq!(
            install_root(&unpacked.join("openrage"), "macos"),
            Err(Manual::MacOs)
        );
        let bin = scratch.path().join("prefix").join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        assert_eq!(
            install_root(&bin.join("openrage"), "linux"),
            Ok(scratch.path().join("prefix"))
        );
        assert_eq!(
            install_root(&unpacked.join("openrage"), "linux"),
            Err(Manual::Layout)
        );
    }

    #[test]
    fn a_replaced_file_keeps_the_old_one_and_a_failure_puts_everything_back() {
        let scratch = tempfile::tempdir().expect("scratch");
        let (new, dest) = (scratch.path().join("new"), scratch.path().join("install"));
        std::fs::create_dir_all(&new).expect("new");
        std::fs::create_dir_all(&dest).expect("dest");
        std::fs::write(new.join("a.exe"), b"new").expect("a");
        std::fs::write(dest.join("a.exe"), b"old").expect("a");
        let olds = replace_files(&[(new.join("a.exe"), dest.join("a.exe"))]).expect("replaced");
        assert_eq!(std::fs::read(dest.join("a.exe")).expect("a"), b"new");
        assert_eq!(olds, [dest.join("a.exe.old")]);
        assert_eq!(std::fs::read(&olds[0]).expect("old"), b"old");

        std::fs::write(dest.join("b.exe"), b"old b").expect("b");
        let failed = replace_files(&[
            (new.join("a.exe"), dest.join("b.exe")),
            (new.join("missing"), dest.join("c.exe")),
        ]);
        assert!(failed.is_err());
        assert_eq!(
            std::fs::read(dest.join("b.exe")).expect("b"),
            b"old b",
            "put back"
        );
        assert!(!dest.join("c.exe").exists());
    }
}
