//! What the compiler inlined, read back: the local function `inlined_N` the printer declares and the call it writes where the copy stood, and a list's enumerator written as `foreach`.

use super::{binary, call, falls, not, switched, truth, Held, Lit, Node, Parser, ReparseError, Sk};
use crate::gta6::script::ir::{Returns, Stmt};
use crate::gta6::script::options::Pass;
use crate::gta6::script::passes::structure::{broken, case_heads, entered, inlined_name};
use crate::gta6::script::passes::sugar_statements::listed;
use crate::gta6::script::tree::{self, Label};

impl Parser<'_> {
    /// Whether the text ahead declares the local function of an inlined call: a type, then `inlined_1()`.
    pub(super) fn inlined_ahead(&self) -> bool {
        if !matches!(&self.tok, super::Tok::Ident(_)) {
            return false;
        }
        let mut ahead = self.clone();
        let named = ahead.ty().is_ok()
            && matches!(&ahead.tok, super::Tok::Ident(name) if name.starts_with("inlined_"));
        named && ahead.bump().is_ok() && ahead.is("(")
    }

    /// `bool inlined_1() { .. }`: its name and its body; the type is the printer's to spell.
    pub(super) fn inlined(&mut self, line: u32, depth: u32) -> Result<Node, ReparseError> {
        self.ty()?;
        let name = self.ident()?.to_owned();
        self.expect("(")?;
        self.expect(")")?;
        let blocks = vec![self.block(depth)?];
        Ok(Node {
            word: "function",
            head: vec![Sk::Name(name)],
            blocks,
            line,
        })
    }
}

impl Held<'_> {
    /// An inlined call as the printer writes it: the local function, then the call alone or tested by an `if` over what runs where it runs off its end.
    pub(super) fn inlined(
        &self,
        sugar: &tree::Sugar,
        out: &mut Vec<Node>,
        d: u32,
    ) -> Result<(), ReparseError> {
        let tree::Sugar::Inlined {
            test,
            helper,
            rest,
            end,
            number,
            stop,
            returns,
        } = sugar
        else {
            return Ok(());
        };
        // A copy that also returns from its function: the call says it did, and the `return` follows.
        if !returns.is_empty() {
            let name = inlined_name(*number);
            let mut body = self.nodes(helper, d)?;
            returned(&mut body);
            exits_as(
                &mut body,
                *end,
                Node::held("return", vec![Sk::Num(0, Lit::Int)], Vec::new()),
            );
            if falls(helper) {
                body.push(Node::held("return", vec![Sk::Num(0, Lit::Int)], Vec::new()));
            }
            out.push(Node::held(
                "function",
                vec![Sk::Name(name.clone())],
                vec![body],
            ));
            let cond = match test {
                Some(test) => binary("&&", truth(self.sk(test, d)?), call(&name, Vec::new())),
                None => call(&name, Vec::new()),
            };
            out.push(Node::held(
                "if",
                vec![truth(cond)],
                vec![self.nodes(returns, d)?],
            ));
            return Ok(());
        }
        // A copy that runs on into `if (test) { before; label: after }`: the call is that test.
        if let (Some(test), Some(stop)) = (test, stop) {
            let split = rest
                .iter()
                .position(|s| match s {
                    tree::Stmt::Label(label) => label == end,
                    tree::Stmt::Sugar(sugar) => matches!(&**sugar, tree::Sugar::Hidden(held) if held.as_slice() == [tree::Stmt::Label(*end)]),
                    _ => false,
                })
                .unwrap_or(rest.len());
            let (before, after) = rest.split_at(split);
            let after = after.get(1..).unwrap_or(&[]);
            let name = inlined_name(*number);
            let mut body = self.nodes(helper, d)?;
            let failed = vec![Node::held("return", vec![Sk::Num(0, Lit::Int)], Vec::new())];
            body.push(Node::held(
                "if",
                vec![not(truth(self.sk(test, d)?))],
                vec![failed],
            ));
            body.extend(self.nodes(before, d)?);
            if falls(before) {
                body.push(Node::held("return", vec![Sk::Num(1, Lit::Int)], Vec::new()));
            }
            exits(&mut body, *end, true);
            exits_as(
                &mut body,
                *stop,
                Node::held("return", vec![Sk::Num(0, Lit::Int)], Vec::new()),
            );
            out.push(Node::held(
                "function",
                vec![Sk::Name(name.clone())],
                vec![body],
            ));
            let cond = truth(call(&name, Vec::new()));
            out.push(Node::held("if", vec![cond], vec![self.nodes(after, d)?]));
            return Ok(());
        }
        // A switch over tests left by each way out of the copy, written with the `break`s it leaves by.
        let alone = test.is_none() && rest.is_empty() && self.on(Pass::SwitchOn);
        if let (true, Some((arms, _))) = (alone, broken(helper, *end)) {
            if switched(arms).is_some() {
                let mut nodes = self.nodes(helper, d)?;
                exits_as(
                    &mut nodes,
                    *end,
                    Node::held("break", Vec::new(), Vec::new()),
                );
                out.extend(nodes);
                return Ok(());
            }
        }
        let name = inlined_name(*number);
        let truthful = !rest.is_empty();
        let mut body = self.nodes(helper, d)?;
        exits(&mut body, *end, truthful);
        if truthful && falls(helper) {
            body.push(Node::held("return", vec![Sk::Num(0, Lit::Int)], Vec::new()));
        }
        out.push(Node::held(
            "function",
            vec![Sk::Name(name.clone())],
            vec![body],
        ));
        let called = || Node::held("", vec![call(&name, Vec::new())], Vec::new());
        // A copy that jumps into the start of an arm of the `if` after it is tested in that `if`.
        if let (None, Some(then), [stmt @ tree::Stmt::If { .. }]) =
            (test, entered(rest, *end), rest.as_slice())
        {
            let mut nodes = Vec::new();
            self.node(stmt, &mut nodes, d)?;
            if let Some(first) = nodes.first_mut().filter(|n| !n.head.is_empty()) {
                let tested = first.head.remove(0);
                let left = call(&name, Vec::new());
                let joined = match then {
                    true => binary("||", left, tested),
                    false => binary("&&", not(left), tested),
                };
                first.head.insert(0, truth(joined));
            }
            out.extend(nodes);
            return Ok(());
        }
        match (test, truthful) {
            (None, false) => out.push(called()),
            (test, true) => {
                let left = not(call(&name, Vec::new()));
                let cond = match test {
                    Some(test) => binary("&&", truth(self.sk(test, d)?), left),
                    None => left,
                };
                out.push(Node::held(
                    "if",
                    vec![truth(cond)],
                    vec![self.nodes(rest, d)?],
                ));
            }
            (Some(test), false) => {
                let cond = truth(self.sk(test, d)?);
                out.push(Node::held("if", vec![cond], vec![vec![called()]]));
            }
        }
        Ok(())
    }
}

/// Each `goto end` in `nodes` as the `return` the local function writes for it.
fn exits(nodes: &mut [Node], end: Label, truthful: bool) {
    let head = match truthful {
        true => vec![Sk::Num(1, Lit::Int)],
        false => Vec::new(),
    };
    exits_as(nodes, end, Node::held("return", head, Vec::new()));
}

/// Each `return` in `nodes` as `return true`, but in a local function's: a local function that also returns from its caller says so.
fn returned(nodes: &mut [Node]) {
    let mut work: Vec<&mut [Node]> = vec![nodes];
    while let Some(list) = work.pop() {
        for node in list {
            if node.word == "function" {
                continue;
            }
            if node.word == "return" {
                node.head = vec![Sk::Num(1, Lit::Int)];
                node.blocks.clear();
            }
            work.extend(node.blocks.iter_mut().map(Vec::as_mut_slice));
        }
    }
}

/// Each `goto end` in `nodes` as `exit`.
fn exits_as(nodes: &mut [Node], end: Label, exit: Node) {
    let label = end.to_string();
    let mut work: Vec<&mut [Node]> = vec![nodes];
    while let Some(list) = work.pop() {
        for node in list {
            let jumps = node.word == "goto"
                && matches!(node.head.as_slice(), [Sk::Name(name)] if *name == label);
            if jumps {
                node.word = exit.word;
                node.head = exit.head.clone();
            }
            work.extend(node.blocks.iter_mut().map(Vec::as_mut_slice));
        }
    }
}

impl Held<'_> {
    /// A `foreach` over a list whose enumerator the compiler inlined, as the printer writes it: by its item and its list where its pass is on and its item is declared by it, else as the loop it stands for.
    pub(super) fn inlined_foreach(
        &self,
        sugar: &tree::Sugar,
        out: &mut Vec<Node>,
        d: u32,
    ) -> Result<(), ReparseError> {
        let tree::Sugar::InlinedForeach {
            setup, item, body, ..
        } = sugar
        else {
            return Ok(());
        };
        let declares = self.sites.contains(&std::ptr::from_ref::<Stmt>(item));
        match (self.on(Pass::Foreach) && declares, &**item, listed(setup)) {
            (true, Stmt::Assign { target, .. }, Some(source)) => {
                let head = vec![Sk::Name(self.var(*target)), self.sk(source, d)?];
                out.push(Node::held("foreach", head, vec![self.nodes(body, d)?]));
                Ok(())
            }
            _ => self.lowered(sugar, out, d),
        }
    }
}

impl Held<'_> {
    /// Code every jump to which returns what it returns, as the printer writes it: the return of its local function's call where the code before runs into it, then the local function.
    pub(super) fn tail(
        &self,
        sugar: &tree::Sugar,
        out: &mut Vec<Node>,
        d: u32,
    ) -> Result<(), ReparseError> {
        let tree::Sugar::Tail {
            tail,
            number,
            fallen,
            ..
        } = sugar
        else {
            return Ok(());
        };
        let name = inlined_name(*number);
        if *fallen {
            out.extend(returned_call(&name, self.head.returns == Returns::Void));
        }
        out.push(Node::held(
            "function",
            vec![Sk::Name(name)],
            vec![self.nodes(tail, d)?],
        ));
        Ok(())
    }

    /// Each jump in `nodes`, those of a whole function, to the label of code [`tree::Sugar::Tail`] in `body` as the return of its local function's call, and each to the start of another case of its switch as `goto case`.
    pub(super) fn tail_jumps(&self, body: &[tree::Stmt], nodes: &mut Vec<Node>) {
        if !self.on(Pass::Inlined) {
            return;
        }
        let void = self.head.returns == Returns::Void;
        let mut tails: Vec<(String, String)> = Vec::new();
        tree::each_sugar(body, &mut |sugar| {
            if let tree::Sugar::Tail { end, number, .. } = sugar {
                tails.push((end.to_string(), inlined_name(*number)));
            }
        });
        let cases: Vec<(String, Sk)> = (case_heads(body).into_iter())
            .map(|(label, _, first)| {
                let to = match first {
                    Some(first) => Sk::Num(first as u64, Lit::Int),
                    None => Sk::Name("default".to_owned()),
                };
                (label.to_string(), to)
            })
            .collect();
        if tails.is_empty() && cases.is_empty() {
            return;
        }
        let mut work: Vec<&mut Vec<Node>> = vec![nodes];
        while let Some(list) = work.pop() {
            let mut at = 0;
            while at < list.len() {
                // A label only `goto case` names is written as its case, and the jump as `goto case`.
                let cased = match (list[at].word, list[at].head.as_slice()) {
                    ("label" | "goto", [Sk::Name(label)]) => cases.iter().find(|(l, _)| l == label),
                    _ => None,
                };
                if let Some((_, to)) = cased {
                    match list[at].word {
                        "label" => {
                            list.remove(at);
                        }
                        _ => {
                            list[at] = Node::held("goto case", vec![to.clone()], Vec::new());
                            at += 1;
                        }
                    }
                    continue;
                }
                let named = match (list[at].word, list[at].head.as_slice()) {
                    ("goto", [Sk::Name(label)]) => tails.iter().find(|(l, _)| l == label),
                    _ => None,
                };
                if let Some((_, name)) = named {
                    let called = returned_call(name, void);
                    let taken = called.len();
                    list.splice(at..=at, called);
                    at += taken;
                    continue;
                }
                at += 1;
            }
            for node in list.iter_mut() {
                work.extend(node.blocks.iter_mut());
            }
        }
    }
}

/// `return inlined_1();`, or `inlined_1(); return;` where the function returns nothing.
fn returned_call(name: &str, void: bool) -> Vec<Node> {
    let called = call(name, Vec::new());
    match void {
        true => vec![
            Node::held("", vec![called], Vec::new()),
            Node::held("return", Vec::new(), Vec::new()),
        ],
        false => vec![Node::held("return", vec![called], Vec::new())],
    }
}
