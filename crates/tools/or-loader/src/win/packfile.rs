//! GTA VI `fiPackfile` device vtable hooks serving `mods/<mod>/data/<device>/<path>` files of
//! arbitrary length through the game's own streams, with zero code bytes patched.

use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::core::report::HookStatus;

use super::{active_vfs, log, mem};

/// Measured `fiPackfile` device vtable offset in GTA VI Xbox Series 1.0.2.1.
const VTABLE_RVA: usize = 0x62FD480;
/// Maximum number of modules inspected per scan pass.
const MOST_MODULES: usize = 4096;
/// Byte offset of the stream cursor inside a `fiPackfile` stream object.
const STREAM_POSITION: usize = 0x10010;

/// One vtable slot pinned by its offset, measured function RVA, and masked opening bytes.
struct Slot {
    at: usize,
    rva: usize,
    signature: [u8; 16],
    mask: u16,
}

impl Slot {
    fn opens_with(&self, head: &[u8]) -> bool {
        head.len() >= self.signature.len()
            && self
                .signature
                .iter()
                .enumerate()
                .all(|(i, b)| self.mask & (1 << i) == 0 || head[i] == *b)
    }
}

const OPEN: Slot = Slot {
    at: 0x20,
    rva: 0x28CD2A0,
    signature: [
        0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0x45, 0x84, 0xC0,
        0x74,
    ],
    mask: 0xFFFF,
};

const READ: Slot = Slot {
    at: 0x50,
    rva: 0x314330,
    signature: [
        0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x44, 0x89, 0xCE, 0x4C, 0x89,
        0xC7,
    ],
    mask: 0xFFFF,
};

const CLOSE: Slot = Slot {
    at: 0x88,
    rva: 0x9DF730,
    signature: [
        0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xD1, 0xE8, 0x14, 0x00, 0x00, 0x00, 0x31, 0xC0, 0x48,
        0x83,
    ],
    mask: 0xFFFF,
};

const SIZE: Slot = Slot {
    at: 0x98,
    rva: 0x49180,
    signature: [
        0xE9, 0x0B, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
        0xCC,
    ],
    mask: 0xFFE1,
};

/// Direct 64-bit stream length slot (`+0xA0`, the target that `+0x98` jumps to).
const SIZE64: Slot = Slot {
    at: 0xA0,
    rva: 0x49190,
    signature: [
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x92, 0x08, 0x00, 0x01, 0x00, 0x48, 0x8D,
        0x7C,
    ],
    mask: 0xFFFF,
};

const SEEK: Slot = Slot {
    at: 0x80,
    rva: 0x28CD3B0,
    signature: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x38, 0x10,
        0x00,
    ],
    mask: 0xFFFF,
};

const SEEK32: Slot = Slot {
    at: 0x78,
    rva: 0x28CD3A0,
    signature: [
        0x4D, 0x63, 0xC0, 0xE9, 0x08, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
        0xCC,
    ],
    mask: 0xFF0F,
};

/// Path-based uncompressed file length query (`GetFileSize(this, name) -> u64`, vtable `+0xF8`).
const GET_FILE_SIZE: Slot = Slot {
    at: 0xF8,
    rva: 0x5CD3F00,
    signature: [
        0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x66,
        0x83,
    ],
    mask: 0xC3FF,
};

static ORIGINAL_OPEN: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_READ: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_CLOSE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SIZE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SIZE64: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SEEK: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SEEK32: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_GET_FILE_SIZE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
struct Served {
    name: Arc<str>,
    bytes: Arc<Vec<u8>>,
}

static SERVED: Mutex<Option<HashMap<usize, Served>>> = Mutex::new(None);

/// Locate the mapped GTA VI game image by its `fiPackfile` vtable: returns `(base, vtable, how, measured)`.
pub(crate) fn find_game() -> Option<(usize, usize, &'static str, bool)> {
    let mut modules = vec![std::ptr::null_mut::<core::ffi::c_void>(); MOST_MODULES];
    let mut needed = 0u32;
    let listed = unsafe {
        K32EnumProcessModules(
            GetCurrentProcess(),
            modules.as_mut_ptr(),
            (MOST_MODULES * std::mem::size_of::<usize>()) as u32,
            &mut needed,
        )
    };
    if listed == 0 {
        return None;
    }
    let count = (needed as usize / std::mem::size_of::<usize>()).min(MOST_MODULES);
    modules.truncate(count);
    for module in &modules {
        let base = *module as usize;
        if base != 0 && is_measured_game(base) {
            return Some((
                base,
                base.wrapping_add(VTABLE_RVA),
                "its measured offsets",
                true,
            ));
        }
    }
    for module in &modules {
        let base = *module as usize;
        if base == 0 {
            continue;
        }
        if let Some(vtable) = mem::image_size(base).and_then(|size| locate_vtable(base, size)) {
            return Some((base, vtable, "its functions' first bytes", false));
        }
    }
    None
}

/// Whether `base` holds the measured Xbox Series 1.0.2.1 `fiPackfile` vtable.
fn is_measured_game(base: usize) -> bool {
    let Some(current) = mem::read_usize(base.wrapping_add(VTABLE_RVA + OPEN.at)) else {
        return false;
    };
    if current != base.wrapping_add(OPEN.rva) {
        return false;
    }
    mem::read_bytes(current, OPEN.signature.len()).is_some_and(|head| head == OPEN.signature)
}

/// Locate the `fiPackfile` vtable on another build by scanning for `OPEN`, `READ`, and `CLOSE`.
fn locate_vtable(base: usize, size: usize) -> Option<usize> {
    let regions = mem::readable_regions(base, size);
    let opens: Vec<usize> = regions.iter().flat_map(|r| find_heads(r, &OPEN)).collect();
    if opens.is_empty() {
        return None;
    }
    let points_at = |at: usize, slot: &Slot| {
        mem::read_usize(at)
            .and_then(|f| mem::read_bytes(f, slot.signature.len()))
            .is_some_and(|head| slot.opens_with(head))
    };
    for region in &regions {
        let start = region.as_ptr() as usize;
        for (i, word) in region.as_chunks::<8>().0.iter().enumerate() {
            let word = usize::from_le_bytes(*word);
            if !opens.contains(&word) {
                continue;
            }
            let vtable = (start + i * 8).wrapping_sub(OPEN.at);
            if points_at(vtable + READ.at, &READ) && points_at(vtable + CLOSE.at, &CLOSE) {
                return Some(vtable);
            }
        }
    }
    None
}

fn find_heads(region: &[u8], slot: &Slot) -> Vec<usize> {
    let (first, len) = (slot.signature[0], slot.signature.len());
    let mut out = Vec::new();
    let mut i = 0;
    while i + len <= region.len() {
        match region[i..region.len() - len + 1]
            .iter()
            .position(|b| *b == first)
        {
            Some(skip) => {
                i += skip;
                if slot.opens_with(&region[i..i + len]) {
                    out.push(region.as_ptr() as usize + i);
                }
                i += 1;
            }
            None => break,
        }
    }
    out
}

/// Verify and patch one vtable slot, storing its original pointer with release ordering.
fn patch_slot(slot: &Slot, vtable: usize, hook: usize, keep: &AtomicUsize) -> Result<(), String> {
    let at = vtable.wrapping_add(slot.at);
    let current = mem::read_usize(at)
        .ok_or_else(|| format!("the vtable slot at +{:#x} is not readable", slot.at))?;
    if !mem::read_bytes(current, slot.signature.len()).is_some_and(|head| slot.opens_with(head)) {
        return Err(format!(
            "the slot at +{:#x} holds {current:#x}, which does not open with the known bytes",
            slot.at
        ));
    }
    keep.store(current, Ordering::Release);
    unsafe { mem::patch_pointer(at, hook) }?;
    Ok(())
}

/// Install the core (`Open`, `Read`, `Close`) and extended (`Size`, `Size64`, `Seek`, `Seek32`,
/// `GetFileSize`) `fiPackfile` hooks, returning structured [`HookStatus`] entries.
pub(crate) fn install(base: usize, vtable: usize, how: &str) -> Result<Vec<HookStatus>, String> {
    patch_slot(
        &OPEN,
        vtable,
        our_open as *const () as usize,
        &ORIGINAL_OPEN,
    )?;
    patch_slot(
        &READ,
        vtable,
        our_read as *const () as usize,
        &ORIGINAL_READ,
    )?;
    patch_slot(
        &CLOSE,
        vtable,
        our_close as *const () as usize,
        &ORIGINAL_CLOSE,
    )?;

    let mut statuses = vec![HookStatus {
        name: "packfile_io".to_owned(),
        active: true,
        detail: format!(
            "vtable +{:#x} (Open/Read/Close, found by {how})",
            vtable.wrapping_sub(base)
        ),
    }];

    // Arbitrary-length stream support: patch Size, Size64, Seek, Seek32 together or none.
    let sizes_res = patch_sizes(vtable);
    match &sizes_res {
        Ok(()) => {
            log::line(
                "oml: packfile Size/Size64/Seek/Seek32 patched (arbitrary file lengths enabled)",
            );
            statuses.push(HookStatus {
                name: "packfile_sizes".to_owned(),
                active: true,
                detail: "Size (+0x98), Size64 (+0xA0), Seek (+0x80), Seek32 (+0x78)".to_owned(),
            });
        }
        Err(why) => {
            log::line(&format!(
                "oml: {why}; served data files must keep row length"
            ));
            statuses.push(HookStatus {
                name: "packfile_sizes".to_owned(),
                active: false,
                detail: why.clone(),
            });
        }
    }

    // Pre-open path-based file length query (`GetFileSize(name)` at +0xF8).
    match patch_slot(
        &GET_FILE_SIZE,
        vtable,
        our_get_file_size as *const () as usize,
        &ORIGINAL_GET_FILE_SIZE,
    ) {
        Ok(()) => {
            log::line("oml: packfile GetFileSize(name) (+0xF8) patched");
            statuses.push(HookStatus {
                name: "packfile_filesize_by_name".to_owned(),
                active: true,
                detail: "GetFileSize (+0xF8)".to_owned(),
            });
        }
        Err(why) => {
            log::line(&format!("oml: {why}; pre-open GetFileSize(name) unhooked"));
            statuses.push(HookStatus {
                name: "packfile_filesize_by_name".to_owned(),
                active: false,
                detail: why,
            });
        }
    }

    Ok(statuses)
}

fn patch_sizes(vtable: usize) -> Result<(), String> {
    for slot in [&SIZE, &SIZE64, &SEEK, &SEEK32] {
        let current = mem::read_usize(vtable.wrapping_add(slot.at)).unwrap_or(0);
        if !mem::read_bytes(current, slot.signature.len()).is_some_and(|head| slot.opens_with(head))
        {
            return Err(format!(
                "the slot at +{:#x} is not the known function",
                slot.at
            ));
        }
    }
    patch_slot(
        &SIZE,
        vtable,
        our_size as *const () as usize,
        &ORIGINAL_SIZE,
    )?;
    patch_slot(
        &SIZE64,
        vtable,
        our_size64 as *const () as usize,
        &ORIGINAL_SIZE64,
    )?;
    patch_slot(
        &SEEK,
        vtable,
        our_seek as *const () as usize,
        &ORIGINAL_SEEK,
    )?;
    patch_slot(
        &SEEK32,
        vtable,
        our_seek32 as *const () as usize,
        &ORIGINAL_SEEK32,
    )
}

fn resolve_loose_data(name: &str) -> Option<(String, Vec<u8>)> {
    let vfs = active_vfs()?;
    let target = vfs.resolve_data(name)?;
    let bytes = std::fs::read(&target.host_path).ok()?;
    Some((target.mod_id.clone(), bytes))
}

fn resolve_loose_data_len(name: &str) -> Option<u64> {
    let vfs = active_vfs()?;
    let target = vfs.resolve_data(name)?;
    std::fs::metadata(&target.host_path).ok().map(|m| m.len())
}

unsafe extern "system" fn our_open(
    this: *mut core::ffi::c_void,
    name: *const c_char,
    flag: u8,
) -> usize {
    let original = ORIGINAL_OPEN.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(*mut core::ffi::c_void, *const c_char, u8) -> usize =
        unsafe { std::mem::transmute(original) };
    if flag != 0 && !name.is_null() {
        let text = unsafe { CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned();
        if !text.is_empty() {
            if let Some((mod_id, bytes)) = resolve_loose_data(&text) {
                let stream = unsafe { original(this, name, flag) };
                if stream != usize::MAX {
                    let len = bytes.len();
                    remember(stream, text.clone(), bytes);
                    log::line(&format!("SERVE {text} (mod={mod_id}, {len} bytes)"));
                } else {
                    log::line(&format!(
                        "oml: {text} has a loose data mod ({mod_id}) but no row in this archive"
                    ));
                }
                return stream;
            }
            log::line(&format!("open {text}"));
        }
    }
    unsafe { original(this, name, flag) }
}

unsafe extern "system" fn our_read(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
    dest: *mut u8,
    size: u32,
) -> usize {
    let original = ORIGINAL_READ.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
        *mut u8,
        u32,
    ) -> usize = unsafe { std::mem::transmute(original) };
    if stream.is_null() || dest.is_null() || size == 0 {
        return unsafe { original(this, stream, dest, size) };
    }
    let size = size as usize;
    let Some(Served { name, bytes }) = answered(stream as usize) else {
        return unsafe { original(this, stream, dest, size as u32) };
    };
    let cursor = unsafe { (stream as *mut u8).add(STREAM_POSITION) } as *mut usize;
    let at = unsafe { cursor.read() };
    let given = size.min(bytes.len().saturating_sub(at));
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr().add(at), dest, given);
        cursor.write(at + given);
    }
    log::line(&format!(
        "READ {name} at={at} of {} gave={given}",
        bytes.len()
    ));
    given
}

unsafe extern "system" fn our_size(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
) -> usize {
    if let Some(served) = answered(stream as usize) {
        return served.bytes.len();
    }
    let original = ORIGINAL_SIZE.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
    ) -> usize = unsafe { std::mem::transmute(original) };
    unsafe { original(this, stream) }
}

unsafe extern "system" fn our_size64(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
) -> usize {
    if let Some(served) = answered(stream as usize) {
        return served.bytes.len();
    }
    let original = ORIGINAL_SIZE64.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
    ) -> usize = unsafe { std::mem::transmute(original) };
    unsafe { original(this, stream) }
}

unsafe extern "system" fn our_get_file_size(
    this: *mut core::ffi::c_void,
    name: *const c_char,
) -> u64 {
    let original = ORIGINAL_GET_FILE_SIZE.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(*mut core::ffi::c_void, *const c_char) -> u64 =
        unsafe { std::mem::transmute(original) };
    let base_size = unsafe { original(this, name) };
    // Only substitute size for the packfile device that actually owns `name`.
    if base_size != 0 && !name.is_null() {
        let text = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        if let Some(loose_len) = resolve_loose_data_len(&text) {
            return loose_len;
        }
    }
    base_size
}

fn seek_to(len: usize, at: usize, offset: i64, origin: u32) -> Option<usize> {
    let from = match origin {
        0 => 0,
        1 => at,
        2 => len,
        _ => return None,
    };
    Some((from as u64).wrapping_add(offset as u64).min(len as u64) as usize)
}

unsafe extern "system" fn our_seek(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
    offset: i64,
    origin: u32,
) -> usize {
    if !stream.is_null() {
        if let Some(served) = answered(stream as usize) {
            let cursor = unsafe { (stream as *mut u8).add(STREAM_POSITION) } as *mut usize;
            let Some(to) = seek_to(served.bytes.len(), unsafe { cursor.read() }, offset, origin)
            else {
                return usize::MAX;
            };
            unsafe { cursor.write(to) };
            return to;
        }
    }
    let original = ORIGINAL_SEEK.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
        i64,
        u32,
    ) -> usize = unsafe { std::mem::transmute(original) };
    unsafe { original(this, stream, offset, origin) }
}

unsafe extern "system" fn our_seek32(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
    offset: i32,
    origin: u32,
) -> usize {
    unsafe { our_seek(this, stream, i64::from(offset), origin) }
}

unsafe extern "system" fn our_close(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
) -> usize {
    forget(stream as usize);
    let original = ORIGINAL_CLOSE.load(Ordering::Acquire);
    let original: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
    ) -> usize = unsafe { std::mem::transmute(original) };
    unsafe { original(this, stream) }
}

fn remember(stream: usize, name: String, bytes: Vec<u8>) {
    let mut table = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    table.get_or_insert_with(HashMap::new).insert(
        stream,
        Served {
            name: Arc::from(name.as_str()),
            bytes: Arc::new(bytes),
        },
    );
}

fn answered(stream: usize) -> Option<Served> {
    let table = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    table.as_ref()?.get(&stream).cloned()
}

fn forget(stream: usize) {
    let mut table = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(table) = table.as_mut() {
        table.remove(&stream);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_pointing_elsewhere_is_refused_and_left_alone() {
        let mut page = vec![0u8; 0x1000];
        let vtable = (page.as_ptr() as usize).wrapping_sub(OPEN.at);
        let slot = page.as_mut_ptr() as *mut usize;
        unsafe { slot.write(0x1234) };
        let said = patch_slot(&OPEN, vtable, 0, &ORIGINAL_OPEN)
            .expect_err("a foreign function is refused");
        assert!(said.contains("holds"), "{said}");
        assert_eq!(unsafe { slot.read() }, 0x1234);
    }

    #[test]
    fn read_size_size64_and_seek_answer_consistently_for_served_streams() {
        static ORIG_READ_CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn original_read(
            _this: *mut core::ffi::c_void,
            stream: *mut core::ffi::c_void,
            _dest: *mut u8,
            _size: u32,
        ) -> usize {
            ORIG_READ_CALLS.fetch_add(1, Ordering::Relaxed);
            assert_eq!(stream as usize, 0xDEAD);
            0
        }
        ORIGINAL_READ.store(original_read as *const () as usize, Ordering::Release);

        let mut stream = vec![0u8; STREAM_POSITION + 8];
        let stream_ptr = stream.as_mut_ptr() as *mut core::ffi::c_void;
        remember(
            stream_ptr as usize,
            "common:/data/x.meta".to_owned(),
            b"loose-payload".to_vec(),
        );
        assert_eq!(unsafe { our_size(std::ptr::null_mut(), stream_ptr) }, 13);
        assert_eq!(unsafe { our_size64(std::ptr::null_mut(), stream_ptr) }, 13);

        let mut dest = [0u8; 6];
        assert_eq!(
            unsafe { our_read(std::ptr::null_mut(), stream_ptr, dest.as_mut_ptr(), 6) },
            6
        );
        assert_eq!(&dest, b"loose-");
        assert_eq!(
            unsafe { our_seek(std::ptr::null_mut(), stream_ptr, -4, 2) },
            9
        );
        let mut tail = [0u8; 8];
        assert_eq!(
            unsafe { our_read(std::ptr::null_mut(), stream_ptr, tail.as_mut_ptr(), 8) },
            4
        );
        assert_eq!(&tail[..4], b"load");
        assert_eq!(ORIG_READ_CALLS.load(Ordering::Relaxed), 0);

        assert_eq!(
            unsafe { our_read(std::ptr::null_mut(), 0xDEAD as *mut _, dest.as_mut_ptr(), 6) },
            0
        );
        assert_eq!(ORIG_READ_CALLS.load(Ordering::Relaxed), 1);

        forget(stream_ptr as usize);
        assert!(answered(stream_ptr as usize).is_none());
    }
}
