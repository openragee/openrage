//! Safe Win32 memory inspection, readable-region enumeration, pointer patching, and PE32+ Import
//! Address Table (IAT) slot lookup.

use windows_sys::Win32::System::Memory::{
    VirtualProtect, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS,
    PAGE_READWRITE,
};

/// Smallest mapped PE image considered as a game executable during fallback pattern scans.
pub(crate) const LEAST_GAME_IMAGE: usize = 32 << 20;

/// Zeroed `MEMORY_BASIC_INFORMATION`.
fn zeroed_query() -> MEMORY_BASIC_INFORMATION {
    unsafe { std::mem::zeroed() }
}

/// Readable slice of `len` bytes starting at `at`, or `None` when any page is uncommitted.
pub(crate) fn read_bytes(at: usize, len: usize) -> Option<&'static [u8]> {
    if at == 0 || len == 0 {
        return None;
    }
    let mut info = zeroed_query();
    let asked = unsafe {
        VirtualQuery(
            at as *const core::ffi::c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if asked == 0 || info.State != MEM_COMMIT || info.Protect == 0 {
        return None;
    }
    if info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 {
        return None;
    }
    let region = info.BaseAddress as usize;
    let region_end = region.checked_add(info.RegionSize)?;
    let end = at.checked_add(len)?;
    if at < region || end > region_end {
        let asked_end = unsafe {
            VirtualQuery(
                (end - 1) as *const core::ffi::c_void,
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if asked_end == 0
            || info.State != MEM_COMMIT
            || info.Protect == 0
            || info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0
            || (info.BaseAddress as usize) > at
        {
            return None;
        }
    }
    Some(unsafe { std::slice::from_raw_parts(at as *const u8, len) })
}

/// Readable `u16` at `at`, or `None` when uncommitted.
pub(crate) fn read_u16(at: usize) -> Option<u16> {
    let b = read_bytes(at, 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Readable `u32` at `at`, or `None` when uncommitted.
pub(crate) fn read_u32(at: usize) -> Option<u32> {
    let b = read_bytes(at, 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Readable `usize` at `at`, or `None` when uncommitted.
pub(crate) fn read_usize(at: usize) -> Option<usize> {
    let bytes = read_bytes(at, std::mem::size_of::<usize>())?;
    let mut value = [0u8; std::mem::size_of::<usize>()];
    value.copy_from_slice(bytes);
    Some(usize::from_le_bytes(value))
}

/// Readable NUL-terminated UTF-8/ASCII string starting at `at`, bounded by `max_len` bytes.
pub(crate) fn read_cstr(at: usize, max_len: usize) -> Option<String> {
    if at == 0 || max_len == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(64);
    while out.len() < max_len {
        let cur = at.checked_add(out.len())?;
        let to_page_end = 0x1000 - (cur & 0xFFF);
        let step = to_page_end.min(max_len - out.len());
        let chunk = read_bytes(cur, step)?;
        if let Some(nul) = chunk.iter().position(|&b| b == 0) {
            out.extend_from_slice(&chunk[..nul]);
            return (!out.is_empty())
                .then(|| String::from_utf8(out).ok())
                .flatten();
        }
        out.extend_from_slice(chunk);
    }
    None
}

/// `SizeOfImage` from the PE header at `base`, returning `None` for images smaller than `LEAST_GAME_IMAGE`.
pub(crate) fn image_size(base: usize) -> Option<usize> {
    let nt = read_u32(base.checked_add(0x3C)?)? as usize;
    if read_bytes(base.checked_add(nt)?, 4)? != b"PE\0\0" {
        return None;
    }
    let size = read_u32(base.checked_add(nt + 0x50)?)? as usize;
    (size >= LEAST_GAME_IMAGE).then_some(size)
}

/// Committed, readable regions inside `[base, base + size)`.
pub(crate) fn readable_regions(base: usize, size: usize) -> Vec<&'static [u8]> {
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

/// Overwrite a single pointer-sized data word at `slot` using `VirtualProtect`.
///
/// # Errors
///
/// Refused when `VirtualProtect` denies write access to the slot's page.
pub(crate) unsafe fn patch_pointer(slot: usize, replacement: usize) -> Result<usize, String> {
    let ptr = slot as *mut usize;
    let previous = unsafe { ptr.read() };
    let mut old_protect = 0u32;
    if unsafe {
        VirtualProtect(
            ptr.cast(),
            std::mem::size_of::<usize>(),
            PAGE_READWRITE,
            &mut old_protect,
        )
    } == 0
    {
        return Err(format!("slot {slot:#x} would not open for writing"));
    }
    unsafe { ptr.write(replacement) };
    unsafe {
        VirtualProtect(
            ptr.cast(),
            std::mem::size_of::<usize>(),
            old_protect,
            &mut old_protect,
        )
    };
    Ok(previous)
}

/// Locate a PE32+ Import Address Table slot by DLL predicate and exact import function name.
///
/// Returns `(iat_slot_address, matched_dll_name)`.
pub(crate) fn find_iat_slot<F>(
    base: usize,
    dll_matches: F,
    func_name: &str,
) -> Option<(usize, String)>
where
    F: Fn(&str) -> bool,
{
    if read_bytes(base, 2)? != b"MZ" {
        return None;
    }
    let pe = read_u32(base.checked_add(0x3C)?)? as usize;
    if read_bytes(base.checked_add(pe)?, 4)? != b"PE\0\0" {
        return None;
    }
    let opt = base.checked_add(pe + 24)?;
    // Require PE32+ (64-bit) optional header magic 0x020B.
    if read_u16(opt)? != 0x020B {
        return None;
    }
    let import_rva = read_u32(opt + 112 + 8)? as usize;
    if import_rva == 0 {
        return None;
    }
    let mut desc = base.checked_add(import_rva)?;
    for _ in 0..512 {
        let ilt_rva = read_u32(desc)? as usize;
        let name_rva = read_u32(desc + 12)? as usize;
        let iat_rva = read_u32(desc + 16)? as usize;
        if name_rva == 0 && iat_rva == 0 {
            break;
        }
        if name_rva != 0 && iat_rva != 0 {
            if let Some(dll) = read_cstr(base.checked_add(name_rva)?, 256) {
                if dll_matches(&dll) {
                    let lookup_rva = if ilt_rva != 0 { ilt_rva } else { iat_rva };
                    let mut idx = 0usize;
                    while idx < 4096 {
                        let thunk = read_usize(base.checked_add(lookup_rva + idx * 8)?)?;
                        if thunk == 0 {
                            break;
                        }
                        // Skip ordinal imports (high bit set on PE32+).
                        if thunk & (1usize << 63) == 0 {
                            let hint_name_rva = thunk & 0x7FFF_FFFF;
                            if let Some(name) = read_cstr(base.checked_add(hint_name_rva + 2)?, 256)
                            {
                                if name == func_name {
                                    let slot = base.checked_add(iat_rva + idx * 8)?;
                                    return Some((slot, dll));
                                }
                            }
                        }
                        idx += 1;
                    }
                }
            }
        }
        desc = desc.checked_add(20)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_iat_slot_in_synthetic_pe64_image() {
        // Construct a minimal in-memory PE32+ image with one import descriptor and one function.
        let mut img = vec![0u8; 0x1000];
        img[0..2].copy_from_slice(b"MZ");
        let pe = 0x80usize;
        img[0x3C..0x40].copy_from_slice(&(pe as u32).to_le_bytes());
        img[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let opt = pe + 24;
        img[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
        let imp_rva = 0x200usize;
        img[opt + 120..opt + 124].copy_from_slice(&(imp_rva as u32).to_le_bytes());

        let ilt_rva = 0x300usize;
        let iat_rva = 0x340usize;
        let dll_rva = 0x380usize;
        let hint_rva = 0x3C0usize;
        img[imp_rva..imp_rva + 4].copy_from_slice(&(ilt_rva as u32).to_le_bytes());
        img[imp_rva + 12..imp_rva + 16].copy_from_slice(&(dll_rva as u32).to_le_bytes());
        img[imp_rva + 16..imp_rva + 20].copy_from_slice(&(iat_rva as u32).to_le_bytes());

        img[dll_rva..dll_rva + 12].copy_from_slice(b"XCRDAPI.dll\0");
        img[hint_rva + 2..hint_rva + 21].copy_from_slice(b"DStorageGetFactory\0");
        img[ilt_rva..ilt_rva + 8].copy_from_slice(&(hint_rva as u64).to_le_bytes());
        img[iat_rva..iat_rva + 8].copy_from_slice(&0xDEAD_BEEFu64.to_le_bytes());

        let base = img.as_ptr() as usize;
        let (slot, dll) = find_iat_slot(
            base,
            |d| d.eq_ignore_ascii_case("xcrdapi.dll"),
            "DStorageGetFactory",
        )
        .expect("IAT slot found");
        assert_eq!(dll, "XCRDAPI.dll");
        assert_eq!(slot, base + iat_rva);
        assert_eq!(read_usize(slot), Some(0xDEAD_BEEF));
        assert!(find_iat_slot(base, |_| true, "NoSuchFunction").is_none());
    }
}
