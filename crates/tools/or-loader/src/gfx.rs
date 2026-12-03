//! Runtime serving of loose Scaleform `.gfx` movies from `<build>/mods/<mod>/stream/`.
//!
//! One pointer in the game's UI URL builder vtable is rewritten (no code bytes are touched).
//! Existing movies loaded by the streaming store or by name are replaced, and new `.gfx` movies
//! requested through imports or `loadMovie` are served directly from memory.

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};

use super::{hook, log};

/// The Scaleform URL builder's `BuildURL` vtable slot on the measured Xbox Series 1.0.2.1 build.
const URLBUILDER_SLOT_RVA: usize = 0x62F3388;
/// The `BuildURL` function on the measured build.
const BUILD_URL_RVA: usize = 0x1A30040;
/// The Scaleform `String::Assign(this, c_str)` helper on the measured build.
const STRING_ASSIGN_RVA: usize = 0xEBBA60;

/// First 27 bytes of `BuildURL` (no relative displacements; unique in the measured `.text`).
const BUILD_URL_HEAD: [u8; 27] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x48, 0x89, 0xD6, 0x48, 0x89,
    0xCB, 0x49, 0x8D, 0x50, 0x08, 0x4C, 0x89, 0xC7, 0x48, 0x89, 0xF1,
];

/// First 20 bytes of `String::Assign(this, c_str)` (no relative displacements).
const STRING_ASSIGN_HEAD: [u8; 20] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0x48, 0x85, 0xD2, 0x74, 0x1F, 0x48, 0x89,
    0xD1, 0x48, 0x89, 0xD7,
];

/// The instruction sequence inside `BuildURL` immediately before `call String::Assign`.
const ASSIGN_CALL_PREFIX: [u8; 7] = [0x48, 0x89, 0xF1, 0x48, 0x89, 0xC2, 0xE8];

/// Upper bound on an in-memory movie size accepted from a `memory:$` URL.
const MAX_MOVIE_BYTES: usize = 64 << 20;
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

/// Marker unique to the Xbox input-icons movie when `ExporterInfo` is absent.
const XBOX_INPUT_ICONS_MARK: &[u8] = b"platform_xbsx.input_icons.Main";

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

/// A movie buffer pinned for the process lifetime so `memory:$` addresses never dangle.
struct PinnedGfx {
    len: u64,
    modified: Option<SystemTime>,
    bytes: &'static [u8],
}

/// Loaded `stream/*.gfx` files keyed by path so repeated requests reuse one stable address.
static GFX_CACHE: Mutex<Option<HashMap<PathBuf, PinnedGfx>>> = Mutex::new(None);

/// Movie names discovered from `kind == 0` `memory:$` loads, keyed by `(tag, address, len)`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StoredMovie {
    tag: String,
    address: usize,
    len: usize,
    name: String,
}

static STORED_MOVIES: Mutex<Option<Vec<StoredMovie>>> = Mutex::new(None);

/// Patch the Scaleform `BuildURL` vtable slot for `base`, returning `(slot_rva, how)`.
///
/// # Errors
///
/// Refused when neither the measured build's slot nor a signature scan locates `BuildURL` and
/// its `String::Assign` helper, or when the vtable page cannot be opened for writing.
pub(crate) fn patch(base: usize) -> Result<(usize, &'static str), String> {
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
    let at = slot as *mut usize;
    let mut was = 0u32;
    if unsafe { VirtualProtect(at.cast(), 8, PAGE_READWRITE, &mut was) } == 0 {
        return Err(format!(
            "the Scaleform vtable slot at +{:#x} would not open for writing",
            slot.wrapping_sub(base)
        ));
    }
    unsafe { at.write(our_build_url as *const () as usize) };
    unsafe { VirtualProtect(at.cast(), 8, was, &mut was) };
    Ok((slot.wrapping_sub(base), how))
}

/// Locate `(slot_addr, build_url_addr, string_assign_addr, how)` in the mapped game image.
fn locate(base: usize) -> Result<(usize, usize, usize, &'static str), String> {
    let slot = base.wrapping_add(URLBUILDER_SLOT_RVA);
    let expected = base.wrapping_add(BUILD_URL_RVA);
    let assign = base.wrapping_add(STRING_ASSIGN_RVA);
    if hook::read_usize(slot) == Some(expected)
        && opens_with(expected, &BUILD_URL_HEAD)
        && opens_with(assign, &STRING_ASSIGN_HEAD)
    {
        return Ok((slot, expected, assign, "its measured offsets"));
    }

    let size = hook::image_size(base)
        .ok_or_else(|| "the game image size could not be read for Scaleform".to_owned())?;
    let regions = hook::readable_regions(base, size);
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
        let Some(code) = hook::read_bytes(func, 256) else {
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

/// Whether `address` is readable and begins with `head`.
fn opens_with(address: usize, head: &[u8]) -> bool {
    hook::read_bytes(address, head.len()).is_some_and(|bytes| bytes == head)
}

/// Extract the `String::Assign` call target from `BuildURL`'s machine code.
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

/// `URLBuilder::BuildURL` replacement: serve loose `.gfx` files from `mods/<mod>/stream/`.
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
    let dir = hook::game_dir();
    unsafe { handle_build_url(this, out, location, original, assign, dir.as_deref()) };
}

/// Core `BuildURL` interception logic, parameterized so tests never mutate globals or env vars.
unsafe fn handle_build_url(
    this: *mut c_void,
    out: *mut usize,
    location: *const Location,
    original: BuildUrlFn,
    assign: Option<StringAssignFn>,
    dir: Option<&Path>,
) {
    unsafe { original(this, out, location) };
    let (Some(assign), Some(dir)) = (assign, dir) else {
        return;
    };
    if out.is_null() || location.is_null() {
        return;
    }
    let Location { kind, name } = unsafe { location.read_unaligned() };
    // 0 = File_Regular (top-level), 1 = File_Import (ImportAssets), 3 = File_LoadMovie.
    if !matches!(kind, 0 | 1 | 3) {
        return;
    }
    let mods = hook::mods_in_order(dir);
    let out_word = unsafe { out.read_unaligned() };
    let answer = read_scaleform_string(out_word);
    let requested = read_scaleform_string(name);
    let Some((stem, bytes, mode)) = resolve_movie_override(
        kind,
        requested.as_deref(),
        answer.as_deref(),
        &mods,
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
        "SERVE_GFX {stem}.gfx (use={kind}, {mode}, {} bytes)",
        bytes.len()
    ));
}

/// Decide whether a `BuildURL` call should be answered by a loose `stream/*.gfx` mod.
fn resolve_movie_override<F>(
    kind: u32,
    requested: Option<&str>,
    answer: Option<&str>,
    mods: &[PathBuf],
    inspect: F,
) -> Option<(String, &'static [u8], &'static str)>
where
    F: Fn(usize, usize) -> Option<String>,
{
    if kind == 0 {
        if let Some(ans) = answer {
            if let Some((address, len, tag)) = parse_memory_url(ans) {
                let movie_name = inspect(address, len)?;
                remember_stored(tag, address, len, &movie_name);
                if let Some((stem, path)) = resolve_stream_gfx(mods, &movie_name) {
                    let bytes = load_pinned_gfx(&path)?;
                    return Some((stem, bytes, "replace"));
                }
                log::line(&format!("gfx {movie_name} (use=0)"));
                return None;
            }
        }
        let req = requested.or(answer)?;
        if let Some((stem, path)) = resolve_stream_gfx(mods, req) {
            let bytes = load_pinned_gfx(&path)?;
            return Some((stem, bytes, "new"));
        }
        return None;
    }

    // kind == 1 (ImportAssets) or kind == 3 (loadMovie).
    let mem = answer.and_then(parse_memory_url);
    let mode = if mem.is_some() { "replace" } else { "new" };

    if let Some(req) = requested {
        if let Some((stem, path)) = resolve_stream_gfx(mods, req) {
            let bytes = load_pinned_gfx(&path)?;
            return Some((stem, bytes, mode));
        }
    }
    if mem.is_none() {
        if let Some(ans) = answer {
            if requested != Some(ans) {
                if let Some((stem, path)) = resolve_stream_gfx(mods, ans) {
                    let bytes = load_pinned_gfx(&path)?;
                    return Some((stem, bytes, mode));
                }
            }
        }
    }
    if let Some((address, len, tag)) = mem {
        let canonical = lookup_stored(tag, address, len).or_else(|| inspect(address, len));
        if let Some(canonical) = canonical {
            if let Some((stem, path)) = resolve_stream_gfx(mods, &canonical) {
                let bytes = load_pinned_gfx(&path)?;
                return Some((stem, bytes, "replace"));
            }
        }
    }
    if let Some(req) = requested {
        log::line(&format!("gfx {req} (use={kind})"));
    }
    None
}

/// Inspect an in-memory `.gfx` movie at `address..address+len` to discover its movie name.
fn inspect_live_memory(address: usize, len: usize) -> Option<String> {
    let head = hook::read_bytes(address, len.min(HEADER_INSPECT_BYTES))?;
    if let Some(name) = exporter_info_name(head) {
        return Some(name);
    }
    if len <= FALLBACK_SCAN_LIMIT {
        let full = hook::read_bytes(address, len)?;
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

/// Read the NUL-terminated text of a Scaleform `String` word safely across page boundaries.
fn read_scaleform_string(word: usize) -> Option<String> {
    let block = word & !STRING_FLAG_MASK;
    if block == 0 {
        return None;
    }
    let start = block.checked_add(STRING_TEXT_OFFSET)?;
    let mut out = Vec::with_capacity(64);
    while out.len() < MAX_TEXT_BYTES {
        let at = start.checked_add(out.len())?;
        // Stay inside the current 4 KiB page so a short string near a page end never fails.
        let to_page_end = 0x1000 - (at & 0xFFF);
        let chunk_len = to_page_end.min(MAX_TEXT_BYTES - out.len());
        let chunk = hook::read_bytes(at, chunk_len)?;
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

/// Parse `memory:$<hex_addr>,<dec_len>[,<flags>][:<tag>]` into `(address, len, tag)`.
///
/// Rejects URLs where Scaleform's `DefaultBuildURL` appended a child path onto a `str:` or `oml:`
/// parent URL (for example `memory:$...,0:str:00010(1)/missing.gfx`), and ignores our own `oml:`
/// URLs so they are never misidentified as base-game movies.
fn parse_memory_url(text: &str) -> Option<(usize, usize, &str)> {
    let rest = text.strip_prefix("memory:$")?;
    let (fields, tag) = match rest.split_once(':') {
        Some((f, t)) => (f, t),
        None => (rest, ""),
    };
    if tag.starts_with("oml:") || (tag.starts_with("str:") && tag.contains(['/', '\\'])) {
        return None;
    }
    let mut parts = fields.split(',');
    let addr_raw = parts.next()?;
    let addr_hex = addr_raw
        .strip_prefix("0x")
        .or_else(|| addr_raw.strip_prefix("0X"))
        .unwrap_or(addr_raw);
    let address = usize::from_str_radix(addr_hex, 16).ok()?;
    let len: usize = parts.next()?.parse().ok()?;
    (address != 0 && (8..=MAX_MOVIE_BYTES).contains(&len)).then_some((address, len, tag))
}

/// Record a movie's name for its `memory:$` `(tag, address, len)` tuple.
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

/// Look up the canonical movie name previously recorded for `(tag, address, len)`.
fn lookup_stored(tag: &str, address: usize, len: usize) -> Option<String> {
    let guard = STORED_MOVIES.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()?
        .iter()
        .find(|entry| entry.tag == tag && entry.address == address && entry.len == len)
        .map(|entry| entry.name.clone())
}

/// Resolve `request` against `<mod>/stream/` across `mods`, last mod winning.
///
/// For a path like `sub/panel.gfx`, each mod is checked for `stream/sub/panel.gfx` first, then
/// flat `stream/panel.gfx`. Path traversal segments and drive prefixes are refused.
fn resolve_stream_gfx(mods: &[PathBuf], request: &str) -> Option<(String, PathBuf)> {
    let (subpath, stem) = parse_stream_request(request)?;
    let flat = format!("stream/{stem}.gfx");
    let nested = subpath.map(|rel| format!("stream/{rel}.gfx"));
    let mut found = None;
    for mod_dir in mods {
        if let Some(ref rel) = nested {
            let candidate = mod_dir.join(rel);
            if candidate.is_file() {
                found = Some(candidate);
                continue;
            }
        }
        let candidate = mod_dir.join(&flat);
        if candidate.is_file() {
            found = Some(candidate);
        }
    }
    found.map(|path| (stem, path))
}

/// Normalize a Scaleform movie name into `(optional_subpath_without_ext, lowercase_stem)`.
fn parse_stream_request(request: &str) -> Option<(Option<String>, String)> {
    let trimmed = request.trim();
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.starts_with("memory:") {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    // Strip an engine device prefix such as `platform:/`, while refusing host drive paths.
    let without_device = match normalized.split_once(":/") {
        Some((dev, rest))
            if dev.len() > 1 && dev.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
        {
            rest
        }
        Some(_) => return None,
        None => normalized.as_str(),
    };
    let clean = without_device.trim_start_matches('/');
    if clean.is_empty() || clean.contains(':') || clean.contains('\0') {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for seg in clean.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        parts.push(seg.to_ascii_lowercase());
    }
    let last = parts.last_mut()?;
    if let Some(stripped) = last
        .strip_suffix(".gfx")
        .or_else(|| last.strip_suffix(".swf"))
    {
        *last = stripped.to_owned();
    }
    if last.is_empty() {
        return None;
    }
    let stem = last.clone();
    let subpath = (parts.len() > 1).then(|| parts.join("/"));
    Some((subpath, stem))
}

/// Load a `.gfx` file from disk, prepare it for the Xbox runtime, and pin it in `GFX_CACHE`.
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

/// Validate a `.gfx`/`.swf` movie and rewrite PS5 symbol prefixes (`platform_ps5` -> `platform_xbsx`).
fn prepare_gfx_bytes(mut raw: Vec<u8>) -> Result<Vec<u8>, String> {
    if raw.len() < 8 {
        return Err(format!(
            "{} bytes is shorter than an 8-byte movie header",
            raw.len()
        ));
    }
    match &raw[..3] {
        b"GFX" | b"FWS" => {
            let stated = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]) as usize;
            if stated < 8 || stated > raw.len() {
                return Err(format!(
                    "header states {stated} bytes, but the file holds {}",
                    raw.len()
                ));
            }
            if raw.len() > stated {
                if raw[stated..].iter().all(|&b| b == 0) {
                    raw.truncate(stated);
                } else {
                    return Err(format!(
                        "header states {stated} bytes, with {} non-zero trailing bytes",
                        raw.len() - stated
                    ));
                }
            }
            if let Some(renamed) = rename_ps5_to_xbox(&raw) {
                return Ok(renamed);
            }
            Ok(raw)
        }
        b"CFX" | b"CWS" => {
            if raw.len() < 10 {
                return Err("compressed movie is truncated".to_owned());
            }
            Ok(raw)
        }
        other => Err(format!(
            "header {:?} is none of GFX, CFX, FWS or CWS",
            String::from_utf8_lossy(other)
        )),
    }
}

/// Whether `bytes` begins with a consistent uncompressed `GFX` or `FWS` header.
fn is_uncompressed_movie(bytes: &[u8]) -> bool {
    if bytes.len() < 8 || !matches!(&bytes[..3], b"GFX" | b"FWS") {
        return false;
    }
    let stated = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    stated >= 8 && stated <= bytes.len()
}

/// Extract the SWF movie name from Scaleform's `ExporterInfo` tag (code 1000), if present.
fn exporter_info_name(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 12 || !matches!(&bytes[..3], b"GFX" | b"FWS") {
        return None;
    }
    let rect_bits = usize::from(bytes[8] >> 3);
    let frame_len = (5 + 4 * rect_bits).div_ceil(8) + 4;
    let mut at = 8 + frame_len;
    // `ExporterInfo` sits at the start of the tag stream (or immediately after FileAttributes).
    for _ in 0..8 {
        let header = bytes.get(at..at + 2)?;
        let header = u16::from_le_bytes([header[0], header[1]]);
        at += 2;
        let code = header >> 6;
        let mut len = usize::from(header & 0x3F);
        if len == 0x3F {
            let word = bytes.get(at..at + 4)?;
            len = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) as usize;
            at += 4;
        }
        if code == 0 {
            return None;
        }
        let body = bytes.get(at..at.checked_add(len)?)?;
        if code == 1000 {
            return parse_exporter_info(body);
        }
        at += len;
    }
    None
}

/// Parse the `swf_name` string out of a Scaleform `ExporterInfo` tag body.
fn parse_exporter_info(body: &[u8]) -> Option<String> {
    if body.len() < 6 {
        return None;
    }
    let version = u16::from_le_bytes([body[0], body[1]]);
    // GFxExport >= 1.10 adds a 4-byte flags field between version (2B) and format (2B).
    let prefix_len_at = if version >= 0x010A { 8 } else { 4 };
    let prefix_len = usize::from(*body.get(prefix_len_at)?);
    let name_len_at = prefix_len_at.checked_add(1)?.checked_add(prefix_len)?;
    let name_len = usize::from(*body.get(name_len_at)?);
    if name_len == 0 {
        return None;
    }
    let name_start = name_len_at + 1;
    let name_bytes = body.get(name_start..name_start.checked_add(name_len)?)?;
    let name = std::str::from_utf8(name_bytes).ok()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Rename `platform_ps5` symbols to `platform_xbsx` in an uncompressed `GFX`/`FWS` movie.
///
/// Rewrites `FrameLabel` (43), `ExportAssets` (56), `SymbolClass` (76) and the ActionScript 3
/// `DoABC` (82) string pool, updating tag and file lengths. Returns `None` when the movie does
/// not contain `platform_ps5` or cannot be parsed cleanly.
fn rename_ps5_to_xbox(movie: &[u8]) -> Option<Vec<u8>> {
    const OLD: &[u8] = b"platform_ps5";
    const NEW: &[u8] = b"platform_xbsx";

    fn replace_all(input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len() + 8);
        let mut i = 0;
        while i < input.len() {
            if input[i..].starts_with(OLD) {
                out.extend_from_slice(NEW);
                i += OLD.len();
            } else {
                out.push(input[i]);
                i += 1;
            }
        }
        out
    }

    fn read_u30(bytes: &[u8], i: &mut usize) -> Option<u32> {
        let mut value = 0u32;
        for shift in 0..5 {
            let byte = *bytes.get(*i)?;
            *i += 1;
            value |= u32::from(byte & 0x7F) << (7 * shift);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn write_u30(mut value: u32, out: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value != 0 {
                out.push(byte | 0x80);
            } else {
                out.push(byte);
                return;
            }
        }
    }

    fn rewrite_id_name_table(body: &[u8]) -> Option<Vec<u8>> {
        if body.len() < 2 {
            return None;
        }
        let count = u16::from_le_bytes([body[0], body[1]]) as usize;
        let mut out = Vec::with_capacity(body.len() + 32);
        out.extend_from_slice(&body[..2]);
        let mut at = 2;
        for _ in 0..count {
            let id = body.get(at..at + 2)?;
            out.extend_from_slice(id);
            at += 2;
            let nul = body.get(at..)?.iter().position(|&b| b == 0)?;
            out.extend_from_slice(&replace_all(&body[at..at + nul]));
            out.push(0);
            at += nul + 1;
        }
        out.extend_from_slice(body.get(at..)?);
        Some(out)
    }

    fn rewrite_abc(abc: &[u8]) -> Option<Vec<u8>> {
        if abc.len() < 4 {
            return None;
        }
        let mut i = 4; // minor and major version
                       // Skip int pool (u30), uint pool (u30), and double pool (8-byte IEEE 754).
        for fixed_width in [0usize, 0, 8] {
            let count = read_u30(abc, &mut i)?;
            for _ in 1..count.max(1) {
                if fixed_width == 8 {
                    i = i.checked_add(8)?;
                    if i > abc.len() {
                        return None;
                    }
                } else {
                    read_u30(abc, &mut i)?;
                }
            }
        }
        let mut out = Vec::with_capacity(abc.len() + 32);
        out.extend_from_slice(abc.get(..i)?);
        let str_count = read_u30(abc, &mut i)?;
        write_u30(str_count, &mut out);
        for _ in 1..str_count.max(1) {
            let len = read_u30(abc, &mut i)? as usize;
            let end = i.checked_add(len)?;
            let replaced = replace_all(abc.get(i..end)?);
            i = end;
            write_u30(u32::try_from(replaced.len()).ok()?, &mut out);
            out.extend_from_slice(&replaced);
        }
        out.extend_from_slice(abc.get(i..)?);
        Some(out)
    }

    if !is_uncompressed_movie(movie) || !movie.windows(OLD.len()).any(|w| w == OLD) {
        return None;
    }
    let rect_bits = usize::from(*movie.get(8)? >> 3);
    let mut at = 8 + (5 + 4 * rect_bits).div_ceil(8) + 4;
    let mut out = Vec::with_capacity(movie.len() + 64);
    out.extend_from_slice(movie.get(..at)?);
    let mut saw_end = false;
    while at < movie.len() {
        let head = movie.get(at..at + 2)?;
        let header = u16::from_le_bytes([head[0], head[1]]);
        at += 2;
        let code = header >> 6;
        let mut len = usize::from(header & 0x3F);
        if len == 0x3F {
            let word = movie.get(at..at + 4)?;
            len = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) as usize;
            at += 4;
        }
        let end = at.checked_add(len)?;
        let body = movie.get(at..end)?;
        at = end;
        let rewritten = match code {
            43 => replace_all(body),
            56 | 76 => rewrite_id_name_table(body)?,
            82 => {
                let nul = body.get(4..)?.iter().position(|&b| b == 0)?;
                let name_end = 4 + nul + 1;
                let mut tag_out = Vec::with_capacity(body.len() + 32);
                tag_out.extend_from_slice(&body[..4]);
                tag_out.extend_from_slice(&replace_all(&body[4..name_end]));
                tag_out.extend_from_slice(&rewrite_abc(&body[name_end..])?);
                tag_out
            }
            _ => body.to_vec(),
        };
        if rewritten.len() < 0x3F {
            out.extend_from_slice(&((code << 6) | rewritten.len() as u16).to_le_bytes());
        } else {
            out.extend_from_slice(&((code << 6) | 0x3F).to_le_bytes());
            out.extend_from_slice(&u32::try_from(rewritten.len()).ok()?.to_le_bytes());
        }
        out.extend_from_slice(&rewritten);
        if code == 0 {
            saw_end = true;
            break;
        }
    }
    if !saw_end {
        return None;
    }
    let total = u32::try_from(out.len()).ok()?;
    out[4..8].copy_from_slice(&total.to_le_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a valid uncompressed `GFX` (SWF v42) from raw `(code, body)` tags.
    fn build_gfx(tags: &[(u16, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GFX\x2a\0\0\0\0");
        // Minimal 1-byte RECT (nbits = 0) + 2-byte frame rate + 2-byte frame count.
        out.extend_from_slice(&[0x00, 0x00, 0x1E, 0x01, 0x00]);
        for &(code, body) in tags {
            if body.len() < 0x3F {
                out.extend_from_slice(&((code << 6) | body.len() as u16).to_le_bytes());
            } else {
                out.extend_from_slice(&((code << 6) | 0x3F).to_le_bytes());
                out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            }
            out.extend_from_slice(body);
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        let len = out.len() as u32;
        out[4..8].copy_from_slice(&len.to_le_bytes());
        out
    }

    /// Build a Scaleform `ExporterInfo` tag body (version 0x0401) for `name`.
    fn exporter_info_body(prefix: &str, name: &str) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&0x0401u16.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&0x000Eu16.to_le_bytes());
        body.push(prefix.len() as u8);
        body.extend_from_slice(prefix.as_bytes());
        body.push(name.len() as u8);
        body.extend_from_slice(name.as_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body
    }

    fn push_u30(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                out.push(b | 0x80);
            } else {
                out.push(b);
                return;
            }
        }
    }

    /// Build a `DoABC` tag (code 82) with the given string pool entries.
    fn do_abc_body(tag_name: &str, strings: &[&str]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&1u32.to_le_bytes()); // flags
        body.extend_from_slice(tag_name.as_bytes());
        body.push(0);
        // ABC minor=16, major=46
        body.extend_from_slice(&16u16.to_le_bytes());
        body.extend_from_slice(&46u16.to_le_bytes());
        // int pool: 2 entries (1 explicit), uint pool: 1 (empty), double pool: 2 (1 explicit)
        push_u30(2, &mut body);
        push_u30(42, &mut body);
        push_u30(1, &mut body);
        push_u30(2, &mut body);
        body.extend_from_slice(&1.5f64.to_le_bytes());
        // string pool
        push_u30((strings.len() + 1) as u32, &mut body);
        for s in strings {
            push_u30(s.len() as u32, &mut body);
            body.extend_from_slice(s.as_bytes());
        }
        // Trailing ABC payload preserved verbatim.
        body.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        body
    }

    /// Build an `ExportAssets` (56) or `SymbolClass` (76) tag body.
    fn id_name_table_body(entries: &[(u16, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(id, name) in entries {
            body.extend_from_slice(&id.to_le_bytes());
            body.extend_from_slice(name.as_bytes());
            body.push(0);
        }
        body
    }

    #[test]
    fn location_layout_matches_engine() {
        assert_eq!(std::mem::offset_of!(Location, kind), 0);
        assert_eq!(std::mem::offset_of!(Location, name), 8);
    }

    #[test]
    fn memory_urls_parse_and_refuse_joined_parent_or_own_urls() {
        assert_eq!(
            parse_memory_url("memory:$00007FF912340000,28148,0:str:00042(12345)"),
            Some((0x0000_7FF9_1234_0000, 28_148, "str:00042(12345)"))
        );
        assert_eq!(
            parse_memory_url("memory:$00000000DEADBEEF,777092"),
            Some((0xDEAD_BEEF, 777_092, ""))
        );
        assert_eq!(parse_memory_url("memory:$0,28148,0:str:00001(1)"), None);
        assert_eq!(parse_memory_url("platform:/scaleform/hud.gfx"), None);
        assert_eq!(
            parse_memory_url("memory:$00007FF912340000,28148,0:oml:hud.gfx"),
            None,
            "our own oml: URLs are never re-inspected as base movies"
        );
        assert_eq!(
            parse_memory_url("memory:$00007FF912340000,28148,0:str:00010(1)/missing.gfx"),
            None,
            "a parent str: URL with a child path joined by DefaultBuildURL is refused"
        );
    }

    #[test]
    fn exporter_info_extracts_movie_name_from_short_and_long_tags() {
        let info = exporter_info_body("", "input_icons");
        let movie = build_gfx(&[(1000, &info)]);
        assert_eq!(exporter_info_name(&movie).as_deref(), Some("input_icons"));

        // FileAttributes (69) before a long-header ExporterInfo with a non-empty prefix.
        let long_name = "a_very_long_scaleform_movie_name_exceeding_sixty_three_bytes_total";
        let long_info = exporter_info_body("ui_", long_name);
        let movie_after_attrs = build_gfx(&[(69, &[0, 0, 0, 0]), (1000, &long_info)]);
        assert_eq!(
            exporter_info_name(&movie_after_attrs).as_deref(),
            Some(long_name)
        );

        let no_info = build_gfx(&[(69, &[0, 0, 0, 0])]);
        assert_eq!(exporter_info_name(&no_info), None);
    }

    #[test]
    fn ps5_movie_symbols_are_renamed_to_xbox_and_idempotent() {
        let info = exporter_info_body("", "input_icons");
        let label = b"platform_ps5_input_icons_Main\0";
        let exports = id_name_table_body(&[
            (1, "platform_ps5.input_icons.Main_Button_30"),
            (2, "platform_ps5.input_icons.Main_Button_31"),
        ]);
        let symbols = id_name_table_body(&[
            (0, "platform_ps5_input_icons_Main"),
            (1, "platform_ps5.input_icons.Main_Button_30"),
        ]);
        // Include a 127-byte string containing `platform_ps5` so renaming grows it to 128 bytes
        // and exercises multi-byte u30 length encoding in the ABC string pool.
        let long_ps5 = format!("platform_ps5.{}", "x".repeat(114));
        assert_eq!(long_ps5.len(), 127);
        let abc = do_abc_body(
            "platform_ps5_frame",
            &[
                "platform_ps5.input_icons.Main_Button_30",
                &long_ps5,
                "plain",
            ],
        );
        let ps5 = build_gfx(&[
            (1000, &info),
            (43, label),
            (56, &exports),
            (76, &symbols),
            (82, &abc),
        ]);

        let renamed = rename_ps5_to_xbox(&ps5).expect("PS5 symbols rename to Xbox");
        assert!(is_uncompressed_movie(&renamed));
        let stated = u32::from_le_bytes([renamed[4], renamed[5], renamed[6], renamed[7]]) as usize;
        assert_eq!(stated, renamed.len());
        assert_eq!(
            &renamed[renamed.len() - 2..],
            &[0, 0],
            "End tag stays 2 bytes"
        );
        assert!(
            !renamed
                .windows(b"platform_ps5".len())
                .any(|w| w == b"platform_ps5"),
            "no platform_ps5 reference remains"
        );
        assert!(renamed
            .windows(b"platform_xbsx.input_icons.Main_Button_30".len())
            .any(|w| w == b"platform_xbsx.input_icons.Main_Button_30"));
        assert!(
            renamed.ends_with(&[0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00]),
            "ABC trailing bytecode stays intact"
        );
        assert!(
            rename_ps5_to_xbox(&renamed).is_none(),
            "renaming an already-Xbox movie is a no-op"
        );

        // Zero-padded RPF-extracted movie is accepted and trimmed; non-zero trailing bytes fail.
        let mut padded = renamed.clone();
        padded.extend_from_slice(&[0u8; 137]);
        assert_eq!(
            prepare_gfx_bytes(padded).expect("zero-padded GFX accepted"),
            renamed
        );
        let mut garbage = renamed;
        garbage.push(0xFF);
        assert!(prepare_gfx_bytes(garbage).is_err());

        // Compressed CFX movies pass through untouched.
        let cfx = b"CFX\x2a\x40\x00\x00\x00\x78\x9c\x03\x00\x00\x00\x00\x01".to_vec();
        assert_eq!(
            prepare_gfx_bytes(cfx.clone()).expect("CFX passes through"),
            cfx
        );
    }

    #[test]
    fn stream_gfx_resolution_honors_load_order_subpaths_and_refuses_traversal() {
        let scratch = tempfile::tempdir().expect("scratch folder");
        let dir = scratch.path();
        let write = |mod_name: &str, rel: &str, data: &[u8]| {
            let p = dir.join("mods").join(mod_name).join("stream").join(rel);
            std::fs::create_dir_all(p.parent().expect("parent")).expect("dir");
            std::fs::write(&p, data).expect("write");
        };
        write("a-base", "input_icons.gfx", b"first");
        write("a-base", "ui/panel.gfx", b"nested-a");
        write("a-base", "panel.gfx", b"flat-a");
        write("b-override", "input_icons.gfx", b"second");
        write("c-parked.disabled", "input_icons.gfx", b"parked");

        let mods = hook::mods_in_order(dir);
        for req in [
            "input_icons",
            "input_icons.gfx",
            "ui/input_icons.gfx",
            "platform:/scaleform/INPUT_ICONS.swf",
        ] {
            let (stem, path) = resolve_stream_gfx(&mods, req).expect("input_icons resolves");
            assert_eq!(stem, "input_icons");
            assert_eq!(std::fs::read(&path).expect("read"), b"second");
        }

        // Subpath preferred over flat inside the same mod when requested with a folder.
        let (stem, path) = resolve_stream_gfx(&mods, "ui/panel.gfx").expect("subpath resolves");
        assert_eq!(stem, "panel");
        assert_eq!(std::fs::read(&path).expect("read"), b"nested-a");

        // Traversal and host drive paths are refused.
        for bad in [
            "../input_icons.gfx",
            "ui/../../input_icons.gfx",
            "C:/Windows/win.ini",
            "memory:$1234,56,0:str:0",
        ] {
            assert!(resolve_stream_gfx(&mods, bad).is_none(), "refused {bad}");
        }
    }

    #[test]
    fn string_assign_call_is_extracted_from_build_url_code() {
        // Mirrors the exact call site at 0x141A300BA -> 0x140EBBA60.
        let func_addr = 0x1_41A3_0040usize;
        let mut code = vec![0x90u8; 0x90];
        code[..BUILD_URL_HEAD.len()].copy_from_slice(&BUILD_URL_HEAD);
        let at = 0x7A;
        code[at..at + ASSIGN_CALL_PREFIX.len()].copy_from_slice(&ASSIGN_CALL_PREFIX);
        let disp: i32 = -0x00B7_4665;
        code[at + ASSIGN_CALL_PREFIX.len()..at + ASSIGN_CALL_PREFIX.len() + 4]
            .copy_from_slice(&disp.to_le_bytes());
        assert_eq!(
            extract_string_assign_call(func_addr, &code),
            Some(0x1_40EB_BA60)
        );
        assert_eq!(extract_string_assign_call(func_addr, &[0x90; 64]), None);
    }

    #[test]
    fn override_replaces_existing_movies_and_adds_new_movies_from_stream() {
        let scratch = tempfile::tempdir().expect("scratch folder");
        let dir = scratch.path();
        let ps5_icons = build_gfx(&[
            (1000, &exporter_info_body("", "input_icons")),
            (
                76,
                &id_name_table_body(&[(1, "platform_ps5.input_icons.Main_Button_30")]),
            ),
        ]);
        let new_overlay = build_gfx(&[(1000, &exporter_info_body("", "my_custom_overlay"))]);

        let write = |mod_name: &str, name: &str, data: &[u8]| {
            let p = dir.join("mods").join(mod_name).join("stream").join(name);
            std::fs::create_dir_all(p.parent().expect("parent")).expect("dir");
            std::fs::write(&p, data).expect("write");
        };
        write("a-hud", "my_custom_overlay.gfx", &new_overlay);
        write("b-dualsense", "input_icons.gfx", &ps5_icons);
        let mods = hook::mods_in_order(dir);

        // 1. Existing top-level movie (kind == 0) is replaced by stream/input_icons.gfx, and
        //    its PS5 symbols are renamed to Xbox in memory.
        let tag = "str:00099(4242)";
        let orig_url = format!("memory:$00007FF000100000,28148,0:{tag}");
        let (stem, pinned_0, mode) =
            resolve_movie_override(0, Some(&orig_url), Some(&orig_url), &mods, |addr, len| {
                assert_eq!((addr, len), (0x7FF0_0010_0000, 28_148));
                Some("input_icons".to_owned())
            })
            .expect("existing top-level movie replaced");
        assert_eq!((stem.as_str(), mode), ("input_icons", "replace"));
        assert!(pinned_0
            .windows(b"platform_xbsx.input_icons.Main_Button_30".len())
            .any(|w| w == b"platform_xbsx.input_icons.Main_Button_30"));

        // 2. Later loadMovie (kind == 3) via an alias resolved to the same memory:$ URL reuses
        //    the remembered name and returns the exact same pinned buffer address.
        let (stem3, pinned_3, mode3) = resolve_movie_override(
            3,
            Some("gamepad_icons.gfx"),
            Some(&orig_url),
            &mods,
            |_, _| panic!("stored movie lookup should answer without re-inspecting"),
        )
        .expect("aliased child load replaced");
        assert_eq!((stem3.as_str(), mode3), ("input_icons", "replace"));
        assert_eq!(pinned_3.as_ptr(), pinned_0.as_ptr());

        // 3. Brand-new movie loaded via loadMovie (kind == 3) or ImportAssets (kind == 1) when
        //    not present in any RPF (DefaultBuildURL joined the parent str: URL).
        let joined_new = format!("memory:$00007FF000100000,28148,0:{tag}/my_custom_overlay.gfx");
        for kind in [1u32, 3u32] {
            let (stem_n, pinned_n, mode_n) = resolve_movie_override(
                kind,
                Some("my_custom_overlay.gfx"),
                Some(&joined_new),
                &mods,
                |_, _| panic!("new movie must not inspect parent URL"),
            )
            .expect("new stream movie added");
            assert_eq!((stem_n.as_str(), mode_n), ("my_custom_overlay", "new"));
            assert_eq!(pinned_n, new_overlay.as_slice());
        }

        // 4. Direct top-level load (kind == 0) of a brand-new movie by filename.
        let (stem_top, pinned_top, mode_top) = resolve_movie_override(
            0,
            Some("my_custom_overlay.gfx"),
            Some("my_custom_overlay.gfx"),
            &mods,
            |_, _| None,
        )
        .expect("new top-level movie added");
        assert_eq!((stem_top.as_str(), mode_top), ("my_custom_overlay", "new"));
        assert_eq!(pinned_top, new_overlay.as_slice());

        // 5. Unmodded missing child under a modded parent URL must NOT accidentally serve parent.
        let joined_missing = format!("memory:$00007FF000100000,28148,0:{tag}/missing_child.gfx");
        assert!(resolve_movie_override(
            3,
            Some("missing_child.gfx"),
            Some(&joined_missing),
            &mods,
            |_, _| Some("input_icons".to_owned()),
        )
        .is_none());
    }

    /// Fake Scaleform `StringData` block (`size` u64, `refcount` u32, NUL-terminated text at +12),
    /// 8-byte aligned so masking the low 2 flag bits always recovers the base address.
    fn fake_scaleform_string(text: &str) -> Vec<u64> {
        let mut bytes = Vec::with_capacity(STRING_TEXT_OFFSET + text.len() + 1);
        bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
        bytes.push(0);
        while bytes.len() % 8 != 0 {
            bytes.push(0);
        }
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| u64::from_le_bytes(*c))
            .collect()
    }

    #[test]
    fn build_url_hook_reads_flagged_scaleform_strings_and_assigns_memory_url() {
        use std::ffi::CStr;

        // Allocate an aligned 4-byte-boundary Scaleform string block and verify low flag bits mask.
        let req_block = fake_scaleform_string("new_hud_widget.gfx");
        let req_word = (req_block.as_ptr() as usize) | 0x3;
        assert_eq!(
            read_scaleform_string(req_word).as_deref(),
            Some("new_hud_widget.gfx")
        );
        assert_eq!(read_scaleform_string(0), None);
        assert_eq!(read_scaleform_string(0x3), None);

        let scratch = tempfile::tempdir().expect("scratch folder");
        let dir = scratch.path();
        let mod_movie = build_gfx(&[(1000, &exporter_info_body("", "new_hud_widget"))]);
        let mod_path = dir
            .join("mods")
            .join("custom-ui")
            .join("stream")
            .join("new_hud_widget.gfx");
        std::fs::create_dir_all(mod_path.parent().expect("parent")).expect("dir");
        std::fs::write(&mod_path, &mod_movie).expect("write");

        unsafe extern "system" fn fake_original(
            _this: *mut c_void,
            out: *mut usize,
            loc: *const Location,
        ) {
            unsafe { *out = (*loc).name };
        }
        unsafe extern "system" fn fake_assign(out: *mut usize, text: *const c_char) {
            let s = unsafe { CStr::from_ptr(text) }
                .to_string_lossy()
                .into_owned();
            let leaked = Box::leak(fake_scaleform_string(&s).into_boxed_slice());
            unsafe { *out = leaked.as_ptr() as usize };
        }

        let loc = Location {
            kind: 3,
            name: req_word,
        };
        let mut out_word: usize = 0;
        unsafe {
            handle_build_url(
                std::ptr::null_mut(),
                &mut out_word,
                &loc,
                fake_original,
                Some(fake_assign),
                Some(dir),
            );
        }
        let assigned = read_scaleform_string(out_word).expect("assigned memory:$ URL");
        assert!(
            assigned.starts_with("memory:$") && assigned.ends_with(":oml:new_hud_widget.gfx"),
            "unexpected assigned URL: {assigned}"
        );
        // Verify the assigned pointer actually holds our movie bytes.
        let rest = assigned
            .strip_prefix("memory:$")
            .expect("prefix")
            .split_once(':')
            .expect("tag")
            .0;
        let mut parts = rest.split(',');
        let ptr = usize::from_str_radix(parts.next().expect("addr"), 16).expect("hex");
        let len: usize = parts.next().expect("len").parse().expect("dec");
        let served = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
        assert_eq!(served, mod_movie.as_slice());
    }
}
