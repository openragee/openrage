//! Build-independent PE32+ IAT and DirectStorage COM hooks serving `mods/<mod>/files/<relpath>`
//! (such as `.ttpf` texture packs, `.bk2` movies, loose disk assets, and patched `.rpf` copies)
//! without modifying pristine game files.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::core::path_rewrite::{parse_game_file_path, rewrite_with_root};
use crate::core::report::HookStatus;
use crate::core::vfs::VfsIndex;

use super::{active_vfs, log, mem};

/// Measured global `g_dstorageFactory` pointer RVA on GTA VI Xbox Series 1.0.2.1.
const DSTORAGE_FACTORY_GLOBAL_RVA: usize = 0x78F5E78;
/// COM vtable byte offset of `IDStorageFactory::OpenFile` (`IUnknown` 3 + `OpenFile` at index 4).
const IDSTORAGE_FACTORY_OPEN_FILE_SLOT: usize = 0x20;
/// Maximum UTF-16 code units scanned from a Win32/DirectStorage file path pointer.
const MAX_WIDE_PATH_UNITS: usize = 1024;

/// Win32 `CreateFileW` disposition for opening an existing file.
const OPEN_EXISTING: u32 = 3;
/// Access bits that request mutating or deleting a file (never redirected into `mods/`).
const WRITE_OR_DELETE_ACCESS: u32 = 0x4000_0000 // GENERIC_WRITE
    | 0x0002 // FILE_WRITE_DATA
    | 0x0004 // FILE_APPEND_DATA
    | 0x0010 // FILE_WRITE_EA
    | 0x0100 // FILE_WRITE_ATTRIBUTES
    | 0x0001_0000; // DELETE

/// Win32 sentinel returned by `CreateFileW` on failure (`INVALID_HANDLE_VALUE`).
const INVALID_HANDLE_VALUE: isize = -1;

type CreateFileWFn = unsafe extern "system" fn(
    *const u16,
    u32,
    u32,
    *const c_void,
    u32,
    u32,
    *mut c_void,
) -> *mut c_void;
type GetFileAttributesWFn = unsafe extern "system" fn(*const u16) -> u32;
type GetFileAttributesExWFn = unsafe extern "system" fn(*const u16, i32, *mut c_void) -> i32;
type DStorageGetFactoryFn = unsafe extern "system" fn(*const c_void, *mut *mut c_void) -> i32;
type DStorageOpenFileFn =
    unsafe extern "system" fn(*mut c_void, *const u16, *const c_void, *mut *mut c_void) -> i32;

static ORIGINAL_CREATE_FILE_W: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GET_FILE_ATTRS_W: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GET_FILE_ATTRS_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_DSTORAGE_GET_FACTORY: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_DSTORAGE_OPEN_FILE: AtomicUsize = AtomicUsize::new(0);

/// Install build-independent Win32 file IAT hooks and DirectStorage `OpenFile` hook on `base`.
pub(crate) fn install(base: usize, measured: bool) -> Vec<HookStatus> {
    vec![
        install_win32_file_iat(base),
        install_dstorage_hook(base, measured),
    ]
}

fn is_file_api_dll(dll: &str) -> bool {
    let lower = dll.to_ascii_lowercase();
    lower.starts_with("api-ms-win-core-file-") || lower == "kernel32.dll"
}

fn is_dstorage_dll(dll: &str) -> bool {
    dll.eq_ignore_ascii_case("xcrdapi.dll") || dll.eq_ignore_ascii_case("dstorage.dll")
}

fn patch_iat_entry<F>(
    base: usize,
    dll_matches: F,
    func_name: &str,
    replacement: usize,
    keep: &AtomicUsize,
) -> Result<(usize, String), String>
where
    F: Fn(&str) -> bool,
{
    let (slot, dll) = mem::find_iat_slot(base, dll_matches, func_name)
        .ok_or_else(|| format!("IAT entry {func_name} not found"))?;
    let current = mem::read_usize(slot)
        .ok_or_else(|| format!("IAT slot {func_name} at {slot:#x} is unreadable"))?;
    if current == 0 {
        return Err(format!("IAT slot {func_name} is zero"));
    }
    keep.store(current, Ordering::Release);
    unsafe { mem::patch_pointer(slot, replacement) }?;
    Ok((slot.wrapping_sub(base), dll))
}

fn install_win32_file_iat(base: usize) -> HookStatus {
    let mut hooked = Vec::new();
    let mut errors = Vec::new();

    match patch_iat_entry(
        base,
        is_file_api_dll,
        "CreateFileW",
        our_create_file_w as *const () as usize,
        &ORIGINAL_CREATE_FILE_W,
    ) {
        Ok((rva, dll)) => hooked.push(format!("CreateFileW ({dll} +{rva:#x})")),
        Err(why) => errors.push(why),
    }
    match patch_iat_entry(
        base,
        is_file_api_dll,
        "GetFileAttributesW",
        our_get_file_attributes_w as *const () as usize,
        &ORIGINAL_GET_FILE_ATTRS_W,
    ) {
        Ok((rva, _)) => hooked.push(format!("GetFileAttributesW (+{rva:#x})")),
        Err(why) => errors.push(why),
    }
    match patch_iat_entry(
        base,
        is_file_api_dll,
        "GetFileAttributesExW",
        our_get_file_attributes_ex_w as *const () as usize,
        &ORIGINAL_GET_FILE_ATTRS_EX_W,
    ) {
        Ok((rva, _)) => hooked.push(format!("GetFileAttributesExW (+{rva:#x})")),
        Err(why) => errors.push(why),
    }

    if !hooked.is_empty() {
        let detail = hooked.join(", ");
        log::line(&format!(
            "oml: Win32 file IAT patched: {detail}; serving mods/*/files/"
        ));
        HookStatus {
            name: "win32_files_iat".to_owned(),
            active: true,
            detail,
        }
    } else {
        let detail = errors.join("; ");
        log::line(&format!("oml: Win32 file IAT skipped: {detail}"));
        HookStatus {
            name: "win32_files_iat".to_owned(),
            active: false,
            detail,
        }
    }
}

fn install_dstorage_hook(base: usize, measured: bool) -> HookStatus {
    let iat_result = patch_iat_entry(
        base,
        is_dstorage_dll,
        "DStorageGetFactory",
        our_dstorage_get_factory as *const () as usize,
        &ORIGINAL_DSTORAGE_GET_FACTORY,
    );

    // If the game already initialized DirectStorage before our thread attached, hook the live factory.
    let mut live_hooked = false;
    if measured {
        if let Some(factory) = mem::read_usize(base.wrapping_add(DSTORAGE_FACTORY_GLOBAL_RVA)) {
            if factory != 0 {
                live_hooked = hook_dstorage_factory(factory as *mut c_void);
            }
        }
    }

    match iat_result {
        Ok((rva, dll)) => {
            let extra = if live_hooked {
                ", live factory OpenFile (+0x20) patched"
            } else {
                ", OpenFile (+0x20) armed on factory creation"
            };
            let detail = format!("DStorageGetFactory ({dll} +{rva:#x}){extra}");
            log::line(&format!("oml: DirectStorage hook active: {detail}"));
            HookStatus {
                name: "dstorage_files".to_owned(),
                active: true,
                detail,
            }
        }
        Err(_) if live_hooked => {
            let detail = "live IDStorageFactory::OpenFile (+0x20) patched".to_owned();
            log::line(&format!("oml: DirectStorage hook active: {detail}"));
            HookStatus {
                name: "dstorage_files".to_owned(),
                active: true,
                detail,
            }
        }
        Err(why) => {
            log::line(&format!("oml: DirectStorage hook skipped: {why}"));
            HookStatus {
                name: "dstorage_files".to_owned(),
                active: false,
                detail: why,
            }
        }
    }
}

/// Patch `IDStorageFactory::OpenFile` (COM vtable slot `+0x20`) once on a live factory pointer.
fn hook_dstorage_factory(factory: *mut c_void) -> bool {
    if factory.is_null() {
        return false;
    }
    let Some(vtable) = mem::read_usize(factory as usize) else {
        return false;
    };
    if vtable == 0 {
        return false;
    }
    let slot = vtable.wrapping_add(IDSTORAGE_FACTORY_OPEN_FILE_SLOT);
    let Some(current) = mem::read_usize(slot) else {
        return false;
    };
    let ours = our_dstorage_open_file as *const () as usize;
    if current == 0 || current == ours {
        return current == ours;
    }
    if ORIGINAL_DSTORAGE_OPEN_FILE
        .compare_exchange(0, current, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        // Another thread already captured the original pointer; ensure this vtable uses our hook.
        return unsafe { mem::patch_pointer(slot, ours) }.is_ok();
    }
    match unsafe { mem::patch_pointer(slot, ours) } {
        Ok(_) => {
            log::line(&format!(
                "oml: IDStorageFactory::OpenFile hooked at vtable {vtable:#x}+0x20"
            ));
            true
        }
        Err(why) => {
            ORIGINAL_DSTORAGE_OPEN_FILE.store(0, Ordering::Release);
            log::line(&format!(
                "oml: could not patch IDStorageFactory::OpenFile: {why}"
            ));
            false
        }
    }
}

/// Whether a `CreateFileW` open request is purely read-only on an existing file.
fn should_redirect_create_file(desired_access: u32, creation_disposition: u32) -> bool {
    (desired_access & WRITE_OR_DELETE_ACCESS) == 0 && creation_disposition == OPEN_EXISTING
}

/// Decode a NUL-terminated UTF-16 path pointer into a UTF-8 `String` up to `MAX_WIDE_PATH_UNITS`.
fn decode_wide_path(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    while len < MAX_WIDE_PATH_UNITS {
        let unit = unsafe { ptr.add(len).read() };
        if unit == 0 {
            let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
            return String::from_utf16(slice).ok();
        }
        len += 1;
    }
    None
}

/// Resolve a Win32/DirectStorage wide path against `vfs.files`, returning `(wide_target, rel, mod_id)`.
fn redirect_wide_path(path: *const u16, vfs: &VfsIndex) -> Option<(Vec<u16>, String, String)> {
    if !vfs.has_disk_files() {
        return None;
    }
    let raw = decode_wide_path(path)?;
    let parsed = parse_game_file_path(&raw, &vfs.game_dir)?;
    let target = vfs.resolve_disk_file(&parsed.relative)?;
    let rewritten = rewrite_with_root(&parsed, &target.game_rel_path);
    let wide: Vec<u16> = rewritten.encode_utf16().chain([0]).collect();
    Some((wide, parsed.relative, target.mod_id.clone()))
}

unsafe extern "system" fn our_create_file_w(
    lp_file_name: *const u16,
    dw_desired_access: u32,
    dw_share_mode: u32,
    lp_security_attributes: *const c_void,
    dw_creation_disposition: u32,
    dw_flags_and_attributes: u32,
    h_template_file: *mut c_void,
) -> *mut c_void {
    let original = ORIGINAL_CREATE_FILE_W.load(Ordering::Acquire);
    let original: CreateFileWFn = unsafe { std::mem::transmute(original) };
    if should_redirect_create_file(dw_desired_access, dw_creation_disposition) {
        if let Some(vfs) = active_vfs() {
            if let Some((wide, rel, mod_id)) = redirect_wide_path(lp_file_name, &vfs) {
                let handle = unsafe {
                    original(
                        wide.as_ptr(),
                        dw_desired_access,
                        dw_share_mode,
                        lp_security_attributes,
                        dw_creation_disposition,
                        dw_flags_and_attributes,
                        h_template_file,
                    )
                };
                if handle as isize != INVALID_HANDLE_VALUE {
                    log::line(&format!("SERVE_FILE {rel} (mod={mod_id})"));
                    return handle;
                }
                log::line(&format!(
                    "oml: redirected CreateFileW failed for {rel} (mod={mod_id}); falling back to game file"
                ));
            }
        }
    }
    unsafe {
        original(
            lp_file_name,
            dw_desired_access,
            dw_share_mode,
            lp_security_attributes,
            dw_creation_disposition,
            dw_flags_and_attributes,
            h_template_file,
        )
    }
}

unsafe extern "system" fn our_get_file_attributes_w(lp_file_name: *const u16) -> u32 {
    let original = ORIGINAL_GET_FILE_ATTRS_W.load(Ordering::Acquire);
    let original: GetFileAttributesWFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((wide, _, _)) = redirect_wide_path(lp_file_name, &vfs) {
            let attrs = unsafe { original(wide.as_ptr()) };
            if attrs != u32::MAX {
                return attrs;
            }
        }
    }
    unsafe { original(lp_file_name) }
}

unsafe extern "system" fn our_get_file_attributes_ex_w(
    lp_file_name: *const u16,
    f_info_level_id: i32,
    lp_file_information: *mut c_void,
) -> i32 {
    let original = ORIGINAL_GET_FILE_ATTRS_EX_W.load(Ordering::Acquire);
    let original: GetFileAttributesExWFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((wide, _, _)) = redirect_wide_path(lp_file_name, &vfs) {
            let ok = unsafe { original(wide.as_ptr(), f_info_level_id, lp_file_information) };
            if ok != 0 {
                return ok;
            }
        }
    }
    unsafe { original(lp_file_name, f_info_level_id, lp_file_information) }
}

unsafe extern "system" fn our_dstorage_get_factory(
    riid: *const c_void,
    ppv: *mut *mut c_void,
) -> i32 {
    let original = ORIGINAL_DSTORAGE_GET_FACTORY.load(Ordering::Acquire);
    let original: DStorageGetFactoryFn = unsafe { std::mem::transmute(original) };
    let hr = unsafe { original(riid, ppv) };
    if hr >= 0 && !ppv.is_null() {
        let factory = unsafe { *ppv };
        hook_dstorage_factory(factory);
    }
    hr
}

unsafe extern "system" fn our_dstorage_open_file(
    this: *mut c_void,
    path: *const u16,
    riid: *const c_void,
    ppv: *mut *mut c_void,
) -> i32 {
    let original = ORIGINAL_DSTORAGE_OPEN_FILE.load(Ordering::Acquire);
    let original: DStorageOpenFileFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((wide, rel, mod_id)) = redirect_wide_path(path, &vfs) {
            let hr = unsafe { original(this, wide.as_ptr(), riid, ppv) };
            if hr >= 0 {
                log::line(&format!("SERVE_DS {rel} (mod={mod_id})"));
                return hr;
            }
            log::line(&format!(
                "oml: redirected DirectStorage OpenFile failed for {rel} (mod={mod_id}, hr={hr:#x}); falling back"
            ));
        }
    }
    unsafe { original(this, path, riid, ppv) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::manifest::TargetContext;

    #[test]
    fn redirects_xbox_virtual_drive_and_host_paths_for_files_layer() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let game = scratch.path();
        let target = game.join("mods/dualsense/files/data/ttdb/ui/platform.ttpf");
        std::fs::create_dir_all(target.parent().expect("parent")).expect("dir");
        std::fs::write(&target, b"TTPF").expect("write");

        let vfs = VfsIndex::build(game, &TargetContext::gta6_xbox());

        let xbox_wide: Vec<u16> = r"G:\.\data\ttdb\ui\platform.ttpf"
            .encode_utf16()
            .chain([0])
            .collect();
        let (redir, rel, mod_id) =
            redirect_wide_path(xbox_wide.as_ptr(), &vfs).expect("G: path redirected");
        assert_eq!(rel, "data/ttdb/ui/platform.ttpf");
        assert_eq!(mod_id, "dualsense");
        let redir_str = String::from_utf16(&redir[..redir.len() - 1]).expect("utf16");
        assert_eq!(
            redir_str,
            r"G:\mods\dualsense\files\data\ttdb\ui\platform.ttpf"
        );

        let mods_self: Vec<u16> = r"G:\mods\dualsense\files\data\ttdb\ui\platform.ttpf"
            .encode_utf16()
            .chain([0])
            .collect();
        assert!(redirect_wide_path(mods_self.as_ptr(), &vfs).is_none());

        let unmodded: Vec<u16> = r"G:\.\data\ttdb\ui\other.ttpf"
            .encode_utf16()
            .chain([0])
            .collect();
        assert!(redirect_wide_path(unmodded.as_ptr(), &vfs).is_none());
    }

    #[test]
    fn create_file_redirection_refuses_write_and_creation_modes() {
        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const CREATE_ALWAYS: u32 = 2;

        assert!(should_redirect_create_file(GENERIC_READ, OPEN_EXISTING));
        assert!(should_redirect_create_file(0x0001, OPEN_EXISTING));
        assert!(!should_redirect_create_file(
            GENERIC_READ | GENERIC_WRITE,
            OPEN_EXISTING
        ));
        assert!(!should_redirect_create_file(GENERIC_READ, CREATE_ALWAYS));
        assert!(!should_redirect_create_file(0x0001_0000, OPEN_EXISTING));
    }
}
