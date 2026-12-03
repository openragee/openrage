use super::*;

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
