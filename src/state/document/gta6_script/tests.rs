use super::*;

#[test]
fn a_property_and_an_indexer_are_rows_by_the_functions_their_comments_note() {
    let source = "\
class type_00000000AAAA0001
{
    internal Cell f_8;

    public virtual Cell Count => f_8; // func_0000CF

    public virtual Cell Key // func_0000AF
    {
        get
        {
            return f_8;
        }
    }

    public virtual Cell this[int p1] // func_004AB8
    {
        get
        {
            return p1;
        }
    }

    internal void Plain() // func_000010
    {
    }
}
";
    let doc = document(source);
    type Row<'a> = (&'a str, u32, u32, u8, Option<u32>);
    let rows: Vec<Row<'_>> = (doc.outline.iter())
        .map(|r| (r.name.as_str(), r.line, r.lines, r.depth, r.at))
        .collect();
    assert_eq!(
        rows,
        [
            ("type_00000000AAAA0001", 0, 26, 0, None),
            ("Count", 4, 1, 1, Some(0xCF)),
            ("Key", 6, 7, 1, Some(0xAF)),
            ("this", 14, 7, 1, Some(0x4AB8)),
            ("Plain", 22, 3, 1, Some(0x10)),
        ]
    );
    for (name, line) in [("func_0000CF", 4), ("func_0000AF", 6), ("func_004AB8", 14)] {
        assert_eq!(
            doc.definition(name).map(|row| row.line),
            Some(line),
            "{name}"
        );
    }
    // A field's line, and a statement of a body, are no rows.
    assert!(doc
        .outline
        .iter()
        .all(|row| row.name != "f_8" && row.name != "get"));
}

#[test]
fn a_function_head_over_several_lines_is_one_row_and_a_comment_over_it_notes_its_offset() {
    let source = "\
static partial class demo
{
    static void func_000020(Cell p0, Cell p1, Cell p2, Cell p3, Cell p4, Cell p5, Cell p6, Cell p7, Cell p8, Cell p9,
        Cell p10, Cell p11,
        int p12)
    {
        func_000040(p0, p1,
            p2);
    }

    static void Named(Cell p0,
        Cell p1) // func_000060
    {
    }

    // func_000080
    static void Noted(Cell p0)
    {
    }
}
";
    let doc = document(source);
    type Row<'a> = (&'a str, u32, u32, u8, bool, Option<u32>);
    let rows: Vec<Row<'_>> = (doc.outline.iter())
        .map(|r| (r.name.as_str(), r.line, r.lines, r.depth, r.class, r.at))
        .collect();
    assert_eq!(
        rows,
        [
            ("demo", 0, 20, 0, true, None),
            ("func_000020", 2, 7, 1, false, Some(0x20)),
            ("Named", 10, 4, 1, false, Some(0x60)),
            // A head too long for its offset's comment has it on the line over it.
            ("Noted", 16, 3, 1, false, Some(0x80)),
        ]
    );
}

#[test]
fn bytes_that_are_no_program_are_no_script() {
    let script = ScriptSession::default();
    // Eight zero bytes are where a program starts and are not a program.
    assert!(sniffed(&script, &[0u8; 64]).is_none());
    assert!(sniffed(&script, b"RSC7\0\0\0\0\0\0\0\0").is_none());
    assert!(sniffed(&script, &[]).is_none());
    assert!(open(&script, &[0u8; 64]).is_err());
    assert!(open(&script, &[]).is_err());
}

fn document(source: &str) -> Gta6ScriptDocument {
    let program = Program {
        program: 0x0A0B_0C0D,
        main: Some(0x10),
        ..Program::default()
    };
    Gta6ScriptDocument::of(program, source, Level::Source)
}
