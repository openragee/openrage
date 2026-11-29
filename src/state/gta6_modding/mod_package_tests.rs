use std::time::{Duration, Instant};

use or_io::container::rpf::gta6_container_write::Rpf9NewBody;

use super::*;
use crate::state::jobs::Outcome;
use crate::state::prefs::Game;
use crate::state::rpf_archive_open::tree_verbs::tests::{
    archive_of, reading_with, row_holding, showing, synthetic_keys, tree,
};

const FIRST: &str = "data/first.bin";
const SECOND: &str = "data/second.bin";

fn first() -> Vec<u8> {
    b"the first clear body of a package, chunked under its row. ".repeat(30)
}

fn second() -> Vec<u8> {
    b"a second clear body of a package, chunked under its own row. ".repeat(50)
}

/// Every file under `root` with its bytes, by its path under `root`, sorted.
fn files_under(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("the folder lists") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).expect("the file reads");
            let under = path
                .strip_prefix(root)
                .expect("under the root")
                .to_path_buf();
            out.push((under, bytes));
        }
    }
    out.sort();
    out
}

/// An app showing the archive `source.rpf` of two rows, built in the GTA VI install `install`, with
/// both rows saved into the tree with new bodies: the app, and each row's path and new body.
fn two_rows_edited(install: &Path) -> (AppState, Vec<(String, Vec<u8>)>) {
    let path = archive_of(
        install,
        vec![
            (FIRST.to_owned(), Rpf9NewBody::Chunked(first())),
            (SECOND.to_owned(), Rpf9NewBody::Chunked(second())),
        ],
    );
    let mut tree = tree(&path);
    let mut edited = Vec::new();
    for (old, new) in [
        (first(), b"the first row, edited".to_vec()),
        (second(), vec![7u8; 3000]),
    ] {
        let row = row_holding(&tree.session, &old);
        let name = match tree.session.node(row).map(|n| &n.backing) {
            Some(RpfNodeBacking::ArchiveFile {
                archive_id,
                entry_index,
                ..
            }) => (tree.session.archive(*archive_id))
                .and_then(|slot| row_part(&slot.archive, *entry_index)),
            _ => None,
        };
        let name = name.expect("the row is an entry of the archive");
        (tree.session.set_bytes_for(row, new.clone())).expect("the row takes the bytes");
        edited.push((name, new));
    }
    let mut state = showing(path, tree);
    state
        .prefs
        .game_paths
        .set(Game::GtaVI, Some(install.to_path_buf()));
    state.prefs.active_game = Some(Game::GtaVI);
    (state, edited)
}

fn about() -> About {
    About {
        name: "Two rows".to_owned(),
        version: "1.0".to_owned(),
        author: "a test".to_owned(),
        about: "Both rows of the archive, edited.".to_owned(),
    }
}

/// Poll until the package job has ended.
fn ended(state: &mut AppState) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        state.poll_mod_packages();
        if (state.panels.peek::<Gta6Mods>()).is_none_or(|m| m.running.is_none()) {
            return;
        }
        assert!(Instant::now() < deadline, "the package job never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_package_made_from_two_edited_rows_reads_back_with_both_bodies_and_the_install_is_untouched() {
    let _serial = crate::ui::theme::serial();
    let _reading = reading_with(synthetic_keys().expect("the synthetic snapshot parses"));
    let config = tempfile::tempdir().expect("a scratch configuration");
    crate::state::prefs::keep_prefs_in(config.path());
    let install = tempfile::tempdir().expect("a scratch install");
    let (mut state, edited) = two_rows_edited(install.path());
    let before = files_under(install.path());
    let out = tempfile::tempdir().expect("a scratch folder");
    let dir = out.path().join("package");

    assert!(state.make_gta6_package_in(dir.clone(), about()));
    ended(&mut state);

    let package = ModPackage::read(&dir).expect("the package reads back");
    assert_eq!(
        (package.name.as_str(), package.version.as_str()),
        ("Two rows", "1.0")
    );
    assert_eq!(package.author, "a test");
    assert_eq!(package.about, "Both rows of the archive, edited.");
    assert_eq!(package.files.len(), 2, "a file for each edited row");
    for (row, body) in &edited {
        let file = (package.files.iter())
            .find(|f| f.row == [row.clone()])
            .unwrap_or_else(|| panic!("no file names the row {row}"));
        assert_eq!(file.archive, "source.rpf");
        let held = std::fs::read(dir.join(&file.body)).expect("the body file reads");
        assert_eq!(&held, body, "{row}'s body");
    }
    let made = state.jobs.ended().first().expect("the job's end is listed");
    assert_eq!(made.kind, JobKind::ModPackage);
    assert_eq!(made.outcome, Outcome::Done(Then::OpenFolder(dir.clone())));
    assert_eq!(
        files_under(install.path()),
        before,
        "making a package writes nothing in the install"
    );

    // A second package into the same folder is refused, and the first is left as it was.
    let again = write_package(&dir, &about(), &[], &mut |_, _| true);
    assert!(again.is_err(), "{again:?}");
    assert_eq!(ModPackage::read(&dir).map(|p| p.files.len()).ok(), Some(2));
}

#[test]
fn a_mod_package_job_is_listed_and_the_list_stops_it() {
    let mut state = AppState::new();
    state.documents.clear();
    let job = Running::new("Making the mod package Test".to_owned());
    job.progress.reached(5, 10);
    state.panels.get::<Gta6Mods>().running = Some(Arc::clone(&job));

    let listed = state.running_jobs();
    let shown = (listed.iter()).find(|j| j.kind == JobKind::ModPackage);
    let shown = shown.expect("the package job is in the list");
    assert_eq!(shown.doing, "Making the mod package Test");
    assert_eq!(shown.fraction, Some(0.5));
    assert!(!shown.stopping);

    state.cancel_job(JobKind::ModPackage);
    assert!(job.cancel.is_set(), "the list's stop reaches the job");
    let stopping = state.running_jobs();
    let shown = (stopping.iter()).find(|j| j.kind == JobKind::ModPackage);
    assert!(
        shown.is_some_and(|j| j.stopping),
        "it shows as stopping until its worker ends"
    );

    // The worker sees the stop and ends; the next poll says so and the list drops it.
    job.end(Ended::Stopped);
    state.poll_mod_packages();
    assert!(state.mod_package_job().is_none());
    let ended = state.jobs.ended().first().expect("the job's end is listed");
    assert_eq!(ended.kind, JobKind::ModPackage);
    assert_eq!(ended.outcome, Outcome::Stopped(Then::Nothing));
}

#[test]
fn a_row_is_named_by_the_hash_of_the_name_its_archive_states() {
    let _reading = reading_with(synthetic_keys().expect("the synthetic snapshot parses"));
    let install = tempfile::tempdir().expect("a temp install");
    let path = archive_of(
        install.path(),
        vec![(FIRST.to_owned(), Rpf9NewBody::Chunked(first()))],
    );
    let tree = tree(&path);
    let row = row_holding(&tree.session, &first());
    let named = match tree.session.node(row).map(|n| &n.backing) {
        Some(RpfNodeBacking::ArchiveFile {
            archive_id,
            entry_index,
            ..
        }) => (tree.session.archive(*archive_id)).and_then(|s| row_part(&s.archive, *entry_index)),
        _ => None,
    };
    let hash = or_io::gta6::hash::name_hash64(FIRST.as_bytes());
    assert_eq!(named, Some(format!("hash_{hash:016x}")));
}

#[test]
fn a_stopped_package_leaves_no_file_behind() {
    let out = tempfile::tempdir().expect("a scratch folder");
    let dir = out.path().join("package");
    let rows = [EditedRow {
        archive: "source.rpf".to_owned(),
        row: vec!["data/big.bin".to_owned()],
        body: Arc::new(vec![1u8; 3 * PART]),
    }];
    let mut ticks = 0;
    let stopped = write_package(&dir, &about(), &rows, &mut |_, _| {
        ticks += 1;
        ticks < 2
    });
    assert!(stopped.is_err(), "{stopped:?}");
    let left = files_under(&dir);
    assert!(left.is_empty(), "nothing is left in the folder: {left:?}");

    let written = write_package(&dir, &about(), &rows, &mut |_, _| true);
    assert_eq!(written, Ok(1));
    assert!(dir.join(MANIFEST).is_file());
}

#[test]
fn an_edited_row_of_an_archive_outside_the_install_is_left_out_saying_why() {
    let _serial = crate::ui::theme::serial();
    let _reading = reading_with(synthetic_keys().expect("the synthetic snapshot parses"));
    let elsewhere = tempfile::tempdir().expect("a scratch folder");
    let install = tempfile::tempdir().expect("a scratch install");
    let path = archive_of(
        elsewhere.path(),
        vec![(FIRST.to_owned(), Rpf9NewBody::Chunked(first()))],
    );
    let mut tree = tree(&path);
    let row = row_holding(&tree.session, &first());
    (tree.session.set_bytes_for(row, b"edited".to_vec())).expect("the row takes the bytes");

    let (rows, left) = edited_rows(&tree.session, install.path());
    assert!(rows.is_empty());
    let [why] = left.as_slice() else {
        panic!("one row is left out: {left:?}");
    };
    assert!(why.contains("not under the GTA VI install"), "{why}");

    // Under the install the same tree names it.
    let (rows, left) = edited_rows(&tree.session, elsewhere.path());
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].archive, "source.rpf");
    assert_eq!(rows[0].body.as_slice(), b"edited");
}
