use std::path::{Path, PathBuf};

const ELSEWHERE: &[(&str, &str)] = &[];

fn test_regions(text: &str) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut regions = Vec::new();

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed != "#[cfg(test)]" && trimmed != "#[test]" {
            continue;
        }
        let Some(open) = (i + 1..lines.len().min(i + 8)).find(|&j| lines[j].contains('{')) else {
            continue;
        };
        let mut depth = 0i32;
        let mut end = open;
        for (j, body) in lines.iter().enumerate().skip(open) {
            depth += body.matches('{').count() as i32;
            depth -= body.matches('}').count() as i32;
            end = j;
            if depth <= 0 {
                break;
            }
        }
        regions.push((i, end));
    }
    regions
}

fn looks_like_a_skip_notice(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") || trimmed.starts_with("///") || trimmed.starts_with("//!") {
        return false;
    }
    if !(trimmed.contains("eprintln!") || trimmed.contains("println!")) {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    lower.contains("skipped:")
        || lower.contains("skipping:")
        || lower.contains("; skipping")
        || lower.contains(", skipping")
}

/// A read of a path only one machine has, so elsewhere the test returns without a word.
fn reads_a_machine_path(line: &str) -> bool {
    if line.trim_start().starts_with("//") {
        return false;
    }
    [
        "fs::read(",
        "fs::read_to_string(",
        "fs::read_dir(",
        "File::open(",
    ]
    .iter()
    .filter_map(|call| line.split_once(call).map(|(_, after)| after))
    .any(|after| {
        let Some(path) = after.trim_start_matches(['r', '#']).strip_prefix('"') else {
            return false;
        };
        let drive = path.as_bytes();
        let lettered = drive.len() > 2
            && drive[0].is_ascii_alphabetic()
            && drive[1] == b':'
            && matches!(drive[2], b'/' | b'\\');
        lettered || path.starts_with("/Users/") || path.starts_with("/home/")
    })
}

fn workspace_root() -> PathBuf {
    or_test_support::workspace_root(env!("CARGO_MANIFEST_DIR"))
        .expect("the test runs from inside the workspace")
}

fn rust_sources(root: &Path) -> Vec<PathBuf> {
    let mut out = or_test_support::rust_files(&root.join("crates"));
    out.extend(or_test_support::rust_files(&root.join("src")));
    out
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// The lines of test code in `text` that `rule` flags, each with its line number.
fn flagged(rel: &str, text: &str, rule: fn(&str) -> bool) -> Vec<(usize, String)> {
    let whole_file_is_tests = rel.contains("/tests/");
    let regions = if whole_file_is_tests {
        Vec::new()
    } else {
        test_regions(text)
    };

    text.lines()
        .enumerate()
        .filter(|(index, line)| {
            rule(line)
                && (whole_file_is_tests || regions.iter().any(|(a, b)| index >= a && index <= b))
        })
        .map(|(index, line)| (index + 1, line.trim().to_string()))
        .collect()
}

#[test]
fn no_suite_prints_a_skip_notice_the_ledger_never_sees() {
    let root = workspace_root();
    let self_path = "crates/foundation/or-test-support/";

    let mut unrouted: Vec<String> = Vec::new();
    for path in rust_sources(&root) {
        let rel = relative(&root, &path);
        if rel.starts_with(self_path) {
            continue;
        }
        if ELSEWHERE.iter().any(|(file, _)| *file == rel) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (number, line) in flagged(&rel, &text, looks_like_a_skip_notice) {
            unrouted.push(format!("{rel}:{number}: {line}"));
        }
    }

    assert!(
        unrouted.is_empty(),
        "{} skip notice(s) print instead of recording, so the run's report \
         undercounts by at least that much:\n  {}\n\nUse \
         `or_test_support::skip_corpus` / `skip_install`, which \
         print the same sentence *and* count it. If one of these genuinely is \
         not a skip, add it to ELSEWHERE with the reason.",
        unrouted.len(),
        unrouted.join("\n  ")
    );
}

#[test]
fn no_test_reads_a_path_only_one_machine_has() {
    let root = workspace_root();
    let mut found: Vec<String> = Vec::new();
    for path in rust_sources(&root) {
        let rel = relative(&root, &path);
        if rel.starts_with("crates/foundation/or-test-support/") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (number, line) in flagged(&rel, &text, reads_a_machine_path) {
            found.push(format!("{rel}:{number}: {line}"));
        }
    }

    assert!(
        found.is_empty(),
        "{} test line(s) read a path only one machine has, so everywhere else the test \
         finds nothing and returns without a word:\n  {}\n\nStage the file in the corpus \
         and find it with `or_test_support::Corpus`, or name it by an environment variable \
         and record its absence with `or_test_support::skip_install`.",
        found.len(),
        found.join("\n  ")
    );
}

#[test]
fn every_elsewhere_entry_still_names_something_that_needs_one() {
    let root = workspace_root();
    let mut stale = Vec::new();

    for (file, reason) in ELSEWHERE {
        assert!(
            !reason.trim().is_empty(),
            "{file} is exempted without saying why"
        );

        let path = root.join(file);
        if !path.exists() {
            stale.push(format!("{file}: the file is gone"));
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("readable");
        if flagged(file, &text, looks_like_a_skip_notice).is_empty() {
            stale.push(format!(
                "{file}: no longer prints a skip notice, so the exemption is spent"
            ));
        }
    }

    assert!(
        stale.is_empty(),
        "ELSEWHERE carries {} entry(s) that no longer apply:\n  {}\n\nDelete \
         them. An exemption nobody has to remove is one that only grows.",
        stale.len(),
        stale.join("\n  ")
    );
}

#[test]
fn the_lint_recognises_the_shapes_it_is_looking_for() {
    assert!(looks_like_a_skip_notice(
        r#"        eprintln!("SKIPPED: no .ydr corpus staged");"#
    ));
    assert!(looks_like_a_skip_notice(
        r#"    eprintln!("no gta5/gen8 pack staged; skipping");"#
    ));
    assert!(looks_like_a_skip_notice(
        r#"    println!("skipping: no fixtures");"#
    ));

    assert!(!looks_like_a_skip_notice(
        r#"    // eprintln!("SKIPPED: ...") used to live here"#
    ));
    assert!(!looks_like_a_skip_notice(
        r#"    /// Prints `SKIPPED:` — no longer true."#
    ));
    assert!(!looks_like_a_skip_notice(
        r#"    or_test_support::skip_corpus("a_test", "no .ydr corpus staged");"#
    ));
}

#[test]
fn the_lint_recognises_a_read_of_a_path_only_one_machine_has() {
    assert!(reads_a_machine_path(
        r#"    let exe = std::fs::read("D:/Games/GTA/game.exe").unwrap();"#
    ));
    assert!(reads_a_machine_path(
        r#"    let save = std::fs::read_to_string(r"C:\saves\0").ok();"#
    ));
    assert!(reads_a_machine_path(
        r#"    let file = File::open("/Users/someone/save");"#
    ));

    assert!(!reads_a_machine_path(
        r#"    let bytes = std::fs::read(&path);"#
    ));
    assert!(!reads_a_machine_path(
        r#"    let named = Path::new("C:/mods/x.ydr");"#
    ));
    assert!(!reads_a_machine_path(
        r#"    // std::fs::read("C:/old") used to live here"#
    ));
}
