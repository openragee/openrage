//! `openrage-cli history`, `undo` and `asi`: the install journal of every write OpenRage made into a
//! game install, undone newest first, and the install's ASI plugins enabled, disabled, installed and
//! removed through it.
//!
//!   `history [--install DIR] [--json]`                 the journal's steps, newest last
//!   `undo [--install DIR] [--to ID]`                   undo the newest step, or every step back to ID
//!   `asi list [--install DIR] [--json]`                loaders, Script Hook V and plugins
//!   `asi enable|disable|remove <name> [--install DIR]` a plugin by its name, `x.asi` or `scripts/x.asi`
//!   `asi install <file.asi> [--install DIR]`           a copy of a plugin put in the game folder
//!
//! The install defaults to the current folder. OpenRage downloads nothing.

use std::path::PathBuf;
use std::process::ExitCode;

use or_project::asi::{self, HookFit, LoaderKind};
use or_project::install_journal::{InstallJournal, StepId};

/// The install and the other words of a command line, `--json` said or not.
struct Line {
    install: PathBuf,
    json: bool,
    to: Option<u64>,
    words: Vec<String>,
}

const USAGE: &str = "Usage:
  openrage-cli history [--install DIR] [--json]
  openrage-cli undo [--install DIR] [--to ID]
  openrage-cli asi list [--install DIR] [--json]
  openrage-cli asi enable|disable|remove <name> [--install DIR]
  openrage-cli asi install <file.asi> [--install DIR]

The install defaults to the current folder. Every change is a step of the install journal in
.openrage/journal, and `undo` puts steps back newest first. OpenRage downloads nothing.
";

fn parse(args: &[String]) -> Result<Line, String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Err(String::new());
    }
    let mut line = Line {
        install: std::env::current_dir().map_err(|e| e.to_string())?,
        json: false,
        to: None,
        words: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--install" => line.install = it.next().ok_or("--install needs a folder")?.into(),
            "--json" => line.json = true,
            "--to" => {
                let id = it.next().ok_or("--to needs a step number")?;
                line.to = Some(
                    id.parse()
                        .map_err(|_| format!("{id:?} is not a step number"))?,
                );
            }
            _ => line.words.push(arg.clone()),
        }
    }
    if !line.install.is_dir() {
        return Err(format!("{} is not a folder", line.install.display()));
    }
    Ok(line)
}

/// Parse `args` and run `verb` over them, with the usage on `--help` and the exit code of the result.
fn run(args: &[String], verb: fn(&Line) -> Result<(), String>) -> ExitCode {
    let line = match parse(args) {
        Ok(line) => line,
        Err(why) if why.is_empty() => {
            eprintln!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(why) => return crate::usage_error(&why),
    };
    match verb(&line) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("Error: {why}");
            ExitCode::FAILURE
        }
    }
}

/// `openrage-cli history`.
pub fn run_history(args: &[String]) -> ExitCode {
    run(args, history)
}

/// `openrage-cli undo`.
pub fn run_undo(args: &[String]) -> ExitCode {
    run(args, undo)
}

/// `openrage-cli asi`.
pub fn run_asi(args: &[String]) -> ExitCode {
    run(args, asi_verb)
}

fn history(line: &Line) -> Result<(), String> {
    let journal = InstallJournal::open(&line.install).map_err(|e| e.to_string())?;
    if line.json {
        let text = serde_json::to_string_pretty(journal.steps()).map_err(|e| e.to_string())?;
        println!("{text}");
        return Ok(());
    }
    if journal.steps().is_empty() {
        println!("No step is recorded for {}", line.install.display());
    }
    for step in journal.steps() {
        let undo = step
            .not_undoable()
            .map_or_else(String::new, |why| format!("  (not undoable here: {why})"));
        println!(
            "{:>4}  {}  {:<8} {}{undo}",
            step.id,
            step.when_unix,
            step.kind.word(),
            step.label
        );
        for path in &step.paths {
            println!("        {}", path.display());
        }
    }
    Ok(())
}

fn undo(line: &Line) -> Result<(), String> {
    let mut journal = InstallJournal::open(&line.install).map_err(|e| e.to_string())?;
    let undone = match line.to {
        Some(id) => journal.undo_to(StepId(id)).map_err(|e| e.to_string())?,
        None => journal
            .undo_last()
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect(),
    };
    if undone.is_empty() {
        println!("Nothing to undo");
    }
    for step in undone {
        println!("Undone {}: {}", step.id, step.label);
    }
    Ok(())
}

fn asi_verb(line: &Line) -> Result<(), String> {
    let Some((verb, rest)) = line.words.split_first() else {
        return Err("asi needs list, enable, disable, install or remove".to_owned());
    };
    if verb == "list" {
        return list(line);
    }
    let target = rest
        .first()
        .ok_or_else(|| format!("asi {verb} needs a plugin"))?;
    let mut journal = InstallJournal::open(&line.install).map_err(|e| e.to_string())?;
    let stepped = match verb.as_str() {
        "enable" => asi::enable(&mut journal, target, &format!("Enable {target}")),
        "disable" => asi::disable(&mut journal, target, &format!("Disable {target}")),
        "remove" => asi::remove(&mut journal, target, &format!("Remove {target}")),
        "install" => {
            let source = PathBuf::from(target);
            let label = format!("Install {}", source.display());
            asi::install(&mut journal, &source, &label)
        }
        other => return Err(format!("unknown asi command: {other}")),
    };
    let id = stepped.map_err(|e| e.to_string())?;
    println!("Step {id}: {verb} {target}; `openrage-cli undo` puts it back");
    Ok(())
}

fn list(line: &Line) -> Result<(), String> {
    let report = asi::scan(&line.install);
    if line.json {
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        println!("{text}");
        return Ok(());
    }
    if report.loaders.is_empty() {
        println!("ASI loader: none");
    }
    for loader in &report.loaders {
        let kind = match loader.kind {
            LoaderKind::UltimateAsiLoader => "Ultimate ASI Loader",
            LoaderKind::AsiLoader => "an ASI loader",
            LoaderKind::NotAnAsiLoader => "not an ASI loader (names no .asi)",
        };
        let name = if loader.known_name {
            ""
        } else {
            ", under a name this game is not known to load"
        };
        println!("ASI loader: {} is {kind}{name}", loader.name);
    }
    if let Some(hook) = &report.script_hook {
        let text = |v: Option<[u16; 4]>| v.map_or_else(|| "unknown".to_owned(), asi::version_text);
        let fit = match hook.fit {
            HookFit::Matches => "made for this build",
            HookFit::Older => "older than the game: it will not start",
            HookFit::Unknown => "fit unknown",
        };
        println!(
            "Script Hook V {} for game {}: {fit}",
            text(hook.version),
            text(hook.game)
        );
    }
    for plugin in &report.plugins {
        let state = if plugin.enabled {
            "enabled "
        } else {
            "disabled"
        };
        println!("{state}  {}  ({} bytes)", plugin.name, plugin.size);
    }
    Ok(())
}
