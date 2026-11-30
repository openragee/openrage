use super::*;

/// `text` with every line end and the indentation after it made one space again.
fn joined(text: &str) -> String {
    let parts: Vec<&str> = text.lines().map(str::trim_start).collect();
    parts.join(" ")
}

#[test]
fn a_string_and_a_comment_are_never_cut() {
    let said = "a, b || c + d ? e : f, ".repeat(8);
    let text = format!("DEMO.SAY(\"{said}\");");
    assert_eq!(lay(&text, 0), text, "nothing outside the string is a place");

    let escaped = format!("DEMO.SAY(\"\\\", {said}\", local_0, local_1);");
    let laid = lay(&escaped, 0);
    assert_eq!(joined(&laid), escaped);
    assert!(
        laid.starts_with(&format!("DEMO.SAY(\"\\\", {said}\",")),
        "{laid}"
    );

    let head = format!("void func_000040(Cell p0) // {said}");
    assert_eq!(lay(&head, 0), head, "what follows `//` is one piece");
}

#[test]
fn what_looks_like_a_place_and_is_none_stays_whole() {
    // A compound assignment, a null operator, a shift and the test of an equality are no places.
    let name = "local_0".repeat(14);
    for text in [
        format!("{name} |= {name};"),
        format!("{name} ?? {name};"),
        format!("{name} << {name};"),
        format!("{name}=={name};"),
    ] {
        assert!(text.chars().count() > WIDTH);
        assert_eq!(lay(&text, 0), text);
    }
}
