use byteorder::{ByteOrder, LE};

use super::*;
use crate::gta6::script::compiled::check_copy;
use crate::gta6::script::compiled::disasm::target;

const HASH: u32 = 0x0BAD_F00D;

fn ins(opcode: u16, operands: &[u8]) -> Instruction {
    plain(opcode, operands)
}

fn code(parts: &[Instruction]) -> Vec<u8> {
    parts.iter().flat_map(encode).collect()
}

/// A body of `code` after the header and, where `pooled` has bytes, the pooled data 16-aligned after the code.
fn body(code: &[u8], pooled: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; HEADER_LEN];
    LE::write_u32(&mut b[0x10..], HASH);
    LE::write_u32(&mut b[0x24..], check_copy(HASH));
    LE::write_u64(&mut b[0xE8..], POINTER_BASE + HEADER_LEN as u64);
    LE::write_u32(&mut b[0xF8..], code.len() as u32);
    b.extend_from_slice(code);
    if !pooled.is_empty() {
        b.resize(align(b.len()), 0);
        let pooled_at = POINTER_BASE + b.len() as u64;
        LE::write_u64(&mut b[0xF0..], pooled_at);
        LE::write_u32(&mut b[0xFC..], pooled.len() as u32);
        b.extend_from_slice(pooled);
    }
    b.resize(align(b.len()), 0);
    b
}

/// Three functions and the code's tail of eight zero bytes: 0..19, 19..27, 27..32, tail 32..40.
fn three() -> Vec<u8> {
    code(&[
        ins(ENTER, &[0x10]),
        ins(0x02, &[]),
        ins(0x9F, &[10, 0, 0, 0]),
        ins(0x2E, &7u32.to_le_bytes()),
        ins(0x90, &[]),
        ins(ENTER, &[0x21]),
        ins(0x0C, &[3]),
        ins(0x91, &[]),
        ins(ENTER, &[0x00]),
        ins(0x90, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
    ])
}

fn decoded(b: &[u8]) -> Vec<Instruction> {
    let program = Compiled::open(b).expect("the header reads");
    (program.instructions())
        .collect::<Result<_, _>>()
        .expect("the code decodes")
}

fn code_of(b: &[u8]) -> Vec<u8> {
    let program = Compiled::open(b).expect("the header reads");
    let h = program.header;
    b[h.code_start..h.code_start + h.code_len].to_vec()
}

#[test]
fn every_function_disassembled_and_assembled_again_is_the_identity() {
    let b = body(&three(), &[]);
    let found: Vec<usize> = starts(&b).expect("starts").into_iter().collect();
    assert_eq!(found, [0, 19, 27]);
    assert_eq!(extent(&b, 19), Ok((19, 27)));
    assert_eq!(extent(&b, 27), Ok((27, 40)));
    for at in found {
        let text = disasm_function(&b, at, None).expect("the function lists");
        let (out, done) = replace_function(&b, at, &text, None).expect("it assembles");
        assert_eq!(out, b, "function {at:#X}\n{text}");
        assert_eq!(done.layout, Layout::InPlace);
    }
    assert_eq!(
        extent(&b, 4),
        Err(FunctionError::NoInstruction { offset: 4 })
    );
}

#[test]
fn what_does_nothing_fills_any_length_but_one() {
    assert_eq!(filler(0), Some(Vec::new()));
    assert_eq!(filler(1), None);
    for left in 2..40 {
        let fill = filler(left).expect("a length past one");
        assert_eq!(fill.len(), left);
        let mut padded = fill.clone();
        padded.extend(encode(&ins(0x90, &[])));
        let b = body(&padded, &[]);
        let all = decoded(&b);
        assert_eq!(all.last().map(|i| i.opcode), Some(0x90), "{left}");
        for i in &all[..all.len() - 1] {
            match i.opcode {
                NOP => {}
                JUMP_SHORT => assert_eq!(target(i), Some(i.offset + 3), "to the next one"),
                other => panic!("{other:#X} in a filler of {left}"),
            }
        }
    }
}

#[test]
fn a_shorter_function_is_laid_in_place_and_runs_on_into_no_ops() {
    let b = body(&three(), &[]);
    let text = "enter args 1 locals 4\npush_param_0\nreturn\n";
    let (out, done) = replace_function(&b, 0, text, None).expect("it fits");
    assert_eq!(
        done,
        Replaced {
            at: 0,
            laid_at: 0,
            old_len: 19,
            new_len: 7,
            layout: Layout::InPlace
        }
    );
    assert_eq!(out.len(), b.len(), "the body keeps its length");
    let all = decoded(&out);
    let ops: Vec<u16> = all
        .iter()
        .take_while(|i| i.offset < 19)
        .map(|i| i.opcode)
        .collect();
    assert_eq!(&ops[..3], [ENTER, 0x02, 0x90]);
    assert!(ops[3..].iter().all(|op| *op == NOP), "{ops:?}");
    assert_eq!(
        code_of(&out)[19..],
        code_of(&b)[19..],
        "the functions after it stay"
    );
    // The walk from the entry ends at its return: what follows is never reached.
    let end = all.iter().find(|i| i.opcode == 0x90).map(|i| i.offset);
    assert_eq!(end, Some(5));
}

const LONGER: &str = "\
enter args 2 locals 5
push_param_0
push_param_1
bgt_i32 if a > b -> big
return
big:
return_1
";

#[test]
fn a_longer_function_is_appended_and_reached_through_its_jump() {
    let b = body(&three(), &[]);
    let (out, done) = replace_function(&b, 19, LONGER, None).expect("it is appended");
    assert_eq!(done.layout, Layout::Appended);
    assert_eq!((done.laid_at, done.new_len), (32, 17));
    let code = code_of(&out);
    assert_eq!(code.len(), 40 + 17);
    assert!(
        code[code.len() - 8..].iter().all(|b| *b == 0),
        "the tail stays last"
    );
    assert_eq!(code[..19], code_of(&b)[..19]);
    let all = decoded(&out);
    let at = |offset: usize| {
        *all.iter()
            .find(|i| i.offset == offset)
            .expect("an instruction")
    };
    let jump = at(19);
    assert_eq!((jump.opcode, target(&jump)), (JUMP, Some(32)));
    assert_eq!(
        at(25).opcode,
        NOP,
        "the rest of the old function does nothing"
    );
    assert_eq!(at(27).opcode, ENTER, "the next function stays");
    let laid = asm::assemble(LONGER, 32, None).expect("assembles");
    let appended: Vec<Instruction> = all
        .iter()
        .filter(|i| (32..49).contains(&i.offset))
        .copied()
        .collect();
    assert_eq!(appended, laid.instructions);
    assert_eq!(
        target(&at(39)),
        Some(47),
        "the label went where its line was laid"
    );
    assert_eq!(out.len() % 16, 0);
}

#[test]
fn a_longer_function_moves_the_code_where_a_section_follows_it() {
    let pooled: Vec<u8> = (1..=32).collect();
    let b = body(&three(), &pooled);
    let blob_at = (LE::read_u64(&b[0xF0..]) - POINTER_BASE) as usize;
    let (out, done) = replace_function(&b, 19, LONGER, None).expect("the code moves");
    let Layout::Moved { code_start } = done.layout else {
        panic!("{done:?}");
    };
    assert_eq!(code_start, b.len());
    assert_eq!(LE::read_u64(&out[0xE8..]), POINTER_BASE + code_start as u64);
    assert_eq!(
        out[blob_at..blob_at + 32],
        pooled[..],
        "the pooled data keeps its place"
    );
    assert!(
        out[HEADER_LEN..HEADER_LEN + 40].iter().all(|b| *b == 0),
        "the old code is cleared"
    );
    let program = Compiled::open(&out).expect("the header reads");
    assert_eq!(program.header.code_len, 57);
    let jump = *decoded(&out)
        .iter()
        .find(|i| i.offset == 19)
        .expect("the old entry");
    assert_eq!(target(&jump), Some(32));
}

#[test]
fn a_function_too_short_for_a_jump_is_refused() {
    // A function of one `return` at 0, then one at 2 and the code's tail.
    let parts = [
        ins(0x90, &[]),
        ins(ENTER, &[0x00]),
        ins(0x90, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
    ];
    let b = body(&code(&parts), &[]);
    assert_eq!(extent(&b, 0), Ok((0, 2)));
    let empty = replace_function(&b, 0, "; nothing\n", None);
    assert_eq!(empty.map(|_| ()), Err(FunctionError::Empty));
    let refused = replace_function(&b, 0, LONGER, None);
    assert_eq!(
        refused.map(|_| ()),
        Err(FunctionError::TooShort {
            at: 0,
            room: 2,
            to: 7
        })
    );
    // Five bytes take the short jump and a no-op.
    let b = body(&three(), &[]);
    let (out, _) = replace_function(&b, 27, LONGER, None).expect("a short jump reaches");
    let jump = *decoded(&out)
        .iter()
        .find(|i| i.offset == 27)
        .expect("the old entry");
    assert_eq!((jump.opcode, target(&jump)), (JUMP_SHORT, Some(32)));
}

#[test]
fn a_function_another_jumps_into_past_its_start_is_refused() {
    // The first function of `three`, then one at 19 whose short jump at 22 lands at 7, inside it.
    let mut parts = vec![
        ins(ENTER, &[0x10]),
        ins(0x02, &[]),
        ins(0x9F, &[10, 0, 0, 0]),
        ins(0x2E, &7u32.to_le_bytes()),
        ins(0x90, &[]),
        ins(ENTER, &[0x00]),
        ins(JUMP_SHORT, &[(7i8 - 24) as u8]),
        ins(0x90, &[]),
    ];
    parts.extend([ins(NOP, &[]), ins(NOP, &[]), ins(NOP, &[]), ins(NOP, &[])]);
    let b = body(&code(&parts), &[]);
    let jump = *decoded(&b)
        .iter()
        .find(|i| i.offset == 22)
        .expect("the jump");
    assert_eq!(target(&jump), Some(7));
    let text = "enter args 1 locals 4\npush_param_0\nreturn\n";
    let refused = replace_function(&b, 0, text, None).map(|_| ());
    assert_eq!(refused, Err(FunctionError::EnteredFrom { from: 22, to: 7 }));
    // The function holding the jump is replaced: its own jump leaves with it.
    replace_function(&b, 19, "enter args 0 locals 4\nreturn\n", None).expect("it is replaced");
}

/// A function with a switch at 5 of two cases, to 15 and 17, its table at byte 0 of the pooled data; then the code's tail.
fn with_switch() -> (Vec<u8>, Vec<u8>) {
    let code = code(&[
        ins(ENTER, &[0x10]),
        ins(0x02, &[]),
        ins(0x9E, &[2, 0, 0, 0, 0, 0, 0, 0]),
        ins(0x90, &[]),
        ins(0x91, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
        ins(NOP, &[]),
    ]);
    let mut table = 8i32.to_le_bytes().to_vec();
    table.extend(10i32.to_le_bytes());
    (code, table)
}

fn cases(b: &[u8]) -> [i32; 2] {
    let blob = (LE::read_u64(&b[0xF0..]) - POINTER_BASE) as usize;
    [LE::read_i32(&b[blob..]), LE::read_i32(&b[blob + 4..])]
}

#[test]
fn a_switch_takes_its_cases_where_their_lines_went() {
    let (code, table) = with_switch();
    let b = body(&code, &table);
    let text = disasm_function(&b, 0, None).expect("lists");
    let (same, _) = replace_function(&b, 0, &text, None).expect("assembles");
    assert_eq!(same, b);
    // A no-op between the switch and its cases moves both cases two bytes on; one of the tail goes.
    let mut lines: Vec<&str> = text.lines().collect();
    assert!(lines.pop().is_some_and(|l| l.contains(" nop")), "{text}");
    let at = lines
        .iter()
        .position(|l| l.contains("switch"))
        .expect("the switch line");
    lines.insert(at + 1, "nop");
    let (out, done) = replace_function(&b, 0, &lines.join("\n"), None).expect("assembles");
    assert_eq!(done.layout, Layout::InPlace);
    assert_eq!(cases(&out), [10, 12]);
    assert_eq!(cases(&b), [8, 10]);
}

#[test]
fn a_switch_whose_table_another_names_or_with_no_offset_is_refused() {
    let (mut code, table) = with_switch();
    code.truncate(code.len() - 8);
    code.extend(self::code(&[
        ins(ENTER, &[0x10]),
        ins(0x02, &[]),
        ins(0x9E, &[2, 0, 0, 0, 0, 0, 0, 0]),
        ins(0x90, &[]),
    ]));
    let b = body(&code, &table);
    let text = disasm_function(&b, 0, None).expect("lists");
    let mut lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains("switch"))
        .expect("the switch line");
    lines.insert(at + 1, "nop");
    let shared = replace_function(&b, 0, &lines.join("\n"), None);
    assert_eq!(
        shared.map(|_| ()),
        Err(FunctionError::SharedTable {
            table: 0,
            other: 24
        })
    );

    let bare = "enter args 1 locals 4\npush_param_0\nswitch cases 2 table 0x0\nreturn\nreturn_1\n";
    let refused = replace_function(&b, 0, bare, None);
    assert_eq!(
        refused.map(|_| ()),
        Err(FunctionError::SwitchWithoutOrigin { at: 5 })
    );
}

#[test]
fn a_native_call_is_pointed_at_a_native_the_program_calls_with_its_counts() {
    let source = body(
        &code(&[
            ins(NATIVE, &[0x10, 0, 0, 0, 2, 1]),
            ins(NATIVE, &[0x20, 0, 0, 0, 2, 1]),
            ins(NATIVE, &[0x30, 0, 0, 0, 1, 0]),
            ins(0x90, &[]),
        ]),
        &[],
    );
    let mut b = source.clone();
    set_native_call(&mut b, 0, 0x20).expect("the same counts");
    let calls = Compiled::open(&b)
        .and_then(|p| p.natives())
        .expect("decodes");
    assert_eq!(calls[0].rva, 0x20);
    assert_eq!(b.len(), source.len());
    let changed = (0..b.len()).filter(|i| b[*i] != source[*i]).count();
    assert!((1..=4).contains(&changed), "{changed} bytes");

    let mut b = source.clone();
    assert_eq!(
        set_native_call(&mut b, 0, 0x30),
        Err(FunctionError::Arity {
            offset: 0,
            rva: 0x30,
            args: 1,
            results: 0,
            call_args: 2,
            call_results: 1
        })
    );
    assert_eq!(
        set_native_call(&mut b, 0, 0x40),
        Err(FunctionError::NativeNotCalled { rva: 0x40 })
    );
    assert!(matches!(
        set_native_call(&mut b, 24, 0x10),
        Err(FunctionError::NotANativeCall { offset: 24, .. })
    ));
    assert_eq!(
        set_native_call(&mut b, 3, 0x10),
        Err(FunctionError::NoInstruction { offset: 3 })
    );
    assert_eq!(b, source, "a refused edit writes nothing");
}
