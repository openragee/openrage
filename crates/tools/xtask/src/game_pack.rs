//! `cargo xtask game-pack`: bake the pack of the game's shaders from an install, into a folder outside the tree, and say how the tests that need a pack find it.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{bail, Context, Result};

/// The variable that names the installs, `;`-separated.
const GAME_ROOT: &str = "OPENRAGE_GAME_ROOT";

/// The variable the tests that need a pack read.
const GAME_PACK: &str = "OPENRAGE_GAME_PACK";

/// The folder of a Legacy install the bake reads, which the helper also takes by default.
const FOLDER: &str = "shaders/win32_40_final";

/// The first of `roots`, `;`-separated, that is a Legacy install: it holds `common.rpf` and no Enhanced executable.
fn legacy_install(roots: &str) -> Option<PathBuf> {
    roots
        .split(';')
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .find(|root| root.join("common.rpf").is_file() && !root.join("GTA5_Enhanced.exe").is_file())
}

/// Where the pack is baked when no folder is given: the machine's temporary folder, which is in no checkout.
fn default_out() -> PathBuf {
    std::env::temp_dir().join("openrage-game-pack")
}

/// The line that sets the variable to `out` in the shell this OS runs a recipe with.
fn export_line(out: &Path) -> String {
    if cfg!(windows) {
        format!("$env:{GAME_PACK} = '{}'", out.display())
    } else {
        format!("export {GAME_PACK}='{}'", out.display())
    }
}

pub fn run(args: &[String]) -> Result<ExitCode> {
    let out = match args {
        [] => default_out(),
        [flag, out] if flag == "--out" => PathBuf::from(out),
        _ => bail!("game-pack takes `--out DIR` or nothing"),
    };
    let roots = std::env::var(GAME_ROOT)
        .with_context(|| format!("{GAME_ROOT} names no install to bake from"))?;
    let Some(install) = legacy_install(&roots) else {
        bail!("{GAME_ROOT} names no GTA V Legacy install: none of `{roots}` holds common.rpf without GTA5_Enhanced.exe");
    };
    println!(
        "game-pack: baking {FOLDER} of {} into {}",
        install.display(),
        out.display()
    );
    let status = Command::new("cargo")
        .args(["run", "--release", "-p", "or-shader-tool"])
        .args(["--features", "native-front", "--", "bake-pack"])
        .arg(&install)
        .arg("--out")
        .arg(&out)
        .args(["--folder", FOLDER])
        .status()
        .context("could not run cargo")?;
    if !status.success() {
        return Ok(crate::tiers::exit_code(status.code()));
    }
    println!(
        "\nThe tests that need a pack read it once this is set:\n\n    {}\n",
        export_line(&out)
    );
    println!("then, for the renderer's: cargo nextest run -p or-renderer --profile all --features gpu-tests --run-ignored all");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_legacy_install_of_the_list_is_baked_and_an_enhanced_one_is_passed_over() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let install = |name: &str, files: &[&str]| {
            let root = dir.path().join(name);
            std::fs::create_dir_all(&root).expect("a folder");
            for file in files {
                std::fs::write(root.join(file), b"").expect("a file");
            }
            root
        };
        let enhanced = install("enhanced", &["common.rpf", "GTA5.exe", "GTA5_Enhanced.exe"]);
        let legacy = install("legacy", &["common.rpf", "GTA5.exe"]);
        let empty = install("empty", &[]);
        let list = |roots: &[&PathBuf]| {
            (roots.iter())
                .map(|r| r.display().to_string())
                .collect::<Vec<_>>()
                .join(";")
        };
        assert_eq!(
            legacy_install(&list(&[&empty, &enhanced, &legacy])),
            Some(legacy)
        );
        assert_eq!(legacy_install(&list(&[&empty, &enhanced])), None);
        assert_eq!(legacy_install(""), None);
    }

    #[test]
    fn the_pack_is_baked_outside_the_checkout_and_the_line_names_the_variable() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .expect("the checkout");
        assert!(checkout.join("justfile").is_file());
        assert!(!default_out().starts_with(checkout));
        let line = export_line(Path::new("/somewhere/pack"));
        assert!(line.contains(GAME_PACK) && line.contains("/somewhere/pack"));
    }
}
