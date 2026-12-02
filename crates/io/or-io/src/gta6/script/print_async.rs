//! What the printer writes of an iterator written as its method: the type its head hands back.

use std::collections::BTreeSet;

use crate::gta6::script::ir::{Expr, FunctionKey, Kind, TypeKey, Var};
use crate::gta6::script::passes::async_await;
use crate::gta6::script::project::types;
use crate::gta6::script::tree;
use crate::gta6::script::{Level, Pass};

use super::Writer;

/// What a header says of a variable of the frame read as filled by the calls it is handed to, where `filled-locals` is on.
const FILLED: &str = "ref x handed to a call in an iterator or an async method, where x is a variable \
                      of the frame whose address is only ever handed whole to calls, is taken to be \
                      filled by the call: the compiler keeps in a field every variable that lives \
                      across a yield or an await, so what x held before one is read by no one: a \
                      reading of the compiler and no proof";

/// What a header says of the field a call handed its address reaches, where `field-refs` is on.
const FIELD_REF: &str = "a field of the state machine of an iterator or an async method whose address \
                         is handed to a call is taken to be all that call may write, up to the next \
                         field the function reaches: what the entry read of another field is the \
                         same at every call: a reading of the compiler's layout and no proof";

/// The header's words for `filled-locals` and `field-refs`, each where it is on with what it reads in.
pub(crate) fn filled_said(options: &crate::gta6::script::Options) -> Vec<&'static str> {
    let reads = options.on(Pass::Await) || options.on(Pass::Iterators);
    let said = [(Pass::FilledLocals, FILLED), (Pass::FieldRefs, FIELD_REF)];
    (said.into_iter())
        .filter(|(pass, _)| reads && options.on(*pass))
        .map(|(_, words)| words)
        .collect()
}

impl Writer<'_> {
    /// The type an iterator method hands back, where its body yields and the project proves it hands back an enumerator: the generic enumerable or enumerator the enumerator is, else the plain one.
    // ⚠ The class of the enumerator is written nowhere once its `MoveNext` is the method's body:
    // the head names what the source declared, an interface the enumerator implements.
    pub(super) fn iterated(&self, body: &[tree::Stmt]) -> Option<String> {
        let mut yields = false;
        tree::each_sugar(body, &mut |sugar| {
            yields |= matches!(sugar, tree::Sugar::Yield { .. });
        });
        if !yields {
            return None;
        }
        let head = self.head;
        let proved = self
            .project
            .signatures
            .get(&FunctionKey::new(head.program, head.at))?;
        let Kind::Object(name) = &proved.result else {
            return None;
        };
        let facts = self.project.types.get(&TypeKey::of_name(name)?)?;
        let shown: Vec<String> = (facts.interfaces.iter())
            .map(|key| types::display(self.project, self.names, *key))
            .collect();
        let generic = |word: &str| {
            let prefix = format!("System.Collections.Generic.{word}<");
            (shown.iter())
                .find(|text| text.starts_with(&prefix))
                .cloned()
        };
        // The plain interface, by its name alone or under its namespace.
        let plain = |word: &str| {
            let under = format!(".{word}");
            (shown.iter())
                .find(|text| *text == word || text.ends_with(&under))
                .cloned()
        };
        generic("IEnumerable")
            .filter(|_| plain("IEnumerable").is_some())
            .or_else(|| generic("IEnumerator"))
            .or_else(|| plain("IEnumerable"))
            .or_else(|| plain("IEnumerator"))
    }
}

impl Writer<'_> {
    /// The variables `body` names only in what the source level writes as nothing: the compiler's code a state machine or an enumerator keeps out of sight.
    pub(super) fn out_of_sight(&self, body: &[tree::Stmt]) -> BTreeSet<Var> {
        if !(self.sharp && self.options.level == Level::Source) {
            return BTreeSet::new();
        }
        let mut all = BTreeSet::new();
        tree::each_simple(body, &mut |s| all.extend(s.targets().iter().copied()));
        tree::each_expr(body, &mut |top| named(top, &mut all));
        let mut shown = BTreeSet::new();
        self.shown_in(body, &mut shown);
        all.difference(&shown).copied().collect()
    }

    /// Notes each variable what the source level writes of `body` names.
    fn shown_in(&self, body: &[tree::Stmt], into: &mut BTreeSet<Var>) {
        let simple = |s: &crate::gta6::script::ir::Stmt, into: &mut BTreeSet<Var>| {
            into.extend(s.targets().iter().copied());
            s.each_expr(&mut |top| named(top, into));
        };
        for stmt in body {
            match stmt {
                tree::Stmt::Simple(s) => simple(s, into),
                tree::Stmt::If { cond, then, els } => {
                    named(cond, into);
                    self.shown_in(then, into);
                    self.shown_in(els, into);
                }
                tree::Stmt::While { cond, body } | tree::Stmt::DoWhile { body, cond } => {
                    named(cond, into);
                    self.shown_in(body, into);
                }
                tree::Stmt::For {
                    init,
                    cond,
                    step,
                    body,
                } => {
                    for s in init.iter().chain(step.iter()) {
                        simple(s, into);
                    }
                    if let Some(cond) = cond {
                        named(cond, into);
                    }
                    self.shown_in(body, into);
                }
                tree::Stmt::Switch { value, cases } => {
                    named(value, into);
                    for case in cases {
                        self.shown_in(&case.body, into);
                    }
                }
                tree::Stmt::Return(Some(e)) => named(e, into),
                tree::Stmt::Sugar(sugar) => {
                    // What an await or a yield written as one holds of the machine is written as nothing.
                    let bodies = match &**sugar {
                        tree::Sugar::Hidden(_) => continue,
                        tree::Sugar::Await { .. } => {
                            !(self.options.on(Pass::Await) && async_await::reading(sugar).is_some())
                        }
                        tree::Sugar::Yield { .. } => !self.options.on(Pass::Iterators),
                        _ => true,
                    };
                    let parts = sugar.parts();
                    // ⚠ A yield written as one writes the value it keeps and not where it keeps it.
                    let kept = matches!(&**sugar, tree::Sugar::Yield { .. }) && !bodies;
                    for s in parts.simples {
                        match s {
                            crate::gta6::script::ir::Stmt::Assign { value, .. }
                            | crate::gta6::script::ir::Stmt::Store { value, .. }
                            | crate::gta6::script::ir::Stmt::StoreBytes { value, .. }
                                if kept =>
                            {
                                named(value, into)
                            }
                            _ => simple(s, into),
                        }
                    }
                    for e in parts.exprs {
                        named(e, into);
                    }
                    if bodies {
                        for body in parts.bodies {
                            self.shown_in(body, into);
                        }
                    }
                }
                tree::Stmt::Return(None)
                | tree::Stmt::Break
                | tree::Stmt::Continue
                | tree::Stmt::Goto(_)
                | tree::Stmt::Label(_)
                | tree::Stmt::Unreachable => {}
            }
        }
    }
}

/// Notes each variable `top` names, by itself or by its address.
fn named(top: &Expr, into: &mut BTreeSet<Var>) {
    top.walk(&mut |e| {
        if let Expr::Var(var) | Expr::AddrOf { var, .. } = e {
            into.insert(*var);
        }
    });
}
