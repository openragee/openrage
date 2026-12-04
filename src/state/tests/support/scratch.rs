//! The scratch configuration a test process works in, and its removal when the process ends.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::OnceLock;

static ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Where `config_root` is in a test build: one folder for the process, removed when it ends.
///
/// ⚠ Not a `TempDir` held in a static: a static is never dropped, so that left its folder behind.
pub(crate) fn root() -> Option<PathBuf> {
    ROOT.get_or_init(|| {
        let root = tempfile::Builder::new()
            .prefix("openrage-test-")
            .tempdir()
            .ok()?
            .keep();
        extern "C" {
            fn atexit(callback: extern "C" fn()) -> i32;
        }
        extern "C" fn remove_at_exit() {
            remove();
        }
        // SAFETY: `atexit` takes a plain function and runs it once, as the process exits.
        unsafe { atexit(remove_at_exit) };
        Some(root)
    })
    .clone()
}

fn remove() {
    if let Some(Some(root)) = ROOT.get() {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// ⚠ Windows' `std::process::exit` is `ExitProcess`, which skips the C runtime's `atexit` handlers, and
/// libtest calls it once a test has failed. The loader calls an executable's TLS callbacks with
/// `DLL_PROCESS_DETACH` however the process ends, as std's own thread-local destructors rely on, but
/// not when a worker dies holding the loader's lock, so a process that returns from `main` is cleaned
/// by `atexit`, which runs before `ExitProcess`.
#[cfg(windows)]
#[link_section = ".CRT$XLB"]
#[used]
static REMOVE_AT_EXIT: unsafe extern "system" fn(
    *mut core::ffi::c_void,
    u32,
    *mut core::ffi::c_void,
) = remove_at_detach;

#[cfg(windows)]
unsafe extern "system" fn remove_at_detach(
    _: *mut core::ffi::c_void,
    reason: u32,
    _: *mut core::ffi::c_void,
) {
    const DLL_PROCESS_DETACH: u32 = 0;
    if reason == DLL_PROCESS_DETACH {
        remove();
    }
}

/// `tests` run in a process of their own with a temporary folder of its own and `env` set, and what that folder holds after.
pub(crate) fn run_with_a_temporary_folder_of_its_own(
    tests: &[String],
    env: &[(&str, &str)],
) -> (Output, Vec<OsString>) {
    let temp = tempfile::tempdir().expect("a temporary folder for the process to use");
    let mut process = Command::new(std::env::current_exe().expect("this test binary"));
    process
        .arg("--exact")
        .args(tests)
        .env("TMP", temp.path())
        .env("TEMP", temp.path())
        .env("TMPDIR", temp.path())
        .envs(env.iter().copied());
    let ran = process.output().expect("the test binary starts");
    let left = std::fs::read_dir(temp.path())
        .expect("the temporary folder")
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    (ran, left)
}
