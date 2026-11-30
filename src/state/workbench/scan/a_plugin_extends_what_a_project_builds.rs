//! A plugin that extends a build adds a rule and a file without a change inside the app: installed
//! beside it, answered yes for, it reads each plan the scan and a build make.
//!
//! ⚠ The sample guest is built with `--features extend` by a nested `cargo build` for
//! wasm32-unknown-unknown, as the other plugin suites build theirs.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use or_plugin::Capability;
use or_project::{Container, Module, Output};

use super::super::builds::Builds;
use super::super::findings::collect;
use super::{read, Ask};
use crate::state::a_plugin_asks_before_it_runs::built_sample;
use crate::state::plugins::{Consent, InstalledPlugin};
use crate::state::AppState;

const WANTS: [Capability; 3] = [
    Capability::ReadPlan,
    Capability::ReportFindings,
    Capability::AddFiles,
];

fn guest() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| built_sample("extend", "openrage-plugin-sample-extend"))
        .clone()
}

/// A plugin directory as a user installs one: `plugin.json` and `plugin.wasm`.
fn installed(plugins: &Path) -> InstalledPlugin {
    let dir = plugins.join("catalogue");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(guest(), dir.join("plugin.wasm")).unwrap();
    let wants: Vec<String> = WANTS.iter().map(|c| format!("\"{}\"", c.key())).collect();
    std::fs::write(
        dir.join("plugin.json"),
        format!(
            r#"{{"id":"catalogue","name":"Catalogue","abi":0,"wants":[{}]}}"#,
            wants.join(",")
        ),
    )
    .unwrap();
    let plugin = InstalledPlugin::read(&dir);
    assert_eq!(plugin.refused, None, "the plugin directory is a plugin");
    assert!(plugin.manifest.validates() && plugin.manifest.emits());
    plugin
}

fn state_with(plugin: &InstalledPlugin, answered: bool) -> AppState {
    let mut state = AppState::default();
    state.plugins.scanned = Some(vec![plugin.clone()]);
    if answered {
        state.prefs.plugin_consent.insert(
            plugin.manifest.id.clone(),
            Consent::Granted(WANTS.iter().map(|c| c.key().to_string()).collect()),
        );
    }
    state
}

/// A project folder of loose files, one of which the sample warns about and, when `with_a_space`, one it refuses.
fn project(folder: &Path, with_a_space: bool) -> (Container, Vec<PathBuf>) {
    let mut members = Vec::new();
    let mut put = |name: &str, bytes: usize| {
        let path = folder.join(name);
        std::fs::write(&path, vec![b'x'; bytes]).unwrap();
        members.push(path);
    };
    put("ok.lua", 8);
    put("big.dat", (1 << 20) + 5);
    if with_a_space {
        put("a b.lua", 8);
    }
    let container = Container {
        modules: vec![Module::files("files")],
        outputs: vec![Output::fivem_resource("fivem", "pack", &["files"])],
    };
    (container, members)
}

fn ask(folder: &Path, container: &Container, members: &[PathBuf], state: &mut AppState) -> Ask {
    Ask {
        project: folder.join("p.openrage-proj"),
        folder: folder.to_path_buf(),
        container: container.clone(),
        members: members.to_vec(),
        extensions: state.extensions(),
    }
}

#[test]
fn a_finding_of_a_validator_is_waived_with_a_reason_and_stands_again_when_the_waiver_goes() {
    use super::super::findings::Fix;
    let dir = tempfile::tempdir().unwrap();
    let plugin = installed(&dir.path().join("plugins"));
    let mut state = state_with(&plugin, true);
    let folder = dir.path().join("proj");
    std::fs::create_dir_all(&folder).unwrap();
    let (container, members) = project(&folder, true);
    let code = "plugin.catalogue.space-in-path";
    let listed = |state: &mut AppState| {
        let scan = read(&ask(&folder, &container, &members, state));
        let plan_buildable = scan.plans[0].resources[0].plan.is_buildable();
        let found = collect(&scan, None, &HashSet::new(), &[], &Builds::default());
        (plan_buildable, found)
    };

    // The finding offers a waiver, as a finding of a rule does.
    let (buildable, found) = listed(&mut state);
    assert!(!buildable);
    let row = found
        .iter()
        .find(|f| f.text.starts_with(code))
        .expect("the validator's error is a row of Problems");
    assert_eq!(
        row.fixes,
        [Fix::WaivePlugin {
            code: code.to_string()
        }]
    );

    // A waiver needs a reason, and then the error stops being a problem of the plan.
    assert!(state.waive_plugin_finding(code, "  ").is_err());
    state
        .waive_plugin_finding(code, "the server's paths have spaces")
        .expect("a reason waives it");
    let (buildable, found) = listed(&mut state);
    assert!(buildable, "a waived error no longer refuses the plan");
    assert!(!found.iter().any(|f| f.text.starts_with(code)), "{found:?}");
    assert!(
        found
            .iter()
            .any(|f| f.text.starts_with("plugin.catalogue.large-file")),
        "what is not waived still stands: {found:?}"
    );
    assert_eq!(state.plugin_waivers().len(), 1);

    // Take the waiver away and the finding stands again.
    state.remove_plugin_waiver(code);
    let (buildable, found) = listed(&mut state);
    assert!(!buildable);
    assert!(found.iter().any(|f| f.text.starts_with(code)), "{found:?}");
}
