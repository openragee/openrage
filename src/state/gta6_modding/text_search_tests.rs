use std::io::Cursor;

use or_io::container::rpf::gta6_container_write::{build, Rpf9IndexKey, Rpf9NewBody};
use or_io::gta6::text::{key_of, TextTable};
use or_io::gta6::text_language::TEXT_TABLE_TYPE;

use super::*;
use crate::state::rpf_archive_open::tree_verbs::tests::{archive_of, synthetic_keys};

/// The key every language's table holds, and one only the first one holds.
const KEY: u32 = 0x0000_0101;
const OWN: u32 = 0x0000_0182;

/// The row of a text table holding `texts`.
fn table_row(texts: &[(u32, &str)]) -> Rpf9NewBody {
    let mut table = TextTable {
        groups: 2,
        entries: Vec::new(),
    };
    for (key, text) in texts {
        (table.insert(*key, TextItem::Text((*text).to_owned()))).expect("inserted");
    }
    let loose = write_rpf9_resource(&Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: table.to_section().expect("written"),
        physical: Vec::new(),
    })
    .expect("a loose resource");
    Rpf9NewBody::Resource {
        type_code: TEXT_TABLE_TYPE,
        loose,
    }
}

/// A nested archive of one text table holding `texts`.
fn language(texts: &[(u32, &str)]) -> Rpf9NewBody {
    let key = Rpf9IndexKey {
        key_id: 0xDEAD_BEEF,
        iv: [0x44; 16],
    };
    let keys = synthetic_keys().expect("the synthetic snapshot parses");
    let entries = vec![("global.rpf".to_owned(), table_row(texts))];
    let plan = build(&entries, or_io::platform::Platform::XboxSeries, &key, &keys)
        .expect("the archive builds");
    let mut bytes = Vec::new();
    (plan.write_to(&mut Cursor::new(Vec::<u8>::new()), &mut bytes)).expect("laid out");
    Rpf9NewBody::Archive(bytes)
}

/// An archive of three language archives, written in `dir`.
fn archive(dir: &Path) -> PathBuf {
    let label = key_of("MADE_UP_GREETING");
    archive_of(
        dir,
        vec![
            (
                "lang/a.rpf".to_owned(),
                language(&[(KEY, "Hello there"), (OWN, "own line"), (label, "Wave")]),
            ),
            (
                "lang/b.rpf".to_owned(),
                language(&[(KEY, "Bonjour à vous"), (label, "Salut")]),
            ),
            (
                "lang/c.rpf".to_owned(),
                language(&[(KEY, "Hola amigos"), (label, "Hola")]),
            ),
        ],
    )
}

fn searched(archive: &Path, query: &str) -> Searched {
    let keys = synthetic_keys().expect("the synthetic snapshot parses");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let (query, names) = (TextQuery::new(query), NameResolver::new());
    let archives = [archive.to_path_buf()];
    search_archives(
        &archives,
        &query,
        &keys,
        &names,
        &[],
        10,
        &cancel,
        &progress,
    )
    .expect("searched")
}

#[test]
fn a_search_finds_a_key_by_a_word_its_label_or_its_hash_with_a_line_per_language() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let archive = archive(dir.path());
    let found = searched(&archive, "BONJOUR a");
    assert_eq!(found.tables, 3);
    let keys: Vec<u32> = found.groups.iter().map(|g| g.key).collect();
    assert_eq!(keys, [KEY], "a word and an accent-free letter find the key");
    let texts: Vec<&str> = (found.groups[0].lines.iter())
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts.len(), 3, "one line per language: {texts:?}");
    assert!(texts.contains(&"Hello there") && texts.contains(&"Hola amigos"));
    let languages: BTreeSet<&str> = (found.groups[0].lines.iter())
        .map(|l| l.language.as_str())
        .collect();
    assert_eq!(languages.len(), 3, "each line is its own language");

    let label = key_of("MADE_UP_GREETING");
    let by_label = searched(&archive, "made_up_greeting");
    assert_eq!(by_label.groups.len(), 1);
    assert_eq!(by_label.groups[0].key, label);
    let by_hash = searched(&archive, &format!("0x{OWN:08X}"));
    assert_eq!(by_hash.groups.len(), 1);
    assert_eq!(by_hash.groups[0].lines.len(), 1, "one table holds it");
    assert!(searched(&archive, "nowhere at all").groups.is_empty());
}

#[test]
fn an_edit_in_two_languages_changes_exactly_two_tables() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let archive = archive(dir.path());
    let source = std::fs::read(&archive).expect("it reads");
    let found = searched(&archive, &format!("{KEY:08x}"));
    let lines = &found.groups[0].lines;
    let edits: Vec<Edit> = (lines.iter())
        .filter(|l| l.text != "Hola amigos")
        .map(|l| Edit {
            archive: l.archive.clone(),
            table: l.table.clone(),
            key: KEY,
            text: l.text.replace('o', "0"),
        })
        .collect();
    assert_eq!(edits.len(), 2);
    let out_dir = tempfile::tempdir().expect("a scratch directory");
    let keys = synthetic_keys().expect("the synthetic snapshot parses");
    let written = write_edits(&edits, out_dir.path(), &keys);
    assert_eq!(written.len(), 1, "both tables are in one archive, one copy");
    let (out, _) = (written[0].1.as_ref()).unwrap_or_else(|e| panic!("written: {e}"));
    assert!(
        out.starts_with(out_dir.path()),
        "a new file beside none of the source's"
    );
    assert_eq!(
        std::fs::read(&archive).expect("it reads"),
        source,
        "the source is kept"
    );

    let texts = |path: &Path| -> Vec<(String, TextTable)> {
        let mut file = File::open(path).expect("it opens");
        let names = NameResolver::new();
        let listed =
            tables_of(&mut file, &keys, &names, &[], "", &|| false).expect("its tables list");
        (listed.tables.iter())
            .map(|t| {
                let (text, _) = read_table(&mut file, &keys, t, LIMIT).expect("read");
                (t.path.clone(), text)
            })
            .collect()
    };
    let (before, after) = (texts(&archive), texts(out));
    assert_eq!(before.len(), 3);
    assert_eq!(after.len(), 3);
    let changed: Vec<&String> = (before.iter())
        .filter(|(path, a)| {
            let b = after.iter().find(|(p, _)| p == path).map(|(_, b)| b);
            b.expect("each table is in the copy") != a
        })
        .map(|(path, _)| path)
        .collect();
    assert_eq!(changed.len(), 2, "exactly two tables changed: {changed:?}");
    for (_, table) in &after {
        let held = table.find(KEY).map(|e| e.item.clone());
        let wanted = ["Hell0 there", "B0nj0ur à v0us", "Hola amigos"]
            .map(|t| Some(TextItem::Text(t.to_owned())));
        assert!(wanted.contains(&held), "{held:?}");
    }
}

#[test]
fn a_text_search_is_a_job_the_list_shows_and_stops() {
    let _serial = crate::ui::theme::serial();
    let mut state = AppState::new();
    let (cancel, progress) = (Cancel::new(), Progress::new());
    *lock(&RUNNING) = Some(Running {
        doing: "searching".into(),
        cancel: cancel.clone(),
        progress,
    });
    let listed = state.running_jobs();
    assert!(listed.iter().any(|job| job.kind == JobKind::TextSearch));
    state.cancel_job(JobKind::TextSearch);
    assert!(cancel.is_set(), "the list's stop reaches the worker");
    *lock(&RUNNING) = None;
    assert!(!state
        .running_jobs()
        .iter()
        .any(|j| j.kind == JobKind::TextSearch));

    // A search with nothing to find is refused before any job starts.
    assert!(state.search_gta6_texts(0, "   ").is_err());
    assert!(!running());
}
