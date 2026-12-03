//! What the app knows of a project that holds addon peds: the card on the start page, the check of a
//! build against the model, and a folder of peds linked from another project.
//!
//! ⚠ Built with `AppState::from_prefs` and a project in a scratch folder: no install, no keys, and a
//! worker for each scan and build that a case waits on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_addonped::{AddonPeds, Ped, PedFile};
use or_project::{Container, Module, ModuleKind, Output, Project};

use crate::state::front_door::cards::read_card;
use crate::state::front_door::{NewProject, Template};
use crate::state::{AppState, Prefs};

/// The bytes of a ped's model and of its textures.
struct Staged {
    model: Vec<u8>,
    textures: Vec<u8>,
}

/// Bytes no reader opens: enough for a card and a plan, which only count and hash.
fn junk() -> Staged {
    Staged {
        model: b"a model".to_vec(),
        textures: b"textures".to_vec(),
    }
}

fn bare() -> AppState {
    let mut state = AppState::from_prefs(Prefs::default());
    state.documents.clear();
    state.active_document = None;
    state
}

fn put(path: &Path, body: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// A data file with an entry for each of `names`.
fn peds_meta(names: &[&str]) -> String {
    let items: String = names
        .iter()
        .map(|n| format!("    <Item>\n      <Name>{n}</Name>\n    </Item>\n"))
        .collect();
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<CPedModelInfo__InitDataList>\n  <InitDatas>\n{items}  </InitDatas>\n</CPedModelInfo__InitDataList>\n")
}

/// `dir/peds.openrage-proj`: one addon ped content in `modules/peds` with a ped for each of `names`, a data file that defines `defined`, and one build.
fn project_of_peds(dir: &Path, names: &[&str], defined: &[&str], staged: &Staged) -> PathBuf {
    let folder = dir.join("modules").join("peds");
    let mut model = AddonPeds::new();
    model.meta = Some("peds.meta".into());
    for name in names {
        let mut ped = Ped::new(name);
        for (file, bytes) in [
            (format!("{name}.yft"), &staged.model),
            (format!("{name}.ytd"), &staged.textures),
        ] {
            put(&folder.join(&file), bytes);
            ped.files.push(PedFile {
                path: file,
                at: None,
            });
        }
        model.peds.push(ped);
    }
    put(&folder.join("peds.meta"), peds_meta(defined).as_bytes());
    model.write(&folder).unwrap();
    let container = Container {
        modules: vec![Module::addon_ped("peds", "modules/peds")],
        outputs: vec![Output::fivem_resource("fivem", "ped_pack", &["peds"])],
    };
    let file = dir.join("peds.openrage-proj");
    Project::create(&file, &container, &[]).unwrap();
    file
}

/// Polls the workbench until `done`, which a worker's answer makes true.
fn until(state: &mut AppState, what: &str, done: impl Fn(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        state.poll_workbench();
        if done(state) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_folder_of_peds_another_project_holds_is_linked_as_addon_ped_content_and_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let owner = dir.path().join("owner");
    project_of_peds(&owner, &["my_ped"], &["my_ped"], &junk());
    let folder = owner.join("modules").join("peds");
    let before = std::fs::read(folder.join(or_addonped::FILE)).unwrap();

    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut draft = NewProject::new(Template::Files, work);
    draft.set_name("police".into());
    let file = draft.create().expect("made").file;
    let mut state = bare();
    state.load_project_from(file.clone());

    let id = state
        .link_content(&folder)
        .expect("a folder of peds is content");
    let linked = state
        .project_carried
        .container
        .module(&id)
        .expect("the link is a module");
    assert!(linked.is_link() && linked.kind == ModuleKind::AddonPed);
    until(&mut state, "the link read", |s| {
        s.workbench.link(&id).is_some()
    });
    let banner = state.workbench.link(&id).unwrap().banner();
    assert!(banner.contains("peds.openrage-proj"), "{banner}");

    state.save_project_to(file.clone()).unwrap();
    assert!(read_card(&file)
        .content
        .contains(&"Addon ped · linked".to_string()));
    assert_eq!(
        std::fs::read(folder.join(or_addonped::FILE)).unwrap(),
        before,
        "the project that links a folder writes nothing in it"
    );
}
