//! `openrage-cli script compiled`: what a decrypted GTA VI script body holds, read as a compiled program.
//!
//! ⚠ The body is the inflated plaintext an archive's content cipher yields (`rpf9 extract`), not
//! the stored entry. A native is named only from the user's own lifted listings (`--listings`, or
//! the table a run with them cached); no name is shipped. An instruction's mnemonic is the one
//! `script disasm` prints: both read the instruction set of `or_io::gta6::script::opcode`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use or_io::gta6::script::compiled::disasm;
use or_io::gta6::script::compiled::edit::{
    disasm_function, replace_function, set_native_call, Layout, Replaced,
};
use or_io::gta6::script::compiled::Compiled;
use or_io::gta6::script::compiled_write::{set_float, set_int};
use or_io::gta6::script::native_addresses::NativeAddresses;

use super::{failed, misused, note, printed};

/// An edit `--set-int`, `--set-float` or `--set-native-call` asks for: a code offset and what it takes.
#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Int(usize, i128),
    Float(usize, f32),
    /// A native by its address `0x...` or by the name the listings give it.
    Native(usize, String),
}

pub fn run(args: &[String]) -> ExitCode {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut list_natives = false;
    let mut listing = false;
    let mut listings: Option<PathBuf> = None;
    let mut edits: Vec<Edit> = Vec::new();
    let mut out: Option<PathBuf> = None;
    let mut disasm_at: Option<usize> = None;
    let mut replace_at: Option<usize> = None;
    let mut from: Option<PathBuf> = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" | "help" => return printed(USAGE, ExitCode::SUCCESS),
            "--natives" => list_natives = true,
            "--listing" => listing = true,
            "--listings" => match args.next() {
                Some(dir) => listings = Some(PathBuf::from(dir)),
                None => return misused("--listings needs a folder"),
            },
            flag @ ("--disasm-function" | "--replace-function") => {
                let Some(at) = args.next().and_then(|a| function_at(a)) else {
                    return misused(&format!(
                        "{flag} needs a function: its code offset, or func_XXXXXX"
                    ));
                };
                match flag {
                    "--disasm-function" => disasm_at = Some(at),
                    _ => replace_at = Some(at),
                }
            }
            "--from" => match args.next() {
                Some(path) => from = Some(PathBuf::from(path)),
                None => return misused("--from needs the listing file to assemble"),
            },
            "--set-native-call" => {
                let offset = args.next().and_then(|a| number(a)).map(usize::try_from);
                let (Some(Ok(offset)), Some(native)) = (offset, args.next()) else {
                    return misused(
                        "--set-native-call needs OFFSET NATIVE: the call's code offset and the native's address 0x... or name",
                    );
                };
                edits.push(Edit::Native(offset, native.clone()));
            }
            flag @ ("--set-int" | "--set-float") => {
                let Some(e) = args.next().and_then(|a| edit(flag, a)) else {
                    return misused(&format!(
                        "{flag} needs OFFSET=VALUE, the offset a listing prints"
                    ));
                };
                edits.push(e);
            }
            "--set-string" => {
                return misused(
                    "--set-string is refused: every string constant of the build's compiled programs names the same 0x28-byte object, so no string text was found to replace",
                );
            }
            "--out" => match args.next() {
                Some(path) => out = Some(PathBuf::from(path)),
                None => return misused("--out needs a new file"),
            },
            other if other.starts_with('-') => {
                note(USAGE.trim_end());
                return misused(&format!("unknown option {other}"));
            }
            other => paths.push(PathBuf::from(other)),
        }
    }
    if paths.is_empty() {
        note(USAGE.trim_end());
        return ExitCode::from(2);
    }
    let natives = match load_natives(listings.as_deref()) {
        Ok(natives) => natives,
        Err(why) => return failed(&why),
    };
    if let Some(at) = disasm_at {
        let [path] = paths.as_slice() else {
            return misused("--disasm-function takes one BODY");
        };
        let listed = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|body| {
                disasm_function(&body, at, natives.as_ref()).map_err(|e| e.to_string())
            });
        return match listed {
            Ok(text) => printed(&text, ExitCode::SUCCESS),
            Err(why) => failed(&format!("{}: {why}", path.display())),
        };
    }
    let replace = match (replace_at, from) {
        (Some(at), Some(from)) => Some((at, from)),
        (None, None) => None,
        _ => return misused("--replace-function F and --from LISTING go together"),
    };
    if !edits.is_empty() || out.is_some() || replace.is_some() {
        let some = !edits.is_empty() || replace.is_some();
        let (Some(out), [path], true) = (out, paths.as_slice(), some) else {
            return misused(
                "an edit takes one BODY, at least one --replace-function, --set-native-call, --set-int or --set-float, and --out NEW",
            );
        };
        return match write_edited(path, replace.as_ref(), &edits, natives.as_ref(), &out) {
            Ok(said) => printed(&said, ExitCode::SUCCESS),
            Err(why) => failed(&format!("{}: {why}", path.display())),
        };
    }
    // One text for the run: a reader that closes the pipe ends it with no line and no failure.
    let mut out = String::new();
    let mut code = ExitCode::SUCCESS;
    for path in &paths {
        if let Err(why) = show(&mut out, path, list_natives, listing, natives.as_ref()) {
            code = failed(&format!("{}: {why}", path.display()));
        }
    }
    printed(&out, code)
}

/// The natives the listings in `listings` declare, cached in the configuration folder; without a folder, the table cached there last.
fn load_natives(listings: Option<&Path>) -> Result<Option<NativeAddresses>, String> {
    let config = or_title::config::config_dir();
    match listings {
        Some(folder) => NativeAddresses::load(folder, config.as_deref())
            .map(Some)
            .map_err(|e| e.to_string()),
        None => Ok(config.as_deref().and_then(NativeAddresses::cached)),
    }
}

/// Writes what the body at `path` holds to `out`; what it wrote before a refusal stays.
fn show(
    out: &mut String,
    path: &Path,
    list_natives: bool,
    listing: bool,
    natives: Option<&NativeAddresses>,
) -> Result<(), String> {
    let body = std::fs::read(path).map_err(|e| e.to_string())?;
    let program = Compiled::open(&body).map_err(|e| e.to_string())?;
    let h = program.header;
    let _ = writeln!(out, "{}", path.display());
    let _ = writeln!(out, "  program hash  {:#010X}", h.hash);
    let _ = writeln!(out, "  types         {}", h.types);
    let _ = writeln!(
        out,
        "  code          {} bytes at body offset {:#X}",
        h.code_len, h.code_start
    );
    let _ = writeln!(out, "  natives       {} stated", h.natives);
    match program.facts() {
        Ok(f) => {
            let _ = writeln!(out, "  instructions  {}", f.instructions);
            let _ = writeln!(
                out,
                "  native calls  {} to {} distinct natives",
                f.native_calls, f.natives_found
            );
            if f.natives_found != h.natives as usize {
                out.push_str(
                    "  ⚠ the calls name a different count of natives than the header states\n",
                );
            }
        }
        Err(e) => {
            let _ = writeln!(out, "  decode stopped: {e}");
        }
    }
    if list_natives {
        let calls = program.natives().map_err(|e| e.to_string())?;
        for n in calls {
            let name = natives.and_then(|t| t.name_of(n.rva)).unwrap_or("");
            let line = format!(
                "  {:#08X}  native RVA {:#010X}  args {}  results {}  {name}",
                n.offset, n.rva, n.args, n.returns
            );
            let _ = writeln!(out, "{}", line.trim_end());
        }
    }
    if listing {
        let listed = disasm::listing(&program, natives).map_err(|e| e.to_string())?;
        out.push_str(&listed.text);
    }
    Ok(())
}

/// `OFFSET=VALUE` of `--set-int` or `--set-float`; an offset or integer may be `0x` hex.
fn edit(flag: &str, arg: &str) -> Option<Edit> {
    let (offset, value) = arg.split_once('=')?;
    let offset = usize::try_from(number(offset)?).ok()?;
    match flag {
        "--set-int" => Some(Edit::Int(offset, number(value)?)),
        _ => value.parse().ok().map(|v| Edit::Float(offset, v)),
    }
}

/// A decimal or `0x` hex integer, with an optional minus: from `i64::MIN` up to `u64::MAX`, never wrapped.
fn number(text: &str) -> Option<i128> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let magnitude = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => u64::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<u64>().ok()?,
    };
    let value = i128::from(magnitude);
    let value = if negative { -value } else { value };
    (value >= i128::from(i64::MIN)).then_some(value)
}

/// The code offset of a function: `0x` hex or decimal, or `func_XXXXXX` as a listing names it.
fn function_at(text: &str) -> Option<usize> {
    let offset = match text.strip_prefix("func_") {
        Some(hex) => i128::from(u64::from_str_radix(hex, 16).ok()?),
        None => number(text)?,
    };
    usize::try_from(offset).ok()
}

/// The address of a native given as `0x...`, or by the one name the table gives an address.
fn native_rva(native: &str, natives: Option<&NativeAddresses>) -> Result<u32, String> {
    if native.starts_with("0x") || native.starts_with("0X") {
        return (number(native).and_then(|n| u32::try_from(n).ok()))
            .ok_or_else(|| format!("{native} is no native address"));
    }
    let Some(table) = natives else {
        return Err(format!(
            "the native {native} is named, and no table of native names is cached: give --listings DIR or its address"
        ));
    };
    match table.addresses_named(native).as_slice() {
        [rva] => Ok(*rva),
        [] => Err(format!("no native of the listings is named {native}")),
        many => Err(format!(
            "{} natives of the listings are named {native}: give its address",
            many.len()
        )),
    }
}

/// What a replacement did, in one sentence.
fn replaced(done: &Replaced) -> String {
    let Replaced {
        at,
        laid_at,
        old_len,
        new_len,
        layout,
    } = *done;
    match layout {
        Layout::InPlace => format!(
            "The function at {at:#08X} was laid in its own place: {new_len} of its {old_len} bytes, the rest no-ops."
        ),
        Layout::Appended => format!(
            "The function at {at:#08X} ({old_len} bytes) became a jump to its replacement of {new_len} bytes at {laid_at:#08X}, after the last function; the code grew into free bytes and its length was written again."
        ),
        Layout::Moved { code_start } => format!(
            "The function at {at:#08X} ({old_len} bytes) became a jump to its replacement of {new_len} bytes at {laid_at:#08X}, after the last function; the code region was laid again at body offset {code_start:#X}, its old bytes cleared, and the code pointer and length written again."
        ),
    }
}

/// Apply a replacement, then every edit, to the body at `path` and write it to the new file `out`; what to say of it.
fn write_edited(
    path: &Path,
    replace: Option<&(usize, PathBuf)>,
    edits: &[Edit],
    natives: Option<&NativeAddresses>,
    out: &Path,
) -> Result<String, String> {
    let source = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut body = source.clone();
    let mut said = String::new();
    if let Some((at, from)) = replace {
        let text = std::fs::read_to_string(from).map_err(|e| format!("{}: {e}", from.display()))?;
        let (next, done) =
            replace_function(&body, *at, &text, natives).map_err(|e| e.to_string())?;
        body = next;
        said.push_str(&replaced(&done));
        said.push('\n');
    }
    for edit in edits {
        let done = match edit {
            Edit::Int(offset, value) => set_int(&mut body, *offset, *value),
            Edit::Float(offset, value) => set_float(&mut body, *offset, *value),
            Edit::Native(offset, native) => {
                let rva = native_rva(native, natives)?;
                set_native_call(&mut body, *offset, rva).map_err(|e| e.to_string())?;
                Ok(())
            }
        };
        done.map_err(|e| e.to_string())?;
    }
    let mut file = (std::fs::File::options().write(true).create_new(true))
        .open(out)
        .map_err(|e| format!("{}: {e} (an edit goes only to a new file)", out.display()))?;
    file.write_all(&body).map_err(|e| e.to_string())?;
    let edits = edits.len() + usize::from(replace.is_some());
    if body.len() == source.len() {
        return Ok(format!(
            "{said}Wrote {}: {edits} edits, {} bytes, the source body's length.\n{EDITED}\n",
            out.display(),
            body.len()
        ));
    }
    Ok(format!(
        "{said}Wrote {}: {edits} edits, {} bytes where the source body has {}.\n{GROWN}\n",
        out.display(),
        body.len(),
        source.len()
    ))
}

/// What an edited body is and where it can go.
const EDITED: &str = "This is an edited script body, not an archive. Put it into a patched copy \
with `rpf9 patch ARCHIVE --entry PATH --with BODY --out NEW`: a patched copy keeps every table \
byte-identical, so its table signature still matches and no check read in the game's code rejects \
it, but no run of the game was made, so whether the game runs the edited program is not known.";

/// What a body longer than its source is and where it can go.
const GROWN: &str = "This is an edited script body, not an archive, and longer than the source's. \
`rpf9 fits ARCHIVE --entry PATH --with BODY` says whether it still goes into a patched copy: \
`rpf9 patch` takes it only where the entry's chunks have room, and a patched copy keeps every table \
byte-identical, so no check read in the game's code rejects it. Otherwise only a rebuilt archive \
(`rpf9 replace`) takes it, and the game refuses a rebuilt archive at mount: its table signature no \
longer matches. The code was grown or laid where programs of the build keep theirs, but no run of \
the game was made with a grown or moved code region, so whether the game runs it is not known.";

const USAGE: &str = "\
Usage: openrage-cli script compiled [--natives] [--listing] [--listings DIR] BODY...
       openrage-cli script compiled BODY --disasm-function F [--listings DIR] > LISTING
       openrage-cli script compiled BODY [--replace-function F --from LISTING] [--set-native-call OFFSET NATIVE]
                                         [--set-int OFFSET=VALUE] [--set-float OFFSET=VALUE] ... --out NEW

Reads a decrypted GTA VI script body: its header, its instructions and its native calls.
  --natives        list every native call: code offset, native RVA, argument and result counts, name where known
  --listing        print every instruction by function: offset, opcode, mnemonic where one is established, operands
  --listings DIR   name natives from the lifted listings in DIR (cached; later runs without it use the cache)
  --disasm-function F       print the function at code offset F (or func_XXXXXX) as a listing --from reads back
  --replace-function F --from LISTING
                   assemble LISTING in place of the function F. A line's offset is its label, so a branch keeps
                   its target and a switch its cases; no longer than F, it is laid in place and padded with
                   no-ops, and the body keeps its length; longer, it is appended after the last function and F
                   becomes a jump to it, so the body grows. Applied before the other edits.
  --set-native-call OFFSET NATIVE
                   point the native call at code OFFSET at NATIVE (0x... or a name of the listings), which another
                   call of the program names with the same argument and result counts; the program's native
                   table cannot take a row, so a native it does not call is refused
  --set-int OFFSET=VALUE    set the integer the push at code OFFSET pushes; it must fit the push's immediate
  --set-float OFFSET=VALUE  set the 32-bit float a 4-byte push at code OFFSET pushes
  --out NEW        the new file an edited body goes to; a branch, or a value the push cannot hold, is refused
  An edit that keeps the body's length can go into a patched copy with rpf9 patch; a longer body only where
  rpf9 fits says the entry's chunks have room, else into a rebuilt archive, which the game refuses at mount.

This reads the code with none of the program's tables, so it lists a body `script` refuses.
`script disasm` and `script decompile` read the same file through its tables: functions, types and calls resolved.
";
