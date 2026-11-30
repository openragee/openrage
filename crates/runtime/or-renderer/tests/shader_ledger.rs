//! Every shader module the renderer and the app make from OpenRage's own text, held to a ledger: an overlay, another mode, a host utility, the studio, or a debt that names the game program replacing it and the row that deletes it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// What the editor draws that no game draws, after the frame.
    Overlay,
    /// Wireframe, Solid, Material and the channel views.
    OtherMode,
    /// Moves or counts data and decides no colour of a surface.
    HostUtility,
    /// What a model stands in when it is viewed alone, which no game draws.
    #[allow(dead_code)]
    Studio,
    /// Hand-written work a game program does, with that program and the row that deletes it.
    Debt {
        replaced_by: &'static str,
        row: &'static str,
    },
}

/// One place a module is made: the file, the text handed to the call, and what the module is.
struct Entry {
    file: &'static str,
    text: &'static str,
    what: &'static str,
    kind: Kind,
}

const fn entry(file: &'static str, text: &'static str, what: &'static str, kind: Kind) -> Entry {
    Entry {
        file,
        text,
        what,
        kind,
    }
}

const fn debt(replaced_by: &'static str, row: &'static str) -> Kind {
    Kind::Debt { replaced_by, row }
}

const VIEWPORT: &str = "crates/runtime/or-renderer/src/viewport.rs";
const BUILD: &str = "crates/runtime/or-renderer/src/viewport/build.rs";
const METER: &str = "crates/runtime/or-renderer/src/viewport/meter.rs";
const POST: &str = "crates/runtime/or-renderer/src/viewport/post.rs";
const STENCIL: &str = "crates/runtime/or-renderer/src/stencil/mod.rs";
const CARDS: &str = "crates/runtime/or-renderer/src/world/cards.rs";
const CARDS_BAKE: &str = "crates/runtime/or-renderer/src/world/cards_bake.rs";
const WORLD_WATER: &str = "crates/runtime/or-renderer/src/world/water.rs";
const WORLD_PIPELINES: &str = "crates/runtime/or-renderer/src/world/pipelines.rs";
const PLAIN_SKY: &str = "crates/runtime/or-renderer/src/world/plain_sky.rs";
const SHADOW_TERRAIN: &str = "crates/runtime/or-renderer/src/world/shadow_terrain.rs";
const SKY_STARS: &str = "crates/runtime/or-renderer/src/game_shaders/sky_stars.rs";
const SKY_VIEW: &str = "crates/runtime/or-renderer/src/game_shaders/sky_view.rs";
const ROOM_MASK: &str = "crates/runtime/or-renderer/src/game_shaders/room_mask.rs";
const GRADE: &str = "crates/runtime/or-renderer/src/game_shaders/grade.rs";
const MESHLETS: &str = "crates/runtime/or-renderer/src/game_shaders/meshlets.rs";
const FORWARD: &str = "crates/runtime/or-renderer/src/game_shaders/meshlets/forward.rs";
const TRACE: &str = "crates/runtime/or-renderer/src/game_shaders/trace/pass.rs";

const FRAME_LIGHT: &str = "the frame-light branch";

/// Every module made from OpenRage's own text, by the file of the call and the text it is handed.
const LEDGER: &[Entry] = &[
    entry(
        VIEWPORT,
        "LINE_SHADER",
        "lines that read the depth and never write it",
        Kind::Overlay,
    ),
    entry(
        BUILD,
        "LINE_SHADER",
        "the grid, the axes and the lines of a bound",
        Kind::Overlay,
    ),
    entry(
        BUILD,
        "MESH_SHADER",
        "Wireframe, Solid, Material and the channel views of a drawable",
        Kind::OtherMode,
    ),
    entry(
        METER,
        "SHADER",
        "the lit frame's luminance counted into bins, which GTA VI's exposure is metered on",
        debt("GTA VI's own metering programs", "R74a"),
    ),
    entry(
        POST,
        "module(part)",
        "GTA VI's temporal pass, bloom and sharpen",
        debt("GTA VI's own post programs", "R74a"),
    ),
    entry(
        STENCIL,
        "\"water_plane.wgsl\"",
        "a water plane no frame reaches",
        debt("nothing: no frame draws it", "R74a"),
    ),
    entry(
        STENCIL,
        "WATER_PLANE_WGSL",
        "a water plane no frame reaches",
        debt("nothing: no frame draws it", "R74a"),
    ),
    entry(
        CARDS,
        "CARDS_SHADER",
        "GTA VI's far stand-in cards",
        debt("GTA VI's own far-level programs", "R74a"),
    ),
    entry(
        CARDS_BAKE,
        "source",
        "the bake of the far stand-in cards",
        debt("GTA VI's own far-level programs", "R74a"),
    ),
    entry(
        WORLD_WATER,
        "WATER_SHADER",
        "GTA VI's water",
        debt("GTA VI's own water programs", "R74a"),
    ),
    entry(
        WORLD_PIPELINES,
        "match tabled { true => super::shader::tabled().into(), false => WORLD_SHADER.into(), }",
        "the world's families, G-buffer, cast, glow and blended stages",
        debt("each material's own program", "R74a"),
    ),
    entry(
        PLAIN_SKY,
        "shader()",
        "the GTA V world's gradient sky, sun disc and far-light sprites",
        debt("the game's sky dome and its light programs", "R74a"),
    ),
    entry(
        SHADOW_TERRAIN,
        "format!(\"{FULL}{stage}\")",
        "the terrain's shadow past the cascades",
        debt("GTA VI's own shadow programs", "R74a"),
    ),
    entry(
        SKY_STARS,
        "SHADER",
        "GTA VI's stars",
        debt("GTA VI's own sky programs", "R74a"),
    ),
    entry(
        SKY_STARS,
        "DISC_SHADER",
        "GTA VI's sun and moon discs",
        debt("GTA VI's own sky programs", "R74a"),
    ),
    entry(
        SKY_VIEW,
        "SHADER",
        "GTA VI's sky as a table",
        debt("GTA VI's own sky programs", "R74a"),
    ),
    entry(
        ROOM_MASK,
        "SHADER",
        "the rooms a light is kept to",
        debt("GTA VI's own light programs", "R74a"),
    ),
    entry(
        GRADE,
        "SHADER",
        "GTA VI's grade",
        debt("GTA VI's own post programs", "R74a"),
    ),
    entry(
        MESHLETS,
        "RESOLVE",
        "a GTA VI model's targets lit, metered and toned",
        debt("GTA VI's lighting, exposure and tone programs", FRAME_LIGHT),
    ),
    entry(
        FORWARD,
        "source",
        "a GTA VI model's lit frame, and its tone onto the screen",
        debt("GTA VI's lighting, exposure and tone programs", FRAME_LIGHT),
    ),
    entry(
        TRACE,
        "rays_program()",
        "the rays of a GTA VI model's traced shadow, after the hand-written light of its frame",
        debt("GTA VI's lighting and shadow-resolve programs", FRAME_LIGHT),
    ),
    entry(
        TRACE,
        "mask_program()",
        "each ray's walk read back into the mask of a traced shadow",
        Kind::HostUtility,
    ),
];

/// The debts as they are pinned: a debt entered in the ledger and not here fails, and so does one here that the ledger lost.
const PINNED_DEBTS: &[(&str, &str, &str)] = &[
    (METER, "SHADER", "R74a"),
    (POST, "module(part)", "R74a"),
    (STENCIL, "\"water_plane.wgsl\"", "R74a"),
    (STENCIL, "WATER_PLANE_WGSL", "R74a"),
    (CARDS, "CARDS_SHADER", "R74a"),
    (CARDS_BAKE, "source", "R74a"),
    (WORLD_WATER, "WATER_SHADER", "R74a"),
    (
        WORLD_PIPELINES,
        "match tabled { true => super::shader::tabled().into(), false => WORLD_SHADER.into(), }",
        "R74a",
    ),
    (PLAIN_SKY, "shader()", "R74a"),
    (SHADOW_TERRAIN, "format!(\"{FULL}{stage}\")", "R74a"),
    (SKY_STARS, "SHADER", "R74a"),
    (SKY_STARS, "DISC_SHADER", "R74a"),
    (SKY_VIEW, "SHADER", "R74a"),
    (ROOM_MASK, "SHADER", "R74a"),
    (GRADE, "SHADER", "R74a"),
    (MESHLETS, "RESOLVE", FRAME_LIGHT),
    (FORWARD, "source", FRAME_LIGHT),
    (TRACE, "rays_program()", FRAME_LIGHT),
];

/// Text a call parses that is no text of OpenRage's: the file, the text handed to the call, and whose it is.
const GAME_TEXT: &[(&str, &str, &str)] = &[(
    MESHLETS,
    "text",
    "a stage translated from the user's install, read from the file a debugging variable names",
)];

/// The calls that make a module from text, or name a file of such text.
const MARKERS: &[&str] = &[
    "ShaderSource::Wgsl",
    "ShaderSource::Glsl",
    "front::wgsl::",
    "front::glsl::",
    "include_wgsl!",
    "include_str!",
];

/// A place a module is made from text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Site {
    file: String,
    text: String,
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the crate is three folders below the repository")
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// `source` with the inside of every comment, string and character blanked, byte for byte, so that a brace or a marker found in it is code.
fn code_of(source: &str) -> Vec<u8> {
    let bytes = source.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for b in &mut out[from..to.min(bytes.len())] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    };
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |n| i + n);
            blank(&mut out, i, end);
            i = end;
        } else if rest.starts_with(b"/*") {
            let end = find(bytes, i + 2, b"*/").map_or(bytes.len(), |n| n + 2);
            blank(&mut out, i, end);
            i = end;
        } else if let Some(hashes) = raw_string(rest) {
            let open = i + rest.iter().position(|&b| b == b'"').unwrap_or(0) + 1;
            let mut close = vec![b'"'];
            close.extend(std::iter::repeat_n(b'#', hashes));
            let end = find(bytes, open, &close).unwrap_or(bytes.len());
            blank(&mut out, open, end);
            i = end + close.len();
        } else if rest[0] == b'"' {
            let mut end = i + 1;
            while end < bytes.len() && bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            blank(&mut out, i + 1, end);
            i = end + 1;
        } else if rest[0] == b'\'' {
            // A character, not a lifetime, closes within a few bytes.
            let close = match rest.get(1) {
                Some(b'\\') => rest
                    .iter()
                    .skip(2)
                    .take(10)
                    .position(|&b| b == b'\'')
                    .map(|n| n + 2),
                Some(_) => (1..=4)
                    .find(|&n| {
                        rest.get(n + 1) == Some(&b'\'') && source.is_char_boundary(i + n + 1)
                    })
                    .map(|n| n + 1),
                None => None,
            };
            match close {
                Some(n)
                    if std::str::from_utf8(&rest[1..n])
                        .is_ok_and(|s| s.starts_with('\\') || s.chars().count() == 1) =>
                {
                    blank(&mut out, i + 1, i + n);
                    i += n + 1;
                }
                _ => i += 1,
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The hashes of a raw string that `rest` opens, if it opens one.
fn raw_string(rest: &[u8]) -> Option<usize> {
    let after = rest
        .strip_prefix(b"r")
        .or_else(|| rest.strip_prefix(b"br"))?;
    let hashes = after.iter().take_while(|&&b| b == b'#').count();
    (after.get(hashes) == Some(&b'"')).then_some(hashes)
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    (from..bytes.len().saturating_sub(needle.len() - 1)).find(|&n| bytes[n..].starts_with(needle))
}

/// The index past the bracket that closes the one opened at `open`.
fn closed(code: &[u8], open: usize) -> usize {
    let (up, down) = match code[open] {
        b'(' => (b'(', b')'),
        _ => (b'{', b'}'),
    };
    let mut depth = 0usize;
    for (n, &b) in code.iter().enumerate().skip(open) {
        if b == up {
            depth += 1;
        } else if b == down {
            depth -= 1;
            if depth == 0 {
                return n + 1;
            }
        }
    }
    code.len()
}

/// What `#[cfg(test)]` marks in a file: the modules it declares in files of their own, each by its name or by the path it states, and the spans of the items it holds in this one.
// Test-only modules are excluded by rule: a module built for tests alone reaches no frame a user sees.
fn test_only(source: &str, code: &[u8]) -> (Vec<(String, Option<String>)>, Vec<(usize, usize)>) {
    let (mut modules, mut spans) = (Vec::new(), Vec::new());
    let mut from = 0;
    while let Some(at) = find(code, from, b"#[cfg(test)]") {
        from = at + 1;
        // The item the attribute marks ends at the first `;` or at the brace that closes its first `{`.
        let Some(stop) = (at..code.len()).find(|&n| code[n] == b';' || code[n] == b'{') else {
            continue;
        };
        if code[stop] == b'{' {
            spans.push((at, closed(code, stop)));
            continue;
        }
        let item = String::from_utf8_lossy(&code[at..stop]);
        let mut words = item.split_whitespace().skip_while(|w| *w != "mod");
        if let (Some(_), Some(name)) = (words.next(), words.next()) {
            // A string is blanked in the code, so a stated path is read from the source.
            let stated = source[at..stop].split("#[path").nth(1).and_then(|rest| {
                let mut quoted = rest.split('"');
                quoted.next()?;
                quoted.next().map(str::to_string)
            });
            modules.push((name.to_string(), stated));
        }
        spans.push((at, stop + 1));
    }
    (modules, spans)
}

/// Every place the files under `roots` make a module from text, outside what is built for tests alone.
fn sites(repository: &Path, roots: &[&str]) -> Vec<Site> {
    let mut files = Vec::new();
    for root in roots {
        rust_files(&repository.join(root), &mut files);
    }
    files.sort();
    let read: Vec<(PathBuf, String, Vec<u8>)> = (files.into_iter())
        .map(|path| {
            let source = std::fs::read_to_string(&path).expect("a source file reads");
            let code = code_of(&source);
            (path, source, code)
        })
        .collect();

    // A module a file declares for tests alone is the file it states, or the file or the folder of its name where the declaring file's own modules live.
    let mut for_tests: Vec<PathBuf> = Vec::new();
    for (path, source, code) in &read {
        let dir = path.parent().expect("a file has a folder");
        let stem = path
            .file_stem()
            .expect("a file has a name")
            .to_string_lossy();
        let own = match stem.as_ref() {
            "mod" | "lib" | "main" => dir.to_path_buf(),
            stem => dir.join(stem),
        };
        for (module, stated) in test_only(source, code).0 {
            match stated {
                Some(stated) => for_tests.push(dir.join(stated)),
                None => {
                    for_tests.push(own.join(format!("{module}.rs")));
                    for_tests.push(own.join(&module));
                }
            }
        }
    }

    let mut found = Vec::new();
    for (path, source, code) in &read {
        if for_tests.iter().any(|t| path.starts_with(t)) {
            continue;
        }
        let spans = test_only(source, code).1;
        let file = (path.strip_prefix(repository).expect("under the repository"))
            .to_string_lossy()
            .replace('\\', "/");
        for marker in MARKERS {
            let mut from = 0;
            while let Some(at) = find(code, from, marker.as_bytes()) {
                from = at + 1;
                if spans.iter().any(|&(a, b)| (a..b).contains(&at)) {
                    continue;
                }
                let Some(open) = (at..code.len()).find(|&n| code[n] == b'(') else {
                    continue;
                };
                let text = handed(&source[open + 1..closed(code, open) - 1]);
                // A file included as a string is a module's text only when its name says so.
                let shader_file = [".wgsl\"", ".glsl\"", ".vert\"", ".frag\"", ".comp\""]
                    .iter()
                    .any(|e| text.ends_with(e));
                if *marker == "include_str!" && !shader_file {
                    continue;
                }
                found.push(Site {
                    file: file.clone(),
                    text,
                });
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// The text handed to a call, on one line, without the borrow or the conversion around it.
fn handed(argument: &str) -> String {
    let line = argument.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.trim_start_matches('&');
    line.strip_suffix(".into()").unwrap_or(line).to_string()
}

/// What is wrong between `sites`, a ledger, the pinned debts and the game's text: nothing, when the ledger holds.
fn faults(
    sites: &[Site],
    ledger: &[Entry],
    pinned: &[(&str, &str, &str)],
    game_text: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut faults = Vec::new();
    let is = |site: &Site, file: &str, text: &str| site.file == file && site.text == text;
    for site in sites {
        let entered = ledger.iter().any(|e| is(site, e.file, e.text));
        let games = game_text.iter().any(|g| is(site, g.0, g.1));
        if !entered && !games {
            faults.push(format!(
                "no entry: {} makes a module from `{}`",
                site.file, site.text
            ));
        }
    }
    for e in ledger {
        if !sites.iter().any(|s| is(s, e.file, e.text)) {
            faults.push(format!(
                "names nothing: the entry `{}` of {} ({})",
                e.text, e.file, e.what
            ));
        }
        if e.what.is_empty() {
            faults.push(format!(
                "says nothing: the entry `{}` of {}",
                e.text, e.file
            ));
        }
    }
    for g in game_text {
        if !sites.iter().any(|s| is(s, g.0, g.1)) {
            faults.push(format!(
                "names nothing: the game's text `{}` of {}",
                g.1, g.0
            ));
        }
    }
    let debts: BTreeSet<(&str, &str, &str)> = (ledger.iter())
        .filter_map(|e| match e.kind {
            Kind::Debt { replaced_by, row } => {
                if replaced_by.is_empty() || row.is_empty() {
                    faults.push(format!(
                        "a debt names its program and its row: `{}` of {}",
                        e.text, e.file
                    ));
                }
                Some((e.file, e.text, row))
            }
            _ => None,
        })
        .collect();
    let pinned: BTreeSet<(&str, &str, &str)> = pinned.iter().copied().collect();
    for (file, text, row) in debts.difference(&pinned) {
        faults.push(format!(
            "a debt that is not pinned: `{text}` of {file} ({row})"
        ));
    }
    for (file, text, row) in pinned.difference(&debts) {
        faults.push(format!(
            "a pinned debt the ledger lost: `{text}` of {file} ({row})"
        ));
    }
    faults
}

const ROOTS: &[&str] = &["crates/runtime/or-renderer/src", "src"];

#[test]
fn every_module_made_from_our_own_text_is_in_the_ledger() {
    let sites = sites(&repository(), ROOTS);
    assert!(
        sites.len() >= 3,
        "the walk found {} modules, so it reads the wrong folder",
        sites.len()
    );
    let faults = faults(&sites, LEDGER, PINNED_DEBTS, GAME_TEXT);
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn a_module_is_found_by_its_call_wherever_its_text_lives() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let src = dir.path().join("src");
    std::fs::create_dir_all(src.join("held")).expect("a folder");
    let write = |name: &str, text: &str| std::fs::write(src.join(name), text).expect("a file");
    write(
        "lib.rs",
        r##"
mod held;
#[cfg(test)]
mod probe;
#[cfg(test)]
#[path = "stated_tests.rs"]
mod tests_elsewhere;
const DRAWN: &str = r#"@fragment fn main() { } // ShaderSource::Wgsl(IN_A_STRING.into())"#;
// ShaderSource::Wgsl(IN_A_COMMENT.into())
fn made(device: &wgpu::Device) {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(DRAWN.into()),
    });
    let brace = '{';
    naga::front::wgsl::parse_str(&format!("{A}{B}"));
}
#[cfg(test)]
mod tests {
    fn made() { wgpu::ShaderSource::Wgsl(IN_A_TEST.into()); }
}
fn after() { wgpu::ShaderSource::Wgsl(match tabled { true => A.into(), false => B.into() }); }
"##,
    );
    for tests in ["probe.rs", "stated_tests.rs"] {
        write(
            tests,
            "fn made() { wgpu::ShaderSource::Wgsl(IN_A_TEST_FILE.into()); }",
        );
    }
    write(
        "held/mod.rs",
        "const A: &str = include_str!(\"a.wgsl\");\nconst B: &str = include_str!(\"b.txt\");",
    );
    let found = sites(dir.path(), &["src"]);
    let texts: Vec<&str> = found.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "\"a.wgsl\"",
            "DRAWN",
            "format!(\"{A}{B}\")",
            "match tabled { true => A.into(), false => B.into() }",
        ]
    );
}

#[test]
fn the_ledger_refuses_what_it_does_not_hold() {
    let site = |text: &str| Site {
        file: "a.rs".into(),
        text: text.into(),
    };
    let sites = [site("PLAIN"), site("OWED")];
    let plain = || entry("a.rs", "PLAIN", "a plain mode", Kind::OtherMode);
    let owed = || entry("a.rs", "OWED", "a sky", debt("the game's sky", "R74h"));
    let pinned = [("a.rs", "OWED", "R74h")];

    assert_eq!(faults(&sites, &[plain(), owed()], &pinned, &[]), [""; 0]);
    // A module with no entry.
    let lost = faults(&sites, &[plain()], &[], &[]);
    assert_eq!(lost, ["no entry: a.rs makes a module from `OWED`"]);
    // An entry that names nothing.
    let gone = entry("a.rs", "GONE", "a deleted pass", Kind::HostUtility);
    let stale = faults(&sites, &[plain(), owed(), gone], &pinned, &[]);
    assert_eq!(
        stale,
        ["names nothing: the entry `GONE` of a.rs (a deleted pass)"]
    );
    // A debt that is not pinned, a pinned debt that is gone, and a debt moved to another row.
    let unpinned = faults(&sites, &[plain(), owed()], &[], &[]);
    assert_eq!(
        unpinned,
        ["a debt that is not pinned: `OWED` of a.rs (R74h)"]
    );
    let paid = entry("a.rs", "OWED", "a sky", Kind::Overlay);
    let relabelled = faults(&sites, &[plain(), paid], &pinned, &[]);
    assert_eq!(
        relabelled,
        ["a pinned debt the ledger lost: `OWED` of a.rs (R74h)"]
    );
    let moved = entry("a.rs", "OWED", "a sky", debt("the game's sky", "R74q"));
    assert_eq!(faults(&sites, &[plain(), moved], &pinned, &[]).len(), 2);
    // A debt that names no program.
    let bare = entry("a.rs", "OWED", "a sky", debt("", "R74h"));
    assert_eq!(faults(&sites, &[plain(), bare], &pinned, &[]).len(), 1);
}
