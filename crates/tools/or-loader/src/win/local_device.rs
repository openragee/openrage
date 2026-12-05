//! RAGE `fiDeviceLocal` and `DirectStorageDevice` C++ vtable hooks serving
//! `mods/<mod>/files/<relpath>` (such as `.ttpf` texture packs, `.bk2` movies, and loose files).
//!
//! Because these hooks rewrite `.rdata` C++ vtable pointers rather than PE IAT entries, they stay
//! active even under Xbox GDK hosts that rewrite or rebind the game's PE import table after load.

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::core::path_rewrite::{parse_game_file_path, rewrite_with_root};
use crate::core::report::HookStatus;
use crate::core::vfs::VfsIndex;

use super::{active_vfs, log, mem};

/// Measured `DirectStorageDevice` vtable RVA on GTA VI Xbox Series 1.0.2.1.
const DS_VTABLE_RVA: usize = 0x62FDAA0;
/// Measured `fiDeviceLocal` vtable RVA on GTA VI Xbox Series 1.0.2.1.
const LOCAL_VTABLE_RVA: usize = 0x62FDAE0;

struct VtableSlot {
    vtable_rva: usize,
    offset: usize,
    fn_rva: usize,
    head: [u8; 16],
}

/// `DirectStorageDevice::Open(this, const char* name) -> *mut c_void` (`+0x08`).
const DS_OPEN: VtableSlot = VtableSlot {
    vtable_rva: DS_VTABLE_RVA,
    offset: 0x08,
    fn_rva: 0x28C8BE0,
    head: [
        0x56, 0x48, 0x81, 0xEC, 0x30, 0x02, 0x00, 0x00, 0x48, 0x8D, 0x74, 0x24, 0x30, 0x48, 0x89,
        0xF1,
    ],
};

/// `fiDeviceLocal::OpenEx(this, name, read_only, share, flags) -> usize` (`+0x08`).
const LOCAL_OPEN_EX: VtableSlot = VtableSlot {
    vtable_rva: LOCAL_VTABLE_RVA,
    offset: 0x08,
    fn_rva: 0x1B98040,
    head: [
        0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x40, 0x02, 0x00, 0x00, 0x8B, 0xAC,
        0x24,
    ],
};

/// `fiDeviceLocal::OpenBulk(this, name, out_offset) -> usize` (`+0x28`).
const LOCAL_OPEN_BULK: VtableSlot = VtableSlot {
    vtable_rva: LOCAL_VTABLE_RVA,
    offset: 0x28,
    fn_rva: 0x28C8220,
    head: [
        0x56, 0x57, 0x48, 0x81, 0xEC, 0x48, 0x02, 0x00, 0x00, 0x48, 0x8D, 0x7C, 0x24, 0x40, 0x4C,
        0x89,
    ],
};

/// `fiDeviceLocal::GetFileSize(this, name) -> u64` (`+0xF8`).
const LOCAL_GET_FILE_SIZE: VtableSlot = VtableSlot {
    vtable_rva: LOCAL_VTABLE_RVA,
    offset: 0xF8,
    fn_rva: 0x28C8530,
    head: [
        0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x50, 0x02, 0x00, 0x00, 0x48, 0x8D, 0x74, 0x24, 0x50,
        0x48,
    ],
};

/// `fiDeviceLocal::GetFileTime(this, name) -> u64` (`+0x108`).
const LOCAL_GET_FILE_TIME: VtableSlot = VtableSlot {
    vtable_rva: LOCAL_VTABLE_RVA,
    offset: 0x108,
    fn_rva: 0x28C8580,
    head: [
        0x56, 0x57, 0x48, 0x81, 0xEC, 0x58, 0x02, 0x00, 0x00, 0x48, 0x8D, 0x7C, 0x24, 0x50, 0x48,
        0x89,
    ],
};

/// `fiDeviceLocal::GetAttributes(this, name) -> u32` (`+0x168`).
const LOCAL_GET_ATTRIBUTES: VtableSlot = VtableSlot {
    vtable_rva: LOCAL_VTABLE_RVA,
    offset: 0x168,
    fn_rva: 0x573D7F0,
    head: [
        0x56, 0x48, 0x81, 0xEC, 0x20, 0x02, 0x00, 0x00, 0x48, 0x8D, 0x74, 0x24, 0x20, 0x48, 0x89,
        0xF1,
    ],
};

type DsOpenFn = unsafe extern "system" fn(*mut c_void, *const c_char) -> *mut c_void;
type LocalOpenExFn = unsafe extern "system" fn(*mut c_void, *const c_char, u8, u32, u32) -> usize;
type LocalOpenBulkFn = unsafe extern "system" fn(*mut c_void, *const c_char, *mut u64) -> usize;
type LocalGetU64Fn = unsafe extern "system" fn(*mut c_void, *const c_char) -> u64;
type LocalGetU32Fn = unsafe extern "system" fn(*mut c_void, *const c_char) -> u32;

static ORIGINAL_DS_OPEN: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_LOCAL_OPEN_EX: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_LOCAL_OPEN_BULK: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_LOCAL_GET_FILE_SIZE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_LOCAL_GET_FILE_TIME: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_LOCAL_GET_ATTRIBUTES: AtomicUsize = AtomicUsize::new(0);

/// Install the `DirectStorageDevice` and `fiDeviceLocal` C++ vtable hooks on `base`.
pub(crate) fn install(base: usize, measured: bool) -> Vec<HookStatus> {
    if !measured {
        return vec![HookStatus {
            name: "local_device_files".to_owned(),
            active: false,
            detail: "skipped on unmeasured build".to_owned(),
        }];
    }

    let mut hooked = Vec::new();
    let mut errors = Vec::new();

    for (label, slot, replacement, keep) in [
        (
            "DirectStorageDevice::Open (+0x62FDAA8)",
            &DS_OPEN,
            our_ds_open as *const () as usize,
            &ORIGINAL_DS_OPEN,
        ),
        (
            "fiDeviceLocal::OpenEx (+0x62FDAE8)",
            &LOCAL_OPEN_EX,
            our_local_open_ex as *const () as usize,
            &ORIGINAL_LOCAL_OPEN_EX,
        ),
        (
            "fiDeviceLocal::OpenBulk (+0x62FDB08)",
            &LOCAL_OPEN_BULK,
            our_local_open_bulk as *const () as usize,
            &ORIGINAL_LOCAL_OPEN_BULK,
        ),
        (
            "fiDeviceLocal::GetFileSize (+0x62FDBD8)",
            &LOCAL_GET_FILE_SIZE,
            our_local_get_file_size as *const () as usize,
            &ORIGINAL_LOCAL_GET_FILE_SIZE,
        ),
        (
            "fiDeviceLocal::GetFileTime (+0x62FDBE8)",
            &LOCAL_GET_FILE_TIME,
            our_local_get_file_time as *const () as usize,
            &ORIGINAL_LOCAL_GET_FILE_TIME,
        ),
        (
            "fiDeviceLocal::GetAttributes (+0x62FDC48)",
            &LOCAL_GET_ATTRIBUTES,
            our_local_get_attributes as *const () as usize,
            &ORIGINAL_LOCAL_GET_ATTRIBUTES,
        ),
    ] {
        match patch_measured_slot(base, slot, replacement, keep) {
            Ok(()) => hooked.push(label),
            Err(why) => errors.push(format!("{label}: {why}")),
        }
    }

    if !hooked.is_empty() {
        let detail = hooked.join(", ");
        log::line(&format!(
            "oml: local/DirectStorage device vtables patched: {detail}"
        ));
        vec![HookStatus {
            name: "local_device_files".to_owned(),
            active: true,
            detail,
        }]
    } else {
        let detail = errors.join("; ");
        log::line(&format!(
            "oml: local/DirectStorage device vtables skipped: {detail}"
        ));
        vec![HookStatus {
            name: "local_device_files".to_owned(),
            active: false,
            detail,
        }]
    }
}

fn patch_measured_slot(
    base: usize,
    slot: &VtableSlot,
    replacement: usize,
    keep: &AtomicUsize,
) -> Result<(), String> {
    let at = base.wrapping_add(slot.vtable_rva + slot.offset);
    let expected = base.wrapping_add(slot.fn_rva);
    let current = mem::read_usize(at).ok_or_else(|| "slot unreadable".to_owned())?;
    if current != expected {
        return Err(format!("holds {current:#x}, expected {expected:#x}"));
    }
    if !mem::read_bytes(current, slot.head.len()).is_some_and(|b| b == slot.head) {
        return Err("opening bytes mismatch".to_owned());
    }
    keep.store(current, Ordering::Release);
    // SAFETY: the slot was just read to hold exactly base + fn_rva, that function's first 16 bytes
    // equal the measured head, and the original is stored above before the switch.
    unsafe { mem::patch_pointer(at, replacement) }?;
    Ok(())
}

/// Resolve an ASCII/UTF-8 engine disk path against `vfs.files`, returning `(c_redirect, rel, mod_id)`.
fn redirect_c_path(name: *const c_char, vfs: &VfsIndex) -> Option<(CString, String, String)> {
    if !vfs.has_disk_files() || name.is_null() {
        return None;
    }
    // SAFETY: name is non-null and every caller passes a NUL-terminated C string alive for the call
    // (the name the engine passed a hooked device method, or a test's own CString).
    let raw = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
    let parsed = parse_game_file_path(raw, &vfs.game_dir)?;
    let target = vfs.resolve_disk_file(&parsed.relative)?;
    let rewritten = rewrite_with_root(&parsed, &target.game_rel_path);
    let cstr = CString::new(rewritten).ok()?;
    Some((cstr, parsed.relative, target.mod_id.clone()))
}

fn log_unmatched_ttpf(kind: &str, name: *const c_char) {
    if name.is_null() {
        return;
    }
    // SAFETY: name is non-null and every caller passes a NUL-terminated C string alive for the call
    // (the name the engine passed a hooked device method, or a test's own CString).
    if let Ok(raw) = unsafe { CStr::from_ptr(name) }.to_str() {
        if raw.to_ascii_lowercase().ends_with(".ttpf") {
            log::line(&format!("{kind} {raw}"));
        }
    }
}

unsafe extern "system" fn our_ds_open(this: *mut c_void, name: *const c_char) -> *mut c_void {
    let original = ORIGINAL_DS_OPEN.load(Ordering::Acquire);
    // SAFETY: the static holds the original verified by patch_measured_slot (slot address and
    // opening bytes), stored before this hook was reachable (install returns early unless
    // measured); the alias states its signature, and extern "system" is the x64 member-call ABI.
    let original: DsOpenFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((redir, rel, mod_id)) = redirect_c_path(name, &vfs) {
            // SAFETY: redir is a NUL-terminated CString this frame owns; the other arguments are
            // the caller's, forwarded.
            let handle = unsafe { original(this, redir.as_ptr()) };
            if !handle.is_null() {
                log::line(&format!("SERVE_DS {rel} (mod={mod_id})"));
                return handle;
            }
            log::line(&format!(
                "oml: DirectStorageDevice::Open redirected failed for {rel} (mod={mod_id}); falling back"
            ));
        } else if vfs.has_disk_files() {
            log_unmatched_ttpf("ds_dev_open", name);
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(this, name) }
}

unsafe extern "system" fn our_local_open_ex(
    this: *mut c_void,
    name: *const c_char,
    read_only: u8,
    share: u32,
    flags: u32,
) -> usize {
    let original = ORIGINAL_LOCAL_OPEN_EX.load(Ordering::Acquire);
    // SAFETY: the static holds the original verified by patch_measured_slot (slot address and
    // opening bytes), stored before this hook was reachable (install returns early unless
    // measured); the alias states its signature, and extern "system" is the x64 member-call ABI.
    let original: LocalOpenExFn = unsafe { std::mem::transmute(original) };
    if read_only != 0 {
        if let Some(vfs) = active_vfs() {
            if let Some((redir, rel, mod_id)) = redirect_c_path(name, &vfs) {
                // SAFETY: redir is a NUL-terminated CString this frame owns; the other arguments
                // are the caller's, forwarded.
                let handle = unsafe { original(this, redir.as_ptr(), read_only, share, flags) };
                if handle != usize::MAX {
                    log::line(&format!("SERVE_FILE {rel} (mod={mod_id}, local_open)"));
                    return handle;
                }
                log::line(&format!(
                    "oml: fiDeviceLocal::OpenEx redirected failed for {rel} (mod={mod_id}); falling back"
                ));
            } else if vfs.has_disk_files() {
                log_unmatched_ttpf("local_open", name);
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(this, name, read_only, share, flags) }
}

unsafe extern "system" fn our_local_open_bulk(
    this: *mut c_void,
    name: *const c_char,
    out_offset: *mut u64,
) -> usize {
    let original = ORIGINAL_LOCAL_OPEN_BULK.load(Ordering::Acquire);
    // SAFETY: the static holds the original verified by patch_measured_slot (slot address and
    // opening bytes), stored before this hook was reachable (install returns early unless
    // measured); the alias states its signature, and extern "system" is the x64 member-call ABI.
    let original: LocalOpenBulkFn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((redir, rel, mod_id)) = redirect_c_path(name, &vfs) {
            // SAFETY: redir is a NUL-terminated CString this frame owns; the other arguments are
            // the caller's, forwarded.
            let handle = unsafe { original(this, redir.as_ptr(), out_offset) };
            if handle != usize::MAX {
                log::line(&format!("SERVE_FILE {rel} (mod={mod_id}, bulk)"));
                return handle;
            }
            log::line(&format!(
                "oml: fiDeviceLocal::OpenBulk redirected failed for {rel} (mod={mod_id}); falling back"
            ));
        } else if vfs.has_disk_files() {
            log_unmatched_ttpf("local_bulk", name);
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(this, name, out_offset) }
}

unsafe extern "system" fn our_local_get_file_size(this: *mut c_void, name: *const c_char) -> u64 {
    let original = ORIGINAL_LOCAL_GET_FILE_SIZE.load(Ordering::Acquire);
    // SAFETY: the static holds the original verified by patch_measured_slot (slot address and
    // opening bytes), stored before this hook was reachable (install returns early unless
    // measured); the alias states its signature, and extern "system" is the x64 member-call ABI.
    let original: LocalGetU64Fn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((redir, _, _)) = redirect_c_path(name, &vfs) {
            // SAFETY: redir is a NUL-terminated CString this frame owns; the other arguments are
            // the caller's, forwarded.
            let sz = unsafe { original(this, redir.as_ptr()) };
            if sz != 0 {
                return sz;
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(this, name) }
}

unsafe extern "system" fn our_local_get_file_time(this: *mut c_void, name: *const c_char) -> u64 {
    let original = ORIGINAL_LOCAL_GET_FILE_TIME.load(Ordering::Acquire);
    // SAFETY: the static holds the original verified by patch_measured_slot (slot address and
    // opening bytes), stored before this hook was reachable (install returns early unless
    // measured); the alias states its signature, and extern "system" is the x64 member-call ABI.
    let original: LocalGetU64Fn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((redir, _, _)) = redirect_c_path(name, &vfs) {
            // SAFETY: redir is a NUL-terminated CString this frame owns; the other arguments are
            // the caller's, forwarded.
            let tm = unsafe { original(this, redir.as_ptr()) };
            if tm != 0 {
                return tm;
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(this, name) }
}

unsafe extern "system" fn our_local_get_attributes(this: *mut c_void, name: *const c_char) -> u32 {
    let original = ORIGINAL_LOCAL_GET_ATTRIBUTES.load(Ordering::Acquire);
    // SAFETY: the static holds the original verified by patch_measured_slot (slot address and
    // opening bytes), stored before this hook was reachable (install returns early unless
    // measured); the alias states its signature, and extern "system" is the x64 member-call ABI.
    let original: LocalGetU32Fn = unsafe { std::mem::transmute(original) };
    if let Some(vfs) = active_vfs() {
        if let Some((redir, _, _)) = redirect_c_path(name, &vfs) {
            // SAFETY: redir is a NUL-terminated CString this frame owns; the other arguments are
            // the caller's, forwarded.
            let attrs = unsafe { original(this, redir.as_ptr()) };
            if attrs != u32::MAX {
                return attrs;
            }
        }
    }
    // SAFETY: the caller's arguments are forwarded unchanged to the original.
    unsafe { original(this, name) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::manifest::TargetContext;

    #[test]
    fn redirects_rage_xg_and_g_paths_for_local_and_directstorage_devices() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let game = scratch.path();
        let target = game.join("mods/dualsense/files/data/ttdb/ui/platform.ttpf");
        std::fs::create_dir_all(target.parent().expect("parent")).expect("dir");
        std::fs::write(&target, b"TTPF").expect("write");

        let vfs = VfsIndex::build(game, &TargetContext::gta6_xbox());

        let xg = CString::new(r"xg:\data\ttdb\ui\platform.ttpf").expect("cstr");
        let (redir, rel, mod_id) = redirect_c_path(xg.as_ptr(), &vfs).expect("xg: redirected");
        assert_eq!(rel, "data/ttdb/ui/platform.ttpf");
        assert_eq!(mod_id, "dualsense");
        assert_eq!(
            redir.to_str().expect("utf8"),
            r"xg:\mods\dualsense\files\data\ttdb\ui\platform.ttpf"
        );

        let fwd = CString::new("xg:/data/ttdb/ui/platform.ttpf").expect("cstr");
        let (redir_fwd, _, _) = redirect_c_path(fwd.as_ptr(), &vfs).expect("xg:/ redirected");
        assert_eq!(
            redir_fwd.to_str().expect("utf8"),
            "xg:/mods/dualsense/files/data/ttdb/ui/platform.ttpf"
        );
    }
}
