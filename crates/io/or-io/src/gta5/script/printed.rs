//! What `script disasm` and `script decompile` print of a GTA V script, and the sentence saying which list named its natives.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::natives::{Coverage, NativeDb, NativeDbSet};
use super::{decompile, disasm, ScrProgram};

/// The variable that names the natives lists, separated by `;`, where no `--natives-db` does.
pub const NATIVES_ENV: &str = "OPENRAGE_NATIVES";

/// The list naming most of `program`'s natives, and the sentence saying which it is or why none is.
pub fn provenance(program: &ScrProgram, names: &NativeDbSet) -> (Option<NativeDb>, String) {
    let distinct = program
        .native_hashes()
        .into_iter()
        .collect::<BTreeSet<_>>()
        .len();
    if names.is_empty() {
        return (
            None,
            format!(
                "{} Supply one with --natives-db or {NATIVES_ENV}, or download one with \
                 `openrage-cli script download-natives`.",
                ScrProgram::native_names_are_unavailable()
            ),
        );
    }
    match names.best_for(program) {
        None => (
            None,
            format!(
                "No supplied natives list names any of this script's {distinct} native(s); \
                 they are shown by hash. The lists are per build, and this script's \
                 globals signature is 0x{:08X}.",
                program.globals_signature
            ),
        ),
        Some((db, Coverage { named, distinct })) => (
            Some(db.clone()),
            format!(
                "Native names from `{}`: {named} of {distinct} distinct native(s) named{}.",
                db.label(),
                if named == distinct {
                    String::new()
                } else {
                    format!("; the other {} are shown by hash", distinct - named)
                }
            ),
        ),
    }
}

/// The listing `script disasm` prints under `sentence`, and whether the decode agrees with the file.
pub fn listing(
    program: &ScrProgram,
    names: Option<&NativeDb>,
    sentence: &str,
    show_bytes: bool,
) -> Result<(String, bool), String> {
    let (instructions, report) =
        disasm::check(program).map_err(|e| format!("`{}` does not decode: {e}", program.name))?;
    let write = |out: &mut String| -> std::fmt::Result {
        writeln!(
            out,
            "; {}: {} bytes of code, {} instructions in {} function(s)",
            program.name, report.code_length, report.instructions, report.functions
        )?;
        writeln!(out, "; {sentence}")?;
        for problem in report.problems() {
            writeln!(out, "; ⚠ {problem}")?;
        }
        disasm::write_listing(out, program, &instructions, names, show_bytes)
    };
    let mut out = String::new();
    write(&mut out).map_err(|e| e.to_string())?;
    Ok((out, report.is_clean()))
}

/// The C-like source `script decompile` prints under `sentence`.
pub fn source(
    program: &ScrProgram,
    names: Option<&NativeDb>,
    sentence: &str,
) -> Result<String, String> {
    let out = decompile::decompile(program, names)
        .map_err(|e| format!("`{}` does not decode: {e}", program.name))?;
    let s = out.stats;
    let mut text = String::new();
    let _ = writeln!(
        text,
        "// {}: decompiled from {} bytes of code, {} instructions in {} function(s), {} of them with a goto",
        program.name, program.code_length, s.instructions, s.functions, s.functions_with_goto
    );
    let _ = writeln!(text, "// {sentence}");
    if s.stack_mismatches > 0 {
        let _ = writeln!(
            text,
            "// ⚠ the stack model failed {} time(s); `__missing` marks each place",
            s.stack_mismatches
        );
    }
    text.push_str(&out.text);
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gta5::script::opcode;

    #[test]
    fn decompile_prints_the_source_under_its_provenance_sentence() {
        let code = vec![
            opcode::ENTER,
            0,
            2,
            0,
            0,
            opcode::PUSH_CONST_7,
            opcode::LEAVE,
            0,
            1,
        ];
        let program = ScrProgram {
            code_length: code.len() as u32,
            code,
            name: "main".into(),
            resource_version: 12,
            ..ScrProgram::default()
        };
        let text = source(&program, None, "no list").expect("decompiles");
        let head = format!("// main: decompiled from {} bytes", program.code_length);
        assert!(text.starts_with(&head), "{text}");
        assert!(text.contains("// no list\n"), "{text}");
        assert!(
            text.contains("var func_0()\n{\n    return 7;\n}\n"),
            "{text}"
        );
    }
}
