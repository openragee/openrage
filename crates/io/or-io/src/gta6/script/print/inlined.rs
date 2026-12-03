//! What the compiler inlined as the source level writes it: a call as its local function and the call where the copy stood, and a list's enumerator as `foreach`.

use super::{falls, Work, Writer};
use crate::gta6::script::ir::{BinOp, Returns, Stmt};
use crate::gta6::script::options::Pass;
use crate::gta6::script::passes::structure::{broken, case_heads, entered, inlined_name};
use crate::gta6::script::passes::sugar_statements::listed;
use crate::gta6::script::tree;

impl<'a> Writer<'a> {
    /// Writes `bool inlined_N() { .. }` or `void inlined_N() { .. }`, then its call: alone, or tested by the `if` that holds what runs where it runs off its end.
    // ⚠ Declared in the block of its call, so that it sees every variable the copy saw.
    pub(super) fn inlined<'b>(
        &mut self,
        sugar: &'b tree::Sugar,
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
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
            return;
        };
        if let (Some(test), Some(stop)) = (test, stop) {
            return self.inlined_into(sugar, test, *stop, indent, work);
        }
        if !returns.is_empty() {
            return self.inlined_returning(sugar, indent, work);
        }
        // A switch over tests left by each way out of the copy is the switch its `break`s leave.
        let alone = test.is_none() && rest.is_empty() && self.options.on(Pass::SwitchOn);
        if let (true, Some((arms, default))) = (alone, broken(helper, *end)) {
            let was = self.exits.insert(*end, "break;");
            work.push(Work::Exit(*end, was));
            if self.switch_on(arms, default, indent, work) {
                return;
            }
            work.pop();
            self.exit_was(*end, was);
        }
        let name = inlined_name(*number);
        // A call that says whether it left early is one with statements run where it did not.
        let truth = !rest.is_empty();
        let exit = match truth {
            true => "return true;",
            false => "return;",
        };
        // ⚠ Only a jump in the copy is its way out: one elsewhere stays the jump it is.
        let was = self.exits.insert(*end, exit);
        let tested = test
            .as_ref()
            .map(|test| self.cond(test, BinOp::LogicalAnd.precedence()));
        // Pushed last to first: the declaration, then the call.
        let into = entered(rest, *end).filter(|_| test.is_none());
        match (into, &rest[..]) {
            (
                Some(then),
                [tree::Stmt::If {
                    cond,
                    then: yes,
                    els,
                }],
            ) => {
                let other = self.cond(cond, BinOp::LogicalAnd.precedence());
                let head = match then {
                    true => format!(
                        "if ({name}() || {})",
                        self.cond(cond, BinOp::LogicalOr.precedence())
                    ),
                    false => format!("if (!{name}() && {other})"),
                };
                work.push(Work::Else(els, indent));
                work.push(Work::Line(indent, "}"));
                work.push(Work::Run(yes, indent + 1));
                work.push(Work::Line(indent, "{"));
                work.push(Work::Text(indent, head));
            }
            _ => self.inlined_call(&name, tested, truth, rest, indent, work),
        }
        work.push(Work::Exit(*end, was));
        work.push(Work::Line(indent, "}"));
        if truth && falls(helper) {
            work.push(Work::Line(indent + 1, "return false;"));
        }
        work.push(Work::Run(helper, indent + 1));
        let kind = if truth { "bool" } else { "void" };
        self.line(indent, &format!("{kind} {name}()"));
        self.line(indent, "{");
    }

    /// The call where the copy stood: alone, or tested by the `if` that holds what runs where it runs off its end.
    fn inlined_call<'b>(
        &mut self,
        name: &str,
        tested: Option<String>,
        truth: bool,
        rest: &'b [tree::Stmt],
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
        match (tested, truth) {
            (None, false) => work.push(Work::Text(indent, format!("{name}();"))),
            (tested, true) => {
                let head = match tested {
                    Some(test) => format!("if ({test} && !{name}())"),
                    None => format!("if (!{name}())"),
                };
                work.push(Work::Line(indent, "}"));
                work.push(Work::Run(rest, indent + 1));
                work.push(Work::Line(indent, "{"));
                work.push(Work::Text(indent, head));
            }
            (Some(test), false) => {
                work.push(Work::Line(indent, "}"));
                work.push(Work::Text(indent + 1, format!("{name}();")));
                work.push(Work::Line(indent, "{"));
                work.push(Work::Text(indent, format!("if ({test})")));
            }
        }
    }
}

impl<'a> Writer<'a> {
    /// Writes `foreach (T x in list)` where its pass is on and its item is declared by it, else the loop it stands for.
    pub(super) fn inlined_foreach<'b>(
        &mut self,
        sugar: &'b tree::Sugar,
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
        let tree::Sugar::InlinedForeach {
            setup, item, body, ..
        } = sugar
        else {
            return;
        };
        let declares = self.sites.contains(&std::ptr::from_ref::<Stmt>(item));
        let (true, Stmt::Assign { target, .. }, Some(source)) = (
            self.options.on(Pass::Foreach) && declares,
            &**item,
            listed(setup),
        ) else {
            return self.lowered(sugar, indent);
        };
        let head = format!(
            "foreach ({} {} in {})",
            self.foreach_item_type(*target, source, body),
            self.var(*target),
            self.value(source)
        );
        self.line(indent, &head);
        self.open(body, indent, None, work);
    }
}

impl<'a> Writer<'a> {
    /// Writes a copy that runs on into `if (test) { before; label: after }` as `bool inlined_N() { copy; if (!test) { return false; } before; return true; }`, then `if (inlined_N()) { after }`.
    fn inlined_into<'b>(
        &mut self,
        sugar: &'b tree::Sugar,
        test: &'b crate::gta6::script::ir::Expr,
        stop: tree::Label,
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
        let tree::Sugar::Inlined {
            helper,
            rest,
            end,
            number,
            ..
        } = sugar
        else {
            return;
        };
        let split = into_split(rest, *end);
        let (before, after) = rest.split_at(split);
        let after = after.get(1..).unwrap_or(&[]);
        let name = inlined_name(*number);
        let was = (
            self.exits.insert(*end, "return true;"),
            self.exits.insert(stop, "return false;"),
        );
        let (turned, _) = self.truth(test, true, true);
        // Pushed last to first: the declaration, then the call.
        work.push(Work::Line(indent, "}"));
        work.push(Work::Run(after, indent + 1));
        work.push(Work::Line(indent, "{"));
        work.push(Work::Text(indent, format!("if ({name}())")));
        work.push(Work::Line(indent, "}"));
        work.push(Work::Exit(stop, was.1));
        work.push(Work::Exit(*end, was.0));
        if falls(before) {
            work.push(Work::Line(indent + 1, "return true;"));
        }
        work.push(Work::Run(before, indent + 1));
        work.push(Work::Line(indent + 1, "}"));
        work.push(Work::Line(indent + 2, "return false;"));
        work.push(Work::Line(indent + 1, "{"));
        work.push(Work::Text(indent + 1, format!("if ({turned})")));
        work.push(Work::Run(helper, indent + 1));
        self.line(indent, &format!("bool {name}()"));
        self.line(indent, "{");
    }
}

impl<'a> Writer<'a> {
    /// Writes a copy that also returns from its function as `bool inlined_N() { .. }`, each such `return` its `return true` and each jump out of it its `return false`, then `if (inlined_N()) return;`.
    fn inlined_returning<'b>(
        &mut self,
        sugar: &'b tree::Sugar,
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
        let tree::Sugar::Inlined {
            test,
            helper,
            end,
            number,
            returns,
            ..
        } = sugar
        else {
            return;
        };
        let name = inlined_name(*number);
        let head = match test {
            Some(test) => {
                let test = self.cond(test, BinOp::LogicalAnd.precedence());
                format!("if ({test} && {name}())")
            }
            None => format!("if ({name}())"),
        };
        // ⚠ Only what the copy holds is the local function's: the `return` after the call is the caller's.
        let was = self.exits.insert(*end, "return false;");
        let returned = self.returned.replace("return true;");
        // Pushed last to first: the declaration, then the call.
        work.push(Work::Line(indent, "}"));
        work.push(Work::Run(returns, indent + 1));
        work.push(Work::Line(indent, "{"));
        work.push(Work::Text(indent, head));
        work.push(Work::Returned(returned));
        work.push(Work::Exit(*end, was));
        work.push(Work::Line(indent, "}"));
        if falls(helper) {
            work.push(Work::Line(indent + 1, "return false;"));
        }
        work.push(Work::Run(helper, indent + 1));
        self.line(indent, &format!("bool {name}()"));
        self.line(indent, "{");
    }
}

impl Writer<'_> {
    /// Gives `label` back the way out it had before an inlined call's copy was written.
    pub(super) fn exit_was(&mut self, label: tree::Label, was: Option<&'static str>) {
        match was {
            Some(exit) => self.exits.insert(label, exit),
            None => self.exits.remove(&label),
        };
    }
}

/// Where the label `end` stands in what a copy runs on into: what is before it runs in the local function.
pub(super) fn into_split(rest: &[tree::Stmt], end: tree::Label) -> usize {
    let at = |s: &tree::Stmt| match s {
        tree::Stmt::Label(label) => *label == end,
        tree::Stmt::Sugar(sugar) => {
            matches!(&**sugar, tree::Sugar::Hidden(held) if held.as_slice() == [tree::Stmt::Label(end)])
        }
        _ => false,
    };
    rest.iter().position(at).unwrap_or(rest.len())
}

impl<'a> Writer<'a> {
    /// What each jump to the label of code [`tree::Sugar::Tail`] stands for in `body` is written as: the return of its local function's call.
    pub(super) fn tails(&mut self, body: &[tree::Stmt]) {
        if self.plain || self.old || !self.options.on(Pass::Inlined) {
            return;
        }
        let void = self.head.returns == Returns::Void;
        tree::each_sugar(body, &mut |sugar| {
            if let tree::Sugar::Tail { end, number, .. } = sugar {
                self.tail_exits.insert(*end, returned_call(*number, void));
            }
        });
        // A jump to the start of another case of its switch is the `goto case` C# writes.
        for (label, switch, first) in case_heads(body) {
            let tree::Stmt::Switch { value, cases } = switch else {
                continue;
            };
            let text = match first {
                Some(first) => {
                    let labels = self.labels(value, cases);
                    format!("goto case {};", self.label(first, labels))
                }
                None => "goto default;".to_owned(),
            };
            self.tail_exits.insert(label, text);
        }
    }

    /// Writes code every jump to which returns what it returns as its local function, after the return of its call where the code before runs into it.
    pub(super) fn tail<'b>(
        &mut self,
        sugar: &'b tree::Sugar,
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
        let tree::Sugar::Tail {
            tail,
            number,
            fallen,
            ..
        } = sugar
        else {
            return;
        };
        let name = inlined_name(*number);
        let void = self.head.returns == Returns::Void;
        if *fallen {
            self.line(indent, &returned_call(*number, void));
        }
        let ty = self.returned();
        self.line(indent, &format!("{ty} {name}()"));
        self.open(tail, indent, None, work);
    }
}

/// The return of the call of the local function numbered `number`: its value, or nothing after it where the function returns none.
pub(crate) fn returned_call(number: u32, void: bool) -> String {
    let name = inlined_name(number);
    match void {
        true => format!("{name}(); return;"),
        false => format!("return {name}();"),
    }
}
