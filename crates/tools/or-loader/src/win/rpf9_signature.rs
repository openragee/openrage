//! Turns off the RPF9 archive signature check in memory so the game mounts archives OpenRage
//! rebuilt in place, whose RSA signature over the table no longer matches (zero bytes change on disk).
//!
//! Mounting an archive computes `check = !(device->flags & 1)` and, when `check` is set, fails the
//! open unless chunk 6 of the archive signs correctly; a rebuilt archive keeps the old signature,
//! so the game refuses it and stops in System Init on an assertion. The three bytes
//! `sete dl` (`0F 94 C2`), which load `check`, become `xor dl,dl; nop` (`30 D2 90`), forcing
//! `check` to 0: no archive's signature is verified while the loader is installed.

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::core::report::HookStatus;

use super::{log, mem};

/// Measured RVA of the archive signature switch on GTA VI Xbox Series 1.0.2.1 (image base `0x140000000`).
const SIG_CHECK_RVA: usize = 0x8EC200;

/// Opening bytes of the switch: `mov al,[rdx+8]; test al,1; sete dl; jmp` — unique in `.text`.
const SIG_CHECK_HEAD: [u8; 9] = [0x8A, 0x42, 0x08, 0xA8, 0x01, 0x0F, 0x94, 0xC2, 0xE9];

/// Byte offset of `sete dl` within [`SIG_CHECK_HEAD`].
const SETE_OFFSET: usize = 5;

/// Replacement for `sete dl`: `xor dl,dl; nop`, three bytes so the following `jmp` keeps its boundary.
const XOR_DL_DL: [u8; 3] = [0x30, 0xD2, 0x90];

/// Install the RPF9 signature-check override on `base`, reporting its status for `oml-report.json`.
pub(crate) fn install(base: usize, measured: bool) -> HookStatus {
    match locate(base, measured) {
        Ok((at, how)) => match patch(at) {
            Ok(()) => {
                log::line(&format!(
                    "oml: RPF9 archive signature check off at {at:#x} (found by {how}); rebuilt archives will mount"
                ));
                HookStatus {
                    name: "rpf9_signature".to_owned(),
                    active: true,
                    detail: format!("signature check disabled at {at:#x} (found by {how})"),
                }
            }
            Err(why) => {
                log::line(&format!("oml: RPF9 signature check not patched: {why}"));
                HookStatus {
                    name: "rpf9_signature".to_owned(),
                    active: false,
                    detail: why,
                }
            }
        },
        Err(why) => {
            log::line(&format!("oml: RPF9 signature check skipped: {why}"));
            HookStatus {
                name: "rpf9_signature".to_owned(),
                active: false,
                detail: why,
            }
        }
    }
}

/// Address of the switch's opening byte: the measured RVA when its bytes match, else a unique
/// `.text` pattern scan. The guard that the bytes still match is enforced in [`patch`].
fn locate(base: usize, measured: bool) -> Result<(usize, &'static str), String> {
    let measured_at = base.wrapping_add(SIG_CHECK_RVA);
    if mem::read_bytes(measured_at, SIG_CHECK_HEAD.len()).is_some_and(|b| b == SIG_CHECK_HEAD) {
        return Ok((measured_at, "its measured offset"));
    }

    let size =
        mem::image_size(base).ok_or_else(|| "the game image size could not be read".to_owned())?;
    let regions = mem::readable_regions(base, size);
    match scan_unique(&regions, &SIG_CHECK_HEAD) {
        Found::One(at) => Ok((at, "pattern scan")),
        Found::None => Err(if measured {
            "the signature switch was found neither at its measured offset nor by its bytes"
                .to_owned()
        } else {
            "the signature switch bytes were not found in the game image".to_owned()
        }),
        Found::Many => Err(
            "the signature switch bytes are not unique in the game image; not patched".to_owned(),
        ),
    }
}

/// Overwrite `sete dl` with `xor dl,dl; nop`, guarding that the opening bytes still match first.
fn patch(at: usize) -> Result<(), String> {
    if !mem::read_bytes(at, SIG_CHECK_HEAD.len()).is_some_and(|b| b == SIG_CHECK_HEAD) {
        return Err(format!("the bytes at {at:#x} are not the signature switch"));
    }
    let sete = at.wrapping_add(SETE_OFFSET);
    let mut old = 0u32;
    if unsafe {
        VirtualProtect(
            sete as *const core::ffi::c_void,
            XOR_DL_DL.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        )
    } == 0
    {
        return Err(format!("{sete:#x} would not open for writing"));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(XOR_DL_DL.as_ptr(), sete as *mut u8, XOR_DL_DL.len());
        VirtualProtect(
            sete as *const core::ffi::c_void,
            XOR_DL_DL.len(),
            old,
            &mut old,
        );
        FlushInstructionCache(
            GetCurrentProcess(),
            sete as *const core::ffi::c_void,
            XOR_DL_DL.len(),
        );
    }
    Ok(())
}

/// Outcome of a unique-match pattern scan.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    None,
    One(usize),
    Many,
}

/// Absolute address of the single occurrence of `pat` across `regions`, or `None`/`Many` otherwise.
fn scan_unique(regions: &[&[u8]], pat: &[u8]) -> Found {
    let mut hit = None;
    for region in regions {
        if region.len() < pat.len() {
            continue;
        }
        for i in 0..=region.len() - pat.len() {
            if region[i] == pat[0] && region[i..i + pat.len()] == *pat {
                if hit.is_some() {
                    return Found::Many;
                }
                hit = Some(region.as_ptr() as usize + i);
            }
        }
    }
    match hit {
        Some(at) => Found::One(at),
        None => Found::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_unique_signature_switch_at_offset() {
        let mut buf = vec![0xCCu8; 0x400];
        let at = 0x120;
        buf[at..at + SIG_CHECK_HEAD.len()].copy_from_slice(&SIG_CHECK_HEAD);
        let regions: [&[u8]; 1] = [&buf];
        assert_eq!(
            scan_unique(&regions, &SIG_CHECK_HEAD),
            Found::One(buf.as_ptr() as usize + at)
        );
    }

    #[test]
    fn scan_refuses_when_guard_bytes_differ() {
        // Same length and prefix, but the `sete dl` bytes are altered: not the switch.
        let mut buf = vec![0xCCu8; 0x400];
        let mut altered = SIG_CHECK_HEAD;
        altered[SETE_OFFSET] = 0x0E;
        buf[0x40..0x40 + altered.len()].copy_from_slice(&altered);
        let regions: [&[u8]; 1] = [&buf];
        assert_eq!(scan_unique(&regions, &SIG_CHECK_HEAD), Found::None);
    }

    #[test]
    fn scan_refuses_two_copies() {
        let mut buf = vec![0xCCu8; 0x400];
        buf[0x40..0x40 + SIG_CHECK_HEAD.len()].copy_from_slice(&SIG_CHECK_HEAD);
        buf[0x200..0x200 + SIG_CHECK_HEAD.len()].copy_from_slice(&SIG_CHECK_HEAD);
        let regions: [&[u8]; 1] = [&buf];
        assert_eq!(scan_unique(&regions, &SIG_CHECK_HEAD), Found::Many);
    }

    #[test]
    fn xor_dl_dl_keeps_the_jump_boundary() {
        // The replacement is exactly as long as `sete dl`, so byte 8 (`E9`, the `jmp`) is untouched.
        assert_eq!(XOR_DL_DL.len(), 3);
        assert_eq!(SIG_CHECK_HEAD[SETE_OFFSET + 3], 0xE9);
    }
}
