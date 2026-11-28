//! A listing read back to the bytes it prints: the inverse of [`super::listing`] and
//! [`super::function_listing`], line for line, with labels for the targets of jumps and branches.
//!
//! ⚠ A line's offset column is its label, not where it is laid: the lines are laid one after the
//! other from the base asked for. A target `-> 0x...` that is the offset column of a line of the
//! listing goes where that line is laid; any other is a code offset of the program, so a jump out
//! of the function keeps its place when the function moves. A line may also drop both columns and
//! be its mnemonic and operands alone, and `NAME:` on a line of its own labels the next one.

use std::collections::{BTreeMap, HashMap};

use super::{base, condition, frame, implied, op, values};
use crate::gta6::script::compiled::{length, Instruction, MAX_OPERANDS};
use crate::gta6::script::compiled_write::encode;
use crate::gta6::script::native_addresses::NativeAddresses;
use crate::gta6::script::opcode::{self, Act, Field, Frame, Spec, Type};

/// Why a listing was not assembled.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AsmError {
    #[error("line {line}: {what}")]
    Line { line: usize, what: String },
    #[error("line {line}: the target `{label}` is no label of the listing")]
    NoLabel { line: usize, label: String },
    #[error(
        "line {line}: {mnemonic} reaches {disp} bytes past its opcode word, more than its {width}-byte displacement holds"
    )]
    TooFar {
        line: usize,
        mnemonic: &'static str,
        disp: i64,
        width: u32,
    },
}

/// A switch the listing holds: where it was laid, the offset column it came from, its cases and its table in the pooled data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switch {
    pub at: usize,
    pub origin: Option<usize>,
    pub count: u32,
    pub table: u32,
}

/// The bytes a listing assembles to, and what laying them elsewhere needs to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assembled {
    pub bytes: Vec<u8>,
    pub instructions: Vec<Instruction>,
    /// Each offset column the listing states, and the code offset its line was laid at.
    pub labels: BTreeMap<usize, usize>,
    pub switches: Vec<Switch>,
}

/// Where a jump or branch goes, as its line states it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum To {
    Offset(i64),
    Label(String),
}

/// One instruction line read: its offset column, the instruction and its displacement still to resolve.
struct Parsed {
    line: usize,
    origin: Option<usize>,
    ins: Instruction,
    /// The operand byte the displacement starts at, its width and where it goes.
    rel: Option<(usize, Type, To)>,
}

/// Assemble `text` as code laid from code offset `base`; a native named rather than given by address is looked up in `natives`.
pub fn assemble(
    text: &str,
    base: usize,
    natives: Option<&NativeAddresses>,
) -> Result<Assembled, AsmError> {
    let mnemonics = mnemonics();
    let mut parsed: Vec<Parsed> = Vec::new();
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut pending: Vec<(usize, String)> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = n + 1;
        let refused = |what: String| AsmError::Line { line, what };
        let code = raw.split(';').next().unwrap_or("");
        let tokens: Vec<&str> = code.split_whitespace().collect();
        match tokens.as_slice() {
            [] => continue,
            ["function", .., last] if last.ends_with(':') => continue,
            [label] if label.ends_with(':') => {
                let name = &label[..label.len() - 1];
                if !is_label(name) {
                    return Err(refused(format!(
                        "`{name}` is no label: a label starts with a letter or `_`"
                    )));
                }
                pending.push((line, name.to_owned()));
                continue;
            }
            _ => {}
        }
        let (origin, opcode, rest) = columns(&tokens, &mnemonics).map_err(refused)?;
        let (operands, rel) = read_operands(opcode, rest, natives).map_err(refused)?;
        let len = length(opcode).ok_or_else(|| refused(format!("{opcode:#X} is no opcode")))?;
        let ins = Instruction {
            offset: 0,
            opcode,
            len,
            operands,
        };
        let index = parsed.len();
        for (at, name) in pending.drain(..) {
            if named.insert(name.clone(), index).is_some() {
                return Err(AsmError::Line {
                    line: at,
                    what: format!("the label `{name}` is given twice"),
                });
            }
        }
        parsed.push(Parsed {
            line,
            origin,
            ins,
            rel,
        });
    }
    if let Some((line, name)) = pending.pop() {
        return Err(AsmError::Line {
            line,
            what: format!("the label `{name}` labels no instruction"),
        });
    }

    let mut labels = BTreeMap::new();
    let mut at = base;
    for p in &mut parsed {
        p.ins.offset = at;
        if let Some(origin) = p.origin {
            if labels.insert(origin, at).is_some() {
                return Err(AsmError::Line {
                    line: p.line,
                    what: format!("the offset column {origin:#08X} is given twice"),
                });
            }
        }
        at += usize::from(p.ins.len);
    }
    let named: HashMap<String, usize> = named
        .into_iter()
        .map(|(name, index)| (name, parsed[index].ins.offset))
        .collect();

    let mut out = Assembled {
        bytes: Vec::with_capacity(at - base),
        instructions: Vec::with_capacity(parsed.len()),
        labels,
        switches: Vec::new(),
    };
    for p in &mut parsed {
        if let Some((place, width, to)) = &p.rel {
            let to = match to {
                To::Offset(o) => usize::try_from(*o)
                    .ok()
                    .and_then(|o| out.labels.get(&o))
                    .map_or(*o, |at| *at as i64),
                To::Label(name) => match named.get(name) {
                    Some(at) => *at as i64,
                    None => {
                        return Err(AsmError::NoLabel {
                            line: p.line,
                            label: name.clone(),
                        })
                    }
                },
            };
            let disp = to - (p.ins.offset as i64 + 2);
            let fits = match width {
                Type::S8 => i8::try_from(disp).is_ok(),
                _ => i32::try_from(disp).is_ok(),
            };
            if !fits {
                return Err(AsmError::TooFar {
                    line: p.line,
                    mnemonic: op(p.ins.opcode).map_or("op", |row| row.name),
                    disp,
                    width: width.bytes(),
                });
            }
            let n = width.bytes() as usize;
            p.ins.operands[*place..*place + n].copy_from_slice(&disp.to_le_bytes()[..n]);
        }
        if let Some(row) = op(p.ins.opcode).filter(|row| row.act == Act::Switch) {
            let mut count = 0;
            let mut table = 0;
            for (field, value, _) in values(row, &p.ins) {
                match field.0 {
                    "count" => count = value as u32,
                    "table" => table = value as u32,
                    _ => {}
                }
            }
            out.switches.push(Switch {
                at: p.ins.offset,
                origin: p.origin,
                count,
                table,
            });
        }
        out.bytes.extend(encode(&p.ins));
        out.instructions.push(p.ins);
    }
    Ok(out)
}

/// Each mnemonic of the table and its opcode.
fn mnemonics() -> HashMap<&'static str, u16> {
    (0..opcode::COUNT)
        .filter_map(|o| op(o).map(|row| (row.name, o)))
        .collect()
}

/// The opcode a mnemonic names: one of the table, or `op_XXX` for an opcode of which only the length is known.
fn opcode_named(name: &str, mnemonics: &HashMap<&'static str, u16>) -> Option<u16> {
    if let Some(found) = mnemonics.get(name) {
        return Some(*found);
    }
    let hex = name.strip_prefix("op_").filter(|h| h.len() == 3)?;
    let o = u16::from_str_radix(hex, 16).ok()?;
    (opcode::spec(o).is_some() && op(o).is_none()).then_some(o)
}

fn is_hex(token: &str, digits: usize) -> bool {
    token.len() >= digits && token.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_label(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A line's offset column where it has one, its opcode, and the tokens of its operands.
fn columns<'t>(
    tokens: &'t [&'t str],
    mnemonics: &HashMap<&'static str, u16>,
) -> Result<(Option<usize>, u16, &'t [&'t str]), String> {
    if let [offset, opcode_column, mnemonic, rest @ ..] = tokens {
        if is_hex(offset, 6) && opcode_column.len() == 3 && is_hex(opcode_column, 3) {
            let stated = u16::from_str_radix(opcode_column, 16).map_err(|e| e.to_string())?;
            let origin = usize::from_str_radix(offset, 16).map_err(|e| e.to_string())?;
            return match opcode_named(mnemonic, mnemonics) {
                Some(o) if o == stated => Ok((Some(origin), o, rest)),
                _ => Err(format!(
                    "the opcode column says {stated:#05X} and the mnemonic is `{mnemonic}`"
                )),
            };
        }
    }
    let [mnemonic, rest @ ..] = tokens else {
        return Err("the line holds no instruction".to_owned());
    };
    let o = opcode_named(mnemonic, mnemonics)
        .ok_or_else(|| format!("no instruction is named `{mnemonic}`"))?;
    Ok((None, o, rest))
}

/// A decimal or `0x` hex number.
fn number(token: &str) -> Option<u64> {
    match token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => token.parse().ok(),
    }
}

/// The operand tokens of one line, taken in order.
struct Tokens<'t> {
    rest: &'t [&'t str],
    at: usize,
}

impl<'t> Tokens<'t> {
    fn peek(&self) -> Option<&'t str> {
        self.rest.get(self.at).copied()
    }

    fn next(&mut self, what: &str) -> Result<&'t str, String> {
        let token = self.peek().ok_or_else(|| format!("{what} is missing"))?;
        self.at += 1;
        Ok(token)
    }

    fn keyword(&mut self, word: &str) -> Result<(), String> {
        match self.next(&format!("`{word}`"))? {
            found if found == word => Ok(()),
            found => Err(format!("`{word}` was expected, not `{found}`")),
        }
    }

    fn number(&mut self, what: &str) -> Result<u64, String> {
        let token = self.next(what)?;
        number(token).ok_or_else(|| format!("{what} `{token}` is no number"))
    }

    /// A keyword and the number after it.
    fn after(&mut self, word: &str) -> Result<u64, String> {
        self.keyword(word)?;
        self.number(word)
    }
}

/// The operand bytes a line's tokens state, and its displacement still to resolve.
#[allow(clippy::type_complexity)]
fn read_operands(
    opcode: u16,
    rest: &[&str],
    natives: Option<&NativeAddresses>,
) -> Result<([u8; MAX_OPERANDS], Option<(usize, Type, To)>), String> {
    let mut out = [0u8; MAX_OPERANDS];
    let Some(row) = op(opcode) else {
        let n = usize::from(length(opcode).unwrap_or(2)).saturating_sub(2);
        if rest.len() != n {
            return Err(format!(
                "op_{opcode:03X} holds {n} operand bytes and the line states {}",
                rest.len()
            ));
        }
        for (o, token) in out.iter_mut().zip(rest) {
            *o = byte(token)?;
        }
        return Ok((out, None));
    };
    let mut t = Tokens { rest, at: 0 };
    // The operand a mnemonic carries in itself (`push_param_0 arg0`) says nothing more, so a line may drop it.
    if let Some(implied) = implied(row.act) {
        if t.peek() == Some(implied.as_str()) {
            t.at += 1;
        }
    }
    let mut place = 0;
    let mut rel = None;
    for field in row.fields {
        let width = field.1.bytes() as usize;
        if field.0 == "rel" {
            rel = Some((place, field.1, target(row, &mut t)?));
        } else {
            let bytes = field_bytes(row, field, &mut t, natives)?;
            out[place..place + width].copy_from_slice(&bytes[..width]);
        }
        place += width;
    }
    if let Some(left) = t.peek() {
        return Err(format!("`{left}` is no operand of {}", row.name));
    }
    Ok((out, rel))
}

/// One operand byte printed as two hex digits.
fn byte(token: &str) -> Result<u8, String> {
    (token.len() == 2)
        .then(|| u8::from_str_radix(token, 16).ok())
        .flatten()
        .ok_or_else(|| format!("`{token}` is no operand byte"))
}

/// The test and the target of a jump or branch.
fn target(row: &Spec, t: &mut Tokens<'_>) -> Result<To, String> {
    match (condition(row.act), t.peek()) {
        (Some(test), Some("if")) => {
            t.keyword("if")?;
            let mut stated = Vec::new();
            while let Some(token) = t.peek().filter(|token| *token != "->") {
                stated.push(token);
                t.at += 1;
            }
            if stated.join(" ") != test {
                return Err(format!(
                    "{} tests `{test}`, not `{}`",
                    row.name,
                    stated.join(" ")
                ));
            }
        }
        (Some(test), _) => return Err(format!("{} states its test: `if {test}`", row.name)),
        (None, _) => {}
    }
    t.keyword("->")?;
    let token = t.next("the target")?;
    let (negative, digits) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    if digits.starts_with("0x") || digits.starts_with("0X") {
        let value = number(digits).and_then(|v| i64::try_from(v).ok());
        let value = value.ok_or_else(|| format!("the target `{token}` is no offset"))?;
        return Ok(To::Offset(if negative { -value } else { value }));
    }
    if is_label(token) {
        return Ok(To::Label(token.to_owned()));
    }
    Err(format!(
        "the target `{token}` is neither an offset nor a label"
    ))
}

/// The bytes of one operand that is no displacement, low byte first, as many as the field holds.
fn field_bytes(
    row: &Spec,
    field: &Field,
    t: &mut Tokens<'_>,
    natives: Option<&NativeAddresses>,
) -> Result<[u8; 8], String> {
    let (name, width) = (field.0, field.1.bytes());
    let value: u64 = match name {
        "index" | "first" => match (frame(row.act), row.act) {
            (Some(frame), _) => {
                let prefix = match frame {
                    Frame::Param => "arg",
                    Frame::Local => "local",
                };
                let token = t.next("the slot")?;
                let digits = token.strip_prefix(prefix);
                let slot = digits.and_then(|d| d.parse::<u64>().ok());
                slot.ok_or_else(|| format!("`{token}` is no slot `{prefix}N`"))?
            }
            (None, Act::BuiltinGlobal) => t.after("global")?,
            (None, _) => t.after(name)?,
        },
        "count" if row.act == Act::Switch => t.after("cases")?,
        "count" | "cells" => t.after("slots")?,
        "size" => t.after("bytes")?,
        "offset" => match row.act {
            Act::Call | Act::PushFunction | Act::TailCall => {
                t.keyword("->")?;
                t.after("func")?
            }
            Act::PushString => t.after("data")?,
            act => {
                let token = t.next("the offset")?;
                let stated = token.strip_prefix('+').and_then(number);
                let stated = stated.ok_or_else(|| format!("`{token}` is no offset `+0x...`"))?;
                stated.checked_sub(base(act)).ok_or_else(|| {
                    format!(
                        "{} adds {:#X} to its offset, more than `{token}`",
                        row.name,
                        base(act)
                    )
                })?
            }
        },
        "import" => t.after("import")?,
        "frame" => {
            let args = t.after("args")?;
            let locals = t.after("locals")?;
            let own = locals.checked_sub(4).filter(|own| *own < 16);
            match own {
                Some(own) if args < 16 => (args << 4) | own,
                _ => {
                    return Err(format!(
                        "a frame of one byte holds args 0 to 15 and locals 4 to 19, not args {args} locals {locals}"
                    ))
                }
            }
        }
        "args" | "params" => t.after("args")?,
        "locals" => {
            let locals = t.after("locals")?;
            (locals.checked_sub(4))
                .ok_or_else(|| format!("a frame has at least 4 locals, not {locals}"))?
        }
        "returns" => t.after("results")?,
        "align_log2" if t.peek() == Some("align_log2") => t.after("align_log2")?,
        "align_log2" => {
            let align = t.after("align")?;
            if !align.is_power_of_two() {
                return Err(format!("align {align} is no power of two"));
            }
            u64::from(align.trailing_zeros())
        }
        "rva" => {
            let token = t.next("the native")?;
            match number(token).filter(|_| token.starts_with("0x")) {
                Some(rva) => rva,
                None => u64::from(native_named(token, natives)?),
            }
        }
        "type" => t.after("type")?,
        "table" => t.after("table")?,
        "zero" if t.peek() == Some("zero") => t.after("zero")?,
        "zero" => 0,
        "raw" | "raw_4" | "program" => {
            let mut bytes = [0u8; 8];
            for b in bytes.iter_mut().take(width as usize) {
                *b = byte(t.next("an operand byte")?)?;
            }
            return Ok(bytes);
        }
        "slot" | "method" | "depth" | "mode" | "flags" => t.after(name)?,
        _ => {
            let token = t.next(name)?;
            number(token)
                .filter(|_| token.starts_with("0x"))
                .ok_or_else(|| format!("`{token}` is no constant `0x...`"))?
        }
    };
    if width < 8 && value >> (8 * width) != 0 {
        return Err(format!(
            "{value} does not fit the {width}-byte operand `{name}` of {}",
            row.name
        ));
    }
    Ok(value.to_le_bytes())
}

/// The address of the one native `natives` names `name`.
fn native_named(name: &str, natives: Option<&NativeAddresses>) -> Result<u32, String> {
    let Some(table) = natives else {
        return Err(format!(
            "the native `{name}` is named, and no table of native names was given: give its address `0x...` or the listings"
        ));
    };
    match table.addresses_named(name).as_slice() {
        [rva] => Ok(*rva),
        [] => Err(format!("no native of the table is named `{name}`")),
        many => Err(format!(
            "{} natives of the table are named `{name}`: give its address `0x...`",
            many.len()
        )),
    }
}

#[cfg(test)]
#[path = "compiled_asm_tests.rs"]
mod tests;
