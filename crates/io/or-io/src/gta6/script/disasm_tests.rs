use byteorder::{ByteOrder, LE};

use super::*;
use crate::gta6::script::compiled::{
    check_copy, length, HEADER_LEN, MAX_OPERANDS, NATIVE, OPCODE_MULTIPLIER, OPERAND_KEY,
    OPERAND_KEY_HIGH, OPERAND_MULTIPLIER,
};

const HASH: u32 = 0x0BAD_F00D;
/// What a body pointer adds to the body offset it names.
const POINTER_BASE: u64 = 0x5000_0000;

fn inverse16(m: u16) -> u16 {
    (1..=u16::MAX).find(|x| x.wrapping_mul(m) == 1).unwrap_or(0)
}

fn inverse8(m: u8) -> u8 {
    (1..=u8::MAX).find(|x| x.wrapping_mul(m) == 1).unwrap_or(0)
}

/// One instruction as a body stores it, its operand bytes whitened.
fn encode(op: u16, plain: &[u8]) -> Vec<u8> {
    let mut out = (op.wrapping_mul(inverse16(OPCODE_MULTIPLIER)))
        .to_le_bytes()
        .to_vec();
    let inv = inverse8(OPERAND_MULTIPLIER);
    let key = OPERAND_KEY.iter().chain(&OPERAND_KEY_HIGH);
    out.extend(plain.iter().zip(key).map(|(p, k)| p.wrapping_mul(inv) ^ k));
    out
}

fn body(code: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; HEADER_LEN];
    LE::write_u32(&mut b[0x10..], HASH);
    LE::write_u32(&mut b[0x24..], check_copy(HASH));
    LE::write_u32(&mut b[0x28..], 1);
    LE::write_u32(&mut b[0x2C..], 1);
    LE::write_u32(&mut b[0xB8..], 1);
    LE::write_u64(&mut b[0xE8..], POINTER_BASE + HEADER_LEN as u64);
    LE::write_u32(&mut b[0xF8..], code.len() as u32);
    b.extend_from_slice(code);
    b
}

/// An instruction at `offset` holding `plain` as its decoded operands.
fn at(offset: usize, opcode: u16, plain: &[u8]) -> Instruction {
    let mut operands = [0u8; MAX_OPERANDS];
    operands[..plain.len()].copy_from_slice(plain);
    Instruction {
        offset,
        opcode,
        len: length(opcode).unwrap_or(2),
        operands,
    }
}

/// Two functions: frame entries, locals by index, a field load, a branch, a native, a call, a function reference.
fn two_functions() -> Vec<u8> {
    let parts: [(u16, &[u8]); 12] = [
        (0x83, &[0x21]),
        (0x0C, &[3]),
        (0x0F, &[]),
        (0x3C, &[0x10]),
        (0xAD, &29i32.to_le_bytes()),
        (NATIVE, &[0x0D, 0x0C, 0x0B, 0x0A, 3, 0]),
        (0x85, &[0, 0, 0, 0, 0]),
        (0x7E, &[0, 0xBB, 0x96, 0, 0]),
        (0x9D, &[1]),
        (0x91, &[]),
        (0x18E, &[1, 4, 0, 2]),
        (0x90, &[]),
    ];
    let mut code = Vec::new();
    for (op, plain) in parts {
        assert_eq!(
            length(op),
            Some(2 + plain.len() as u8),
            "opcode {op:#X} has the length this body is built on"
        );
        code.extend(encode(op, plain));
    }
    code
}

fn line<'a>(text: &'a str, offset: &str) -> Vec<&'a str> {
    (text.lines())
        .find(|l| l.split_whitespace().next() == Some(offset))
        .map(|l| l.split_whitespace().collect())
        .unwrap_or_default()
}

#[test]
fn a_hand_built_body_lists_its_functions_and_operands() {
    let b = body(&two_functions());
    let program = Compiled::open(&b).expect("the header reads");
    let out = listing(&program, None).expect("the code decodes");
    assert_eq!((out.functions, out.instructions, out.named), (2, 12, 12));
    assert!(out.text.contains("function 0x000000:"), "{}", out.text);
    assert!(out.text.contains("function 0x00002C:"), "{}", out.text);
    let want: [(&str, &str); 12] = [
        ("000000", "083 enter args 2 locals 5"),
        ("000003", "00C push_local local3"),
        ("000006", "00F push_local_2 local2"),
        ("000008", "03C load_i32_o8 +0x18"),
        ("00000B", "0AD bgt_i32 if a > b -> 0x00002A"),
        ("000011", "08B call_native 0x0A0B0C0D args 3 results 0"),
        ("000019", "085 call import 0 -> func 0x000000"),
        (
            "000020",
            "07E push_function import 0 -> func 0x0096BB flags 0",
        ),
        ("000027", "09D jump_short -> 0x00002A"),
        ("00002A", "091 return_1"),
        ("00002C", "18E enter_w args 1 locals 8 align 4"),
        ("000032", "090 return"),
    ];
    for (offset, rest) in want {
        let mut expected = vec![offset];
        expected.extend(rest.split_whitespace());
        assert_eq!(line(&out.text, offset), expected, "{}", out.text);
    }
    assert!(out
        .text
        .starts_with("; program 0x0BADF00D: 12 instructions in 2 functions"));
}

#[test]
fn a_backward_displacement_counts_from_past_the_opcode_word() {
    assert_eq!(target(&at(0x40, 0x9D, &[(-6i8) as u8])), Some(0x3C));
    assert_eq!(target(&at(0x40, 0xA5, &(-0x43i32).to_le_bytes())), None);
    assert_eq!(
        target(&at(0x40, 0xA5, &(-0x30i32).to_le_bytes())),
        Some(0x12)
    );
    assert_eq!(target(&at(0x40, 0x14, &[1, 0])), None, "no jump, no target");
}

#[test]
fn a_decode_that_stops_is_the_error() {
    let b = body(&encode(NATIVE, &[0, 0]));
    let program = Compiled::open(&b).expect("the header reads");
    assert!(matches!(
        listing(&program, None),
        Err(CompiledError::Truncated { len: 8, .. })
    ));
}
