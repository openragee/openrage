//! What a natives list's types say the printer may write, where `native-types` is on: a native's
//! result as the kind the list states, so that no cast says its kind again and a truth is tested
//! bare.

// ⚠ Each spelling here changes the text and never the tree: a native writes a whole cell, and
// the list is another title's claim of what the cell holds, so the code's own casts and tests
// stay in the function where the read-back and the before/after check hold them.

use std::collections::HashMap;

use crate::gta6::script::ir::{BinOp, Callee, Const, Expr, ExprSugar, Kind, TypeKey, Var};
use crate::gta6::script::names::NativeParameter;
use crate::gta6::script::{passes, tree, Pass};

use super::{bits, cells_of, flat_cells, is_zero, kind_bytes, Writer, POSTFIX, UNARY};

/// What a header says of the kinds a natives list states, where `native-types` is on and the list states any.
pub(super) const STATED: &str = "a native's parameters and result are of the types the natives \
                                 list states, where each argument fills the cells its type takes \
                                 in the code: the list's statement, which may be another title's, \
                                 and no proof; a cast or a test against zero of 32 bits that would \
                                 say a stated result's kind again is not written, ref x hands a \
                                 native the address of x where x holds what the stated pointer \
                                 reaches, and a local declared Ped, Vehicle or another handle the \
                                 list names is given only such handles, an Entity where two of \
                                 the world's kinds";

/// What a header says of a vector's members, where `native-types` is on.
pub(super) const MEMBERS: &str = "v.X, v.Y and v.Z are the floats at bytes 0, 4 and 8 of a \
                                  Vector3 v, written so where they are read as floats";

impl Writer<'_> {
    /// The kind a natives list states of what a native call yields in its cells, where `native-types` is on.
    pub(super) fn native_result(&self, callee: &Callee, returns: Option<u32>) -> Option<Kind> {
        if !(self.sharp && self.options.on(Pass::NativeTypes)) {
            return None;
        }
        let Callee::Native { hash, .. } = callee else {
            return None;
        };
        let result = self.names.native_signature(*hash)?.result.as_ref()?;
        let held = result.cells > 0 && returns == Some(result.cells);
        // ⚠ No reference: one is tested against `null` at any width, which the code's own proves.
        let named = !matches!(result.kind, Kind::Unknown | Kind::String | Kind::Pointer);
        (held && named).then(|| result.kind.clone())
    }

    /// Whether `e` is a native's call a list states a number of one cell of, which no instruction proves the whole cell of.
    // ⚠ The list does not say what the native leaves in the cell's upper half: a test of the
    // whole cell keeps its width.
    pub(super) fn stated_number(&self, e: &Expr) -> bool {
        let Expr::Call {
            callee, returns, ..
        } = e
        else {
            return false;
        };
        let stated = self.native_result(callee, *returns);
        stated.is_some_and(|kind| kind != Kind::Bool && *returns == Some(1))
    }

    /// `f(x) != 0` and `f(x) == 0` of a native a list states a `BOOL` of, as `f(x)` and `!f(x)`, and of one it states a number of 32 bits of, without the cast of 32 bits the code tests the number under.
    // ⚠ A truth is zero or not at any width; a number of 32 bits only under a test of its 32 bits,
    // as the list does not say what the native leaves in the cell's upper half.
    pub(super) fn stated_truth(
        &mut self,
        op: BinOp,
        at: &Kind,
        l: &Expr,
        r: &Expr,
    ) -> Option<(String, u8)> {
        if !matches!(op, BinOp::Eq | BinOp::Ne) || !is_zero(r) {
            return None;
        }
        let (mut call, mut narrowest) = (bits(l), kind_bytes(at).unwrap_or(8));
        while let Expr::Cast { to, e } = call {
            if !to.kind().is_integer() {
                return None;
            }
            narrowest = narrowest.min(to.bytes());
            call = bits(e);
        }
        let Expr::Call {
            callee, returns, ..
        } = call
        else {
            return None;
        };
        let p = op.precedence();
        match self.native_result(callee, *returns)? {
            Kind::Bool => Some(match op {
                BinOp::Ne => (self.expr(call, POSTFIX), POSTFIX),
                _ => (format!("!{}", self.expr(call, POSTFIX)), UNARY),
            }),
            Kind::I32 | Kind::Hash if narrowest == 4 => {
                Some((format!("{} {} 0", self.expr(call, p), op.symbol()), p))
            }
            _ => None,
        }
    }
}

impl Writer<'_> {
    /// The parameters a natives list states of a native's call, where every argument fills the cells of its own.
    // ⚠ An argument one cell off is another parameter's.
    fn fitted(&self, callee: &Callee, args: &[Expr]) -> Option<&[NativeParameter]> {
        let Callee::Native { hash, .. } = callee else {
            return None;
        };
        let params = self.names.native_signature(*hash)?.params.as_ref()?;
        let fits = params.len() == args.len()
            && (params.iter().zip(args))
                .all(|(p, arg)| cells_of(arg, self.head) == Some(p.ty.cells));
        fits.then_some(params.as_slice())
    }

    /// How argument `n` of a native's call is written where the list states its parameter, where `native-types` is on: by [`Writer::native_reference`], else a vector's member a stated `float` is handed.
    pub(super) fn native_argument(
        &mut self,
        callee: &Callee,
        args: &[Expr],
        n: usize,
    ) -> Option<String> {
        if let Some(reference) = self.native_reference(callee, args, n) {
            return Some(reference);
        }
        if self.fitted(callee, args)?.get(n)?.ty.kind != Kind::F32 {
            return None;
        }
        // ⚠ A stated `float` reads the cell's low 32 bits: how an integer cast widened them says nothing.
        let mut arg = bits(args.get(n)?);
        while let Expr::Cast { to, e } = arg {
            if to.bytes() < 4 || to.kind().is_float() {
                return None;
            }
            arg = bits(e);
        }
        self.vector_component(arg).map(|(text, _)| text)
    }

    /// `ref x` for the address of a variable, or of a field of an object, a native takes as a pointer the list states the pointee of, where the variable or the field holds as many bytes as the native reaches through it and its declared type matches the `ref` parameter.
    pub(super) fn native_reference(
        &mut self,
        callee: &Callee,
        args: &[Expr],
        n: usize,
    ) -> Option<String> {
        if !(self.sharp && self.options.on(Pass::NativeTypes)) {
            return None;
        }
        let pointee = self
            .fitted(callee, args)?
            .get(n)?
            .ty
            .pointee
            .as_ref()?
            .clone();
        let reached = match pointee {
            Kind::Bool | Kind::I32 | Kind::F32 | Kind::Hash => 4,
            Kind::Vector => 12,
            Kind::Handle => 16,
            _ => return None,
        };
        let (arg, sugar_owner) = match args.get(n)? {
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e,
            } if self.options.on(Pass::Fields) => (&**e, Some(*owner)),
            other => (other, None),
        };
        match arg {
            Expr::AddrOf { var, cell: 0 } => {
                let held = flat_cells(&Expr::Var(*var), self.head)? * 8;
                let kind = self.head.vars.get(var).map_or(&Kind::Unknown, |i| &i.kind);
                (reached <= held && matches_pointee(kind, &pointee))
                    .then(|| format!("ref {}", self.var(*var)))
            }
            // A field of an object or value, of the bytes and kind the layouts state.
            Expr::ByteOffset { addr, offset } => {
                let Expr::Const(c) = &**offset else {
                    return None;
                };
                let at = u32::try_from(c.bits).ok()?;
                if let Some(owner) = sugar_owner {
                    let field = self.project.field(owner, at)?;
                    if reached > field.bytes || !matches_pointee(&field.kind, &pointee) {
                        return None;
                    }
                    let base = self.field_base(addr);
                    if base.ends_with("->") {
                        return None;
                    }
                    let name = self.field_name(Some(owner), at);
                    return Some(format!("ref {base}{name}"));
                }
                let Expr::Var(var) = &**addr else {
                    return None;
                };
                let ty = match &self.head.vars.get(var)?.kind {
                    Kind::Object(ty) => TypeKey::of_name(ty)?,
                    _ => return None,
                };
                let field = self.project.field(ty, at)?;
                (reached <= field.bytes && matches_pointee(&field.kind, &pointee))
                    .then(|| format!("ref {}", self.place(addr, at, false).0))
            }
            _ => None,
        }
    }
}

/// Whether a variable or field declared with `kind` has a C# type compatible with a native's `ref` parameter for `pointee` (untyped `Cell`/`Bytes4` stays `ref` for 4-byte scalars so fields avoid `&obj.f_N` / CS0212).
fn matches_pointee(kind: &Kind, pointee: &Kind) -> bool {
    match pointee {
        Kind::Bool => matches!(kind, Kind::Bool | Kind::Unknown),
        Kind::I32 => matches!(kind, Kind::I32 | Kind::Unknown),
        Kind::F32 => matches!(kind, Kind::F32 | Kind::Unknown),
        Kind::Hash => matches!(kind, Kind::Hash | Kind::U32 | Kind::Unknown),
        Kind::Vector => *kind == Kind::Vector,
        Kind::Handle => *kind == Kind::Handle,
        _ => false,
    }
}

impl Writer<'_> {
    /// `0` for a zero of the kind `Hash`, where `native-types` is on: zero is no name's hash.
    pub(super) fn stated_zero(&self, c: &Const) -> Option<String> {
        let zero = c.kind == Kind::Hash && c.bits as u32 == 0;
        (zero && self.options.on(Pass::NativeTypes)).then(|| "0".to_owned())
    }

    /// A native's stated result stored whole into a cell, as the native wrote the cell: no `(long)` says a sign the list does not state.
    pub(super) fn stored_whole(&mut self, value: &Expr) -> Option<String> {
        let Expr::Call {
            callee, returns, ..
        } = value
        else {
            return None;
        };
        self.native_result(callee, *returns)?;
        Some(self.expr(value, 0))
    }

    /// `v = f().X` for a float variable given the four bytes at 0, 4 or 8 of a `Vector3`: a float's bits are the float.
    pub(super) fn member_taken(&mut self, target: Var, value: &Expr) -> Option<String> {
        let float = self
            .head
            .vars
            .get(&target)
            .is_some_and(|i| i.kind == Kind::F32);
        float
            .then(|| self.vector_component(value))
            .flatten()
            .map(|(text, _)| text)
    }
}

/// The member of a `Vector3` that holds the float at byte `offset` of it.
pub(crate) fn axis(offset: u64) -> Option<&'static str> {
    match offset {
        0 => Some("X"),
        4 => Some("Y"),
        8 => Some("Z"),
        _ => None,
    }
}

impl Writer<'_> {
    /// `v.X`, `v.Y` or `v.Z` for the four bytes at 0, 4 or 8 of a `Vector3` variable or of a native's result a list states a `Vector3` of, where they are read as a float.
    // ⚠ Only as a float: the same bytes read as an integer, compared or moved are bits, and stay a field.
    pub(super) fn vector_component(&mut self, e: &Expr) -> Option<(String, u8)> {
        if !(self.sharp && self.options.on(Pass::NativeTypes)) {
            return None;
        }
        let Expr::ExtractBytes {
            value,
            offset,
            bytes: 4,
        } = e
        else {
            return None;
        };
        let vector = match &**value {
            Expr::Var(var) => (self.head.vars.get(var)).is_some_and(|i| i.kind == Kind::Vector),
            Expr::Call {
                callee, returns, ..
            } => self.native_result(callee, *returns) == Some(Kind::Vector),
            _ => false,
        };
        let axis = axis(u64::from(*offset)).filter(|_| vector)?;
        Some((format!("{}.{axis}", self.expr(value, POSTFIX)), POSTFIX))
    }
}

impl Writer<'_> {
    /// The type a natives list names of each local handle of `body` whose every value comes from a native the list states that type of, copied or not, or is zero.
    pub(super) fn native_handles(&self, body: &[tree::Stmt]) -> HashMap<Var, String> {
        if !(self.sharp && self.options.on(Pass::NativeTypes)) {
            return HashMap::new();
        }
        passes::names::stated::handle_types(body, self.head, self.names, true)
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
#[path = "print_natives_tests.rs"]
mod tests;
