use or_io::container::RpfBuilder;

#[test]
fn rebuild_after_mutation_preserves_expected_paths_and_bytes() {
    let original = RpfBuilder::default()
        .insert_with("a.txt", b"alpha".to_vec(), true)
        .expect("insert a")
        .insert_with("folder/b.txt", b"bravo".to_vec(), true)
        .expect("insert b")
        .build()
        .expect("build original");

    let mut editor = original.edit().expect("edit");
    editor.rename("a.txt", "renamed/a.txt").expect("rename a");
    editor.remove("folder/b.txt");
    editor
        .insert_with("new/c.txt", b"charlie".to_vec(), true)
        .expect("insert c");

    let reparsed = editor.build().expect("build rebuilt");
    assert_eq!(reparsed.read("renamed/a.txt").unwrap(), b"alpha");
    assert_eq!(reparsed.read("new/c.txt").unwrap(), b"charlie");
    assert!(reparsed.find("a.txt").is_none());
    assert!(reparsed.find("folder/b.txt").is_none());
}
