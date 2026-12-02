//! The proof of a member by the fields every call hands a function first: a reference field of
//! the receiver a member was given which the project types as holding objects of one class, or
//! the address (`ByteOffset`) of an embedded value-struct field of the receiver.

use std::collections::BTreeMap;

use crate::gta6::script::ir::{Expr, FunctionKey, Kind, TypeKey, Var};
use crate::gta6::script::project::{Member, Project};

use super::{through, whole, REFERENCE, STRUCT};

/// High bit set in `Carried::fields` offsets to distinguish an embedded value-struct field address (`ByteOffset`) from a reference field load (`Load`).
const VALUE_ADDR: u32 = 1 << 31;

/// The byte offset of the reference field of the receiver itself whose whole eight bytes a call's first argument loads.
pub(super) fn handed_ref(args: &[Expr], receiver: Option<Var>) -> Option<u32> {
    let receiver = receiver?;
    match whole(args.first()?) {
        Expr::Load { ty, addr, offset }
            if ty.bytes() == REFERENCE && through(addr, receiver) && *offset < VALUE_ADDR =>
        {
            Some(*offset)
        }
        _ => None,
    }
}

/// The encoded byte offset of a field of the receiver handed first to a call: either a loaded eight-byte reference field or the `ByteOffset` address of an embedded value-struct field.
pub(super) fn handed(args: &[Expr], receiver: Option<Var>) -> Option<u32> {
    if let Some(offset) = handed_ref(args, receiver) {
        return Some(offset);
    }
    let receiver = receiver?;
    match whole(args.first()?) {
        Expr::ByteOffset { addr, offset } if through(addr, receiver) => {
            let Expr::Const(c) = whole(offset) else {
                return None;
            };
            let off = u32::try_from(c.bits).ok().filter(|off| *off < VALUE_ADDR)?;
            Some(off | VALUE_ADDR)
        }
        _ => None,
    }
}

/// The script type of the field at `encoded` of `caller`'s receiver, where `caller` is a settled non-static member: a script class for a reference load, or a script value struct for a `ByteOffset` field address.
// ⚠ A field's type is the most derived type the calls made on it are made as, so every object it
// holds is one of that type or of one made from it. The caller must be a member that takes a
// receiver, whose `this` is an object of its type or of one made from it: the field is that type's.
pub(super) fn field_type(
    project: &Project,
    members: &BTreeMap<FunctionKey, Member>,
    caller: FunctionKey,
    encoded: u32,
) -> Option<TypeKey> {
    let member = members.get(&caller).filter(|member| !member.is_static)?;
    if !project.types.contains_key(&member.owner) {
        return None;
    }
    if encoded & VALUE_ADDR != 0 {
        let offset = encoded & !VALUE_ADDR;
        let field = project.field(member.owner, offset)?;
        let Kind::Value { ty: name, .. } = &field.kind else {
            return None;
        };
        let key = TypeKey::of_name(name).filter(|ty| ty.builtin().is_none())?;
        return project
            .types
            .get(&key)
            .is_some_and(|facts| facts.is_value() && facts.flags & STRUCT != 0)
            .then_some(key);
    }
    let field = project
        .field(member.owner, encoded)
        .filter(|field| field.bytes == REFERENCE)?;
    let Kind::Object(name) = &field.kind else {
        return None;
    };
    TypeKey::of_name(name).filter(|ty| ty.builtin().is_none())
}

#[cfg(test)]
#[path = "classes_fields_tests.rs"]
mod tests;
