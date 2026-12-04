//! Cross-platform normalization and redirection of on-disk and virtual-drive paths for the
//! `files/` overlay layer (`CreateFileW`, `GetFileAttributes*`, DirectStorage `OpenFile`).

use std::path::Path;

/// Parsed host or virtual-drive path relative to the game build root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameFilePath {
    /// Original root prefix to preserve when constructing the redirected path (e.g. `G:\` or host root).
    pub root_prefix: String,
    /// Normalized lowercase relative path under the game root (`/`-separated, no leading slash).
    pub relative: String,
    /// Whether the caller used backslashes as its primary path separator.
    pub uses_backslash: bool,
}

/// Extract a game-root-relative path from an OS or virtual-drive path (`G:\.\data\...` or `<game_dir>\...`).
///
/// Refuses traversal (`..`), paths already inside `mods/` (preventing recursive redirection), and
/// paths outside the game root.
pub fn parse_game_file_path(raw: &str, game_dir: &Path) -> Option<GameFilePath> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 || trimmed.contains('\0') {
        return None;
    }
    let uses_backslash = trimmed.contains('\\') || !trimmed.contains('/');
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);

    // 1. Check whether the path starts with `game_dir` on the host filesystem.
    let host_dir = game_dir.to_string_lossy();
    let host_norm = normalize_host_prefix(&host_dir);
    let stripped_norm = stripped.replace('\\', "/");
    let stripped_lower = stripped_norm.to_ascii_lowercase();
    let host_lower = host_norm.to_ascii_lowercase();

    let (root_prefix, tail) = if let Some(rest) = stripped_lower.strip_prefix(&host_lower) {
        if rest.is_empty() || rest.starts_with('/') {
            let prefix = if uses_backslash {
                format!("{}\\", host_dir.trim_end_matches(['\\', '/']))
            } else {
                format!("{}/", host_norm.trim_end_matches('/'))
            };
            (prefix, &stripped_norm[host_norm.len()..])
        } else {
            return None;
        }
    } else if let Some((prefix_raw, rest)) = split_virtual_xbox_drive(&stripped_norm) {
        // Xbox GDK titles address the game root on `G:\`, `D:\`, or RAGE's `xg:\` / `xd:\` prefixes.
        let prefix = if uses_backslash {
            format!("{prefix_raw}:\\")
        } else {
            format!("{prefix_raw}:/")
        };
        (prefix, rest)
    } else if !stripped_norm.starts_with('/') && !stripped_norm.contains(':') {
        // Plain relative path from the game root (e.g. `data/ttdb/ui/platform.ttpf`).
        (String::new(), stripped_norm.as_str())
    } else {
        return None;
    };

    let relative = normalize_relative(tail)?;
    // Never redirect paths inside `mods/` or `.openrage/` (prevents recursion and preserves originals).
    if relative == "mods"
        || relative.starts_with("mods/")
        || relative == ".openrage"
        || relative.starts_with(".openrage/")
    {
        return None;
    }
    Some(GameFilePath {
        root_prefix,
        relative,
        uses_backslash,
    })
}

/// Build the redirected path pointing at `<mod_rel_from_game_dir>` while keeping the caller's root namespace.
///
/// For example, `G:\.\data\ttdb\ui\platform.ttpf` redirects to
/// `G:\mods\dualsense\files\data\ttdb\ui\platform.ttpf`, so emulator virtual drives resolve it
/// identically to host paths.
pub fn rewrite_with_root(parsed: &GameFilePath, mod_rel_from_game_dir: &str) -> String {
    let body = if parsed.uses_backslash {
        mod_rel_from_game_dir.replace('/', "\\")
    } else {
        mod_rel_from_game_dir.replace('\\', "/")
    };
    format!("{}{}", parsed.root_prefix, body)
}

/// Virtual title-package drive prefixes mapped to the build root by Xbox GDK / RAGE (`G:`, `D:`, `xg:`, `xd:`).
fn split_virtual_xbox_drive(path: &str) -> Option<(&str, &str)> {
    let (prefix, rest) = path.split_once(":/")?;
    if prefix.eq_ignore_ascii_case("g")
        || prefix.eq_ignore_ascii_case("d")
        || prefix.eq_ignore_ascii_case("xg")
        || prefix.eq_ignore_ascii_case("xd")
    {
        return Some((prefix, rest));
    }
    None
}

fn normalize_host_prefix(path: &str) -> String {
    path.strip_prefix(r"\\?\")
        .unwrap_or(path)
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_owned()
}

/// Collapse `.` segments and empty slashes, reject `..`, and lowercase to ASCII.
fn normalize_relative(tail: &str) -> Option<String> {
    let mut parts = Vec::new();
    for seg in tail.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return None;
        }
        parts.push(seg.to_ascii_lowercase());
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_xbox_virtual_drive_and_host_paths_preserving_namespace() {
        let game = Path::new(r"K:\Games\gtavi");

        let parsed = parse_game_file_path(r"G:\.\data\ttdb\ui\platform.ttpf", game)
            .expect("G: virtual path parsed");
        assert_eq!(parsed.relative, "data/ttdb/ui/platform.ttpf");
        assert_eq!(
            rewrite_with_root(&parsed, "mods/dualsense/files/data/ttdb/ui/platform.ttpf"),
            r"G:\mods\dualsense\files\data\ttdb\ui\platform.ttpf"
        );

        let xg = parse_game_file_path(r"xg:\data\ttdb\ui\platform.ttpf", game)
            .expect("xg: RAGE Xbox prefix parsed");
        assert_eq!(xg.relative, "data/ttdb/ui/platform.ttpf");
        assert_eq!(
            rewrite_with_root(&xg, "mods/dualsense/files/data/ttdb/ui/platform.ttpf"),
            r"xg:\mods\dualsense\files\data\ttdb\ui\platform.ttpf"
        );

        let host = parse_game_file_path(r"\\?\K:\Games\gtavi\movies\Intro.BK2", game)
            .expect("host extended path parsed");
        assert_eq!(host.relative, "movies/intro.bk2");
        assert_eq!(
            rewrite_with_root(&host, "mods/intro/files/movies/intro.bk2"),
            r"K:\Games\gtavi\mods\intro\files\movies\intro.bk2"
        );

        let rel =
            parse_game_file_path("data/ttdb/ui/platform.ttpf", game).expect("relative path parsed");
        assert_eq!(rel.relative, "data/ttdb/ui/platform.ttpf");
        assert_eq!(
            rewrite_with_root(&rel, "mods/dualsense/files/data/ttdb/ui/platform.ttpf"),
            "mods/dualsense/files/data/ttdb/ui/platform.ttpf"
        );
    }

    #[test]
    fn refuses_traversal_external_drives_and_mods_recursion() {
        let game = Path::new(r"K:\Games\gtavi");
        for rejected in [
            r"C:\Windows\System32\kernel32.dll",
            r"G:\..\secret.bin",
            r"G:\mods\dualsense\files\data\ttdb\ui\platform.ttpf",
            r"K:\Games\gtavi\mods\a\data\x.meta",
            r"K:\Games\gtavi\.openrage\originals\data.rpf",
            r"K:\Games\gtavi-other\data.rpf",
        ] {
            assert!(
                parse_game_file_path(rejected, game).is_none(),
                "expected refusal for {rejected}"
            );
        }
    }
}
