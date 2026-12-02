//! `script names-rank`: for every id an export still writes as a number, how many places of it use
//! it, by kind, so that the next list goes after what is used most.

// ⚠ **A text names no owner of a slot or a field.** `x.Method_8(` and `x.f_10` are counted by
// the slot and the offset alone; `--programs` counts each call of a slot by the type that
// declares it, from the code of the programs, with the export's project.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use or_io::gta6::script::cfg::Terminator;
use or_io::gta6::script::ir::{Callee, Expr, TypeKey};
use or_io::gta6::script::lift;
use or_io::gta6::script::program::Program;
use or_io::gta6::script::{Names, Project};

/// The most bases a slot's declaring type is looked for up: no hierarchy is that deep, and a ring must end.
const MAX_BASES: usize = 64;

/// What an id is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A type written `type_` and its 64-bit hash.
    Type,
    /// A native called by its hash, `_0x` and sixteen digits.
    Native,
    /// A function written `func_` and its offset, keyed by its program.
    Function,
    /// A program written `program_` and its hash.
    Program,
    /// A virtual slot written `Method_N`, by the slot alone in a text or by the type declaring it with `--programs`.
    Method,
    /// A method record whose hash of a name no list names.
    MethodRecord,
    /// A field written `f_` and its offset, by the offset alone.
    Field,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Type => "type",
            Kind::Native => "native",
            Kind::Function => "function",
            Kind::Program => "program",
            Kind::Method => "method",
            Kind::MethodRecord => "method-record",
            Kind::Field => "field",
        }
    }
}

/// The places each id is used at, and the files it is used in.
#[derive(Debug, Default)]
pub struct Ranked {
    pub uses: BTreeMap<(Kind, String), (usize, BTreeSet<u32>)>,
}

impl Ranked {
    fn add(&mut self, kind: Kind, id: String, file: u32, n: usize) {
        let held = self.uses.entry((kind, id)).or_default();
        held.0 += n;
        held.1.insert(file);
    }

    pub fn take(&mut self, other: Ranked) {
        for ((kind, id), (n, files)) in other.uses {
            let held = self.uses.entry((kind, id)).or_default();
            held.0 += n;
            held.1.extend(files);
        }
    }

    /// The rows, by kind and then by uses, most first.
    pub fn table(&self) -> String {
        let mut rows: Vec<_> = self.uses.iter().collect();
        rows.sort_by(|a, b| (a.0 .0, b.1 .0, &a.0 .1).cmp(&(b.0 .0, a.1 .0, &b.0 .1)));
        let mut out = String::from("kind\tid\tuses\tfiles\n");
        for ((kind, id), (n, files)) in rows {
            let _ = writeln!(out, "{}\t{id}\t{n}\t{}", kind.word(), files.len());
        }
        out
    }

    /// Per kind: the ids, their uses, and the share of uses the most used hundred take.
    pub fn summary(&self) -> Vec<String> {
        let mut by: BTreeMap<Kind, Vec<usize>> = BTreeMap::new();
        for ((kind, _), (n, _)) in &self.uses {
            by.entry(*kind).or_default().push(*n);
        }
        (by.into_iter())
            .map(|(kind, mut uses)| {
                uses.sort_unstable_by(|a, b| b.cmp(a));
                let all: usize = uses.iter().sum();
                let top: usize = uses.iter().take(100).sum();
                let share = if all == 0 {
                    0.0
                } else {
                    100.0 * top as f64 / all as f64
                };
                format!(
                    "{}: {} id(s), {all} use(s); the 100 used most take {top} ({share:.1}%)",
                    kind.word(),
                    uses.len()
                )
            })
            .collect()
    }
}

/// The program a file of an export is of, by its first line, and the module names its imports go by.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub program: u32,
    pub modules: HashMap<String, u32>,
}

/// Reads the header comment of an exported file: `program 0x…` and the `imports:` list, `0x…` each followed by its name where it has one.
pub fn header(text: &str) -> Option<Header> {
    let mut lines = text.lines().take_while(|l| l.starts_with("//"));
    let first = lines.next()?;
    let program = hex32(first.rsplit_once("program 0x")?.1.get(..8)?)?;
    let mut modules = HashMap::new();
    let mut imports = String::new();
    let mut within = false;
    for line in lines {
        let body = line.trim_start_matches('/');
        if let Some(rest) = body.trim_start().strip_prefix("imports:") {
            within = true;
            imports.push_str(rest);
        } else if within && body.starts_with("   ") {
            imports.push(' ');
            imports.push_str(body.trim());
        } else if within {
            break;
        }
    }
    let joined = imports.replace(", ", "\u{1}");
    for item in joined.split('\u{1}').map(str::trim) {
        let mut parts = item.splitn(2, ' ');
        let Some(hash) = parts
            .next()
            .and_then(|h| h.strip_prefix("0x"))
            .and_then(hex32)
        else {
            continue;
        };
        let name = parts
            .next()
            .map(|n| n.trim_matches(|c| c == '(' || c == ')'));
        modules.insert(format!("program_{hash:08X}"), hash);
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            modules.insert(name.to_owned(), hash);
        }
    }
    Some(Header { program, modules })
}

fn hex32(digits: &str) -> Option<u32> {
    (digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The run of upper-case hex digits at `at`, and where it ends.
fn hex_run(bytes: &[u8], at: usize) -> (usize, usize) {
    let end = (at..bytes.len())
        .find(|&i| !matches!(bytes[i], b'0'..=b'9' | b'A'..=b'F'))
        .unwrap_or(bytes.len());
    (at, end)
}

/// Counts every id one exported file writes as a number, outside its comment lines.
pub fn count_text(text: &str, ranked: &mut Ranked) {
    let Some(head) = header(text) else {
        return;
    };
    for line in text.lines() {
        let code = match line.find("//") {
            Some(at) => &line[..at],
            None => line,
        };
        count_line(code, &head, ranked);
    }
}

fn count_line(code: &str, head: &Header, ranked: &mut Ranked) {
    let bytes = code.as_bytes();
    let file = head.program;
    let mut at = 0;
    while at < bytes.len() {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let starts = before.is_none_or(|b| !word_byte(b));
        let rest = &code[at..];
        if !starts {
            at += 1;
            continue;
        }
        if rest.starts_with("type_") {
            let (from, end) = hex_run(bytes, at + 5);
            let after = bytes.get(end).copied();
            if end - from == 16 && after.is_none_or(|b| !word_byte(b)) {
                ranked.add(Kind::Type, format!("0x{}", &code[from..end]), file, 1);
                at = end;
                continue;
            }
        } else if rest.starts_with("_0x") && before != Some(b'.') {
            let (from, end) = hex_run(bytes, at + 3);
            if end - from == 16 && bytes.get(end) == Some(&b'(') {
                ranked.add(Kind::Native, format!("0x{}", &code[from..end]), file, 1);
                at = end;
                continue;
            }
        } else if rest.starts_with("func_") {
            let (from, end) = hex_run(bytes, at + 5);
            if end - from == 6 && bytes.get(end).is_none_or(|b| !word_byte(*b)) {
                let offset = &code[from..end];
                let program = match before {
                    Some(b'.') => {
                        module_before(code, at).and_then(|m| head.modules.get(m).copied())
                    }
                    _ => Some(file),
                };
                if let Some(program) = program {
                    let id = format!("0x{program:08X}:{offset}");
                    ranked.add(Kind::Function, id, file, 1);
                }
                at = end;
                continue;
            }
        } else if rest.starts_with("program_") {
            let (from, end) = hex_run(bytes, at + 8);
            if end - from == 8 && bytes.get(end).is_none_or(|b| !word_byte(*b)) {
                ranked.add(Kind::Program, format!("0x{}", &code[from..end]), file, 1);
                at = end;
                continue;
            }
        } else if let Some(number) = rest.strip_prefix("Method_") {
            let digits = number.bytes().take_while(u8::is_ascii_digit).count();
            let end = at + 7 + digits;
            if digits > 0 && bytes.get(end).is_none_or(|b| !word_byte(*b)) {
                ranked.add(
                    Kind::Method,
                    format!("slot {}", &code[at + 7..end]),
                    file,
                    1,
                );
                at = end;
                continue;
            }
        } else if rest.starts_with("f_") {
            let (from, end) = hex_run(bytes, at + 2);
            if end > from && bytes.get(end).is_none_or(|b| !word_byte(*b)) {
                ranked.add(
                    Kind::Field,
                    format!("offset 0x{}", &code[from..end]),
                    file,
                    1,
                );
                at = end;
                continue;
            }
        }
        at += 1;
    }
}

/// The module a `name.func_X` call is written under: the dotted name that ends before `at`'s dot.
fn module_before(code: &str, at: usize) -> Option<&str> {
    let head = &code[..at.checked_sub(1)?];
    let start = head
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .map_or(0, |i| i + 1);
    let module = &head[start..];
    (!module.is_empty()).then_some(module)
}

/// Counts the ids of every `.cs` file of an export folder, on `threads` threads.
pub fn count_folder(folder: &Path, threads: usize) -> Result<(Ranked, usize), String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| format!("read {}: {e}", folder.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "cs"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!(
            "{}: no exported .cs files found (expected a folder written by `script export -o`)",
            folder.display()
        ));
    }
    let next = AtomicUsize::new(0);
    let parts: Vec<Ranked> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Ranked::default();
                    while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Ok(text) = std::fs::read_to_string(file) {
                            count_text(&text, &mut mine);
                        }
                    }
                    mine
                })
            })
            .collect();
        (handles.into_iter())
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let mut all = Ranked::default();
    for part in parts {
        all.take(part);
    }
    Ok((all, files.len()))
}

/// The vtable length and the base of every type the programs state, by key.
pub struct Lines {
    pub slots: HashMap<TypeKey, (usize, Option<TypeKey>)>,
}

impl Lines {
    pub fn of(programs: &[Program], project: &Project) -> Lines {
        let mut slots = HashMap::new();
        for program in programs {
            for ty in &program.types {
                let key = TypeKey(ty.name);
                let base = project.types.get(&key).and_then(|facts| facts.base);
                slots.insert(key, (ty.vtable.len(), base));
            }
        }
        Lines { slots }
    }

    /// The type that declares slot `slot` of `ty`: the furthest base whose own vtable still holds it.
    pub fn declaring(&self, ty: TypeKey, slot: u32) -> TypeKey {
        let mut key = ty;
        for _ in 0..MAX_BASES {
            let Some((_, Some(base))) = self.slots.get(&key) else {
                break;
            };
            match self.slots.get(base) {
                Some((len, _)) if (slot as usize) < *len => key = *base,
                _ => break,
            }
        }
        key
    }
}

/// The name a list gives slot `slot` of `ty` or of a base of it, as the printer looks for one.
fn slot_named(names: &Names, project: &Project, ty: TypeKey, slot: u32) -> bool {
    let mut key = ty;
    for _ in 0..MAX_BASES {
        if names.method(key, slot).is_some() {
            return true;
        }
        match project.types.get(&key).and_then(|facts| facts.base) {
            Some(base) => key = base,
            None => return false,
        }
    }
    false
}

/// Counts each call of a slot no list names, and each reference to one, by the type that declares it; and each method record whose name no list names.
pub fn count_code(program: &Program, project: &Project, names: &Names, lines: &Lines) -> Ranked {
    let mut ranked = Ranked::default();
    let file = program.program;
    for record in &program.methods {
        if names.method_name(record.name).is_none() {
            ranked.add(
                Kind::MethodRecord,
                format!("0x{:08X}", record.name),
                file,
                1,
            );
        }
    }
    let seen = |ty: Option<TypeKey>, slot: u32, ranked: &mut Ranked| {
        let Some(ty) = ty else {
            return;
        };
        if slot_named(names, project, ty, slot) {
            return;
        }
        let declaring = lines.declaring(ty, slot);
        ranked.add(
            Kind::Method,
            format!("0x{:016X}:{slot}", declaring.0),
            file,
            1,
        );
    };
    for row in &program.functions {
        let Ok(lifted) = lift::function_in(program, project, row) else {
            continue;
        };
        let mut each = |e: &Expr| match e {
            Expr::Call {
                callee: Callee::Virtual { ty, slot, .. },
                ..
            } => seen(TypeKey::of_name(ty), *slot, &mut ranked),
            Expr::VirtualFunctionRef { ty, slot, .. } => seen(TypeKey::of(ty), *slot, &mut ranked),
            _ => {}
        };
        for block in &lifted.function.cfg.blocks {
            for stmt in &block.stmts {
                stmt.each_expr(&mut |e: &Expr| e.walk(&mut each));
            }
            match &block.term {
                Terminator::Branch { cond: e, .. }
                | Terminator::Switch { value: e, .. }
                | Terminator::Return(Some(e)) => e.walk(&mut each),
                _ => {}
            }
        }
    }
    ranked
}

#[cfg(test)]
#[path = "gta6_script_names_rank_tests.rs"]
mod tests;
