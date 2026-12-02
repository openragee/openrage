use super::*;

/// `text` with every line end and the indentation after it made one space again.
fn joined(text: &str) -> String {
    let parts: Vec<&str> = text.lines().map(str::trim_start).collect();
    parts.join(" ")
}

/// [`joined`], with a line that ends just inside a call's bracket joined to the next with no space.
fn rejoined(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim_start) {
        if !(out.is_empty() || out.ends_with('(')) {
            out.push(' ');
        }
        out.push_str(line);
    }
    out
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

#[test]
fn a_statement_with_no_place_stays_long_and_deep_nesting_ends() {
    let long = "x".repeat(3 * WIDTH);
    assert_eq!(lay(&long, 2), long);

    // Brackets nested past the cuts one statement is given: the walk ends, and the text is whole.
    let mut nested = String::from("f(a, b)");
    for _ in 0..200 {
        nested = format!("f({nested}, {nested})");
        if nested.len() > 200_000 {
            break;
        }
    }
    let laid = lay(&nested, 0);
    assert_eq!(rejoined(&laid), nested);
}

#[test]
fn a_statement_with_no_space_to_cut_is_cut_just_inside_its_outermost_call() {
    let inner = "SPACE_ONE._GET_THE_INDEX_OF_A_THING_FROM_IT(SPACE_TWO.THE_HANDLE())";
    let text = format!("(int)_0x0123456789ABCDEF({inner})");
    let laid = lay(&text, 9);
    assert_eq!(
        laid,
        format!("(int)_0x0123456789ABCDEF(\n{}{inner})", "    ".repeat(10))
    );
    assert!(widest(&laid, 9) <= WIDTH, "{laid}");
    // An initialiser is cut inside its brace, and the space after the brace goes.
    let made = format!("new type_1 {{ f_8 = new type_2 {{ f_38 = {inner} }} }}");
    let laid = lay(&made, 3);
    assert_eq!(
        laid,
        format!(
            "new type_1 {{\n{}f_8 = new type_2 {{ f_38 = {inner} }} }}",
            "    ".repeat(4)
        )
    );
    // A call with nothing in its brackets holds no part to cut off.
    let empty = format!("{}.Start();", "x".repeat(WIDTH));
    assert_eq!(lay(&empty, 2), empty);
    let after = format!("{}.Start().Then(a)", "x".repeat(WIDTH));
    assert_eq!(
        lay(&after, 0),
        format!("{}.Start().Then(\n    a)", "x".repeat(WIDTH))
    );
    // A bracket that groups, as `if (` does, is no call: the cut is inside the call in it.
    let grouped = format!("if ({inner}.Then({inner}))");
    let laid = lay(&grouped, 0);
    assert!(
        laid.starts_with("if (SPACE_ONE._GET_THE_INDEX_OF_A_THING_FROM_IT(\n"),
        "{laid}"
    );
}

#[test]
fn a_head_laid_over_lines_is_laid_again_once_it_fits_and_a_comment_too_wide_goes_over_it() {
    // Laid before the runtime's types took their short names, the head now fits.
    let laid = "    static void func_000040(Cell p0, Dictionary<int, int> p1,\n        Cell p2)\n    {\n    }\n";
    let one =
        "    static void func_000040(Cell p0, Dictionary<int, int> p1, Cell p2)\n    {\n    }\n";
    assert_eq!(heads_relaid(laid), one);
    // A cut just inside a call's bracket dropped no space.
    let open = "    void F(\n        Cell p0)\n    {\n    }\n";
    assert_eq!(heads_relaid(open), "    void F(Cell p0)\n    {\n    }\n");
    // One that passes the width only by its offset's comment has the comment over it.
    let params: Vec<String> = (0..9).map(|n| format!("Cell p{n}")).collect();
    let head = format!("    public override void Method_30({})", params.join(", "));
    assert!(
        head.len() <= WIDTH && head.len() + 15 > WIDTH,
        "{}",
        head.len()
    );
    let wide = format!("{head} // func_005E7F\n    {{\n    }}\n");
    let over = format!("    // func_005E7F\n{head}\n    {{\n    }}\n");
    assert_eq!(heads_relaid(&wide), over);
    // A statement cut over lines that opens no block, and a comment no slot names, stay as they are.
    let call = "        Run(p0,\n            p1);\n";
    assert_eq!(heads_relaid(call), call);
    let note = format!("{head} // a note that is long enough to pass\n    {{\n    }}\n");
    assert_eq!(heads_relaid(&note), note);
}

/// The widest line of `text` once it is indented, in characters.
fn widest(text: &str, indent: usize) -> usize {
    let first = 4 * indent;
    let lines = text.lines().enumerate();
    let width = |(n, line): (usize, &str)| line.chars().count() + if n == 0 { first } else { 0 };
    lines.map(width).max().unwrap_or(0)
}
