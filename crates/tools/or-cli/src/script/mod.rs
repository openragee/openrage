//! `openrage-cli script`: what a `.ysc` holds, and what its code does.
//!
//! ⚠ **A native is named only from a list the user supplies**, with
//! `--natives-db` or `OPENRAGE_NATIVES`, or downloaded on their request with
//! `script download-natives`. OpenRage ships none, so every output that shows
//! natives says which list named them — or that none did.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::gta5::script::disasm;
use or_io::gta5::script::natives::{NativeDb, NativeDbSet};
use or_io::gta5::script::printed::{listing, provenance, source, NATIVES_ENV};
use or_io::gta5::script::ScrProgram;
use or_title::natives::{download_natives, downloaded_natives, natives_dir};

mod compiled;
mod lifted;

mod gta6;

pub fn run(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) == Some("download-natives") {
        return download_natives_command();
    }
    if args.first().map(String::as_str) == Some("lifted") {
        return lifted::run(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("compiled") {
        return compiled::run(&args[1..]);
    }
    // A compiled GTA VI script is told from GTA V's by the command that reads it.
    if let Some(code) = gta6::run(args) {
        return code;
    }
    let (mode, rest) = match args.first().map(String::as_str) {
        Some("disasm") => (Mode::Disasm, &args[1..]),
        Some("decompile") => (Mode::Decompile, &args[1..]),
        Some("check") => (Mode::Check, &args[1..]),
        _ => (Mode::Info, args),
    };

    let mut paths: Vec<PathBuf> = Vec::new();
    let mut what = What::Summary;
    let mut lists: Vec<PathBuf> = Vec::new();
    let mut show_bytes = true;

    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" | "help" => return printed(&gta6::usage(), ExitCode::SUCCESS),
            "--natives" => what = What::Natives,
            "--strings" => what = What::Strings,
            "--statics" => what = What::Statics,
            "--no-bytes" => show_bytes = false,
            "--natives-db" => match iter.next() {
                Some(path) => lists.push(PathBuf::from(path)),
                None => return misused("--natives-db needs a path"),
            },
            other if other.starts_with('-') => {
                return misused(&format!("unknown option: {other}"));
            }
            other => paths.push(PathBuf::from(other)),
        }
    }

    // Only `check` takes more than one script.
    let one = mode == Mode::Check || paths.len() == 1;
    let Some(first) = paths.first().filter(|_| one) else {
        note(gta6::usage().trim_end());
        return ExitCode::from(2);
    };

    let names = match load_lists(lists) {
        Ok(set) => set,
        Err(e) => return failed(&e),
    };

    if mode == Mode::Check {
        return check_all(&paths);
    }

    let program = match load(first) {
        Ok(program) => program,
        Err(e) => return failed(&e),
    };
    match mode {
        Mode::Disasm => disassemble(&program, &names, show_bytes),
        Mode::Decompile => {
            let (db, sentence) = provenance(&program, &names);
            match source(&program, db.as_ref(), &sentence) {
                Ok(text) => printed(&text, ExitCode::SUCCESS),
                Err(e) => failed(&e),
            }
        }
        // `check` has returned above.
        Mode::Info | Mode::Check => {
            let text = match what {
                What::Summary => info(&program, &names),
                What::Natives => natives(&program, &names),
                What::Strings => program.strings.iter().map(|s| format!("{s}\n")).collect(),
                What::Statics => statics(&program),
            };
            printed(&text, ExitCode::SUCCESS)
        }
    }
}

/// Writes `text` to stdout; a reader that closed the pipe has what it wanted, and that is no error.
fn put(text: &str) -> std::io::Result<()> {
    put_to(&mut std::io::stdout().lock(), text)
}

/// Writes `text` to `out` and flushes it, a closed pipe counting as written.
fn put_to(out: &mut impl std::io::Write, text: &str) -> std::io::Result<()> {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(()),
        done => done,
    }
}

/// Prints `text` and gives `code`; a stdout that takes nothing for another reason than a closed pipe is a failure.
fn printed(text: &str, code: ExitCode) -> ExitCode {
    match put(text) {
        Ok(()) => code,
        Err(e) => failed(&format!("write to stdout: {e}")),
    }
}

/// Writes one line to stderr.
// ⚠ Never `eprintln!`: with both streams in one pipe a reader that left would turn the line into a panic.
fn note(line: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{line}");
}

/// Says why the command failed, and gives the exit code of a failure.
fn failed(why: &str) -> ExitCode {
    note(&format!("Error: {why}"));
    ExitCode::FAILURE
}

/// Says what is wrong with the arguments, and gives the exit code of a usage error.
fn misused(what: &str) -> ExitCode {
    note(&format!("Error: {what}"));
    ExitCode::from(2)
}

/// `text` with `lines` after its leading comment lines, which are its header.
fn after_header(text: &str, lines: &str) -> String {
    let header = text
        .split_inclusive('\n')
        .take_while(|line| line.starts_with("//"));
    let end: usize = header.map(str::len).sum();
    let (header, rest) = text.split_at(end);
    // A header that is the whole text may end on no line break.
    let gap = match header.is_empty() || header.ends_with('\n') {
        true => "",
        false => "\n",
    };
    format!("{header}{gap}{lines}{rest}")
}

/// A GTA V script's initial static values, one per line.
fn statics(program: &ScrProgram) -> String {
    let mut out = String::new();
    for (i, value) in program.statics.iter().enumerate() {
        let tag = if (i as u32) < program.parameter_count {
            " (argument)"
        } else {
            ""
        };
        let _ = writeln!(out, "[{i}] 0x{value:016X}{tag}");
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Info,
    Disasm,
    Decompile,
    Check,
}

enum What {
    Summary,
    Natives,
    Strings,
    Statics,
}

/// The GTA V script at `path`, or why it is none, with the path.
fn load(path: &Path) -> Result<ScrProgram, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    ScrProgram::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn config_root() -> Option<PathBuf> {
    or_title::config::config_dir()
}

fn download_natives_command() -> ExitCode {
    let Some(dir) = config_root().map(|root| natives_dir(&root)) else {
        return failed("no configuration directory; set OPENRAGE_CONFIG_DIR");
    };
    match download_natives(&dir) {
        Ok(files) => {
            let mut out = String::new();
            for file in &files {
                let _ = writeln!(out, "{}", file.label());
            }
            let _ = writeln!(out, "Downloaded into {}.", dir.display());
            let _ = writeln!(
                out,
                "OpenRage neither bundles nor redistributes these files, and alloc8or's \
                 lists carry no licence; they were fetched because you asked."
            );
            printed(&out, ExitCode::SUCCESS)
        }
        Err(e) => failed(&e),
    }
}

/// The lists named on the command line, or else in `OPENRAGE_NATIVES`, or else the downloaded ones.
fn load_lists(named: Vec<PathBuf>) -> Result<NativeDbSet, String> {
    let paths = if named.is_empty() {
        std::env::var_os(NATIVES_ENV)
            .map(|raw| {
                raw.to_string_lossy()
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        named
    };
    if paths.is_empty() {
        return match config_root() {
            Some(root) => downloaded_natives(&natives_dir(&root)),
            None => Ok(NativeDbSet::default()),
        };
    }
    let mut dbs = Vec::new();
    for path in paths {
        let bytes = std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        let label = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        dbs.push(NativeDb::parse(label, &bytes).map_err(|e| e.to_string())?);
    }
    Ok(NativeDbSet::new(dbs))
}

fn info(program: &ScrProgram, names: &NativeDbSet) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "name              {}", program.name);
    let _ = writeln!(out, "name hash         0x{:08X}", program.name_hash);
    let _ = writeln!(out, "globals signature 0x{:08X}", program.globals_signature);
    let _ = writeln!(
        out,
        "code              {} bytes over {} page(s)",
        program.code_length,
        ScrProgram::pages_for(program.code_length as usize)
    );
    let _ = writeln!(
        out,
        "statics           {} ({} of them arguments)",
        program.statics.len(),
        program.parameter_count
    );
    let _ = writeln!(out, "globals           {}", program.globals_count);
    let _ = writeln!(
        out,
        "natives           {} call site(s), {} distinct",
        program.natives.len(),
        program
            .native_hashes()
            .iter()
            .collect::<BTreeSet<_>>()
            .len()
    );
    let _ = writeln!(
        out,
        "strings           {} over {} byte(s)",
        program.strings.len(),
        program.strings_length
    );
    let _ = match disasm::check(program) {
        Ok((_, report)) => writeln!(
            out,
            "instructions      {} in {} function(s){}",
            report.instructions,
            report.functions,
            if report.is_clean() {
                ""
            } else {
                " — the decode disagrees with the file; run `script check`"
            }
        ),
        Err(e) => writeln!(out, "instructions      does not decode: {e}"),
    };
    let _ = writeln!(out, "\n{}", provenance(program, names).1);
    out
}

fn natives(program: &ScrProgram, names: &NativeDbSet) -> String {
    let (db, sentence) = provenance(program, names);
    let distinct: BTreeSet<u64> = program.native_hashes().into_iter().collect();
    let mut out = String::new();
    for hash in &distinct {
        let _ = match db.as_ref().and_then(|db| db.name(*hash)) {
            Some(name) => writeln!(out, "0x{hash:016X}  {name}"),
            None => writeln!(out, "0x{hash:016X}"),
        };
    }
    let _ = writeln!(
        out,
        "\n{} distinct native(s) across {} call site(s).",
        distinct.len(),
        program.natives.len()
    );
    let _ = writeln!(out, "{sentence}");
    out
}

fn disassemble(program: &ScrProgram, names: &NativeDbSet, show_bytes: bool) -> ExitCode {
    let (db, sentence) = provenance(program, names);
    match listing(program, db.as_ref(), &sentence, show_bytes) {
        Ok((text, true)) => printed(&text, ExitCode::SUCCESS),
        Ok((text, false)) => printed(&text, ExitCode::FAILURE),
        Err(e) => failed(&e),
    }
}

fn check_all(paths: &[PathBuf]) -> ExitCode {
    let mut clean = 0usize;
    for path in paths {
        let line = match checked(path) {
            Ok((line, agrees)) => {
                clean += usize::from(agrees);
                line
            }
            Err(e) => {
                note(&format!("Error: {e}"));
                continue;
            }
        };
        if let Err(e) = put(&format!("{line}\n")) {
            return failed(&format!("write to stdout: {e}"));
        }
    }
    let total = format!(
        "{clean} of {} script(s) decode and agree with their own file.\n",
        paths.len()
    );
    if clean == paths.len() {
        printed(&total, ExitCode::SUCCESS)
    } else {
        printed(&total, ExitCode::FAILURE)
    }
}

/// The line `check` prints of the GTA V script at `path`, and whether its decode agrees with its file; why the file is no script, with the path.
fn checked(path: &Path) -> Result<(String, bool), String> {
    let program = load(path)?;
    let at = path.display();
    Ok(match disasm::check(&program) {
        Err(e) => (format!("{at}: does not decode: {e}"), false),
        Ok((_, report)) if report.is_clean() => (
            format!(
                "{at}: clean — {} bytes, {} instructions, {} jump(s), {} case(s), {} call(s), \
                 {} native call(s) checked",
                report.bytes_decoded,
                report.instructions,
                report.jumps_checked,
                report.cases_checked,
                report.calls_checked,
                report.natives_checked
            ),
            true,
        ),
        Ok((_, report)) => (format!("{at}: {}", report.problems().join("; ")), false),
    })
}
