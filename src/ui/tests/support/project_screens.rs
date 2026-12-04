//! A shell on a project, and the clicks and questions of its screens.

use crate::state::front_door::{NewProject, Template};
use crate::state::workbench::{Fix, Question};
use crate::state::ThemeChoice;
use crate::ui::commands::{self, Action};
use crate::ui::dock::Workspace;
use crate::ui::tests::support::shell::{names, Shell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const C: &str = "mp_m_freemode_01_mp_m_t";

pub(crate) fn write(path: &Path, body: &[u8]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    path.to_path_buf()
}

/// A drawable's header over bytes that are no drawable, at the version Legacy ships.
fn a_legacy_drawable() -> Vec<u8> {
    use or_io::container::resource::Rsc7;
    let version = or_io::gta5::formats::format("ydr")
        .expect("declared")
        .file_type
        .expect("a file type")
        .version_for(or_io::Generation::Gen8)
        .expect("a Legacy version");
    let nibble = |v: u32| (v & 0xF) << 28;
    let header = Rsc7::header_from_entry_flags(nibble(version >> 4), nibble(version));
    [header.header_bytes(), vec![0; 64]].concat()
}

/// A clothing project `tshirts` with three jackets, two of them the same bytes, a script, a Legacy drawable, and a file that is not there.
pub(crate) fn a_project_shell(dir: &Path, theme: ThemeChoice) -> Shell {
    let mut draft = NewProject::new(Template::Clothing, dir.to_path_buf());
    draft.set_name("tshirts".into());
    let file = draft.create().expect("a clothing project").file;
    let folder = file.parent().unwrap().to_path_buf();
    let mut dropped = Vec::new();
    for n in 0..3 {
        let model = if n < 2 {
            or_source::sample::drawables_of("the same jacket")
        } else {
            or_source::sample::drawables_of("another jacket")
        };
        dropped.push(write(
            &dir.join("drop").join(format!("{C}^jbib_{n:03}_u.ydd")),
            &model,
        ));
        dropped.push(write(
            &dir.join("drop")
                .join(format!("{C}^jbib_diff_{n:03}_a_uni.ytd")),
            // The same jacket in the same colour: only a copy of a garment is a duplicate of it.
            if n < 2 {
                or_source::sample::textures_of("the same texture")
            } else {
                or_source::sample::textures_of(&format!("texture {n}"))
            }
            .as_slice(),
        ));
    }
    or_wardrobe::edit::add_clothes(&folder.join("clothing"), &dropped).expect("the garments");
    let mut shell = Shell::new(theme);
    shell.state.load_project_from(file);
    shell.state.add_files_to_project(vec![
        write(&folder.join("scripts/client.lua"), b"print('hello')"),
        write(&folder.join("stream/legacy.ydr"), &a_legacy_drawable()),
        folder.join("missing_hat.ydd"),
    ]);
    shell.state.active_workspace = Workspace::Project;
    shell.settled();
    until(&mut shell, "the garments", |s| {
        s.state.workbench.packs().first().is_some_and(|p| {
            p.read
                .as_ref()
                .is_ok_and(|read| read.wardrobe.garments.len() == 3)
        }) && !s.state.workbench.findings().is_empty()
    });
    shell
}

/// Draw frames, polling what the workers left, until `done`.
pub(crate) fn until(shell: &mut Shell, what: &str, done: impl Fn(&Shell) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        shell.state.poll_workbench();
        shell.draw(Vec::new());
        if done(shell) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what} never happened: {:?}",
            names(shell)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn centre_of(shell: &Shell, name: &str) -> egui::Pos2 {
    let widget = (shell.described.iter())
        .find(|w| w.name.as_deref() == Some(name))
        .or_else(|| {
            (shell.described.iter()).find(|w| w.name.as_deref().is_some_and(|n| n.contains(name)))
        })
        .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)));
    widget.bounds.center()
}

/// Right-clicks the widget named `name` and says where.
pub(crate) fn right_click_on(shell: &mut Shell, name: &str) -> egui::Pos2 {
    let at = centre_of(shell, name);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    shell.draw(vec![egui::Event::PointerMoved(at), button(true)]);
    shell.draw(vec![button(false)]);
    shell.settled();
    at
}

/// Clicks the widget whose name starts with `start` that is nearest `near`, which is where a menu opened.
pub(crate) fn click_nearest(shell: &mut Shell, start: &str, near: egui::Pos2) {
    let at = (shell.described.iter())
        .filter(|w| w.name.as_deref().is_some_and(|n| n.starts_with(start)))
        .map(|w| w.bounds.center())
        .min_by(|a, b| a.distance(near).total_cmp(&b.distance(near)))
        .unwrap_or_else(|| panic!("nothing starts with `{start}`: {:?}", names(shell)));
    shell.click(at);
    shell.settled();
}

/// What asks a question of a project, with the title the question has.
pub(crate) type Ask = Box<dyn Fn(&mut Shell)>;

/// Each question a project asks, by its title: Builds, Clean, a Fix and a Waive of the first finding that has one, and the clothes a drop brought.
pub(crate) fn the_questions(shell: &Shell) -> Vec<(&'static str, Ask)> {
    let find = |wanted: fn(&Fix) -> bool| {
        (shell.state.workbench.findings().iter())
            .flat_map(|f| f.fixes.clone())
            .find(wanted)
            .expect("the duplicate jackets have a fix and a waiver")
    };
    let fix = find(|fix| matches!(fix, Fix::Remedy { .. }));
    let waive = find(|fix| matches!(fix, Fix::Waive { .. }));
    vec![
        (
            "Builds",
            Box::new(|shell| {
                commands::run_action(&mut shell.state, &shell.ctx.clone(), Action::AddBuild)
            }),
        ),
        (
            "Clean the builds",
            Box::new(|shell| shell.state.ask_to_clean()),
        ),
        (
            "Fix",
            Box::new(move |shell| shell.state.ask_about_fix(&fix)),
        ),
        (
            "Waive",
            Box::new(move |shell| shell.state.ask_about_fix(&waive)),
        ),
        (
            "Clothes dropped",
            Box::new(|shell| {
                let paths = vec![PathBuf::from("jbib_000_u.ydd")];
                shell.state.workbench.asking = Some(Question::DropClothes { paths });
            }),
        ),
        (
            // The title of the question is what the fix says, so the button is what names it here.
            "Apply the fix",
            Box::new(|shell| {
                let files = or_plugin::Transaction {
                    files: vec![or_plugin::FileWrite {
                        path: "notes/labels.json".into(),
                        bytes: b"{}".to_vec(),
                    }],
                };
                shell.state.workbench.asking = Some(Question::PluginFix {
                    name: "Labeller".into(),
                    code: "plugin.labeller.garment-unlabelled".into(),
                    message: "2 garments have no label, so a list can only show their files".into(),
                    fix: or_plugin::SuggestedFix {
                        label: "Give each a label".into(),
                        files,
                    },
                });
            }),
        ),
    ]
}

/// The controls with no name to speak in the project workspaces and in each question a project asks, with a project open.
pub(crate) fn mute_with_a_project_open(found: &mut std::collections::BTreeMap<String, usize>) {
    use crate::ui::tests::support::accessibility::mute;

    let dir = tempfile::tempdir().expect("a scratch folder");
    let mut shell = a_project_shell(dir.path(), ThemeChoice::Dark);
    for workspace in Workspace::ALL {
        shell.state.active_workspace = workspace;
        shell.settled();
        mute(
            &shell,
            &format!("the {workspace:?} workspace with a project open"),
            found,
        );
    }
    // An asset selected fills Properties, and the quick look is docked under the Assets table.
    shell.state.active_workspace = Workspace::Project;
    let asset = (shell.state.workbench.rows().iter())
        .find(|row| row.name == "client.lua")
        .expect("the script's row")
        .key
        .clone();
    shell.state.select_asset(Some(asset));
    shell.state.workbench.quick_look = true;
    shell.settled();
    mute(
        &shell,
        "the Project workspace with an asset and its quick look",
        found,
    );
    shell.state.workbench.quick_look = false;

    for (title, ask) in the_questions(&shell) {
        ask(&mut shell);
        shell.settled();
        mute(&shell, &format!("the question `{title}`"), found);
        shell.state.workbench.asking = None;
    }
}
