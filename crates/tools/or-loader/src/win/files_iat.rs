//! PE32+ IAT and DirectStorage COM hooks serving `mods/<mod>/files/<relpath>` (such as `.ttpf`
//! texture packs, `.bk2` movies, loose disk assets, and patched `.rpf` copies) without modifying
//! pristine game files.

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::core::path_rewrite::{parse_game_file_path, rewrite_with_root};
use crate::core::report::HookStatus;
use crate::core::vfs::VfsIndex;

use super::{active_vfs, log, mem};

/// Measured IAT RVAs on GTA VI Xbox Series 1.0.2.1 (`game_scarlett_master.exe`), used as fallback
/// when an Xbox GDK host strips or rewrites the mapped PE import directory at load time.
const CREATE_FILE_W_IAT_RVA: usize = 0x6793900;
const GET_FILE_ATTRS_A_IAT_RVA: usize = 0x6793940;
const GET_FILE_ATTRS_EX_W_IAT_RVA: usize = 0x6793948;
const GET_FILE_ATTRS_W_IAT_RVA: usize = 0x6793950;
const DSTORAGE_GET_FACTORY_IAT_RVA: usize = 0x6793FB8;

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
type GetFileAttributesAFn = unsafe extern "system" fn(*const c_char) -> u32;
type DStorageGetFactoryFn = unsafe extern "system" fn(*const c_void, *mut *mut c_void) -> i32;
type DStorageOpenFileFn =
    unsafe extern "system" fn(*mut c_void, *const u16, *const c_void, *mut *mut c_void) -> i32;

static ORIGINAL_CREATE_FILE_W: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GET_FILE_ATTRS_W: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GET_FILE_ATTRS_EX_W: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GET_FILE_ATTRS_A: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_DSTORAGE_GET_FACTORY: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_DSTORAGE_OPEN_FILE: AtomicUsize = AtomicUsize::new(0);

/// Install Win32 file IAT hooks and DirectStorage `OpenFile` hook on `base`.
pub(crate) fn install(base: usize, measured: bool) -> Vec<HookStatus> {
    vec![
        install_win32_file_iat(base, measured),
        install_dstorage_hook(base, measured),
    ]
}

/// Locate an IAT slot by import name (matching any DLL so host-rewritten DLL names still resolve),
/// falling back to `measured_rva` when `measured` is true and the host stripped the PE import table.
fn patch_iat_entry(
    base: usize,
    func_name: &str,
    measured: bool,
    measured_rva: usize,
    replacement: usize,
    keep: &AtomicUsize,
) -> Result<(usize, String), String> {
    let (slot, source) = if let Some((slot, dll)) = mem::find_iat_slot(base, |_| true, func_name) {
        (slot, dll)
    } else if measured {
        (
            base.wrapping_add(measured_rva),
            "measured IAT slot".to_owned(),
        )
    } else {
        return Err(format!("IAT entry {func_name} not found"));
    };

    let current = mem::read_usize(slot)
        .ok_or_else(|| format!("IAT slot {func_name} at {slot:#x} is unreadable"))?;
    if current == 0 {
        return Err(format!("IAT slot {func_name} is zero"));
    }
    if current == replacement {
        return Ok((slot.wrapping_sub(base), source));
    }
    keep.store(current, Ordering::Release);
    // SAFETY: slot is the import entry find_iat_slot found by name, or the measured RVA used only
    // when measured; read_usize proved it committed and nonzero, and the original is stored above
    // before the switch. Nothing checks which function the slot holds.
    unsafe { mem::patch_pointer(slot, replacement) }?;
    Ok((slot.wrapping_sub(base), source))
}

fn install_win32_file_iat(base: usize, measured: bool) -> HookStatus {
    let mut hooked = Vec::new();
    let mut errors = Vec::new();

    match patch_iat_entry(
        base,
        "CreateFileW",
        measured,
        CREATE_FILE_W_IAT_RVA,
        our_create_file_w as *const () as usize,
        &ORIGINAL_CREATE_FILE_W,
    ) {
        Ok((rva, src)) => hooked.push(format!("CreateFileW ({src} +{rva:#x})")),
        Err(why) => errors.push(why),
    }
    match patch_iat_entry(
        base,
        "GetFileAttributesW",
        measured,
        GET_FILE_ATTRS_W_IAT_RVA,
        our_get_file_attributes_w as *const () as usize,
        &ORIGINAL_GET_FILE_ATTRS_W,
    ) {
        Ok((rva, _)) => hooked.push(format!("GetFileAttributesW (+{rva:#x})")),
        Err(why) => errors.push(why),
    }
    match patch_iat_entry(
        base,
        "GetFileAttributesExW",
        measured,
        GET_FILE_ATTRS_EX_W_IAT_RVA,
        our_get_file_attributes_ex_w as *const () as usize,
        &ORIGINAL_GET_FILE_ATTRS_EX_W,
    ) {
        Ok((rva, _)) => hooked.push(format!("GetFileAttributesExW (+{rva:#x})")),
        Err(why) => errors.push(why),
    }
    match patch_iat_entry(
        base,
        "GetFileAttributesA",
        measured,
        GET_FILE_ATTRS_A_IAT_RVA,
        our_get_file_attributes_a as *const () as usize,
        &ORIGINAL_GET_FILE_ATTRS_A,
    ) {
        Ok((rva, _)) => hooked.push(format!("GetFileAttributesA (+{rva:#x})")),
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
    // Patch the IAT first, then check the live global factory pointer to close any startup race.
    let iat_result = patch_iat_entry(
        base,
        "DStorageGetFactory",
        measured,
        DSTORAGE_GET_FACTORY_IAT_RVA,
        our_dstorage_get_factory as *const () as usize,
        &ORIGINAL_DSTORAGE_GET_FACTORY,
    );

    let mut live_hooked = false;
    if measured {
        if let Some(factory) = mem::read_usize(base.wrapping_add(DSTORAGE_FACTORY_GLOBAL_RVA)) {
            if factory != 0 {
                live_hooked = hook_dstorage_factory(factory as *mut c_void);
            }
        }
    }

    match iat_result {
        Ok((rva, src)) => {
            let extra = if live_hooked {
                ", live factory OpenFile (+0x20) patched"
            } else {
                ", OpenFile (+0x20) armed on factory creation"
            };
            let detail = format!("DStorageGetFactory ({src} +{rva:#x}){extra}");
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
        // SAFETY: slot is OpenFile (+0x20) of a vtable just read nonzero and holds a nonzero entry.
        // Trap: the CAS failed, so an original from an earlier factory is already stored and
        // nothing compares current with it; this assumes every factory shares one OpenFile.
        return unsafe { mem::patch_pointer(slot, ours) }.is_ok();
    }
    // SAFETY: slot is OpenFile (+0x20) of a vtable just read nonzero, holding a nonzero entry, and
    // the CAS above stored that entry as the original first.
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
        // SAFETY: ptr is non-null and every caller passes a NUL-terminated buffer (a hooked API's
        // path argument, or a test's own Vec); the loop stops at the first NUL and at
        // MAX_WIDE_PATH_UNITS, so no read passes either.
        let unit = unsafe { ptr.add(len).read() };
        if unit == 0 {
            // SAFETY: the len units before the NUL were just read one by one from ptr.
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
    if let Some(parsed) = parse_game_file_path(&raw, &vfs.game_dir) {
        if let Some(target) = vfs.resolve_disk_file(&parsed.relative) {
            let rewritten = rewrite_with_root(&parsed, &target.game_rel_path);
            let wide: Vec<u16> = rewritten.encode_utf16().chain([0]).collect();
            return Some((wide, parsed.relative, target.mod_id.clone()));
        }
    }
    None
}

fn redirect_ansi_path(path: *const c_char, vfs: &VfsIndex) -> Option<CString> {
    if !vfs.has_disk_files() || path.is_null() {
        return None;
    }
    // SAFETY: path is non-null and every caller passes a NUL-terminated buffer (a hooked API's path
    // argument, or a test's own Vec); CStr reads up to the first NUL.
    let raw = unsafe { CStr::from_ptr(path) }.to_str().ok()?;
    let parsed = parse_game_file_path(raw, &vfs.game_dir)?;
    let target = vfs.resolve_disk_file(&parsed.relative)?;
    let rewritten = rewrite_with_root(&parsed, &target.game_rel_path);
    CString::new(rewritten).ok()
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
    // SAFETY: the static holds the nonzero original, stored before this hook was reachable, from
    // the slot named for CreateFileW; nothing checks that slot's function, so a measured-RVA slot
    // is trusted to hold CreateFileW.
    let original: CreateFileWFn = unsafe { std::mem::transmute(original) };
    if should_redirect_create_file(dw_desired_access, dw_creation_disposition) {
        if let Some(vfs) = active_vfs() {
            if let Some((wide, rel, mod_id)) = redirect_wide_path(lp_file_name, &vfs) {
                // SAFETY: wide is a NUL-terminated buffer this frame owns; the other arguments are
                // the caller's, forwarded.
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
            } else if vfs.has_disk_files() {
                if let Some(raw) = decode_wide_path(lp_file_name) {
                    if raw.to_ascii_lowercase().ends_with(".ttpf") {
                        log::line(&format!("file_open {raw}"));
                    }
                }
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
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
    // SAFETY: the static holds the nonzero original, stored before this hook was reachable, from
    // the slot named for GetFileAttributesW; nothing checks that slot's function, so a measured-RVA
    // slot is trusted to hold GetFileAttributesW.
    let original: GetFileAttributesWFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((wide, _, _)) = redirect_wide_path(lp_file_name, &vfs) {
            // SAFETY: wide is a NUL-terminated buffer this frame owns; the other arguments are the
            // caller's, forwarded.
            let attrs = unsafe { original(wide.as_ptr()) };
            if attrs != u32::MAX {
                return attrs;
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(lp_file_name) }
}

unsafe extern "system" fn our_get_file_attributes_ex_w(
    lp_file_name: *const u16,
    f_info_level_id: i32,
    lp_file_information: *mut c_void,
) -> i32 {
    let original = ORIGINAL_GET_FILE_ATTRS_EX_W.load(Ordering::Acquire);
    // SAFETY: the static holds the nonzero original, stored before this hook was reachable, from
    // the slot named for GetFileAttributesExW; nothing checks that slot's function, so a
    // measured-RVA slot is trusted to hold GetFileAttributesExW.
    let original: GetFileAttributesExWFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((wide, _, _)) = redirect_wide_path(lp_file_name, &vfs) {
            // SAFETY: wide is a NUL-terminated buffer this frame owns; the other arguments are the
            // caller's, forwarded.
            let ok = unsafe { original(wide.as_ptr(), f_info_level_id, lp_file_information) };
            if ok != 0 {
                return ok;
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(lp_file_name, f_info_level_id, lp_file_information) }
}

unsafe extern "system" fn our_get_file_attributes_a(lp_file_name: *const c_char) -> u32 {
    let original = ORIGINAL_GET_FILE_ATTRS_A.load(Ordering::Acquire);
    // SAFETY: the static holds the nonzero original, stored before this hook was reachable, from
    // the slot named for GetFileAttributesA; nothing checks that slot's function, so a measured-RVA
    // slot is trusted to hold GetFileAttributesA.
    let original: GetFileAttributesAFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some(redir) = redirect_ansi_path(lp_file_name, &vfs) {
            // SAFETY: redir is a NUL-terminated CString this frame owns.
            let attrs = unsafe { original(redir.as_ptr()) };
            if attrs != u32::MAX {
                return attrs;
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(lp_file_name) }
}

unsafe extern "system" fn our_dstorage_get_factory(
    riid: *const c_void,
    ppv: *mut *mut c_void,
) -> i32 {
    let original = ORIGINAL_DSTORAGE_GET_FACTORY.load(Ordering::Acquire);
    // SAFETY: the static holds the nonzero original, stored before this hook was reachable, from
    // the slot named for DStorageGetFactory; nothing checks that slot's function, so a measured-RVA
    // slot is trusted to hold DStorageGetFactory.
    let original: DStorageGetFactoryFn = unsafe { std::mem::transmute(original) };
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    let hr = unsafe { original(riid, ppv) };
    if hr >= 0 && !ppv.is_null() {
        // SAFETY: *ppv is read only after the original succeeded (hr >= 0) and ppv is non-null.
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
    // SAFETY: the static holds the nonzero OpenFile entry the CAS in hook_dstorage_factory stored
    // before it patched the slot that reaches this hook (with the shared-OpenFile trap noted
    // there).
    let original: DStorageOpenFileFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((wide, rel, mod_id)) = redirect_wide_path(path, &vfs) {
            // SAFETY: wide is a NUL-terminated buffer this frame owns; the other arguments are the
            // caller's, forwarded.
            let hr = unsafe { original(this, wide.as_ptr(), riid, ppv) };
            if hr >= 0 {
                log::line(&format!("SERVE_DS {rel} (mod={mod_id})"));
                return hr;
            }
            log::line(&format!(
                "oml: redirected DirectStorage OpenFile failed for {rel} (mod={mod_id}, hr={hr:#x}); falling back"
            ));
        } else if vfs.has_disk_files() {
            if let Some(raw) = decode_wide_path(path) {
                if raw.to_ascii_lowercase().ends_with(".ttpf") {
                    log::line(&format!("ds_open {raw}"));
                }
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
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

        let dev_wide: Vec<u16> = r"D:\data\ttdb\ui\platform.ttpf"
            .encode_utf16()
            .chain([0])
            .collect();
        let (dev_redir, _, _) =
            redirect_wide_path(dev_wide.as_ptr(), &vfs).expect("D: path redirected");
        let dev_str = String::from_utf16(&dev_redir[..dev_redir.len() - 1]).expect("utf16");
        assert_eq!(
            dev_str,
            r"D:\mods\dualsense\files\data\ttdb\ui\platform.ttpf"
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
