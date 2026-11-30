use or_io::container::rpf::RPF9_MAGIC;

use super::*;

/// A program hash that is no game's.
const PROGRAM: u32 = 0x0A0B_0C0D;

/// An instruction written by hand: the word of the opcode named, then each operand byte under the key of its place.
fn insn(name: &str, operands: &[u8]) -> Vec<u8> {
    let opcode = (0..512u16).find(|n| opcode::name(*n) == Some(name));
    let opcode = opcode.expect("an opcode of that name");
    let mut bytes = opcode.wrapping_mul(0x843D).to_le_bytes().to_vec();
    let keyed = operands.iter().zip(0u8..);
    bytes.extend(keyed.map(|(byte, n)| byte.wrapping_mul(0x65) ^ 0x85 ^ 0x11u8.wrapping_mul(n)));
    bytes
}

/// A program of two functions built here: `main` calls one native twice, the other returns its parameter.
fn program() -> Program {
    let native = insn("call_native", &[0x04, 0x03, 0x02, 0x01, 0, 0]);
    let first = [
        insn("enter", &[0x00]),
        native.clone(),
        native,
        insn("return", &[]),
    ];
    let second = [
        insn("enter", &[0x10]),
        insn("push_param_0", &[]),
        insn("return_1", &[]),
    ];
    let (first, second) = (first.concat(), second.concat());
    let split = first.len() as u32;
    let row = |at: u32, end: u32, cells: u32| FunctionRow {
        at,
        end,
        params: cells,
        locals: 4,
        returns: cells,
    };
    Program {
        program: PROGRAM,
        functions: vec![row(0, split, 0), row(split, split + second.len() as u32, 1)],
        code: [first, second].concat(),
        main: Some(0),
        ..Program::default()
    }
}

#[test]
fn a_source_is_refused_by_what_its_first_bytes_say() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        vec![path.display().to_string()]
    };
    let refusal = |paths: &[String], entry: Option<&str>| {
        let refused = source::open(paths, entry, Keys::default());
        refused.err().unwrap_or_default()
    };

    let text = write("listing.ysc.cs", b"// import 1: program_0x0A0B0C0D\n");
    assert!(refusal(&text, None).ends_with("`script lifted` reads it"));

    // An archive with no entry named is refused before any key is looked for.
    let mut archive = RPF9_MAGIC.to_le_bytes().to_vec();
    archive.resize(64, 0);
    let archive = write("demo.rpf", &archive);
    assert!(refusal(&archive, None).contains("with --entry"));

    // Eight zero bytes only send a file to the program reader, whose refusal stands.
    let zeros = [vec![0u8; 8], vec![0x11; 56]].concat();
    let no_program = write("no_program", &zeros);
    assert!(refusal(&no_program, Some("0")).contains("is no archive"));
    let src =
        source::open(&no_program, None, Keys::default()).expect("it starts as a program does");
    assert_eq!(src.bytes, zeros);
    assert!(Program::read(&src.bytes).is_err());
}

#[test]
fn what_is_printed_of_a_program_names_what_a_list_names_and_says_when_none_did() {
    let program = program();
    let src = source::Source {
        bytes: vec![0; 64],
        read_from: "demo".to_owned(),
    };
    let mut names = Names::default();
    let printed = info(&src, &program, &names, false);
    let head = "\
program           0x0A0B0C0D
read from         demo
size              64 byte(s)
code              28 byte(s) in 2 function(s)
";
    assert!(printed.starts_with(head), "{printed}");
    let counted = "natives           1 handler(s) called at 2 site(s)\ninstructions      7\n";
    assert!(printed.contains(counted), "{printed}");
    assert!(
        printed.contains("\nNames: no names list supplied"),
        "{printed}"
    );

    let read = names.read_list("names.tsv", "0x0A0B0C0D\tdemo_program\n");
    assert!(read.is_ok(), "{read:?}");
    let printed = info(&src, &program, &names, false);
    assert!(
        printed.starts_with("program           0x0A0B0C0D (demo_program)\n"),
        "{printed}"
    );
    assert!(printed.contains("\nNames: from `names.tsv`"), "{printed}");
    assert!(!printed.contains("Supply lists with --names"), "{printed}");

    let split = program.functions[1].at;
    let listed = format!(
        "0x000000  {split} byte(s)  0 -> 0  main\n0x{split:06X}  7 byte(s)  1 -> 1  \
         func_{split:06X}\n"
    );
    let whole = Page::default();
    assert_eq!(functions(&program, &names, false, whole), (listed, None));
    let (rows, said) = functions(&program, &names, true, whole);
    assert!(said.is_none());
    let parsed: Value = serde_json::from_str(&rows).unwrap();
    assert_eq!(parsed.as_array().map(Vec::len), Some(2));
    assert_eq!(parsed[0]["name"], "main");
    assert_eq!(parsed[1]["at"], format!("0x{split:06X}"));
    // A function is one line, so a list cut short loses whole functions.
    assert_eq!(rows.lines().count(), 4, "{rows}");

    let page = |offset: usize, limit: Option<usize>| {
        functions(&program, &names, true, Page { offset, limit })
    };
    let (rows, said) = page(0, Some(1));
    let parsed: Value = serde_json::from_str(&rows).unwrap();
    assert_eq!(parsed.as_array().map(Vec::len), Some(1));
    assert_eq!(parsed[0]["name"], "main");
    let said = said.unwrap_or_default();
    assert!(said.contains("functions 0 to 0 of 2"), "{said}");
    assert!(said.ends_with("--offset 1 prints the next"), "{said}");
    let (rows, said) = page(1, Some(5));
    let parsed: Value = serde_json::from_str(&rows).unwrap();
    assert_eq!(parsed[0]["at"], format!("0x{split:06X}"));
    let said = said.unwrap_or_default();
    assert!(
        said.ends_with("functions 1 to 1 of 2, numbered from 0: the last of them"),
        "{said}"
    );
    let (rows, said) = page(7, None);
    assert_eq!(rows, "[]\n");
    assert!(said
        .unwrap_or_default()
        .contains("--offset 7 is past the last"));
    let (text, said) = functions(
        &program,
        &names,
        false,
        Page {
            offset: 1,
            limit: None,
        },
    );
    assert_eq!(
        text,
        format!("0x{split:06X}  7 byte(s)  1 -> 1  func_{split:06X}\n")
    );
    assert!(said.is_some());
    let parsed: Value = serde_json::from_str(&info(&src, &program, &names, true)).unwrap();
    assert_eq!(parsed["name"], "demo_program");
    assert_eq!(parsed["instructions"], 7);
}
