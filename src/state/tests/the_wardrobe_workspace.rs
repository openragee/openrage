//! What the Wardrobe workspace knows of a clothing project: where it is offered, what dropping files does and what
//! Undo takes back, how the engine's findings reach Problems with a fix and a waiver, and a build checked against the pack.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install, no keys, and a worker
//! for each scan, edit and build that a case waits on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_project::Module;
use or_wardrobe::edit::Edit;

use crate::state::front_door::{NewProject, Template};
use crate::state::workbench::Place;
use crate::state::{AppState, Prefs};

pub(in crate::state) const C: &str = "mp_m_freemode_01_mp_m_t";

pub(in crate::state) fn write(path: &Path, body: &[u8]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    path.to_path_buf()
}

/// A state with nothing open, as `from_prefs` makes one.
pub(in crate::state) fn bare() -> AppState {
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state
}

/// A clothing project made the way the template makes it, opened in a state.
pub(in crate::state) fn opened(dir: &Path) -> (AppState, PathBuf) {
    let mut draft = NewProject::new(Template::Clothing, dir.to_path_buf());
    draft.set_name("tshirts".into());
    let created = draft.create().expect("the template makes a project");
    let mut state = bare();
    state.load_project_from(created.file.clone());
    (state, created.file)
}

/// Polls the workbench until `done`, which a worker's answer makes true.
pub(in crate::state) fn until(state: &mut AppState, what: &str, done: impl Fn(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        state.poll_workbench();
        if done(state) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The garments of the content shown, as the last scan read them.
pub(in crate::state) fn garments(state: &AppState) -> usize {
    state
        .wardrobe_pack()
        .and_then(|p| p.read.as_ref().ok())
        .map_or(0, |read| read.wardrobe.garments.len())
}

pub(in crate::state) use super::dropped_files::drop_files;

/// Every file under `dir` with the bytes it holds, to say that nothing was written there.
fn held(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(name.replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// The project `brand` holds a pack of two garments and the files of both, and the project `police` links that
/// pack; `police` is open in the state. A tangled pack pins its garments at one place, has the same bytes in both
/// models and records one waiver, so the engine has findings with a fix and a waiver to offer.
fn linked(dir: &Path, tangled: bool) -> (AppState, PathBuf) {
    let mut brand = NewProject::new(Template::Clothing, dir.to_path_buf());
    brand.set_name("brand".into());
    let owner = brand.create().expect("the owner is made").file;
    let pack = owner.parent().unwrap().join("clothing");
    let dropped = drop_files(
        dir,
        &[
            (&format!("{C}^jbib_000_u.ydd"), b"the same jacket"),
            (
                &format!("{C}^jbib_001_u.ydd"),
                if tangled {
                    b"the same jacket"
                } else {
                    b"another jacket"
                },
            ),
            (&format!("{C}^jbib_diff_000_a_uni.ytd"), b"t0"),
            (
                &format!("{C}^jbib_diff_001_a_uni.ytd"),
                if tangled { b"t0" } else { b"t1" },
            ),
        ],
    );
    or_wardrobe::edit::add_clothes(&pack, &dropped).expect("the owner adds clothes");
    if tangled {
        or_wardrobe::edit::update(&pack, |w| {
            w.garments[0].position = Some(4);
            w.garments[1].position = Some(4);
            let first = w.garments[0].id.clone();
            or_wardrobe::edit::waive(w, "duplicate-content", Some(&first), "the same mesh")
        })
        .expect("the owner pins and waives");
    }

    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut police = NewProject::new(Template::Files, work);
    police.set_name("police".into());
    let file = police.create().expect("the linking project is made").file;
    let mut state = bare();
    state.load_project_from(file);
    state.link_content(&pack).expect("the pack is linked");
    (state, pack)
}

#[test]
fn a_linked_pack_is_shown_in_the_wardrobe_and_every_edit_of_it_is_refused_naming_the_project_that_writes_it(
) {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, pack) = linked(dir.path(), true);
    until(&mut state, "the linked pack", |s| {
        (s.wardrobe_pack().and_then(|p| p.read.as_ref().ok())).is_some_and(|r| {
            r.wardrobe.garments.len() == 2 && r.findings.iter().any(|f| f.code == "position-clash")
        })
    });
    let module = state.wardrobe_module_id().unwrap();
    let read = state.wardrobe_pack().unwrap().read.as_ref().unwrap();
    let ids: Vec<String> = read
        .wardrobe
        .garments
        .iter()
        .map(|g| g.id.clone())
        .collect();
    let clash = read
        .findings
        .iter()
        .find(|f| f.code == "position-clash")
        .cloned()
        .unwrap();
    assert_eq!(
        read.wardrobe.waivers.len(),
        1,
        "the waiver is there to be removed"
    );
    let before = held(&pack);
    assert!(before.len() >= 5, "{:?}", before.keys());

    // The findings of the pack are listed, and none offers a fix or a waiver that would be refused.
    let listed: Vec<_> = (state.workbench.findings().iter())
        .filter(|f| matches!(f.place, Place::Garment { .. }))
        .collect();
    assert!(
        listed.iter().any(|f| f.text.contains("pinned at position")),
        "{listed:?}"
    );
    assert!(
        listed.iter().all(|f| f.fixes.is_empty()),
        "a linked pack offers no fix: {listed:?}"
    );

    let more = drop_files(dir.path(), &[(&format!("{C}^lowr_000_r.ydd"), b"trousers")]);
    type Try<'a> = (&'a str, Box<dyn Fn(&mut AppState)>);
    let tries: Vec<Try> = vec![
        ("add clothes", {
            let more = more.clone();
            Box::new(move |s| s.add_clothes(more.clone()))
        }),
        ("move a garment", {
            let id = ids[0].clone();
            Box::new(move |s| s.edit_garment(id.clone(), Edit::Position(Some(9))))
        }),
        ("remove a garment", {
            let id = ids[1].clone();
            Box::new(move |s| s.edit_garment(id.clone(), Edit::Remove))
        }),
        ("fix a finding", {
            let (module, clash) = (module.clone(), clash.clone());
            Box::new(move |s| s.fix_finding(module.clone(), clash.clone()))
        }),
        ("waive a finding", {
            let (module, id) = (module.clone(), ids[1].clone());
            Box::new(move |s| {
                s.waive_finding(
                    module.clone(),
                    "duplicate-content".into(),
                    Some(id.clone()),
                    "on purpose".into(),
                )
            })
        }),
        ("remove a waiver", Box::new(|s| s.remove_waiver(0))),
        (
            "name the shop entries as Durty does",
            Box::new(|s| s.set_durty_hashes(true)),
        ),
    ];
    for (what, attempt) in &tries {
        state.toasts.clear();
        attempt(&mut state);
        until(&mut state, what, |s| s.workbench.wardrobe.is_idle());
        let said: Vec<String> = state.toasts.iter().map(|t| t.message.clone()).collect();
        assert!(
            said.iter()
                .any(|m| m.contains("brand.openrage-proj") && m.contains("only reads it")),
            "{what}: the refusal names the project that writes the pack, and not {said:?}"
        );
        assert_eq!(
            held(&pack),
            before,
            "{what} wrote into a pack another project holds"
        );
    }
}

#[test]
fn a_card_counts_the_garments_of_a_clothing_pack_and_a_pack_that_cannot_be_read_is_clothing_without_a_count(
) {
    use crate::state::front_door::cards::read_card;
    let dir = tempfile::tempdir().unwrap();
    let mut draft = NewProject::new(Template::Clothing, dir.path().to_path_buf());
    draft.set_name("harbor".into());
    let file = draft.create().expect("made").file;
    let pack = file.parent().unwrap().join("clothing");
    assert_eq!(read_card(&file).content, ["Clothing · 0 garments"]);

    let dropped = drop_files(
        dir.path(),
        &[
            (&format!("{C}^jbib_000_u.ydd"), b"a jacket"),
            (&format!("{C}^lowr_000_r.ydd"), b"trousers"),
        ],
    );
    or_wardrobe::edit::add_clothes(&pack, &dropped).expect("two garments");
    assert_eq!(read_card(&file).content, ["Clothing · 2 garments"]);

    std::fs::write(pack.join(or_wardrobe::FILE), b"not json").unwrap();
    assert_eq!(read_card(&file).content, ["Clothing"]);
}

#[test]
fn giving_a_project_clothing_never_writes_into_a_folder_another_project_holds() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut police = NewProject::new(Template::Files, work);
    police.set_name("police".into());
    let file = police.create().expect("made").file;
    let mut state = bare();
    state.load_project_from(file.clone());

    // A link whose folder is the one a new clothing content would take (a hand-edited project file can state it).
    let taken = file.parent().unwrap().join("clothing");
    std::fs::create_dir_all(&taken).unwrap();
    state.project_carried.container.modules.push(Module::linked(
        "theirs",
        or_project::ModuleKind::Clothing,
        "clothing",
    ));
    let modules = state.project_carried.container.modules.len();

    state.add_clothing_content();

    assert!(
        !taken.join(or_wardrobe::FILE).exists(),
        "a pack was written into a folder that is linked content"
    );
    assert_eq!(state.project_carried.container.modules.len(), modules);
    assert!(
        state
            .toasts
            .iter()
            .any(|t| t.message.contains("linked content `theirs`")),
        "{:?}",
        state.toasts.iter().map(|t| &t.message).collect::<Vec<_>>()
    );
}
