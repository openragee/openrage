//! An install opened from the start page and browsed: its archives, its folders, its files, and what the Files panel offers over them.

use super::{run, skip, Flow, Step};

const LEGACY: &str = "GTA V (Legacy)";
const ENHANCED: &str = "GTA V (Enhanced)";

/// The install of `game` open and its keys read.
fn install(at: &mut Flow, game: &str) -> Step {
    at.open_install(game)?;
    at.wait_for_the_keys()
}

/// The file at `path` of the install opened from the centre's list, until its tab is in front.
fn open_from_install(at: &mut Flow, path: &str) -> Step {
    at.go_to(path)?;
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    at.double_click_row(&name)?;
    let wanted = name.clone();
    at.wait(&format!("{name} open"), move |flow| {
        flow.shell.state.error_dialog.show || flow.active_name() == wanted
    })?;
    if at.shell.state.error_dialog.show {
        let said = at.shell.state.error_dialog.message.clone();
        return Err(format!("{name} did not open: {said}"));
    }
    Ok(())
}

#[test]
fn f05_an_archive_opened_before_the_keys_are_read_says_so() {
    run("f05_archive_before_keys", |at| {
        at.open_install(LEGACY)?;
        if at.shell.state.keys.has_keys() {
            return Err(skip("the keys were read before the first click could land"));
        }
        at.click("Type a path")?;
        at.type_text("common.rpf/data/handling.meta");
        at.key(egui::Key::Enter);
        at.settle();
        at.wait_for_the_keys()?;
        at.wait_for("CHandlingDataMgr")?;
        if let Some(toast) = at.toasts.first() {
            return Err(format!("the walk did not wait for the keys: {toast}"));
        }
        Ok(())
    });
}

#[test]
fn f12_a_vehicle_model_is_opened_from_an_enhanced_archive() {
    run("f12_enhanced_adder_yft", |at| {
        install(at, ENHANCED)?;
        open_from_install(at, "x64e.rpf/levels/gta5/vehicles.rpf/adder.yft")?;
        at.expect("Fragment")?;
        at.expect("Enhanced, version")
    });
}

#[test]
fn f18_a_file_is_extracted_from_an_archive() {
    run("f18_extract", |at| {
        install(at, LEGACY)?;
        at.go_to("common.rpf/data/handling.meta")?;
        at.right_click_row("handling.meta")?;
        at.look("row menu");
        let out = at.scratch.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        at.pick(&out);
        at.click("Extract")?;
        at.settle();
        at.look("after Extract");
        at.wait("handling.meta extracted", move |_| {
            out.join("handling.meta").exists()
        })
    });
}

#[test]
fn f19_a_file_inside_an_install_is_saved_only_as_a_copy() {
    run("f19_read_only_save", |at| {
        install(at, LEGACY)?;
        open_from_install(at, "common.rpf/data/handling.meta")?;
        at.click("File")?;
        let save = at.find(super::SAVE)?;
        at.key(egui::Key::Escape);
        if !save.disabled || !at.find("Save")?.disabled {
            return Err("Save is offered on an unchanged file inside a read-only install".into());
        }
        let copy = at.scratch.path().join("handling.meta");
        if !at.save_as(&copy)? {
            return Err("Save as… is greyed on a file of the install".into());
        }
        Ok(())
    });
}
