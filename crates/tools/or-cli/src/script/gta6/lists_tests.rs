use super::*;

/// A folder of lists written by hand, under names and hashes that are no game's.
fn written(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    dir
}

const HANDLERS: &str = "hash\trva\n0x00000000000000A1\t0x01020304\n";
const NATIVES: &str = "0x00000000000000A1 DEMO::GET_DEMO_THING\n";

#[test]
fn a_file_of_the_folder_is_read_as_the_list_it_reads_as_and_one_that_is_none_is_said() {
    let dir = written(&[
        ("a.tsv", "0x0A0B0C0D\tdemo_program\n"),
        ("b.json", "{\"DEMO\": {}}\n"),
        // A list refused at its second line names nothing with its first.
        ("c.tsv", "0x00000001\tearly\nno hash here\n"),
        // A table of handlers is one whatever it is called: here it is called as a natives list is.
        ("natives.tsv", HANDLERS),
        ("natives-demo.txt", NATIVES),
        // A natives list is one whatever it is called, where it reads as no names list.
        (
            "z.json",
            "{\"DEMO\": {\"0x00000000000000B2\": \"USE_DEMO_THING\"}}\n",
        ),
        (".hidden", "not a list\tat all\n"),
        (
            "project.json",
            "{\"DEMO\": {\"0x00000000000000C3\": \"NEVER_READ\"}}\n",
        ),
    ]);
    std::fs::create_dir(dir.path().join("natives-folder")).unwrap();

    let found = folder(dir.path());
    assert_eq!(found.names.lists, ["a.tsv", "natives.tsv"]);
    assert_eq!(found.names.program(0x0A0B_0C0D), Some("demo_program"));
    assert_eq!(found.names.program(1), None);
    assert_eq!(found.names.native_at(0x0102_0304), Some(0xA1));
    let labels: Vec<&str> = found.natives.iter().map(NativeDb::label).collect();
    assert_eq!(labels, ["natives-demo.txt", "z.json"]);
    assert!(found.natives.iter().all(|list| list.name(0xC3).is_none()));

    // Each file that is neither is said once, with what each reader refused it for.
    assert_eq!(found.refused.len(), 2, "{:?}", found.refused);
    assert!(found.refused[0].starts_with("`b.json` of the names folder is no list"));
    assert!(found.refused[1].starts_with("`c.tsv` of the names folder is no list"));
    assert!(found.refused[1].contains("line 2"), "{:?}", found.refused);

    let missing = folder(&dir.path().join("missing"));
    assert!(missing.names.lists.is_empty() && missing.natives.is_empty());
    assert!(missing.refused.is_empty());
}

/// A row of a names list whose hash is the 32-bit hash of its name in lower case.
fn proved_row(name: &str) -> String {
    let hash = or_io::hash::literal_string_hash(name.to_ascii_lowercase().as_bytes());
    format!("0x{hash:08X}\t{name}\n")
}

#[test]
fn a_list_that_proves_every_row_is_read_before_a_label_the_folder_gives_on_trust() {
    let hash = or_io::hash::literal_string_hash(b"demoalpha");
    // Read in the order of the names alone, the label first would leave the proof refused. Its
    // row of column names keeps it from reading as a natives list.
    let label = format!("program_hash\tname\n0x{hash:08X}\tdemo_label\n");
    let dir = written(&[
        ("a_label.tsv", label.as_str()),
        ("b_proved.tsv", proved_row("demoalpha").as_str()),
    ]);
    let found = folder(dir.path());
    assert_eq!(found.names.lists, ["b_proved.tsv"]);
    assert_eq!(found.names.program(u64::from(hash)), Some("demoalpha"));
    assert_eq!(found.named, [("b_proved.tsv".to_owned(), 1)]);
    assert_eq!(found.refused.len(), 1, "{:?}", found.refused);
    assert!(found.refused[0].starts_with("`a_label.tsv` of the names folder is no list"));

    // Named on the command line, the lists are read in the order given, whatever they prove.
    let paths = [
        dir.path().join("a_label.tsv"),
        dir.path().join("b_proved.tsv"),
    ];
    assert!(supplied(&paths, &[], None).is_err());
    let paths = [dir.path().join("b_proved.tsv")];
    let named = supplied(&paths, &[], None).expect("the list reads");
    assert_eq!(named.named, [("b_proved.tsv".to_owned(), 1)]);
    assert!(
        named.said()[0].ends_with("`b_proved.tsv` 1"),
        "{:?}",
        named.said()
    );
    assert!(proves_alone(
        "b_proved.tsv",
        proved_row("demoalpha").as_bytes()
    ));
    assert!(!proves_alone("a_label.tsv", label.as_bytes()));
    assert!(!proves_alone("words.txt", b"demoalpha\n"));
    assert!(!proves_alone("bytes.bin", &[0xFF, 0xFE]));
}
