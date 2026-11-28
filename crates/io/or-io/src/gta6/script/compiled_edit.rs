//! A compiled program edited past its constants: a function laid again from a listing, and a
//! native call pointed at another native.
//!
//! ⚠ A function no longer than the one it replaces is laid in its place and the rest of its
//! bytes made no-ops, so the body keeps its length. A longer one is laid after the last function,
//! before the eight zero bytes every measured program ends its code with, and the old entry
//! becomes a jump to it: a call goes to the container's code pointer plus the offset, so every
//! offset the tables and calls name stays good. The code grows into the zero bytes before the
//! next section where they suffice; otherwise the whole code region is laid again at the body's
//! end and the code pointer moved, which no other section's place depends on (two programs of the
//! build keep their code after their other sections). Only the code pointer and length change in
//! the header: the check copy depends on the program's hash alone, and no other checksum of the
//! code was found. The function's extent runs to the next start the tables, the calls and the
//! entry instructions name, so a function only another program calls and that starts with no
//! entry instruction lies inside it and is written over.

use std::collections::BTreeSet;

use byteorder::{ByteOrder, LE};

use super::disasm::{self, asm};
use super::{Compiled, CompiledError, Instruction, HEADER_LEN, MAX_OPERANDS, NATIVE, POINTER_BASE};
use crate::gta6::script::compiled_write::encode;
use crate::gta6::script::native_addresses::NativeAddresses;
use crate::gta6::script::opcode::Act;
use crate::gta6::script::program::Program;

const NOP: u16 = 0x00;
const PUSH_FUNCTION: u16 = 0x7E;
const ENTER: u16 = 0x83;
const ENTER_FLAGGED: u16 = 0x84;
const CALL: u16 = 0x85;
const CALL_SHORT: u16 = 0x86;
const JUMP: u16 = 0x9C;
const JUMP_SHORT: u16 = 0x9D;
const ENTER_W: u16 = 0x18E;
/// The zero bytes, four no-ops, every measured program's code ends with (710 of 710).
const CODE_TAIL: usize = 8;
/// What a section's place is a multiple of where the code is laid again.
const SECTION_ALIGN: usize = 16;

/// Why an edit of a function or a native call was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FunctionError {
    #[error(transparent)]
    Read(#[from] CompiledError),
    #[error(transparent)]
    Asm(#[from] asm::AsmError),
    #[error("no instruction starts at code offset {offset:#X}")]
    NoInstruction { offset: usize },
    #[error("the instruction at code offset {offset:#X} is {mnemonic}, not a native call")]
    NotANativeCall { offset: usize, mnemonic: String },
    #[error(
        "no call of this program names native {rva:#010X}, and a row of its native table cannot be added: each row's word is enciphered for its program by a rule not decoded, so the header's count and the table would stay a native short"
    )]
    NativeNotCalled { rva: u32 },
    #[error(
        "native {rva:#010X} is called here with {args} arguments and {results} results, and the call at code offset {offset:#X} passes {call_args} and takes {call_results}"
    )]
    Arity {
        offset: usize,
        rva: u32,
        args: u8,
        results: u8,
        call_args: u8,
        call_results: u8,
    },
    #[error(
        "the function at code offset {at:#X} takes {room} bytes, fewer than the jump to its replacement at {to:#X} needs"
    )]
    TooShort { at: usize, room: usize, to: usize },
    #[error("at code offset {at:#X}: one byte is left over, and no instruction is one byte long")]
    Unfillable { at: usize },
    #[error(
        "the switch laid at code offset {at:#X} states no offset column, which says where its cases go: keep the offset the listing printed"
    )]
    SwitchWithoutOrigin { at: usize },
    #[error(
        "the case table at {table:#X} of the pooled data is also the switch's at code offset {other:#X}, so its cases cannot move with this function"
    )]
    SharedTable { table: u32, other: usize },
    #[error("the case table at {table:#X}, {count} cases, lies outside the pooled data")]
    TableOutside { table: u32, count: u32 },
    #[error("the case {case} of the switch at code offset {at:#X} lies past the reach of its 32-bit displacement")]
    CaseTooFar { at: usize, case: u32 },
    #[error("the listing holds no instruction, so the function would run on into the next")]
    Empty,
    #[error(
        "the instruction at code offset {from:#X}, outside the function, goes to {to:#X} inside it, which a replaced function would no longer hold"
    )]
    EnteredFrom { from: usize, to: usize },
    #[error("the code would be {len} bytes, more than its 32-bit length states")]
    TooLong { len: usize },
    #[error("the program written no longer reads as one: {0}")]
    Unread(String),
}

/// Where a replaced function's code went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// In its own place; the body keeps its length.
    InPlace,
    /// After the last function, the code grown into the zero bytes after it or at the body's end.
    Appended,
    /// After the last function, the whole code region laid again from body offset `code_start`.
    Moved { code_start: usize },
}

/// What [`replace_function`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Replaced {
    pub at: usize,
    /// The code offset the new function starts at: `at`, or where it was appended.
    pub laid_at: usize,
    pub old_len: usize,
    pub new_len: usize,
    pub layout: Layout,
}

/// The instruction that starts at code offset `offset`.
fn instruction_at(program: &Compiled, offset: usize) -> Result<Instruction, FunctionError> {
    let found = (program.instructions())
        .find(|i| i.as_ref().map_or(true, |i| i.offset >= offset))
        .transpose()?
        .filter(|i| i.offset == offset);
    found.ok_or(FunctionError::NoInstruction { offset })
}

/// The code offsets functions start at: those the container's reader finds where it reads the body, else offset 0, the entry instructions and the targets of the code's own calls.
pub fn starts(body: &[u8]) -> Result<BTreeSet<usize>, CompiledError> {
    let program = Compiled::open(body)?;
    let len = program.header.code_len;
    if let Ok(read) = Program::read(body) {
        return Ok(read.functions.iter().map(|f| f.at as usize).collect());
    }
    let mut starts = BTreeSet::from([0]);
    for ins in program.instructions() {
        let ins = ins?;
        let o = ins.operands;
        let own = o[0] == 0;
        match ins.opcode {
            ENTER | ENTER_FLAGGED | ENTER_W => {
                starts.insert(ins.offset);
            }
            CALL | PUSH_FUNCTION if own => {
                starts.insert(u32::from_le_bytes([o[1], o[2], o[3], 0]) as usize);
            }
            CALL_SHORT if own => {
                starts.insert(usize::from(u16::from_le_bytes([o[1], o[2]])));
            }
            _ => {}
        }
    }
    starts.retain(|at| *at < len);
    Ok(starts)
}

/// The code range of the function that starts at `at`: up to the next start, or the code's end.
pub fn extent(body: &[u8], at: usize) -> Result<(usize, usize), FunctionError> {
    let program = Compiled::open(body)?;
    instruction_at(&program, at)?;
    let starts = starts(body)?;
    let end = starts.range(at + 1..).next().copied();
    Ok((at, end.unwrap_or(program.header.code_len)))
}

/// The function at `at` as a listing [`replace_function`] reads back.
pub fn disasm_function(
    body: &[u8],
    at: usize,
    natives: Option<&NativeAddresses>,
) -> Result<String, FunctionError> {
    let (at, end) = extent(body, at)?;
    let program = Compiled::open(body)?;
    Ok(disasm::function_listing(&program, at, end, natives)?)
}

fn plain(opcode: u16, operands: &[u8]) -> Instruction {
    let mut o = [0u8; MAX_OPERANDS];
    o[..operands.len()].copy_from_slice(operands);
    Instruction {
        offset: 0,
        opcode,
        len: super::length(opcode).unwrap_or(2),
        operands: o,
    }
}

/// Instructions that do nothing and take `left` bytes: no-ops, and a short jump to the next instruction where `left` is odd.
fn filler(left: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(left);
    let nops = match left {
        1 => return None,
        n if n % 2 == 1 => {
            out.extend(encode(&plain(JUMP_SHORT, &[1])));
            (n - 3) / 2
        }
        n => n / 2,
    };
    for _ in 0..nops {
        out.extend(encode(&plain(NOP, &[])));
    }
    Some(out)
}

/// A jump from `at` to `to` and the no-ops after it, `room` bytes in all.
fn entry_jump(at: usize, room: usize, to: usize) -> Result<Vec<u8>, FunctionError> {
    let disp = to as i64 - (at as i64 + 2);
    let short = i8::try_from(disp).ok();
    let jumps = [
        i32::try_from(disp)
            .ok()
            .map(|d| plain(JUMP, &d.to_le_bytes())),
        short.map(|d| plain(JUMP_SHORT, &d.to_le_bytes())),
    ];
    let mut too_short = true;
    for jump in jumps.into_iter().flatten() {
        let Some(left) = room.checked_sub(usize::from(jump.len)) else {
            continue;
        };
        too_short = false;
        if let Some(fill) = filler(left) {
            let mut out = encode(&jump);
            out.extend(fill);
            return Ok(out);
        }
    }
    Err(match too_short {
        true => FunctionError::TooShort { at, room, to },
        false => FunctionError::Unfillable { at },
    })
}

/// The body offset of the first section after the code, by the pointers of the header; the body's end where none is.
fn next_section(body: &[u8], code_end: usize) -> usize {
    let pointed = (0x08..HEADER_LEN).step_by(8).filter(|at| *at != 0xE8);
    let offsets = pointed.filter_map(|at| LE::read_u64(&body[at..]).checked_sub(POINTER_BASE));
    let offsets = offsets.filter_map(|o| usize::try_from(o).ok());
    (offsets.filter(|o| *o >= code_end && *o <= body.len()))
        .min()
        .unwrap_or(body.len())
}

fn align(at: usize) -> usize {
    at.div_ceil(SECTION_ALIGN) * SECTION_ALIGN
}

/// A switch's operand `name`, `None` for any other instruction.
fn switch_field(ins: &Instruction, name: &str) -> Option<u32> {
    let row = disasm::op(ins.opcode).filter(|row| row.act == Act::Switch)?;
    let mut place = 0;
    for field in row.fields {
        let width = field.1.bytes() as usize;
        if field.0 == name {
            let bytes = ins.operands.get(place..place + width)?;
            return Some(bytes.iter().rev().fold(0, |v, b| (v << 8) | u32::from(*b)));
        }
        place += width;
    }
    None
}

/// The case table a switch names, `None` for any other instruction.
fn switch_table(ins: &Instruction) -> Option<u32> {
    switch_field(ins, "table")
}

/// Where in `body` the pooled data the case tables lie in starts, and its length.
fn pooled(body: &[u8]) -> (usize, usize) {
    let at = LE::read_u64(&body[0xF0..]).checked_sub(POINTER_BASE);
    let at = at
        .and_then(|o| usize::try_from(o).ok())
        .unwrap_or(usize::MAX);
    (at, LE::read_u32(&body[0xFC..]) as usize)
}

/// The code offsets a switch's cases go to, counted from the switch; none for any other instruction.
fn switch_cases(body: &[u8], ins: &Instruction) -> Vec<i64> {
    let (Some(table), Some(count)) = (switch_table(ins), switch_field(ins, "count")) else {
        return Vec::new();
    };
    let (blob_at, blob_len) = pooled(body);
    (0..count as usize)
        .filter_map(|case| {
            let place = (table as usize).checked_add(4 * case)?;
            let at = blob_at
                .checked_add(place)
                .filter(|_| place + 4 <= blob_len)?;
            let rel = LE::read_i32(body.get(at..at.checked_add(4)?)?);
            Some(ins.offset as i64 + 2 + i64::from(rel))
        })
        .collect()
}

/// Refused where an instruction outside `[at, end)` jumps, branches or switches past its start
/// into it: code shared across functions, which a replaced function would no longer hold.
fn entered_from(
    program: &Compiled,
    body: &[u8],
    at: usize,
    end: usize,
) -> Result<(), FunctionError> {
    let inside = |t: i64| (at as i64) < t && t < end as i64;
    for ins in program.instructions() {
        let ins = ins?;
        if (at..end).contains(&ins.offset) {
            continue;
        }
        let jumps = disasm::target(&ins).map(|t| t as i64);
        let mut goes = jumps.into_iter().chain(switch_cases(body, &ins));
        if let Some(to) = goes.find(|t| inside(*t)) {
            return Err(FunctionError::EnteredFrom {
                from: ins.offset,
                to: to as usize,
            });
        }
    }
    Ok(())
}

/// Points each case of the switches a listing laid at what its line's targets became: the table keeps its place, its entries are counted from the switch.
fn move_cases(out: &mut [u8], laid: &asm::Assembled) -> Result<(), FunctionError> {
    let (blob_at, blob_len) = pooled(out);
    let mut writes: Vec<(usize, i32)> = Vec::new();
    for switch in &laid.switches {
        let origin = switch
            .origin
            .ok_or(FunctionError::SwitchWithoutOrigin { at: switch.at })?;
        let outside = FunctionError::TableOutside {
            table: switch.table,
            count: switch.count,
        };
        let bytes = (switch.count as usize).checked_mul(4);
        let end = bytes.and_then(|n| n.checked_add(switch.table as usize));
        let table = match end {
            Some(end)
                if end <= blob_len && blob_at.checked_add(end).is_some_and(|e| e <= out.len()) =>
            {
                blob_at + switch.table as usize
            }
            _ => return Err(outside),
        };
        for case in 0..switch.count {
            let place = table + case as usize * 4;
            let old = LE::read_i32(&out[place..]);
            let was = origin as i64 + 2 + i64::from(old);
            let now = usize::try_from(was)
                .ok()
                .and_then(|was| laid.labels.get(&was))
                .map_or(was, |at| *at as i64);
            let rel = i32::try_from(now - (switch.at as i64 + 2)).map_err(|_| {
                FunctionError::CaseTooFar {
                    at: switch.at,
                    case,
                }
            })?;
            if rel != old {
                writes.push((place, rel));
            }
        }
        if writes
            .iter()
            .any(|(place, _)| (table..table + 4 * switch.count as usize).contains(place))
        {
            let program = Compiled::open(out)?;
            for ins in program.instructions() {
                let ins = ins?;
                if ins.offset != switch.at && switch_table(&ins) == Some(switch.table) {
                    return Err(FunctionError::SharedTable {
                        table: switch.table,
                        other: ins.offset,
                    });
                }
            }
        }
    }
    for (place, rel) in writes {
        LE::write_i32(&mut out[place..], rel);
    }
    Ok(())
}

/// The body with the function at code offset `at` replaced by the listing `text`; a native the listing names is looked up in `natives`.
pub fn replace_function(
    body: &[u8],
    at: usize,
    text: &str,
    natives: Option<&NativeAddresses>,
) -> Result<(Vec<u8>, Replaced), FunctionError> {
    let program = Compiled::open(body)?;
    let header = program.header;
    let (at, end) = extent(body, at)?;
    entered_from(&program, body, at, end)?;
    let old_len = end - at;
    let reads = Program::read(body).is_ok();
    let measured = asm::assemble(text, at, natives)?;
    if measured.instructions.is_empty() {
        return Err(FunctionError::Empty);
    }
    let new_len = measured.bytes.len();
    let code = &body[header.code_start..header.code_start + header.code_len];

    let in_place = (new_len <= old_len)
        .then(|| filler(old_len - new_len))
        .flatten();
    let mut out = body.to_vec();
    let (laid, layout) = match in_place {
        Some(fill) => {
            let start = header.code_start + at;
            out[start..start + new_len].copy_from_slice(&measured.bytes);
            out[start + new_len..start + old_len].copy_from_slice(&fill);
            (measured, Layout::InPlace)
        }
        None => {
            let tail_at = header.code_len.checked_sub(CODE_TAIL).filter(|t| {
                *t > at
                    && code[*t..].iter().all(|b| *b == 0)
                    && instruction_at(&program, *t).is_ok()
            });
            let insert = tail_at.unwrap_or(header.code_len);
            let laid = asm::assemble(text, insert, natives)?;
            let mut grown = Vec::with_capacity(code.len() + laid.bytes.len());
            grown.extend_from_slice(&code[..insert]);
            grown.extend_from_slice(&laid.bytes);
            grown.extend_from_slice(&code[insert..]);
            let room = end.min(insert) - at;
            grown[at..at + room].copy_from_slice(&entry_jump(at, room, insert)?);
            let len = u32::try_from(grown.len())
                .map_err(|_| FunctionError::TooLong { len: grown.len() })?;
            let old_end = header.code_start + header.code_len;
            let next = next_section(body, old_end);
            // Only zero bytes, which no section holds, are grown into.
            let free = body[old_end..next].iter().all(|b| *b == 0);
            let fits = header.code_start + grown.len() <= next || next == body.len();
            let layout = if free && fits {
                let end = header.code_start + grown.len();
                if end > out.len() {
                    out.resize(align(end), 0);
                }
                out[header.code_start..end].copy_from_slice(&grown);
                Layout::Appended
            } else {
                out[header.code_start..old_end].fill(0);
                let code_start = align(out.len());
                out.resize(code_start, 0);
                out.extend_from_slice(&grown);
                out.resize(align(out.len()), 0);
                LE::write_u64(&mut out[0xE8..], POINTER_BASE + code_start as u64);
                Layout::Moved { code_start }
            };
            LE::write_u32(&mut out[0xF8..], len);
            (laid, layout)
        }
    };
    move_cases(&mut out, &laid)?;
    Compiled::open(&out)?.facts()?;
    if reads {
        Program::read(&out).map_err(|e| FunctionError::Unread(e.to_string()))?;
    }
    let laid_at = laid.instructions.first().map_or(at, |i| i.offset);
    Ok((
        out,
        Replaced {
            at,
            laid_at,
            old_len,
            new_len,
            layout,
        },
    ))
}

/// Point the native call at code offset `offset` at native `rva`, which another call of the program already names with the same counts.
pub fn set_native_call(body: &mut [u8], offset: usize, rva: u32) -> Result<(), FunctionError> {
    let program = Compiled::open(body)?;
    let ins = instruction_at(&program, offset)?;
    if ins.opcode != NATIVE {
        let mnemonic = disasm::mnemonic(ins.opcode)
            .map_or_else(|| format!("op_{:03X}", ins.opcode), str::to_owned);
        return Err(FunctionError::NotANativeCall { offset, mnemonic });
    }
    let calls = program.natives()?;
    let start = program.header.code_start;
    let Some(named) = calls.iter().find(|call| call.rva == rva) else {
        return Err(FunctionError::NativeNotCalled { rva });
    };
    let (call_args, call_results) = (ins.operands[4], ins.operands[5]);
    if (named.args, named.returns) != (call_args, call_results) {
        return Err(FunctionError::Arity {
            offset,
            rva,
            args: named.args,
            results: named.returns,
            call_args,
            call_results,
        });
    }
    let mut edited = ins;
    edited.operands[..4].copy_from_slice(&rva.to_le_bytes());
    let at = start + offset;
    body[at..at + usize::from(ins.len)].copy_from_slice(&encode(&edited));
    Ok(())
}

#[cfg(test)]
#[path = "compiled_edit_tests.rs"]
mod tests;
