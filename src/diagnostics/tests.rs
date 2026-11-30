use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::crash::{self, CrashNotice};
use super::log_buffer::LogBuffer;
use crate::ui::panels::log::{LogView, Threshold};

/// The panic hook and the pending report are process-wide.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn view_of(buffer: &LogBuffer) -> LogView {
    let mut view = LogView::default();
    view.threshold = Threshold::Everything;
    view.refresh(buffer);
    view
}

fn lines(view: &LogView) -> Vec<String> {
    view.visible().iter().map(|r| r.line()).collect()
}

/// Runs `body` with the application's own subscriber as the thread default.
fn logged(body: impl FnOnce()) -> Arc<LogBuffer> {
    super::captured(body)
}

/// ⚠ Falsified by taking the buffer layer out of `super::subscriber`: every
/// assertion below then sees an empty panel.
#[test]
fn what_tracing_emits_reaches_the_log_panel() {
    let buffer = logged(|| {
        tracing::warn!(target: "or_title::dlc", "mount failed for {}", "update.rpf");
        tracing::info!(target: "or_io::gta5", "read 3 models");
        tracing::info!(target: "openrage::state", path = "a.ydr", "opened");
        tracing::debug!(target: "naga::front", "a validator's chatter");
    });
    let shown = lines(&view_of(&buffer));

    assert!(
        shown
            .iter()
            .any(|l| l.contains("WARN") && l.contains("mount failed for update.rpf")),
        "a warning from a workspace crate is missing: {shown:#?}"
    );
    assert!(
        shown.iter().any(|l| l.contains("or_io::gta5: read 3 models")),
        "the terminal filter admits only errors from `or_io`; the panel must take its info: {shown:#?}"
    );
    assert!(
        shown.iter().any(|l| l.contains("opened path=a.ydr")),
        "a structured field was dropped: {shown:#?}"
    );
    assert!(
        !shown.iter().any(|l| l.contains("chatter")),
        "debug from a third-party crate should stay out: {shown:#?}"
    );
    assert_eq!(shown.len(), 3);
}

/// ⚠ Falsified by counting every target: on a clean start the Vulkan loader's
/// own errors, logged through `wgpu_hal`, read as OpenRage's.
#[test]
fn another_crates_error_is_shown_but_not_counted() {
    let buffer = logged(|| {
        tracing::error!(target: "wgpu_hal::vulkan::instance", "GENERAL [Loader Message (0x0)]");
        tracing::warn!(target: "naga::valid", "a validator's warning");
        // What the `log` crate's bridge sends, as wgpu-hal's Vulkan loader lines arrive.
        tracing::error!(target: "log", "GENERAL [Loader Message (0x0)]");
    });
    assert_eq!(
        buffer.counts(),
        (0, 0),
        "the status bar counts OpenRage's own lines"
    );
    let shown = lines(&view_of(&buffer));
    assert!(
        shown
            .iter()
            .any(|l| l.contains("ERROR") && l.contains("wgpu_hal::vulkan::instance")),
        "the Log panel still shows it: {shown:#?}"
    );

    let buffer = logged(|| {
        tracing::error!(target: "openrage::state", "the save failed");
        tracing::warn!(target: "or_title::dlc", "mount failed");
    });
    assert_eq!(
        buffer.counts(),
        (1, 1),
        "(warnings, errors) of the app and an or_ crate"
    );
}

/// ⚠ Behaviour, not drawing: the window's Close is `dismiss`, and a report
/// dismissed must not come back on the next start.
#[test]
fn a_report_from_last_session_shows_once_and_close_retires_it() {
    let _serial = serial();
    let dir = crash::reports_dir().expect("the suite's scratch root");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let name = "crash-19700101-000000-1-0.txt";
    std::fs::write(dir.join(name), "OpenRage crash report\nPanic: earlier\n").expect("write");
    std::fs::write(dir.join("unread.txt"), name).expect("marker");

    crash::dismiss();
    std::fs::write(dir.join("unread.txt"), name).expect("marker again");
    crash::restore_unread();
    let shown: Option<CrashNotice> = crash::pending();
    let shown = shown.expect("an unread report surfaces on start");
    assert!(shown.from_last_session);
    assert!(shown.report.contains("Panic: earlier"));

    crash::dismiss();
    assert!(crash::pending().is_none());
    assert!(
        crash::load_unread(&dir).is_none(),
        "the next start would show it again"
    );
    assert!(
        dir.join(name).is_file(),
        "closing the window must not delete the report"
    );
}
