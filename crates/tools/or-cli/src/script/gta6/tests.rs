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

/// What a decompile of all of a program is asked with no project, no list and nothing more to say.
fn ask<'a>(names: &'a Names, options: Options, only: &'a [String]) -> Decompile<'a> {
    Decompile {
        names,
        project: None,
        project_said: "none",
        options,
        only,
        classes: &[],
        with_classes: false,
        said: &[],
        conventions: None,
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
fn a_pass_is_left_off_by_name_and_only_a_pass_that_ran_is_said_to_have() {
    let on = options(&asked(&words(&["x"])));
    let off = options(&asked(&words(&[
        "x",
        "--no",
        "foreach",
        "--no",
        "structure",
    ])));
    assert!(on.on(Pass::Foreach) && on.on(Pass::Structure));
    assert!(!off.on(Pass::Foreach) && !off.on(Pass::Structure));
    // No pass goes but those named.
    assert!(off.on(Pass::Using));
    assert_eq!(left_off(off), ["structure", "foreach"]);

    // A name no pass reads is on and ran nothing: it is in no list of what ran.
    let all = Pass::ALL.into_iter();
    let built: Vec<&str> = all.filter(|pass| pass.rebuilds()).map(Pass::name).collect();
    assert_eq!(ran(on), built);
    assert!(!ran(off).contains(&"structure") && ran(off).contains(&"values"));

    let listed = passes();
    assert_eq!(listed.lines().count(), Pass::ALL.len());
    for (pass, line) in Pass::ALL.into_iter().zip(listed.lines()) {
        // The name is a word of its own: what follows it is a space.
        let rest = line.strip_prefix(pass.name()).unwrap_or_default();
        assert!(rest.starts_with(' '), "{line}");
        assert!(line.contains(pass.level().name()), "{line}");
        assert_eq!(
            line.ends_with("rebuilds nothing yet"),
            !pass.rebuilds(),
            "{line}"
        );
    }

    let structured = options(&asked(&words(&["x", "--level", "structured"])));
    assert_eq!(structured.level, Level::Structured);
    assert!(structured.on(Pass::Structure) && !structured.on(Pass::Foreach));
}

#[test]
fn the_exact_profile_leaves_the_likely_readings_off_and_the_rest_on() {
    let source = options(&asked(&words(&["x"])));
    assert_eq!(source.profile(), Profile::Source);
    let exact = options(&asked(&words(&["x", "--profile", "exact"])));
    assert_eq!(exact.profile(), Profile::Exact);
    assert!(!exact.on(Pass::Floats) && !exact.on(Pass::Tests) && !exact.on(Pass::HashValues));
    assert!(!exact.on(Pass::SlotLikely) && exact.on(Pass::SlotNames));
    assert!(!exact.on(Pass::WidenedInts) && exact.on(Pass::Interproc));
    assert!(!exact.on(Pass::LikelyParams));
    assert!(!exact.on(Pass::FilledLocals) && !exact.on(Pass::FieldRefs));
    assert!(!exact.on(Pass::Inlined));
    assert!(exact.on(Pass::Foreach) && exact.level == Level::Source);
    let both = options(&asked(&words(&[
        "x",
        "--profile",
        "exact",
        "--no",
        "foreach",
    ])));
    assert!(!both.on(Pass::Foreach) && both.profile() == Profile::Exact);
    let wrong = asked(&words(&["x", "--profile", "loose"])).wrong;
    assert!(wrong.is_some_and(|why| why.contains("source, exact")));
    let listed = passes();
    let marked = listed
        .lines()
        .filter(|line| line.contains("likely:"))
        .count();
    assert_eq!(marked, 14, "{listed}");
}

#[test]
fn a_source_has_one_header_and_this_commands_lines_end_its_facts() {
    let (program, names) = (program(), Names::default());
    let (text, stats) =
        written(&program, &ask(&names, Options::default(), &[])).expect("the program decompiles");
    assert_eq!(stats.functions, 2);
    // The header is the comment lines the text opens with, and the printer wrote the first; the legend ends it.
    let header: Vec<&str> = text.lines().take_while(|l| l.starts_with("//")).collect();
    assert!(header.len() > 1, "{text}");
    let legend = header.iter().position(|l| l.starts_with("// words: "));
    let legend = legend.unwrap_or(header.len());
    assert_eq!(header[..legend].last(), Some(&"// project: none"), "{text}");
    assert!(!header[0].starts_with("// project"), "{text}");

    // Beside a conventions file the header names it in place of the legend, the project and the lists: six lines at most.
    let beside = Decompile {
        conventions: Some("CONVENTIONS.md"),
        ..ask(&names, Options::default(), &[])
    };
    let (text, _) = written(&program, &beside).expect("the program decompiles");
    let header: Vec<&str> = text.lines().take_while(|l| l.starts_with("//")).collect();
    assert!(header.len() <= 6, "{text}");
    let named = "// conventions: `CONVENTIONS.md`, beside this file, says what its words mean";
    assert_eq!(header.last(), Some(&named), "{text}");
    assert!(
        !text.contains("// words: ") && !text.contains("// project: "),
        "{text}"
    );
    for said_twice in ["// project: ", "// level: ", "// names: "] {
        let lines = header.iter().filter(|l| l.starts_with(said_twice));
        assert!(lines.count() <= 1, "{said_twice} in {text}");
    }

    // At the lowest level the printer writes a listing and no header: the first lines are this command's.
    let (text, _) = written(&program, &ask(&names, Options::at(Level::Lifted), &[]))
        .expect("the program lifts");
    let first = "// Readable source of a compiled GTA VI script, program 0x0A0B0C0D: ";
    assert!(text.starts_with(first), "{text}");
    assert!(
        text.contains("// level: lifted, at which no pass runs\n// project: none\n"),
        "{text}"
    );

    // What a caller has to say follows, each thing on the one line of its comment.
    let said = ["a list said this".to_owned(), "two\nlines".to_owned()];
    let more = Decompile {
        said: &said,
        ..ask(&names, Options::default(), &[])
    };
    let own = header_of(&program, &more);
    assert_eq!(own, "// project: none\n// a list said this\n// two lines\n");
    // A listing's reader takes a line that starts `// import ` for an import.
    assert!(
        (own.lines().chain(intro(&program, &names).lines()))
            .all(|line| !line.starts_with("// import ")),
        "{own}"
    );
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

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// The lines this command adds for all of `program`.
fn header_of(program: &Program, ask: &Decompile<'_>) -> String {
    header(program, ask, &[])
}
