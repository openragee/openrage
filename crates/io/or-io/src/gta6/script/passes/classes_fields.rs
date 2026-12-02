//! The proof of a member by the fields every call hands a function first: a reference field of
//! the receiver a member was given, which the project types as holding objects of one class.

use std::collections::BTreeMap;

use crate::gta6::script::ir::{Expr, FunctionKey, Kind, TypeKey, Var};
use crate::gta6::script::project::{Member, Project, TypeFacts};

use super::{through, whole, REFERENCE};

/// The byte offset of the field of the receiver itself whose whole eight bytes a call's first argument loads.
pub(super) fn handed(args: &[Expr], receiver: Option<Var>) -> Option<u32> {
    let receiver = receiver?;
    match whole(args.first()?) {
        Expr::Load { ty, addr, offset } if ty.bytes() == REFERENCE && through(addr, receiver) => {
            Some(*offset)
        }
        _ => None,
    }
}

/// The script class held by the reference field at `offset` of `caller`'s receiver, where `caller` is a settled non-static class member and the project types the field as one script class.
// ⚠ A field's type is the most derived type the calls made on it are made as, so every object it
// holds is one of that type or of one made from it. The caller must be a member that takes a
// receiver, whose `this` is an object of its type or of one made from it: the field is that type's.
pub(super) fn field_type(
    project: &Project,
    members: &BTreeMap<FunctionKey, Member>,
    caller: FunctionKey,
    offset: u32,
) -> Option<TypeKey> {
    let member = members.get(&caller).filter(|member| !member.is_static)?;
    let class = project.types.get(&member.owner);
    if class.is_none_or(TypeFacts::is_value) {
        return None;
    }
    let field = project
        .field(member.owner, offset)
        .filter(|field| field.bytes == REFERENCE)?;
    let Kind::Object(name) = &field.kind else {
        return None;
    };
    TypeKey::of_name(name).filter(|ty| ty.builtin().is_none())
}

#[cfg(test)]
#[path = "classes_fields_tests.rs"]
mod tests;
