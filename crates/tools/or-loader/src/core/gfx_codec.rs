//! Pure cross-platform Scaleform `.gfx`/`.swf` inspection, `memory:$` URL parsing, stream-name
//! normalization, and in-memory `platform_ps5` -> `platform_xbsx` symbol rewriting.

/// Upper bound on an in-memory movie size accepted from a `memory:$` URL.
pub const MAX_MOVIE_BYTES: usize = 64 << 20;
/// Marker unique to the Xbox input-icons movie when `ExporterInfo` is absent.
pub const XBOX_INPUT_ICONS_MARK: &[u8] = b"platform_xbsx.input_icons.Main";

/// Parse `memory:$<hex_addr>,<dec_len>[,<flags>][:<tag>]` into `(address, len, tag)`.
///
/// Rejects URLs where `DefaultBuildURL` appended a child path onto a `str:` parent URL and
/// ignores our own `oml:` URLs so they are never misidentified as base-game movies.
pub fn parse_memory_url(text: &str) -> Option<(usize, usize, &str)> {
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

/// Normalize a Scaleform movie request into `(optional_subpath_without_ext, lowercase_stem)`.
pub fn parse_stream_request(request: &str) -> Option<(Option<String>, String)> {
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

/// Validate a `.gfx`/`.swf` movie and rewrite PS5 symbol prefixes (`platform_ps5` -> `platform_xbsx`).
///
/// # Errors
///
/// Refused when the bytes lack a valid `GFX`, `CFX`, `FWS`, or `CWS` header or carry non-zero
/// trailing garbage past an uncompressed header's stated length.
pub fn prepare_gfx_bytes(mut raw: Vec<u8>) -> Result<Vec<u8>, String> {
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
pub fn is_uncompressed_movie(bytes: &[u8]) -> bool {
    if bytes.len() < 8 || !matches!(&bytes[..3], b"GFX" | b"FWS") {
        return false;
    }
    let stated = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    stated >= 8 && stated <= bytes.len()
}

/// Extract the SWF movie name from Scaleform's `ExporterInfo` tag (code 1000), if present.
pub fn exporter_info_name(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 12 || !matches!(&bytes[..3], b"GFX" | b"FWS") {
        return None;
    }
    let rect_bits = usize::from(bytes[8] >> 3);
    let frame_len = (5 + 4 * rect_bits).div_ceil(8) + 4;
    let mut at = 8 + frame_len;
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

fn parse_exporter_info(body: &[u8]) -> Option<String> {
    if body.len() < 6 {
        return None;
    }
    let version = u16::from_le_bytes([body[0], body[1]]);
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
pub fn rename_ps5_to_xbox(movie: &[u8]) -> Option<Vec<u8>> {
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
        let mut i = 4;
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
pub(crate) mod test_helpers {
    /// Build a valid uncompressed `GFX` (SWF v42) from raw `(code, body)` tags.
    pub fn build_gfx(tags: &[(u16, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GFX\x2a\0\0\0\0");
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
    pub fn exporter_info_body(prefix: &str, name: &str) -> Vec<u8> {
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

    /// Build an `ExportAssets` (56) or `SymbolClass` (76) tag body.
    pub fn id_name_table_body(entries: &[(u16, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(id, name) in entries {
            body.extend_from_slice(&id.to_le_bytes());
            body.extend_from_slice(name.as_bytes());
            body.push(0);
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::{build_gfx, exporter_info_body, id_name_table_body};
    use super::*;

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

    fn do_abc_body(tag_name: &str, strings: &[&str]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(tag_name.as_bytes());
        body.push(0);
        body.extend_from_slice(&16u16.to_le_bytes());
        body.extend_from_slice(&46u16.to_le_bytes());
        push_u30(2, &mut body);
        push_u30(42, &mut body);
        push_u30(1, &mut body);
        push_u30(2, &mut body);
        body.extend_from_slice(&1.5f64.to_le_bytes());
        push_u30((strings.len() + 1) as u32, &mut body);
        for s in strings {
            push_u30(s.len() as u32, &mut body);
            body.extend_from_slice(s.as_bytes());
        }
        body.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        body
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
            None
        );
        assert_eq!(
            parse_memory_url("memory:$00007FF912340000,28148,0:str:00010(1)/missing.gfx"),
            None
        );
    }

    #[test]
    fn exporter_info_extracts_movie_name_from_short_and_long_tags() {
        let info = exporter_info_body("", "input_icons");
        let movie = build_gfx(&[(1000, &info)]);
        assert_eq!(exporter_info_name(&movie).as_deref(), Some("input_icons"));

        let long_name = "a_very_long_scaleform_movie_name_exceeding_sixty_three_bytes_total";
        let long_info = exporter_info_body("ui_", long_name);
        let movie_after_attrs = build_gfx(&[(69, &[0, 0, 0, 0]), (1000, &long_info)]);
        assert_eq!(
            exporter_info_name(&movie_after_attrs).as_deref(),
            Some(long_name)
        );
        assert_eq!(exporter_info_name(&build_gfx(&[(69, &[0, 0, 0, 0])])), None);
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
        assert_eq!(&renamed[renamed.len() - 2..], &[0, 0]);
        assert!(!renamed
            .windows(b"platform_ps5".len())
            .any(|w| w == b"platform_ps5"));
        assert!(renamed
            .windows(b"platform_xbsx.input_icons.Main_Button_30".len())
            .any(|w| w == b"platform_xbsx.input_icons.Main_Button_30"));
        assert!(renamed.ends_with(&[0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x00]));
        assert!(rename_ps5_to_xbox(&renamed).is_none());

        let mut padded = renamed.clone();
        padded.extend_from_slice(&[0u8; 137]);
        assert_eq!(prepare_gfx_bytes(padded).expect("padded GFX ok"), renamed);
        let mut garbage = renamed;
        garbage.push(0xFF);
        assert!(prepare_gfx_bytes(garbage).is_err());

        let cfx = b"CFX\x2a\x40\x00\x00\x00\x78\x9c\x03\x00\x00\x00\x00\x01".to_vec();
        assert_eq!(prepare_gfx_bytes(cfx.clone()).expect("CFX ok"), cfx);
    }

    #[test]
    fn stream_request_parser_strips_devices_extensions_and_refuses_traversal() {
        assert_eq!(
            parse_stream_request("platform:/scaleform/INPUT_ICONS.swf"),
            Some((
                Some("scaleform/input_icons".to_owned()),
                "input_icons".to_owned()
            ))
        );
        assert_eq!(
            parse_stream_request("input_icons.gfx"),
            Some((None, "input_icons".to_owned()))
        );
        for bad in [
            "../evil.gfx",
            "C:/Windows/win.ini",
            "memory:$1234,56,0:str:0",
            "",
        ] {
            assert!(parse_stream_request(bad).is_none(), "refused {bad}");
        }
    }
}
