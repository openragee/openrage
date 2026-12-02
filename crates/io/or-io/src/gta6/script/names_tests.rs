use super::*;
use crate::gta6::hash::{name_hash32, name_hash64};

#[test]
fn a_list_of_hash_and_name_lines_names_types_and_programs() {
    let mut names = Names::default();
    let text = "\u{feff}# a comment\n\
                // another\n\
                \n\
                0x0A0B0C0D shared\n\
                0x0123456789ABCDEF CDemoThing   trailing words are not read\n\
                0X00000000000000CC demo_module\r\n";
    assert_eq!(names.read_list("a test's", text), Ok(3));
    assert_eq!(names.lists, ["a test's"]);

    assert_eq!(names.program(0x0A0B_0C0D), Some("shared"));
    assert_eq!(
        names.type_name(0x0A0B_0C0D),
        None,
        "eight digits are a program hash, which no type has"
    );
    assert_eq!(
        names.listed_type("type_0123456789ABCDEF"),
        Some("CDemoThing")
    );
    assert_eq!(
        names.listed_module("module_0x00000000000000CC"),
        Some("demo_module")
    );
    assert_eq!(
        names.listed_type("type_00000000000000CC"),
        Some("demo_module")
    );
    assert_eq!(names.listed_type("type_0123456789ABCDE"), None);
    assert_eq!(names.listed_module("module_0x0123"), None);
}

#[test]
fn a_list_that_is_not_one_is_refused_with_its_line() {
    let line = |text: &str| match Names::default().read_list("bad", text) {
        Err(NamesError::Line { line, what, .. }) => (line, what),
        other => panic!("`{text}` read as {other:?}"),
    };
    // Only the first row may be column names.
    assert_eq!(
        line("hash name\n0x11 a\nnot a hash\n"),
        (3, "the line starts with no `0x` hash".to_owned())
    );
    assert_eq!(
        line("0x11 a\n0x11 b\n"),
        (2, "0x11 is named `b` here and `a` before".to_owned())
    );
    assert_eq!(line("0x11 a;b\n"), (1, "`a;b` is not a name".to_owned()));
    assert_eq!(
        line("0x11 a\n0x11223344556677889 b\n").0,
        2,
        "seventeen digits are no hash"
    );

    let mut names = Names::default();
    for nothing in ["", "# only a comment\n", "hash name\n", "0x11\n"] {
        assert_eq!(
            names.read_list("empty", nothing),
            Err(NamesError::Empty {
                label: "empty".to_owned()
            }),
            "`{nothing}`"
        );
    }
    assert!(
        names.lists.is_empty(),
        "a refused list is not one that named things"
    );
}

#[test]
fn the_natives_list_naming_most_of_a_listings_hashes_is_taken() {
    let one = NativeDb::from_names("one", [(0xA1, named("A"))]);
    let two = NativeDb::from_names("two", [(0xA1, named("A")), (0xB2, named("B"))]);
    let other = NativeDb::from_names("other", [(0xC3, named("C")), (0xD4, named("D"))]);
    let hashes: BTreeSet<u64> = [0xA1, 0xB2, 0xE5].into();

    let lists = [one.clone(), two.clone(), other.clone()];
    let best = Names::best_natives(&lists, &hashes).map(|(db, n)| (db.label(), n));
    assert_eq!(best, Some(("two", 2)));

    let tied = [one.clone(), one.clone()];
    let first = Names::best_natives(&tied, &hashes).map(|(db, n)| (std::ptr::eq(db, &tied[0]), n));
    assert_eq!(first, Some((true, 1)), "a tie goes to the list given first");

    // A list that names none of the listing's natives is not an answer.
    assert!(Names::best_natives(std::slice::from_ref(&other), &hashes).is_none());
    assert!(Names::best_natives(&[], &hashes).is_none());
}

#[test]
fn a_native_the_list_naming_most_leaves_unnamed_is_named_as_another_list_names_it() {
    let typed = NativeDb::from_names(
        "typed",
        [(0xA1, named("A")), (0xB2, named("B")), (0xC3, named("C"))],
    );
    let older = NativeDb::from_names("older", [(0xA1, named("OLD_A")), (0xE5, named("E"))]);
    let hashes: BTreeSet<u64> = [0xA1, 0xB2, 0xC3, 0xE5].into();
    let merged = Names::merged_natives(&[older, typed], &hashes).expect("a list");
    assert_eq!(merged.label(), "typed");
    let name = |hash: u64| merged.name(hash).map(|n| n.name.clone());
    // The list naming most keeps its names; the hash it leaves is the other's.
    assert_eq!(name(0xA1).as_deref(), Some("A"));
    assert_eq!(name(0xB2).as_deref(), Some("B"));
    assert_eq!(name(0xE5).as_deref(), Some("E"));
    assert!(Names::merged_natives(&[], &hashes).is_none());
}

fn folded32(name: &str) -> u32 {
    literal_string_hash(name.to_ascii_lowercase().as_bytes())
}

fn kept32(name: &str) -> u32 {
    literal_string_hash(name.as_bytes())
}

fn held<K: Eq + Hash>(map: &HashMap<K, String>, key: K) -> Option<&str> {
    map.get(&key).map(String::as_str)
}

/// The line a list is refused at, and why.
fn refused(text: &str) -> (usize, String) {
    match Names::default().read_list("bad", text) {
        Err(NamesError::Line { line, what, .. }) => (line, what),
        other => panic!("`{text}` read as {other:?}"),
    }
}

/// Two names of one 32-bit hash, found by trying: eighty thousand names hold such a pair as often as not.
fn two_names_of_one_hash() -> (u32, String, String) {
    let mut seen: HashMap<u32, String> = HashMap::new();
    for n in 0..1_000_000 {
        let name = format!("name{n}");
        let hash = kept32(&name);
        if let Some(first) = seen.insert(hash, name.clone()) {
            return (hash, first, name);
        }
    }
    panic!("a million names held no two of one hash");
}

#[test]
fn a_row_proved_by_one_column_and_not_by_another_is_refused() {
    let (short, long) = (kept32("demo"), name_hash64(b"demo"));
    let both = format!("0x{short:08X}\t0x{long:016X}\tdemo\n");
    assert_eq!(Names::default().read_list("both", &both), Ok(2));

    let (line, what) = refused(&format!("0x{short:08X}\t0x{:016X}\tdemo\n", long ^ 1));
    assert_eq!(line, 1);
    assert!(what.contains("some of the row's hash columns"), "{what}");

    // A text may hold what no name does, where its hash proves it.
    let text = "a name, with spaces";
    let proved = format!("hash\tname\n0x{:08X}\t{text}\n", kept32(text));
    let mut names = Names::default();
    assert_eq!(names.read_list("text", &proved), Ok(1));
    assert_eq!(held(&names.texts, kept32(text)), Some(text));
    assert!(
        names.programs.is_empty(),
        "a program prints under its name in code"
    );
    // The same words under a hash that is not theirs are no label.
    assert_eq!(
        refused(&format!("hash\tname\n0x00000011\t{text}\n")),
        (2, format!("`{text}` is not a name"))
    );
}

#[test]
fn a_hash_two_names_prove_themselves_for_names_nothing() {
    let (hash, first, second) = two_names_of_one_hash();
    let wide = u64::from(hash);
    let mut names = Names::default();
    let text = format!("0x{hash:08X} {first}\n0x{hash:08X} {second}\n0x{hash:08X} {first}\n");
    assert_eq!(names.read_list("two", &text), Ok(1));
    assert_eq!(held(&names.texts, hash), None);
    assert_eq!(names.program(wide), None);
    assert!(names.method_names.is_empty());
    assert!(names.ambiguous.contains(&(Proof::Folded32, wide)));

    // One name twice, in another case, is one name.
    let mut names = Names::default();
    let shouted = first.to_ascii_uppercase();
    let text = format!("0x{hash:08X} {first}\n0x{hash:08X} {shouted}\n");
    assert_eq!(names.read_list("one", &text), Ok(1));
    assert_eq!(held(&names.texts, hash), Some(first.as_str()));
    assert!(names.ambiguous.is_empty());

    // A label given on trust is the user's word: a name proved against it is an error.
    let mut names = Names::default();
    let label = format!("0x{hash:08X} my_label\n");
    assert_eq!(names.read_list("label", &label), Ok(1));
    let proved = names.read_list("proved", &format!("0x{hash:08X} {first}\n"));
    assert!(
        matches!(proved, Err(NamesError::Line { line: 1, .. })),
        "{proved:?}"
    );
}

#[test]
fn a_table_of_texts_names_no_program_and_takes_nothing_on_trust() {
    let (hash, wide) = (kept32("demo_text"), name_hash64(b"demo/asset"));
    let mut names = Names::default();
    let short = format!("hash32\ttext\tproof\n0x{hash:08X}\tdemo_text\tvalue-only\n");
    assert_eq!(names.read_list("texts", &short), Ok(1));
    let long = format!("hash64\ttext\n0x{wide:016X}\tDemo/Asset\n");
    assert_eq!(names.read_list("wide", &long), Ok(1));
    assert_eq!(held(&names.texts, hash), Some("demo_text"));
    assert_eq!(held(&names.texts64, wide), Some("Demo/Asset"));
    assert!(
        names.programs.is_empty() && names.method_names.is_empty() && names.types.is_empty(),
        "under `text` a row is the text of a constant and nothing else"
    );

    // The same row under `name` names a program and a method too.
    let mut named = Names::default();
    let row = format!("hash\tname\n0x{hash:08X}\tdemo_text\n");
    assert_eq!(named.read_list("names", &row), Ok(1));
    assert_eq!(named.program(u64::from(hash)), Some("demo_text"));
    assert_eq!(held(&named.method_names, hash), Some("demo_text"));

    // No text is taken on trust.
    let other = format!("hash32\ttext\n0x{:08X}\tdemo_text\n", hash ^ 1);
    let why = "`demo_text` is not the text the row's hash is of";
    assert_eq!(refused(&other), (2, why.to_owned()));
}

#[test]
fn the_hash_that_keeps_case_is_the_one_that_folds_it_over_lower_case() {
    for text in [
        "",
        "a",
        "demo_module",
        "exactly sixteen!",
        "seventeen letters",
        "the quick brown fox jumps over the lazy dog",
    ] {
        assert_eq!(
            murmur_low(text.as_bytes()),
            name_hash64(text.as_bytes()),
            "`{text}`"
        );
    }
    assert_ne!(murmur_low(b"Demo"), name_hash64(b"Demo"));
    assert_eq!(murmur_low(b"demo"), name_hash64(b"Demo"));
    assert_eq!(folded32("Demo"), name_hash32(b"Demo"));
    assert_ne!(kept32("Demo"), name_hash32(b"Demo"));
}

#[test]
fn a_file_is_a_list_of_words_only_where_every_line_of_it_is_one_word() {
    // The first row decides, and a row of column names has two columns or more.
    assert_eq!(Names::default().read_list("one", "zorb\n"), Ok(1));
    assert_eq!(
        refused("zorb\n0x11 a\n"),
        (2, NOT_A_WORD.to_owned()),
        "a table under one word of a title is not read as words"
    );
    assert_eq!(refused("zorb\ntwo words\n"), (2, NOT_A_WORD.to_owned()));
    assert_eq!(refused("zorb\n},\n"), (2, NOT_A_WORD.to_owned()));
    // What a natives list kept in the same folder opens with is no word, so no list of them.
    assert_eq!(
        refused("{\n\"DEMO\": {}\n}\n"),
        (2, "the line starts with no `0x` hash".to_owned())
    );
    // A hash alone on the first line is a row with no name, as it was.
    let empty = Names::default().read_list("empty", "0x11\n");
    assert!(matches!(empty, Err(NamesError::Empty { .. })), "{empty:?}");

    // The same word twice is one word, and another spelling of it another.
    let mut names = Names::default();
    assert_eq!(names.read_list("thrice", "zorb\nzorb\nZorb\n"), Ok(2));
    assert_eq!(names.words.len(), 2);
    // A copy of the names made to try a list on shares the words until a list of words is read.
    let mut tried = names.clone();
    assert!(Arc::ptr_eq(&tried.words, &names.words));
    assert_eq!(tried.read_list("table", "0x11 a\n"), Ok(1));
    assert!(Arc::ptr_eq(&tried.words, &names.words));
    assert_eq!(tried.candidates, [3, 0]);
    assert_eq!(tried.read_list("more", "vexa\n"), Ok(1));
    assert_eq!((tried.words.len(), names.words.len()), (3, 2));
}

#[test]
fn the_vocabulary_kept_of_an_install_reads_as_words() {
    let mut kept = crate::gta6::names::Vocabulary::default();
    assert!(kept.add("Kestrel_Vexa", None));
    assert!(kept.add("zorb", Some(*b"dr")));
    let mut written = Vec::new();
    kept.write(&mut written).expect("it writes to memory");
    let text = String::from_utf8(written).expect("names are text");

    let mut names = Names::default();
    assert_eq!(names.read_list("vocabulary.txt", &text), Ok(2));
    assert_eq!(names.candidates, [2]);
    // The vocabulary keeps a name in lower case, which is what a module's hash is of.
    assert_eq!(
        names.program(name_hash64(b"Kestrel_Vexa")),
        Some("kestrel_vexa")
    );
    assert_eq!(names.program(name_hash64(b"zorb")), Some("zorb"));
    assert_eq!(names.type_name(murmur_low(b"Kestrel_Vexa")), None);

    // Its first line alone names nothing, and a line that is no name is passed over.
    let head = text.lines().next().expect("it has a first line");
    let alone = Names::default().read_list("empty", head);
    assert!(matches!(alone, Err(NamesError::Empty { .. })), "{alone:?}");
    let odd = format!("{head}\nnot a line of it at all\n-- sprocket\n");
    assert_eq!(Names::default().read_list("odd", &odd), Ok(1));
}

#[test]
fn a_later_lists_name_of_a_builtin_stands_in_place_of_an_earlier_lists_and_the_header_says_so() {
    let head = "type_index\tmethod_index\twrapper_path\n";
    let mut names = Names::default();
    let first = format!("{head}4\t2\tDemo.Flask.Swirl\n4\t3\tDemo.Flask.Cork\n");
    assert_eq!(names.read_list("first.tsv", &first), Ok(2));
    let second = format!(
        "{head}4\t2\tDemo.Flask.SwirlInternal\n4\t3\tDemo.Flask.Cork\n4\t5\tDemo.Flask.Gurgle\n"
    );
    assert_eq!(
        names.read_list("second.tsv", &second),
        Ok(1),
        "a name in place of another is of a builtin a list named before"
    );
    assert_eq!(names.builtin(4, 2), Some("Demo.Flask.SwirlInternal"));
    assert_eq!(names.builtin(4, 3), Some("Demo.Flask.Cork"));
    assert_eq!(names.builtin(4, 5), Some("Demo.Flask.Gurgle"));

    let types = "index\tname\n11\tDemo.Flagon\n";
    assert_eq!(names.read_list("types.tsv", types), Ok(1));
    let again = "index\tname\n11\tDemo.Tankard\n";
    assert_eq!(names.read_list("types again.tsv", again), Ok(0));
    assert_eq!(names.listed_type("type_8000000B"), Some("Demo.Tankard"));

    // The first list's name again, after the second's, stands in place of the second's.
    let third = format!("{head}4\t2\tDemo.Flask.Swirl\n");
    assert_eq!(names.read_list("third.tsv", &third), Ok(0));
    assert_eq!(names.builtin(4, 2), Some("Demo.Flask.Swirl"));

    assert_eq!(
        names.sources(),
        [
            "`first.tsv` (0 row(s) proved by their hash, 2 on trust)",
            "`second.tsv` (0 row(s) proved by their hash, 3 on trust; 1 builtin name(s) in \
             place of `first.tsv`'s)",
            "`types.tsv` (0 row(s) proved by their hash, 1 on trust)",
            "`types again.tsv` (0 row(s) proved by their hash, 1 on trust; 1 builtin name(s) in \
             place of `types.tsv`'s)",
            "`third.tsv` (0 row(s) proved by their hash, 1 on trust; 1 builtin name(s) in place \
             of `second.tsv`'s)",
        ]
    );

    // One list still names one builtin once, and a type no builtin row named keeps its one label.
    assert_eq!(
        refused(&format!("{head}4\t2\tDemo.A\n4\t2\tDemo.B\n")),
        (3, "`Demo.B` here was `Demo.A` before".to_owned())
    );
    let mut labelled = Names::default();
    let one = "0x0123456789ABCDEF DemoFlagon\n";
    assert_eq!(labelled.read_list("one", one), Ok(1));
    let other = "0x0123456789ABCDEF DemoTankard\n";
    assert!(labelled.read_list("other", other).is_err());
}

#[test]
fn every_row_of_the_tables_a_package_ships_is_read_by_its_column_names() {
    let (field, ty, method) = ("_wickTrim", "TallowPail", "GetWick");
    let (text, text64) = ("wick_trim", "tallow_pail");
    let tables = [
        format!(
            "field_hash64\tfield_hash32\tname\tevidence\n0x{:016X}\t0x{:08X}\t{field}\ta note\n",
            murmur_low(field.as_bytes()),
            folded32(field)
        ),
        format!(
            "type_hash64\ttype_hash32\tname\tevidence\n0x{:016X}\t0x{:08X}\t{ty}\ta note\n",
            murmur_low(ty.as_bytes()),
            folded32(ty)
        ),
        format!(
            "method_hash32\tname\tchance_of_accident\tevidence\trecords\n\
             0x{:08X}\t{method}\t0.0000\ta note\t12\n",
            kept32(method)
        ),
        format!(
            "hash32\ttext\tproof\toccurrences\tsources\tother_texts_same_hash\n\
             0x{:08X}\t{text}\ta note\t3\ta note\t\n",
            folded32(text)
        ),
        format!(
            "hash64\ttext\toccurrences\n0x{:016X}\t{text64}\t4\n",
            name_hash64(text64.as_bytes())
        ),
        "native_hash64\tcell\tkind\tnative\tdistinct_large_constants\tresolved\tgta5_parameter\n\
         0x00000000000000D1\t2\tHash\tDEMO.SET\t10\t9\tHash wick\n"
            .to_owned(),
        "hash\trva\tnamespace\tname\tnamed\targ_cells\treturn_cells\tfiles\tcalls\n\
         0x00000000000000AA\t0x01020304\t\t_0x00000000000000AA\t0\t1\t0\t1\t2\n"
            .to_owned(),
    ];
    let mut names = Names::default();
    for (n, table) in tables.iter().enumerate() {
        assert!(
            names.read_list(&format!("table {n}"), table).is_ok(),
            "{table}"
        );
    }
    assert_eq!(
        names.rows,
        [(1, 0), (1, 0), (1, 0), (1, 0), (1, 0), (0, 1), (0, 1)]
    );
    assert_eq!(names.field_name(murmur_low(field.as_bytes())), Some(field));
    assert_eq!(names.type_name(murmur_low(ty.as_bytes())), Some(ty));
    assert_eq!(names.method_name(kept32(method)), Some(method));
    assert_eq!(names.text(folded32(text)), Some(text));
    assert_eq!(names.text64(name_hash64(text64.as_bytes())), Some(text64));
    assert!(names.hash_slots.contains(&(0xD1, 2)));
    assert_eq!(names.native_at(0x0102_0304), Some(0xAA));
}

fn named(name: &str) -> NativeName {
    NativeName {
        name: name.to_owned(),
        ..NativeName::default()
    }
}
