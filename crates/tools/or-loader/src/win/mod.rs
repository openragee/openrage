//! Windows runtime backend for `or-loader`: `winmm.dll` proxy export table, DLL entrypoint,
//! startup coordinator, and live VFS handle shared across all hooks.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::CreateThread;

use crate::core::manifest::TargetContext;
use crate::core::order::{origin_label, ModStatus};
use crate::core::report::{HookStatus, LoaderReport};
use crate::core::vfs::VfsIndex;

mod files_iat;
mod local_device;
mod log;
mod mem;
mod packfile;
mod rpf9_signature;
mod scaleform;

/// Polling cadence while waiting for the host to map the game image.
const POLL: Duration = Duration::from_millis(50);
/// Maximum wait passes before giving up (`2400 * 50 ms = 120 s`).
const MOST_TRIES: usize = 2400;

/// This DLL's module handle from `DllMain`, used as fallback location for `oml.log`.
pub(crate) static SELF: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Active immutable VFS overlay shared with every runtime hook.
static ACTIVE_VFS: RwLock<Option<Arc<VfsIndex>>> = RwLock::new(None);

include!(concat!(env!("OUT_DIR"), "/winmm_stubs.rs"));

/// Clone a handle to the active VFS index, if initialized.
pub(crate) fn active_vfs() -> Option<Arc<VfsIndex>> {
    ACTIVE_VFS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .cloned()
}

/// Load the host's real `System32\winmm.dll` and populate every proxy export slot.
fn bind_winmm() {
    let Some(windir) = std::env::var_os("windir") else {
        log::line("winmm: the host names no Windows folder; winmm calls will crash");
        return;
    };
    let mut path = PathBuf::from(windir);
    path.push("System32");
    path.push("winmm.dll");
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain([0])
        .collect();
    let loaded = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if loaded.is_null() {
        log::line("winmm: the host's own copy did not load; winmm calls will crash");
        return;
    }
    let mut filled = 0usize;
    let mut total = 0usize;
    for (name, slot) in table() {
        let Ok(name) = std::ffi::CString::new(name) else {
            continue;
        };
        total += 1;
        let address = unsafe { GetProcAddress(loaded, name.as_ptr().cast()) };
        if let Some(address) = address {
            unsafe { *slot = address as usize };
            filled += 1;
        }
    }
    log::line(&format!("oml: winmm bound, {filled} of {total} exports"));
}

/// Loader initialization thread: index `mods/`, locate the game image, install hooks, write report.
fn wait_and_patch() {
    log::line(&format!(
        "oml: OpenRage Mod Loader v{} started; waiting for the game image",
        env!("CARGO_PKG_VERSION")
    ));

    let game_dir = log::game_dir();
    if let Some(ref dir) = game_dir {
        log::line(&format!("oml: game folder is {}", dir.display()));
    } else {
        log::line(
            "oml: no game folder in OPENRAGE_GAME_DIR, VICTORY_GAME_DIR, or command line; mods inactive",
        );
    }

    let Some((base, vtable, how, measured)) = wait_for_game() else {
        log::line("oml: gave up waiting for the game image after 120 s");
        return;
    };

    let target = if measured {
        TargetContext::gta6_xbox()
    } else {
        TargetContext {
            title: "gta6".to_owned(),
            platform: "xbox-series".to_owned(),
            build: None,
        }
    };

    // Build and publish the VFS index BEFORE patching any hooks so callbacks never observe empty state.
    let vfs = game_dir.as_deref().map(|dir| {
        let index = Arc::new(VfsIndex::build(dir, &target));
        *ACTIVE_VFS.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&index));
        index
    });

    if let Some(ref vfs) = vfs {
        log_vfs_summary(vfs);
    }

    let mut hooks: Vec<HookStatus> = Vec::new();
    match packfile::install(base, vtable, how) {
        Ok(mut pf_hooks) => hooks.append(&mut pf_hooks),
        Err(why) => {
            log::line(&format!("oml: packfile hook failed: {why}"));
            hooks.push(HookStatus {
                name: "packfile_io".to_owned(),
                active: false,
                detail: why,
            });
        }
    }
    hooks.push(scaleform::install(base));
    hooks.push(rpf9_signature::install(base, measured));
    hooks.extend(local_device::install(base, measured));
    hooks.extend(files_iat::install(base, measured));

    if let Some(ref vfs) = vfs {
        let report = LoaderReport::from_index(vfs, target, hooks);
        log::write_report(&report);
        log::line("oml: wrote oml-report.json");
    }
}

fn wait_for_game() -> Option<(usize, usize, &'static str, bool)> {
    for _ in 0..MOST_TRIES {
        if let Some(found) = packfile::find_game() {
            return Some(found);
        }
        thread::sleep(POLL);
    }
    None
}

fn log_vfs_summary(vfs: &VfsIndex) {
    let (data, stream, files) = vfs.totals();
    let order_src = if vfs.used_load_order_file {
        "mods/load_order.json"
    } else {
        "alphabetical + manifest constraints"
    };
    log::line(&format!(
        "oml: {} active mod(s), {} inactive ({order_src}); indexed {data} data, {stream} stream, {files} files",
        vfs.active_count(),
        vfs.inactive_count()
    ));
    for (idx, m) in vfs.mods.iter().enumerate() {
        let counts = vfs.counts_by_mod.get(&m.id).copied().unwrap_or_default();
        let origin = VfsIndex::manifest_of(m)
            .map(|(_, o)| origin_label(o))
            .unwrap_or("invalid");
        let status = match m.status {
            ModStatus::Active => "active",
            ModStatus::StaticOnly => "static-only",
            ModStatus::Parked => "parked",
            ModStatus::Disabled => "disabled",
            ModStatus::SkippedTarget => "skipped-target",
            ModStatus::MissingDependency => "missing-dep",
            ModStatus::DeclaredConflict => "declared-conflict",
            ModStatus::InvalidManifest => "invalid-manifest",
        };
        log::line(&format!(
            "oml:   {:>2}. [{status}] {} ({origin}) data={} stream={} files={} patches={}",
            idx + 1,
            m.id,
            counts.data,
            counts.stream,
            counts.files,
            counts.archive_patches
        ));
        for note in &m.notes {
            log::line(&format!("oml:       note: {note}"));
        }
    }
    for conflict in &vfs.conflicts {
        log::line(&format!(
            "oml: conflict [{:?}] {}: {} wins over {}",
            conflict.layer,
            conflict.virtual_path,
            conflict.winner,
            conflict.overridden.join(", ")
        ));
    }
    for diag in &vfs.diagnostics {
        log::line(&format!("oml: diagnostic: {diag}"));
    }
}

unsafe extern "system" fn loader_thread(_: *mut c_void) -> u32 {
    wait_and_patch();
    0
}

/// DLL entrypoint: bind the real `winmm.dll` under the loader lock, then spawn the raw hook thread.
#[no_mangle]
extern "system" fn DllMain(instance: HINSTANCE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        SELF.store(instance, Ordering::Relaxed);
        bind_winmm();
        unsafe {
            CreateThread(
                std::ptr::null(),
                0,
                Some(loader_thread),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
            );
        }
    }
    1
}
