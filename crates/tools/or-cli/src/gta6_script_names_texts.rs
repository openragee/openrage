//! `script names-texts`: every constant of eight hex digits an export still writes as a number, by
//! how many places use it and where it stands, so that a texts list goes after the most used.

// ⚠ **Not every eight digits are a hash.** A number below 65,536 or from `0xFFFF0000` is no
// name's hash (`Names::text` refuses both), four set bits or fewer are flags, four runs of bits
// or fewer a mask, and a float the printer marks or one of four significant digits is a float's
// bits: only the rest are ranked.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The most physical lines a call that stays open is joined over.
const MAX_JOINED: usize = 40;

/// What the bits of a constant most likely are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// A name's hash, or a number no rule here tells from one: a target.
    Hash,
    /// Below 65,536: a count, an index or an enum's value.
    Small,
    /// From `0xFFFF0000`: a small negative number.
    High,
    /// Four set bits or fewer.
    Flag,
    /// Four runs of equal bits or fewer, `0x7FEFFFFF`: a mask or a limit.
    Mask,
    /// The bits of a float.
    Float,
}

impl Class {
    fn word(self) -> &'static str {
        match self {
            Class::Hash => "hash",
            Class::Small => "small",
            Class::High => "high",
            Class::Flag => "flag",
            Class::Mask => "mask",
            Class::Float => "float",
        }
    }

    /// The class of `value`, `marked` where the printer wrote the float its bits are beside it.
    pub fn of(value: u32, marked: bool) -> Class {
        if value < 0x1_0000 {
            return Class::Small;
        }
        if value >= 0xFFFF_0000 {
            return Class::High;
        }
        if value.count_ones() <= 4 {
            return Class::Flag;
        }
        let float = f32::from_bits(value);
        let size = float.abs();
        let short = (1e-4..=1e7).contains(&size)
            && format!("{float:.3e}")
                .parse::<f32>()
                .is_ok_and(|f| f == float);
        if marked || short {
            return Class::Float;
        }
        // ⚠ A hash has about sixteen changes between neighbouring bits; three or fewer come by chance
        // once in 400,000 values.
        if (value ^ (value >> 1)).count_ones() - (value >> 31) <= 3 {
            return Class::Mask;
        }
        Class::Hash
    }
}

/// The uses of each constant and of each place.
#[derive(Debug, Default)]
pub struct Constants {
    /// Each constant written as a number: its class, and its uses by place.
    pub values: BTreeMap<u32, (Class, BTreeMap<String, usize>)>,
    /// Each place's uses written `Hash("..")`.
    pub texts: BTreeMap<String, usize>,
}

impl Constants {
    fn number(&mut self, value: u32, marked: bool, place: String) {
        let held = (self.values)
            .entry(value)
            .or_insert_with(|| (Class::of(value, marked), BTreeMap::new()));
        if marked {
            held.0 = Class::Float;
        }
        *held.1.entry(place).or_default() += 1;
    }

    fn text(&mut self, place: String) {
        *self.texts.entry(place).or_default() += 1;
    }

    /// Each place: the uses of its targets (class `Hash`) written as numbers, those targets, and its uses written `Hash("..")`.
    // ⚠ Counted from the classes once every use is read: a later use marked as a float takes the
    // constant out of every place an earlier use counted it in.
    pub fn places(&self) -> BTreeMap<&str, (usize, BTreeSet<u32>, usize)> {
        let mut out: BTreeMap<&str, (usize, BTreeSet<u32>, usize)> = BTreeMap::new();
        for (value, (class, places)) in &self.values {
            if *class != Class::Hash {
                continue;
            }
            for (place, n) in places {
                let at = out.entry(place.as_str()).or_default();
                at.0 += n;
                at.1.insert(*value);
            }
        }
        for (place, n) in &self.texts {
            out.entry(place.as_str()).or_default().2 += n;
        }
        out
    }

    pub fn take(&mut self, other: Constants) {
        for (value, (class, places)) in other.values {
            let held = self.values.entry(value).or_insert((class, BTreeMap::new()));
            held.0 = held.0.max(class);
            for (place, n) in places {
                *held.1.entry(place).or_default() += n;
            }
        }
        for (place, n) in other.texts {
            *self.texts.entry(place).or_default() += n;
        }
    }

    /// The targets by uses, most first: value, uses, the place used most, and the four places used most with their uses.
    pub fn table(&self) -> String {
        type Row<'a> = (usize, u32, Vec<(&'a String, &'a usize)>);
        let mut rows: Vec<Row<'_>> = (self.values.iter())
            .filter(|(_, (class, _))| *class == Class::Hash)
            .map(|(value, (_, places))| {
                let mut by: Vec<(&String, &usize)> = places.iter().collect();
                by.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                (places.values().sum(), *value, by)
            })
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut out = String::from("value\tuses\tplace\tplaces\n");
        for (uses, value, by) in rows {
            let places: Vec<String> = (by.iter().take(4))
                .map(|(place, n)| format!("{place} x{n}"))
                .collect();
            let _ = writeln!(
                out,
                "0x{value:08X}\t{uses}\t{}\t{}",
                by[0].0,
                places.join("; ")
            );
        }
        out
    }

    /// The places by the uses of their targets, most first: place, uses, targets, and uses written as a text.
    pub fn by_place(&self) -> String {
        let places = self.places();
        let mut rows: Vec<_> = (places.iter()).filter(|(_, (n, _, _))| *n > 0).collect();
        rows.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
        let mut out = String::from("place\tuses\ttargets\ttexts\n");
        for (place, (n, values, texts)) in rows {
            let _ = writeln!(out, "{place}\t{n}\t{}\t{texts}", values.len());
        }
        out
    }

    /// Per class: the constants and their uses; then the uses written as a text.
    pub fn summary(&self) -> Vec<String> {
        let mut by: BTreeMap<Class, (usize, usize)> = BTreeMap::new();
        for (class, places) in self.values.values() {
            let at = by.entry(*class).or_default();
            at.0 += 1;
            at.1 += places.values().sum::<usize>();
        }
        let mut lines: Vec<String> = (by.into_iter())
            .map(|(class, (n, uses))| format!("{}: {n} constant(s), {uses} use(s)", class.word()))
            .collect();
        let texts: usize = self.texts.values().sum();
        lines.push(format!("written as Hash(\"..\"): {texts} use(s)"));
        lines
    }
}

/// The physical lines of `text` outside its comment lines, a line joined to the next while a call it opens stays open, each with the indent of its first line.
fn logical(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut held: Option<(usize, String, i32, usize)> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if held.is_none() && trimmed.starts_with("//") {
            continue;
        }
        let depth = balance(line);
        let (indent, mut joined, mut open, mut n) = match held.take() {
            Some((indent, joined, open, n)) => (indent, joined, open, n),
            None => (line.len() - trimmed.len(), String::new(), 0, 0),
        };
        if n > 0 {
            joined.push(' ');
        }
        joined.push_str(if n > 0 { line.trim() } else { line });
        open += depth;
        n += 1;
        if open > 0 && n < MAX_JOINED {
            held = Some((indent, joined, open, n));
        } else {
            out.push((indent, joined));
        }
    }
    if let Some((indent, joined, _, _)) = held {
        out.push((indent, joined));
    }
    out
}

/// How many more parentheses `line` opens than it closes, outside its strings and its comment.
fn balance(line: &str) -> i32 {
    let mut depth = 0;
    let mut quoted = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if quoted {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => quoted = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => quoted = true,
            b'/' if bytes.get(i + 1) == Some(&b'/') => break,
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// The start of the parenthesis left of `at` that no parenthesis between closes.
fn enclosing(code: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = at;
    while i > 0 {
        i -= 1;
        match code[i] {
            b')' => depth += 1,
            b'(' if depth == 0 => return Some(i),
            b'(' => depth -= 1,
            b'"' => {
                // A string read backwards: its opening quote is the first one no backslash escapes.
                while i > 0 {
                    i -= 1;
                    if code[i] == b'"' && (i == 0 || code[i - 1] != b'\\') {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Which argument `at` is of the call whose parenthesis opens at `open`.
fn argument(code: &[u8], open: usize, at: usize) -> usize {
    let (mut depth, mut n, mut quoted) = (0i32, 0usize, false);
    let mut i = open + 1;
    while i < at {
        let b = code[i];
        if quoted {
            if b == b'\\' {
                i += 1;
            } else if b == b'"' {
                quoted = false;
            }
        } else {
            match b {
                b'"' => quoted = true,
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b',' if depth == 0 => n += 1,
                _ => {}
            }
        }
        i += 1;
    }
    n
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The dotted name that ends at `end`.
fn name_before(code: &str, end: usize) -> &str {
    let head = &code[..end];
    let start = head
        .rfind(|c: char| {
            !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '<' || c == '>')
        })
        .map_or(0, |i| i + 1);
    &head[start..]
}

/// The casts the printer writes before a number, which stand where it does.
const CASTS: [&str; 4] = ["(int)", "(uint)", "(long)", "(ulong)"];

const KEYWORDS: [&str; 10] = [
    "if",
    "while",
    "switch",
    "return",
    "for",
    "foreach",
    "unchecked",
    "checked",
    "await",
    "case",
];

/// The place of the constant at `start..end` of `code`, `subject` being the switch a case line is of.
fn place(code: &str, mut start: usize, mut end: usize, subject: Option<&str>) -> String {
    let bytes = code.as_bytes();
    let trimmed = code.trim_start();
    let labelled = trimmed.starts_with("case ") || trimmed.starts_with("goto case ");
    if labelled && code.find("case ").is_some_and(|c| c < start) {
        return format!("case of {}", subject.unwrap_or("?"));
    }
    // ⚠ `unchecked(0x89ABCDEF)`, `box<T>(..)` and a cast `(int)0x89ABCDEF` stand where the number does.
    loop {
        let head = &code[..start];
        let cast = CASTS.iter().find(|c| head.ends_with(*c));
        if let Some(cast) = cast {
            start -= cast.len();
            continue;
        }
        let wrapped = head
            .strip_suffix('(')
            .map(|h| name_before(code, h.len()))
            .filter(|w| *w == "unchecked" || w.starts_with("box<"));
        match wrapped {
            Some(w) if bytes.get(end) == Some(&b')') => {
                start -= w.len() + 1;
                end += 1;
            }
            _ => break,
        }
    }
    let before = code[..start].trim_end();
    let after = code[end..].trim_start();
    if let Some(at) = before.rfind("new ") {
        let rest = &before[at + 4..];
        let ty: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        let tail = &rest[ty.len()..];
        if !ty.is_empty() && !tail.contains('}') {
            if tail.starts_with("[]") && (before.ends_with('{') || before.ends_with(',')) {
                return format!("element {ty}[]");
            }
            if let Some(field) = before.strip_suffix('=').map(str::trim_end) {
                let member = name_before(field, field.len());
                if tail.contains('{') && !member.is_empty() && !member.contains('.') {
                    return format!("store {ty}.{member}");
                }
            }
        }
    }
    let compared = |s: &str| {
        ["==", "!=", "<=", ">=", "<", ">"]
            .iter()
            .any(|op| s.ends_with(op))
    };
    let compares = compared(before)
        || ["==", "!=", "<=", ">=", "< ", "> "]
            .iter()
            .any(|op| after.starts_with(op));
    if let Some(open) = enclosing(bytes, start) {
        let callee = name_before(code, open);
        let keyword = KEYWORDS.contains(&callee) || callee.is_empty();
        // ⚠ A branch of a choice that is the whole argument, `x ? 0x89ABCDEF : 0`, is handed as the argument is.
        let chosen = before.ends_with('?') || (before.ends_with(':') && !before.ends_with("::"));
        let whole = (before.ends_with('(') || before.ends_with(',') || chosen)
            && (after.starts_with(')')
                || after.starts_with(',')
                || (chosen && after.starts_with(':')));
        if !keyword && whole {
            let n = argument(bytes, open, start);
            let parts: Vec<&str> = callee.rsplitn(3, '.').collect();
            let short = match parts.as_slice() {
                [last, owner, ..] => format!("{owner}.{last}"),
                [last] => (*last).to_owned(),
                [] => String::new(),
            };
            return format!("argument {short} #{n}");
        }
    }
    if compares {
        return "compare".to_owned();
    }
    if after.starts_with(';') {
        if let Some(target) = before.strip_suffix('=').map(str::trim_end) {
            if !target.ends_with(['=', '!', '<', '>']) {
                let member = name_before(target, target.len());
                return match member.rsplit_once('.') {
                    Some((_, field)) => format!("store .{field}"),
                    None => "store local".to_owned(),
                };
            }
        }
        if before.trim_start() == "return" {
            return "return".to_owned();
        }
    }
    "other".to_owned()
}

/// The subject of a `switch (..)` line, its casts left out.
fn subject(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("switch (")?;
    let inner = rest.strip_suffix(')').unwrap_or(rest);
    let mut s = inner.to_owned();
    for cast in ["(int)", "(uint)", "(byte)", "(long)", "(ulong)"] {
        s = s.replace(cast, "");
    }
    Some(s)
}

/// Counts every constant of eight hex digits and every `Hash("..")` one exported file writes, outside its comment lines.
pub fn count_text(text: &str, out: &mut Constants) {
    let mut switches: Vec<(usize, String)> = Vec::new();
    for (indent, line) in logical(text) {
        let trimmed = line.trim_start();
        let opens = trimmed.starts_with('{') || trimmed.starts_with('}');
        while switches
            .last()
            .is_some_and(|(at, _)| *at > indent || (*at == indent && !opens))
        {
            switches.pop();
        }
        if let Some(s) = subject(&line) {
            switches.push((indent, s));
        }
        let of = switches.last().map(|(_, s)| s.as_str());
        let bytes = line.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            let starts = at == 0 || !word_byte(bytes[at - 1]);
            if starts && line[at..].starts_with("Hash(\"") {
                let close = line[at + 6..].find("\")").map(|c| at + 6 + c + 2);
                if let Some(end) = close {
                    out.text(place(&line, at, end, of));
                    at = end;
                    continue;
                }
            }
            if starts && line[at..].starts_with("0x") {
                let digits = bytes[at + 2..]
                    .iter()
                    .take_while(|b| b.is_ascii_hexdigit())
                    .count();
                let end = at + 2 + digits;
                let upper = line[at + 2..end].bytes().all(|b| !b.is_ascii_lowercase());
                if digits == 8 && upper && bytes.get(end).is_none_or(|b| !word_byte(*b)) {
                    let value = u32::from_str_radix(&line[at + 2..end], 16).unwrap_or(0);
                    let marked = line[end..].trim_start().starts_with("/*")
                        && line[end..]
                            .split("*/")
                            .next()
                            .is_some_and(|c| c.trim_end().ends_with('f'));
                    out.number(value, marked, place(&line, at, end, of));
                }
                at = end;
                continue;
            }
            at += 1;
        }
    }
}

/// Counts the constants of every `.cs` file of an export folder, on `threads` threads.
pub fn count_folder(folder: &Path, threads: usize) -> Result<(Constants, usize), String> {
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
    let parts: Vec<Constants> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Constants::default();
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
    let mut all = Constants::default();
    for part in parts {
        all.take(part);
    }
    Ok((all, files.len()))
}

#[cfg(test)]
#[path = "gta6_script_names_texts_tests.rs"]
mod tests;
