//! Reading back a program's file as the export writes it in true C#: the `using` lines, the
//! classes the program's own members stand in, and the runtime's types by their short names.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use super::{compare, declared_at, missing, read_in, Form, Held, Node, ReparseError, Sk, Tally};
use super::{Names, Options, Project, MAX_NODES};
use crate::gta6::script::print::Spelling;
use crate::gta6::script::tree;

/// What a file states around the members of a program's own class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfiled {
    /// The namespaces the file's `using` lines name, `using static` aside.
    pub spaces: BTreeSet<String>,
    /// The name of the program's class, its parts joined by points; empty where the file writes none.
    pub program: String,
    /// The program's functions as one level of indentation for each class they stand in less, with the declarations of its globals left out.
    pub members: String,
    /// The text after the program's class: the classes of its types.
    pub rest: String,
}

fn refused(line: u32, what: impl Into<String>) -> ReparseError {
    ReparseError::Syntax {
        line,
        what: what.into(),
    }
}

/// The parts of a file as the export writes it: its header, its `using` lines, the program's class and what follows it.
// ⚠ A dotted program name is a class in a class, each `partial` and the nested ones `public`;
// `using static` names that class where the file has types, which call its members bare.
pub fn unfiled(text: &str) -> Result<Unfiled, ReparseError> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut at = 0;
    let blank = |line: &str| line.trim().is_empty();
    while at < lines.len() && (lines[at].starts_with("//") || blank(lines[at])) {
        at += 1;
    }
    let (mut spaces, mut statics) = (BTreeSet::new(), None);
    while let Some(using) = lines.get(at).and_then(|line| line.strip_prefix("using ")) {
        let line = at as u32 + 1;
        let using = using.trim_end().strip_suffix(';');
        let using = using.ok_or_else(|| refused(line, "a `using` line ends with `;`"))?;
        match using.strip_prefix("static ") {
            Some(class) => statics = Some(class.to_owned()),
            None => {
                spaces.insert(using.to_owned());
            }
        }
        at += 1;
    }
    while at < lines.len() && blank(lines[at]) {
        at += 1;
    }
    let mut parts: Vec<&str> = Vec::new();
    loop {
        let pad = "    ".repeat(parts.len());
        let head = lines
            .get(at)
            .and_then(|line| line.strip_prefix(pad.as_str()));
        let class = head
            .map(str::trim_end)
            .and_then(|head| match parts.is_empty() {
                true => (head.strip_prefix("static partial class "))
                    .or_else(|| head.strip_prefix("static unsafe partial class ")),
                false => head.strip_prefix("public static partial class "),
            });
        let brace = format!("{pad}{{");
        let opens = lines.get(at + 1).map(|line| line.trim_end()) == Some(brace.as_str());
        match class {
            Some(name) if opens && !name.contains(' ') => parts.push(name),
            _ => break,
        }
        at += 2;
    }
    let program = parts.join(".");
    if let Some(class) = statics.filter(|class| *class != program) {
        let line = at as u32;
        return Err(refused(
            line,
            format!("`using static {class}` names no class of the file"),
        ));
    }
    let depth = parts.len();
    let mut members = String::new();
    if depth > 0 {
        let pad = "    ".repeat(depth);
        let close = format!("{}}}", "    ".repeat(depth - 1));
        loop {
            let Some(line) = lines.get(at) else {
                return Err(refused(
                    at as u32,
                    format!("the class {program} is not closed"),
                ));
            };
            if line.trim_end() == close {
                break;
            }
            match line.strip_prefix(pad.as_str()) {
                Some(member) => members.push_str(member),
                None if blank(line) => members.push('\n'),
                None => {
                    let what = format!("a member of {program} stands {depth} level(s) in");
                    return Err(refused(at as u32 + 1, what));
                }
            }
            at += 1;
        }
        for n in (0..depth).rev() {
            let close = format!("{}}}", "    ".repeat(n));
            if lines.get(at).map(|line| line.trim_end()) != Some(close.as_str()) {
                return Err(refused(at as u32 + 1, format!("`{close}` expected")));
            }
            at += 1;
        }
    }
    Ok(Unfiled {
        spaces,
        program,
        members: without_globals(&members)?,
        rest: lines[at..].concat(),
    })
}

/// `members` without the comment and the declarations of the globals before the first function, which state no statement.
fn without_globals(members: &str) -> Result<String, ReparseError> {
    let Some(rest) = members.strip_prefix("// the globals and statics") else {
        return Ok(members.to_owned());
    };
    // They end at the first blank line, each a `static` declaration of names alone.
    let (said, after) = rest.split_once("\n\n").unwrap_or((rest, ""));
    let mut declared = String::new();
    for line in said.lines().skip(1) {
        match line.starts_with("//") {
            true => {}
            false => declared.push_str(line.trim()),
        }
    }
    for declaration in declared.split_terminator(';') {
        // ⚠ Who reaches the globals and whether they are pointers is said before `static`.
        let mut declared = declaration;
        while let Some(rest) =
            (declared.strip_prefix("internal ")).or_else(|| declared.strip_prefix("unsafe "))
        {
            declared = rest;
        }
        let named = declared.starts_with("static ") && !declaration.contains(['(', '=']);
        if !named {
            return Err(refused(1, format!("`{declaration};` declares no global")));
        }
    }
    Ok(after.to_owned())
}

/// Each member of the program's class in `members`: a function from the comments over its head to the brace that closes it, or the comment of one with no body.
fn each_member(members: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let (mut start, mut at) = (0, 0);
    let mut open = false;
    for line in members.split_inclusive('\n') {
        let end = at + line.len();
        let code = line.trim_end();
        let bodiless = !open && code.starts_with("// ") && code.contains(": no body");
        if code.starts_with('{') && !code.starts_with("{ ") {
            open = true;
        }
        if (open && code == "}") || bodiless {
            found.push(&members[start..end]);
            start = end;
            open = false;
        } else if !open && code.is_empty() {
            start = end;
        }
        at = end;
    }
    if members[start..].trim() != "" {
        found.push(&members[start..]);
    }
    found
}

/// The name of the function a member heads: the word before the first `(` of its first line that is no comment.
fn head_name(member: &str) -> Option<&str> {
    let head = member
        .lines()
        .find(|line| !line.trim().is_empty() && !line.starts_with("//"))?;
    let (before, _) = head.split_once('(')?;
    before.split_whitespace().next_back()
}

/// The names `rest` declares a class, a struct, an enum or an interface of, and the parts of the program's own: what the file writes no runtime type's short name for.
fn declared(file: &Unfiled) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = file.program.split('.').map(str::to_owned).collect();
    let words: Vec<&str> = file.rest.split_whitespace().collect();
    for pair in words.windows(2) {
        if matches!(pair[0], "class" | "struct" | "enum" | "interface") {
            let name = pair[1].split(['<', ':', '(']).next().unwrap_or_default();
            names.insert(name.trim_start_matches('@').to_owned());
        }
    }
    names
}

/// Each name `sk` holds, as `spell` writes it.
fn respell_sk(sk: &mut Sk, spell: &dyn Fn(&str) -> String) {
    match sk {
        Sk::Num(..) => {}
        Sk::Name(name) => *name = spell(name),
        Sk::Op(_, operands) => operands.iter_mut().for_each(|sk| respell_sk(sk, spell)),
        Sk::Call { name, form, args } => {
            *name = spell(name);
            if let Form::Method(named) | Form::Made(named) = form {
                *named = spell(named);
            }
            args.iter_mut().for_each(|sk| respell_sk(sk, spell));
        }
    }
}

fn respell(nodes: &mut [Node], spell: &dyn Fn(&str) -> String) {
    for node in nodes {
        node.head.iter_mut().for_each(|sk| respell_sk(sk, spell));
        node.blocks
            .iter_mut()
            .for_each(|block| respell(block, spell));
    }
}

/// Reads back each of `functions` from the file `text` the export wrote with the names list `names` and the passes `options` has on: its text among the program's own members, each name of what it holds spelled as the file's `using` lines spell it.
// ⚠ What is compared is as [`super::agrees_source_named`] compares it: the natives list of
// `names` decides how a native's arguments and result are written, and the list says which types
// the file writes by their short names.
pub fn agrees_file(
    text: &str,
    names: &Names,
    functions: &[&tree::Function],
    options: Options,
    project: &Project,
) -> Result<Vec<Result<(), ReparseError>>, ReparseError> {
    let file = unfiled(text)?;
    let spelling = Spelling::of(names, &declared(&file), file.spaces.clone());
    // ⚠ One function at a time: a function the export writes otherwise than its tree, such as
    // one that makes an object of a class written nowhere, may hold a form no reader holds.
    let mut bodies: BTreeMap<String, Vec<Node>> = BTreeMap::new();
    let mut unread: BTreeMap<&str, ReparseError> = BTreeMap::new();
    for member in each_member(&file.members) {
        let mut read = Vec::new();
        let done = read_in(member, MAX_NODES, None, true, &mut |name, body| {
            read.push((name, body));
        });
        match (done, head_name(member)) {
            (Ok(_), _) => {
                for (name, body) in read {
                    bodies.entry(name).or_insert(body);
                }
            }
            (Err(why), Some(name)) => {
                unread.entry(name).or_insert(why);
            }
            (Err(why), None) => return Err(why),
        }
    }
    let spell = |name: &str| spelling.respelled(name, &mut BTreeSet::new());
    for body in bodies.values_mut() {
        super::enums::resolved(body, Some(project), names, options, &spell);
    }
    let mut found = Vec::with_capacity(functions.len());
    for f in functions {
        let held = Held {
            head: &f.head,
            names,
            left: Cell::new(MAX_NODES),
            limit: MAX_NODES,
            sharp: Some(options),
            this: None,
            sites: declared_at(&f.body, &f.head),
            tally: Tally::of(&f.body),
            project: Some(project),
            lambdas: None,
            sited: BTreeSet::new(),
            bound: None,
        };
        if let Some(why) = unread.get(f.head.name.as_str()) {
            found.push(Err(why.clone()));
            continue;
        }
        let read = match (bodies.get(&f.head.name), &f.head.incomplete) {
            (None, Some(_)) => Ok(()),
            (None, None) => Err(missing("no such function in the file", &f.head.name)),
            (Some(_), Some(_)) => Err(missing(&f.head.name, "a function with no body")),
            (Some(body), None) => held.nodes(&f.body, 0).and_then(|nodes| {
                let mut nodes = held.hoisted(&f.body, nodes);
                respell(&mut nodes, &spell);
                compare(&nodes, body)
            }),
        };
        found.push(read);
    }
    Ok(found)
}

#[cfg(test)]
#[path = "reparse_file_tests.rs"]
mod tests;
