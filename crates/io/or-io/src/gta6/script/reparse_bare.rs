//! Reading back a member of the object a method runs on written by its name alone, as
//! `implied-this` writes it: a field by its offset, and a call of a method by its offset or slot.

use super::{Sk, OWN};
use crate::gta6::script::print::own_method;

/// A bare name in a method whose receiver `this` names, where it is a field by its offset: that field of the receiver, as `this.f_10` reads.
pub(super) fn own_field(this: Option<&str>, name: &str) -> Option<Sk> {
    let offset = super::field(name)?;
    let this = this?;
    Some(Sk::Op(
        "->",
        vec![Sk::Name(this.to_owned()), Sk::Num(offset, super::Lit::Int)],
    ))
}

/// What a bare name called in a method whose receiver `this` names is: `this.name` or the free function `name`, which C# tells by what the class declares and the reader holds against either.
pub(super) fn own_call(this: Option<&str>, callee: Sk) -> Sk {
    match (this, callee) {
        (Some(this), Sk::Name(name)) if own_method(&name) => {
            Sk::Op(OWN, vec![Sk::Name(this.to_owned()), Sk::Name(name)])
        }
        (_, callee) => callee,
    }
}

/// Whether `text`, a bare call's callee, is `held`: the free function of that name, or the method of that name of the receiver.
pub(super) fn same_own(held: &str, text: &[Sk]) -> bool {
    match text {
        [Sk::Name(this), Sk::Name(name)] => {
            held == name
                || held
                    .strip_suffix(name.as_str())
                    .and_then(|base| base.strip_suffix('.'))
                    == Some(this.as_str())
        }
        _ => false,
    }
}
