//! What makes the readable form true C#: a literal by its kind, an operator typed as C# types
//! it, and the names a function, a method and a field are written under.
//!
//! ⚠ Each spelling here is of one node and changes nothing of what the node says. Where a rule
//! does not plainly hold, the text stays as the printer always wrote it.

use std::fmt::Write;

use crate::ir::{BinOp, Callee, Const, Expr, ExprSugar, FunctionKey, Kind, Scalar, TypeKey, Var};
use crate::names::NativeType;
use crate::Pass;

use super::{
    bits, callee_name, cells_of, flat_cells, is_zero, readable_const, reread, wrap, Writer,
    POSTFIX, UNARY,
};

/// The base types a name is looked for on: no hierarchy is that deep, and a ring of bases must end.
pub(super) const MAX_BASES: usize = 64;

/// The C# keyword of a .NET primitive type, by the name a program states for it.
// A table of the language's own words: it holds no name of the game.
pub(super) fn keyword(name: &str) -> Option<&'static str> {
    Some(match name {
        "System.Boolean" => "bool",
        "System.Byte" => "byte",
        "System.SByte" => "sbyte",
        "System.Int16" => "short",
        "System.UInt16" => "ushort",
        "System.Int32" => "int",
        "System.UInt32" => "uint",
        "System.Int64" => "long",
        "System.UInt64" => "ulong",
        "System.Single" => "float",
        "System.Double" => "double",
        "System.Char" => "char",
        "System.String" => "string",
        "System.Object" => "object",
        _ => return None,
    })
}

/// The binary operator C# has a type declare under a method of this name.
pub(super) fn operator(name: &str) -> Option<BinOp> {
    Some(match name {
        "op_Equality" => BinOp::Eq,
        "op_Inequality" => BinOp::Ne,
        "op_Addition" => BinOp::Add,
        "op_Subtraction" => BinOp::Sub,
        "op_Multiply" => BinOp::Mul,
        "op_Division" => BinOp::Div,
        "op_Modulus" => BinOp::Rem,
        "op_LessThan" => BinOp::Lt,
        "op_LessThanOrEqual" => BinOp::Le,
        "op_GreaterThan" => BinOp::Gt,
        "op_GreaterThanOrEqual" => BinOp::Ge,
        _ => return None,
    })
}

/// Whether a 32-bit number is written in decimal: a small one, or a count of hundreds below 2^24.
// A hash is a count of hundreds below 2^24 one time in 25,600; such a one shows in decimal, bit for bit.
fn decimal(value: i32) -> bool {
    let size = value.unsigned_abs();
    size <= 0x1_0000 || (size < 0x100_0000 && value % 100 == 0)
}

/// A constant as the C# literal of its kind, which reads back to the same bits.
pub(super) fn literal(c: &Const) -> String {
    literal_with(c, true)
}

/// [`literal`], a negative `int` in hex said `unchecked` where `unchecked`, as `file-class` writes it, else as of old.
pub(super) fn literal_with(c: &Const, unchecked: bool) -> String {
    match c.kind {
        Kind::I32 => {
            let value = c.bits as i32;
            match decimal(value) {
                true => value.to_string(),
                false if value >= 0 => format!("0x{:08X}", value as u32),
                // ⚠ Eight hex digits with the top bit set are a `uint` to C#: the cast says they
                // are an `int`, which a constant takes only unchecked.
                false if unchecked => format!("unchecked((int)0x{:08X})", value as u32),
                false => format!("(int)0x{:08X}", value as u32),
            }
        }
        Kind::U32 if (c.bits as u32) < 0x8000_0000 && decimal(c.bits as i32) => {
            (c.bits as u32).to_string()
        }
        Kind::Hash => format!("0x{:08X}", c.bits as u32),
        // A negative int widened with its sign into a cell is that int, which C# takes unchecked.
        Kind::I64 | Kind::U64 | Kind::Unknown
            if unchecked && c.bits >> 32 == 0xFFFF_FFFF && (c.bits as i32) < -0x1_0000 =>
        {
            format!("unchecked((int)0x{:08X})", c.bits as u32)
        }
        Kind::I64 | Kind::U64 | Kind::Unknown
            if c.bits < 0x100_0000 && c.bits.is_multiple_of(100) =>
        {
            c.bits.to_string()
        }
        Kind::F32 => {
            let value = c.as_f32();
            match (value.is_nan(), value.is_finite()) {
                // No literal spells a NaN: it keeps its bits.
                (true, _) => format!("float_bits(0x{:08X})", c.bits as u32),
                (false, true) => format!("{value:?}f"),
                (false, false) if value > 0.0 => "float.PositiveInfinity".to_owned(),
                (false, false) => "float.NegativeInfinity".to_owned(),
            }
        }
        Kind::F64 => {
            let value = c.as_f64();
            match (value.is_nan(), value.is_finite()) {
                (true, _) => format!("double_bits(0x{:016X}UL)", c.bits),
                (false, true) => format!("{value:?}"),
                (false, false) if value > 0.0 => "double.PositiveInfinity".to_owned(),
                (false, false) => "double.NegativeInfinity".to_owned(),
            }
        }
        _ => readable_const(c),
    }
}

/// An `int` constant as the eight hex digits of its bits with no cast, for a place that takes 32 bits; `None` where its literal has no cast.
// ⚠ Only for a constant of kind `I32`: one of a 64-bit kind is a whole cell, and the cast is what says its upper half.
pub(super) fn narrow_literal(c: &Const) -> Option<String> {
    let value = c.bits as i32;
    let cast = c.kind == Kind::I32 && value < 0 && !decimal(value);
    cast.then(|| format!("0x{:08X}", value as u32))
}

/// Wraps a high-bit 32-bit hex literal (`0x80000000..=0xFFFFFFFF`, which C# types as `uint`) in `unchecked((int)...)` for an `int` target, preserving any trailing `/* ... */` comment.
pub(super) fn unchecked_int(text: String) -> String {
    let (head, tail) = match text.split_once(" /*") {
        Some((head, tail)) => (head, Some(tail)),
        None => (text.as_str(), None),
    };
    let Some(hex) = head.strip_prefix("0x") else {
        return text;
    };
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return text;
    }
    let Ok(bits) = u64::from_str_radix(hex, 16) else {
        return text;
    };
    if bits > i32::MAX as u64 && bits <= u32::MAX as u64 {
        match tail {
            Some(tail) => format!("unchecked((int){head}) /*{tail}"),
            None => format!("unchecked((int){head})"),
        }
    } else {
        text
    }
}

/// The float whose bits a 32-bit integer constant is, where that float is a round one: of few digits and of a size a script states.
// ⚠ Said beside the constant and never in its place: the bits alone prove no kind.
pub(super) fn round_float(c: &Const) -> Option<f32> {
    let low = c.bits as u32;
    let half = c.bits >> 32;
    let widened = half == 0 || (half == 0xFFFF_FFFF && low >> 31 == 1);
    let exponent = (low >> 23) & 0xFF;
    let round = (100..=150).contains(&exponent) && low & 0x7FF == 0;
    (c.kind.is_integer() || c.kind == Kind::Unknown)
        .then_some(f32::from_bits(low))
        .filter(|_| widened && round)
}

/// The float a 32-bit constant of no proved kind most likely is: a round one, or one a few decimal digits write.
// ⚠ A reading of the bits and no proof: a number may be such a float by accident. Written in the
// constant's place only where `floats` is on and the constant stands alone, and never for a hash.
pub(super) fn likely_float(c: &Const) -> Option<f32> {
    if c.kind == Kind::Hash {
        return None;
    }
    if let Some(float) = round_float(c) {
        return Some(float);
    }
    let low = c.bits as u32;
    let half = c.bits >> 32;
    let widened = half == 0 || (half == 0xFFFF_FFFF && low >> 31 == 1);
    let own = c.kind.is_integer() || c.kind == Kind::Unknown;
    let sized = (100..=150).contains(&((low >> 23) & 0xFF));
    if !(own && widened && sized) {
        return None;
    }
    let float = f32::from_bits(low);
    // The shortest digits that give the float back: `0.3`, `1.91`, never a tail of noise.
    let written = format!("{:?}", float.abs());
    let digits = written.trim_start_matches(['0', '.']).replace('.', "");
    let short = !written.contains('e') && digits.trim_end_matches('0').len() <= FLOAT_DIGITS;
    short.then_some(float)
}

/// The decimal digits a float of no proved kind is written by at most, to be read as one.
const FLOAT_DIGITS: usize = 4;

/// The literal of the float a float parameter reads the bits of `c` as, where `c` is a constant of no float kind of its own whose 32 bits are a float of a size a script states.
// ⚠ Only for a constant a float parameter takes: what takes it says the kind, never the bits.
fn taken_float(c: &Const) -> Option<String> {
    let low = c.bits as u32;
    let half = c.bits >> 32;
    let widened = half == 0 || (half == 0xFFFF_FFFF && low >> 31 == 1);
    // Between 2^-27 and 2^24, and so never a NaN, an infinity or a number below the normal ones.
    let sized = (100..=150).contains(&((low >> 23) & 0xFF));
    let own = c.kind.is_integer() || c.kind == Kind::Unknown;
    (own && widened && sized).then(|| literal(&Const::f32(f32::from_bits(low))))
}

/// The kind a natives list's parameter of this type is to a constant or to zero cells handed it, and the cells it takes.
// ⚠ The cells are the signature's, which the kinds pass reads too, so that a list fits a call
// here exactly where it fits it there.
fn listed_param(ty: &NativeType) -> (Kind, u32) {
    let kind = match (&ty.kind, ty.cells) {
        (Kind::Vector | Kind::Handle, 2) | (Kind::F32, 1) => ty.kind.clone(),
        _ => Kind::Unknown,
    };
    (kind, ty.cells)
}

/// Whether a value of `kind` fills 32 bits and no more, so that the sign a constant is widened with says nothing to what holds it.
pub(super) fn narrow_kind(kind: &Kind) -> bool {
    matches!(kind, Kind::I32 | Kind::U32 | Kind::Hash | Kind::F32)
}

/// A C# string literal that keeps to its line: every character a line could end at is escaped.
// Never `\x`, whose length C# does not fix.
pub(super) fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\0' => out.push_str("\\0"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' '
                || ('\u{7F}'..='\u{9F}').contains(&c)
                || matches!(c, '\u{2028}' | '\u{2029}') =>
            {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The constant `e` prints as: the constant itself, or the one the readings around it make of it.
pub(super) fn folded(e: &Expr) -> Option<Const> {
    match e {
        Expr::Const(c) => Some(c.clone()),
        Expr::Cast { to, e: under } => {
            let mut inner = &**under;
            while let Expr::Cast { to: below, e } = inner {
                if below.bytes() < to.bytes() {
                    return None;
                }
                inner = &**e;
            }
            match inner {
                Expr::Const(c) => Some(reread(*to, c)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The constant `e` is where its 32 bits print as hex with the top bit set, which C# reads as a `uint`.
fn high(e: &Expr) -> Option<Const> {
    let c = folded(e)?;
    let low = c.bits as u32;
    let hex = match c.kind {
        Kind::U32 | Kind::Hash => true,
        Kind::I32 => !decimal(low as i32),
        _ => false,
    };
    let kind = match c.kind {
        Kind::Hash => Kind::Hash,
        _ => Kind::U32,
    };
    let bits = u64::from(low);
    (hex && low >> 31 == 1).then_some(Const { bits, kind })
}

impl Writer<'_> {
    /// A constant's text and the strength it binds at: a sign or a cast in front makes it a unary expression.
    pub(super) fn constant(&self, c: &Const) -> (String, u8) {
        if !self.sharp {
            return super::constant(c);
        }
        // ⚠ A constant the names pass left the kind `Hash`; under `hash-values` any number a
        // list's text hashes to, which may be one by accident and is said so in the header.
        let vouched = c.kind == Kind::Hash && self.options.on(Pass::HashText);
        let named = match (vouched, self.listed(c)) {
            (_, true) => self.names.likely_text(c.bits as u32),
            (true, false) => self.names.text(c.bits as u32),
            (false, false) => None,
        };
        let text = match named {
            Some(text) => format!("Hash({})", string(text)),
            None => {
                let unchecked = self.options.on(Pass::FileClass);
                (self.stated_zero(c).or_else(|| self.sentinel(c)))
                    .unwrap_or_else(|| literal_with(c, unchecked))
            }
        };
        // ⚠ Never a kind: the bits of a round float a constant of no proved kind holds are said beside it.
        let text = match round_float(c).filter(|_| {
            text.trim_end_matches(')')
                .ends_with(&format!("0x{:08X}", c.bits as u32))
        }) {
            Some(float) => format!("{text} /* {float:?}f */"),
            None => text,
        };
        let binds = match text.starts_with('-') || text.starts_with('(') {
            true => UNARY,
            false => POSTFIX,
        };
        (text, binds)
    }

    /// Whether `c` is a number of 32 bits a list holds a text for, where `hash-values` is on: one large enough to be no count, no flag and no enum's value.
    // ⚠ A reading of the value: 65,536 and above, below the 65,536 that end in every bit set,
    // as the names pass asks of a hash it vouches for. A 64-bit constant is never one.
    pub(super) fn listed(&self, c: &Const) -> bool {
        if !(self.sharp && self.options.on(Pass::HashValues)) {
            return false;
        }
        let (half, low) = (c.bits >> 32, c.bits as u32);
        let narrow = half == 0 || (half == 0xFFFF_FFFF && low >> 31 == 1);
        let plain = matches!(c.kind, Kind::I32 | Kind::U32 | Kind::Unknown | Kind::Hash);
        let sized = (0x1_0000..0xFFFF_0000).contains(&low);
        narrow && plain && sized && self.names.likely_text(low).is_some()
    }

    /// Whether `e` is a call's one-cell result of no proved kind, where `tests` is on: what a test against zero is written bare for.
    pub(super) fn unproved_result(&self, e: &Expr) -> bool {
        if !(self.sharp && self.options.on(Pass::Tests)) {
            return false;
        }
        let mut call = bits(e);
        while let Expr::Sugar { e: inner, .. } = call {
            call = bits(inner);
        }
        let called = matches!(
            call,
            Expr::Call { callee, returns, .. }
                if !matches!(callee, Callee::Intrinsic { .. }) && returns.is_none_or(|cells| cells <= 1)
        );
        called && (self.kind_of(bits(e)) == Kind::Unknown || self.stated_number(call))
    }

    /// A call's result of no proved kind tested against zero, where `tests` is on: against `0` with no cast for the 32 bits the code tests, and against `0L` for the whole cell.
    // ⚠ The two must never read alike: the first drops the cast that said 32 bits, so the second says its width.
    pub(super) fn result_tested(
        &mut self,
        op: BinOp,
        at: &Kind,
        l: &Expr,
        r: &Expr,
    ) -> Option<(String, u8)> {
        if !matches!(op, BinOp::Eq | BinOp::Ne) || !is_zero(r) {
            return None;
        }
        let p = op.precedence();
        match (at, l) {
            (
                Kind::I32 | Kind::U32,
                Expr::Cast {
                    to: Scalar::I32 | Scalar::U32,
                    e,
                },
            ) if self.unproved_result(e) => {
                Some((format!("{} {} 0", self.expr(bits(e), p), op.symbol()), p))
            }
            (Kind::I64 | Kind::U64 | Kind::Unknown, _) if self.unproved_result(l) => {
                Some((format!("{} {} 0L", self.expr(bits(l), p), op.symbol()), p))
            }
            _ => None,
        }
    }

    /// The float literal a constant of no proved kind is written as where it stands alone and `floats` is on: `35.0f` for the number whose bits are that float's.
    pub(super) fn likely(&self, e: &Expr) -> Option<String> {
        if !(self.sharp && self.options.on(Pass::Floats)) {
            return None;
        }
        let mut inner = bits(e);
        while let Expr::Cast { to, e: under } = inner {
            if to.bytes() < 4 || to.kind().is_float() {
                return None;
            }
            inner = &**under;
        }
        let Expr::Const(c) = inner else {
            return None;
        };
        // ⚠ Never a constant of a 64-bit kind: its literal says its width, which a float's would not.
        // A number a list's text hashes to is written as that hash first.
        let narrow = matches!(c.kind, Kind::I32 | Kind::U32 | Kind::Unknown) && !self.listed(c);
        narrow
            .then(|| likely_float(c))
            .flatten()
            .map(|float| literal(&Const::f32(float)))
    }

    /// `e` where it stands alone in a place that takes 32 bits: an `int` constant without its cast (unless `signed_i32` says the target is C# `int`, which refuses an implicit `uint` hex literal), and a float under a 32-bit reading as the float; `None` for anything else.
    // ⚠ Never for an operand: `x < 0x9A3B5C7D` compares with a `uint` in C#, and `x + 1.0f` adds floats.
    // `exact` says the place holds 32 bits and no more; an argument of a native is taken as 32
    // bits by the words of the header alone, so a float's reading stays written there.
    pub(super) fn narrow_for(&mut self, e: &Expr, exact: bool, signed_i32: bool) -> Option<String> {
        if !self.sharp {
            return None;
        }
        if let Some(float) = self.likely(e) {
            return Some(float);
        }
        let e = bits(e);
        // Either arm of a choice stands where the choice does.
        if let Expr::Select { cond, then, els } = e {
            let (a, b) = (
                self.narrow_for(then, exact, signed_i32),
                self.narrow_for(els, exact, signed_i32),
            );
            if a.is_none() && b.is_none() {
                return None;
            }
            let cond = self.cond(cond, 2);
            let a = a.unwrap_or_else(|| self.expr(bits(then), 2));
            let b = b.unwrap_or_else(|| self.expr(bits(els), 2));
            let (a, b) = match signed_i32 {
                true => (unchecked_int(a), unchecked_int(b)),
                false => (a, b),
            };
            return Some(format!("{cond} ? {a} : {b}"));
        }
        let (mut inner, mut read) = (e, false);
        while let Expr::Cast { to, e: under } = inner {
            if to.bytes() < 4 || to.kind().is_float() {
                break;
            }
            read |= to.bytes() == 4;
            inner = &**under;
        }
        if let (Expr::Const(c), true, true) = (inner, read, exact) {
            if c.kind == Kind::F32 && self.options.on(Pass::Kinds) {
                return Some(literal(c));
            }
        }
        if !self.options.on(Pass::Signs) {
            return None;
        }
        let folded = folded(e)?;
        match self.listed(&folded) {
            true => Some(self.constant(&folded).0),
            false if signed_i32 => None,
            false => narrow_literal(&folded),
        }
    }

    /// The kind each argument of a call is taken as, where what takes it states one: the project's signature of the function or of the slot, or a natives list's parameters where each answers one argument; aligned by cumulative cell offset so a width mismatch does not drop trailing parameters.
    pub(super) fn taken_kinds(&self, callee: &Callee, args: &[Expr]) -> Vec<Option<Kind>> {
        let signed = |key: FunctionKey| -> Vec<(Kind, u32)> {
            let params = self
                .project
                .signatures
                .get(&key)
                .map(|sig| sig.params.as_slice());
            let params = params.unwrap_or_default().iter();
            params
                .map(|param| (param.kind.clone(), param.cells))
                .collect()
        };
        let params: Vec<(Kind, u32)> = match callee {
            Callee::Native { hash, .. } => {
                let signature = self.names.native_signature(*hash);
                let Some(listed) = signature.and_then(|sig| sig.params.as_ref()) else {
                    return Vec::new();
                };
                let params: Vec<(Kind, u32)> = listed.iter().map(|p| listed_param(&p.ty)).collect();
                // ⚠ A list of another build fits only where it states as many parameters as the
                // call has arguments and each takes the cells of its own.
                let cells = |arg: &Expr| cells_of(arg, self.head);
                let fits = params.len() == args.len()
                    && params
                        .iter()
                        .zip(args)
                        .all(|((_, n), arg)| cells(arg) == Some(*n));
                if !fits {
                    return Vec::new();
                }
                params
            }
            Callee::Local { at, .. } => signed(FunctionKey::new(self.head.program, *at)),
            Callee::Import { program, at, .. } => signed(FunctionKey::new(*program, *at)),
            Callee::Virtual { ty, slot, .. } => {
                let params = TypeKey::of_name(ty)
                    .and_then(|owner| self.project.slot_parameters(owner, *slot));
                let params = params.unwrap_or_default().iter();
                params
                    .map(|param| (param.kind.clone(), param.cells))
                    .collect()
            }
            _ => return Vec::new(),
        };
        let mut kinds = Vec::with_capacity(args.len());
        let mut arg_cell = 0u32;
        let mut param_idx = 0usize;
        let mut param_cell = 0u32;
        let mut positional = false;
        for (n, arg) in args.iter().enumerate() {
            if positional {
                kinds.push(params.get(n).map(|(k, _)| k.clone()));
                continue;
            }
            let Some(ac) = cells_of(arg, self.head) else {
                if params.len() == args.len() {
                    positional = true;
                    kinds.push(Some(params[n].0.clone()));
                    continue;
                }
                break;
            };
            while param_idx < params.len() && param_cell < arg_cell {
                let pc = params[param_idx].1;
                if pc == 0 {
                    break;
                }
                param_cell = param_cell.saturating_add(pc);
                param_idx += 1;
            }
            if param_idx < params.len() && param_cell == arg_cell && params[param_idx].1 == ac {
                kinds.push(Some(params[param_idx].0.clone()));
                param_cell = param_cell.saturating_add(ac);
                param_idx += 1;
            } else {
                kinds.push(None);
            }
            arg_cell = arg_cell.saturating_add(ac);
        }
        kinds
    }

    /// `arg` as what takes it as `kind` is given it, where that kind says more than its form: zero cells as the default of a handle, a vector or a value type, a constant's bits as the float a float parameter reads, and `0`/`1` as `false`/`true` for a `bool` parameter; `None` elsewhere.
    // ⚠ The kind is that of the parameter, never one read off the bits: the bits are written
    // unchanged, as the literal of the kind that takes them.
    pub(super) fn given(&self, kind: &Kind, arg: &Expr) -> Option<String> {
        if !(self.sharp && self.options.on(Pass::Kinds)) {
            return None;
        }
        let arg = bits(arg);
        match (kind, arg) {
            (Kind::Handle | Kind::Vector | Kind::Value { .. }, Expr::ZeroSlots(cells)) => {
                let held = match kind {
                    Kind::Value { cells: held, .. } => *held,
                    _ => 2,
                };
                let fits = held > 0 && held == *cells;
                fits.then(|| format!("default({})", self.kind_text(kind)))
            }
            (Kind::F32, _) => taken_float(&folded(arg)?),
            (Kind::Bool, _) => {
                let c = folded(arg)?;
                let plain = c.kind.is_integer() || matches!(c.kind, Kind::Bool | Kind::Unknown);
                (plain && c.bits <= 1).then(|| (c.bits == 1).to_string())
            }
            _ => None,
        }
    }

    /// The name a function of a program is written under: the user's, else the one its front end gave it.
    pub(super) fn function_name(&self, program: u32, at: u32, listed: &str) -> String {
        let named = match self.sharp {
            true => self.names.function(FunctionKey::new(program, at)),
            false => None,
        };
        named.map_or_else(|| listed.to_owned(), super::csharp::ident)
    }

    /// The user's name for virtual slot `slot` of `ty`, looked for on the type and then on its bases.
    pub(super) fn method_name(&self, ty: TypeKey, slot: u32) -> Option<&str> {
        let mut ty = ty;
        for _ in 0..MAX_BASES {
            if let Some(name) = self.names.method(ty, slot) {
                return Some(name);
            }
            ty = self.project.types.get(&ty)?.base?;
        }
        None
    }

    /// The name of the field at byte `offset` of an object of type `ty`: the user's for the type or a base of it, else `f_` and the offset.
    pub(super) fn field_name(&self, ty: Option<TypeKey>, offset: u32) -> String {
        let mut next = ty;
        for _ in 0..MAX_BASES {
            let Some(ty) = next else {
                break;
            };
            if let Some(name) = self.names.field(ty, offset) {
                return super::csharp::ident(name);
            }
            next = self.project.types.get(&ty).and_then(|facts| facts.base);
        }
        format!("f_{offset:X}")
    }

    /// The name a call is written under.
    pub(super) fn callee(&self, callee: &Callee) -> String {
        let listed = callee_name(callee, self.names);
        if !self.sharp {
            return listed;
        }
        match callee {
            Callee::Local { at, name } => self.function_name(self.head.program, *at, name),
            Callee::Import {
                name, program, at, ..
            } => {
                let module = listed.strip_suffix(name.as_str()).unwrap_or_default();
                format!("{module}{}", self.function_name(*program, *at, name))
            }
            // ⚠ The type the slot is of, never the listing's wrapper class, which no program holds.
            Callee::Virtual {
                ty, method, slot, ..
            } => {
                let named = TypeKey::of_name(ty).and_then(|key| self.method_name(key, *slot));
                let named = named.map_or_else(|| method.clone(), super::csharp::ident);
                format!("{}.{named}", self.type_name(ty))
            }
            Callee::Builtin { path, .. } => match path.rsplit_once('.') {
                Some((owner, member)) => format!("{}.{member}", keyword(owner).unwrap_or(owner)),
                None => listed,
            },
            // `box<System.Int32>`: the type inside takes its keyword.
            Callee::Intrinsic { .. } => {
                let open = listed
                    .strip_suffix('>')
                    .and_then(|open| open.split_once('<'));
                let typed = open.map(|(head, ty)| format!("{head}<{}>", keyword(ty).unwrap_or(ty)));
                typed.unwrap_or(listed)
            }
            Callee::Native { .. } => listed,
        }
    }

    /// Whether `e` is proved to hold a reference or a pointer: a value of such a kind, or what an `as` yields.
    pub(super) fn reference(&self, e: &Expr) -> bool {
        let mut inner = e;
        while let Expr::Sugar { e: under, .. } = inner {
            inner = &**under;
        }
        let cast = matches!(
            inner,
            Expr::Call { callee: Callee::Intrinsic { name, .. }, .. }
                if name.starts_with("try_cast<") || name.starts_with("cast<")
        );
        cast || matches!(
            self.kind_of(e),
            Kind::Object(_) | Kind::String | Kind::Array(_) | Kind::Pointer
        )
    }

    /// `e` read as a `uint`: what stands beside a hex constant in a comparison of 32 bits that does not ask their sign.
    pub(super) fn as_uint(&mut self, e: &Expr) -> (String, u8) {
        let mut inner = e;
        while let Expr::Cast { to, e: under } = inner {
            if to.bytes() < 4 || to.kind().is_float() {
                break;
            }
            inner = &**under;
        }
        match inner {
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: load,
            } if self.options.on(Pass::Fields) => match &**load {
                Expr::Load {
                    ty: Scalar::I32 | Scalar::U32,
                    addr,
                    offset,
                } => {
                    let place = format!(
                        "{}{}",
                        self.field_base(addr),
                        self.field_name(Some(*owner), *offset)
                    );
                    let unsigned = self.project.field(*owner, *offset).is_some_and(|field| {
                        field.bytes == 4 && matches!(field.kind, Kind::U32 | Kind::Hash)
                    });
                    match unsigned {
                        true => (place, POSTFIX),
                        false => (format!("(uint){place}"), UNARY),
                    }
                }
                _ => self.cast(Scalar::U32, e),
            },
            Expr::Load {
                ty: Scalar::I32 | Scalar::U32,
                addr,
                offset,
            } => {
                let (place, binds) = self.place_of(addr, *offset, false, Some(4));
                if self.needs_bytes_helper(addr, &place, false) {
                    return (
                        format!("(uint)load_bytes({}, 0x{offset:X}, 4)", self.expr(addr, 0)),
                        UNARY,
                    );
                }
                let unsigned = self
                    .named_field(addr, *offset, 4)
                    .is_some_and(|field| matches!(field.kind, Kind::U32 | Kind::Hash));
                match unsigned {
                    true => (place, binds),
                    false => (format!("(uint){}", wrap(place, binds, UNARY)), UNARY),
                }
            }
            _ => self.cast(Scalar::U32, e),
        }
    }

    /// The value whose field the bytes `extract_bytes(value, offset, bytes)` takes are, and the field's offset in it; `None` where they are no field of one value.
    // ⚠ Of a group of cells only where every cell is a variable's or a cell of one, so that
    // writing the one the bytes lie in leaves out no effect of the others. Never a read of
    // memory, whose field reads alike as the memory after it, nor the receiver or a reference,
    // whose field reads as a member of what it refers to.
    pub(super) fn taken_from<'e>(
        &self,
        value: &'e Expr,
        offset: u32,
        bytes: u32,
    ) -> Option<(&'e Expr, u32)> {
        if !self.sharp || bytes == 0 {
            return None;
        }
        let (mut value, mut offset) = (bits(value), offset);
        if let Expr::Cells(items) = value {
            match items.as_slice() {
                [one] => value = bits(one),
                _ => {
                    let cell = offset / 8;
                    let last = offset.checked_add(bytes - 1)? / 8;
                    let plain = items.iter().all(|item| self.one_cell(bits(item)));
                    if cell != last || !plain {
                        return None;
                    }
                    value = bits(items.get(cell as usize)?);
                    offset %= 8;
                }
            }
        }
        let own = match value {
            Expr::Var(var) => self.this != Some(*var) && !self.reference(value),
            Expr::Call { .. } => !self.reference(value),
            Expr::Sugar { kind, e } => {
                !matches!(kind, ExprSugar::Field { .. })
                    && matches!(&**e, Expr::Call { .. })
                    && !self.reference(value)
            }
            _ => false,
        };
        own.then_some((value, offset))
    }

    /// Whether `e` is one cell of a frame that evaluating it reads and does nothing more: a variable of one cell, or one cell of a variable.
    fn one_cell(&self, e: &Expr) -> bool {
        match e {
            Expr::Var(var) => flat_cells(&Expr::Var(*var), self.head) == Some(1),
            Expr::Cell { base, .. } => matches!(&**base, Expr::Var(_)),
            _ => false,
        }
    }

    /// The field `extract_bytes(value, offset, bytes)` takes, written as such without a word on its width: `x.f_4`, and a cell of a group taken whole as that cell.
    pub(super) fn extracted_place(
        &mut self,
        value: &Expr,
        offset: u32,
        bytes: u32,
    ) -> Option<String> {
        let (of, at) = self.taken_from(value, offset, bytes)?;
        if bytes == 8 && at == 0 && self.one_cell(of) {
            return Some(self.expr(of, POSTFIX));
        }
        // ⚠ A dot after a variable of one cell goes through it: its own bytes are its bits
        // shifted down.
        if let Expr::Var(var) = of {
            if self.single(*var) {
                return self.shifted(*var, at, bytes);
            }
        }
        let owner = match self.kind_of(of) {
            Kind::Value { ty, .. } => TypeKey::of_name(&ty),
            _ => None,
        };
        let base = self.expr(of, POSTFIX);
        Some(format!("{base}.{}", self.field_name(owner, at)))
    }

    /// `(x >> 32)`: the variable of one cell `var` shifted down to the `bytes` bytes at byte `at` of it, which a cast in front cuts to their width; `None` past the bytes its kind holds, or where C# shifts no value of its kind.
    // ⚠ Within those bytes the sign a shift brings in reaches none of the bits kept.
    fn shifted(&self, var: Var, at: u32, bytes: u32) -> Option<String> {
        let held: u64 = match self.kind_of(&Expr::Var(var)) {
            Kind::I8 | Kind::U8 => 1,
            Kind::I16 | Kind::U16 => 2,
            Kind::I32 | Kind::U32 => 4,
            Kind::I64 | Kind::U64 | Kind::Unknown => 8,
            _ => return None,
        };
        if u64::from(at) + u64::from(bytes) > held {
            return None;
        }
        let name = self.var(var);
        Some(match at {
            0 => name,
            at => format!("({name} >> {})", u64::from(at) * 8),
        })
    }

    /// `extract_bytes(value, offset, bytes)` as the field it takes, read as the unsigned number of its width, bare for one cell and under its cells for several; `None` for any other width.
    // The cell the bytes come to is zero above them, as the unsigned number is.
    pub(super) fn extracted(
        &mut self,
        value: &Expr,
        offset: u32,
        bytes: u32,
    ) -> Option<(String, u8)> {
        let unsigned = match bytes {
            1 => Some("byte"),
            2 => Some("ushort"),
            4 => Some("uint"),
            n if n.is_multiple_of(8) => None,
            _ => return None,
        };
        let place = self.extracted_place(value, offset, bytes)?;
        Some(match (unsigned, bytes) {
            (Some(ty), _) => (format!("({ty}){place}"), UNARY),
            (None, 8) => (place, POSTFIX),
            (None, n) => {
                let cells = self.kind_text(&Kind::Aggregate(n / 8));
                (format!("({cells}){place}"), UNARY)
            }
        })
    }

    /// The kind of what `extract_bytes(value, offset, bytes)` is written as where it is written as a field: the unsigned number of its width.
    pub(super) fn extracted_kind(&self, value: &Expr, offset: u32, bytes: u32) -> Kind {
        match (bytes, self.taken_from(value, offset, bytes)) {
            (1, Some(_)) => Kind::U8,
            (2, Some(_)) => Kind::U16,
            (4, Some(_)) => Kind::U32,
            _ => Kind::Unknown,
        }
    }

    /// `l op r` where C# would read the operands otherwise than the operator works on them; `None` where it reads them as they stand.
    pub(super) fn typed(
        &mut self,
        op: BinOp,
        at: &Kind,
        l: &Expr,
        r: &Expr,
    ) -> Option<(String, u8)> {
        let p = op.precedence();
        // A reference is compared with `null`, and one above zero as an address is one that is not null.
        let test = match (op, at) {
            (BinOp::Eq, _) => Some("=="),
            (BinOp::Ne, _) | (BinOp::Gt, Kind::U64) => Some("!="),
            _ => None,
        };
        if let Some(test) = test.filter(|_| is_zero(r) && self.reference(bits(l))) {
            return Some((format!("{} {test} null", self.expr(bits(l), 8)), 7));
        }
        if matches!(op, BinOp::Eq | BinOp::Ne) && is_zero(l) && self.reference(bits(r)) {
            return Some((format!("null {} {}", op.symbol(), self.expr(bits(r), 8)), 7));
        }
        // ⚠ `(int)x == 0x9A3B5C7D` widens both sides to `long` in C# and never holds: equality of 32
        // bits does not ask their sign, so the other side is read as the `uint` the constant is.
        // Never for an order, which does ask.
        if matches!(op, BinOp::Eq | BinOp::Ne) && matches!(at, Kind::I32 | Kind::U32) {
            let found = match (high(l), high(r)) {
                (None, Some(c)) => Some((l, c, false)),
                (Some(c), None) => Some((r, c, true)),
                _ => None,
            };
            if let Some((other, c, first)) = found {
                let constant = self.constant(&c).0;
                let (text, binds) = self.as_uint(other);
                let text = match first {
                    true => format!("{constant} {} {}", op.symbol(), wrap(text, binds, p + 1)),
                    false => format!("{} {} {constant}", wrap(text, binds, p), op.symbol()),
                };
                return Some((text, p));
            }
        }
        // ⚠ A bare number on the left of a shift is an `int` to C#, which then shifts 32 bits by
        // the low five of the count: a shift of 64 bits says so. One of 32 bits stays bare.
        let wide = matches!(at, Kind::I64 | Kind::U64 | Kind::Unknown);
        if let (true, true, Expr::Const(c)) = (matches!(op, BinOp::Shl | BinOp::Shr), wide, bits(l))
        {
            let (text, binds) = self.constant(c);
            let number = c.kind.is_integer() || c.kind == Kind::Unknown;
            let digits = text.trim_start_matches('-');
            if number && digits.bytes().all(|b| b.is_ascii_alphanumeric()) {
                let suffix = if *at == Kind::U64 { "UL" } else { "L" };
                let left = wrap(format!("{text}{suffix}"), binds, p);
                let text = format!("{left} {} {}", op.symbol(), self.expr(r, p + 1));
                return Some((text, p));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests;
