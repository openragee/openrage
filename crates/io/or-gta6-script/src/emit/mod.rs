//! Output: a program's unit written as one file, by the level asked.
//!
//! One file a program, named by the program's hash and never by a list, so that two runs with
//! different lists write the same names. The text depends on the unit, the names, the project
//! and the options alone: functions and members stand by offset, classes by the lowest offset of
//! their code, fields by offset, so two runs write the same bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::class::{Class, ClassKind, Field, Method, Role, Unit};
use super::ir::{Callee, Expr, Kind, Returns, TypeKey, Var};
use super::passes::classes;
use super::print::{self, Lambdas, ListingWriter, Read};
use super::project::{types, FieldFacts};
use super::tree;
use super::{Context, File, Level, Pass, Stats};

mod access;
use access::Access;

/// What is still to write of the classes and of those nested in them.
enum Work<'a> {
    /// A class `depth` levels in, and whether a blank line stands before it.
    Open(&'a Class, usize, bool),
    Close(usize),
}

/// Writes one program: a lifted listing at `Lifted`, else its free functions and then its classes as source.
pub fn unit(unit: &Unit, cx: &Context<'_>, stats: &Stats) -> Vec<File> {
    let text = match cx.options.level {
        Level::Lifted => lifted(unit),
        Level::Structured | Level::Source => source(unit, cx, stats),
    };
    let name = format!("program_{:08X}.cs", unit.program);
    vec![File { name, text }]
}

/// Every function of the unit in the order of their offsets, in a listing's own syntax.
fn lifted(unit: &Unit) -> String {
    let mut all: Vec<&tree::Function> = unit.functions.iter().map(|m| &m.function).collect();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        all.extend(class.methods.iter().map(|m| &m.function));
        open.extend(&class.nested);
    }
    all.sort_by_key(|f| f.head.at);
    let mut writer = ListingWriter::new(unit.program, &unit.imports);
    for f in all {
        writer.function(f);
    }
    writer.finish()
}

/// The header, the functions no type owns, then the classes, with one blank line between two of them.
// ⚠ In true C# the globals and the functions no type owns are the static members of a class
// named as other programs name the program, and the runtime's types go by their short names.
fn source(unit: &Unit, cx: &Context<'_>, stats: &Stats) -> String {
    let (text, wrapped) = written_source(unit, cx, stats);
    if !print::true_csharp(&cx.options) {
        return text;
    }
    let (header, body) = text.split_at(print::header_len(&text));
    let (body, mut usings) = match cx.options.on(Pass::FileClass) {
        true => {
            let mut declared: BTreeSet<String> = declared_names(unit, cx).into_values().collect();
            // ⚠ Inside the class `a.Random` of a program, `Random` is that class, as it is in `a`.
            declared.extend(program_path(unit.program, cx).split('.').map(str::to_owned));
            print::shortened(body, cx.names, &declared)
        }
        false => (body.to_owned(), Vec::new()),
    };
    let body = match cx.options.on(Pass::HeadLay) {
        true => print::heads_relaid(&body),
        false => body,
    };
    let body = match cx.options.on(Pass::Modifiers) {
        true => unsafe_where_pointed(&body),
        false => body,
    };
    // The classes call the program's own functions by their names alone.
    if wrapped && !unit.classes.is_empty() {
        usings.push(format!("static {}", program_path(unit.program, cx)));
    }
    if usings.is_empty() {
        return format!("{header}{body}");
    }
    let lines: String = usings
        .iter()
        .map(|using| format!("using {using};\n"))
        .collect();
    format!("{header}\n{lines}{body}")
}

/// `text`, a file, with `unsafe` on declarations that use a pointer: a pointer's type, `*p`, `&x`, `p->f`, or a name the file declares a member of a pointer's type.
///
/// Types that contain no `async` method or `await` receive `unsafe` on the type header itself.
/// Types that contain an `async` method or `await` (directly or in a nested type) omit `unsafe` on
/// the enclosing type header — because C# refuses `await` inside an `unsafe` context (`CS4004`) —
/// and place `unsafe` individually on each pointer-using field, global, non-`async` non-iterator
/// member, and non-`async` nested type.
fn unsafe_where_pointed(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let pointers = pointer_names(&lines);
    let callables = pointer_callables(&lines);
    let mut out = String::with_capacity(text.len() + 64);
    let mut n = 0;
    while n < lines.len() {
        if let Some((kind, brace, end)) = type_block_end(&lines, n, 0) {
            emit_type_block(
                &lines[n..=end],
                0,
                kind,
                brace - n,
                &pointers,
                &callables,
                &mut out,
            );
            n = end + 1;
        } else {
            out.push_str(lines[n]);
            n += 1;
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TypeBlockKind {
    /// `static partial class` or `public static partial class` (program file class).
    FileClass,
    /// `class`, `struct`, or `interface`.
    UnsafeCapable,
    /// `enum` (never takes `unsafe`).
    Enum,
}

/// Classifies a type declaration header line (already trimmed of leading indentation).
fn type_head_kind(trimmed: &str) -> Option<TypeBlockKind> {
    if trimmed.is_empty() || trimmed.starts_with("//") {
        return None;
    }
    if trimmed.starts_with("static partial class ")
        || trimmed.starts_with("public static partial class ")
    {
        return Some(TypeBlockKind::FileClass);
    }
    let mut rest = trimmed;
    for kw in [
        "public ",
        "internal ",
        "private ",
        "protected ",
        "static ",
        "partial ",
    ] {
        if let Some(after) = rest.strip_prefix(kw) {
            rest = after;
        }
    }
    if rest.starts_with("class ") || rest.starts_with("struct ") || rest.starts_with("interface ") {
        Some(TypeBlockKind::UnsafeCapable)
    } else if rest.starts_with("enum ") {
        Some(TypeBlockKind::Enum)
    } else {
        None
    }
}

/// If `lines[start]` opens a type declaration at `depth`, returns `(kind, brace_line, close_line)`.
fn type_block_end(
    lines: &[&str],
    start: usize,
    depth: usize,
) -> Option<(TypeBlockKind, usize, usize)> {
    let pad = "    ".repeat(depth);
    let line = lines.get(start)?;
    let rest = line.strip_prefix(pad.as_str())?;
    if rest.starts_with(' ') {
        return None;
    }
    let kind = type_head_kind(rest)?;
    let mut brace = start;
    while lines[brace].trim_end().ends_with(',') && brace + 1 < lines.len() {
        brace += 1;
    }
    brace += 1;
    let open_brace = format!("{pad}{{");
    if lines.get(brace).map(|l| l.trim_end()) != Some(open_brace.as_str()) {
        return None;
    }
    let close_brace = format!("{pad}}}");
    let end = (brace + 1..lines.len()).find(|&m| lines[m].trim_end() == close_brace)?;
    Some((kind, brace, end))
}

/// Emits one type block (`block[0..=end]`) with class-level `unsafe` if it contains no `async`/`await`,
/// or per-member `unsafe` if it (or any nested type inside it) contains `async`/`await`.
fn emit_type_block(
    block: &[&str],
    depth: usize,
    kind: TypeBlockKind,
    brace: usize,
    pointers: &BTreeSet<String>,
    callables: &BTreeSet<String>,
    out: &mut String,
) {
    if kind == TypeBlockKind::Enum {
        out.push_str(&block.concat());
        return;
    }
    let uses =
        |line: &str| holds_pointer(line) || names_any(line, pointers) || names_any(line, callables);
    if !block.iter().any(|line| uses(line)) {
        out.push_str(&block.concat());
        return;
    }
    // A nested `public static partial class` (dotted program name) never takes `unsafe` on its own
    // header so `reparse::unfiled` keeps reading it unchanged; its members take `unsafe` instead.
    let nested_file_class = depth > 0 && kind == TypeBlockKind::FileClass;
    if !has_async_or_await(block) && !nested_file_class {
        let head = with_unsafe(&join_laid(&block[..brace]));
        indent(out, depth);
        out.push_str(&print::laid(&head, depth));
        out.push('\n');
        out.push_str(&block[brace..].concat());
        return;
    }
    // Contains `async`/`await`: keep the enclosing type header safe and mark individual members.
    out.push_str(&block[..=brace].concat());
    let member_depth = depth + 1;
    let member_pad = "    ".repeat(member_depth);
    let member_open = format!("{member_pad}{{");
    let member_close = format!("{member_pad}}}");
    let body_end = block.len() - 1;
    let mut i = brace + 1;
    while i < body_end {
        let trimmed = block[i].trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            out.push_str(block[i]);
            i += 1;
            continue;
        }
        if let Some((nested_kind, nested_brace, nested_end)) =
            type_block_end(&block[..body_end], i, member_depth)
        {
            emit_type_block(
                &block[i..=nested_end],
                member_depth,
                nested_kind,
                nested_brace - i,
                pointers,
                callables,
                out,
            );
            i = nested_end + 1;
            continue;
        }
        let at_member = block[i]
            .strip_prefix(member_pad.as_str())
            .is_some_and(|rest| !rest.starts_with(' '));
        if !at_member {
            out.push_str(block[i]);
            i += 1;
            continue;
        }
        let mut j = i;
        let mut handled = false;
        while j < body_end {
            if j > i && block[j].trim_end() == member_open {
                if let Some(close) =
                    (j + 1..body_end).find(|&k| block[k].trim_end() == member_close)
                {
                    let member_slice = &block[i..=close];
                    // Non-async, non-iterator methods inside a pointer-using async class may access
                    // cross-file `void*` fields/globals invisible to single-file text scanning; marking
                    // every such member `unsafe` avoids `CS0214` while keeping `async` methods `CS4004`-free.
                    if !has_async_or_await(member_slice) && !has_yield(member_slice) {
                        let head = with_unsafe(&join_laid(&block[i..j]));
                        let mut rendered = String::new();
                        indent(&mut rendered, member_depth);
                        rendered.push_str(&print::laid(&head, member_depth));
                        rendered.push('\n');
                        rendered.push_str(block[j]);
                        out.push_str(&print::heads_relaid(&rendered));
                        out.push_str(&block[j + 1..=close].concat());
                    } else {
                        out.push_str(&member_slice.concat());
                    }
                    i = close + 1;
                    handled = true;
                }
                break;
            }
            let code = block[j].split(" //").next().unwrap_or(block[j]).trim_end();
            if code.ends_with(';') {
                let member_slice = &block[i..=j];
                if !has_async_or_await(member_slice)
                    && member_slice.iter().any(|l| l.contains("=>") || uses(l))
                {
                    let head = with_unsafe(&join_laid(member_slice));
                    indent(out, member_depth);
                    out.push_str(&print::laid(&head, member_depth));
                    out.push('\n');
                } else {
                    out.push_str(&member_slice.concat());
                }
                i = j + 1;
                handled = true;
                break;
            }
            j += 1;
        }
        if !handled {
            out.push_str(block[i]);
            i += 1;
        }
    }
    out.push_str(block[body_end]);
}

/// Inserts `unsafe ` into a type or member header in valid C# modifier order.
fn with_unsafe(head: &str) -> String {
    if head.starts_with("unsafe ") || head.contains(" unsafe ") {
        return head.to_owned();
    }
    for access in ["public ", "internal ", "private ", "protected "] {
        if let Some(rest) = head.strip_prefix(access) {
            return format!("{access}unsafe {rest}");
        }
    }
    if let Some(rest) = head.strip_prefix("static partial class ") {
        return format!("static unsafe partial class {rest}");
    }
    format!("unsafe {head}")
}

/// Rejoins lines previously broken by [`print::laid`] into a single string without adding spaces after `(` or `{`.
fn join_laid(lines: &[&str]) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if i > 0 && !out.ends_with('(') && !out.ends_with('{') {
            out.push(' ');
        }
        out.push_str(trimmed);
    }
    out
}

/// Whether `lines` contain an `async` modifier or an `await` expression outside comments and strings.
fn has_async_or_await(lines: &[&str]) -> bool {
    lines
        .iter()
        .any(|line| line_has_keyword(line, "async ") || line_has_keyword(line, "await "))
}

/// Whether `lines` contain a `yield return` or `yield break` statement outside comments and strings.
fn has_yield(lines: &[&str]) -> bool {
    lines
        .iter()
        .any(|line| line_has_keyword(line, "yield return") || line_has_keyword(line, "yield break"))
}

/// Whether `line` contains `phrase` as a C# keyword outside comments and string/char literals.
fn line_has_keyword(line: &str, phrase: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let needle = phrase.as_bytes();
    if needle.is_empty() || bytes.len() < needle.len() {
        return false;
    }
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(needle) {
            let before_ok =
                i == 0 || (!is_word(bytes[i - 1]) && bytes[i - 1] != b'@' && bytes[i - 1] != b'.');
            let after_idx = i + needle.len();
            let after_ok = needle.last() == Some(&b' ')
                || after_idx == bytes.len()
                || !is_word(bytes[after_idx]);
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// The names of `func_*` functions/methods declared in `lines` whose signature holds a pointer.
fn pointer_callables(lines: &[&str]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim_start();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            i += 1;
            continue;
        }
        let code = trimmed.split(" //").next().unwrap_or(trimmed).trim_end();
        if !code.contains('(') || code.ends_with(';') {
            i += 1;
            continue;
        }
        let Some((before, _)) = code.split_once('(') else {
            i += 1;
            continue;
        };
        if before.contains(['=', '.', '!']) {
            i += 1;
            continue;
        }
        let mut words = before.split_whitespace();
        let Some(name) = words.next_back() else {
            i += 1;
            continue;
        };
        // A method declaration always has at least a return type before its name.
        if words.next().is_none() || !name.starts_with("func_") {
            i += 1;
            continue;
        }
        let mut j = i;
        while lines[j].trim_end().ends_with(',') && j + 1 < lines.len() {
            j += 1;
        }
        if lines[i..=j].iter().any(|l| holds_pointer(l)) {
            names.insert(name.to_owned());
        }
        i = j + 1;
    }
    names
}

/// The names `lines` declare a member of a pointer's type: a field or a global, `void* f_8;`,
/// `static void* a, b;`, including declarations laid across multiple lines.
// ⚠ Another type's code reads such a member with no pointer in sight, and still needs an unsafe context.
fn pointer_names(lines: &[&str]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let code = line.split(" //").next().unwrap_or(line).trim_end();
        let member = line.starts_with("    ") && !line.starts_with("            ");
        if !member
            || code.contains(['(', '='])
            || !code.contains("* ")
            || (!code.ends_with(';') && !code.ends_with(','))
        {
            i += 1;
            continue;
        }
        let mut full = code.trim_start().to_owned();
        let mut ended = full.ends_with(';');
        let mut j = i;
        while !ended && j + 1 < lines.len() {
            j += 1;
            let next = lines[j].split(" //").next().unwrap_or(lines[j]).trim();
            if next.is_empty() || next.contains(['(', '=']) {
                break;
            }
            full.push(' ');
            full.push_str(next);
            ended = next.ends_with(';');
            if !ended && !next.ends_with(',') {
                break;
            }
        }
        i = if ended { j + 1 } else { i + 1 };
        if !ended {
            continue;
        }
        let Some((ty, list)) = full.rsplit_once("* ") else {
            continue;
        };
        if !ty.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '>') {
            continue;
        }
        let declared = list.trim_end_matches(';').split(',').map(str::trim);
        names.extend(declared.filter(|name| !name.is_empty()).map(str::to_owned));
    }
    names
}

/// Whether `line` names one of `names` as a whole word.
fn names_any(line: &str, names: &BTreeSet<String>) -> bool {
    let code = line.split(" //").next().unwrap_or(line);
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| !word.is_empty() && names.contains(word))
}

/// Whether a line of code writes a pointer: a pointer's type, `*p`, `&x`, `p->f`, or a pointer-returning helper call, outside a comment.
fn holds_pointer(line: &str) -> bool {
    let code = line.trim_start();
    if code.starts_with("//") {
        return false;
    }
    let code = code.split(" //").next().unwrap_or(code);
    let bytes = code.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let calls_pointer_helper = [
        "addr(",
        "byte_offset(",
        "stack_address(",
        "stack_alloc_zeroed(",
    ]
    .iter()
    .any(|helper| {
        code.match_indices(helper)
            .any(|(idx, _)| idx == 0 || !word(bytes[idx - 1]))
    });
    if calls_pointer_helper {
        return true;
    }
    (0..bytes.len()).any(|i| {
        let before = i.checked_sub(1).map(|j| bytes[j]);
        let after = bytes.get(i + 1).copied();
        match bytes[i] {
            b'-' => after == Some(b'>'),
            // `void*`: a type; `*p` and `&x`: a value gone through or the address of one.
            b'*' => {
                let typed = before.is_some_and(|b| word(b) || b == b'>' || b == b']')
                    && after.is_none_or(|b| b" ,)>[;".contains(&b));
                let through = !before.is_some_and(|b| word(b) || b == b')' || b == b']')
                    && after.is_some_and(|b| word(b) || b == b'(');
                typed || through
            }
            b'&' => before != Some(b'&') && after.is_some_and(|b| word(b) || b == b'('),
            _ => false,
        }
    })
}

/// The name other programs call the functions of `program` by: the user's for it, else its hash.
fn program_path(program: u32, cx: &Context<'_>) -> String {
    match cx.names.program(u64::from(program)) {
        Some(name) => name.to_owned(),
        None => format!("program_{program:08X}"),
    }
}

/// [`source`] before the runtime's types are shortened, and whether the program's own members are written in a class of their own.
fn written_source(unit: &Unit, cx: &Context<'_>, stats: &Stats) -> (String, bool) {
    let imports: Vec<u32> = unit.imports.iter().map(|i| i.program).collect();
    let (natives, addresses) = natives(unit);
    let read = Read {
        front: unit.front,
        natives: &natives,
        by_address: addresses.len(),
        counted: "called",
    };
    let mut out = print::header(unit.program, &imports, &read, cx, stats);
    let lambdas = in_place(unit, cx);
    let hidden = print::Hidden::of(unit, &lambdas, cx);
    let declared = declared_names(unit, cx);
    let mut free: Vec<&Method> = unit.functions.iter().collect();
    free.sort_by_key(|method| method.function.head.at);
    // ⚠ A program whose name has dots is a class in the class of each part before its last, as
    // `a.b` is `b` in `a`: the program `a` and others under it declare that class too, so each
    // is partial, and one nested is public for the code of other programs to reach.
    let path = program_path(unit.program, cx);
    let parts: Vec<&str> = path.split('.').collect();
    // ⚠ The form of old says nothing of who may reach a member, nor does true C# with `access` off.
    let access = (print::true_csharp(&cx.options) && cx.options.on(Pass::Modifiers))
        .then(|| Access::of(unit, &lambdas, cx));
    let shared = access
        .as_ref()
        .is_some_and(|access| access.globals(unit.program, cx));
    let wrap = print::true_csharp(&cx.options) && cx.options.on(Pass::FileClass);
    let globals = globals(
        unit,
        cx,
        if wrap { parts.len() } else { 0 },
        if wrap && shared { "internal " } else { "" },
        wrap,
    );
    let wrapped = wrap && !(free.is_empty() && globals.is_empty());
    let depth = match wrapped {
        true => parts.len(),
        false => 0,
    };
    if wrapped {
        out.push('\n');
        for (n, part) in parts.iter().enumerate() {
            let public = if n == 0 { "" } else { "public " };
            indent(&mut out, n);
            out.push_str(&format!("{public}static partial class {part}\n"));
            indent(&mut out, n);
            out.push_str("{\n");
        }
        out.push_str(globals.strip_prefix('\n').unwrap_or_default());
    } else {
        out.push_str(&globals);
    }
    for (n, method) in free.into_iter().enumerate() {
        if !(wrapped && n == 0 && globals.is_empty()) {
            out.push('\n');
        }
        let mut text = String::new();
        print::method_hiding(&mut text, method, None, depth, cx, &lambdas, &hidden);
        let at = method.function.head.at;
        let reached = access
            .as_ref()
            .is_some_and(|access| access.function(unit.program, at, cx));
        let words = if reached {
            "internal static "
        } else {
            "static "
        };
        match wrapped {
            true => out.push_str(&modified(&text, depth, words)),
            false => out.push_str(&text),
        }
    }
    if wrapped {
        for n in (0..depth).rev() {
            indent(&mut out, n);
            out.push_str("}\n");
        }
    }

    // Where each method of a class stands in the text, for override checks and `this.` omission.
    let mut methods_at: Vec<EmittedMethod> = Vec::new();
    // Emitted non-hidden classes in this unit, for verifying `override` signatures against bases.
    let mut emitted_classes: BTreeMap<TypeKey, EmittedClassInfo> = BTreeMap::new();
    // An explicit stack: classes nest as deep as the closures they were made for.
    let top = ordered(&unit.classes).into_iter().rev();
    let mut work: Vec<Work<'_>> = top.map(|class| Work::Open(class, 0, true)).collect();
    while let Some(item) = work.pop() {
        let (class, depth, gap) = match item {
            Work::Open(class, depth, gap) => (class, depth, gap),
            Work::Close(depth) => {
                indent(&mut out, depth);
                out.push_str("}\n");
                continue;
            }
        };
        // A closure class every member of which is written in place is no class to write.
        if hidden.hides(class.key) {
            continue;
        }
        if gap {
            out.push('\n');
        }
        let shown = types::display(cx.project, cx.names, class.key);
        let name = declared
            .get(&class.key)
            .cloned()
            .unwrap_or_else(|| shown.clone());
        // A nested class other code names is reached from outside the class it is nested in.
        let word = if depth > 0 && access.is_some() {
            "internal "
        } else {
            ""
        };
        opened(&mut out, class, (&name, &shown), depth, cx, word);
        let mut class_info = EmittedClassInfo {
            kind: class.kind,
            base: class.base,
            virtual_sigs: BTreeSet::new(),
            hiding_sigs: BTreeSet::new(),
        };
        let mut fields: Vec<&Field> = class.fields.iter().collect();
        fields.sort_by_key(|field| (field.is_static, field.offset));
        for field in &fields {
            // ⚠ A nested class's members are reached by the text of the class it is nested in,
            // where a lambda of it is written in place.
            let reached = access.as_ref().is_some_and(|access| {
                depth > 0 || field.is_static || access.field(class.key, field.offset, cx)
            });
            let word = if reached && class.kind != ClassKind::Interface {
                "internal "
            } else {
                ""
            };
            field_line(&mut out, class, field, depth + 1, cx, word);
        }
        let mut methods: Vec<&Method> = class.methods.iter().collect();
        // True C# writes constructors, then properties, then methods, each by offset; the form
        // of old by offset alone.
        let sharp = print::true_csharp(&cx.options);
        methods.sort_by_key(|method| {
            let rank = if sharp { print::member_rank(method) } else { 0 };
            (rank, method.function.head.at)
        });
        // One blank line before a member that is no field, unless it is the first thing in the class.
        let mut written = !fields.is_empty();
        // Track emitted C# signatures within this class so duplicate interface methods
        // (e.g. `CopyTo(Cell, Cell)` or `get_Current()` at two slots) qualify explicitly
        // with their interface instead of triggering `CS0111`, and indexer accessors
        // (`get_Item`/`set_Item`) never collide with `this[...]` (`CS0082`/`CS0470`).
        let mut seen_sigs: BTreeSet<MemberSig> = BTreeSet::new();
        let mut seen_explicit: BTreeSet<(TypeKey, MemberSig)> = BTreeSet::new();
        let mut emitted_indexer = false;
        let has_indexer = sharp
            && cx.options.on(Pass::Accessors)
            && class.kind != ClassKind::Interface
            && methods.iter().any(|m| {
                matches!(
                    print::indexer_part(class, m, cx),
                    print::IndexerPart::Getter(_)
                )
            });
        let implements_indexed_iface = sharp
            && cx.options.on(Pass::Accessors)
            && class.kind != ClassKind::Interface
            && class.interfaces.iter().any(|&iface| {
                let display = types::display(cx.project, cx.names, iface);
                let base = display.split('<').next().unwrap_or(&display);
                let short = base.rsplit('.').next().unwrap_or(base);
                let short = short.split('`').next().unwrap_or(short);
                matches!(
                    short,
                    "IList" | "IDictionary" | "IReadOnlyList" | "IReadOnlyDictionary"
                )
            });
        let class_body_start = out.len();
        // The public members of the class's own that are not static, each with whether it is written to.
        let mut public_sigs: Vec<(OverrideSig, bool)> = Vec::new();
        let mut bare_constructor =
            sharp && cx.options.on(Pass::Modifiers) && lacks_bare_constructor(class, &methods);
        for method in methods {
            // A lambda's body written where it is bound is no member to write again.
            let at = method.function.head.at;
            if method.role == Role::Lambda && lambdas.contains_key(&at) {
                continue;
            }
            // An indexer's setter is written with its getter.
            let part = print::indexer_part(class, method, cx);
            if matches!(part, print::IndexerPart::Setter) {
                continue;
            }
            if bare_constructor && print::member_rank(method) > CONSTRUCTOR_RANK {
                bare_constructor = false;
                emit_bare_constructor(&mut out, &name, depth + 1, &mut written);
            }
            if std::mem::replace(&mut written, true) {
                out.push('\n');
            }
            let start = out.len();
            let mut text = String::new();
            let mut explicit = crate::passes::classes::explicit_interface(class, method, cx);
            match part {
                print::IndexerPart::Getter(setter) => {
                    print::indexer(&mut text, method, setter, &name, depth + 1, cx);
                    if sharp && cx.options.on(Pass::Accessors) && class.kind != ClassKind::Interface
                    {
                        emitted_indexer = true;
                        if let Some(parsed) = parse_override_info(&text) {
                            if let OverrideSig::Indexer { ret, params } = parsed.sig {
                                seen_sigs.insert(MemberSig::Method {
                                    name: "get_Item".to_owned(),
                                    params: params.clone(),
                                });
                                if setter.is_some() {
                                    let mut set_params = params;
                                    set_params.push(ret);
                                    seen_sigs.insert(MemberSig::Method {
                                        name: "set_Item".to_owned(),
                                        params: set_params,
                                    });
                                }
                            }
                        }
                    }
                }
                _ => print::method_hiding_as(
                    &mut text,
                    method,
                    Some((class.key, name.as_str())),
                    explicit,
                    depth + 1,
                    cx,
                    &lambdas,
                    &hidden,
                ),
            }
            if sharp
                && cx.options.on(Pass::Accessors)
                && class.kind != ClassKind::Interface
                && matches!(part, print::IndexerPart::Not)
            {
                if let Some((sig, already_qualified)) = emitted_sig(&text) {
                    if let Some(iface) = explicit {
                        seen_explicit.insert((iface, sig));
                    } else if !already_qualified {
                        let can_qualify = !method.is_static
                            && !matches!(
                                print::written_role(method),
                                Role::Constructor | Role::StaticConstructor | Role::Finalizer
                            );
                        let is_indexer_accessor = matches!(
                            &sig,
                            MemberSig::Method { name, .. }
                                if matches!(name.as_str(), "get_Item" | "set_Item")
                        );
                        let reserved_indexer_accessor = is_indexer_accessor
                            && (emitted_indexer || has_indexer || implements_indexed_iface);
                        if (seen_sigs.contains(&sig) || reserved_indexer_accessor) && can_qualify {
                            let fallback = (!reserved_indexer_accessor)
                                .then(|| {
                                    fallback_explicit_interface(
                                        class,
                                        method,
                                        &sig,
                                        &seen_explicit,
                                        cx,
                                    )
                                })
                                .flatten();
                            if let Some(iface) = fallback {
                                explicit = Some(iface);
                                text.clear();
                                print::method_hiding_as(
                                    &mut text,
                                    method,
                                    Some((class.key, name.as_str())),
                                    explicit,
                                    depth + 1,
                                    cx,
                                    &lambdas,
                                    &hidden,
                                );
                                seen_explicit.insert((iface, sig));
                            } else {
                                // No valid C# explicit interface target exists (e.g. a BCL interface
                                // whose signature differs, a `get_*`/`set_*` accessor method, or an
                                // undeclared/generic interface). Disambiguate the duplicate member
                                // name by slot/offset so it triggers neither `CS0539`/`CS0538`/`CS0683`
                                // nor `CS0111`/`CS0082`/`CS0470`.
                                let disambiguated =
                                    disambiguate_member_sig(&sig, method, &seen_sigs);
                                text = rename_emitted_member(
                                    &text,
                                    &sig,
                                    disambiguated.name(),
                                    depth + 1,
                                );
                                seen_sigs.insert(disambiguated);
                            }
                        } else {
                            seen_sigs.insert(sig);
                        }
                    }
                }
            }
            let word = access.as_ref().and_then(|access| {
                let primary = member_access(
                    access,
                    class,
                    method,
                    unit,
                    cx,
                    depth > 0,
                    explicit.is_some(),
                );
                let secondary = match part {
                    print::IndexerPart::Getter(Some(setter)) => member_access(
                        access,
                        class,
                        setter,
                        unit,
                        cx,
                        depth > 0,
                        explicit.is_some(),
                    ),
                    _ => None,
                };
                match (primary, secondary) {
                    (Some("public "), _) | (_, Some("public ")) => Some("public "),
                    (Some(w), _) | (_, Some(w)) => Some(w),
                    (None, None) => None,
                }
            });
            match word {
                Some(word) => out.push_str(&modified(&text, depth + 1, word)),
                None => out.push_str(&text),
            }
            let end = out.len();
            let mut override_sig = None;
            if sharp {
                if let Some(parsed) = parse_override_info(&out[start..end]) {
                    if !parsed.is_static && !parsed.already_qualified {
                        if word == Some("public ") {
                            let set = |line: &str| line.trim_start().starts_with("set");
                            let written = out[start..end].lines().any(set);
                            public_sigs.push((parsed.sig.clone(), written));
                        }
                        match parsed.dispatch {
                            MemberDispatch::Virtual => {
                                class_info.virtual_sigs.insert(parsed.sig);
                            }
                            MemberDispatch::Override => {
                                override_sig = Some(parsed.sig);
                            }
                            MemberDispatch::Plain => {
                                class_info.hiding_sigs.insert(parsed.sig.member_key());
                            }
                        }
                    }
                }
            }
            methods_at.push(EmittedMethod {
                start,
                end,
                owner: class.key,
                depth: depth + 1,
                override_sig,
            });
        }
        if bare_constructor {
            emit_bare_constructor(&mut out, &name, depth + 1, &mut written);
        }
        if sharp && cx.options.on(Pass::Modifiers) {
            emit_synthetic_operators(
                &mut out,
                class,
                &name,
                depth + 1,
                cx,
                class_body_start,
                &mut written,
            );
        }
        if sharp
            && cx.options.on(Pass::Modifiers)
            && !matches!(class.kind, ClassKind::Interface | ClassKind::Enum)
        {
            let listed: Vec<String> = (class.interfaces.iter())
                .map(|key| types::display(cx.project, cx.names, *key))
                .filter(|shown| !declared.values().any(|name| name == shown))
                .collect();
            let stubs = runtime_interface_stubs(&listed, &out[class_body_start..], &public_sigs);
            emit_interface_stubs(&mut out, &stubs, depth + 1, &mut written);
        }
        emitted_classes.insert(class.key, class_info);
        work.push(Work::Close(depth));
        for (n, nested) in ordered(&class.nested).into_iter().enumerate().rev() {
            work.push(Work::Open(nested, depth + 1, written || n > 0));
        }
    }
    // Verify `override` signatures against same-file / BCL / struct ancestors and apply `implied-this`.
    // ⚠ With `fields` off, `this.f_0` is the receiver's own cell and no member.
    let omit_this = cx.options.on(Pass::ImpliedThis)
        && cx.options.on(Pass::Fields)
        && print::true_csharp(&cx.options);
    let statics = omit_this.then(|| print::statics_of(&out));
    if !methods_at.is_empty()
        && (statics.is_some() || methods_at.iter().any(|m| m.override_sig.is_some()))
    {
        let mut rebuilt = String::with_capacity(out.len());
        let mut cursor = 0;
        for m in methods_at {
            rebuilt.push_str(&out[cursor..m.start]);
            let orig = &out[m.start..m.end];
            let mut updated: Option<String> = None;
            if let Some(sig) = &m.override_sig {
                if !valid_override(m.owner, sig, &emitted_classes, cx) {
                    updated = Some(strip_override_from_member(orig, m.depth));
                }
            }
            if let Some(statics) = &statics {
                let src = updated.as_deref().unwrap_or(orig);
                let bare = print::implied_this(src, statics);
                if bare != src {
                    updated = Some(bare);
                }
            }
            rebuilt.push_str(updated.as_deref().unwrap_or(orig));
            cursor = m.end;
        }
        rebuilt.push_str(&out[cursor..]);
        out = rebuilt;
    }
    // The legend says what the words the text uses mean, read from the text written.
    let at = print::header_len(&out);
    let legend = print::legend(&cx.options, cx.names, &out[..at], &out[at..]);
    out.insert_str(at, &legend);
    (out, wrapped)
}

/// Where [`print::member_rank`] stands a constructor.
const CONSTRUCTOR_RANK: u8 = 1;

/// Whether `class` is written as a C# class with constructors that all take arguments: C# then gives it none without, which an object initialiser and a derived class's constructor call.
// ⚠ A struct always has one, and a constructor with no body is a comment and declares nothing.
fn lacks_bare_constructor(class: &Class, methods: &[&Method]) -> bool {
    if matches!(
        class.kind,
        ClassKind::Struct | ClassKind::Interface | ClassKind::Enum
    ) {
        return false;
    }
    let mut declared = (methods.iter())
        .filter(|method| {
            print::written_role(method) == Role::Constructor
                && method.function.head.incomplete.is_none()
        })
        .peekable();
    // The receiver is the first parameter of a constructor.
    declared.peek().is_some() && declared.all(|method| method.function.head.params > 1)
}

/// Writes the constructor without arguments of the class `name`: no function of the program, so it is said so and has no body to read back.
fn emit_bare_constructor(out: &mut String, name: &str, depth: usize, written: &mut bool) {
    if std::mem::replace(written, true) {
        out.push('\n');
    }
    indent(out, depth);
    let _ = writeln!(out, "internal {name}() // no function of the program");
    indent(out, depth);
    out.push_str("{\n");
    indent(out, depth);
    out.push_str("}\n");
}

/// An interface of the runtime: its name, the interfaces it holds, and its members as a class implements each for it alone.
// ⚠ `{I}` is the interface as the member names it, `$0` and `$1` its arguments. A member that ends
// with `=` is one read and written; a name with no `(` is a property.
type RuntimeInterface = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

/// The interfaces of the runtime a class of a script lists, which C# asks every member of.
const RUNTIME_INTERFACES: &[RuntimeInterface] = &[
    ("System.IDisposable", &[], &["void {I}.Dispose()"]),
    (
        "System.IComparable",
        &[],
        &["int {I}.CompareTo(object obj)"],
    ),
    (
        "System.Runtime.CompilerServices.IAsyncStateMachine",
        &[],
        &[
            "void {I}.MoveNext()",
            "void {I}.SetStateMachine(System.Runtime.CompilerServices.IAsyncStateMachine stateMachine)",
        ],
    ),
    (
        "System.Collections.IEnumerable",
        &[],
        &["System.Collections.IEnumerator {I}.GetEnumerator()"],
    ),
    (
        "System.Collections.IEnumerator",
        &[],
        &[
            "object {I}.Current",
            "bool {I}.MoveNext()",
            "void {I}.Reset()",
        ],
    ),
    (
        "System.Collections.IDictionaryEnumerator",
        &["System.Collections.IEnumerator"],
        &[
            "System.Collections.DictionaryEntry {I}.Entry",
            "object {I}.Key",
            "object {I}.Value",
        ],
    ),
    (
        "System.Collections.ICollection",
        &["System.Collections.IEnumerable"],
        &[
            "int {I}.Count",
            "bool {I}.IsSynchronized",
            "object {I}.SyncRoot",
            "void {I}.CopyTo(System.Array array, int index)",
        ],
    ),
    (
        "System.Collections.IList",
        &["System.Collections.ICollection"],
        &[
            "object {I}.this[int index]=",
            "bool {I}.IsFixedSize",
            "bool {I}.IsReadOnly",
            "int {I}.Add(object value)",
            "void {I}.Clear()",
            "bool {I}.Contains(object value)",
            "int {I}.IndexOf(object value)",
            "void {I}.Insert(int index, object value)",
            "void {I}.Remove(object value)",
            "void {I}.RemoveAt(int index)",
        ],
    ),
    (
        "System.Collections.IDictionary",
        &["System.Collections.ICollection"],
        &[
            "object {I}.this[object key]=",
            "bool {I}.IsFixedSize",
            "bool {I}.IsReadOnly",
            "System.Collections.ICollection {I}.Keys",
            "System.Collections.ICollection {I}.Values",
            "void {I}.Add(object key, object value)",
            "void {I}.Clear()",
            "bool {I}.Contains(object key)",
            "System.Collections.IDictionaryEnumerator {I}.GetEnumerator()",
            "void {I}.Remove(object key)",
        ],
    ),
    (
        "System.Collections.Generic.IEnumerable<$0>",
        &["System.Collections.IEnumerable"],
        &["System.Collections.Generic.IEnumerator<$0> {I}.GetEnumerator()"],
    ),
    (
        "System.Collections.Generic.IEnumerator<$0>",
        &["System.IDisposable", "System.Collections.IEnumerator"],
        &["$0 {I}.Current"],
    ),
    (
        "System.Collections.Generic.ICollection<$0>",
        &["System.Collections.Generic.IEnumerable<$0>"],
        &[
            "int {I}.Count",
            "bool {I}.IsReadOnly",
            "void {I}.Add($0 item)",
            "void {I}.Clear()",
            "bool {I}.Contains($0 item)",
            "void {I}.CopyTo($0[] array, int arrayIndex)",
            "bool {I}.Remove($0 item)",
        ],
    ),
    (
        "System.Collections.Generic.IList<$0>",
        &["System.Collections.Generic.ICollection<$0>"],
        &[
            "$0 {I}.this[int index]=",
            "int {I}.IndexOf($0 item)",
            "void {I}.Insert(int index, $0 item)",
            "void {I}.RemoveAt(int index)",
        ],
    ),
    (
        "System.Collections.Generic.IReadOnlyCollection<$0>",
        &["System.Collections.Generic.IEnumerable<$0>"],
        &["int {I}.Count"],
    ),
    (
        "System.Collections.Generic.IReadOnlyList<$0>",
        &["System.Collections.Generic.IReadOnlyCollection<$0>"],
        &["$0 {I}.this[int index]"],
    ),
    (
        "System.Collections.Generic.IDictionary<$0, $1>",
        &["System.Collections.Generic.ICollection<System.Collections.Generic.KeyValuePair<$0, $1>>"],
        &[
            "$1 {I}.this[$0 key]=",
            "System.Collections.Generic.ICollection<$0> {I}.Keys",
            "System.Collections.Generic.ICollection<$1> {I}.Values",
            "void {I}.Add($0 key, $1 value)",
            "bool {I}.ContainsKey($0 key)",
            "bool {I}.Remove($0 key)",
            "bool {I}.TryGetValue($0 key, out $1 value)",
        ],
    ),
    (
        "System.Collections.Generic.IReadOnlyDictionary<$0, $1>",
        &["System.Collections.Generic.IReadOnlyCollection<System.Collections.Generic.KeyValuePair<$0, $1>>"],
        &[
            "$1 {I}.this[$0 key]",
            "System.Collections.Generic.IEnumerable<$0> {I}.Keys",
            "System.Collections.Generic.IEnumerable<$1> {I}.Values",
            "bool {I}.ContainsKey($0 key)",
            "bool {I}.TryGetValue($0 key, out $1 value)",
        ],
    ),
];

/// The name of the interface `shown` before its arguments, and each argument; `None` for one whose brackets do not close.
fn interface_parts(shown: &str) -> Option<(&str, Vec<&str>)> {
    let Some(open) = shown.find('<') else {
        return Some((shown, Vec::new()));
    };
    let inner = shown[open + 1..].strip_suffix('>')?;
    let (mut args, mut depth, mut start) = (Vec::new(), 0usize, 0);
    for (at, byte) in inner.bytes().enumerate() {
        match byte {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' | b')' | b']' => depth = depth.checked_sub(1)?,
            b',' if depth == 0 => {
                args.push(inner[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    args.push(inner[start..].trim());
    Some((&shown[..open], args))
}

/// `pattern` of [`RUNTIME_INTERFACES`] with `args` where it names the interface's arguments.
fn with_arguments(pattern: &str, args: &[&str]) -> String {
    let mut text = pattern.to_owned();
    for (n, arg) in args.iter().enumerate() {
        text = text.replace(&format!("${n}"), arg);
    }
    text
}

/// Whether `body`, the members of a class written so far, implements `member` for the interface `iface` alone.
fn implements_alone(body: &str, iface: &str, member: &str) -> bool {
    let named = format!("{iface}.{member}");
    body.match_indices(&named).any(|(at, _)| {
        let before = body[..at].bytes().next_back();
        let after = body[at + named.len()..].bytes().next();
        let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        !before.is_some_and(|byte| word(byte) || byte == b'.') && !after.is_some_and(word)
    })
}

/// The members C# asks a class for by each interface of the runtime among `listed` and by those it holds, each implemented for its interface alone; none where `body` implements it so already.
// ⚠ A public member of the class's own with the member's name, parameters and result as written
// fills it and none is written; one that differs in any of them, or that the head read here does
// not tell from it, leaves it asked for. A member implemented for its interface alone stands
// beside the class's own of the same name and never against it.
fn runtime_interface_stubs(
    listed: &[String],
    body: &str,
    own: &[(OverrideSig, bool)],
) -> Vec<String> {
    let mut stubs = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut open: Vec<String> = listed.iter().rev().cloned().collect();
    while let Some(shown) = open.pop() {
        // ⚠ A pointer is no argument of a generic type.
        if shown.contains('*') || !seen.insert(shown.clone()) {
            continue;
        }
        let Some((name, args)) = interface_parts(&shown) else {
            continue;
        };
        let found = RUNTIME_INTERFACES.iter().find(|(pattern, ..)| {
            interface_parts(pattern)
                .is_some_and(|(held, slots)| held == name && slots.len() == args.len())
        });
        let Some((pattern, bases, members)) = found else {
            continue;
        };
        let iface = with_arguments(pattern, &args);
        for member in *members {
            let (member, written) = match member.strip_suffix('=') {
                Some(member) => (member, true),
                None => (*member, false),
            };
            let head = with_arguments(member, &args).replace("{I}", &iface);
            let after = member.split_once("{I}.").map_or("", |(_, after)| after);
            let short = after.split(['(', '[']).next().unwrap_or(after);
            if implements_alone(body, &iface, short) || implements_alone(body, &shown, short) {
                continue;
            }
            let asked = parse_override_info(&head).map(|parsed| parsed.sig);
            let filled = asked.is_some_and(|asked| {
                (own.iter()).any(|(sig, set)| *sig == asked && (*set || !written))
            });
            if filled {
                continue;
            }
            stubs.push(match (after.starts_with("this["), written) {
                (true, true) => format!("{head} {{ get => throw null; set => throw null; }}"),
                (true, false) => format!("{head} {{ get => throw null; }}"),
                (false, _) => format!("{head} => throw null;"),
            });
        }
        for base in bases.iter().rev() {
            open.push(with_arguments(base, &args));
        }
    }
    stubs
}

/// Writes `stubs`, the members a class implements for the interfaces of the runtime alone, under a comment that says they are no functions of the program.
// ⚠ An indexer's accessors stand on lines of their own: a member of one line ends with `;`
// wherever the file's text is read by its lines.
fn emit_interface_stubs(out: &mut String, stubs: &[String], depth: usize, written: &mut bool) {
    if stubs.is_empty() {
        return;
    }
    if std::mem::replace(written, true) {
        out.push('\n');
    }
    let said = "no functions of the program: what the interfaces of the runtime ask for";
    out.push_str(&print::comment(said, depth));
    for stub in stubs {
        indent(out, depth);
        match stub.split_once(" { ") {
            Some((head, accessors)) => {
                out.push_str(&print::laid(head, depth));
                out.push('\n');
                indent(out, depth);
                out.push_str("{\n");
                let accessors = accessors.trim_end_matches(" }");
                for accessor in accessors.split_inclusive(';') {
                    indent(out, depth + 1);
                    out.push_str(accessor.trim());
                    out.push('\n');
                }
                indent(out, depth);
                out.push_str("}\n");
            }
            None => {
                out.push_str(&print::laid(stub, depth));
                out.push('\n');
            }
        }
    }
}

/// One emitted class member recorded for post-emission override verification and `implied-this`.
struct EmittedMethod {
    start: usize,
    end: usize,
    owner: TypeKey,
    depth: usize,
    override_sig: Option<OverrideSig>,
}

/// Summary of one emitted non-hidden class in the current unit, for `override` verification.
struct EmittedClassInfo {
    kind: ClassKind,
    base: Option<TypeKey>,
    /// Exact `virtual` instance signatures emitted by this class.
    virtual_sigs: BTreeSet<OverrideSig>,
    /// Non-virtual, non-override instance member keys that hide inherited virtuals of the same signature.
    hiding_sigs: BTreeSet<MemberKey>,
}

/// Virtual dispatch modifier on an emitted class member.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MemberDispatch {
    Virtual,
    Override,
    Plain,
}

/// Full C# signature of an emitted member including its return type, for `override` matching (`CS0115`/`CS0508`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum OverrideSig {
    Method {
        ret: String,
        name: String,
        params: Vec<String>,
    },
    Property {
        ret: String,
        name: String,
    },
    Indexer {
        ret: String,
        params: Vec<String>,
    },
}

/// Name + parameter identity of an emitted member (without return type), for detecting non-virtual hiding (`CS0506`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MemberKey {
    Method { name: String, params: Vec<String> },
    Property { name: String },
    Indexer { params: Vec<String> },
}

impl OverrideSig {
    fn member_key(&self) -> MemberKey {
        match self {
            OverrideSig::Method { name, params, .. } => MemberKey::Method {
                name: name.clone(),
                params: params.clone(),
            },
            OverrideSig::Property { name, .. } => MemberKey::Property { name: name.clone() },
            OverrideSig::Indexer { params, .. } => MemberKey::Indexer {
                params: params.clone(),
            },
        }
    }
}

struct ParsedOverrideInfo {
    is_static: bool,
    already_qualified: bool,
    dispatch: MemberDispatch,
    sig: OverrideSig,
}

/// Emits C# equality (`==`/`!=`) and conversion (`int`/`uint`/`Cell`/`CellsN`) operators on
/// `ClassKind::Struct` value types (`CS0019`/`CS0029`/`CS0030`) and delegate combine/remove
/// operators on `ClassKind::Delegate` classes (`CS0019`).
fn emit_synthetic_operators(
    out: &mut String,
    class: &Class,
    name: &str,
    depth: usize,
    cx: &Context<'_>,
    body_start: usize,
    written: &mut bool,
) {
    let mut ops: Vec<String> = Vec::new();
    match class.kind {
        ClassKind::Struct => {
            if matches!(
                name,
                "Vector3"
                    | "Handle"
                    | "Ped"
                    | "Vehicle"
                    | "Object"
                    | "Pickup"
                    | "PersChar"
                    | "PropSet"
                    | "Entity"
                    | "Cell"
            ) {
                return;
            }
            let existing = &out[body_start..];
            if !existing.contains("operator ==") && !existing.contains("operator !=") {
                ops.push(format!(
                    "public static bool operator ==({name} a, {name} b) => default;"
                ));
                ops.push(format!(
                    "public static bool operator !=({name} a, {name} b) => default;"
                ));
            }
            let byte_size = cx
                .project
                .types
                .get(&class.key)
                .map_or(0, |facts| facts.byte_size);
            let mut add_conv = |kind: &str, to: &str, from: &str| {
                let needle = format!("operator {to}({from} ");
                let needle_bare = format!("operator {to}({from})");
                if !existing.contains(&needle) && !existing.contains(&needle_bare) {
                    ops.push(format!(
                        "public static {kind} operator {to}({from} v) => default;"
                    ));
                }
            };
            if byte_size == 4 && !matches!(name, "Cell" | "int" | "uint") {
                for (kind, to, from) in [
                    ("implicit", name, "int"),
                    ("implicit", name, "uint"),
                    ("implicit", name, "Cell"),
                    ("implicit", "Cell", name),
                    ("explicit", "int", name),
                    ("explicit", "uint", name),
                ] {
                    add_conv(kind, to, from);
                }
            } else if byte_size > 4 {
                let cells = byte_size.div_ceil(8);
                if cells == 1 {
                    if name != "Cell" {
                        add_conv("implicit", name, "Cell");
                        add_conv("implicit", "Cell", name);
                    }
                } else if (2..=64).contains(&cells) {
                    let cells_ty = format!("Cells{cells}");
                    if name != cells_ty {
                        add_conv("implicit", name, &cells_ty);
                        add_conv("implicit", &cells_ty, name);
                    }
                }
            }
        }
        ClassKind::Delegate => {
            let existing = &out[body_start..];
            for op in ['+', '-'] {
                let needle = format!("operator {op}(");
                if !existing.contains(&needle) {
                    ops.push(format!(
                        "public static {name} operator {op}({name} a, object b) => default;"
                    ));
                }
            }
        }
        _ => {}
    }
    if ops.is_empty() {
        return;
    }
    if std::mem::replace(written, true) {
        out.push('\n');
    }
    for line in ops {
        indent(out, depth);
        out.push_str(&print::laid(&line, depth));
        out.push('\n');
    }
}

/// Normalizes a C# type string (including optional `ref`/`out`/`in`/`params` prefix) so BCL aliases compare equal to keywords.
fn normalize_type(ty: &str) -> String {
    let compact = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    for prefix in ["ref ", "out ", "in ", "params "] {
        if let Some(rest) = compact.strip_prefix(prefix) {
            return format!("{prefix}{}", normalize_type(rest));
        }
    }
    match compact.as_str() {
        "System.Object" => "object".to_owned(),
        "System.String" => "string".to_owned(),
        "System.Boolean" => "bool".to_owned(),
        "System.Int32" => "int".to_owned(),
        "System.UInt32" => "uint".to_owned(),
        "System.Int64" => "long".to_owned(),
        "System.UInt64" => "ulong".to_owned(),
        "System.Single" => "float".to_owned(),
        "System.Double" => "double".to_owned(),
        "System.Byte" => "byte".to_owned(),
        "System.SByte" => "sbyte".to_owned(),
        "System.Int16" => "short".to_owned(),
        "System.UInt16" => "ushort".to_owned(),
        "System.Void" => "void".to_owned(),
        _ => compact,
    }
}

/// Parses an emitted member's virtual/override modifier and full signature (with return type).
fn parse_override_info(text: &str) -> Option<ParsedOverrideInfo> {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().position(|line| {
        let code = line.trim_start();
        !code.is_empty() && !code.starts_with("//")
    })?;
    let mut last = first;
    while lines[last].trim_end().ends_with([',', '(']) && last + 1 < lines.len() {
        last += 1;
    }
    let head = join_laid(&lines[first..=last]);
    let mut head = head.split(" //").next().unwrap_or(&head).trim();
    let mut is_static = false;
    let mut dispatch = MemberDispatch::Plain;
    loop {
        let stripped = [
            "public ",
            "internal ",
            "private ",
            "protected ",
            "static ",
            "virtual ",
            "override ",
            "async ",
            "unsafe ",
            "new ",
            "sealed ",
        ]
        .iter()
        .find_map(|kw| head.strip_prefix(kw).map(|rest| (*kw, rest)));
        match stripped {
            Some((kw, rest)) => {
                if kw == "static " {
                    is_static = true;
                } else if kw == "virtual " {
                    dispatch = MemberDispatch::Virtual;
                } else if kw == "override " {
                    dispatch = MemberDispatch::Override;
                }
                head = rest.trim_start();
            }
            None => break,
        }
    }
    if head.is_empty() {
        return None;
    }
    let decl = head.split(" => ").next().unwrap_or(head).trim_end();
    if let Some(inner) = decl.strip_suffix(']') {
        let open = matching_open(inner, b'[', b']')?;
        let before = inner[..open].trim_end();
        let raw_name = trailing_member_name(before)?;
        if raw_name != "this" && !raw_name.ends_with(".this") {
            return None;
        }
        let ret = normalize_type(before[..before.len() - raw_name.len()].trim());
        if ret.is_empty() {
            return None;
        }
        let already_qualified = raw_name.contains('.');
        let params_text = inner[open + 1..].trim();
        let params = split_top_level(params_text, b',')
            .into_iter()
            .filter_map(|p| param_type_key(p.trim()).map(|t| normalize_type(&t)))
            .collect();
        return Some(ParsedOverrideInfo {
            is_static,
            already_qualified,
            dispatch,
            sig: OverrideSig::Indexer { ret, params },
        });
    }
    if let Some(inner) = decl.strip_suffix(')') {
        let open = matching_open(inner, b'(', b')')?;
        let before = inner[..open].trim_end();
        let raw_name = trailing_member_name(before)?;
        let ret = normalize_type(before[..before.len() - raw_name.len()].trim());
        if ret.is_empty() {
            return None;
        }
        let already_qualified = raw_name.contains('.');
        let base_name = raw_name.rsplit('.').next().unwrap_or(raw_name).to_owned();
        let params_text = inner[open + 1..].trim();
        let params = split_top_level(params_text, b',')
            .into_iter()
            .filter_map(|p| param_type_key(p.trim()).map(|t| normalize_type(&t)))
            .collect();
        return Some(ParsedOverrideInfo {
            is_static,
            already_qualified,
            dispatch,
            sig: OverrideSig::Method {
                ret,
                name: base_name,
                params,
            },
        });
    }
    let raw_name = trailing_member_name(decl)?;
    let ret = normalize_type(decl[..decl.len() - raw_name.len()].trim());
    if ret.is_empty() {
        return None;
    }
    let already_qualified = raw_name.contains('.');
    let base_name = raw_name.rsplit('.').next().unwrap_or(raw_name).to_owned();
    Some(ParsedOverrideInfo {
        is_static,
        already_qualified,
        dispatch,
        sig: OverrideSig::Property {
            ret,
            name: base_name,
        },
    })
}

/// Whether `display` names a terminal BCL root base with no user virtual members beyond `System.Object`.
fn is_bcl_root_base(display: &str) -> bool {
    matches!(
        display,
        "object"
            | "System.Object"
            | "System.ValueType"
            | "System.MulticastDelegate"
            | "System.Delegate"
            | "System.Enum"
            | "ScriptDelegate"
    )
}

/// Whether `sig` matches one of `System.Object`'s overridable virtual methods.
fn is_object_virtual(sig: &OverrideSig) -> bool {
    match sig {
        OverrideSig::Method { ret, name, params } => match name.as_str() {
            "ToString" => params.is_empty() && ret == "string",
            "GetHashCode" => params.is_empty() && ret == "int",
            "Equals" => params.len() == 1 && params[0] == "object" && ret == "bool",
            "Finalize" => params.is_empty() && ret == "void",
            _ => false,
        },
        OverrideSig::Property { .. } | OverrideSig::Indexer { .. } => false,
    }
}

/// Whether `override` on `sig` in `owner` is valid (or plausibly valid on an external cross-file base).
///
/// Returns `false` only when we have proof that the base chain terminates at a struct, interface,
/// `object`/BCL root, or same-file classes with no matching `virtual` member.
fn valid_override(
    owner: TypeKey,
    sig: &OverrideSig,
    classes: &BTreeMap<TypeKey, EmittedClassInfo>,
    cx: &Context<'_>,
) -> bool {
    let Some(me) = classes.get(&owner) else {
        return true;
    };
    if matches!(me.kind, ClassKind::Struct | ClassKind::Enum) {
        return is_object_virtual(sig);
    }
    if me.kind == ClassKind::Interface {
        return false;
    }
    let key = sig.member_key();
    let mut visited = BTreeSet::from([owner]);
    let mut cur = me.base;
    for _ in 0..64 {
        let Some(base_key) = cur else {
            return is_object_virtual(sig);
        };
        if !visited.insert(base_key) {
            return false;
        }
        if let Some(base_info) = classes.get(&base_key) {
            if matches!(
                base_info.kind,
                ClassKind::Struct | ClassKind::Enum | ClassKind::Interface
            ) {
                return false;
            }
            if base_info.virtual_sigs.contains(sig) {
                return true;
            }
            if base_info.hiding_sigs.contains(&key) {
                return false;
            }
            cur = base_info.base;
            continue;
        }
        let display = types::display(cx.project, cx.names, base_key);
        if is_bcl_root_base(&display) {
            return is_object_virtual(sig);
        }
        if let Some(facts) = cx.project.types.get(&base_key) {
            if facts.is_value() {
                return false;
            }
            if facts.base.is_none() && facts.flags & 0x2_0000 != 0 {
                return false;
            }
        }
        // External / cross-file class whose members are not in this file: keep `override`.
        return true;
    }
    false
}

/// Strips `override ` from an emitted member's head and re-lays the head at `depth`.
fn strip_override_from_member(text: &str, depth: usize) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(first) = lines.iter().position(|line| {
        let code = line.trim_start();
        !code.is_empty() && !code.starts_with("//")
    }) else {
        return text.to_owned();
    };
    let mut last = first;
    while lines[last].trim_end().ends_with([',', '(']) && last + 1 < lines.len() {
        last += 1;
    }
    let head_joined = join_laid(&lines[first..=last]);
    let stripped = strip_override(&head_joined);
    if stripped == head_joined {
        return text.to_owned();
    }
    let mut out: String = lines[..first].concat();
    indent(&mut out, depth);
    out.push_str(&print::laid(&stripped, depth));
    out.push('\n');
    out.push_str(&lines[last + 1..].concat());
    out
}

/// The C# signature identity of an emitted class member, for detecting duplicate declarations (`CS0111`/`CS0102`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MemberSig {
    Method { name: String, params: Vec<String> },
    Property { name: String },
}

impl MemberSig {
    fn name(&self) -> &str {
        match self {
            MemberSig::Method { name, .. } | MemberSig::Property { name } => name,
        }
    }

    fn with_name(&self, name: String) -> MemberSig {
        match self {
            MemberSig::Method { params, .. } => MemberSig::Method {
                name,
                params: params.clone(),
            },
            MemberSig::Property { .. } => MemberSig::Property { name },
        }
    }
}

/// Picks a validated interface from `project.interface_slots` to explicitly qualify a duplicate
/// member `sig` when it has not already been used for `sig`. Never guesses from `class.interfaces`,
/// never qualifies `get_*`/`set_*` methods, and rejects BCL interfaces whose C# signature differs
/// as well as non-interface or generic script types.
fn fallback_explicit_interface(
    class: &Class,
    method: &Method,
    sig: &MemberSig,
    seen_explicit: &BTreeSet<(TypeKey, MemberSig)>,
    cx: &Context<'_>,
) -> Option<TypeKey> {
    let iface = method
        .slot
        .and_then(|slot| cx.project.interface_of(class.key, slot))?;
    if seen_explicit.contains(&(iface, sig.clone())) {
        return None;
    }
    valid_fallback_explicit_target(iface, sig, method, cx).then_some(iface)
}

/// Whether `iface` is a valid C# explicit interface target for `sig` without triggering `CS0538`/`CS0539`/`CS0683`.
fn valid_fallback_explicit_target(
    iface: TypeKey,
    sig: &MemberSig,
    method: &Method,
    cx: &Context<'_>,
) -> bool {
    let display = types::display(cx.project, cx.names, iface);
    if display.is_empty() || display.contains('\n') {
        return false;
    }
    if let MemberSig::Method { name, params } = sig {
        if classes::accessor(name).is_some() {
            return false;
        }
        if display.starts_with("System.") {
            return matches!(
                (
                    display.as_str(),
                    name.as_str(),
                    params.len(),
                    method.function.head.returns
                ),
                ("System.IDisposable", "Dispose", 0, Returns::Void)
                    | ("System.Collections.IEnumerator", "Reset", 0, Returns::Void)
                    | (
                        "System.Collections.IDictionary" | "System.Collections.IList",
                        "Clear",
                        0,
                        Returns::Void
                    )
            );
        }
    } else if display.starts_with("System.") {
        // BCL interface properties (e.g. `IEnumerator.Current`) require exact BCL return types.
        return false;
    }
    let Some(facts) = cx.project.types.get(&iface) else {
        return false;
    };
    !facts.is_value()
        && facts.base.is_none()
        && facts.flags & 0x2_0000 != 0
        && facts.generic.is_none()
}

/// Picks a disambiguated member signature not yet in `seen_sigs` using `method`'s slot or offset.
fn disambiguate_member_sig(
    sig: &MemberSig,
    method: &Method,
    seen_sigs: &BTreeSet<MemberSig>,
) -> MemberSig {
    let stem = sig.name().trim_start_matches('@');
    if let Some(slot) = method.slot {
        let candidate = sig.with_name(format!("{stem}_{slot}"));
        if !seen_sigs.contains(&candidate) {
            return candidate;
        }
    }
    let by_offset = sig.with_name(format!("{stem}_{:06X}", method.function.head.at));
    if !seen_sigs.contains(&by_offset) {
        return by_offset;
    }
    let mut n = 2usize;
    loop {
        let candidate = sig.with_name(format!("{stem}_{:06X}_{n}", method.function.head.at));
        if !seen_sigs.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Removes a standalone `override ` modifier from a member head prefix so a disambiguated name does not trigger `CS0115`.
fn strip_override(prefix: &str) -> String {
    if let Some(rest) = prefix.strip_prefix("override ") {
        rest.to_owned()
    } else {
        prefix.replacen(" override ", " ", 1)
    }
}

/// Renames the declared member name in an emitted member's head to `new_name` and re-lays it at `depth`.
fn rename_emitted_member(text: &str, sig: &MemberSig, new_name: &str, depth: usize) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(first) = lines.iter().position(|line| {
        let code = line.trim_start();
        !code.is_empty() && !code.starts_with("//")
    }) else {
        return text.to_owned();
    };
    let mut last = first;
    while lines[last].trim_end().ends_with(',') && last + 1 < lines.len() {
        last += 1;
    }
    let full_head = lines[first..=last]
        .iter()
        .map(|line| line.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let (code, comment) = match full_head.split_once(" //") {
        Some((code, comment)) => (code.trim_end(), Some(comment)),
        None => (full_head.trim_end(), None),
    };
    let old_name = sig.name();
    let new_code = match sig {
        MemberSig::Method { .. } => {
            let Some(inner) = code.strip_suffix(')') else {
                return text.to_owned();
            };
            let Some(open) = matching_open(inner, b'(', b')') else {
                return text.to_owned();
            };
            let before = code[..open].trim_end();
            let Some(prefix) = before.strip_suffix(old_name) else {
                return text.to_owned();
            };
            let prefix = strip_override(prefix);
            format!("{prefix}{new_name}{}", &code[open..])
        }
        MemberSig::Property { .. } => {
            let (decl, expr_tail) = match code.split_once(" => ") {
                Some((decl, tail)) => (decl.trim_end(), Some(tail)),
                None => (code, None),
            };
            let Some(prefix) = decl.strip_suffix(old_name) else {
                return text.to_owned();
            };
            let prefix = strip_override(prefix);
            match expr_tail {
                Some(tail) => format!("{prefix}{new_name} => {tail}"),
                None => format!("{prefix}{new_name}"),
            }
        }
    };
    let new_head = match comment {
        Some(comment) => format!("{new_code} //{comment}"),
        None => new_code,
    };
    let mut out: String = lines[..first].concat();
    indent(&mut out, depth);
    out.push_str(&print::laid(&new_head, depth));
    out.push('\n');
    out.push_str(&lines[last + 1..].concat());
    out
}

/// Extracts the emitted C# signature and whether its name is already explicitly interface-qualified.
fn emitted_sig(text: &str) -> Option<(MemberSig, bool)> {
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().position(|line| {
        let code = line.trim_start();
        !code.is_empty() && !code.starts_with("//")
    })?;
    let mut last = first;
    while lines[last].trim_end().ends_with(',') && last + 1 < lines.len() {
        last += 1;
    }
    let head = lines[first..=last]
        .iter()
        .map(|line| line.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let mut head = head.split(" //").next().unwrap_or(&head).trim();
    loop {
        let stripped = [
            "public ",
            "internal ",
            "private ",
            "protected ",
            "static ",
            "virtual ",
            "override ",
            "async ",
            "unsafe ",
            "new ",
            "sealed ",
        ]
        .iter()
        .find_map(|kw| head.strip_prefix(kw));
        match stripped {
            Some(rest) => head = rest.trim_start(),
            None => break,
        }
    }
    if head.is_empty() || head.starts_with("this[") || head.contains(" this[") {
        return None;
    }
    let decl = head.split(" => ").next().unwrap_or(head).trim_end();
    if let Some(inner) = decl.strip_suffix(')') {
        let open = matching_open(inner, b'(', b')')?;
        let before = inner[..open].trim_end();
        let raw_name = trailing_member_name(before)?;
        let already_qualified = raw_name.contains('.');
        let base_name = raw_name.rsplit('.').next().unwrap_or(raw_name).to_owned();
        let params_text = inner[open + 1..].trim();
        let params = split_top_level(params_text, b',')
            .into_iter()
            .filter_map(|p| param_type_key(p.trim()).map(|t| normalize_type(&t)))
            .collect();
        return Some((
            MemberSig::Method {
                name: base_name,
                params,
            },
            already_qualified,
        ));
    }
    let raw_name = trailing_member_name(decl)?;
    let already_qualified = raw_name.contains('.');
    let base_name = raw_name.rsplit('.').next().unwrap_or(raw_name).to_owned();
    Some((MemberSig::Property { name: base_name }, already_qualified))
}

/// Extracts the trailing member name (including any generic interface prefix like `IDictionary<int, Cell>.CopyTo`) from `head`.
fn trailing_member_name(head: &str) -> Option<&str> {
    let bytes = head.as_bytes();
    let mut angle = 0usize;
    let mut start = 0usize;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b'>' => angle += 1,
            b'<' => angle = angle.saturating_sub(1),
            b' ' | b'\t' if angle == 0 => {
                start = i + 1;
                break;
            }
            _ => {}
        }
    }
    let name = &head[start..];
    (!name.is_empty()).then_some(name)
}

/// Finds the byte index of the opening delimiter matching a closing delimiter that was stripped from the end of `text`.
fn matching_open(text: &str, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    for (i, b) in text.bytes().enumerate().rev() {
        if b == close {
            depth += 1;
        } else if b == open {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// Splits `text` on `sep` at angle/paren/bracket depth 0.
fn split_top_level(text: &str, sep: u8) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'<' => depth += 1,
            b')' | b']' | b'>' => depth = depth.saturating_sub(1),
            b if b == sep && depth == 0 => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

/// Strips the parameter's variable name from one C# parameter declaration, returning its normalized type + ref/out modifier.
fn param_type_key(param: &str) -> Option<String> {
    if param.is_empty() {
        return None;
    }
    let bytes = param.as_bytes();
    let mut depth = 0usize;
    let mut split = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' | b'>' => depth += 1,
            b'(' | b'[' | b'<' => depth = depth.saturating_sub(1),
            b' ' | b'\t' if depth == 0 => {
                split = Some(i);
                break;
            }
            _ => {}
        }
    }
    let ty = match split {
        Some(at) => param[..at].trim(),
        None => param,
    };
    let normalized = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    (!normalized.is_empty()).then_some(normalized)
}

/// What the comment over the globals and statics a file declares says of them.
const GLOBALS: &str = "the globals and statics of this program that its code names, each of \
                       the kind the program states of it or every access of it in the project \
                       agrees on, and Cell where neither says one";

/// Whether code outside `method`'s class reaches it, and how its head says so: `public` for a slot's filler, `internal` for any other member reached, nothing for one no other code reaches or that takes no word (an interface's member, a static constructor, a finalizer, an explicit interface implementation).
fn member_access(
    access: &Access,
    class: &Class,
    method: &Method,
    unit: &Unit,
    cx: &Context<'_>,
    nested: bool,
    is_explicit: bool,
) -> Option<&'static str> {
    if class.kind == ClassKind::Interface
        || matches!(
            print::written_role(method),
            Role::StaticConstructor | Role::Finalizer
        )
        || is_explicit
    {
        return None;
    }
    // ⚠ Every filler of a slot is public: an interface's members are, and an override takes the access of what it overrides.
    if method.slot.is_some() && !method.is_static {
        return Some("public ");
    }
    let at = method.function.head.at;
    (nested || access.function(unit.program, at, cx)).then_some("internal ")
}

/// The head of a function written as a member `depth` levels in with `words` before its first line that is no comment, the head laid again at the width.
fn modified(text: &str, depth: usize, words: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let first = lines.iter().position(|line| {
        let code = line.trim_start();
        !code.is_empty() && !code.starts_with("//")
    });
    let Some(first) = first else {
        return text.to_owned();
    };
    // A head laid over lines goes on under itself, each line but its last ending with a comma.
    let mut last = first;
    while lines[last].trim_end().ends_with(',') && last + 1 < lines.len() {
        last += 1;
    }
    let head: Vec<&str> = lines[first..=last].iter().map(|line| line.trim()).collect();
    let mut out: String = lines[..first].concat();
    indent(&mut out, depth);
    out.push_str(&print::laid(&format!("{words}{}", head.join(" ")), depth));
    out.push('\n');
    out.push_str(&lines[last + 1..].concat());
    out
}

/// The globals and statics of the program its own code names, under a blank line and a comment, each declared `depth` levels in as a static field of the kind the project holds of it; nothing where none is named or `kinds` is off.
fn globals(unit: &Unit, cx: &Context<'_>, depth: usize, word: &str, is_static: bool) -> String {
    if !(cx.options.on(Pass::Kinds) && print::true_csharp(&cx.options)) {
        return String::new();
    }
    let own = |var: &Var| match *var {
        Var::Global {
            program,
            offset,
            statics,
        } if program == unit.program => Some((statics, offset)),
        _ => None,
    };
    let mut named: BTreeSet<(bool, u32)> = BTreeSet::new();
    // ⚠ What a callee does through an address no access of the project shows: a global whose
    // address the code hands on is declared only by what the program states of it.
    let mut addressed: BTreeSet<(bool, u32)> = BTreeSet::new();
    for body in bodies(unit) {
        tree::each_simple(body, &mut |s| {
            named.extend(s.targets().iter().filter_map(own))
        });
        tree::each_expr(body, &mut |top| {
            top.walk(&mut |e| match e {
                Expr::Var(var) => named.extend(own(var)),
                Expr::AddrOf { var, .. } => {
                    named.extend(own(var));
                    addressed.extend(own(var));
                }
                _ => {}
            });
        });
    }
    if named.is_empty() {
        return String::new();
    }
    // One line a type, in the order its first variable stands.
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    for (statics, offset) in named {
        let seen = !addressed.contains(&(statics, offset));
        let ty = global_type(unit.program, offset, statics, seen, cx);
        let space = if statics { "Static" } else { "Global" };
        let name = format!("{space}_{offset:X}");
        match lines.iter_mut().find(|(held, _)| *held == ty) {
            Some((_, names)) => names.push(name),
            None => lines.push((ty, vec![name])),
        }
    }
    let mut out = String::from("\n");
    out.push_str(&print::comment(GLOBALS, depth));
    let static_word = if is_static { "static " } else { "" };
    for (ty, names) in lines {
        indent(&mut out, depth);
        out.push_str(&print::laid(
            &format!("{word}{static_word}{ty} {};", names.join(", ")),
            depth,
        ));
        out.push('\n');
    }
    out
}

/// The type a global or a static of `program` is declared with: the kind the program states of it, else, where `seen`, the one every access agrees on where that kind is as wide as the accesses, else `Cell`.
fn global_type(program: u32, offset: u32, statics: bool, seen: bool, cx: &Context<'_>) -> String {
    let info = cx.project.programs.get(&program);
    let stated = info.and_then(|info| match statics {
        true => info.statics.get(&offset),
        false => info.globals.get(&offset),
    });
    if let Some(kind) = stated {
        return print::kind_text(kind, cx.names, true);
    }
    let cell = cx.project.cell(program, offset, statics).filter(|_| seen);
    let Some(cell) = cell else {
        return "Cell".to_owned();
    };
    match held(cell) {
        Some(kind) => print::kind_text(kind, cx.names, true),
        None if cell.kind == Kind::Unknown && cell.bytes > 8 && cell.bytes.is_multiple_of(8) => {
            format!("Cells{}", cell.bytes / 8)
        }
        None => "Cell".to_owned(),
    }
}

/// The kind a global is declared of where every access of it the project sees agrees: what the accesses' cell holds, where its width fits that kind.
pub(crate) fn held(cell: &FieldFacts) -> Option<&Kind> {
    let kind = &cell.kind;
    let fits = match cell.bytes {
        1 => matches!(kind, Kind::Bool | Kind::I8 | Kind::U8),
        2 => matches!(kind, Kind::I16 | Kind::U16),
        4 => matches!(kind, Kind::I32 | Kind::U32 | Kind::F32 | Kind::Hash),
        8 => matches!(
            kind,
            Kind::Unknown
                | Kind::I64
                | Kind::U64
                | Kind::F64
                | Kind::Pointer
                | Kind::Object(_)
                | Kind::String
                | Kind::Array(_)
        ),
        _ => false,
    };
    fits.then_some(kind)
}

/// Every body of a unit: its functions' and those of every class, nested ones too.
fn bodies(unit: &Unit) -> Vec<&[tree::Stmt]> {
    let mut bodies: Vec<&[tree::Stmt]> = Vec::new();
    bodies.extend(unit.functions.iter().map(|m| m.function.body.as_slice()));
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        bodies.extend(class.methods.iter().map(|m| m.function.body.as_slice()));
        open.extend(&class.nested);
    }
    bodies
}

/// The lambdas of a unit whose bodies are written where they are bound and left out of their closure class, by offset.
pub(crate) fn in_place<'u>(unit: &'u Unit, cx: &Context<'_>) -> Lambdas<'u> {
    print::in_place_of(unit, cx)
}

/// Classes in the order they are written: by the lowest offset of their code, then by key; one with no code after those that have some.
fn ordered(classes: &[Class]) -> Vec<&Class> {
    let mut all: Vec<(Option<u32>, &Class)> = classes.iter().map(|c| (lowest(c), c)).collect();
    all.sort_by_key(|(at, class)| (at.is_none(), *at, class.key));
    all.into_iter().map(|(_, class)| class).collect()
}

/// The lowest offset a method of `class`, or of a class nested in it, starts at.
fn lowest(class: &Class) -> Option<u32> {
    let mut found: Option<u32> = None;
    let mut open = vec![class];
    while let Some(class) = open.pop() {
        let own = class.methods.iter().map(|m| m.function.head.at).min();
        found = match (found, own) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        open.extend(&class.nested);
    }
    found
}

/// The name each class of a unit is declared under, by key: a C# name, the shorter form where no two classes of the unit come to one.
fn declared_names(unit: &Unit, cx: &Context<'_>) -> BTreeMap<TypeKey, String> {
    let mut all: Vec<(TypeKey, String)> = Vec::new();
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        all.push((class.key, types::display(cx.project, cx.names, class.key)));
        open.extend(&class.nested);
    }
    let short: Vec<String> = all
        .iter()
        .map(|(_, shown)| print::declared_name(shown, false))
        .collect();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for name in &short {
        *seen.entry(name.as_str()).or_default() += 1;
    }
    let shared = |name: &str| seen.get(name).is_some_and(|n| *n > 1);
    let names = all
        .iter()
        .zip(&short)
        .map(|((key, shown), name)| match shared(name) {
            true => (*key, print::declared_name(shown, true)),
            false => (*key, name.clone()),
        });
    names.collect()
}

/// The head of a class and the brace that opens it, under the name it is declared by and, in a comment over it where that differs, the one its uses are written by.
fn opened(
    out: &mut String,
    class: &Class,
    names: (&str, &str),
    depth: usize,
    cx: &Context<'_>,
    word: &str,
) {
    let (name, used) = names;
    let shown = |key: &TypeKey| types::display(cx.project, cx.names, *key);
    // ⚠ An enum of C# holds constants alone, and a value type names no base: an enum with
    // members is written as the value type it is, and the base of one as a comment.
    let bare = class.fields.is_empty() && class.methods.is_empty() && class.nested.is_empty();
    let word_before = word;
    let (word, note) = match class.kind {
        ClassKind::Class => ("class", ""),
        ClassKind::Struct => ("struct", ""),
        ClassKind::Interface => ("interface", ""),
        ClassKind::Enum if bare => ("enum", ""),
        ClassKind::Enum => ("struct", " // an enum"),
        ClassKind::Delegate => ("class", " // a delegate type"),
        ClassKind::Closure => ("class", " // a closure"),
        ClassKind::StateMachine => ("class", " // a state machine"),
    };
    let value = matches!(class.kind, ClassKind::Struct | ClassKind::Enum);
    let base = class.base.as_ref().map(shown);
    let mut listed: Vec<String> = Vec::new();
    if let (false, Some(base)) = (value, &base) {
        listed.push(base.clone());
    }
    // ⚠ What follows the name of a C# enum is the integer its values are: its base and its
    // interfaces are a comment's.
    let as_enum = word == "enum" && cx.options.on(Pass::Kinds);
    let interfaces: Vec<String> = class.interfaces.iter().map(shown).collect();
    let mut head = format!("{word_before}{word} {name}");
    match as_enum {
        true => {
            if let Some(of) = types::enumeration(cx.project, class.key) {
                let underlying = print::kind_text(&of.underlying, cx.names, true);
                let _ = write!(head, " : {underlying}");
            }
            let mut said: Vec<String> = base.iter().map(|base| format!("base {base}")).collect();
            if !interfaces.is_empty() {
                said.push(format!("implements {}", interfaces.join(", ")));
            }
            if !said.is_empty() {
                let _ = write!(head, " // {}", said.join("; "));
            }
        }
        false => {
            listed.extend(interfaces);
            if !listed.is_empty() {
                let _ = write!(head, " : {}", listed.join(", "));
            }
            head.push_str(note);
            if let (true, Some(base)) = (value, &base) {
                let _ = write!(head, " // base {base}");
            }
        }
    }
    // The type a class of another name is declared for is said over its head.
    if name.trim_start_matches('@') != used {
        out.push_str(&print::comment(&format!("the code of {used}"), depth));
    }
    // A list of bases that passes the width goes on under the head, one level in.
    indent(out, depth);
    out.push_str(&print::laid(&head, depth));
    out.push('\n');
    indent(out, depth);
    out.push_str("{\n");
    if class.kind != ClassKind::Enum {
        return;
    }
    // The values an enum's constants take, by value: a member each where a list names it, the rest said.
    let mut constants = cx
        .project
        .types
        .get(&class.key)
        .map(|facts| facts.constants.clone())
        .unwrap_or_default();
    constants.sort_unstable();
    let members = match as_enum {
        true => enum_members(class.key, cx),
        false => Vec::new(),
    };
    let mut left: Vec<String> = Vec::new();
    let mut written: BTreeSet<i64> = BTreeSet::new();
    for value in &constants {
        let line = members.iter().find(|(held, _)| held == value);
        match line.filter(|_| written.insert(*value)) {
            Some((_, line)) => {
                indent(out, depth + 1);
                out.push_str(line);
                out.push('\n');
            }
            None => left.push(value.to_string()),
        }
    }
    if !left.is_empty() {
        let said = match members.is_empty() {
            true => format!("values: {}", left.join(", ")),
            false => format!("values no list names a member of: {}", left.join(", ")),
        };
        out.push_str(&print::comment(&said, depth + 1));
    }
}

/// The members of the enum `key` a list names, each as the line that declares it, by the constant whose value it is: one name a member and one member a value.
fn enum_members(key: TypeKey, cx: &Context<'_>) -> Vec<(i64, String)> {
    let texts = cx.options.on(Pass::Enums) && cx.options.on(Pass::HashValues);
    let members = types::declared_members_with(cx.project, cx.names, texts, key);
    let line = |(value, low, member): (i64, u64, &str)| {
        let written = match low <= 0x1_0000 {
            true => low.to_string(),
            false => format!("0x{low:X}"),
        };
        (value, format!("{member} = {written},"))
    };
    members.into_iter().map(line).collect()
}

/// One field: `[static] <type> <name>;`, with the offset that a user's name leaves unsaid.
fn field_line(
    out: &mut String,
    class: &Class,
    field: &Field,
    depth: usize,
    cx: &Context<'_>,
    word: &str,
) {
    let ty = match &field.kind {
        // A field of no proved kind is as wide as its bytes say.
        Kind::Unknown if field.bytes == 8 => "Cell".to_owned(),
        Kind::Unknown if field.bytes > 8 && field.bytes.is_multiple_of(8) => {
            format!("Cells{}", field.bytes / 8)
        }
        Kind::Unknown => format!("Bytes{}", field.bytes),
        kind => print::kind_text(kind, cx.names, true),
    };
    let fixed = if field.is_static { "static " } else { "" };
    let fixed = format!("{word}{fixed}");
    indent(out, depth);
    let _ = match cx.names.field(class.key, field.offset) {
        Some(name) => writeln!(
            out,
            "{fixed}{ty} {}; // f_{:X}",
            print::ident(name),
            field.offset
        ),
        None => writeln!(out, "{fixed}{ty} f_{:X};", field.offset),
    };
}

/// The natives the functions of a unit call: by hash, each with whether the program itself names it, and by the address of its handler each one no hash is stated of.
fn natives(unit: &Unit) -> (BTreeMap<u64, bool>, BTreeSet<u32>) {
    let mut bodies: Vec<&[tree::Stmt]> = Vec::new();
    bodies.extend(unit.functions.iter().map(|m| m.function.body.as_slice()));
    let mut open: Vec<&Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        bodies.extend(class.methods.iter().map(|m| m.function.body.as_slice()));
        open.extend(&class.nested);
    }
    let mut natives = BTreeMap::new();
    let mut addresses = BTreeSet::new();
    for body in bodies {
        tree::each_expr(body, &mut |top| {
            top.walk(&mut |e| {
                if let Expr::Call {
                    callee:
                        Callee::Native {
                            name, hash, rva, ..
                        },
                    ..
                } = e
                {
                    // A name that is only the hash spelled `_0x..`, or the address spelled `rva_..`, names nothing.
                    let spelled = name.starts_with("_0x") || name.starts_with("rva_");
                    // A compiled program states no hash of a native no list knows by its address: each is its address then.
                    match (*hash, *rva) {
                        (0, rva) if rva != 0 => {
                            addresses.insert(rva);
                        }
                        (hash, _) => {
                            natives.insert(hash, !spelled);
                        }
                    }
                }
            });
        });
    }
    (natives, addresses)
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("    ");
    }
}

#[cfg(test)]
mod tests;
