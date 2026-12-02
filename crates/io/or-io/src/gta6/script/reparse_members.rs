//! Reading back the properties and the indexers of a file as the export writes them: `T P => e;`,
//! `T P { get { .. } }`, `T P { set { .. } }` and `T this[I i] { get { .. } set { .. } }`, each
//! accessor's body against the function its comment names.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use super::{
    compare, declared_at, missing, Held, Lexer, Node, Parser, ReparseError, Sk, Tally, Tok,
    MAX_NODES,
};
use super::{Names, Options, Project};
use crate::gta6::script::ir::Var;
use crate::gta6::script::tree;

/// What a declaration of a property or an indexer holds, as the text writes it.
struct Declared {
    /// The name of an indexer's index; `None` for a property.
    index: Option<String>,
    get: Option<Vec<Node>>,
    set: Option<Vec<Node>>,
}

impl Parser<'_> {
    /// A property or an indexer, from its head to the brace or the `;` that ends it.
    fn declaration(&mut self) -> Result<Declared, ReparseError> {
        self.modifiers()?;
        self.ty()?;
        let index = match self.word("this") {
            true => {
                self.bump()?;
                self.expect("[")?;
                self.modifiers()?;
                self.ty()?;
                let index = self.ident()?.to_owned();
                self.expect("]")?;
                Some(index)
            }
            false => {
                self.ident()?;
                while self.is("<") || self.is(".") {
                    if self.is("<") {
                        let mut depth = 0u32;
                        loop {
                            if self.eat("<")? {
                                depth += 1;
                            } else if self.eat(">")? {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            } else if self.tok == Tok::End {
                                return Err(ReparseError::Syntax {
                                    line: self.line,
                                    what: "unterminated generic interface name".to_owned(),
                                });
                            } else {
                                self.bump()?;
                            }
                        }
                    }
                    self.expect(".")?;
                    if self.word("this") {
                        self.bump()?;
                        self.expect("[")?;
                        self.modifiers()?;
                        self.ty()?;
                        let index = self.ident()?.to_owned();
                        self.expect("]")?;
                        return self.declaration_body(Some(index));
                    }
                    self.ident()?;
                }
                None
            }
        };
        self.declaration_body(index)
    }

    fn declaration_body(&mut self, index: Option<String>) -> Result<Declared, ReparseError> {
        let (mut get, mut set) = (None, None);
        if self.eat("=>")? {
            let line = self.line;
            let yielded = self.expr(0)?;
            self.expect(";")?;
            let returned = Node {
                word: "return",
                head: vec![yielded],
                blocks: Vec::new(),
                line,
            };
            get = Some(vec![returned]);
        } else {
            self.expect("{")?;
            loop {
                if self.word("get") && get.is_none() {
                    self.bump()?;
                    get = Some(self.block(0)?);
                } else if self.word("set") && set.is_none() {
                    self.bump()?;
                    set = Some(self.block(0)?);
                } else {
                    break;
                }
            }
            self.expect("}")?;
        }
        if self.tok != Tok::End {
            return Err(self.unexpected("the end of the declaration"));
        }
        Ok(Declared { index, get, set })
    }
}

/// Reads the declaration `text`, `this` a name like any other.
fn declared(text: &str) -> Result<Declared, ReparseError> {
    let mut parser = Parser {
        lex: Lexer {
            src: text,
            pos: 0,
            line: 1,
        },
        tok: Tok::End,
        line: 1,
        statements: 0,
        left: MAX_NODES,
        limit: MAX_NODES,
        this: None,
        lambdas: false,
        own_locals: Vec::new(),
        lambda_blocks: Vec::new(),
    };
    parser.bump()?;
    parser.declaration()
}

/// The function a line's closing comment names and the code before it, where the line ends in one.
fn commented(line: &str) -> Option<(&str, &str)> {
    let (code, name) = line.trim_end().rsplit_once(" // ")?;
    let named = name.starts_with("func_") && !name.contains(char::is_whitespace);
    named.then_some((code, name))
}

/// Whether the code of a line heads a property or an indexer: what comes before any `=>` holds no `(`.
fn heads_property(code: &str) -> bool {
    let code = code.trim_start();
    let head = code.split_once(" => ").map_or(code, |(head, _)| head);
    let word = head.split_whitespace().next_back().unwrap_or_default();
    !code.is_empty()
        && !code.starts_with("//")
        && !head.contains('(')
        && !matches!(word, "get" | "set")
}

/// Each declaration of a property or an indexer of `text`, by the function each of its accessors is: its text, and whether that accessor is its `set`.
fn declarations(text: &str) -> BTreeMap<&str, (String, bool)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        let Some((code, name)) = commented(line).filter(|(code, _)| heads_property(code)) else {
            continue;
        };
        let pad = &line[..line.len() - line.trim_start().len()];
        let mut own = vec![code.trim_start().to_owned()];
        if !code.ends_with(';') {
            let close = format!("{pad}}}");
            for line in &lines[at + 1..] {
                match commented(line) {
                    Some((code, setter)) if code.trim() == "set" => {
                        found.insert(setter, (String::new(), true));
                        own.push(code.to_owned());
                    }
                    _ => own.push((*line).to_owned()),
                }
                if line.trim_end() == close {
                    break;
                }
            }
        }
        let own = own.join("\n");
        for value in found
            .values_mut()
            .filter(|(text, set)| *set && text.is_empty())
        {
            value.0.clone_from(&own);
        }
        found.insert(name, (own, false));
    }
    found
}

/// `nodes` with the variable the text writes `word`, `this` or a setter's `value`, named `held`, as the function names it.
// ⚠ A member's name after a dot is no variable: only a name standing alone, or first in a dotted
// name, is the variable. The receiver is read as the variable it is: `this.f_8` as `p0.f_8` is.
fn named_as(nodes: &mut [Node], word: &str, held: &str) {
    fn renamed(sk: &mut Sk, word: &str, held: &str) {
        match sk {
            Sk::Name(name) if name == word => *name = held.to_owned(),
            Sk::Name(name) => {
                let rest = name
                    .strip_prefix(word)
                    .and_then(|rest| rest.strip_prefix('.'));
                if let Some(rest) = rest {
                    *name = format!("{held}.{rest}");
                }
            }
            Sk::Num(..) => {}
            Sk::Op(".", operands) => {
                if let Some(base) = operands.first_mut() {
                    renamed(base, word, held);
                }
            }
            Sk::Op(_, operands) => operands.iter_mut().for_each(|sk| renamed(sk, word, held)),
            Sk::Call { args, .. } => args.iter_mut().for_each(|sk| renamed(sk, word, held)),
        }
    }
    for node in nodes {
        node.head.iter_mut().for_each(|sk| renamed(sk, word, held));
        for block in &mut node.blocks {
            named_as(block, word, held);
        }
    }
}

/// `nodes` with each field and method standing by its name alone, as `implied-this` writes the receiver's, read as `this.f_8` and `this.Method_3(..)` are.
// ⚠ Only a name standing alone, or the base of a member: a member's name after a dot is no field of `this`.
fn own_fields(nodes: &mut [Node]) {
    fn owned(sk: &mut Sk) {
        match sk {
            // `f_8.Count` is read as one dotted name: its first part is the field.
            Sk::Name(name) => {
                let mut parts = name.split('.');
                let Some(offset) = parts.next().and_then(super::field) else {
                    return;
                };
                let this = Sk::Name("this".to_owned());
                let field = Sk::Op(".f", vec![this, Sk::Num(offset, super::Lit::Int)]);
                *sk = parts.fold(field, super::member);
            }
            Sk::Num(..) => {}
            Sk::Op(".", operands) => {
                if let Some(base) = operands.first_mut() {
                    owned(base);
                }
            }
            // A method by its name alone is the receiver's or the free function of that name; one
            // after a field's name (`f_8.Method_4`) is the method of what that field holds.
            Sk::Op("()", operands) => {
                if let Some(callee @ Sk::Name(_)) = operands.first_mut() {
                    let of_field = matches!(&*callee, Sk::Name(name)
                        if name.split_once('.').is_some_and(|(first, _)| super::field(first).is_some()));
                    match of_field {
                        true => owned(callee),
                        false => *callee = super::bare::own_call(Some("this"), callee.clone()),
                    }
                }
                operands.iter_mut().skip(1).for_each(owned);
            }
            Sk::Op(_, operands) => operands.iter_mut().for_each(owned),
            Sk::Call { args, .. } => args.iter_mut().for_each(owned),
        }
    }
    for node in nodes {
        node.head.iter_mut().for_each(owned);
        for block in &mut node.blocks {
            own_fields(block);
        }
    }
}

/// Reads back each of `accessors` from the file `text` the export wrote, each with the parameter that takes a setter's value: the body of the property or the indexer its comment names it the accessor of, against the function.
// ⚠ An indexer's head names its index once for its two accessors, so each must name it alike.
pub fn agrees_members(
    text: &str,
    accessors: &[(&tree::Function, Option<Var>)],
    names: &Names,
    options: Options,
    project: &Project,
) -> Vec<Result<(), ReparseError>> {
    let found = declarations(text);
    let mut results = Vec::with_capacity(accessors.len());
    for (f, value) in accessors {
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
        let read = || -> Result<(), ReparseError> {
            let Some((text, setter)) = found.get(f.head.name.as_str()) else {
                return Err(missing("no such property in the file", &f.head.name));
            };
            let declared = declared(text)?;
            if let Some(index) = &declared.index {
                let own = held.var(Var::Param(1));
                if *index != own {
                    return Err(missing(&format!("the index {own}"), index));
                }
            }
            let body = match (value, setter) {
                (Some(_), _) => declared.set,
                (None, false) => declared.get,
                (None, true) => None,
            };
            let Some(mut body) = body else {
                return Err(missing(&f.head.name, "the accessor its comment says"));
            };
            own_fields(&mut body);
            named_as(&mut body, "this", &held.var(Var::Param(0)));
            if let Some(value) = value {
                named_as(&mut body, "value", &held.var(*value));
            }
            // A local the accessor declares at the top with its zero is no statement, as in a method.
            compare(&held.hoisted(&f.body, held.nodes(&f.body, 0)?), &body)
        };
        results.push(read());
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_by_its_name_alone_in_a_declaration_reads_as_the_receivers() {
        let read = |text: &str| {
            let mut get = declared(text).expect("it reads").get.expect("a getter");
            own_fields(&mut get);
            format!("{get:?}")
        };
        assert_eq!(read("Cell Count => f_8;"), read("Cell Count => this.f_8;"));
        // A field's member is read as one dotted name; its first part is the field.
        let member = read("Cell Count => this.f_8.Count;");
        assert_eq!(read("Cell Count => f_8.Count;"), member);
        assert_ne!(read("Cell Count => p1.Count;"), member);
        // A method by its name alone is the receiver's, or the free function of that name.
        let called = read("Cell Count => func_000A87(p1);");
        assert!(
            called.contains("this") && called.contains("func_000A87"),
            "{called}"
        );
        assert!(!read("Cell Count => Native.DEMO.USE(p1);").contains("this"));
    }
}
