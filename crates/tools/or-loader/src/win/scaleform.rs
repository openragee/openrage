//! Runtime serving of loose Scaleform `.gfx`/`.swf` movies from `mods/<mod>/stream/` via one
//! vtable pointer in the game's Scaleform `URLBuilder` (zero code bytes patched).

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use crate::core::gfx_codec::{
    exporter_info_name, is_uncompressed_movie, parse_memory_url, parse_stream_request,
    prepare_gfx_bytes, XBOX_INPUT_ICONS_MARK,
};
use crate::core::report::HookStatus;
use crate::core::vfs::{VfsIndex, VfsTarget};

use super::{active_vfs, log, mem};

/// Measured Scaleform `URLBuilder::BuildURL` vtable slot on GTA VI Xbox Series 1.0.2.1.
const URLBUILDER_SLOT_RVA: usize = 0x62F3388;
/// Measured `BuildURL` function RVA.
const BUILD_URL_RVA: usize = 0x1A30040;
/// Measured Scaleform `String::Assign(this, c_str)` RVA.
const STRING_ASSIGN_RVA: usize = 0xEBBA60;

/// First 27 bytes of `BuildURL` (no relative displacements; unique in `.text`).
const BUILD_URL_HEAD: [u8; 27] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x48, 0x89, 0xD6, 0x48, 0x89,
    0xCB, 0x49, 0x8D, 0x50, 0x08, 0x4C, 0x89, 0xC7, 0x48, 0x89, 0xF1,
];

/// First 20 bytes of `String::Assign(this, c_str)` (no relative displacements).
const STRING_ASSIGN_HEAD: [u8; 20] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0x48, 0x85, 0xD2, 0x74, 0x1F, 0x48, 0x89,
    0xD1, 0x48, 0x89, 0xD7,
];

/// Instruction sequence inside `BuildURL` immediately before `call String::Assign`.
const ASSIGN_CALL_PREFIX: [u8; 7] = [0x48, 0x89, 0xF1, 0x48, 0x89, 0xC2, 0xE8];

/// Prefix bytes read from an in-memory movie to inspect its `ExporterInfo` tag.
const HEADER_INSPECT_BYTES: usize = 512;
/// Upper bound for the fallback full-movie scan when `ExporterInfo` carries no name.
const FALLBACK_SCAN_LIMIT: usize = 256 << 10;
/// Upper bound on a Scaleform string read from memory.
const MAX_TEXT_BYTES: usize = 512;

/// Mask clearing the low two flag bits of a Scaleform `StringData` pointer.
const STRING_FLAG_MASK: usize = 3;
/// Byte offset of the NUL-terminated text inside a Scaleform `StringData` block.
const STRING_TEXT_OFFSET: usize = 12;

/// Scaleform `URLBuilder::LocationInfo` prefix (`Use` at `+0x00`, `FileName` string at `+0x08`).
#[repr(C)]
struct Location {
    kind: u32,
    name: usize,
}

type BuildUrlFn = unsafe extern "system" fn(*mut c_void, *mut usize, *const Location);
type StringAssignFn = unsafe extern "system" fn(*mut usize, *const c_char);

static ORIGINAL_BUILD_URL: AtomicUsize = AtomicUsize::new(0);
static STRING_ASSIGN: AtomicUsize = AtomicUsize::new(0);

/// Movie buffer pinned for the process lifetime so `memory:$` addresses never dangle.
struct PinnedGfx {
    len: u64,
    modified: Option<SystemTime>,
    bytes: &'static [u8],
}

static GFX_CACHE: Mutex<Option<HashMap<PathBuf, PinnedGfx>>> = Mutex::new(None);

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredMovie {
    tag: String,
    address: usize,
    len: usize,
    name: String,
}

static STORED_MOVIES: Mutex<Option<Vec<StoredMovie>>> = Mutex::new(None);

/// Install the Scaleform `URLBuilder::BuildURL` vtable hook on `base` and report its status.
pub(crate) fn install(base: usize) -> HookStatus {
    match patch(base) {
        Ok((slot_rva, how)) => {
            log::line(&format!(
                "oml: Scaleform BuildURL slot +{slot_rva:#x} patched (found by {how}); serving mods/*/stream/*.gfx"
            ));
            HookStatus {
                name: "scaleform_url".to_owned(),
                active: true,
                detail: format!("vtable slot +{slot_rva:#x} (found by {how})"),
            }
        }
        Err(why) => {
            log::line(&format!("oml: Scaleform hook skipped: {why}"));
            HookStatus {
                name: "scaleform_url".to_owned(),
                active: false,
                detail: why,
            }
        }
    }
}

fn patch(base: usize) -> Result<(usize, &'static str), String> {
    let (slot, original, assign, how) = locate(base)?;
    if !opens_with(original, &BUILD_URL_HEAD) {
        return Err(format!(
            "the Scaleform BuildURL slot holds {original:#x}, which does not open with the known bytes"
        ));
    }
    if !opens_with(assign, &STRING_ASSIGN_HEAD) {
        return Err(format!(
            "the Scaleform String::Assign target {assign:#x} does not open with the known bytes"
        ));
    }
    STRING_ASSIGN.store(assign, Ordering::Release);
    ORIGINAL_BUILD_URL.store(original, Ordering::Release);
    unsafe { mem::patch_pointer(slot, our_build_url as *const () as usize) }?;
    Ok((slot.wrapping_sub(base), how))
}

fn locate(base: usize) -> Result<(usize, usize, usize, &'static str), String> {
    let slot = base.wrapping_add(URLBUILDER_SLOT_RVA);
    let expected = base.wrapping_add(BUILD_URL_RVA);
    let assign = base.wrapping_add(STRING_ASSIGN_RVA);
    if mem::read_usize(slot) == Some(expected)
        && opens_with(expected, &BUILD_URL_HEAD)
        && opens_with(assign, &STRING_ASSIGN_HEAD)
    {
        return Ok((slot, expected, assign, "its measured offsets"));
    }

    let size = mem::image_size(base)
        .ok_or_else(|| "the game image size could not be read for Scaleform".to_owned())?;
    let regions = mem::readable_regions(base, size);
    let mut build_urls = Vec::new();
    for region in &regions {
        let mut i = 0;
        while i + BUILD_URL_HEAD.len() <= region.len() {
            let Some(skip) = region[i..region.len() - BUILD_URL_HEAD.len() + 1]
                .iter()
                .position(|&b| b == BUILD_URL_HEAD[0])
            else {
                break;
            };
            i += skip;
            if region[i..].starts_with(&BUILD_URL_HEAD) {
                build_urls.push(region.as_ptr() as usize + i);
            }
            i += 1;
        }
    }
    for &func in &build_urls {
        let Some(code) = mem::read_bytes(func, 256) else {
            continue;
        };
        let Some(found_assign) = extract_string_assign_call(func, code) else {
            continue;
        };
        if !opens_with(found_assign, &STRING_ASSIGN_HEAD) {
            continue;
        }
        for region in &regions {
            let start = region.as_ptr() as usize;
            for (idx, word) in region.as_chunks::<8>().0.iter().enumerate() {
                if usize::from_le_bytes(*word) == func {
                    return Ok((
                        start + idx * 8,
                        func,
                        found_assign,
                        "its functions' first bytes",
                    ));
                }
            }
        }
    }
    Err("the Scaleform URL builder slot was found neither at the measured offsets nor by its functions' first bytes".to_owned())
}

fn opens_with(address: usize, head: &[u8]) -> bool {
    mem::read_bytes(address, head.len()).is_some_and(|bytes| bytes == head)
}

fn extract_string_assign_call(func_addr: usize, code: &[u8]) -> Option<usize> {
    let need = ASSIGN_CALL_PREFIX.len() + 4;
    for i in 0..=code.len().checked_sub(need)? {
        if code[i..i + ASSIGN_CALL_PREFIX.len()] == ASSIGN_CALL_PREFIX {
            let rel_off = i + ASSIGN_CALL_PREFIX.len();
            let disp = i32::from_le_bytes([
                code[rel_off],
                code[rel_off + 1],
                code[rel_off + 2],
                code[rel_off + 3],
            ]);
            let next_rip = func_addr.wrapping_add(rel_off + 4);
            return Some(next_rip.wrapping_add_signed(disp as isize));
        }
    }
    None
}

unsafe extern "system" fn our_build_url(
    this: *mut c_void,
    out: *mut usize,
    location: *const Location,
) {
    let original = ORIGINAL_BUILD_URL.load(Ordering::Acquire);
    let assign = STRING_ASSIGN.load(Ordering::Acquire);
    if original == 0 {
        return;
    }
    let original: BuildUrlFn = unsafe { std::mem::transmute(original) };
    let assign: Option<StringAssignFn> =
        (assign != 0).then(|| unsafe { std::mem::transmute(assign) });
    let vfs = active_vfs();
    unsafe { handle_build_url(this, out, location, original, assign, vfs.as_deref()) };
}

unsafe fn handle_build_url(
    this: *mut c_void,
    out: *mut usize,
    location: *const Location,
    original: BuildUrlFn,
    assign: Option<StringAssignFn>,
    vfs: Option<&VfsIndex>,
) {
    unsafe { original(this, out, location) };
    let (Some(assign), Some(vfs)) = (assign, vfs) else {
        return;
    };
    if !vfs.has_stream() || out.is_null() || location.is_null() {
        return;
    }
    let Location { kind, name } = unsafe { location.read_unaligned() };
    // 0 = File_Regular (top-level), 1 = File_Import (ImportAssets), 3 = File_LoadMovie.
    if !matches!(kind, 0 | 1 | 3) {
        return;
    }
    let out_word = unsafe { out.read_unaligned() };
    let answer = read_scaleform_string(out_word);
    let requested = read_scaleform_string(name);
    let Some((stem, mod_id, bytes, mode)) = resolve_movie_override(
        kind,
        requested.as_deref(),
        answer.as_deref(),
        vfs,
        inspect_live_memory,
    ) else {
        return;
    };
    let Ok(url) = CString::new(format!(
        "memory:${:016X},{},0:oml:{stem}.gfx",
        bytes.as_ptr() as usize,
        bytes.len()
    )) else {
        return;
    };
    unsafe { assign(out, url.as_ptr()) };
    log::line(&format!(
        "SERVE_GFX {stem}.gfx (mod={mod_id}, use={kind}, {mode}, {} bytes)",
        bytes.len()
    ));
}

fn resolve_movie_override<F>(
    kind: u32,
    requested: Option<&str>,
    answer: Option<&str>,
    vfs: &VfsIndex,
    inspect: F,
) -> Option<(String, String, &'static [u8], &'static str)>
where
    F: Fn(usize, usize) -> Option<String>,
{
    if kind == 0 {
        if let Some(ans) = answer {
            if let Some((address, len, tag)) = parse_memory_url(ans) {
                let movie_name = inspect(address, len)?;
                remember_stored(tag, address, len, &movie_name);
                if let Some((stem, target)) = resolve_stream_movie(vfs, &movie_name) {
                    let bytes = load_pinned_gfx(&target.host_path)?;
                    return Some((stem, target.mod_id.clone(), bytes, "replace"));
                }
                log::line(&format!("gfx {movie_name} (use=0)"));
                return None;
            }
        }
        let req = requested.or(answer)?;
        if let Some((stem, target)) = resolve_stream_movie(vfs, req) {
            let bytes = load_pinned_gfx(&target.host_path)?;
            return Some((stem, target.mod_id.clone(), bytes, "new"));
        }
        return None;
    }

    let mem = answer.and_then(parse_memory_url);
    let mode = if mem.is_some() { "replace" } else { "new" };

    if let Some(req) = requested {
        if let Some((stem, target)) = resolve_stream_movie(vfs, req) {
            let bytes = load_pinned_gfx(&target.host_path)?;
            return Some((stem, target.mod_id.clone(), bytes, mode));
        }
    }
    if mem.is_none() {
        if let Some(ans) = answer {
            if requested != Some(ans) {
                if let Some((stem, target)) = resolve_stream_movie(vfs, ans) {
                    let bytes = load_pinned_gfx(&target.host_path)?;
                    return Some((stem, target.mod_id.clone(), bytes, mode));
                }
            }
        }
    }
    if let Some((address, len, tag)) = mem {
        let canonical = lookup_stored(tag, address, len).or_else(|| inspect(address, len));
        if let Some(canonical) = canonical {
            if let Some((stem, target)) = resolve_stream_movie(vfs, &canonical) {
                let bytes = load_pinned_gfx(&target.host_path)?;
                return Some((stem, target.mod_id.clone(), bytes, "replace"));
            }
        }
    }
    if let Some(req) = requested {
        log::line(&format!("gfx {req} (use={kind})"));
    }
    None
}

/// Resolve a Scaleform movie request against the VFS `stream/` layer (supporting `.gfx` and `.swf`).
fn resolve_stream_movie<'a>(vfs: &'a VfsIndex, request: &str) -> Option<(String, &'a VfsTarget)> {
    let (subpath, stem) = parse_stream_request(request)?;
    let gfx = vfs.resolve_stream(subpath.as_deref(), &stem, "gfx");
    let swf = vfs.resolve_stream(subpath.as_deref(), &stem, "swf");
    let chosen = match (gfx, swf) {
        (Some(g), Some(s)) => {
            if s.order_rank > g.order_rank {
                s
            } else {
                g
            }
        }
        (Some(g), None) => g,
        (None, Some(s)) => s,
        (None, None) => return None,
    };
    Some((stem, chosen))
}

fn inspect_live_memory(address: usize, len: usize) -> Option<String> {
    let head = mem::read_bytes(address, len.min(HEADER_INSPECT_BYTES))?;
    if let Some(name) = exporter_info_name(head) {
        return Some(name);
    }
    if len <= FALLBACK_SCAN_LIMIT {
        let full = mem::read_bytes(address, len)?;
        if is_uncompressed_movie(full)
            && full
                .windows(XBOX_INPUT_ICONS_MARK.len())
                .any(|w| w == XBOX_INPUT_ICONS_MARK)
        {
            return Some("input_icons".to_owned());
        }
    }
    None
}

fn read_scaleform_string(word: usize) -> Option<String> {
    let block = word & !STRING_FLAG_MASK;
    if block == 0 {
        return None;
    }
    let start = block.checked_add(STRING_TEXT_OFFSET)?;
    mem::read_cstr(start, MAX_TEXT_BYTES)
}

fn remember_stored(tag: &str, address: usize, len: usize, name: &str) {
    let mut guard = STORED_MOVIES.lock().unwrap_or_else(|e| e.into_inner());
    let list = guard.get_or_insert_with(Vec::new);
    if !tag.is_empty() {
        list.retain(|entry| entry.tag != tag);
    } else {
        list.retain(|entry| !(entry.address == address && entry.len == len));
    }
    list.push(StoredMovie {
        tag: tag.to_owned(),
        address,
        len,
        name: name.to_owned(),
    });
}

fn lookup_stored(tag: &str, address: usize, len: usize) -> Option<String> {
    let guard = STORED_MOVIES.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()?
        .iter()
        .find(|entry| entry.tag == tag && entry.address == address && entry.len == len)
        .map(|entry| entry.name.clone())
}

fn load_pinned_gfx(path: &Path) -> Option<&'static [u8]> {
    let meta = std::fs::metadata(path).ok()?;
    let file_len = meta.len();
    let modified = meta.modified().ok();
    {
        let guard = GFX_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.as_ref().and_then(|m| m.get(path)) {
            if entry.len == file_len && entry.modified == modified {
                return Some(entry.bytes);
            }
        }
    }
    let raw = match std::fs::read(path) {
        Ok(b) => b,
        Err(why) => {
            log::line(&format!("oml: could not read {}: {why}", path.display()));
            return None;
        }
    };
    let prepared = match prepare_gfx_bytes(raw) {
        Ok(b) => b,
        Err(why) => {
            log::line(&format!("oml: refusing {}: {why}", path.display()));
            return None;
        }
    };
    let leaked: &'static [u8] = Box::leak(prepared.into_boxed_slice());
    let mut guard = GFX_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(HashMap::new).insert(
        path.to_path_buf(),
        PinnedGfx {
            len: file_len,
            modified,
            bytes: leaked,
        },
    );
    Some(leaked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::gfx_codec::test_helpers::{build_gfx, exporter_info_body};
    use crate::core::manifest::TargetContext;

    #[test]
    fn location_layout_matches_engine() {
        assert_eq!(std::mem::offset_of!(Location, kind), 0);
        assert_eq!(std::mem::offset_of!(Location, name), 8);
    }

    #[test]
    fn string_assign_call_is_extracted_from_build_url_code() {
        let mut code = vec![0x90u8; 0x90];
        code[0x7A..0x81].copy_from_slice(&ASSIGN_CALL_PREFIX);
        let disp: i32 = -0x00B7_4665;
        code[0x81..0x85].copy_from_slice(&disp.to_le_bytes());
        assert_eq!(
            extract_string_assign_call(0x1_41A3_0040, &code),
            Some(0x1_40EB_BA60)
        );
    }

    #[test]
    fn override_replaces_existing_and_adds_new_movies() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let root = scratch.path();
        let mod_stream = root.join("mods/ui-pack/stream");
        std::fs::create_dir_all(&mod_stream).expect("stream dir");

        let icons_bytes = build_gfx(&[(1000, &exporter_info_body("", "input_icons"))]);
        let custom_bytes = build_gfx(&[(1000, &exporter_info_body("", "custom_widget"))]);
        let swf_bytes = build_gfx(&[(1000, &exporter_info_body("", "extra_swf"))]);
        std::fs::write(mod_stream.join("input_icons.gfx"), &icons_bytes).expect("write icons");
        std::fs::write(mod_stream.join("custom_widget.gfx"), &custom_bytes).expect("write custom");
        std::fs::write(mod_stream.join("extra_swf.swf"), &swf_bytes).expect("write swf");

        let vfs = VfsIndex::build(root, &TargetContext::gta6_xbox());

        let (stem, mod_id, served, mode) = resolve_movie_override(
            0,
            Some("str:00010(99)"),
            Some("memory:$00007FF900001000,28148,0:str:00010(99)"),
            &vfs,
            |addr, len| {
                assert_eq!((addr, len), (0x0000_7FF9_0000_1000, 28_148));
                Some("input_icons".to_owned())
            },
        )
        .expect("replace existing movie");
        assert_eq!(
            (stem.as_str(), mod_id.as_str(), mode),
            ("input_icons", "ui-pack", "replace")
        );
        assert_eq!(served, icons_bytes.as_slice());

        let (stem, _, served, mode) = resolve_movie_override(
            3,
            Some("custom_widget.gfx"),
            Some("memory:$00007FF900001000,28148,0:str:00010(99)/custom_widget.gfx"),
            &vfs,
            |_, _| panic!("joined parent URL must not be inspected"),
        )
        .expect("add new movie via loadMovie");
        assert_eq!((stem.as_str(), mode), ("custom_widget", "new"));
        assert_eq!(served, custom_bytes.as_slice());

        let (stem, _, served, mode) =
            resolve_movie_override(1, Some("extra_swf"), Some("extra_swf.gfx"), &vfs, |_, _| {
                None
            })
            .expect("add .swf movie via ImportAssets");
        assert_eq!((stem.as_str(), mode), ("extra_swf", "new"));
        assert_eq!(served, swf_bytes.as_slice());
    }

    #[test]
    fn build_url_hook_reads_flagged_scaleform_strings_and_assigns_memory_url() {
        #[repr(C)]
        struct FakeStringData {
            size: usize,
            ref_count: i32,
            text: [u8; 64],
        }
        impl FakeStringData {
            fn new(s: &str) -> Self {
                let mut text = [0u8; 64];
                text[..s.len()].copy_from_slice(s.as_bytes());
                Self {
                    size: s.len(),
                    ref_count: 1,
                    text,
                }
            }
        }

        static ASSIGNED: Mutex<Option<String>> = Mutex::new(None);
        unsafe extern "system" fn fake_original(
            _this: *mut c_void,
            _out: *mut usize,
            _loc: *const Location,
        ) {
        }
        unsafe extern "system" fn fake_assign(_out: *mut usize, text: *const c_char) {
            let s = unsafe { std::ffi::CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned();
            *ASSIGNED.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
        }

        let scratch = tempfile::tempdir().expect("tempdir");
        let stream_dir = scratch.path().join("mods/hud/stream");
        std::fs::create_dir_all(&stream_dir).expect("stream dir");
        let movie = build_gfx(&[(1000, &exporter_info_body("", "overlay"))]);
        std::fs::write(stream_dir.join("overlay.gfx"), &movie).expect("write overlay");
        let vfs = VfsIndex::build(scratch.path(), &TargetContext::gta6_xbox());

        let req = FakeStringData::new("overlay.gfx");
        let ans = FakeStringData::new("overlay.gfx");
        let mut out_word = (&ans as *const FakeStringData as usize) | 2;
        let loc = Location {
            kind: 3,
            name: (&req as *const FakeStringData as usize) | 1,
        };

        unsafe {
            handle_build_url(
                std::ptr::null_mut(),
                &mut out_word,
                &loc,
                fake_original,
                Some(fake_assign),
                Some(&vfs),
            );
        }

        let assigned = ASSIGNED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("String::Assign called");
        assert!(assigned.starts_with("memory:$"), "{assigned}");
        assert!(assigned.ends_with(":oml:overlay.gfx"), "{assigned}");
        let (addr, len, _) = parse_memory_url(&assigned.replace(":oml:", ":test:"))
            .expect("assigned memory URL parses");
        assert_eq!(len, movie.len());
        let served = unsafe { std::slice::from_raw_parts(addr as *const u8, len) };
        assert_eq!(served, movie.as_slice());
    }
}
