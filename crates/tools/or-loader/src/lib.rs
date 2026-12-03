//! The OpenRage mod loader: a winmm proxy dropped beside victory.exe. The engine loads it as
//! its winmm, the proxy binds the real one from System32 behind itself, and a thread waits for
//! the game image and patches the GTA VI packfile device's open-by-name slot so loose mods are
//! served from the build's `mods` folder — the game's own archives are never written.
//!
//! A console game cannot be hooked from outside its process, so riding in with the engine is the
//! load: victory loads the title's DLLs with the Windows loader, and the Windows loader finds a
//! `winmm.dll` in the engine's folder before System32's.

#![cfg(windows)]
#![allow(static_mut_refs)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH,
};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::CreateThread;

mod gfx;
mod hook;
mod log;

/// This proxy's own module, kept from `DllMain` so the log can name its folder.
static SELF: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

include!(concat!(env!("OUT_DIR"), "/winmm_stubs.rs"));

/// The real winmm of the host, loaded by full path so the loader does not find the proxy itself
/// again by name, with every stub's target filled from it.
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
        // GetProcAddress reads a NUL-terminated name; a Rust string literal is not one.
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

/// The loader's thread: wait for the game and patch its file-open slot.
unsafe extern "system" fn loader_thread(_: *mut c_void) -> u32 {
    hook::wait_and_patch();
    0
}

/// The proxy's entry. The real winmm is bound here, under the loader lock, because the engine
/// may call a winmm export the moment its import table resolves — a thread would be too late;
/// loading one System32 DLL this way is what every proxy DLL does. A raw thread is then started
/// for the hook, never a `std::thread`, whose handshake would wait on the lock this holds.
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
