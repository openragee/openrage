//! Enums and named constants: a value of an enum as C# writes it where the place holding it is of
//! that enum (`E.Member` where its declaration names the member, else `(E)3`), and the largest
//! `int` and `uint` by their names.

// ⚠ A cast to an enum of four bytes keeps the 32 bits a switch compares, so each form here says
// what the number said. What is a reading is the enum a switch is read as of where only its
// labels give it, and a member named by the text a list hashes to its value.

use crate::gta6::script::ir::{
    BinOp, Callee, Const, Expr, ExprSugar, FunctionKey, Head, Kind, Scalar, TypeKey, Var, Width,
};
use crate::gta6::script::names::Names;
use crate::gta6::script::project::types;
use crate::gta6::script::tree;
use crate::gta6::script::{Options, Pass, Project};

use super::{bits, Labels, Writer};

/// What a header says of a value of an enum, where `enums` is on.
pub(super) const SAID: &str = "E.Member is a value of the enum E the place holding it is \
                               declared of, and (E)3 one no list names the member of; \
                               int.MaxValue and uint.MaxValue are the largest of each";

/// What a header says of an enum read from the labels of a switch, where `hash-values` is on as well.
pub(super) const READ_SAID: &str = "switch ((E)x) on an integer no type states of an enum, every \
                                    label of which is a value of the one enum E (of several, the \
                                    one the program defines) and one a hash, reads x as of E where \
                                    a list names E or a label is a member, and a member of an enum \
                                    no list names is the text a list hashes to its value: readings \
                                    of the values, and no proof";

/// The least distinct labels a switch is read as of an enum by.
const READ_LABELS: usize = 2;

/// The flags of a type whose values are held in place.
const VALUE: u32 = 0x1C;

/// The enum a switch is written of, by what says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gta6::script) enum Switched {
    /// The place switched on is of the enum: a field or a variable its type states.
    Stated(TypeKey),
    /// Every label is a value of the one enum, one of them a hash: a reading.
    Read(TypeKey),
}

/// A value of an enum as it is written: the member its declaration names, or the cast of its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::gta6::script) enum Written {
    Member(String),
    Cast(String),
}

/// The text a list hashes to a value of `bytes` bytes, where it can name a member: a hash of four bytes whose text is an identifier C# takes as it is.
pub(in crate::gta6::script) fn hashed_member(
    names: &Names,
    value: u64,
    bytes: u32,
) -> Option<&str> {
    if bytes != 4 {
        return None;
    }
    let text = names.text(u32::try_from(value).ok()?)?;
    let first = text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let plain = first && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    (plain && super::ident(text) == text).then_some(text)
}

/// The value `bits` of the enum `key`, as its declaration names it or as the cast of its number; `None` where the type is no enum or the bits hold more than its width.
pub(in crate::gta6::script) fn written(
    project: &Project,
    names: &Names,
    options: &Options,
    key: TypeKey,
    bits: u64,
) -> Option<Written> {
    let of = types::enumeration(project, key)?;
    let low = of.value(bits)?;
    let name = types::display(project, names, key);
    let texts = options.on(Pass::HashValues) && options.on(Pass::Enums);
    let members = types::declared_members_with(project, names, texts, key);
    if let Some((.., member)) = members.iter().find(|(_, held, _)| *held == low) {
        return Some(Written::Member(format!("{name}.{member}")));
    }
    // A zero is a value of every enum to C#, as it is written.
    if low == 0 {
        return Some(Written::Cast("0".to_owned()));
    }
    let number = number(&of, low);
    // A cast binds tighter than a minus sign does.
    let number = match number.starts_with('-') {
        true => format!("({number})"),
        false => number,
    };
    Some(Written::Cast(format!("({name}){number}")))
}

/// The value `low` of an enum as its number is written: under its sign where the enum has one, a hash as its digits.
fn number(of: &types::Enumeration<'_>, low: u64) -> String {
    let signed = matches!(of.underlying, Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64);
    let spare = 64 - of.bytes * 8;
    // The value under its sign: what the low bytes are once widened with it.
    let under = ((low << spare) as i64) >> spare;
    match (signed && under < 0, low <= 0x1_0000) {
        (true, _) => under.to_string(),
        (false, true) => low.to_string(),
        // A hash is its eight digits, as everywhere else.
        (false, false) => format!("0x{low:0width$X}", width = of.bytes as usize * 2),
    }
}

/// The enum a switch on `value` with `labels` is written of, where `enums` is on: the one its place is stated of, else, under `hash-values`, the one its labels alone give where a list names it or one of them is a member.
pub(in crate::gta6::script) fn switched(
    project: &Project,
    names: &Names,
    head: &Head,
    options: &Options,
    value: &Expr,
    labels: &[i64],
) -> Option<Switched> {
    if !(options.on(Pass::Enums) && options.on(Pass::Kinds)) || labels.is_empty() {
        return None;
    }
    if let Some((key, read)) = stated(project, head, value) {
        let of = types::enumeration(project, key)?;
        let held = |label: &i64| fits(read, *label) && of.value(*label as u64).is_some();
        return labels.iter().all(held).then_some(Switched::Stated(key));
    }
    if !options.on(Pass::HashValues) || !integer_bits(project, names, head, options, value) {
        return None;
    }
    let key = read_from_labels(project, head.program, labels)?;
    // ⚠ A cast to an enum no list names, before labels none of which it names, says nothing
    // the numbers did not.
    let member = |label: &i64| {
        let written = written(project, names, options, key, *label as u64);
        matches!(written, Some(Written::Member(_)))
    };
    let named = names.type_name(key.0).is_some();
    (named || labels.iter().any(member)).then_some(Switched::Read(key))
}

/// Whether a read as `read` can be the number `value` once widened to the integer it is compared as.
// ⚠ A narrower field is compared as the integer its read widens it to: a number past that reading
// never matches, and as the enum's value it would.
fn fits(read: Option<Scalar>, value: i64) -> bool {
    let Some(ty) = read.filter(|ty| ty.bytes() < 4) else {
        return true;
    };
    let width = ty.bytes() * 8;
    let (low, high) = match ty.kind() {
        Kind::I8 | Kind::I16 => (-(1i64 << (width - 1)), 1i64 << (width - 1)),
        _ => (0, 1i64 << width),
    };
    (low..high).contains(&value)
}

/// The enum and the value of it a test of 32 bits for whether `l` is `r` compares with, where `l` is a place an enum is stated of and `r` a constant it can hold.
pub(in crate::gta6::script) fn compared(
    project: &Project,
    head: &Head,
    options: &Options,
    (op, at, l, r): (BinOp, &Kind, &Expr, &Expr),
) -> Option<(TypeKey, u64)> {
    let tested = matches!(op, BinOp::Eq | BinOp::Ne) && matches!(at, Kind::I32 | Kind::U32);
    if !(tested && options.on(Pass::Enums) && options.on(Pass::Kinds)) {
        return None;
    }
    let Expr::Const(c) = within_32(r) else {
        return None;
    };
    let value = match at {
        Kind::U32 => i64::from(c.bits as u32),
        _ => i64::from(c.bits as u32 as i32),
    };
    let (key, read) = stated(project, head, l)?;
    let of = types::enumeration(project, key)?;
    let held = fits(read, value) && of.value(value as u64).is_some();
    held.then_some((key, value as u64))
}

/// The enum the place `value` reads whole is stated of, with the type the read takes it as where it is a field: a field whose type is an enum, or a variable of an enum of four bytes.
fn stated(project: &Project, head: &Head, value: &Expr) -> Option<(TypeKey, Option<Scalar>)> {
    if let Some((key, ..)) = super::enum_field(project, value) {
        return Some((key, field_read(value)));
    }
    let Expr::Var(var) = within_32(value) else {
        return None;
    };
    let Kind::Value { ty, cells: 1 } = &head.vars.get(var)?.kind else {
        return None;
    };
    let key = TypeKey::of_name(ty)?;
    let of = types::enumeration(project, key)?;
    (of.bytes == 4).then_some((key, None))
}

/// The type the load under a field read takes its bytes as.
fn field_read(value: &Expr) -> Option<Scalar> {
    let mut e = value;
    loop {
        match e {
            Expr::Cast { e: inner, .. }
            | Expr::Sugar {
                kind: ExprSugar::Field { .. },
                e: inner,
            } => e = &**inner,
            Expr::Load { ty, .. } => return Some(*ty),
            _ => return None,
        }
    }
}

/// `e` without the integer readings of 32 bits or more around it: each keeps the 32 bits a switch compares.
fn within_32(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Cast { to, e: inner } = e {
        if to.bytes() < 4 || to.kind().is_float() {
            break;
        }
        e = &**inner;
    }
    e
}

/// The four bytes `e` reads, under integer readings of 32 bits or more: the type they are a field of where the code says, the address and the offset.
// ⚠ A cast to an enum of four bytes takes those 32 bits however the place is read.
fn whole_read(e: &Expr) -> Option<(Option<TypeKey>, &Expr, u32)> {
    let (mut e, mut owner) = (e, None);
    loop {
        match e {
            Expr::Cast { to, e: inner } if to.bytes() >= 4 && to.kind().is_integer() => e = inner,
            Expr::Sugar {
                kind: ExprSugar::Field { owner: of },
                e: inner,
            } => {
                owner = Some(*of);
                e = inner;
            }
            Expr::Load {
                ty: Scalar::I32 | Scalar::U32,
                addr,
                offset,
            } => return Some((owner, &**addr, *offset)),
            _ => return None,
        }
    }
}

/// Whether `value` is a number whose 32 bits a cast to an enum of four bytes keeps: an integer by every kind the code or a list states of it, never a float, a truth, a hash, a reference or an address.
// ⚠ A C# cast of a float to an enum converts the number, where the code reads its bits: only the
// forms listed here are integers, and every other is refused.
fn integer_bits(
    project: &Project,
    names: &Names,
    head: &Head,
    options: &Options,
    value: &Expr,
) -> bool {
    let integer = |kind: &Kind| *kind == Kind::Unknown || kind.is_integer();
    let returned = |key: FunctionKey| {
        let signature = project.signatures.get(&key);
        signature.is_none_or(|sig| sig.returns != 1 || integer(&sig.result))
    };
    match within_32(value) {
        Expr::Var(Var::Global {
            program,
            offset,
            statics,
        }) => {
            let info = project.programs.get(program);
            let listed = info.and_then(|info| match statics {
                true => info.statics.get(offset),
                false => info.globals.get(offset),
            });
            let cell = project
                .cell(*program, *offset, *statics)
                .map(|cell| &cell.kind);
            listed.is_none_or(integer) && cell.is_none_or(integer)
        }
        Expr::Var(var) => match head.vars.get(var) {
            Some(info) => info.width == Width::Cell && integer(&info.kind),
            None => true,
        },
        Expr::Load { ty, .. } => ty.kind().is_integer(),
        e @ Expr::Sugar {
            kind: ExprSugar::Field { .. },
            ..
        } => match whole_read(e) {
            // A field the layouts give a kind is of that kind.
            Some((Some(owner), _, offset)) => {
                let field = project.field(owner, offset);
                field.is_none_or(|field| integer(&field.kind))
            }
            Some((None, ..)) => true,
            None => false,
        },
        Expr::Binary { op, at, .. } => at.is_integer() && !op.is_logical() && !op.is_comparison(),
        Expr::Call {
            callee, returns, ..
        } => match callee {
            Callee::Native { hash, .. } => {
                let listed = options.on(Pass::NativeTypes);
                let result = names
                    .native_signature(*hash)
                    .and_then(|n| n.result.as_ref());
                let stated = result.filter(|r| listed && r.cells > 0 && *returns == Some(r.cells));
                stated.is_none_or(|result| integer(&result.kind))
            }
            Callee::Local { at, .. } => returned(FunctionKey::new(head.program, *at)),
            Callee::Import { program, at, .. } => returned(FunctionKey::new(*program, *at)),
            Callee::Virtual { ty, slot, .. } => {
                let function = TypeKey::of_name(ty).and_then(|ty| project.slot(ty, *slot));
                function.is_none_or(returned)
            }
            Callee::Builtin { path, .. } => {
                path == "System.Convert.ToInt32"
                    || path.ends_with(".GetHashCode")
                    || path.ends_with(".CompareTo")
            }
            Callee::Intrinsic { name, .. } => {
                let element = name.strip_prefix("array_get_").and_then(Scalar::from_name);
                element.is_some_and(|ty| ty.kind().is_integer())
            }
        },
        _ => false,
    }
}

/// The one enum of four bytes that holds every label as a value, where they are at least two and one is a hash: of several, the one the program `own` defines where it defines one alone; `None` where no enum or several do.
// ⚠ Two enums of other programs that hold every label are no reading: the labels say no more of
// one than of the other. A program that defines one of them is read as of its own.
fn read_from_labels(project: &Project, own: u32, labels: &[i64]) -> Option<TypeKey> {
    let mut low: Vec<u32> = labels.iter().map(|label| *label as u32).collect();
    low.sort_unstable();
    low.dedup();
    let hash = low.iter().find(|v| (0x1_0000..0xFFFF_0000).contains(*v))?;
    if low.len() < READ_LABELS {
        return None;
    }
    let holds = |constants: &[i64], v: u32| constants.iter().any(|c| *c as u64 == u64::from(v));
    let mut found: Vec<(TypeKey, u32)> = Vec::new();
    for (key, facts) in &project.types {
        let sized = facts.byte_size == 4 && facts.flags & VALUE != 0;
        if !sized || facts.constants.len() < low.len() || !holds(&facts.constants, *hash) {
            continue;
        }
        if types::enumeration(project, *key).is_none() {
            continue;
        }
        if low.iter().all(|v| holds(&facts.constants, *v)) {
            found.push((*key, facts.home));
        }
    }
    if let [(key, _)] = found.as_slice() {
        return Some(*key);
    }
    let mut owned = found.iter().filter(|(_, home)| *home == own);
    match (owned.next(), owned.next()) {
        (Some((key, _)), None) => Some(*key),
        _ => None,
    }
}

impl Writer<'_> {
    /// How the labels of a switch on `value` are written where it is written of an enum.
    pub(super) fn enum_labels(&self, value: &Expr, cases: &[tree::Case]) -> Option<Labels> {
        let labels: Vec<i64> = cases
            .iter()
            .flat_map(|case| &case.labels)
            .flatten()
            .copied()
            .collect();
        self.enum_labels_of(value, &labels)
    }

    /// [`Writer::enum_labels`], of the labels themselves.
    pub(super) fn enum_labels_of(&self, value: &Expr, labels: &[i64]) -> Option<Labels> {
        if !self.sharp {
            return None;
        }
        match switched(
            self.project,
            self.names,
            self.head,
            &self.options,
            value,
            labels,
        )? {
            Switched::Stated(key) => Some(Labels::Members(key)),
            Switched::Read(key) => Some(Labels::Read(key)),
        }
    }

    /// The value a switch written of an enum goes by: the place itself where it is of the enum, else the cast of it to the enum.
    pub(super) fn enum_subject(&mut self, value: &Expr, labels: Labels) -> String {
        match labels {
            Labels::Read(key) => {
                let name = types::display(self.project, self.names, key);
                let via = self
                    .sharp
                    .then(|| types::enumeration(self.project, key))
                    .flatten()
                    .map(|of| super::enum_underlying_keyword(&of.underlying));
                let inner = within_32(bits(value));
                match whole_read(inner) {
                    Some((Some(owner), addr, offset)) => {
                        let base = self.field_base(addr);
                        let field = format!("{base}{}", self.field_name(Some(owner), offset));
                        let primitive = self
                            .project
                            .field(owner, offset)
                            .is_some_and(|f| f.kind.is_integer());
                        return match via.filter(|_| !primitive) {
                            Some(via) => format!("({name})({via}){field}"),
                            None => format!("({name}){field}"),
                        };
                    }
                    Some((None, addr, offset)) => {
                        let (place, binds) = self.place_of(addr, offset, false, Some(4));
                        let primitive = self
                            .named_field(addr, offset, 4)
                            .is_some_and(|f| f.kind.is_integer());
                        return match via.filter(|_| !primitive) {
                            Some(via) => {
                                format!("({name})({via}){}", super::cast_wrap(via, place, binds))
                            }
                            None => format!("({name}){}", super::cast_wrap(&name, place, binds)),
                        };
                    }
                    None => {}
                }
                let (text, binds) = self.spelled(inner);
                match via.filter(|_| self.prints_non_primitive_switch(inner)) {
                    Some(via) => format!("({name})({via}){}", super::cast_wrap(via, text, binds)),
                    None => format!("({name}){}", super::cast_wrap(&name, text, binds)),
                }
            }
            _ => match super::enum_field(self.project, value) {
                Some((_, addr, owner, offset)) => {
                    let base = self.field_base(addr);
                    format!("{base}{}", self.field_name(Some(owner), offset))
                }
                None => self.expr(within_32(bits(value)), 0),
            },
        }
    }

    /// One label of a switch written of the enum `key`: its member, else the cast of its number.
    pub(super) fn enum_label(&self, key: TypeKey, value: i64) -> String {
        let written = self.enum_value(key, value as u64);
        written.unwrap_or_else(|| value.to_string())
    }

    /// A test or a bitwise operation as `enums` writes it: [`Writer::enum_compared`], else [`Writer::masked`].
    pub(super) fn enum_binary(
        &mut self,
        op: BinOp,
        at: &Kind,
        l: &Expr,
        r: &Expr,
    ) -> Option<(String, u8)> {
        let compared = self.enum_compared(op, at, l, r);
        compared.or_else(|| self.masked(op, at, l, r))
    }

    /// A bitwise operation on the largest `int` or `uint`, written with the constant's digits: there it is a mask, and no largest value.
    fn masked(&mut self, op: BinOp, at: &Kind, l: &Expr, r: &Expr) -> Option<(String, u8)> {
        let bitwise = matches!(op, BinOp::And | BinOp::Or | BinOp::Xor);
        let largest = |e: &Expr| matches!(bits(e), Expr::Const(c) if self.sentinel(c).is_some());
        if !(bitwise && (largest(l) || largest(r))) {
            return None;
        }
        let options = self.options;
        self.options = options.without(Pass::Enums);
        let written = self.binary(op, at, l, r);
        self.options = options;
        Some(written)
    }

    /// `place == E.Member` or `place != (E)3`, where the place is of the enum and the constant one of its values.
    fn enum_compared(&mut self, op: BinOp, at: &Kind, l: &Expr, r: &Expr) -> Option<(String, u8)> {
        if !self.sharp {
            return None;
        }
        let (key, value) = compared(self.project, self.head, &self.options, (op, at, l, r))?;
        let constant = self.enum_value(key, value)?;
        let place = self.enum_subject(l, Labels::Members(key));
        let text = format!("{place} {} {constant}", op.symbol());
        Some((text, op.precedence()))
    }

    /// A constant of the enum `key`: its member, else the cast of its number; `None` where the enum holds no such value.
    pub(super) fn enum_value(&self, key: TypeKey, bits: u64) -> Option<String> {
        match written(self.project, self.names, &self.options, key, bits)? {
            Written::Member(text) | Written::Cast(text) => Some(text),
        }
    }

    /// The name C# gives a constant that is the largest of its integer, where `enums` is on.
    pub(super) fn sentinel(&self, c: &Const) -> Option<String> {
        if !self.options.on(Pass::Enums) {
            return None;
        }
        match c.kind {
            Kind::I32 if c.bits as u32 == i32::MAX as u32 => Some("int.MaxValue".to_owned()),
            Kind::U32 if c.bits as u32 == u32::MAX => Some("uint.MaxValue".to_owned()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
