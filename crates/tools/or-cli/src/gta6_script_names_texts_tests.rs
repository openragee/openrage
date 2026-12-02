use super::*;

/// An exported file written by hand: its numbers are made up and hash no name.
const FILE: &str = "\
// OpenRage: GTA VI script, program 0x0000ABCD
// a comment's 0x12345678 is no use
class type_00000000000000A1 : System.Object
{
    void func_000010(Cell p0)
    {
        DEMO.SET_THING(p0, 0x12345678, 1);
        DEMO.SET_THING(p0, unchecked(0x9ABCDEF0), 2);
        DEMO.SET_THING(p0, Hash(\"named\"), 3);
        DEMO.SET_LONG(p0,
            1,
            0x12345678);
        if (p0.f_8 == 0x23456789)
            p0.f_C = 0x3456789A;
        local_2 = 0x3456789A;
        _ = new type_00000000000000B2 { f_8 = 0x456789AB };
        HashString[] list = new HashString[] { 0x56789ABC, 0x6789ABCD };
        switch ((int)p0.f_10)
        {
            case 0x789ABCDE:
                return 0x89ABCDEF;
            case Hash(\"other\"):
                break;
        }
        DEMO.SET_THING(p0, 0x3F800000 /* 1.0f */, 0x00000100);
        DEMO.SET_THING(p0, 0x0000FFFF, 0xFFFFFFF0);
        DEMO.SET_THING(p0, 0x00030003, 0x42C80000);
        DEMO.SET_THING(p0, 0x7FEFFFFF, 0x00FFFF00);
    }
}
";

fn counted() -> Constants {
    let mut c = Constants::default();
    count_text(FILE, &mut c);
    c
}

fn places(c: &Constants, value: u32) -> Vec<(String, usize)> {
    (c.values.get(&value))
        .map(|(_, p)| p.iter().map(|(k, n)| (k.clone(), *n)).collect())
        .unwrap_or_default()
}

#[test]
fn a_constant_is_counted_by_the_place_it_stands_in() {
    let c = counted();
    let one = |place: &str| vec![(place.to_owned(), 1)];
    assert_eq!(
        places(&c, 0x1234_5678),
        vec![
            ("argument DEMO.SET_LONG #2".to_owned(), 1),
            ("argument DEMO.SET_THING #1".to_owned(), 1)
        ],
        "an argument by its callee and position, a call over three lines joined, a comment no use"
    );
    assert_eq!(places(&c, 0x9ABC_DEF0), one("argument DEMO.SET_THING #1"));
    assert_eq!(places(&c, 0x2345_6789), one("compare"));
    assert_eq!(
        places(&c, 0x3456_789A),
        vec![("store .f_C".to_owned(), 1), ("store local".to_owned(), 1)]
    );
    assert_eq!(
        places(&c, 0x4567_89AB),
        one("store type_00000000000000B2.f_8")
    );
    assert_eq!(places(&c, 0x5678_9ABC), one("element HashString[]"));
    assert_eq!(places(&c, 0x6789_ABCD), one("element HashString[]"));
    assert_eq!(places(&c, 0x789A_BCDE), one("case of p0.f_10"));
    assert_eq!(places(&c, 0x89AB_CDEF), one("return"));
}

#[test]
fn only_what_may_be_a_hash_is_a_target() {
    let c = counted();
    let class = |v: u32| c.values.get(&v).map(|(k, _)| *k);
    assert_eq!(
        class(0x3F80_0000),
        Some(Class::Float),
        "the printer marks it"
    );
    assert_eq!(
        class(0x42C8_0000),
        Some(Class::Float),
        "100.0f, four digits or fewer"
    );
    assert_eq!(class(0x0000_0100), Some(Class::Small));
    assert_eq!(class(0x0000_FFFF), Some(Class::Small));
    assert_eq!(class(0xFFFF_FFF0), Some(Class::High));
    assert_eq!(class(0x0003_0003), Some(Class::Flag));
    assert_eq!(
        class(0x7FEF_FFFF),
        Some(Class::Mask),
        "a limit, of four runs of bits"
    );
    assert_eq!(class(0x00FF_FF00), Some(Class::Mask));
    assert_eq!(class(0x1234_5678), Some(Class::Hash));
    let table = c.table();
    assert!(
        table.starts_with("value\tuses\tplace\tplaces\n0x12345678\t2\t"),
        "{table}"
    );
    assert!(
        !table.contains("0x3F800000") && !table.contains("0x0000FFFF"),
        "{table}"
    );
}

#[test]
fn a_place_counts_its_targets_and_the_uses_it_writes_as_a_text() {
    let c = counted();
    let places = c.places();
    let thing = places.get("argument DEMO.SET_THING #1").expect("the place");
    assert_eq!(
        thing.0, 2,
        "0x12345678 and 0x9ABCDEF0; the float and the small number are no targets"
    );
    assert_eq!(thing.1.len(), 2);
    assert_eq!(thing.2, 1, "Hash(\"named\")");
    assert_eq!(places.get("case of p0.f_10").map(|p| p.2), Some(1));
    let by = c.by_place();
    assert!(
        by.starts_with("place\tuses\ttargets\ttexts\nargument DEMO.SET_THING #1\t2\t2\t1\n"),
        "{by}"
    );
    let summary = c.summary().join("\n");
    assert!(
        summary.contains("hash: 9 constant(s), 11 use(s)"),
        "{summary}"
    );
    assert!(
        summary.contains("written as Hash(\"..\"): 2 use(s)"),
        "{summary}"
    );
}

#[test]
fn a_constant_once_marked_as_a_float_is_no_target_of_any_place() {
    let file = "\
    void func_000010()
    {
        local_2 = 0x5B3C2D1E;
        local_3 = 0x5B3C2D1E /* 1.0f */;
        y = 0x3F4A5B6C;
    }
";
    let mut c = Constants::default();
    count_text(file, &mut c);
    assert_eq!(c.values.get(&0x5B3C_2D1E).map(|v| v.0), Some(Class::Float));
    let by = c.by_place();
    assert_eq!(by, "place\tuses\ttargets\ttexts\nstore local\t1\t1\t0\n");
    // The same when the two uses are counted apart and taken together.
    let (mut one, mut two) = (Constants::default(), Constants::default());
    count_text("local_2 = 0x5B3C2D1E;\n", &mut one);
    count_text("local_3 = 0x5B3C2D1E /* 1.0f */;\n", &mut two);
    one.take(two);
    assert_eq!(one.by_place(), "place\tuses\ttargets\ttexts\n");
}

#[test]
fn a_case_reached_by_goto_a_cast_argument_and_a_choice_are_placed() {
    let file = "\
    void func_000010(Cell p0)
    {
        switch (p0.f_10)
        {
            case 0x5E4D3C2B:
                goto case 0x6A1B2C3D;
        }
        DEMO.SET_THING(p0, (int)0x7C2D3E4F, 1);
        DEMO.SET_THING(p0, p0.f_8 ? 0x1D2E3F4A : 0, 1);
        DEMO.SET_THING(p0, p0.f_8 ? 0 : 0x2E3F4A5B, 1);
    }
";
    let mut c = Constants::default();
    count_text(file, &mut c);
    let one = |place: &str| vec![(place.to_owned(), 1)];
    assert_eq!(places(&c, 0x6A1B_2C3D), one("case of p0.f_10"));
    assert_eq!(places(&c, 0x7C2D_3E4F), one("argument DEMO.SET_THING #1"));
    assert_eq!(places(&c, 0x1D2E_3F4A), one("argument DEMO.SET_THING #1"));
    assert_eq!(places(&c, 0x2E3F_4A5B), one("argument DEMO.SET_THING #1"));
}
