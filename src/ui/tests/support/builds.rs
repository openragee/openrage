//! A project of files staged for the Build tab.

use crate::state::front_door::{NewProject, Template};
use crate::state::workbench::BuiltPart;
use crate::state::ThemeChoice;
use crate::ui::dock::Workspace;
use crate::ui::panels::registry::ids;
use crate::ui::tests::support::project_screens::{until, write};
use crate::ui::tests::support::shell::Shell;
use std::path::{Path, PathBuf};

/// The id of the build every project of these tests declares, whatever its resource is called.
const OUTPUT: &str = "fivem";

/// A project of loose files with one build, `shopcase`, read and with the Build tab on top of the bottom panels.
pub(crate) fn a_files_project(dir: &Path) -> Shell {
    let mut draft = NewProject::new(Template::Files, dir.to_path_buf());
    draft.set_name("shopcase".into());
    let file = draft.create().expect("a files project").file;
    let folder = file.parent().unwrap().to_path_buf();
    let mut shell = Shell::new(ThemeChoice::Dark);
    shell.state.load_project_from(file);
    shell
        .state
        .add_files_to_project(vec![write(&folder.join("client.lua"), b"print('hello')")]);
    shell.state.active_workspace = Workspace::Project;
    shell
        .state
        .workspace_docks
        .reveal(Workspace::Project, ids::BUILD);
    until(&mut shell, "the plan", |s| {
        !s.state.workbench.resources_of(OUTPUT).is_empty()
    });
    shell.settled();
    shell
}

pub(crate) fn a_part(reloaded: usize) -> BuiltPart {
    BuiltPart {
        resource: "shopcase".into(),
        folder: PathBuf::from("build/shopcase"),
        files: 40,
        bytes: 1 << 20,
        checked: 40,
        reloaded: (0..reloaded)
            .map(|n| {
                (
                    format!("stream/part_{n:02}.ydd"),
                    "a drawable reader".into(),
                )
            })
            .collect(),
        metadata: vec![or_project::MetadataCount {
            reader: "CPedVariationInfo (RBF)".into(),
            documents: 2,
            entries: 31,
        }],
        names: Default::default(),
        memory: or_project::Memory {
            files: 3,
            bytes: 14 << 20,
            ceiling: Some(64 << 20),
        },
        reproducible: or_project::Reproducible::No {
            differences: vec!["stream/a.ytd differs".into()],
        },
        kept_previous: true,
        since: None,
        losses: Vec::new(),
        cooked: Vec::new(),
        unchanged: Vec::new(),
        dlclist_entry: None,
        pack_checks: Vec::new(),
        sizes: Vec::new(),
        kinds: Default::default(),
        target: None,
    }
}
