//! The loader's log: one line at a time, appended to `oml.log` in the build's folder (the
//! `VICTORY_GAME_DIR` the engine runs under), else beside the proxy itself.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use super::SELF;

static SINK: Mutex<Option<File>> = Mutex::new(None);

/// Where the log goes: the build's folder while the engine names one, else the proxy's own.
pub(crate) fn path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VICTORY_GAME_DIR") {
        let file = PathBuf::from(dir).join("oml.log");
        if file.parent().is_some_and(|p| p.is_dir()) {
            return Some(file);
        }
    }
    own_folder().map(|dir| dir.join("oml.log"))
}

/// The folder the proxy itself was loaded from: the module `DllMain` was handed, which
/// `GetModuleFileNameW` of the null module would not name.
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
    PathBuf::from(text).parent().map(|p| p.to_path_buf())
}

/// One line in the log, opened once and kept; a line is dropped, never a run, when the log
/// cannot be opened.
pub(crate) fn line(text: &str) {
    let mut sink = SINK.lock().unwrap_or_else(|e| e.into_inner());
    if sink.is_none() {
        let Some(path) = path() else {
            return;
        };
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => *sink = Some(file),
            Err(_) => return,
        }
    }
    let mut text = text.to_owned();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let _ = sink
        .as_mut()
        .expect("a sink was just made")
        .write_all(text.as_bytes());
    let _ = sink.as_mut().expect("a sink was just made").flush();
}
