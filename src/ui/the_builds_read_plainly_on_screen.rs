//! The Build tab and the Builds window as a person reads them: why a build stopped beside the word Failed, the verdict of a good one
//! before the plan, a Cancel while it runs, the matrix before the form, a name the form accepts, and no engine word or raw byte count.
//!
//! Read through AccessKit from whole frames of the shell, in the smallest window the editor has.

use std::time::{Duration, Instant};

use super::frames_of_the_shell::Shell;
use super::the_build_tab_on_screen::a_files_project;
use super::the_project_screens_on_screen::{names, shows};

const SMALLEST: (u32, u32) = (1280, 720);

fn disabled(shell: &Shell, name: &str) -> bool {
    (shell.described.iter())
        .find(|w| {
            w.name
                .as_deref()
                .is_some_and(|n| n == name || n.starts_with(name))
        })
        .unwrap_or_else(|| panic!("nothing is named `{name}`: {:?}", names(shell)))
        .disabled
}

#[test]
fn a_running_build_is_stopped_from_the_tab_and_the_steps_behind_it_are_ticked() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().unwrap();
    let mut shell = a_files_project(dir.path());
    shell.state.build_selected();
    // ⚠ Not polled: what the worker said stays on screen, as a build that is still running reads.
    let file = shell.state.project_path.clone().expect("a project");
    let live = or_project::project_folder(&file).join("build/shopcase/fxmanifest.lua");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !live.is_file() {
        assert!(Instant::now() < deadline, "the build never swapped in");
        shell.draw(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    shell.settled_sized(SMALLEST);

    let said = names(&shell);
    let tick = egui_phosphor::regular::CHECK;
    for text in [
        "Cancel build",
        &format!("{tick} 1 Plan"),
        &format!("{tick} 4 Read every file back"),
        "▶ 5 Swap it in",
    ] {
        assert!(
            shows(&shell, text),
            "the tab lacks `{text}` while it builds: {said:?}"
        );
    }
    assert!(
        disabled(&shell, "Edit build"),
        "Edit build… is offered while a build runs, as Remove build is not"
    );
    super::the_wardrobe_operations_on_screen::click_on(&mut shell, "Cancel build");
    assert!(
        shell.state.workbench.builds().is_stopping(),
        "Cancel build stopped nothing"
    );
}
