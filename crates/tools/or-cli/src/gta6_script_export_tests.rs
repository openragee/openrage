use super::*;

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
