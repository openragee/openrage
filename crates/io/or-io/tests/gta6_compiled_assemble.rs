//! Every compiled script of a build assembles back from its own listing to its code's bytes, a
//! function of each listed and assembled in its place leaves the body byte-identical, and a
//! function made one no-op longer is appended, reached through a jump from its old entry, and
//! leaves a body the container reader still reads. Nothing is written: every body stays in memory.
//!
//! Install-gated and game-derived, so it needs the key snapshot and the build and skips cleanly
//! without them (a clean `just test-no-pack` passes):
//!   `OPENRAGE_GTA6_KEYS`   the key snapshot with the content section (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf`

#![cfg(feature = "gta6")]

use std::fs::File;
use std::path::{Path, PathBuf};

use or_io::container::rpf::{Gta6Mount, GtaViKeys, GTA6_SNAPSHOT_ENV};
use or_io::gta6::script::compiled::disasm::{self, asm};
use or_io::gta6::script::compiled::edit::{self, FunctionError, Layout};
use or_io::gta6::script::compiled::Compiled;
use or_io::gta6::script::program::Program;
use or_test_support::skip_install;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
const CONTENT_CIPHER_TYPE: u16 = 17;
/// The resource type a compiled script's 20-byte row states.
const SCRIPT_TYPE: u32 = 0x59;
const MAX_DEPTH: usize = 8;
/// The opcode of the 6-byte jump an appended function is reached through.
const JUMP: u16 = 0x9C;

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

fn build_archives(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push_rpfs = |dir: &Path| {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("rpf") {
                out.push(path);
            }
        }
    };
    push_rpfs(root);
    for pack in std::fs::read_dir(root.join("pack"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if pack.path().is_dir() {
            push_rpfs(&pack.path());
        }
    }
    out.sort();
    out
}

#[derive(Default)]
struct Tally {
    programs: usize,
    functions: usize,
    appended: usize,
    moved: usize,
    refused: Vec<String>,
    failures: Vec<String>,
}

/// What one body is held to; the first rule it breaks is the error.
fn check(body: &[u8], t: &mut Tally) -> Result<(), String> {
    let program = Compiled::open(body).map_err(|e| e.to_string())?;
    let h = program.header;
    let code = &body[h.code_start..h.code_start + h.code_len];
    let text = disasm::listing(&program, None)
        .map_err(|e| e.to_string())?
        .text;
    let again = asm::assemble(&text, 0, None).map_err(|e| format!("the listing: {e}"))?;
    if code.get(..again.bytes.len()) != Some(&again.bytes[..]) {
        return Err("the listing does not assemble to the code's bytes".to_owned());
    }
    let starts: Vec<usize> = edit::starts(body)
        .map_err(|e| e.to_string())?
        .into_iter()
        .collect();
    let picked = [starts.first(), starts.get(starts.len() / 2), starts.last()];
    for at in picked.into_iter().flatten().copied() {
        let listed = edit::disasm_function(body, at, None).map_err(|e| e.to_string())?;
        let (same, done) = edit::replace_function(body, at, &listed, None)
            .map_err(|e| format!("function {at:#X}: {e}"))?;
        if same != body || done.layout != Layout::InPlace {
            return Err(format!("function {at:#X} is not laid back as it was"));
        }
        t.functions += 1;
    }
    let Some(&first) = starts.first() else {
        return Ok(());
    };
    let listed = edit::disasm_function(body, first, None).map_err(|e| e.to_string())?;
    let longer = format!("{listed}nop\n");
    let (out, done) = match edit::replace_function(body, first, &longer, None) {
        Ok(done) => done,
        // A refusal by name of what cannot move is counted, not failed.
        Err(
            refused @ (FunctionError::SharedTable { .. }
            | FunctionError::TooShort { .. }
            | FunctionError::Unfillable { .. }),
        ) => {
            t.refused.push(refused.to_string());
            return Ok(());
        }
        Err(e) => return Err(format!("function {first:#X} made longer: {e}")),
    };
    match done.layout {
        Layout::InPlace => return Err("a longer function was laid in its place".to_owned()),
        Layout::Appended => t.appended += 1,
        Layout::Moved { .. } => t.moved += 1,
    }
    let program = Compiled::open(&out).map_err(|e| e.to_string())?;
    let entry = (program.instructions().flatten())
        .find(|i| i.offset == first)
        .ok_or("no instruction at the old entry")?;
    let reached = match entry.opcode {
        JUMP | 0x9D => disasm::target(&entry),
        _ => None,
    };
    if reached != Some(done.laid_at) {
        return Err(format!(
            "the old entry {first:#X} does not jump to {:#X}",
            done.laid_at
        ));
    }
    if Program::read(body).is_ok() {
        Program::read(&out).map_err(|e| format!("the longer program: {e}"))?;
    }
    if out.len() % 16 != 0 {
        return Err("the longer body is not a multiple of 16 bytes".to_owned());
    }
    Ok(())
}

fn walk(file: &mut File, mount: &Gta6Mount, keys: &GtaViKeys, depth: usize, t: &mut Tally) {
    for entry in &mount.archive.entries {
        let index = entry.index as usize;
        let script = (mount.archive.entry_extra(index))
            .and_then(|x| x.nested)
            .is_some_and(|row| {
                or_io::container::rpf::gta6_kinds::kind_code(row.resource_type) == SCRIPT_TYPE
            });
        let flagged = entry.cipher.map(|c| c.cipher_type) == Some(CONTENT_CIPHER_TYPE);
        if script && flagged {
            let read = (mount.read_entry_decrypted(&mut *file, entry, keys))
                .map_err(|e| e.to_string())
                .and_then(|body| check(&body, t));
            match read {
                Ok(()) => t.programs += 1,
                Err(e) => t.failures.push(format!("entry {index}: {e}")),
            }
            continue;
        }
        if depth < MAX_DEPTH
            && mount
                .entry_begins_archive(&mut *file, entry)
                .unwrap_or(false)
        {
            if let Ok(child) = mount.open_nested(&mut *file, entry, keys) {
                walk(file, &child, keys, depth + 1, t);
            }
        }
    }
}

#[test]
fn every_compiled_script_assembles_back_and_takes_a_longer_function() {
    let what = "GTA VI compiled scripts assembled from their listings over a build";
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} (with content keys) and {BUILD_ENV}"),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    if !keys.has_content_keys() {
        skip_install(
            what,
            format_args!("the snapshot carries no content section"),
        );
        return;
    }
    let archives = build_archives(&build);
    assert!(!archives.is_empty(), "no .rpf under {}", build.display());

    let mut t = Tally::default();
    for path in &archives {
        let mut file = File::open(path).expect("open the archive");
        let mount = Gta6Mount::open_root(&mut file, &keys)
            .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
        walk(&mut file, &mount, &keys, 0, &mut t);
    }
    println!(
        "assembled programs {}, functions laid back {}, longer functions appended {} and with the code moved {}, refused by name {}, failures {}",
        t.programs,
        t.functions,
        t.appended,
        t.moved,
        t.refused.len(),
        t.failures.len()
    );
    for refused in t.refused.iter().take(5) {
        println!("  refused: {refused}");
    }
    for failure in t.failures.iter().take(20) {
        eprintln!("  {failure}");
    }
    assert!(
        t.failures.is_empty(),
        "every compiled script must assemble back"
    );
    assert!(
        t.programs >= 700,
        "the build holds 746 compiled scripts, found {}",
        t.programs
    );
}
