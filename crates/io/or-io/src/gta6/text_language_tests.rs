use super::*;

fn item(file: &str, kind: &str) -> String {
    format!("<Item>\n <filename>{file}</filename>\n <fileType>{kind}</fileType>\n</Item>\n")
}

#[test]
fn a_change_set_registers_a_language_per_text_archive_in_its_order() {
    let xml = format!(
        "<Set>\n<id>made_up</id>\n<fileList>\n{}{}{}{}</fileList>\n</Set>",
        item("$(target)/data/lang/northern_final.rpf", TEXT_FILE_TYPE),
        item("$(target)/data/other/thing.rpf", "RPF_FILE"),
        item("lang\\Eastern.rpf", TEXT_FILE_TYPE),
        item("$(target)/data/lang/southern_final.rpf", TEXT_FILE_TYPE),
    );
    assert_eq!(registered(&xml), ["northern", "eastern", "southern"]);
    assert!(registered("<Set><fileList/></Set>").is_empty());
    // An item cut short states no type.
    assert!(registered("<Item><filename>lang/a_final.rpf</filename>").is_empty());
}

#[test]
fn a_raw_deflate_body_counts_by_its_content() {
    let find = |content| Rpf9ScanFind {
        offset: 0,
        kind: Rpf9BodyKind::RawDeflate { content },
        span: 0,
        stored_len: None,
        inflated_len: None,
        container: None,
    };
    assert_eq!(Scanned::of(&find(Rpf9Content::Pso)), Scanned::Beside);
    assert_eq!(
        Scanned::of(&find(Rpf9Content::TextTable)),
        Scanned::TextTable
    );
    assert_eq!(Scanned::of(&find(Rpf9Content::Rbf)), Scanned::Other);
}

#[test]
fn the_archives_of_tables_alone_are_the_languages_in_offset_order() {
    use Scanned::{Archive, Beside, Other, TextTable};
    let finds = [
        (0x0, Archive),
        (0x100, Other),
        // Two language archives, the second with its metadata and names beside its tables.
        (0x1000, Archive),
        (0x1100, TextTable),
        (0x1200, TextTable),
        (0x2000, Archive),
        (0x2100, Beside),
        (0x2200, TextTable),
        (0x2300, Beside),
        // An archive of a table and another body, and one of no table.
        (0x3000, Archive),
        (0x3100, TextTable),
        (0x3200, Other),
        (0x4000, Archive),
        (0x4100, Beside),
        (0x5000, Archive),
        (0x5100, TextTable),
    ];
    let archives = LanguageArchives::of(finds);
    assert_eq!(archives.len(), 3);
    let ordinals = [
        0x100,
        0x1000,
        0x1200,
        0x1FFF,
        0x2200,
        0x3100,
        0x4100,
        0x5100,
        u64::MAX - 1,
    ];
    let got: Vec<Option<usize>> = ordinals.iter().map(|at| archives.ordinal(*at)).collect();
    let want = [
        None,
        Some(0),
        Some(0),
        Some(0),
        Some(1),
        None,
        None,
        Some(2),
        Some(2),
    ];
    assert_eq!(got, want);

    let three: Vec<String> = ["northern", "eastern", "southern"]
        .map(String::from)
        .to_vec();
    assert_eq!(archives.language(0x2200, &three), Some("eastern"));
    assert_eq!(archives.language(0x5100, &three), Some("southern"));
    assert_eq!(archives.language(0x3100, &three), None);
    // A file that holds another count of language archives than are registered names none.
    assert_eq!(archives.language(0x2200, &three[..2]), None);
    assert!(LanguageArchives::of([(0x10, TextTable)]).is_empty());
}

#[test]
fn a_language_is_its_archive_s_name_else_the_one_registered_in_its_place_else_its_place() {
    let two: Vec<String> = ["northern", "eastern"].map(String::from).to_vec();
    assert_eq!(
        language_label(Some("lang/Northern_final.rpf"), &[], 0, 1),
        "northern"
    );
    assert_eq!(language_label(None, &two, 1, 2), "eastern");
    assert_eq!(language_label(None, &two, 1, 3), "#2");
    assert_eq!(language_label(None, &[], 0, 1), "#1");
}

mod install {
    use std::io::Cursor;

    use super::*;
    use crate::container::rpf::gta6_container_write::{build, Rpf9IndexKey, Rpf9NewBody};
    use crate::container::rpf::{write_rpf9_resource, Rpf9Form};
    use crate::gta6::hash::name_hash64;
    use crate::gta6::text::{TextItem, TextTable};
    use crate::platform::Platform;

    const KEY_ID: u32 = 0xDEAD_BEEF;
    const REGISTRY_ID: u64 = 0xDEAD_BEEF_0200_0000;
    const BOOTSTRAP_REGISTRY_ID: u64 = 0x1000_0001_0200_0000;
    /// The round tables feeding each output lane of the index cipher.
    const LANES: [[usize; 4]; 4] = [[0, 13, 10, 7], [1, 14, 4, 11], [5, 2, 8, 15], [9, 6, 12, 3]];
    const WORDS: usize = 60;
    const MAPS: usize = 16;
    const MAP_LEN: usize = 256;
    const BLOB_LEN: usize = 4 + WORDS * 4 + MAPS * MAP_LEN;

    fn push_perm(out: &mut Vec<u8>, k: usize) {
        out.extend((0..256usize).map(|x| ((x + k * 7 + 1) % 256) as u8));
    }

    fn mix8(b: u8) -> u8 {
        let (mut y, mut acc) = (0u8, 0u8);
        for i in (0..8).rev() {
            acc ^= (b >> i) & 1;
            y |= acc << i;
        }
        y
    }

    /// A synthetic white-box snapshot holding the bootstrap key and one archive key.
    fn keys() -> GtaViKeys {
        let mut slot_of = [0usize; 16];
        for lane in LANES.iter() {
            for (slot, &k) in lane.iter().enumerate() {
                slot_of[k] = slot;
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"ORGTAVIK");
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0x4342u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 32]);
        out.extend_from_slice(&[0x11u8; 16]);
        out.extend_from_slice(&((MAPS * MAP_LEN) as u32).to_le_bytes());
        for k in 0..MAPS {
            push_perm(&mut out, k);
        }
        out.extend_from_slice(&((MAPS * MAP_LEN * 4) as u32).to_le_bytes());
        for (k, &slot) in slot_of.iter().enumerate() {
            let constant = 0x0A0B_0C0Du32.wrapping_mul(k as u32 + 1);
            for x in 0..256u32 {
                let s = (x as u8).rotate_left(3) ^ (k as u8).wrapping_mul(0x5B);
                let word = constant ^ (u32::from(mix8(s)) << (slot * 8));
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        out.extend_from_slice(&2u32.to_le_bytes());
        for &id in &[BOOTSTRAP_REGISTRY_ID, REGISTRY_ID] {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&(BLOB_LEN as u32).to_le_bytes());
            out.extend_from_slice(&[0x8e, 0x9b, 0x3b, 0x4e]);
            for w in 0..WORDS as u32 {
                out.extend_from_slice(&(w.wrapping_mul(2_654_435_761) ^ id as u32).to_le_bytes());
            }
            for k in 0..MAPS {
                push_perm(&mut out, k + 3);
            }
        }
        GtaViKeys::parse(&out).expect("the synthetic snapshot parses")
    }

    fn built(entries: Vec<(&str, Rpf9NewBody)>) -> Vec<u8> {
        let entries: Vec<(String, Rpf9NewBody)> = (entries.into_iter())
            .map(|(n, b)| (n.to_owned(), b))
            .collect();
        let key = Rpf9IndexKey {
            key_id: KEY_ID,
            iv: [0x33; 16],
        };
        let plan = build(&entries, Platform::XboxSeries, &key, &keys()).expect("built");
        let mut out = Vec::new();
        (plan.write_to(&mut Cursor::new(Vec::<u8>::new()), &mut out)).expect("written");
        out
    }

    /// A text table of one key, `text`, as the row of a text table.
    fn table_row(text: &str) -> Rpf9NewBody {
        let mut table = TextTable {
            groups: 1,
            entries: Vec::new(),
        };
        table
            .insert(0x0000_1234, TextItem::Text(text.to_owned()))
            .expect("inserted");
        let virtual_section = table.to_section().expect("written");
        let loose = write_rpf9_resource(&Rpf9Sections {
            form: Rpf9Form::BlockMapped,
            virtual_section,
            physical: Vec::new(),
        })
        .expect("a loose resource");
        Rpf9NewBody::Resource {
            type_code: TEXT_TABLE_TYPE,
            loose,
        }
    }

    /// Two language archives, one named, an archive of no table and a table of its own.
    fn archive() -> Vec<u8> {
        let named = built(vec![("global.rpf", table_row("a line"))]);
        let unnamed = built(vec![("global.rpf", table_row("une ligne"))]);
        let other = built(vec![(
            "data.bin",
            Rpf9NewBody::Chunked(b"no table. ".repeat(40)),
        )]);
        built(vec![
            ("lang/northern_final.rpf", Rpf9NewBody::Archive(named)),
            ("lang/second.rpf", Rpf9NewBody::Archive(unnamed)),
            ("other.rpf", Rpf9NewBody::Archive(other)),
            ("own.rpf", table_row("its own line")),
        ])
    }

    fn table_at<'a>(tables: &'a [LanguageTable], path: &str) -> &'a LanguageTable {
        let found = tables.iter().find(|t| t.path.ends_with(path));
        found.unwrap_or_else(|| panic!("no table {path}"))
    }

    #[test]
    fn the_tables_of_an_archive_are_listed_with_their_languages_and_read() {
        let bytes = archive();
        let mut names = NameResolver::new();
        for name in [
            "lang/northern_final.rpf",
            "global.rpf",
            "other.rpf",
            "own.rpf",
        ] {
            names.insert(name_hash64(name.as_bytes()), name);
        }
        let keys = keys();
        let mut src = Cursor::new(bytes);
        let found = tables_of(&mut src, &keys, &names, &[], "top", &|| false).expect("listed");
        assert_eq!(found.refused, 0);
        let named = table_at(&found.tables, "northern_final.rpf/global.rpf");
        let own = table_at(&found.tables, "own.rpf");
        let second = format!("hash_{:016x}/global.rpf", name_hash64(b"lang/second.rpf"));
        let unnamed = table_at(&found.tables, &second);
        assert_eq!(found.tables.len(), 3);
        assert_eq!(named.language, "northern");
        assert_eq!(own.language, "top");
        // The unnamed one is named by its place among the two in offset order.
        let place = 1 + usize::from(unnamed.start > named.start);
        assert_eq!(unnamed.language, format!("#{place}"));
        let mut texts: Vec<String> = Vec::new();
        for table in &found.tables {
            assert_eq!(table.offset, table.start + RPF9_SLOT, "{}", table.path);
            let (text, _) = read_table(&mut src, &keys, table, 1 << 20).expect("read");
            match &text.find(0x1234).expect("its key").item {
                TextItem::Text(t) => texts.push(t.clone()),
                TextItem::Variants(_) => panic!("a plain text"),
            }
        }
        texts.sort();
        assert_eq!(texts, ["a line", "its own line", "une ligne"]);

        let stopped = tables_of(&mut src, &keys, &names, &[], "top", &|| true).expect("listed");
        assert!(stopped.tables.is_empty(), "a stop lists nothing more");
    }
}

/// The text tables of the build's archives list with their languages and read, the languages of
/// one archive's language archives told apart. Install-gated: `OPENRAGE_GTA6_KEYS` and
/// `OPENRAGE_GTA6_BUILD`; it only reads the build.
#[test]
fn the_text_tables_of_a_build_archive_list_by_language_and_read() {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use crate::container::rpf::GTA6_SNAPSHOT_ENV;

    const DEADLINE: Duration = Duration::from_secs(20);
    const MOST_READ: usize = 40;
    let what = "the text tables of a GTA VI build archive by language";
    let present = |var: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.exists())
    };
    let (Some(snapshot), Some(build)) =
        (present(GTA6_SNAPSHOT_ENV), present("OPENRAGE_GTA6_BUILD"))
    else {
        or_test_support::skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and OPENRAGE_GTA6_BUILD"),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let names = NameResolver::new();
    let mut archives: Vec<PathBuf> = (std::fs::read_dir(&build).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rpf")))
        .collect();
    archives.sort();
    let started = Instant::now();
    for path in archives {
        if started.elapsed() > DEADLINE {
            break;
        }
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        let stop = || started.elapsed() > DEADLINE;
        let Ok(found) = tables_of(&mut file, &keys, &names, &[], "root", &stop) else {
            continue;
        };
        let languages: std::collections::BTreeSet<&str> =
            found.tables.iter().map(|t| t.language.as_str()).collect();
        if languages.len() < 2 {
            continue;
        }
        let mut read = 0;
        for table in found.tables.iter().filter(|t| !t.ciphered).take(MOST_READ) {
            let Ok((text, _)) = read_table(&mut file, &keys, table, 64 << 20) else {
                continue;
            };
            for e in &text.entries {
                assert!(
                    text.find(e.key).is_some(),
                    "{}: {:#010X}",
                    table.path,
                    e.key
                );
            }
            read += 1;
        }
        assert!(read > 0, "{}: no clear text table read", path.display());
        return;
    }
    or_test_support::skip_install(
        what,
        format_args!("no archive at the build's root holds text tables of two languages"),
    );
}
