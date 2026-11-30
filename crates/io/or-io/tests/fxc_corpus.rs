//! `.fxc` over a real corpus. There is no writer, so no round trip: the
//! format has no table of contents, and a parse that accounts for every byte
//! is the only evidence it landed on the right fields rather than plausible ones.

use std::path::PathBuf;

use or_io::gta5::shaders::fxc::GrcEffect;

fn fixtures_dir() -> PathBuf {
    or_test_support::fixtures_root(env!("CARGO_MANIFEST_DIR"))
}

fn fxc_fixtures() -> Vec<PathBuf> {
    or_test_support::Corpus::new(env!("CARGO_MANIFEST_DIR"), "fxc").find()
}

macro_rules! require_fixtures {
    ($name:literal, $fixtures:expr) => {
        if $fixtures.is_empty() {
            or_test_support::skip_corpus(
                $name,
                format_args!("no .fxc fixtures under {:?}", fixtures_dir()),
            );
            return;
        }
    };
}

#[test]
fn every_effect_parses_and_accounts_for_every_byte() {
    let fixtures = fxc_fixtures();
    require_fixtures!("FXC consume", fixtures);

    let mut files = 0usize;
    let mut exact = 0usize;
    let mut trailing = Vec::new();
    let mut failures = Vec::new();

    for path in &fixtures {
        let bytes = std::fs::read(path).unwrap();
        match GrcEffect::parse_counting(&bytes) {
            Ok((_, consumed)) => {
                files += 1;
                if consumed == bytes.len() {
                    exact += 1;
                } else {
                    trailing.push(format!(
                        "{:?}: {} of {} bytes",
                        path.file_name().unwrap_or_default(),
                        consumed,
                        bytes.len()
                    ));
                }
            }
            Err(e) => failures.push(format!("{path:?}: {e}")),
        }
    }

    println!("FXC consume: {files} files, {exact} accounted for exactly");
    for line in trailing.iter().take(10) {
        println!("  short: {line}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(
        exact, files,
        "a `.fxc` has no table of contents, so a parse that stops short is \
         the only symptom a wrong field width has"
    );
}
