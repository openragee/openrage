//! A file converts to the other edition from its row's menu, and the report
//! the question shows before anything is written names the values
//! `openrage-cli convert retarget` reports for the same file, each in words,
//! and writes the bytes it writes.
//!
//! ⚠ The database is given to the app's state, not installed in the process,
//! so no other test's database reaches these reports.

use or_io::gta5::shaders::shader_defs::ParamRemap;
use or_io::Generation;
use or_test_support::{TARGET_GEN8, TARGET_GEN9};
use serde_json::Value;

use crate::state::tests::support::convert::{
    browsing, buttons, clis_entry, convert_from_the_menu, database, shown_report, staged,
    written_by_the_job,
};
use crate::state::tests::support::files_view::{find, settled};

#[test]
fn a_drawable_converts_from_its_menu_and_its_report_equals_the_clis() {
    const WHAT: &str = "a_drawable_converts_from_its_menu_and_its_report_equals_the_clis";
    let defs = database();
    let remap = ParamRemap::of(&defs);
    for (target, to) in [
        (TARGET_GEN8, Generation::Gen9),
        (TARGET_GEN9, Generation::Gen8),
    ] {
        let Some(path) = staged(target, &remap) else {
            or_test_support::skip_corpus(
                WHAT,
                format_args!("no {target} .ydr whose conversion the staged .fxc change"),
            );
            continue;
        };
        let name = path.file_name().expect("a file").to_string_lossy();
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let (input, by_app) = (scratch.path().join("in"), scratch.path().join("app"));
        std::fs::create_dir_all(&input).expect("a folder");
        std::fs::copy(&path, input.join(&*name)).expect("staged");
        let defs_json = scratch.path().join("shader_defs.json");
        std::fs::write(&defs_json, defs.to_json().expect("JSON")).expect("written");
        let cli = clis_entry(&input, &scratch.path().join("cli"), &defs_json);
        assert_eq!(cli["status"], "converted", "{name}: {cli}");
        let text = |v: &Value| v.as_str().expect("a string").to_string();
        let clis_drops: Vec<String> = (cli["dropped"].as_array().expect("a list").iter())
            .map(|d| format!("{}: {}", text(&d["at"]), text(&d["field"])))
            .collect();
        // The call both make: the command prints each value as the declarations name it, the app words the same ones.
        let made = std::fs::read(&path).expect("staged");
        let made = or_io::gta5::retarget::retarget_file(&name, &made, &remap).expect("it converts");
        let printed: Vec<String> = made.report.0.iter().map(ToString::to_string).collect();
        assert_eq!(
            printed, clis_drops,
            "{name}: the command prints what it reports"
        );
        let in_words: Vec<String> = made
            .report
            .0
            .iter()
            .map(crate::state::convert_words::dropped)
            .collect();

        let (mut state, ctx) = browsing(&input, &remap);
        let item = format!("Convert to {}…", to.edition_label());
        convert_from_the_menu(&ctx, &mut state, &name, &item);
        let asked = settled(&ctx, &mut state);
        find(
            &asked,
            egui::Rect::EVERYTHING,
            &format!("Convert to {}", to.edition_label()),
        );
        let report = shown_report(&ctx, &mut state, &name);
        let shown_drops: Vec<&str> = (report.lines())
            .filter_map(|line| line.strip_prefix("  "))
            .collect();
        assert_eq!(
            shown_drops, in_words,
            "{name}: the question's report names the values the command's does, each in words"
        );
        assert!(
            buttons(&ctx, &mut state).contains(&("Convert…".to_string(), true)),
            "{name}: the question offers to write it"
        );
        assert!(
            !by_app.exists(),
            "{name}: something was written before the report was answered"
        );

        let dest = by_app.join(&*name);
        std::fs::create_dir_all(&by_app).expect("a folder");
        state.write_conversion(dest.clone(), None);
        written_by_the_job(&mut state);
        assert!(
            state.bg.convert.done.is_none(),
            "{name}: the question is answered"
        );
        let written = std::fs::read(&dest).unwrap_or_else(|e| panic!("{name}: {e}"));
        let clis = std::fs::read(scratch.path().join("cli").join(&*name)).expect("its output");
        assert!(
            written == clis,
            "{name}: the app wrote other bytes than the command for the same file"
        );
    }
}
