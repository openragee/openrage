use super::*;

#[test]
fn a_file_is_its_header_its_using_lines_the_class_of_its_program_and_its_types() {
    let text = "\
// OpenRage: GTA VI script, program 0x1234ABCD

using System;
using static modes.story;

static partial class modes
{
    public static partial class story
    {
        // the globals and statics of this program that its code names
        //   go on here
        static int Global_10, Global_14,
            Global_18;

        static void func_000000(Cell p0)
        {
            Random.Next(p0);
        }

        // func_000020: no body (no code)
    }
}

class type_1
{
}
";
    let file = unfiled(text).expect("the file reads");
    assert_eq!(file.program, "modes.story");
    assert_eq!(file.spaces, BTreeSet::from(["System".to_owned()]));
    let members = "\
static void func_000000(Cell p0)
{
    Random.Next(p0);
}

// func_000020: no body (no code)
";
    assert_eq!(file.members, members);
    assert_eq!(file.rest, "\nclass type_1\n{\n}\n");
    // A file of no free function and no global is its types alone.
    let bare = unfiled("// header\n\nclass type_1\n{\n}\n").expect("the file reads");
    assert_eq!((bare.program.as_str(), bare.members.as_str()), ("", ""));
}

#[test]
fn a_file_the_export_does_not_write_is_refused() {
    let class = "static partial class a\n{\n";
    // A member out of its class's indentation, a class not closed, a `using static` of another class.
    let shallow = format!("{class}void f()\n{{\n}}\n}}\n");
    assert!(unfiled(&shallow).is_err(), "{shallow}");
    let open = format!("{class}    void f()\n    {{\n    }}\n");
    assert!(unfiled(&open).is_err(), "{open}");
    let other = format!("using static b;\n\n{class}    void f()\n    {{\n    }}\n}}\n");
    assert!(unfiled(&other).is_err(), "{other}");
    let fine = format!("using static a;\n\n{class}    void f()\n    {{\n    }}\n}}\n");
    assert!(unfiled(&fine).is_ok(), "{fine}");
    // A global is declared by names alone.
    let given =
        format!("{class}    // the globals and statics\n    static int Global_10 = 1;\n\n}}\n");
    assert!(unfiled(&given).is_err(), "{given}");
}

#[test]
fn the_members_of_a_class_are_read_one_at_a_time() {
    let members = "\
// a note
static void func_000000(Cell p0,
    Cell p1)
{
    if (p0)
    {
    }
}

// func_000020: no body (no code)

static void func_000040()
{
}
";
    let found = each_member(members);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].starts_with("// a note\n") && found[0].ends_with("    }\n}\n"));
    assert_eq!(found[1], "// func_000020: no body (no code)\n");
    let names: Vec<Option<&str>> = found.iter().map(|member| head_name(member)).collect();
    assert_eq!(names, [Some("func_000000"), None, Some("func_000040")]);
}

#[test]
fn a_file_says_who_reaches_its_members_and_where_they_use_pointers() {
    let text = "\
// OpenRage: GTA VI script, program 0x1234ABCD

static unsafe partial class demo
{
    // the globals and statics of this program that its code names
    unsafe internal static void* Global_0, Global_8;
    internal static int Global_10;

    unsafe internal static void func_000000(void* p0)
    {
        DEMO.USE(p0);
    }
}
";
    let file = unfiled(text).expect("the file reads");
    assert_eq!(file.program, "demo");
    let members = "\
unsafe internal static void func_000000(void* p0)
{
    DEMO.USE(p0);
}
";
    assert_eq!(file.members, members);
}
