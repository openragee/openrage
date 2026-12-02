use super::*;
use or_io::gta6::script::Pass;
use serde_json::Value;

#[test]
fn a_body_that_is_no_program_is_a_line_and_a_row_and_never_the_end() {
    // Eight zero bytes start a program, and what follows them here is none.
    let zeros = [vec![0u8; 8], vec![0x11; 56]].concat();
    let bodies = [body("a", zeros), body("b", Vec::new())];
    let run = |out: Option<&Path>| {
        let read = "a folder of deciphered programs";
        let asks = Asks {
            options: Options::default(),
            threads: 2,
            said: &[],
            summary: false,
            since: None,
            unread: false,
        };
        exported(&bodies, read, Names::default(), asks, out)
    };

    let (lines, failed) = run(None).expect("the export goes on");
    assert_eq!((lines.len(), failed), (3, 2), "{lines:?}");
    assert!(lines[0].starts_with("a: failed: "), "{lines:?}");
    assert!(lines[1].starts_with("b: failed: "), "{lines:?}");
    let total = "total: 2 program(s), 2 failed, 0 that gave the project no part: 0 function(s), ";
    assert!(lines[2].starts_with(total), "{lines:?}");

    // Two runs over one input write the same bytes.
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    run(Some(first.path())).expect("the export goes on");
    run(Some(second.path())).expect("the export goes on");
    for file in [
        PROJECT_FILE,
        SCRIPTS_FILE,
        INDEX_FILE,
        CONVENTIONS_FILE,
        PRELUDE_FILE,
        CSPROJ_FILE,
    ] {
        let written = std::fs::read(first.path().join(file)).unwrap();
        let again = std::fs::read(second.path().join(file)).unwrap();
        assert_eq!(written, again, "{file}");
    }
    // A body that failed left its row, and no source; the conventions, the prelude's folder and the project file stand beside them.
    assert_eq!(std::fs::read_dir(first.path()).unwrap().count(), 6);
    let scripts = std::fs::read(first.path().join(SCRIPTS_FILE)).unwrap();
    let scripts: Value = serde_json::from_slice(&scripts).unwrap();
    assert_eq!(scripts["level"], "source");
    assert_eq!(scripts["off"], Value::Array(Vec::new()));
    // Only a pass that ran is said to have: a name no pass reads yet is in neither list.
    let ran: Vec<Value> = (Pass::ALL.into_iter())
        .filter(|pass| pass.rebuilds())
        .map(|pass| Value::from(pass.name()))
        .collect();
    assert_eq!(scripts["passes"], Value::Array(ran));
    assert_eq!(scripts["programs"].as_array().map(Vec::len), Some(2));
    let row = &scripts["programs"][0];
    assert_eq!(
        (&row["read"], &row["file"]),
        (&Value::from("a"), &Value::Null)
    );
    let status = row["status"].as_str().unwrap_or_default();
    assert!(status.starts_with("failed: "), "{status}");
    assert_eq!(row["classes"], Value::from(0));
    assert_eq!(row["not_lifted"], Value::Array(Vec::new()));

    // The index has a row a body, each saying why it failed, under its head, and the last line under them.
    let index = std::fs::read_to_string(first.path().join(INDEX_FILE)).unwrap();
    let rows: Vec<&str> = index
        .lines()
        .filter(|line| line.starts_with("| "))
        .collect();
    assert_eq!(rows.len(), 3, "{index}");
    assert!(
        rows[0].starts_with("| Source | Program | Name |"),
        "{index}"
    );
    assert!(rows[1].starts_with("| - | "), "{index}");
    assert!(rows[1].contains(" | - | failed: `"), "{index}");
    assert!(index.contains("no names list supplied"), "{index}");
    assert!(index.trim_end().ends_with(lines[2].as_str()), "{index}");
}

#[test]
fn a_source_counts_its_classes_and_names_each_function_it_writes_with_no_body() {
    let text = "\
// project: `project.json`
// left out: 4 byte(s) from 000040
class Demo : Base
{
    class Inner
    {
    }
    void Run()
    {
        if (x)
        {
        }
    }
}

public static class Program_0A0B0C0D // 0x000000
{
}

struct Pair
{
}
class Wide : Base,
    DemoSecond,
    DemoThird
{
}
class Cut : Base,
    DemoSecond
enum Kind
{
}
var x = new class
{
}
    // func_000040: no body (a demo reason: of words)
// demo_run at 0x000080: the listing holds no body (another)
// func_0000C0: a note
// a note at 0x10: no body (it names no function)
";
    assert_eq!(classes_in(text), 4);
    assert_eq!(unlifted_in(text), ["func_000040", "demo_run"]);
    assert_eq!(classes_in("class Demo\n  {\n"), 0);

    let wrote = |incomplete: usize, unlifted: Vec<String>| Wrote {
        stats: Stats {
            incomplete,
            ..Stats::default()
        },
        classes: 0,
        unlifted,
        used: Used::default(),
        change: None,
    };
    assert_eq!(unlifted(&wrote(0, Vec::new())), "none");
    assert_eq!(unlifted(&wrote(1, Vec::new())), "1");
    let many: Vec<String> = (0..NAMED_UNLIFTED + 2)
        .map(|n| format!("demo_{n}"))
        .collect();
    let said = unlifted(&wrote(many.len(), many));
    let first = format!("{}: `demo_0`, `demo_1`, ", NAMED_UNLIFTED + 2);
    assert!(said.starts_with(&first), "{said}");
    assert!(
        said.ends_with(&format!("`demo_{}` and 2 more", NAMED_UNLIFTED - 1)),
        "{said}"
    );
}

#[test]
fn a_programs_name_never_leaves_the_folder_its_source_is_written_to() {
    let mut names = Names::default();
    names
        .programs
        .insert(0x0A0B_0C0D, "..\\up/and:stream".to_owned());
    names
        .programs
        .insert(0x0A0B_0C0E, "demo_program".to_owned());
    assert_eq!(stem_of(&names, 0x0A0B_0C0D), ".._up_and_stream");
    assert_eq!(stem_of(&names, 0x0A0B_0C0E), "demo_program");
    // A program no list names is written under its hash.
    assert_eq!(stem_of(&names, 0x0000_0001), "0x00000001");
}

#[test]
fn a_project_built_in_memory_says_how_far_each_pass_is_and_counts_what_gave_no_part() {
    use std::sync::Mutex;
    // Eight zero bytes start a program, and what follows them here is none.
    let zeros = [vec![0u8; 8], vec![0x11; 56]].concat();
    let bodies = [body("a", zeros.clone()), body("b", zeros)];
    let lines = Mutex::new(Vec::new());
    let said = |line: String| lines.lock().unwrap().push(line);
    let mut names = Names::default();
    // On one thread, so that the lines come in the order the programs are done.
    let (project, none) = in_memory(&bodies, &mut names, &Options::default(), 1, false, &said);
    assert_eq!(none, 2);
    assert!(project.programs.is_empty());
    let lines = lines.into_inner().unwrap();
    let mut expected: Vec<String> = Vec::new();
    // Every program is read again with the project once a reading, each reading by its own name.
    for pass in std::iter::once("first reading").chain(READINGS) {
        expected.extend([
            format!("{pass}: 2 program(s) to read"),
            format!("{pass}: 1 of 2 program(s) done"),
            format!("{pass}: 2 of 2 program(s) done"),
        ]);
    }
    assert!(expected
        .iter()
        .any(|line| line.starts_with("third reading")));
    expected.push("parameters typed by their calls: 0 cell(s), 0 of them on a natives list's word; results by their returns: 0, 0 of them on the list's word; in 1 round(s)".to_owned());
    assert_eq!(lines, expected);
}

#[test]
fn an_earlier_export_is_read_from_its_scripts_and_a_file_that_leaves_its_folder_is_refused() {
    let scripts = r#"{"format": 1, "programs": [
        {"file": "demo_kept.cs", "program": "0x00000001"},
        {"file": null, "program": "0x00000002"},
        {"file": "demo_new.cs", "program": null}
    ]}"#;
    let read = earlier_in(scripts.as_bytes()).expect("the scripts read");
    let files: Vec<&str> = read.iter().map(|row| row.file.as_str()).collect();
    assert_eq!(files, ["demo_kept.cs", "demo_new.cs"]);
    assert_eq!(read[0].program.as_deref(), Some("0x00000001"));
    assert_eq!(read[1].program, None);

    for file in ["../up.cs", "a/b.cs", "a\\\\b.cs", "c:d.cs", "..", ""] {
        let scripts = format!(r#"{{"format": 1, "programs": [{{"file": "{file}"}}]}}"#);
        let refused = earlier_in(scripts.as_bytes()).err().unwrap_or_default();
        assert!(
            refused.ends_with("is no file of its folder"),
            "{file}: {refused}"
        );
    }
    assert!(earlier_in(br#"{"format": 2, "programs": []}"#).is_err());
    assert!(earlier_in(b"not json").is_err());
}

fn body(label: &str, bytes: Vec<u8>) -> Body {
    Body {
        archive: None,
        entry: None,
        label: label.to_owned(),
        bytes,
    }
}
