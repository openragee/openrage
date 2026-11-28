//! A compiled GTA VI script program as its decrypted body states it: the container header, the
//! instruction stream as plain opcodes and operand bytes, and its native calls.
//!
//! ⚠ This is the view by bytes of the one instruction set in [`super::opcode`]: an opcode's
//! number, its length and how its bytes are deciphered are asked of that table, and nothing here
//! says what an instruction does. The file's own native tables (header +0xA8 and +0xB0) stay
//! undecoded: the interpreter never reads them, and no loader that does was found.

use std::collections::BTreeSet;

use byteorder::{ByteOrder, LE};

use super::opcode as set;

/// The vector the interpreter XORs into the 8 operand bytes after an opcode word, at executable address 0x146178EE0.
pub const OPERAND_KEY: [u8; 8] = [0x85, 0x94, 0xA7, 0xB6, 0xC1, 0xD0, 0xE3, 0xF2];
/// The vector the handlers of the longer instructions XOR into operand bytes 8 to 15, at executable address 0x146178EF0.
pub const OPERAND_KEY_HIGH: [u8; 8] = [0x0D, 0x1C, 0x2F, 0x3E, 0x49, 0x58, 0x6B, 0x7A];
/// The most operand bytes an instruction holds after its opcode word.
pub const MAX_OPERANDS: usize = 16;
/// The multiplier that turns a raw 16-bit code word into its dispatch index.
pub const OPCODE_MULTIPLIER: u16 = set::WORD_MULTIPLIER;
/// The multiplier applied to an operand byte after the XOR, keeping the low byte.
pub const OPERAND_MULTIPLIER: u8 = set::OPERAND_MULTIPLIER;
/// The decoded opcode of a native call: operand bytes 0..4 the native's RVA, 4 the argument count, 5 the result count.
pub const NATIVE: u16 = 0x8B;
/// Each measured build's id (header +0x1C) and the native-handler anchor RVA its check copy masks
/// the program hash with (the game places natives at that RVA less the unmasked value). The two
/// builds hold the one package and instruction set and differ only in these per-executable stamps;
/// a build id or an anchor not here is refused by name, never read as another build's.
pub const MEASURED_BUILDS: &[(u64, u32)] = &[
    (0x5936_CAB2_EADB_CE67, 0x01D1_09B0), // Xbox Series 1.0.2.1
    (0x8581_3A12_EADB_CE67, 0x0419_87F0), // PlayStation 5 01.002.001
];
/// The native anchor of the Xbox build, which [`check_copy`] masks a hash with.
pub const NATIVE_ANCHOR_RVA: u32 = MEASURED_BUILDS[0].1;
/// The bytes of the smallest header, before the code region.
pub const HEADER_LEN: usize = 0x180;

/// What a pointer in the body adds to the body offset it names.
const POINTER_BASE: u64 = 0x5000_0000;

/// Why a body is not read as a compiled program, or its code stopped decoding.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompiledError {
    #[error("the body is {len} bytes, shorter than a program header")]
    Short { len: usize },
    #[error("the body's first 8 bytes are not zero, so it is no compiled program")]
    NoZeroSlot,
    #[error("the check copy {check:#010X} does not match the program hash {hash:#010X}")]
    CheckCopy { hash: u32, check: u32 },
    #[error("the two type counts disagree: {first} and {second}")]
    TypeCounts { first: u32, second: u32 },
    #[error(
        "the code at pointer {pointer:#X}, {len:#X} bytes long, lies outside the {body}-byte body"
    )]
    CodeRange { pointer: u64, len: u32, body: usize },
    #[error("at code offset {offset:#X}: opcode {opcode:#X} is past the interpreter's table")]
    OutOfTable { offset: usize, opcode: u16 },
    #[error("at code offset {offset:#X}: a {len}-byte instruction runs past the code's end")]
    Truncated { offset: usize, len: u8 },
}

/// The decoded opcode of a raw 16-bit code word.
pub fn opcode(word: u16) -> u16 {
    set::of_word(word)
}

/// The decoded operand bytes of the up to 16 raw bytes after an opcode word; bytes past the input stay zero.
// The key of a place is [`OPERAND_KEY`] and then [`OPERAND_KEY_HIGH`], which the instruction set states as one rule.
pub fn operands(raw: &[u8]) -> [u8; MAX_OPERANDS] {
    let mut out = [0u8; MAX_OPERANDS];
    for (place, (o, r)) in out.iter_mut().zip(raw).enumerate() {
        *o = set::plain(*r, place);
    }
    out
}

/// An opcode's instruction length in bytes, the opcode word included, or `None` where it is past the table.
// ⚠ 0x1F9 has a length and no fall-through: the engine writes it over a function in memory, and no file carries it.
pub fn length(opcode: u16) -> Option<u8> {
    let row = set::spec(opcode)?;
    u8::try_from(row.bytes()).ok()
}

/// The check copy a program with `hash` carries at +0x24, under the Xbox build's native anchor.
pub fn check_copy(hash: u32) -> u32 {
    check_copy_with(hash, NATIVE_ANCHOR_RVA)
}

/// The check copy a program with `hash` carries at +0x24 under a given native `anchor`.
pub fn check_copy_with(hash: u32, anchor: u32) -> u32 {
    (hash ^ anchor).rotate_left(12)
}

/// What the program header states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// The joaat of the program's name, at +0x10.
    pub hash: u32,
    /// The types the program defines, at +0x28 and again at +0x2C.
    pub types: u32,
    /// The distinct natives the program calls, at +0xB8.
    pub natives: u32,
    /// The code region's body offset, from the pointer at +0xE8.
    pub code_start: usize,
    /// The code region's length in bytes, at +0xF8.
    pub code_len: usize,
}

impl Header {
    /// Read and check the header at the start of a decrypted body.
    pub fn read(body: &[u8]) -> Result<Self, CompiledError> {
        if body.len() < HEADER_LEN {
            return Err(CompiledError::Short { len: body.len() });
        }
        if LE::read_u64(body) != 0 {
            return Err(CompiledError::NoZeroSlot);
        }
        let hash = LE::read_u32(&body[0x10..]);
        let check = LE::read_u32(&body[0x24..]);
        // The anchor the check copy implies must be a measured build's; the builds differ only here.
        let anchor = check.rotate_right(12) ^ hash;
        if !MEASURED_BUILDS.iter().any(|&(_, a)| a == anchor) {
            return Err(CompiledError::CheckCopy { hash, check });
        }
        let (first, second) = (LE::read_u32(&body[0x28..]), LE::read_u32(&body[0x2C..]));
        if first != second {
            return Err(CompiledError::TypeCounts { first, second });
        }
        let pointer = LE::read_u64(&body[0xE8..]);
        let len = LE::read_u32(&body[0xF8..]);
        let range = (pointer.checked_sub(POINTER_BASE))
            .and_then(|start| usize::try_from(start).ok())
            .filter(|start| *start >= HEADER_LEN)
            .and_then(|start| Some((start, start.checked_add(usize::try_from(len).ok()?)?)))
            .filter(|(_, end)| *end <= body.len());
        let Some((code_start, code_end)) = range else {
            return Err(CompiledError::CodeRange {
                pointer,
                len,
                body: body.len(),
            });
        };
        Ok(Self {
            hash,
            types: first,
            natives: LE::read_u32(&body[0xB8..]),
            code_start,
            code_len: code_end - code_start,
        })
    }
}

/// One decoded instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instruction {
    /// The offset in the code region, the unit a listing's function offsets count in.
    pub offset: usize,
    pub opcode: u16,
    /// The length in bytes, the opcode word included.
    pub len: u8,
    /// The decoded operand bytes, as many as the instruction holds; the rest zero.
    pub operands: [u8; MAX_OPERANDS],
}

/// A native call: where it is and what it states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeCall {
    pub offset: usize,
    /// The native's address relative to the image base.
    pub rva: u32,
    pub args: u8,
    pub returns: u8,
}

/// What a whole program decodes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub header: Header,
    pub instructions: usize,
    pub native_calls: usize,
    /// The distinct natives the calls name, which the header's count states.
    pub natives_found: usize,
}

/// A decrypted body read as a compiled program.
#[derive(Debug, Clone, Copy)]
pub struct Compiled<'a> {
    pub header: Header,
    code: &'a [u8],
}

impl<'a> Compiled<'a> {
    /// Read the header of a decrypted body and hold its code region.
    pub fn open(body: &'a [u8]) -> Result<Self, CompiledError> {
        let header = Header::read(body)?;
        let code = &body[header.code_start..header.code_start + header.code_len];
        Ok(Self { header, code })
    }

    /// The code region's instructions from offset 0, stopping after the first error.
    pub fn instructions(&self) -> Instructions<'a> {
        Instructions {
            code: self.code,
            at: 0,
            failed: false,
        }
    }

    /// Every native call, in code order.
    pub fn natives(&self) -> Result<Vec<NativeCall>, CompiledError> {
        let mut out = Vec::new();
        for ins in self.instructions() {
            let ins = ins?;
            if ins.opcode == NATIVE {
                let o = ins.operands;
                out.push(NativeCall {
                    offset: ins.offset,
                    rva: u32::from_le_bytes([o[0], o[1], o[2], o[3]]),
                    args: o[4],
                    returns: o[5],
                });
            }
        }
        Ok(out)
    }

    /// Decode the whole code region and count what it holds.
    pub fn facts(&self) -> Result<Facts, CompiledError> {
        let instructions = self.instructions().try_fold(0, |n, i| i.map(|_| n + 1))?;
        let natives = self.natives()?;
        let found: BTreeSet<u32> = natives.iter().map(|n| n.rva).collect();
        Ok(Facts {
            header: self.header,
            instructions,
            native_calls: natives.len(),
            natives_found: found.len(),
        })
    }
}

/// A compiled script printed as a listing.
#[path = "disasm.rs"]
pub mod disasm;

/// A function of a compiled script laid again from a listing, and a native call pointed at another native.
#[path = "compiled_edit.rs"]
pub mod edit;

/// The tail call the code patcher writes over a function; a linear decode ends at it.
pub const TAIL_CALL: u16 = 0x1F9;

/// The instructions of a code region, see [`Compiled::instructions`].
#[derive(Debug, Clone)]
pub struct Instructions<'a> {
    code: &'a [u8],
    at: usize,
    failed: bool,
}

impl Instructions<'_> {
    fn next_instruction(&mut self) -> Result<Instruction, CompiledError> {
        let offset = self.at;
        let truncated = |len| CompiledError::Truncated { offset, len };
        let word = (self.code.get(offset..offset + 2)).ok_or_else(|| truncated(2))?;
        let opcode = opcode(LE::read_u16(word));
        let len = length(opcode).ok_or(CompiledError::OutOfTable { offset, opcode })?;
        let end = offset + usize::from(len);
        let bytes = (self.code.get(offset..end)).ok_or_else(|| truncated(len))?;
        self.at += usize::from(len);
        Ok(Instruction {
            offset,
            opcode,
            len,
            operands: operands(&bytes[2..]),
        })
    }
}

impl Iterator for Instructions<'_> {
    type Item = Result<Instruction, CompiledError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.at >= self.code.len() {
            return None;
        }
        let item = self.next_instruction();
        // Past the patched tail call lie the overwritten function's stale bytes, not code.
        self.failed = item.as_ref().map_or(true, |i| i.opcode == TAIL_CALL);
        Some(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: u32 = 0x1234_5678;

    /// The multiplicative inverse of an odd `m` modulo 2^16.
    fn inverse16(m: u16) -> u16 {
        (1..=u16::MAX).find(|x| x.wrapping_mul(m) == 1).unwrap_or(0)
    }

    fn inverse8(m: u8) -> u8 {
        (1..=u8::MAX).find(|x| x.wrapping_mul(m) == 1).unwrap_or(0)
    }

    /// One instruction as the game stores it: the opcode word and its operand bytes whitened.
    fn encode(op: u16, plain: &[u8]) -> Vec<u8> {
        let mut out = op
            .wrapping_mul(inverse16(OPCODE_MULTIPLIER))
            .to_le_bytes()
            .to_vec();
        let inv = inverse8(OPERAND_MULTIPLIER);
        let key = OPERAND_KEY.iter().chain(&OPERAND_KEY_HIGH);
        out.extend(plain.iter().zip(key).map(|(p, k)| p.wrapping_mul(inv) ^ k));
        out
    }

    /// A body with a native call and a return in its code.
    fn body(code: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_LEN];
        LE::write_u32(&mut b[0x10..], HASH);
        LE::write_u32(&mut b[0x24..], check_copy(HASH));
        LE::write_u32(&mut b[0x28..], 3);
        LE::write_u32(&mut b[0x2C..], 3);
        LE::write_u32(&mut b[0xB8..], 1);
        LE::write_u64(&mut b[0xE8..], POINTER_BASE + HEADER_LEN as u64);
        LE::write_u32(&mut b[0xF8..], code.len() as u32);
        b.extend_from_slice(code);
        b
    }

    fn native_then_return() -> Vec<u8> {
        let mut code = encode(NATIVE, &[0x56, 0x34, 0x12, 0x00, 2, 1]);
        code.extend(encode(0x90, &[]));
        code
    }

    #[test]
    fn a_hand_built_program_decodes_its_native_call() {
        let b = body(&native_then_return());
        let program = Compiled::open(&b).expect("the header reads");
        assert_eq!(program.header.hash, HASH);
        assert_eq!(program.header.code_start, HEADER_LEN);
        let natives = program.natives().expect("the code decodes");
        let want = NativeCall {
            offset: 0,
            rva: 0x0012_3456,
            args: 2,
            returns: 1,
        };
        assert_eq!(natives, vec![want]);
        let facts = program.facts().expect("the code decodes");
        assert_eq!((facts.instructions, facts.native_calls), (2, 1));
        assert_eq!(facts.natives_found as u32, facts.header.natives);
    }

    #[test]
    fn a_wrong_multiplier_does_not_decode() {
        let code = native_then_return();
        let word = LE::read_u16(&code);
        assert_eq!(opcode(word), NATIVE);
        assert_ne!(word.wrapping_mul(OPCODE_MULTIPLIER + 2), NATIVE);
        let right = operands(&code[2..8]);
        let mut wrong = [0u8; 6];
        for ((w, r), k) in wrong.iter_mut().zip(&code[2..8]).zip(OPERAND_KEY) {
            *w = (r ^ k).wrapping_mul(OPERAND_MULTIPLIER + 2);
        }
        assert_eq!(right[..6], [0x56, 0x34, 0x12, 0x00, 2, 1]);
        assert_ne!(wrong, right[..6]);
    }

    #[test]
    fn a_header_whose_fields_disagree_is_refused() {
        let good = body(&native_then_return());
        let with = |at: usize, v: u32| {
            let mut b = good.clone();
            LE::write_u32(&mut b[at..], v);
            Header::read(&b)
        };
        assert_eq!(with(0, 1), Err(CompiledError::NoZeroSlot));
        assert!(matches!(
            with(0x24, HASH.rotate_left(12)),
            Err(CompiledError::CheckCopy { .. })
        ));
        assert!(matches!(
            with(0x2C, 4),
            Err(CompiledError::TypeCounts { .. })
        ));
        assert!(matches!(
            with(0xF8, 0x1000),
            Err(CompiledError::CodeRange { .. })
        ));
        assert!(matches!(
            with(0xE8, 0x100),
            Err(CompiledError::CodeRange { .. })
        ));
        assert_eq!(
            Header::read(&good[..0x100]),
            Err(CompiledError::Short { len: 0x100 })
        );
    }

    /// The opcodes, offsets and lengths a code region decodes to.
    fn sweep(code: &[u8]) -> Vec<(u16, usize, u8)> {
        let b = body(code);
        let program = Compiled::open(&b).expect("the header reads");
        (program.instructions())
            .map(|i| i.map(|i| (i.opcode, i.offset, i.len)))
            .collect::<Result<_, _>>()
            .expect("the code decodes")
    }

    #[test]
    fn every_opcode_of_the_table_has_a_length() {
        for op in 0..set::COUNT {
            let len = length(op).unwrap_or(0);
            assert!((2..=2 + MAX_OPERANDS as u8).contains(&len), "{op:#X}");
        }
        assert_eq!(length(set::COUNT), None);
        // The lengths the interpreter steps by, for opcodes no file was seen to hold.
        let stepped = [(0x87, 8), (0x18F, 9), (0x190, 8), (0x192, 5), (0x1D1, 4)];
        for (op, len) in stepped {
            assert_eq!(length(op), Some(len), "{op:#X}");
        }
        assert_eq!(
            (length(0x1FA), length(0x205), length(0x211)),
            (Some(2), Some(8), Some(7))
        );
    }

    #[test]
    fn the_two_key_vectors_are_the_one_rule_of_the_instruction_set() {
        let keys = OPERAND_KEY.iter().chain(&OPERAND_KEY_HIGH);
        for (place, key) in keys.enumerate() {
            assert_eq!(set::key(place), *key, "place {place}");
        }
        assert_eq!(
            set::spec(NATIVE).map(|row| row.act),
            Some(set::Act::CallNative)
        );
        assert_eq!(
            set::spec(TAIL_CALL).map(|row| row.act),
            Some(set::Act::TailCall)
        );
    }

    #[test]
    fn the_shared_count_handler_sizes_0x1d3_and_0x1d4_apart() {
        let mut code = encode(0x1D3, &[]);
        code.extend(encode(0x1D4, &[2]));
        code.extend(encode(0x90, &[]));
        let want = vec![(0x1D3, 0, 2), (0x1D4, 2, 3), (0x90, 5, 2)];
        assert_eq!(sweep(&code), want);
    }

    #[test]
    fn operand_bytes_past_the_eighth_take_the_high_key() {
        let plain: Vec<u8> = (1..=16).collect();
        let mut code = encode(0x32, &plain);
        code.extend(encode(0x90, &[]));
        let b = body(&code);
        let program = Compiled::open(&b).expect("the header reads");
        let first = (program.instructions().next())
            .expect("an instruction")
            .expect("it decodes");
        assert_eq!((first.opcode, first.len), (0x32, 18));
        assert_eq!(first.operands.to_vec(), plain);

        let mut low_key_only = [0u8; MAX_OPERANDS];
        for ((o, r), k) in low_key_only
            .iter_mut()
            .zip(&code[2..18])
            .zip(OPERAND_KEY.iter().cycle())
        {
            *o = (r ^ k).wrapping_mul(OPERAND_MULTIPLIER);
        }
        assert_eq!(low_key_only[..8], plain[..8]);
        assert_ne!(low_key_only[8..], plain[8..]);
    }

    #[test]
    fn the_patched_tail_call_decodes_its_program_pointer_and_offset() {
        // The game's code patcher stores this raw opcode word, already whitened.
        assert_eq!(opcode(0xDC55), 0x1F9);
        let mut plain = 0x0000_0001_2345_6780u64.to_le_bytes().to_vec();
        plain.extend(0x0004_1F00u32.to_le_bytes());
        let mut code = encode(0x1F9, &plain);
        code.extend(encode(0x90, &[]));
        assert_eq!(sweep(&code), vec![(0x1F9, 0, 14)], "the decode ends at it");
        let o = operands(&code[2..14]);
        assert_eq!(LE::read_u64(&o), 0x0000_0001_2345_6780);
        assert_eq!(LE::read_u32(&o[8..]), 0x0004_1F00);
    }

    #[test]
    fn an_opcode_past_the_table_stops_the_decode() {
        let mut code = encode(0x90, &[]);
        code.extend(encode(set::COUNT, &[]));
        let b = body(&code);
        let program = Compiled::open(&b).expect("the header reads");
        let read: Vec<_> = program.instructions().collect();
        assert_eq!(read.len(), 2);
        assert_eq!(
            read[1],
            Err(CompiledError::OutOfTable {
                offset: 2,
                opcode: set::COUNT
            })
        );
        let b = body(&encode(NATIVE, &[0, 0]));
        assert!(matches!(
            Compiled::open(&b).and_then(|p| p.facts()),
            Err(CompiledError::Truncated { len: 8, .. })
        ));
    }
}
