//! The use of a property and of an indexer, `x.P`, `x.P = v`, `x[i]` and `x[i] = v`, and the
//! declaration of an indexer: a getter of `Item` with the setter it is paired with.

use crate::gta6::script::class::{Class, Method};
use crate::gta6::script::ir::{Callee, Expr, ExprSugar, Kind, Var};
use crate::gta6::script::passes::classes::{self, Accessor};
use crate::gta6::script::{Context, Pass};

use super::{bits, Writer, POSTFIX};

impl Writer<'_> {
    /// The accessor and the property a call read as a property's use is written under.
    fn accessed(&self, callee: &Callee) -> Option<(Accessor, String)> {
        let program = self.head.program;
        let (accessor, property) =
            classes::called_accessor(callee, program, self.names, self.project)?;
        Some((accessor, property.to_owned()))
    }

    /// The use of a property a call read as one is: `x[i]` of `get_Item`, `x[i] = v` of `set_Item`, `x.P` or `x.P = v` of any other accessor, on its receiver or on the variable or the field whose address it is handed; `None` for a call of no accessor's name.
    // ⚠ `x[i]` reads alike of an array, a buffer and an indexer, and `x.P` of a value's own type:
    // where the receiver's type is not written, the call is written as the call it is.
    pub(super) fn property_use(&mut self, e: &Expr) -> Option<(String, u8)> {
        let Expr::Call { callee, args, .. } = e else {
            return None;
        };
        let (accessor, property) = self.accessed(callee)?;
        let receiver = match args.first().map(bits) {
            Some(Expr::AddrOf { var, cell: 0 }) => {
                if !value_kind(&self.kind_of(&Expr::Var(*var))) {
                    return Some(self.readable_call(callee, args));
                }
                self.var(*var)
            }
            Some(Expr::ByteOffset { addr, offset }) => match &**offset {
                Expr::Const(c) if c.bits > 0 && c.bits <= u64::from(u32::MAX) => {
                    self.place(addr, c.bits as u32, false).0
                }
                _ => return None,
            },
            Some(receiver) => {
                let typed = match self.kind_of(receiver) {
                    Kind::Object(ref name) => !matches!(
                        name.as_str(),
                        "System.Object" | "System.Delegate" | "System.MulticastDelegate"
                    ),
                    Kind::Value { .. } => true,
                    _ => false,
                };
                let text = self.expr(receiver, POSTFIX);
                if property == "Item" && !typed {
                    let passed = self.arguments(callee, args, 1);
                    let called = self.called(callee);
                    return Some((format!("{text}.{called}({passed})"), POSTFIX));
                }
                text
            }
            None => return None,
        };
        match (accessor, property.as_str(), args.as_slice()) {
            (Accessor::Get, "Item", [_, _]) => {
                let index = self.arguments(callee, args, 1);
                Some((format!("{receiver}[{index}]"), POSTFIX))
            }
            (Accessor::Set, "Item", [_, _, _]) => {
                let index = self.arguments(callee, &args[..2], 1);
                // The value as the parameter that takes it is given it, as a call writes it.
                let value = self.arguments(callee, args, 2);
                Some((format!("{receiver}[{index}] = {value}"), 0))
            }
            (Accessor::Get, _, [_]) => Some((format!("{receiver}.{property}"), POSTFIX)),
            (Accessor::Set, _, [_, value]) => {
                let value = self.value(value);
                Some((format!("{receiver}.{property} = {value}"), 0))
            }
            _ => None,
        }
    }

    /// A setter's use that is a whole statement: `x.P = v` or `x[i] = v`, which C# takes for a statement as it stands.
    pub(super) fn property_set(&mut self, e: &Expr) -> Option<String> {
        let Expr::Sugar {
            kind: ExprSugar::Property,
            e: inner,
        } = e
        else {
            return None;
        };
        let Expr::Call { callee, .. } = &**inner else {
            return None;
        };
        if !self.sharp || self.old || !self.options.on(Pass::Properties) {
            return None;
        }
        let (Accessor::Set, _) = self.accessed(callee)? else {
            return None;
        };
        Some(self.sugared(ExprSugar::Property, inner).0)
    }
}

/// Whether a variable of `kind` is written with a type a value's accessor may be read on: a value's or a reference's, never a pointer's or one of no proved kind.
pub(super) fn value_kind(kind: &Kind) -> bool {
    !matches!(kind, Kind::Unknown | Kind::Pointer)
}

/// Which part of an indexer a member of a class is written as.
pub(crate) enum IndexerPart<'m> {
    /// No indexer's accessor: written as its role says.
    Not,
    /// The getter, written as the indexer with the setter it is paired with, if any.
    Getter(Option<&'m Method>),
    /// The setter of a getter written already.
    Setter,
}

/// The part of an indexer `method` of `class` is written as, by the pairs the classes pass made.
pub(crate) fn indexer_part<'m>(
    class: &'m Class,
    method: &Method,
    cx: &Context<'_>,
) -> IndexerPart<'m> {
    if !(cx.options.on(Pass::Properties) && cx.options.on(Pass::Accessors)) {
        return IndexerPart::Not;
    }
    let at = method.function.head.at;
    for (getter, setter) in classes::indexer_pairs(&class.methods, cx.project) {
        let getter_at = class.methods[getter].function.head.at;
        if getter_at == at {
            return IndexerPart::Getter(setter.map(|n| &class.methods[n]));
        }
        if setter.is_some_and(|n| class.methods[n].function.head.at == at) {
            return IndexerPart::Setter;
        }
    }
    IndexerPart::Not
}

/// Writes `getter` and `setter`, members of the class named `class`, as one indexer `depth` levels in: `T this[I i] { get { .. } set { .. } }`.
pub(crate) fn indexer(
    out: &mut String,
    getter: &Method,
    setter: Option<&Method>,
    class: &str,
    depth: usize,
    cx: &Context<'_>,
) {
    let fixed = match (getter.slot, getter.overrides) {
        (Some(_), true) => "override ",
        (Some(_), false) => "virtual ",
        _ => "",
    };
    let mut writer = Writer::in_context(out, cx, &getter.function.head);
    writer.depth = depth;
    writer.this = Some(Var::Param(0));
    let body = getter.function.body.as_slice();
    let index = writer.params(body);
    let ty = writer.returned();
    writer.headed(format!("{fixed}{ty} this[{index}]"), class);
    writer.line(0, "{");
    writer.line(1, "get");
    writer.line(1, "{");
    writer.block(body, 2);
    writer.line(1, "}");
    if let Some(setter) = setter {
        let mut writer = Writer::in_context(out, cx, &setter.function.head);
        writer.depth = depth;
        writer.this = Some(Var::Param(0));
        writer.setter = Some(Var::Param(getter.function.head.params));
        // A handle a native takes is declared as one, as `params` reads it off the getter.
        writer.handles = writer.native_handles(&setter.function.body);
        let slot = format!("func_{:06X}", setter.function.head.at);
        writer.line(1, &format!("set // {slot}"));
        writer.line(1, "{");
        writer.block(&setter.function.body, 2);
        writer.line(1, "}");
    }
    let mut writer = Writer::in_context(out, cx, &getter.function.head);
    writer.depth = depth;
    writer.line(0, "}");
}

/// Each member of `classes`, nested ones too, that the export writes as a property's or an indexer's accessor, with the parameter a setter's value is `value` of.
#[cfg(test)]
pub(crate) fn declared_accessors<'m>(
    classes: &'m [Class],
    cx: &Context<'_>,
) -> Vec<(&'m crate::gta6::script::tree::Function, Option<Var>)> {
    use super::members::written_role;
    use crate::gta6::script::class::Role;
    let mut found = Vec::new();
    let mut open: Vec<&Class> = classes.iter().collect();
    while let Some(class) = open.pop() {
        open.extend(&class.nested);
        for method in &class.methods {
            let f = &method.function;
            match (indexer_part(class, method, cx), written_role(method)) {
                (IndexerPart::Getter(setter), _) => {
                    found.push((f, None));
                    found.extend(setter.map(|s| (&s.function, Some(Var::Param(f.head.params)))));
                }
                (IndexerPart::Setter, _) => {}
                (IndexerPart::Not, Role::Getter) => found.push((f, None)),
                (IndexerPart::Not, Role::Setter) => {
                    let received = u32::from(!method.is_static && f.head.params > 0);
                    found.push((f, Some(Var::Param(received))));
                }
                (IndexerPart::Not, _) => {}
            }
        }
    }
    found
}

#[cfg(test)]
mod tests;
