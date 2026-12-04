//! The scratch configuration a test process works in, and its removal when the process ends.

use crate::state::config_root;
use crate::state::tests::support::scratch::run_with_a_temporary_folder_of_its_own;

/// Set for the child of the next test that has to fail, as a failing test does.
const FAILS: &str = "OPENRAGE_TEST_SCRATCH_FAILS";

/// The test the next one starts a process for: any test that reads the configuration root makes the scratch.
#[test]
fn the_scratch_configuration_is_a_folder_of_the_temporary_folder() {
    let root = config_root().expect("the scratch configuration");
    assert!(
        root.is_dir() && root.starts_with(std::env::temp_dir()),
        "{} is not a folder under {}",
        root.display(),
        std::env::temp_dir().display()
    );
    assert!(
        std::env::var_os(FAILS).is_none(),
        "failing on purpose, with the scratch made"
    );
    #[cfg(windows)]
    if std::env::var_os(LOADING).is_some() {
        keep_the_loader_busy();
    }
}

/// Set for the child whose worker is loading libraries as the process ends.
#[cfg(windows)]
const LOADING: &str = "OPENRAGE_TEST_SCRATCH_LOADING";

/// A worker that is in the loader whenever the process ends, as a game-discovery thread can be.
#[cfg(windows)]
fn keep_the_loader_busy() {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    std::thread::spawn(|| {
        let name: Vec<u16> = "version.dll\0".encode_utf16().collect();
        loop {
            // SAFETY: `name` is NUL-terminated, and the module is released at once.
            unsafe {
                let module = LoadLibraryW(name.as_ptr());
                if !module.is_null() {
                    FreeLibrary(module);
                }
            }
        }
    });
    std::thread::sleep(std::time::Duration::from_millis(50));
}

/// ⚠ A static is never dropped, and nextest starts a process per test, so each test left a folder in
/// the owner's `%TEMP%`. The second test builds a wasm guest, which once went to a folder of its own there.
#[test]
fn a_test_process_leaves_no_folder_in_the_temporary_folder_when_it_ends() {
    let module = module_path!().split_once("::").map_or("", |(_, rest)| rest);
    let tests = [
        format!("{module}::the_scratch_configuration_is_a_folder_of_the_temporary_folder"),
        "state::tests::a_plugin_asks_before_it_runs::the_sample_guest_shows_what_it_declared_before_it_runs"
            .to_string(),
    ];
    let (ran, left) = run_with_a_temporary_folder_of_its_own(&tests, &[]);
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("2 passed"),
        "the process did not run its two tests: {said}"
    );
    assert!(
        left.is_empty(),
        "the process left {left:?} in its temporary folder"
    );
}

/// ⚠ A process whose worker holds the loader's lock as it ends never gets its `DLL_PROCESS_DETACH`, so
/// the removal that waits for it is skipped: this was the folder a test left in one of about 1,500.
#[cfg(windows)]
#[test]
fn a_test_process_that_ends_while_a_worker_loads_libraries_leaves_no_folder_in_the_temporary_folder(
) {
    let module = module_path!().split_once("::").map_or("", |(_, rest)| rest);
    let tests = [format!(
        "{module}::the_scratch_configuration_is_a_folder_of_the_temporary_folder"
    )];
    for run in 0..8 {
        let (ran, left) = run_with_a_temporary_folder_of_its_own(&tests, &[(LOADING, "1")]);
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && said.contains("1 passed"),
            "run {run} did not run its test: {said}"
        );
        assert!(
            left.is_empty(),
            "run {run} left {left:?} in its temporary folder"
        );
    }
}
