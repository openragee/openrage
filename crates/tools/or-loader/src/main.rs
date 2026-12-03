//! OpenRage Mod Loader CLI: cross-platform `check` validator and (on Windows) process launcher
//! that injects `or_loader.dll` into the host engine.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use or_loader::core::manifest::TargetContext;
use or_loader::core::order::ModStatus;
use or_loader::core::report::{LoaderReport, REPORT_FILE};
use or_loader::core::vfs::VfsIndex;

#[cfg(windows)]
mod launcher;

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let first = args.first().and_then(|s| s.to_str());
    match first {
        Some("check") => std::process::exit(run_check(&args[1..])),
        Some("help" | "--help" | "-h") => {
            print_usage();
        }
        _ => {
            #[cfg(windows)]
            {
                launcher::main();
            }
            #[cfg(not(windows))]
            {
                eprintln!("openrage-loader: runtime injection is Windows-only; use `openrage-loader check <game-dir>` on this platform.");
                print_usage();
                std::process::exit(2);
            }
        }
    }
}

fn print_usage() {
    println!(
        "OpenRage Mod Loader v{}\n\
         \n\
         Usage:\n\
         \x20 openrage-loader check <game-dir> [--title <id>] [--platform <id>] [--build <ver>] [--json] [--write-report]\n\
         \x20 openrage-loader --game <game-dir> [--engine <exe>] [ENGINE_ARGS...]   (Windows)\n\
         \n\
         Subcommands:\n\
         \x20 check   Validate mods/, resolve load order, report conflicts, and check manifests.",
        env!("CARGO_PKG_VERSION")
    );
}

fn run_check(args: &[OsString]) -> i32 {
    let mut game_dir: Option<PathBuf> = None;
    let mut title_override: Option<String> = None;
    let mut platform_override: Option<String> = None;
    let mut build_override: Option<String> = None;
    let mut json_output = false;
    let mut write_report = false;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].to_string_lossy();
        match arg.as_ref() {
            "--title" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("openrage-loader check: --title requires a value");
                    return 2;
                };
                title_override = Some(val.to_string_lossy().into_owned());
            }
            "--platform" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("openrage-loader check: --platform requires a value");
                    return 2;
                };
                platform_override = Some(val.to_string_lossy().into_owned());
            }
            "--build" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    eprintln!("openrage-loader check: --build requires a value");
                    return 2;
                };
                build_override = Some(val.to_string_lossy().into_owned());
            }
            "--json" => json_output = true,
            "--write-report" => write_report = true,
            "-h" | "--help" => {
                print_usage();
                return 0;
            }
            other if other.starts_with('-') => {
                eprintln!("openrage-loader check: unknown option {other}");
                return 2;
            }
            _ => {
                if game_dir.is_some() {
                    eprintln!("openrage-loader check: unexpected extra argument {arg}");
                    return 2;
                }
                game_dir = Some(PathBuf::from(&args[i]));
            }
        }
        i += 1;
    }

    let Some(dir) = game_dir else {
        eprintln!("openrage-loader check: missing <game-dir>");
        print_usage();
        return 2;
    };
    if !dir.is_dir() {
        eprintln!(
            "openrage-loader check: {} is not a directory",
            dir.display()
        );
        return 2;
    }

    let mut target = detect_target(&dir);
    if let Some(t) = title_override {
        target.title = t;
    }
    if let Some(p) = platform_override {
        target.platform = p;
    }
    if let Some(b) = build_override {
        target.build = Some(b);
    }

    let vfs = VfsIndex::build(&dir, &target);
    let has_invalid = vfs
        .mods
        .iter()
        .any(|m| m.status == ModStatus::InvalidManifest);
    let report = LoaderReport::from_index(&vfs, target, Vec::new());

    if write_report {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => {
                let dst = dir.join(REPORT_FILE);
                if let Err(why) = std::fs::write(&dst, text.as_bytes()) {
                    eprintln!(
                        "openrage-loader check: could not write {}: {why}",
                        dst.display()
                    );
                    return 1;
                }
            }
            Err(why) => {
                eprintln!("openrage-loader check: could not serialize report: {why}");
                return 1;
            }
        }
    }

    if json_output {
        match serde_json::to_string_pretty(&report) {
            Ok(text) => println!("{text}"),
            Err(why) => {
                eprintln!("openrage-loader check: could not serialize JSON: {why}");
                return 1;
            }
        }
    } else {
        print!("{}", report.format_human());
    }

    if has_invalid {
        1
    } else {
        0
    }
}

/// Infer the RAGE title and platform from well-known executables in `game_dir`.
fn detect_target(game_dir: &Path) -> TargetContext {
    if game_dir.join("game_scarlett_master.exe").is_file() {
        TargetContext {
            title: "gta6".to_owned(),
            platform: "xbox-series".to_owned(),
            build: None,
        }
    } else if game_dir.join("eboot.bin").is_file() {
        TargetContext {
            title: "gta6".to_owned(),
            platform: "ps5".to_owned(),
            build: None,
        }
    } else if game_dir.join("GTA5_Enhanced.exe").is_file() {
        TargetContext {
            title: "gta5-enhanced".to_owned(),
            platform: "windows".to_owned(),
            build: None,
        }
    } else if game_dir.join("GTA5.exe").is_file() {
        TargetContext {
            title: "gta5-legacy".to_owned(),
            platform: "windows".to_owned(),
            build: None,
        }
    } else if game_dir.join("RDR2.exe").is_file() {
        TargetContext {
            title: "rdr2".to_owned(),
            platform: "windows".to_owned(),
            build: None,
        }
    } else {
        TargetContext::any()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_titles_and_prefers_gta5_enhanced_over_legacy() {
        let scratch = tempfile::tempdir().expect("tempdir");
        assert_eq!(detect_target(scratch.path()), TargetContext::any());

        std::fs::write(scratch.path().join("GTA5.exe"), b"").expect("legacy");
        assert_eq!(detect_target(scratch.path()).title, "gta5-legacy");

        // An Enhanced install also ships GTA5.exe, so GTA5_Enhanced.exe must be checked first.
        std::fs::write(scratch.path().join("GTA5_Enhanced.exe"), b"").expect("enhanced");
        assert_eq!(detect_target(scratch.path()).title, "gta5-enhanced");

        let xbox = tempfile::tempdir().expect("tempdir");
        std::fs::write(xbox.path().join("game_scarlett_master.exe"), b"").expect("xbox");
        let ctx = detect_target(xbox.path());
        assert_eq!(
            (ctx.title.as_str(), ctx.platform.as_str()),
            ("gta6", "xbox-series")
        );
    }

    #[test]
    fn check_subcommand_returns_zero_on_valid_mods_and_one_on_invalid_manifest() {
        let scratch = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(scratch.path().join("mods/good/stream")).expect("dir");
        std::fs::write(
            scratch.path().join("mods/good/stream/input_icons.gfx"),
            b"GFX\x2a\x08\0\0\0",
        )
        .expect("gfx");
        let dir_arg = OsString::from(scratch.path());
        assert_eq!(run_check(std::slice::from_ref(&dir_arg)), 0);

        std::fs::create_dir_all(scratch.path().join("mods/broken")).expect("broken");
        std::fs::write(scratch.path().join("mods/broken/mod.json"), b"{bad json").expect("bad");
        assert_eq!(run_check(std::slice::from_ref(&dir_arg)), 1);
    }
}
