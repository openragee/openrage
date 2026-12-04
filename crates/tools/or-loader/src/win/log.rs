//! Loader log (`oml.log`), machine-readable status report (`oml-report.json`), and game-folder
//! discovery (`OPENRAGE_GAME_DIR`, `VICTORY_GAME_DIR`, or the host process command line).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use crate::core::report::{LoaderReport, REPORT_FILE};

use super::SELF;

static SINK: Mutex<Option<File>> = Mutex::new(None);

/// Resolve the active build's root folder from environment variables or process arguments.
pub(crate) fn game_dir() -> Option<PathBuf> {
    for var in ["OPENRAGE_GAME_DIR", "VICTORY_GAME_DIR"] {
        if let Some(dir) = std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
        {
            return Some(dir);
        }
    }
    let own = std::env::current_exe().ok()?;
    let mut args = std::env::args_os();
    let _ = args.next();
    for arg in args {
        let path = PathBuf::from(&arg);
        if path.is_file()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            && std::fs::canonicalize(&path).ok() != std::fs::canonicalize(&own).ok()
        {
            return path.parent().map(Path::to_path_buf);
        }
    }
    None
}

/// Directory where `oml.log` and `oml-report.json` are written: the build folder, else beside the DLL.
pub(crate) fn log_dir() -> Option<PathBuf> {
    if let Some(dir) = game_dir() {
        return Some(dir);
    }
    own_folder()
}

/// Folder containing this loaded DLL module.
fn own_folder() -> Option<PathBuf> {
    let module = SELF.load(Ordering::Relaxed);
    if module.is_null() {
        return None;
    }
    let mut path = [0u16; 1024];
    let len = unsafe {
        windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW(
            module.cast(),
            path.as_mut_ptr(),
            1024,
        )
    };
    if len == 0 {
        return None;
    }
    let text = String::from_utf16_lossy(&path[..len as usize]);
    PathBuf::from(text).parent().map(Path::to_path_buf)
}

/// Append one line to `oml.log`; drops silently if no writable log path is available.
pub(crate) fn line(text: &str) {
    let mut sink = SINK.lock().unwrap_or_else(|e| e.into_inner());
    if sink.is_none() {
        let Some(dir) = log_dir() else {
            return;
        };
        match OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("oml.log"))
        {
            Ok(file) => *sink = Some(file),
            Err(_) => return,
        }
    }
    let mut line = text.to_owned();
    if !line.ends_with('\n') {
        line.push('\n');
    }
    if let Some(file) = sink.as_mut() {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

/// Atomically write `oml-report.json` beside `oml.log` so external launchers and managers can inspect state.
pub(crate) fn write_report(report: &LoaderReport) {
    let Some(dir) = log_dir() else {
        return;
    };
    let Ok(json) = serde_json::to_string_pretty(report) else {
        return;
    };
    let tmp = dir.join(format!("{REPORT_FILE}.tmp"));
    let dst = dir.join(REPORT_FILE);
    if std::fs::write(&tmp, json.as_bytes()).is_ok() {
        let _ = std::fs::rename(&tmp, &dst).or_else(|_| std::fs::write(&dst, json.as_bytes()));
    }
}
