use super::*;

/// An exported file written by hand: no game's hashes, offsets or names.
const FILE: &str = "\
// OpenRage: GTA VI script, program 0x0000ABCD
// read from: nothing
// imports: 0x00001111, 0x00002222 (demo), 0x00003333
//   (demo.more)
// names: type_00000000000000FF in a comment is no use

class type_00000000000000A1 : System.Object
{
    type_00000000000000B2 f_10;

    void func_000010(type_00000000000000A1 p0)
    {
        p0.f_10.Method_4(_0x00000000000000C3(1), func_000020());
        demo.func_000030();
        demo.more.func_000040(program_00001111.func_000050());
        type_00000000000000A1x = 0; // type_00000000000000A1 again in a comment
        _ = p0.f_1C.f_10 + not_func_000060 + q._0x00000000000000C3(2);
    }
}
";

fn ranked(text: &str) -> BTreeMap<(Kind, String), usize> {
    let mut r = Ranked::default();
    count_text(text, &mut r);
    r.uses.into_iter().map(|(k, (n, _))| (k, n)).collect()
}

#[test]
fn the_header_names_the_program_and_its_modules() {
    let head = header(FILE).expect("a header");
    assert_eq!(head.program, 0xABCD);
    assert_eq!(head.modules.get("demo"), Some(&0x2222));
    assert_eq!(head.modules.get("demo.more"), Some(&0x3333));
    assert_eq!(head.modules.get("program_00001111"), Some(&0x1111));
    assert_eq!(head.modules.get("program_00002222"), Some(&0x2222));
    assert!(
        header("class x {}").is_none(),
        "a file with no header is no export's"
    );
}

#[test]
fn every_id_written_as_a_number_is_counted_by_its_kind_outside_comments() {
    let r = ranked(FILE);
    let n = |kind: Kind, id: &str| r.get(&(kind, id.to_owned())).copied().unwrap_or(0);
    assert_eq!(
        n(Kind::Type, "0x00000000000000A1"),
        2,
        "the head and a parameter"
    );
    assert_eq!(n(Kind::Type, "0x00000000000000B2"), 1);
    assert_eq!(
        n(Kind::Type, "0x00000000000000FF"),
        0,
        "a comment line is no use"
    );
    assert_eq!(
        n(Kind::Native, "0x00000000000000C3"),
        1,
        "a member call is no native's"
    );
    assert_eq!(n(Kind::Function, "0x0000ABCD:000010"), 1);
    assert_eq!(n(Kind::Function, "0x0000ABCD:000020"), 1);
    assert_eq!(n(Kind::Function, "0x00002222:000030"), 1);
    assert_eq!(
        n(Kind::Function, "0x00003333:000040"),
        1,
        "a dotted module name"
    );
    assert_eq!(
        n(Kind::Function, "0x00001111:000050"),
        1,
        "a program by its hash"
    );
    assert_eq!(
        n(Kind::Function, "0x0000ABCD:000060"),
        0,
        "inside a longer word"
    );
    assert_eq!(n(Kind::Program, "0x00001111"), 1);
    assert_eq!(n(Kind::Method, "slot 4"), 1);
    assert_eq!(n(Kind::Field, "offset 0x10"), 3);
    assert_eq!(n(Kind::Field, "offset 0x1C"), 1);
}

#[test]
fn the_table_ranks_each_kind_by_its_uses() {
    let mut r = Ranked::default();
    count_text(FILE, &mut r);
    let table = r.table();
    let rows: Vec<&str> = table.lines().collect();
    assert_eq!(rows[0], "kind\tid\tuses\tfiles");
    assert_eq!(rows[1], "type\t0x00000000000000A1\t2\t1");
    assert_eq!(rows[2], "type\t0x00000000000000B2\t1\t1");
    let fields: Vec<&&str> = rows.iter().filter(|r| r.starts_with("field")).collect();
    assert_eq!(fields[0], &"field\toffset 0x10\t3\t1");
    let summary = r.summary();
    assert!(
        summary
            .iter()
            .any(|s| s.starts_with("type: 2 id(s), 3 use(s)")),
        "{summary:?}"
    );
}

#[test]
fn a_slot_is_declared_by_the_furthest_base_whose_vtable_holds_it() {
    let (a, b, c) = (
        TypeKey(0xA0_0000_0000),
        TypeKey(0xB0_0000_0000),
        TypeKey(0xC0_0000_0000),
    );
    let mut slots = HashMap::new();
    slots.insert(a, (2, None));
    slots.insert(b, (5, Some(a)));
    slots.insert(c, (7, Some(b)));
    let lines = Lines { slots };
    assert_eq!(lines.declaring(c, 1), a);
    assert_eq!(lines.declaring(c, 4), b);
    assert_eq!(lines.declaring(c, 6), c);
    assert_eq!(
        lines.declaring(TypeKey(9), 0),
        TypeKey(9),
        "a type no program states"
    );
}
