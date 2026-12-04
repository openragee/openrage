//! A story test module under `src/state/tests/` or `src/ui/tests/` shares code through `support`,
//! never through a sibling story: nothing in the app names an item of another story module.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The folders whose modules are stories, except `mod.rs` and `support`.
const STORY_ROOTS: &[&str] = &["state/tests", "ui/tests"];

/// The path segments that can stand between the crate root and a story module.
const WAY_TO_A_STORY: &[&str] = &["crate", "super", "self", "state", "ui", "tests"];

fn src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The story a file under a story root belongs to: its own stem, or the folder it is in.
fn story_of(rel: &str) -> Option<&str> {
    let rest = STORY_ROOTS
        .iter()
        .find_map(|root| rel.strip_prefix(root)?.strip_prefix('/'))?;
    let first = rest.split('/').next()?;
    let name = first.strip_suffix(".rs").unwrap_or(first);
    (name != "mod" && name != "support").then_some(name)
}

/// `text` with its line comments gone and the contents of its string literals blanked.
fn code_of(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            'r' if matches!(chars.peek(), Some('#' | '"')) => {
                let mut hashes = 0;
                while chars.next_if_eq(&'#').is_some() {
                    hashes += 1;
                }
                if chars.next_if_eq(&'"').is_none() {
                    out.push('r');
                    continue;
                }
                let mut closing = None;
                for c in chars.by_ref() {
                    closing = match (c, closing) {
                        ('"', _) => Some(0),
                        ('#', Some(seen)) => Some(seen + 1),
                        _ => None,
                    };
                    if c == '\n' {
                        out.push('\n');
                    }
                    if closing == Some(hashes) {
                        break;
                    }
                }
                out.push_str("\"\"");
            }
            '"' => {
                out.push('"');
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '"' => break,
                        '\n' => out.push('\n'),
                        _ => {}
                    }
                }
                out.push('"');
            }
            '\'' if chars.peek() == Some(&'"') => {
                chars.next();
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

/// The paths a `use` tree names, one for each leaf, an alias after `@` dropped.
fn leaves(tree: &str, prefix: &str, out: &mut Vec<String>) {
    let Some(open) = tree.find('{') else {
        let name = tree.split('@').next().unwrap_or(tree);
        out.push(format!("{prefix}{name}"));
        return;
    };
    let head = &tree[..open];
    let inner = &tree[open + 1..tree.rfind('}').unwrap_or(tree.len())];
    let (mut depth, mut start) = (0usize, 0usize);
    for (at, c) in inner.char_indices().chain([(inner.len(), ',')]) {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                if start < at {
                    leaves(&inner[start..at], &format!("{prefix}{head}"), out);
                }
                start = at + 1;
            }
            _ => {}
        }
    }
}

/// Every path `code` names, in a `use` or in place, with its whitespace removed.
fn paths(code: &str) -> Vec<String> {
    let is_path = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(at) = rest.find("use ") {
        let boundary = rest[..at].chars().next_back().is_none_or(|c| !is_path(c));
        let Some(end) = rest[at..].find(';') else {
            break;
        };
        if boundary {
            let words: Vec<&str> = rest[at + 4..at + end].split_whitespace().collect();
            let tree = words.join(" ").replace(" as ", "@").replace(' ', "");
            leaves(&tree, "", &mut out);
        }
        rest = &rest[at + end + 1..];
    }
    out.extend(
        code.split(|c: char| !is_path(c))
            .filter(|word| word.contains("::"))
            .map(str::to_string),
    );
    out
}

/// The paths of `source`, a file of the story `own` if any, that reach into another story module.
fn sibling_imports(own: Option<&str>, stories: &BTreeSet<String>, source: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    for path in paths(&code_of(source)) {
        let segments: Vec<&str> = path.split("::").collect();
        let reached = segments.iter().enumerate().skip(1).find(|(at, segment)| {
            stories.contains(**segment)
                && Some(**segment) != own
                && segments[..*at].iter().all(|s| WAY_TO_A_STORY.contains(s))
        });
        if reached.is_some() {
            found.insert(path);
        }
    }
    found.into_iter().collect()
}

fn stories() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for root in STORY_ROOTS {
        let entries = std::fs::read_dir(src_root().join(root)).expect("a story root");
        for path in entries.flatten().map(|entry| entry.path()) {
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let is_module = path.is_dir() || path.extension().is_some_and(|e| e == "rs");
            if is_module && name != "mod" && name != "support" {
                out.insert(name.to_string());
            }
        }
    }
    out
}

#[test]
fn no_story_test_module_is_imported_by_another_module() {
    let stories = stories();
    assert!(
        stories.len() > 150,
        "found {} story module(s) under {STORY_ROOTS:?}, which is too few: the check is \
         looking at the wrong folders and would pass on anything",
        stories.len()
    );
    let root = src_root();
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut breaches = Vec::new();
    for file in &files {
        let rel = file
            .strip_prefix(&root)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for path in sibling_imports(story_of(&rel), &stories, &text) {
            breaches.push(format!("  src/{rel}: {path}"));
        }
    }
    assert!(
        breaches.is_empty(),
        "a story test module is not a library. Move what is shared into `src/state/tests/support/` \
         or `src/ui/tests/support/` and import it from there:\n{}",
        breaches.join("\n")
    );
}

#[test]
fn the_story_check_can_tell_a_sibling_from_support_and_from_itself() {
    let stories: BTreeSet<String> = ["opening_a_ydd", "authoring", "dropped_files"]
        .map(str::to_string)
        .into();
    let reaches = |own, source| sibling_imports(own, &stories, source);

    assert_eq!(
        reaches(Some("dropped_files"), "use super::opening_a_ydd::node_at;"),
        ["super::opening_a_ydd::node_at"]
    );
    assert_eq!(
        reaches(
            Some("dropped_files"),
            "use super::{\n    opening_a_ydd::{finish_load, node_at as at},\n    AppState,\n};"
        ),
        [
            "super::opening_a_ydd::finish_load",
            "super::opening_a_ydd::node_at"
        ]
    );
    assert_eq!(
        reaches(
            None,
            "let n = crate::state::tests::opening_a_ydd::node_at(s);"
        ),
        ["crate::state::tests::opening_a_ydd::node_at"]
    );
    assert_eq!(
        reaches(
            None,
            "pub(crate) use tests::{opening_a_ydd, dropped_files};"
        ),
        ["tests::dropped_files", "tests::opening_a_ydd"]
    );

    assert!(reaches(Some("opening_a_ydd"), "use super::opening_a_ydd::node_at;").is_empty());
    assert!(reaches(
        Some("dropped_files"),
        "use crate::state::tests::support::resources::node_at;"
    )
    .is_empty());
    assert!(reaches(
        None,
        "use or_io::authoring::{FormatChoice, TextureBuildOptions};"
    )
    .is_empty());
    assert!(reaches(None, "// use super::opening_a_ydd::node_at;").is_empty());
    assert!(reaches(None, r#"let name = "state::tests::opening_a_ydd::a_test";"#).is_empty());
}

#[test]
fn a_file_belongs_to_the_story_it_is_in() {
    assert_eq!(
        story_of("state/tests/opening_a_ydd.rs"),
        Some("opening_a_ydd")
    );
    assert_eq!(
        story_of("ui/tests/the_top_flows_end_to_end/editing.rs"),
        Some("the_top_flows_end_to_end")
    );
    assert_eq!(story_of("state/tests/mod.rs"), None);
    assert_eq!(story_of("state/tests/support/archives.rs"), None);
    assert_eq!(story_of("state/prefs/mod.rs"), None);
}
