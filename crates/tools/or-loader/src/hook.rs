//! The patch of the GTA VI packfile device's open, read and close slots, and the serve that
//! answers a loose mod for a name the game asks its archives for. The device vtable the mount
//! hands the game is data in the game's image: three words of it are rewritten, no code byte
//! is, so a wrong build refuses by its signatures instead of crashing.
//!
//! The serve never hands the game a foreign stream: the open lets the game make its own stream
//! for the row (so seek, size and close are the game's own), and the read answers from the
//! loose file's bytes for that stream, from where the stream's cursor is and moving it as the
//! game's own read does, in place of the archive's.

use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
use windows_sys::Win32::System::Memory::{
    VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, PAGE_READWRITE,
};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, Sleep};

use super::log;

/// The packfile device's vtable, as an offset into the game image.
const VTABLE_RVA: usize = 0x62FD480;
/// The suffix that parks a mod: a folder whose name ends in it is out of the load order.
const DISABLED_SUFFIX: &str = ".disabled";
/// How long the game is waited for, in ticks of ten milliseconds.
const MOST_TICKS: usize = 30_000;
/// The most modules one walk reads.
const MOST_MODULES: usize = 4096;

/// One slot of the vtable: where it sits, the function the measured build puts in it, and the
/// bytes that function opens with, so a moved or updated build is refused instead of patched
/// wrong.
struct Slot {
    at: usize,
    rva: usize,
    signature: [u8; 16],
    /// Bit `i` set: byte `i` of the signature must match. A jump's displacement is left out,
    /// as it moves with every build.
    mask: u16,
}

impl Slot {
    /// Whether `head`, a function's first bytes, is this slot's function by its masked bytes.
    fn opens_with(&self, head: &[u8]) -> bool {
        head.len() >= self.signature.len()
            && self
                .signature
                .iter()
                .enumerate()
                .all(|(i, b)| self.mask & (1 << i) == 0 || head[i] == *b)
    }
}

/// The slot the game opens an in-archive file by name through.
const OPEN: Slot = Slot {
    at: 0x20,
    rva: 0x28CD2A0,
    signature: [
        0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0x45, 0x84, 0xC0,
        0x74,
    ],
    mask: 0xFFFF,
};
/// The slot the game reads a stream through.
const READ: Slot = Slot {
    at: 0x50,
    rva: 0x314330,
    signature: [
        0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x44, 0x89, 0xCE, 0x4C, 0x89,
        0xC7,
    ],
    mask: 0xFFFF,
};
/// The slot the game closes a stream through.
const CLOSE: Slot = Slot {
    at: 0x88,
    rva: 0x9DF730,
    signature: [
        0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xD1, 0xE8, 0x14, 0x00, 0x00, 0x00, 0x31, 0xC0, 0x48,
        0x83,
    ],
    mask: 0xFFFF,
};
/// The slot the game asks a stream's length through: a jump to the function proper.
const SIZE: Slot = Slot {
    at: 0x98,
    rva: 0x49180,
    signature: [
        0xE9, 0x0B, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
        0xCC,
    ],
    mask: 0xFFE1,
};
/// The slot the game moves a stream's cursor through, by a 64-bit offset.
const SEEK: Slot = Slot {
    at: 0x80,
    rva: 0x28CD3B0,
    signature: [
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x38, 0x10,
        0x00,
    ],
    mask: 0xFFFF,
};
/// The same by a 32-bit offset: it widens the offset and jumps to the 64-bit seek.
const SEEK32: Slot = Slot {
    at: 0x78,
    rva: 0x28CD3A0,
    signature: [
        0x4D, 0x63, 0xC0, 0xE9, 0x08, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC,
        0xCC,
    ],
    mask: 0xFF0F,
};

/// The slots' original functions, called for every stream no mod serves.
static ORIGINAL_OPEN: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_READ: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_CLOSE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SIZE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SEEK: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_SEEK32: AtomicUsize = AtomicUsize::new(0);
/// The game image's base, held once the patch lands.
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
/// The smallest image searched by pattern: the game is far larger, a system library smaller.
const LEAST_GAME_IMAGE: usize = 32 << 20;

/// What a served stream answers with: the name it was opened by, which the read log names,
/// and the loose bytes. Both behind one count, for a stream read in chunks answers without
/// copying the file again each time.
#[derive(Clone)]
struct Served {
    name: Arc<str>,
    bytes: Arc<Vec<u8>>,
}

/// The loose files a serve answers with, by the stream the game made for the row, keyed by its
/// address: the read answers from here, the close forgets it.
static SERVED: Mutex<Option<HashMap<usize, Served>>> = Mutex::new(None);

/// Where a stream's cursor is: the field the game's own seek sets and its reads move, and the
/// one a served read must keep, or a seek that drains by reading waits on a cursor that never
/// comes.
const STREAM_POSITION: usize = 0x10010;

/// Wait for the game image, then patch its open, read and close slots. The engine maps the
/// game under a name of its own, so no module name is trusted: a module is the game when its
/// vtable holds the measured build's open slot, which its own data states from the moment it
/// is mapped.
pub(crate) fn wait_and_patch() {
    for tick in 0..MOST_TICKS {
        if let Some((base, vtable, how)) = find_game() {
            let mods = game_dir().map(|dir| (dir.clone(), mods_in_order(&dir)));
            match patch_all(vtable) {
                Ok(()) => {
                    GAME_BASE.store(base, Ordering::Relaxed);
                    let parked = game_dir()
                        .and_then(|dir| std::fs::read_dir(dir.join("mods")).ok())
                        .map(|listed| {
                            listed
                                .flatten()
                                .filter(|e| {
                                    e.file_name().to_string_lossy().ends_with(DISABLED_SUFFIX)
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    let names = mods
                        .as_ref()
                        .map(|(_, m)| {
                            m.iter()
                                .filter_map(|m| {
                                    m.file_name().map(|n| n.to_string_lossy().into_owned())
                                })
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    let count = mods.as_ref().map(|(_, m)| m.len()).unwrap_or(0);
                    log::line(&format!(
                        "oml: the game's slots patched at {base:#x} (device table at +{:#x}, \
                         found by {how}), {count} mod(s) in load order ({names}), {parked} parked",
                        vtable.wrapping_sub(base)
                    ));
                    match patch_sizes(vtable) {
                        Ok(()) => log::line("oml: a served file may be any length"),
                        Err(why) => log::line(&format!(
                            "oml: {why}; a served file must keep its row's length"
                        )),
                    }
                    return;
                }
                Err(why) => {
                    log::line(&format!("oml: {why}; nothing was patched"));
                    return;
                }
            }
        }
        if tick + 1 == MOST_TICKS {
            log::line("oml: no module of this process is a build this loader knows: its file device was found neither at the measured offsets nor by its functions' first bytes; nothing was patched");
            return;
        }
        unsafe { Sleep(10) };
    }
}

/// The game's base, of every module of the process: the one whose vtable's open slot already
/// points at the open function the measured build names, by offset and first bytes.
fn find_game() -> Option<(usize, usize, &'static str)> {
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
        if base != 0 && is_the_game(base) {
            return Some((base, base.wrapping_add(VTABLE_RVA), "its measured offsets"));
        }
    }
    for module in &modules {
        let base = *module as usize;
        if base == 0 {
            continue;
        }
        if let Some(vtable) = image_size(base).and_then(|size| locate_vtable(base, size)) {
            return Some((base, vtable, "its functions' first bytes"));
        }
    }
    None
}

/// The size of the image mapped at `base`, by its own header; `None` for a small image or
/// what is not one.
fn image_size(base: usize) -> Option<usize> {
    let nt = u32::from_le_bytes(read_bytes(base.wrapping_add(0x3C), 4)?.try_into().ok()?) as usize;
    if read_bytes(base.wrapping_add(nt), 4)? != b"PE\0\0" {
        return None;
    }
    let size = u32::from_le_bytes(
        read_bytes(base.wrapping_add(nt + 0x50), 4)?
            .try_into()
            .ok()?,
    ) as usize;
    (size >= LEAST_GAME_IMAGE).then_some(size)
}

/// The readable regions of the image `size` long at `base`.
fn readable_regions(base: usize, size: usize) -> Vec<&'static [u8]> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS};
    let (mut at, end, mut out) = (base, base.wrapping_add(size), Vec::new());
    while at < end {
        let mut info = zeroed_query();
        let asked = unsafe {
            VirtualQuery(
                at as *const core::ffi::c_void,
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if asked == 0 || info.RegionSize == 0 {
            break;
        }
        let next = (info.BaseAddress as usize).wrapping_add(info.RegionSize);
        if info.State == MEM_COMMIT
            && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
            && info.Protect != 0
        {
            out.push(unsafe { std::slice::from_raw_parts(at as *const u8, next.min(end) - at) });
        }
        at = next;
    }
    out
}

/// The device's vtable in an image whose build is not the measured one: the table whose open,
/// read and close slots each point at a function that opens with the known bytes. The open
/// functions are found first, then the one word that points at one and has the other two at
/// their places.
fn locate_vtable(base: usize, size: usize) -> Option<usize> {
    let regions = readable_regions(base, size);
    let opens = regions
        .iter()
        .flat_map(|r| find_heads(r, &OPEN))
        .collect::<Vec<_>>();
    if opens.is_empty() {
        return None;
    }
    let points_at = |at: usize, slot: &Slot| {
        read_usize(at)
            .and_then(|f| read_bytes(f, slot.signature.len()))
            .is_some_and(|head| slot.opens_with(head))
    };
    for region in &regions {
        let start = region.as_ptr() as usize;
        for (i, word) in region.chunks_exact(8).enumerate() {
            let word = usize::from_le_bytes(word.try_into().ok()?);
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

/// The addresses in `region` where a function opens with `slot`'s bytes.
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

/// Whether the module at `base` is the game of the measured build: its vtable's open slot holds
/// the open function this was built against.
pub(crate) fn is_the_game(base: usize) -> bool {
    let Some(current) = read_usize(base.wrapping_add(VTABLE_RVA + OPEN.at)) else {
        return false;
    };
    if current != base.wrapping_add(OPEN.rva) {
        return false;
    }
    read_bytes(current, OPEN.signature.len()).is_some_and(|head| head == OPEN.signature)
}

/// A readable `usize` at `at`, or `None` where the page is not committed.
fn read_usize(at: usize) -> Option<usize> {
    let bytes = read_bytes(at, std::mem::size_of::<usize>())?;
    let mut value = [0u8; std::mem::size_of::<usize>()];
    value.copy_from_slice(bytes);
    Some(usize::from_le_bytes(value))
}

/// Readable bytes at `at`, or `None` where the page is not committed.
fn read_bytes(at: usize, len: usize) -> Option<&'static [u8]> {
    let mut info = zeroed_query();
    let asked = unsafe {
        VirtualQuery(
            at as *const core::ffi::c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if asked == 0 {
        return None;
    }
    let page = info.RegionSize;
    let region = info.BaseAddress as usize;
    // The page of `at` is committed; so is the rest of its region, but a read may cross one.
    if at < region || at + len > region + page {
        let asked = unsafe {
            VirtualQuery(
                (at + len - 1) as *const core::ffi::c_void,
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if asked == 0 || info.BaseAddress as usize > at {
            return None;
        }
    }
    if info.State != windows_sys::Win32::System::Memory::MEM_COMMIT {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(at as *const u8, len) })
}

/// A zeroed `MEMORY_BASIC_INFORMATION` without the trait dance: the struct is plain words.
fn zeroed_query() -> MEMORY_BASIC_INFORMATION {
    unsafe { std::mem::zeroed() }
}

/// Patch one slot of the vtable: hold its original, check the build by offset and first bytes,
/// write the hook in.
///
/// # Errors
///
/// Refused, with the reason, when the slot does not hold the measured build's function.
fn patch_slot(slot: &Slot, vtable: usize, hook: usize, keep: &AtomicUsize) -> Result<(), String> {
    let at = vtable.wrapping_add(slot.at) as *mut usize;
    let current = unsafe { at.read() };
    // The function is known by its first bytes, not by where it lies: another build moves it.
    if !read_bytes(current, slot.signature.len()).is_some_and(|head| slot.opens_with(head)) {
        return Err(format!(
            "the slot at +{:#x} holds {current:#x}, which does not open with the known bytes",
            slot.at
        ));
    }
    keep.store(current, Ordering::Release);
    let mut was = 0u32;
    if unsafe { VirtualProtect(at as *const core::ffi::c_void, 8, PAGE_READWRITE, &mut was) } == 0 {
        return Err(format!(
            "the vtable slot at +{:#x} would not open for writing",
            slot.at
        ));
    }
    unsafe { at.write(hook) };
    unsafe { VirtualProtect(at as *const core::ffi::c_void, 8, was, &mut was) };
    Ok(())
}

/// Patch the open, read and close slots of the measured build.
///
/// # Errors
///
/// Refused, with the reason, when any slot does not hold the measured build's function.
pub(crate) fn patch_all(vtable: usize) -> Result<(), String> {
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
    Ok(())
}

/// Patch the length and the two seek slots, so a served file may be any length. All three or
/// none: a stream whose length says one thing and whose seek another would be worse than a
/// file that must keep its row's length.
///
/// # Errors
///
/// Refused, with the reason, when any of the three does not hold the known function.
fn patch_sizes(vtable: usize) -> Result<(), String> {
    for slot in [&SIZE, &SEEK, &SEEK32] {
        let current = read_usize(vtable.wrapping_add(slot.at)).unwrap_or(0);
        if !read_bytes(current, slot.signature.len()).is_some_and(|head| slot.opens_with(head)) {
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

/// The open's replacement: for a name a loose mod stands in for, let the game make its own
/// stream for the row (the row's shape, sizes and closing stay the game's), remember that
/// stream, and let the read answer from the loose file. Every other name goes to the original
/// untouched.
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
            if text.contains("IMECYCLE") {
                // The timecycle loader's name: the return addresses of this open, as offsets
                // into the game image, tell whose code asked for the file (the exe's strings are
                // enciphered, so no static search finds it).
                let mut frames = [std::ptr::null_mut::<core::ffi::c_void>(); 24];
                let taken = unsafe {
                    RtlCaptureStackBackTrace(1, 24, frames.as_mut_ptr(), std::ptr::null_mut())
                } as usize;
                let base = GAME_BASE.load(Ordering::Relaxed);
                let stack = frames[..taken]
                    .iter()
                    .filter_map(|f| {
                        let at = *f as usize;
                        (at >= base).then(|| format!("{:#x}", at - base))
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                log::line(&format!("STACK {text}: {stack}"));
                if text.contains("W_SUNNY") {
                    // The weather struct the loader fills: a pointer in its stack frames. The
                    // stack around this frame is read for candidates, and one is kept whose
                    // shape fits (a count at +0xA, a word at +0x23c4), to be dumped once the
                    // game has loaded and the loader has filled it.
                    let probe = 0u8;
                    let sp = (&probe as *const u8 as usize) & !7;
                    let mut found = Vec::new();
                    for at in (sp..sp + 0x2000).step_by(8) {
                        let Some(word) = read_usize(at) else {
                            continue;
                        };
                        if !(0x1_0000..=0x7FFF_FFFF_F000).contains(&word) || found.contains(&word) {
                            continue;
                        }
                        let Some(count) = read_bytes(word.wrapping_add(0xA), 2) else {
                            continue;
                        };
                        let count = u16::from_le_bytes([count[0], count[1]]);
                        if !(1..=64).contains(&count)
                            || read_bytes(word.wrapping_add(0x23c4), 4).is_none()
                        {
                            continue;
                        }
                        found.push(word);
                    }
                    log::line(&format!(
                        "oml: {} weather-struct candidate(s) on the loader's stack",
                        found.len()
                    ));
                    if !found.is_empty() {
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(150));
                            for (n, one) in found.iter().enumerate() {
                                dump_weather(n, *one);
                            }
                        });
                    }
                }
            }
            if let Some(bytes) = loose_bytes(&text) {
                let stream = original(this, name, flag);
                if stream != usize::MAX {
                    remember(stream, text.clone(), bytes);
                    log::line(&format!("SERVE {text}"));
                } else {
                    log::line(&format!(
                        "oml: {text} has a loose mod and no row in the archive; not served"
                    ));
                }
                return stream;
            }
            log::line(&format!("open {text}"));
        }
    }
    original(this, name, flag)
}

/// The read's replacement: a stream the serve remembers answers from the loose file's bytes,
/// as the game's own plain read does — from where the stream's cursor is, giving what is left
/// of them up to what was asked, moving the cursor by what it gave, and reporting the count —
/// and every other stream is read by the original.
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
        return original(this, stream, dest, size);
    }
    let size = size as usize;
    let served = answered(stream as usize);
    let Some(served) = served else {
        return original(this, stream, dest, size as u32);
    };
    let Served { name, bytes } = served;
    let cursor = (stream as *mut u8).add(STREAM_POSITION) as *mut usize;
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

/// The length's replacement: a served stream is as long as its loose file, so a mod's file
/// need not keep the length of the row it answers for.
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
    original(this, stream)
}

/// Where a seek lands in a stream `len` long whose cursor is at `at`, as the game's own seek
/// has it: from the start, the cursor or the end, never past the end; `None` for any other
/// origin, which the game answers -1 to.
fn seek_to(len: usize, at: usize, offset: i64, origin: u32) -> Option<usize> {
    let from = match origin {
        0 => 0,
        1 => at,
        2 => len,
        _ => return None,
    };
    Some((from as u64).wrapping_add(offset as u64).min(len as u64) as usize)
}

/// The seek's replacement: a served stream's cursor moves within its loose file's length, and
/// the game's own stream state is left alone, as the served read never uses it.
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
    original(this, stream, offset, origin)
}

/// The 32-bit seek's replacement: the offset widened, as the game's own does.
unsafe extern "system" fn our_seek32(
    this: *mut core::ffi::c_void,
    stream: *mut core::ffi::c_void,
    offset: i32,
    origin: u32,
) -> usize {
    unsafe { our_seek(this, stream, i64::from(offset), origin) }
}

/// The close's replacement: forget what the stream was served, then close as the game does.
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
    original(this, stream)
}

/// Every mod of the build, in load order: a folder under `mods`, by name, with `.disabled`
/// parked. The last mod to hold a path wins it, as the last writer of a path does.
fn mods_in_order(build: &Path) -> Vec<PathBuf> {
    let Ok(listed) = std::fs::read_dir(build.join("mods")) else {
        return Vec::new();
    };
    let mut mods: Vec<(String, PathBuf)> = listed
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if !path.is_dir() || name.ends_with(DISABLED_SUFFIX) {
                return None;
            }
            Some((name.to_lowercase(), path))
        })
        .collect();
    mods.sort_by(|a, b| a.0.cmp(&b.0));
    mods.into_iter().map(|(_, path)| path).collect()
}

/// The file the mods answer `name` with: the last mod that holds it, in load order.
fn resolve(mods: &[PathBuf], loose: &str) -> Option<PathBuf> {
    let mut found = None;
    for class in mods {
        let candidate = class.join(loose);
        if candidate.is_file() {
            found = Some(candidate);
        }
    }
    found
}

/// One weather struct found on the loader's stack, dumped once the game is up: the words its
/// high-level array at +0 holds (where a served file's 0.99 and 9.0 are plain to see), the
/// count and name hash, and the heads of its keyframe cells (where 1.0 and 0.0 halves are).
fn dump_weather(n: usize, one: usize) {
    log::line(&format!("WEATHER {n} at {one:#x}:"));
    let count = read_bytes(one.wrapping_add(0xA), 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .unwrap_or(0);
    let hash = read_bytes(one.wrapping_add(0x23c4), 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .unwrap_or(0);
    log::line(&format!("  count {count}, name hash {hash:#010x}"));
    if let Some(arr) = read_usize(one) {
        if let Some(bytes) = read_bytes(arr, 24 * 4) {
            let words = bytes
                .chunks(4)
                .map(|c| format!("{:#010x}", u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
                .collect::<Vec<_>>()
                .join(" ");
            log::line(&format!("  high-level array {arr:#x}: {words}"));
        }
    }
    for where_at in [0x20usize, 0x11e4, 0x8f20] {
        if let Some(bytes) = read_bytes(one.wrapping_add(where_at), 48 * 2) {
            let halves = bytes
                .chunks(2)
                .map(|c| format!("{:#06x}", u16::from_le_bytes([c[0], c[1]])))
                .collect::<Vec<_>>()
                .join(" ");
            log::line(&format!("  cells at +{where_at:#x}: {halves}"));
        }
    }
}

/// The loose bytes a name's mod ships, or `None` when no mod holds it.
fn loose_bytes(name: &str) -> Option<Vec<u8>> {
    if !name.contains('/') || name.len() > 512 {
        return None;
    }
    // "common:/data/x.meta" is a data file, served by "<mod folder>/data/common/data/x.meta":
    // the device names the first folder under `data`, as the game's own paths name it. `stream`
    // beside it stays for binary assets served by name, which no row of this kind has yet.
    let loose = format!("data/{}", name.replace(':', ""));
    let dir = game_dir()?;
    let file = resolve(&mods_in_order(&dir), &loose)?;
    std::fs::read(&file).ok()
}

/// The build's folder: the variable the engine keeps, else the engine's own command line,
/// whose `run` names the title's executable — its folder is the build.
pub(crate) fn game_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VICTORY_GAME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return Some(dir);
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

/// Remember the bytes a stream is served, in the table the read answers from.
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

/// The bytes a stream is served, or `None` when it is not a served one.
fn answered(stream: usize) -> Option<Served> {
    let table = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    table.as_ref()?.get(&stream).cloned()
}

/// Forget a stream: it is closing, and its bytes go with it.
fn forget(stream: usize) {
    let mut table = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(table) = table.as_mut() {
        table.remove(&stream);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::sync::atomic::Ordering;

    use super::*;

    #[test]
    fn the_slots_signatures_are_the_measured_builds_function_heads() {
        // The open: pushes rsi, reserves 0x20, sets the not-found answer, tests the flag.
        assert_eq!(
            OPEN.signature,
            [
                0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0x45, 0x84,
                0xC0, 0x74
            ]
        );
        // The read: pushes r14, rsi, rdi, rbp, rbx, reserves 0x30, moves the arguments.
        assert_eq!(
            READ.signature,
            [
                0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x44, 0x89, 0xCE, 0x4C,
                0x89, 0xC7
            ]
        );
        // The close: reserves 0x28, moves the stream, calls within, clears the answer.
        assert_eq!(
            CLOSE.signature,
            [
                0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xD1, 0xE8, 0x14, 0x00, 0x00, 0x00, 0x31, 0xC0,
                0x48, 0x83
            ]
        );
    }

    #[test]
    fn a_seek_lands_within_the_loose_files_length_from_any_origin() {
        assert_eq!(seek_to(100, 40, 10, 0), Some(10), "from the start");
        assert_eq!(seek_to(100, 40, 10, 1), Some(50), "from the cursor");
        assert_eq!(
            seek_to(100, 40, 0, 2),
            Some(100),
            "the end, which is how a length is asked"
        );
        assert_eq!(seek_to(100, 40, 500, 0), Some(100), "never past the end");
        assert_eq!(
            seek_to(100, 40, 0, 3),
            None,
            "an origin the game answers -1 to"
        );
    }

    #[test]
    fn a_jumps_displacement_is_not_part_of_what_names_a_function() {
        let mut head = SIZE.signature;
        head[1..5].copy_from_slice(&[0x77, 0x66, 0x55, 0x44]);
        assert!(
            SIZE.opens_with(&head),
            "another build's jump is the same function"
        );
        head[0] = 0x90;
        assert!(!SIZE.opens_with(&head), "another instruction is not");
    }

    #[test]
    fn a_table_is_found_by_its_functions_first_bytes_wherever_it_lies() {
        // An image of one region: three functions, then a table whose slots point at them.
        let mut image = vec![0u8; 0x400];
        for (at, slot) in [(0x40usize, &OPEN), (0x80, &READ), (0xC0, &CLOSE)] {
            image[at..at + 16].copy_from_slice(&slot.signature);
        }
        let base = image.as_ptr() as usize;
        for (at, slot) in [(0x40usize, &OPEN), (0x80, &READ), (0xC0, &CLOSE)] {
            let word = 0x200 + slot.at;
            image[word..word + 8].copy_from_slice(&(base + at).to_le_bytes());
        }
        assert_eq!(locate_vtable(base, image.len()), Some(base + 0x200));
    }

    #[test]
    fn a_slot_pointing_elsewhere_is_refused_and_left_alone() {
        let mut page = vec![0u8; 0x1000];
        // The vtable of a fake image: the slot the patch reads sits at the page's start.
        let vtable = (page.as_ptr() as usize).wrapping_sub(OPEN.at);
        let slot = page.as_mut_ptr() as *mut usize;
        // A foreign function: not the address the measured build names. The refusal comes before
        // any byte of it is read, so an address below the page is safe here.
        unsafe { slot.write(0x1234) };
        let said = patch_slot(&OPEN, vtable, 0, &ORIGINAL_OPEN)
            .expect_err("a foreign function is refused");
        assert!(said.contains("holds"), "{said}");
        assert_eq!(unsafe { slot.read() }, 0x1234, "the slot is left as it was");
    }

    #[test]
    fn our_open_hands_the_game_its_own_stream_and_remembers_it() {
        static OPENED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        unsafe extern "system" fn original(
            _this: *mut core::ffi::c_void,
            name: *const c_char,
            _flag: u8,
        ) -> usize {
            OPENED
                .lock()
                .unwrap()
                .push(CStr::from_ptr(name).to_string_lossy().into_owned());
            0x1234_5000
        }
        ORIGINAL_OPEN.store(original as *const () as usize, Ordering::Release);
        let dir = std::env::temp_dir().join(format!("oml-serve-{}", std::process::id()));
        let file = dir
            .join("mods")
            .join("a")
            .join("data")
            .join("common")
            .join("data");
        std::fs::create_dir_all(&file).expect("the mod folder");
        std::fs::write(file.join("x.meta"), b"the loose bytes").expect("the loose file");
        std::env::set_var("VICTORY_GAME_DIR", &dir);
        let name = CString::new("common:/data/x.meta").expect("a name");
        let answer = unsafe { our_open(std::ptr::null_mut(), name.as_ptr(), 1) };
        assert_eq!(answer, 0x1234_5000, "the game's own stream is returned");
        assert_eq!(
            OPENED.lock().unwrap().last().map(String::as_str),
            Some("common:/data/x.meta"),
            "the original opened the row"
        );
        let served = answered(0x1234_5000);
        assert_eq!(
            served.as_ref().map(|s| s.bytes.as_slice()),
            Some(b"the loose bytes".as_slice()),
            "the stream is remembered with its loose bytes"
        );
        std::env::remove_var("VICTORY_GAME_DIR");
        forget(0x1234_5000);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_read_answers_from_the_cursor_and_moves_it_as_the_games_own_read_does() {
        static READ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        unsafe extern "system" fn original_read(
            _this: *mut core::ffi::c_void,
            stream: *mut core::ffi::c_void,
            _dest: *mut u8,
            _size: u32,
        ) -> usize {
            READ.fetch_add(1, Ordering::Relaxed);
            assert_eq!(stream as usize, 0xDEAD);
            0
        }
        ORIGINAL_READ.store(original_read as *const () as usize, Ordering::Release);
        // A stream of the game's shape: its cursor at +0x10010, starting at the front.
        let mut stream = vec![0u8; STREAM_POSITION + 8];
        let stream_ptr = stream.as_mut_ptr() as *mut core::ffi::c_void;
        remember(
            stream_ptr as usize,
            "common:/data/x.meta".to_owned(),
            b"loose".to_vec(),
        );
        let mut dest = [0u8; 8];
        let gave = unsafe { our_read(std::ptr::null_mut(), stream_ptr, dest.as_mut_ptr(), 8) };
        assert_eq!(
            gave, 5,
            "the bytes that are there are given, not the size asked"
        );
        assert_eq!(&dest[..5], b"loose");
        let gave = unsafe { our_read(std::ptr::null_mut(), stream_ptr, dest.as_mut_ptr(), 8) };
        assert_eq!(
            gave, 0,
            "the end of the loose file reports short, as the game's own read"
        );
        // A seek that left the cursor at 2: the read answers from there and moves it again.
        let at = |ptr: *mut core::ffi::c_void| -> *mut usize {
            unsafe { (ptr as *mut u8).add(STREAM_POSITION) as *mut usize }
        };
        assert_eq!(
            unsafe { at(stream_ptr).read() },
            5,
            "the reads moved the cursor by what they gave"
        );
        unsafe { at(stream_ptr).write(2) };
        let gave = unsafe { our_read(std::ptr::null_mut(), stream_ptr, dest.as_mut_ptr(), 8) };
        assert_eq!(
            gave, 3,
            "what is left of the loose file from the cursor is given"
        );
        assert_eq!(&dest[..3], b"ose");
        assert_eq!(
            unsafe { at(stream_ptr).read() },
            5,
            "the cursor moved by what was given"
        );
        assert_eq!(
            READ.load(Ordering::Relaxed),
            0,
            "the original was not called for a served stream"
        );
        let gave =
            unsafe { our_read(std::ptr::null_mut(), 0xDEAD as *mut _, dest.as_mut_ptr(), 8) };
        assert_eq!(gave, 0);
        assert_eq!(
            READ.load(Ordering::Relaxed),
            1,
            "an unserved stream reads originally"
        );
        forget(stream_ptr as usize);
        assert!(answered(stream_ptr as usize).is_none());
    }

    #[test]
    fn the_last_mod_to_hold_a_path_wins_it_and_parked_mods_do_not_count() {
        let dir = std::env::temp_dir().join(format!("oml-order-{}", std::process::id()));
        let make = |name: &str, file: &str, text: &[u8]| {
            let path = dir.join("mods").join(name).join("data").join(file);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("the mod folder");
            std::fs::write(&path, text).expect("the mod's file");
        };
        make("a-first", "common/data/x.meta", b"the first mod");
        make("c-parked.disabled", "common/data/x.meta", b"the parked mod");
        make("b-second", "common/data/x.meta", b"the second mod");
        make("b-second", "common/data/only-b.meta", b"only the second");
        let mods = mods_in_order(&dir);
        let names: Vec<String> = mods
            .iter()
            .map(|m| m.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            vec!["a-first", "b-second"],
            "parked mods are not in the order"
        );
        let won = resolve(&mods, "data/common/data/x.meta").expect("a mod holds the path");
        assert_eq!(
            std::fs::read(&won).expect("the winning file"),
            b"the second mod",
            "the last mod in load order wins the path"
        );
        assert!(
            resolve(&mods, "data/common/data/none.meta").is_none(),
            "a path no mod holds is not answered"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
