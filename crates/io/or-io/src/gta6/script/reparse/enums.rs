//! The read-back of what `print::enums` writes: a member of an enum and a cast to one, each read as
//! the number the enum's declaration gives it.

// ⚠ The text side never asks the printer: `E.Member` is the value the project declares that
// member of `E` with, `(E)3` is 3 where `E` is an enum whose width holds it, and a switch cast to
// an enum is held as such, where the tree's value is an integer the cast keeps the bits of.

use std::collections::BTreeMap;

use super::{bare, deeper, describe, Held, Lit, Node, Parser, ReparseError, Sk, Tok};
use crate::gta6::script::ir::{BinOp, Expr, Head, Kind, Scalar, TypeKey, Var};
use crate::gta6::script::names::Names;
use crate::gta6::script::print::enums::{self, Switched};
use crate::gta6::script::project::types;
use crate::gta6::script::tree;
use crate::gta6::script::{Options, Pass, Project};

/// A case label `(T)3`, its type by name, until the project says whether the type is an enum.
const LABEL_CAST: &str = "(T)case";

/// A switch's value `(T)x`, its type by name, until the project says whether the type is an enum.
const HEAD_CAST: &str = "(T)switch";

/// A switch's value cast to an enum of four bytes.
const AS_ENUM: &str = "(enum)";

impl Parser<'_> {
    /// The label after `case`: a number, the cast of one to a type, or a member by its dotted name.
    pub(super) fn case_label(&mut self) -> Result<Sk, ReparseError> {
        // `(E)3` and `(E)(-3)`.
        if self.is("(") && self.cast_ahead() {
            self.bump()?;
            let ty = self.ty()?;
            self.expect(")")?;
            let open = self.eat("(")?;
            let number = self.case_number()?;
            if open {
                self.expect(")")?;
            }
            return Ok(Sk::Op(LABEL_CAST, vec![Sk::Name(ty), number]));
        }
        // `Hash("text")`: the number a list's text stands for.
        if self.word("Hash") && self.next_is("(") {
            self.bump()?;
            self.expect("(")?;
            let Tok::Str(text) = self.bump()? else {
                return Err(self.refused("a text expected in `Hash(..)`".to_owned()));
            };
            self.expect(")")?;
            return Ok(super::hashed(&text));
        }
        if let Tok::Ident(first) = self.tok {
            let mut path = first.to_owned();
            self.bump()?;
            while self.eat(".")? {
                path.push('.');
                path.push_str(self.ident()?);
            }
            return Ok(Sk::Name(path));
        }
        self.case_number()
    }

    /// A label's number, with its sign.
    fn case_number(&mut self) -> Result<Sk, ReparseError> {
        let negative = self.eat("-")?;
        let value = match self.bump()? {
            Tok::Num(bits, Lit::Int) => bits,
            other => {
                let what = format!("a case's number expected, not {}", describe(&other));
                return Err(self.refused(what));
            }
        };
        let value = match negative {
            true => value.wrapping_neg(),
            false => value,
        };
        Ok(Sk::Num(value, Lit::Int))
    }

    /// Whether what follows `goto case` is a label [`Parser::case_label`] reads.
    pub(super) fn case_label_ahead(&self) -> bool {
        let name = matches!(self.tok, Tok::Ident(_));
        name || (self.is("(") && self.cast_ahead())
    }

    /// The value a switch goes by: a cast of an operand to a type no keyword names is held with the type, else the expression as any other.
    pub(super) fn switch_head(&mut self, depth: u32) -> Result<Sk, ReparseError> {
        if self.is("(") && self.cast_ahead() {
            let mut ahead = self.clone();
            ahead.bump()?;
            let ty = ahead.ty()?;
            let keyword = ty == "var" || Scalar::ALL.iter().any(|s| s.keyword() == ty);
            if !keyword && ahead.eat(")")? {
                let d = deeper(depth, ahead.line)?;
                let operand = ahead.unary(d)?;
                if ahead.is(")") {
                    *self = ahead;
                    return Ok(Sk::Op(HEAD_CAST, vec![Sk::Name(ty), operand]));
                }
            }
        }
        self.expr(depth)
    }
}

/// The enums of a project by the names a text writes them with, found as they are asked for.
struct Enums<'a> {
    project: &'a Project,
    names: &'a Names,
    /// Whether a member may be named by the text a list hashes to its value, as the printer names it.
    texts: bool,
    spell: &'a dyn Fn(&str) -> String,
    /// Every enum a list names, by its name as the text spells it; built at the first such name.
    listed: Option<BTreeMap<String, TypeKey>>,
}

impl Enums<'_> {
    /// The enum the text names `name`.
    fn named(&mut self, name: &str) -> Option<TypeKey> {
        let hashed = name.strip_prefix("type_").filter(|hex| hex.len() == 16);
        if let Some(key) = hashed.and_then(|hex| u64::from_str_radix(hex, 16).ok()) {
            let key = TypeKey(key);
            return types::enumeration(self.project, key).map(|_| key);
        }
        let (project, names, spell) = (self.project, self.names, self.spell);
        let listed = self.listed.get_or_insert_with(|| {
            let enums = names.types.keys().map(|hash| TypeKey(*hash));
            let enums = enums.filter(|key| types::enumeration(project, *key).is_some());
            let spelled = |key: TypeKey| spell(&types::display(project, names, key));
            enums.map(|key| (spelled(key), key)).collect()
        });
        listed.get(name).copied()
    }

    /// The value the declaration of `key` gives its member `member`.
    fn member(&self, key: TypeKey, member: &str) -> Option<u64> {
        let members = types::declared_members_with(self.project, self.names, self.texts, key);
        let found = members.into_iter().find(|(.., name)| *name == member);
        found.map(|(value, ..)| value as u64)
    }

    /// `sk` with every member of an enum the number it is and every cast to an enum taken off, where the project says the name is an enum's.
    fn resolve(&mut self, sk: &mut Sk) {
        match sk {
            Sk::Num(..) => {}
            Sk::Name(path) => {
                let Some((ty, member)) = path.rsplit_once('.') else {
                    return;
                };
                let value = self.named(ty).and_then(|key| self.member(key, member));
                if let Some(value) = value {
                    *sk = Sk::Num(value, Lit::Int);
                }
            }
            Sk::Op(LABEL_CAST, parts) => {
                let [Sk::Name(ty), Sk::Num(bits, _)] = parts.as_slice() else {
                    return;
                };
                let key = self.named(ty);
                let of = key.and_then(|key| types::enumeration(self.project, key));
                // ⚠ A number the enum is too narrow for is no value of it: the label stays unread.
                if of.is_some_and(|of| of.value(*bits).is_some()) {
                    *sk = Sk::Num(*bits, Lit::Int);
                }
            }
            Sk::Op(HEAD_CAST, parts) => {
                let [Sk::Name(ty), operand] = parts.as_mut_slice() else {
                    return;
                };
                self.resolve(operand);
                let key = self.named(ty);
                let of = key.and_then(|key| types::enumeration(self.project, key));
                let operand = std::mem::replace(operand, Sk::Num(0, Lit::Int));
                *sk = match of {
                    Some(of) if of.bytes == 4 => Sk::Op(AS_ENUM, vec![operand]),
                    // A cast to a type no enum is states no operand, as any cast.
                    Some(_) => Sk::Op(HEAD_CAST, vec![Sk::Name(ty.clone()), operand]),
                    None => operand,
                };
            }
            Sk::Op(_, items) | Sk::Call { args: items, .. } => {
                items.iter_mut().for_each(|sk| self.resolve(sk));
            }
        }
    }

    fn resolve_all(&mut self, nodes: &mut [Node]) {
        for node in nodes {
            node.head.iter_mut().for_each(|sk| self.resolve(sk));
            node.blocks
                .iter_mut()
                .for_each(|block| self.resolve_all(block));
        }
    }
}

/// The casts to a type a text holds where no project says what the type is: each states no operand.
fn dropped(sk: &mut Sk) {
    match sk {
        Sk::Num(..) | Sk::Name(_) => {}
        Sk::Op(LABEL_CAST | HEAD_CAST, parts) if parts.len() == 2 => {
            let mut inner = parts.swap_remove(1);
            dropped(&mut inner);
            *sk = inner;
        }
        Sk::Op(_, items) | Sk::Call { args: items, .. } => items.iter_mut().for_each(dropped),
    }
}

pub(super) fn dropped_all(nodes: &mut [Node]) {
    for node in nodes {
        node.head.iter_mut().for_each(dropped);
        node.blocks.iter_mut().for_each(|block| dropped_all(block));
    }
}

/// `body`, as read from a text, with each member of an enum the number its declaration gives it and each cast to an enum read as the project says, its names spelled as `spell` spells a type's; with no project, every such cast states no operand.
pub(super) fn resolved(
    body: &mut [Node],
    project: Option<&Project>,
    names: &Names,
    options: Options,
    spell: &dyn Fn(&str) -> String,
) {
    let Some(project) = project else {
        return dropped_all(body);
    };
    let mut enums = Enums {
        project,
        names,
        texts: options.on(Pass::HashValues) && options.on(Pass::Enums),
        spell,
        listed: None,
    };
    enums.resolve_all(body);
}

/// Whether a C# cast of `value` to an enum would convert it, where the code reads its bits: a float, or an address.
// ⚠ Asked of the tree alone, apart from what the printer decides: a cast it writes over such a
// value reads back as no switch the tree holds.
fn converts(head: &Head, value: &Expr) -> bool {
    let mut e = value;
    loop {
        match e {
            Expr::Sugar { e: inner, .. } => e = inner,
            Expr::Cast { to, e: inner } if to.kind().is_integer() && to.bytes() >= 4 => e = inner,
            Expr::Cast { to, .. } | Expr::Load { ty: to, .. } => return to.kind().is_float(),
            Expr::Const(c) => return c.kind.is_float(),
            Expr::Binary { op, at, .. } => return at.is_float() && !op.is_comparison(),
            Expr::Unary { e: inner, .. } => e = inner,
            Expr::Select { .. } | Expr::AddrOf { .. } | Expr::ByteOffset { .. } => return true,
            Expr::Var(var @ (Var::Local(_) | Var::Param(_))) => {
                let kind = head.vars.get(var).map(|info| &info.kind);
                return kind.is_some_and(|kind| kind.is_float() || *kind == Kind::Vector);
            }
            _ => return false,
        }
    }
}

impl Held<'_> {
    /// The enum a switch on `value` with `labels` is written of, as the printer decides it.
    fn switch_enum(&self, value: &Expr, labels: &[i64]) -> Option<Switched> {
        let options = self.sharp?;
        enums::switched(
            self.project?,
            self.names,
            self.head,
            &options,
            value,
            labels,
        )
    }

    /// The value a switch goes by: cast to an enum where the printer reads it as of one from its labels and the cast keeps the bits of the tree's value.
    pub(super) fn switch_head(
        &self,
        value: &Expr,
        labels: &[i64],
        d: u32,
    ) -> Result<Sk, ReparseError> {
        let sk = self.sk(value, d)?;
        let read = matches!(self.switch_enum(value, labels), Some(Switched::Read(_)));
        Ok(match read && !converts(self.head, value) {
            true => Sk::Op(AS_ENUM, vec![sk]),
            false => sk,
        })
    }

    /// [`Held::switch_head`] of the switch over the tests `arms`: read of an enum only where the tests compare 32 bits.
    pub(super) fn arms_head(
        &self,
        arms: &[tree::Arm],
        value: &Expr,
        labels: &[Vec<i64>],
        d: u32,
    ) -> Result<Sk, ReparseError> {
        let mut test = arms.first().map(|arm| &arm.test);
        let at = loop {
            match test.map(bare) {
                Some(Expr::Binary {
                    op: BinOp::LogicalOr,
                    l,
                    ..
                }) => test = Some(&**l),
                Some(Expr::Binary { at, .. }) => break Some(at),
                _ => break None,
            }
        };
        let all: Vec<i64> = labels.iter().flatten().copied().collect();
        match at {
            Some(Kind::I32 | Kind::U32) => self.switch_head(value, &all, d),
            _ => self.sk(value, d),
        }
    }
}
