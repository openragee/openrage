//! The reference index read from a GTA VI build: what the loose texture packs and the smaller
//! archives the game mounts state and hold, every use found is listed under its holder's Used by,
//! and what is kept reads back whole. Then the three readings the index rests on, each measured
//! over what a bounded read reaches and held to a floor set from a first reading of the code.
//!
//! Install-gated and game-derived; it only reads the build, keeps its index in a scratch folder,
//! and skips without:
//!   `OPENRAGE_GTA6_KEYS`   the `gtavi_magic.dat` key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf` and `pack/*/*.rpf`

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use or_depends::gta6_refs::kept::{self, Kept};
use or_depends::gta6_refs::read::{read_files, read_files_of, ReadError, Report};
use or_depends::gta6_refs::{Expect, Index, Key};
use or_io::container::rpf::{GtaViKeys, NameResolver, GTA6_SNAPSHOT_ENV};
use or_test_support::skip_install;

const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
/// The largest archive read, so the read stays short.
const MOST_ARCHIVE: u64 = 200 << 20;
/// The time the measurement reads every body of the archives, smallest first, and the time it
/// then reads every table and every map types body, smallest first; each may run a minute over,
/// so the whole stays within nextest's 15 minutes.
const BODIES_FOR: Duration = Duration::from_secs(300);
const TABLES_FOR: Duration = Duration::from_secs(360);
/// A shader binds a texture by the key a dictionary entry's name hashes to or a pack lists, so
/// most keys of the models read resolve where the packs are all read.
const TEXTURE_FLOOR: f64 = 0.5;
/// An archetype names its model and texture dictionary by the 64-bit hash of the stem, which
/// every row whose name is known holds, so most words resolve.
const WORD_FLOOR: f64 = 0.5;
/// Its clip and physics dictionaries by a 32-bit one, of rows whose names are known less often.
const HASH_FLOOR: f64 = 0.25;
/// What the keys at hand decipher reads as a clear body does.
const DECIPHERED_FLOOR: f64 = 0.9;
/// A 24-byte row's resource reads as a 20-byte row's does, from its own start.
const RESOURCE_FLOOR: f64 = 0.5;

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.exists())
}

/// The build's root and keys, or `None` after recording the skip.
fn build(what: &str) -> Option<(PathBuf, GtaViKeys)> {
    let (Some(snapshot), Some(root)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return None;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    Some((root, keys))
}

/// Every loose texture pack under `folder`.
fn packs(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            packs(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ttpf"))
        {
            out.push(path);
        }
    }
}

#[test]
fn the_smaller_archives_and_loose_packs_state_and_hold_names_each_found_both_ways() {
    let Some((root, keys)) = build("gta6 refs of the build") else {
        return;
    };
    let mut files: Vec<PathBuf> = or_title::install::gta6_files::mounted(&root)
        .into_iter()
        .filter(|path| std::fs::metadata(path).is_ok_and(|m| m.len() <= MOST_ARCHIVE))
        .collect();
    packs(&root, &mut files);
    let names = NameResolver::load_with_defaults(None);
    let (read, report) = read_files(
        &root,
        &files,
        &keys,
        &names,
        &Kept::default(),
        &|| false,
        &mut |_: &str| {},
    )
    .expect("the build reads");
    eprintln!(
        "{} files, {} refused, {} bodies not read, bodies read by kind {:?}",
        report.archives,
        report.refused.len(),
        report.unread,
        report.bodies
    );
    assert_eq!(report.archives, files.len());

    let index = Index::new(read.facts());
    let textures = (index.files().iter())
        .flat_map(|file| &file.provides)
        .filter(|(expect, _)| *expect == Expect::Texture)
        .count();
    assert!(
        textures > 0,
        "no texture pack or dictionary of the build holds a texture"
    );
    let drawables = ["drawable", "fragment", "drawable dictionary"]
        .iter()
        .filter_map(|kind| report.bodies.get(*kind))
        .sum::<usize>();
    let stating = (index.files().iter())
        .filter(|file| file.states.iter().any(|s| s.expect == Expect::Texture))
        .count();
    if drawables > 0 {
        assert!(
            stating > 0,
            "{drawables} models were read and none states a texture"
        );
    }
    for id in 0..index.files().len() {
        for used in index.uses(id) {
            for &holder in used.found.iter().filter(|&&h| h != id) {
                assert!(
                    index.used_by(holder).contains(&id),
                    "{} uses {} and is not under its Used by",
                    index.files()[id].place.path(),
                    index.files()[holder].place.path()
                );
            }
        }
    }

    let scratch = tempfile::tempdir().expect("a scratch folder");
    let path = scratch.path().join("refs.refs");
    kept::save(&path, &read).expect("the index is kept");
    assert_eq!(kept::load(&path).expect("it reads back"), read);
}

/// `files` read one at a time, the bodies of the kinds `bodies` takes, until `within` has passed:
/// the index of what was reached, its reports summed, and how many files it reached.
fn read_until(
    root: &Path,
    files: &[PathBuf],
    (keys, names): (&GtaViKeys, &NameResolver),
    bodies: &dyn Fn(&str) -> bool,
    within: Duration,
) -> (Index, Report, usize) {
    let deadline = Instant::now() + within;
    // A large archive begun before the deadline is given a minute more, then left out.
    let stop = || Instant::now() > deadline + Duration::from_secs(60);
    let (mut facts, mut sum, mut reached) = (Vec::new(), Report::default(), 0);
    for file in files {
        if Instant::now() > deadline {
            break;
        }
        let one = std::slice::from_ref(file);
        let none = Kept::default();
        let (read, report) = match read_files_of(
            root,
            one,
            keys,
            names,
            &none,
            bodies,
            &stop,
            &mut |_: &str| {},
        ) {
            Ok(read) => read,
            Err(ReadError::Stopped) => break,
            Err(e) => panic!("{}: {e}", file.display()),
        };
        facts.extend(read.facts());
        sum.archives += report.archives;
        sum.refused.extend(report.refused);
        sum.unread += report.unread;
        for (kind, n) in report.bodies {
            *sum.bodies.entry(kind).or_default() += n;
        }
        sum.deciphered += report.deciphered;
        sum.no_key += report.no_key;
        sum.not_deciphered += report.not_deciphered;
        sum.resources += report.resources;
        sum.resources_unread += report.resources_unread;
        reached += 1;
    }
    (Index::new(facts), sum, reached)
}

fn share(part: usize, whole: usize) -> f64 {
    part as f64 / whole.max(1) as f64
}

#[test]
fn shader_keys_archetype_words_and_enciphered_and_resource_bodies_resolve_as_the_index_reads_them()
{
    let Some((root, keys)) = build("gta6 refs readings of the build") else {
        return;
    };
    let names = NameResolver::load_with_defaults(None);
    let mut archives: Vec<(u64, PathBuf)> = (or_title::install::gta6_files::mounted(&root))
        .into_iter()
        .filter_map(|path| Some((std::fs::metadata(&path).ok()?.len(), path)))
        .collect();
    archives.sort();
    let archives: Vec<PathBuf> = archives.into_iter().map(|(_, path)| path).collect();
    let mut loose = Vec::new();
    packs(&root, &mut loose);
    let every = |_: &str| true;

    // (1) and (3): every body of the smallest archives, beside every loose pack.
    let mut files = loose.clone();
    files.extend(archives.iter().cloned());
    let (index, report, reached) = read_until(&root, &files, (&keys, &names), &every, BODIES_FOR);
    assert!(
        reached > loose.len(),
        "no archive was reached after the {} packs",
        loose.len()
    );
    let models = ["drawable", "fragment", "drawable dictionary"];
    let (mut stated, mut resolved, mut in_dictionary) = (0, 0, 0);
    let read_models = (index.files().iter()).filter(|f| models.contains(&f.kind.as_str()));
    for file in read_models {
        for texture in file.states.iter().filter(|s| s.expect == Expect::Texture) {
            stated += 1;
            let holders = index.holders(Expect::Texture, texture.key);
            resolved += usize::from(!holders.is_empty());
            let dictionary = |&h: &usize| index.files()[h].kind == "texture dictionary";
            in_dictionary += usize::from(holders.iter().any(dictionary));
        }
    }
    eprintln!(
        "{reached} of {} files: {stated} texture keys stated by models, {resolved} held, \
         {in_dictionary} by a texture dictionary entry's name hash; bodies {:?}; \
         enciphered {} read, {} with no key, {} not read; resources {} read, {} not",
        files.len(),
        report.bodies,
        report.deciphered,
        report.no_key,
        report.not_deciphered,
        report.resources,
        report.resources_unread
    );
    assert!(stated > 0, "no model read states a texture key");
    assert!(
        share(resolved, stated) >= TEXTURE_FLOOR,
        "{resolved} of {stated} shader texture keys are held by a dictionary entry or a pack"
    );
    let ciphered = report.deciphered + report.not_deciphered;
    assert!(
        ciphered > 0,
        "no enciphered body the keys hold a key for was met"
    );
    assert!(
        share(report.deciphered, ciphered) >= DECIPHERED_FLOOR,
        "{} of {ciphered} enciphered bodies deciphered and read",
        report.deciphered
    );
    let resources = report.resources + report.resources_unread;
    assert!(resources > 0, "no 24-byte resource row was met");
    assert!(
        share(report.resources, resources) >= RESOURCE_FLOOR,
        "{} of {resources} 24-byte resource rows read their sections",
        report.resources
    );

    // (2): every table, for the names its rows hold, and every map types body.
    let map_types = |kind: &str| kind == "map types";
    let (index, _, reached) = read_until(&root, &archives, (&keys, &names), &map_types, TABLES_FOR);
    let held = |expect, key| !index.holders(expect, key).is_empty();
    let (mut words, mut words_held, mut low_halves_held) = (0, 0, 0);
    let (mut hashes, mut hashes_held) = (0, 0);
    let archetypes = index.files().iter().filter(|f| f.kind == "map types");
    for s in archetypes.flat_map(|f| &f.states) {
        match (s.expect, s.key) {
            (Expect::Drawable | Expect::Fragment | Expect::DrawableDictionary, Key::H64(word)) => {
                words += 1;
                words_held += usize::from(held(s.expect, s.key) || held(Expect::Model, s.key));
                // The rival reading: a 32-bit name hash widened to the word.
                low_halves_held += usize::from(held(Expect::Model, Key::H32(word as u32)));
            }
            (Expect::TextureDictionary, Key::H64(_)) => {
                words += 1;
                words_held += usize::from(held(s.expect, s.key));
            }
            (Expect::ClipDictionary | Expect::PhysicsDictionary, Key::H32(_)) => {
                hashes += 1;
                hashes_held += usize::from(held(s.expect, s.key));
            }
            _ => {}
        }
    }
    eprintln!(
        "{reached} of {} archives: archetype words {words_held} of {words} held as 64-bit stems, \
         {low_halves_held} as 32-bit; clip and physics hashes {hashes_held} of {hashes} held",
        archives.len()
    );
    assert!(
        words > 0 && hashes > 0,
        "no archetype names a model or a dictionary"
    );
    assert!(
        share(words_held, words) >= WORD_FLOOR,
        "{words_held} of {words} archetype words are held as the 64-bit hash of a stem"
    );
    assert!(
        words_held > low_halves_held,
        "the 32-bit reading holds {low_halves_held} words, the 64-bit one {words_held}"
    );
    assert!(
        share(hashes_held, hashes) >= HASH_FLOOR,
        "{hashes_held} of {hashes} archetype clip and physics hashes are held"
    );
}
