//! Reading back the use of a property and of an indexer, `x.P`, `x.P = v`, `x[i]` and `x[i] = v`,
//! as the printer writes a call of an accessor read as one.

use super::{
    assign, index_of, last_name, member, under_wide, Form, Held, ReparseError, Sk, EITHER,
};
use crate::gta6::script::ir::{Callee, Expr, ExprSugar, FunctionKey, TypeKey};
use crate::gta6::script::passes::classes::{self, Accessor};
use crate::gta6::script::Project;

/// The types followed up from a slot's type to the one a list names the slot on: no line is that long, and a ring of bases must end.
const MAX_BASES: usize = 64;

impl Held<'_> {
    /// The use of a property as the printer writes it: `x[i]` of `get_Item`, `x[i] = v` of `set_Item`, `x.P` and `x.P = v` of any other accessor, on a receiver or on the variable or the field whose address it is handed; `None` for a call of no accessor's name.
    // ⚠ Where the printer does not write the receiver's type it writes the call as it is: on the
    // address of a variable the call alone, and an indexer's on any receiver as the method.
    pub(super) fn property_use(
        &self,
        kind: ExprSugar,
        e: &Expr,
        d: u32,
    ) -> Result<Option<Sk>, ReparseError> {
        let (ExprSugar::Property, Expr::Call { callee, args, .. }) = (kind, e) else {
            return Ok(None);
        };
        let project = self.project.unwrap_or(Project::empty());
        let program = self.head.program;
        let Some((accessor, property)) =
            classes::called_accessor(callee, program, self.names, project)
        else {
            return Ok(None);
        };
        let (receiver, plain) = match args.first().map(under_wide) {
            Some(Expr::AddrOf { var, cell: 0 }) => {
                (Sk::Name(self.var(*var)), Some(self.call(callee, args, d)?))
            }
            Some(Expr::ByteOffset { addr, offset }) => match &**offset {
                Expr::Const(c) if c.bits > 0 && c.bits <= u64::from(u32::MAX) => {
                    (self.place(addr, c.bits as u32, false, d)?, None)
                }
                _ => return Ok(None),
            },
            Some(receiver) => {
                let receiver = self.sk(receiver, d)?;
                let method = match property == "Item" {
                    true => {
                        let mut passed = vec![receiver.clone()];
                        passed.extend(self.list(&args[1..], d)?);
                        let called = self.called_name(callee);
                        Some(Sk::Call {
                            name: called.clone(),
                            form: Form::Method(called),
                            args: passed,
                        })
                    }
                    false => None,
                };
                (receiver, method)
            }
            None => return Ok(None),
        };
        let read = match (accessor, property, args.as_slice()) {
            (Accessor::Get, "Item", [_, index]) => index_of(receiver, self.sk(index, d)?),
            (Accessor::Set, "Item", [_, index, value]) => {
                assign(index_of(receiver, self.sk(index, d)?), self.sk(value, d)?)
            }
            (Accessor::Get, _, [_]) => member(receiver, property),
            (Accessor::Set, _, [_, value]) => {
                assign(member(receiver, property), self.sk(value, d)?)
            }
            _ => return Ok(None),
        };
        Ok(Some(match plain {
            Some(plain) => Sk::Op(EITHER, vec![read, plain]),
            None => read,
        }))
    }

    /// The last part of the name the printer writes a call of a method under: the user's name for a slot or a script's function, else the listing's.
    // ⚠ As the printer's `called`: a slot is named on its type or on a base of it.
    pub(super) fn called_name(&self, callee: &Callee) -> String {
        let named = match callee {
            Callee::Virtual { ty, slot, .. } => {
                TypeKey::of_name(ty).and_then(|key| self.slot_named(key, *slot))
            }
            Callee::Local { at, .. } => {
                (self.names).function(FunctionKey::new(self.head.program, *at))
            }
            Callee::Import { program, at, .. } => {
                (self.names).function(FunctionKey::new(*program, *at))
            }
            _ => None,
        };
        named.unwrap_or_else(|| last_name(callee)).to_owned()
    }

    /// The name a list gives slot `slot` of `ty`, on the type or on a base of it.
    fn slot_named(&self, ty: TypeKey, slot: u32) -> Option<&str> {
        let mut ty = ty;
        for _ in 0..MAX_BASES {
            if let Some(name) = self.names.method(ty, slot) {
                return Some(name);
            }
            ty = self.project?.types.get(&ty)?.base?;
        }
        None
    }
}
