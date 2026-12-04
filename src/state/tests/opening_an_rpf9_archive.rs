//! A GTA VI archive opens as what a scan without its table finds in it, a slice at a time off the
//! UI thread, and each body it lists opens read-only in the view the app has for its kind.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::state::jobs::JobKind;
use crate::state::rpf9_scan::Ended;
use crate::state::tests::support::rpf9::{
    load, navmesh_cell, row_at, rows, rpf9_head, scanned, settle, written, zlib,
};
use crate::state::{AppState, DocPayload};

/// The text of every shape the frame painted.
fn painted(output: &egui::FullOutput) -> String {
    fn text(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| text(s, out)),
            egui::Shape::Text(t) => {
                out.push_str(t.galley.text());
                out.push('\n');
            }
            _ => {}
        }
    }
    let mut out = String::new();
    output.shapes.iter().for_each(|c| text(&c.shape, &mut out));
    out
}

fn draw(state: &mut AppState, rect: egui::Rect) -> egui::FullOutput {
    use crate::state::tests::support::layout::Panel;
    let mut panel = Panel::new(rect);
    let mut output = None;
    for _ in 0..3 {
        output = Some(panel.frame(Vec::new(), |ui| files_and_centre(ui, state)));
    }
    output.expect("drawn")
}

#[test]
fn a_scan_runs_off_the_ui_thread_in_the_job_list_and_stops_when_asked() {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = dir.path().join("levels.rpf");
    let file = std::fs::File::create(&path).expect("created");
    file.set_len(1 << 30).expect("a long file of zeros");
    drop(file);
    let mut state = AppState::new();
    load(&mut state, path);
    let doc = state.active_document.expect("opened");
    assert!(
        state
            .running_jobs()
            .iter()
            .any(|j| j.kind == JobKind::ArchiveScan),
        "the scan is not in the job list"
    );
    state.cancel_job(JobKind::ArchiveScan);
    let Some(DocPayload::Rpf9(scan)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a GTA VI archive document");
    };
    assert!(scan.header.is_none(), "a head of zeros is not a header");
    let deadline = Instant::now() + Duration::from_secs(30);
    while scan.found().ended.is_none() {
        assert!(Instant::now() < deadline, "the scan never stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(scan.found().ended, Some(Ended::Stopped));
    assert!(
        scan.found().reached < 1 << 30,
        "the scan read the whole file"
    );
    assert!(state
        .running_jobs()
        .iter()
        .all(|j| j.kind != JobKind::ArchiveScan));
}

#[test]
fn an_archive_whose_head_is_zero_is_not_called_a_gta_vi_archive() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().expect("a scratch directory");
    let mut state = AppState::new();
    scanned(&mut state, written(dir.path(), &[0; 0x1000]));
    let text = painted(&draw(
        &mut state,
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0)),
    ));
    assert!(text.contains("not known"), "{text}");
    assert!(!text.contains("GTA VI"), "{text}");
}

/// The Files panel beside the centre, as Browse lays them out: the scan's list, then the archive's facts.
fn files_and_centre(ui: &mut egui::Ui, state: &mut AppState) {
    egui::Panel::left("files")
        .resizable(false)
        .exact_size(560.0)
        .show_inside(ui, |ui| crate::ui::panels::hierarchy::draw(ui, state));
    crate::ui::panels::document_view::draw(ui, state, None);
}

/// A body opened from a GTA VI archive is of neither GTA V edition, so it offers no conversion.
#[test]
fn a_body_of_a_gta_vi_archive_is_of_no_gta_v_edition_and_does_not_convert() {
    let _serial = crate::ui::theme::serial();
    let dir = tempfile::tempdir().expect("a scratch directory");
    let mut bytes = rpf9_head(1, 0x1A0);
    bytes.resize(0x1010, 0);
    bytes.extend(zlib(&navmesh_cell()));
    let mut state = AppState::new();
    let archive = scanned(&mut state, written(dir.path(), &bytes));
    state.open_scanned_body(archive, row_at(&rows(&state, archive), 0x1010));
    settle(&mut state);
    let doc = (state.active_document)
        .filter(|&d| d != archive)
        .expect("the body opens");
    let path = state.document(doc).and_then(|d| d.path.clone());
    assert!(crate::state::rpf9_scan::from_gta_vi(
        &state.gta6.rpf9,
        path.as_deref()
    ));
    let refused = state.document_conversion_to(doc).unwrap_err();
    assert!(refused.contains("neither GTA V edition"), "{refused}");
    assert!(!crate::state::rpf9_scan::from_gta_vi(
        &state.gta6.rpf9,
        Some(Path::new("loose.ytd"))
    ));
}
