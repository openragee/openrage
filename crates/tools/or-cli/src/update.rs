//! `openrage-cli update`: the newest release, and this install's files replaced with its package.

use std::path::PathBuf;
use std::process::ExitCode;

use or_job::{Cancel, Progress};
use or_update::{
    install, install_root, is_newer, newest_release, package_for, sweep_leftovers, Manual, CURRENT,
};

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
