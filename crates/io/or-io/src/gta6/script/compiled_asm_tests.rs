use byteorder::{ByteOrder, LE};

use super::*;
use crate::gta6::script::compiled::disasm::{listing, target};
use crate::gta6::script::compiled::{
    check_copy, Compiled, HEADER_LEN, NATIVE, POINTER_BASE, TAIL_CALL,
};

const HASH: u32 = 0x0BAD_F00D;

/// An instruction holding `plain` as its decoded operands.
fn ins(opcode: u16, plain: &[u8]) -> Instruction {
    let mut operands = [0u8; MAX_OPERANDS];
    let n = plain.len().min(MAX_OPERANDS);
    operands[..n].copy_from_slice(&plain[..n]);
    Instruction {
        offset: 0,
        opcode,
        len: length(opcode).expect("an opcode of the table"),
        operands,
    }
}

fn code(parts: &[Instruction]) -> Vec<u8> {
    parts.iter().flat_map(encode).collect()
}

fn body(code: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; HEADER_LEN];
    LE::write_u32(&mut b[0x10..], HASH);
    LE::write_u32(&mut b[0x24..], check_copy(HASH));
    LE::write_u64(&mut b[0xE8..], POINTER_BASE + HEADER_LEN as u64);
    LE::write_u32(&mut b[0xF8..], code.len() as u32);
    b.extend_from_slice(code);
    b
}

/// The listing a code region prints, assembled again from code offset 0.
fn round_trip(code: &[u8]) -> (String, Vec<u8>) {
    let b = body(code);
    let program = Compiled::open(&b).expect("the header reads");
    let text = listing(&program, None).expect("the code decodes").text;
    let again = assemble(&text, 0, None).unwrap_or_else(|e| panic!("{e}\n{text}"));
    (text, again.bytes)
}

#[test]
fn a_listing_of_several_functions_is_the_identity() {
    let parts = [
        ins(0x83, &[0x21]),
        ins(0x0C, &[3]),
        ins(0x0F, &[]),
        ins(0x3C, &[0x10]),
        ins(0xAD, &17i32.to_le_bytes()),
        ins(NATIVE, &[0x0D, 0x0C, 0x0B, 0x0A, 3, 0]),
        ins(0x85, &[0, 0, 0, 0, 0]),
        ins(0x7E, &[0, 0xBB, 0x96, 0, 0]),
        ins(0x9D, &[1]),
        ins(0x91, &[]),
        ins(0x18E, &[1, 4, 0, 2]),
        ins(0x9D, &[(-5i8) as u8]),
        ins(0x90, &[]),
        ins(TAIL_CALL, &[0; 12]),
    ];
    let code = code(&parts);
    let (text, again) = round_trip(&code);
    assert!(text.contains("function 0x00002C:"), "{text}");
    assert_eq!(again, code, "{text}");
}

#[test]
fn an_offset_column_moves_with_its_line_and_any_other_target_stays() {
    // At 0x05 a branch to the return at 0x11, inside the listing; at 0x0B a jump to 0x40, outside it.
    let parts = [
        ins(0x83, &[0x10]),
        ins(0x02, &[]),
        ins(0x9F, &[0x0A, 0, 0, 0]),
        ins(0x9C, &[0x33, 0, 0, 0]),
        ins(0x90, &[]),
    ];
    let code = code(&parts);
    let b = body(&code);
    let program = Compiled::open(&b).expect("the header reads");
    let text = listing(&program, None).expect("decodes").text;
    let moved = assemble(&text, 0x100, None).expect("assembles");
    let branch = moved.instructions[2];
    assert_eq!(branch.offset, 0x105);
    assert_eq!(target(&branch), Some(0x111), "{text}");
    assert_eq!(target(&moved.instructions[3]), Some(0x40), "{text}");
    assert_eq!(moved.labels.get(&0x0B), Some(&0x10B));
    let here = assemble(&text, 0, None).expect("assembles");
    assert_eq!(here.bytes, code);
}

#[test]
fn what_a_listing_cannot_mean_is_refused_by_line() {
    let refused = |text: &str| match assemble(text, 0, None) {
        Err(AsmError::Line { line, what }) => (line, what),
        other => panic!("{text}: {other:?}"),
    };
    assert!(refused("frobnicate").1.contains("no instruction is named"));
    assert!(refused("  000000  090  nop").1.contains("opcode column"));
    assert!(refused("return 5").1.contains("no operand"));
    assert!(refused("push_local local300").1.contains("does not fit"));
    assert!(refused("bgt_i32 if a < b -> 0x000000").1.contains("tests"));
    assert!(refused("bgt_i32 -> 0x000000").1.contains("states its test"));
    assert!(refused("enter args 16 locals 4").1.contains("frame"));
    assert!(refused("x:\nx:\nreturn").1.contains("twice"));
    assert_eq!(refused("return\nend:").0, 2);
    assert!(refused("call_native SET_THING args 3 results 0")
        .1
        .contains("no table of native names"));
    assert_eq!(
        assemble("jump_short -> nowhere", 0, None),
        Err(AsmError::NoLabel {
            line: 1,
            label: "nowhere".to_owned()
        })
    );
    let far = format!("jump_short -> far\n{}far:\nreturn", "nop\n".repeat(100));
    assert!(matches!(
        assemble(&far, 0, None),
        Err(AsmError::TooFar { width: 1, .. })
    ));
}
