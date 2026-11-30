use super::*;
use crate::container::rpf::gta6_strings::tests::clean_keys;
use crate::meta::binary::hash_index::default_hash_index;
use crate::meta::binary::pso::string_blob::CATEGORY_1_RUN;
use crate::meta::binary::pso::string_names::registered_strings;
use crate::meta::binary::pso::table_form::tests::{body, member, open, Class};
use crate::meta::instance::value::{HashedString, Value};

const ROOT: u32 = 0x2000_0008;
const PLAIN: u32 = 0x6666_0000;
const NS: u32 = 0x6666_0001;
/// The run of category 0x1E, which an `NsStringHash` of byte 9 = 30 names.
const NS_RUN: u32 = 0x11F;

type Runs<'a> = &'a [(u32, &'a [&'a str])];

fn name(hash: u32) -> String {
    default_hash_index().name_or_literal(hash)
}

/// An `LSNS` blob of the runs `(id, strings)`, each laid out by the measured rule and enciphered
/// with `keys` where its id is.
fn blob(runs: Runs, keys: &GtaViKeys) -> Vec<u8> {
    let datas: Vec<Vec<u8>> = (runs.iter())
        .map(|(id, strings)| {
            let mut d: Vec<u8> = strings
                .iter()
                .flat_map(|s| [s.as_bytes(), b"\0"].concat())
                .collect();
            d.resize((d.len() + 1).next_multiple_of(16), 0);
            if string_blob::is_enciphered(*id) {
                keys.string_encrypt(&mut d)
                    .expect("the string key enciphers");
            }
            d
        })
        .collect();
    let mut b = (runs.len() as u32).to_le_bytes().to_vec();
    for ((id, _), d) in runs.iter().zip(&datas) {
        b.extend(id.to_le_bytes());
        b.extend((d.len() as u32).to_le_bytes());
    }
    datas.iter().for_each(|d| b.extend_from_slice(d));
    b
}

/// `bytes` with its `LSNS` body replaced by `blob`, the `CHKS` length and checksum made good.
fn with_lsns(bytes: &[u8], blob: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[p + 4..p + 8].try_into().unwrap()) as usize;
        if &bytes[p..p + 4] == b"LSNS" {
            out.extend_from_slice(b"LSNS");
            out.extend_from_slice(&(blob.len() as u32 + 8).to_be_bytes());
            out.extend_from_slice(blob);
        } else {
            out.extend_from_slice(&bytes[p..p + len]);
        }
        p += len;
    }
    let n = out.len();
    out[n - 12..n - 8].copy_from_slice(&(n as u32).to_be_bytes());
    super::super::chks::write_checksum(&mut out);
    out
}

/// A document of a `StringHash` holding `zq_held` and an `NsStringHash` of byte 9 = 30 holding
/// `zq_ns_held`, with the `LSNS` runs `runs`.
fn document(runs: Runs, keys: &GtaViKeys) -> Vec<u8> {
    let mut ns = member(NS, 4, 0x4D, 0, 0);
    ns[9] = 30;
    let root = Class {
        name: ROOT,
        size: 8,
        members: vec![member(PLAIN, 0, 0x4A, 0, 0), ns],
    };
    let held = [
        crate::string_hash(b"zq_held"),
        crate::literal_string_hash(b"zq_ns_held"),
    ];
    let data = held.iter().flat_map(|h| h.to_le_bytes()).collect();
    with_lsns(&body(&[root], &[(ROOT, data)], 1), &blob(runs, keys))
}

fn hash_of(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::Hash(h) => Some(h.hash),
        Value::String(s) => Some(HashedString::from_xml_text(s).hash),
        _ => None,
    }
}

fn set(instance: &mut MetaInstance, member: u32, value: Value) {
    *instance.get_mut(&name(member)).expect("the member") = value;
}

#[test]
fn a_text_the_rules_do_not_cover_is_refused_by_name() {
    let keys = clean_keys();
    // The namespaced member's run is not in the document.
    let doc = document(&[(CATEGORY_1_RUN, &["zq_held"][..])], &keys);
    let (mut instance, layout) = open(&doc).expect("it reads");
    set(&mut instance, NS, Value::String("zq_ns_new".into()));
    let err =
        (write_adding_strings(&layout, &instance, Some(&keys)).expect_err("refused")).to_string();
    assert!(err.contains("which the document did not hold"), "{err}");

    // A text its run registers under another hash than the member holds.
    let doc = document(&[(NS_RUN, &["zq_ns_held"][..])], &keys);
    let (mut instance, layout) = open(&doc).expect("it reads");
    set(&mut instance, NS, Value::String("Zq_Ns_New".into()));
    let err =
        (write_adding_strings(&layout, &instance, Some(&keys)).expect_err("refused")).to_string();
    assert!(err.contains("registers under another hash"), "{err}");
    // A new hash with no text to give its run.
    set(
        &mut instance,
        NS,
        Value::Hash(HashedString::from_hash(0x1234_5678)),
    );
    let err =
        (write_adding_strings(&layout, &instance, Some(&keys)).expect_err("refused")).to_string();
    assert!(err.contains("no text that hashes to it"), "{err}");

    // A `StringHash` with no category-1 run is written as its hash alone, as it was before.
    let (mut instance, layout) = open(&doc).expect("it reads");
    set(&mut instance, PLAIN, Value::String("zq_new".into()));
    let saved = write_adding_strings(&layout, &instance, None).expect("no run takes the text");
    assert_eq!(
        registered_strings(&saved, Some(&keys))
            .expect("it reads")
            .len(),
        1
    );
}

/// Install-gated: read at run time from the build and the key snapshot, skipped without them.
mod build {
    use std::fs::File;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::container::rpf::{Gta6Mount, GTA6_SNAPSHOT_ENV};
    use crate::meta::binary::parse_meta_binary_full;
    use crate::meta::binary::pso::sections::split_sections;
    use crate::meta::diagnostics::Diagnostics;
    use crate::meta::schema::SchemaLibrary;

    const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
    /// String sections are small; a larger entry is not inflated for them.
    const MAX_ENTRY: u64 = 4 << 20;
    /// The name hashes of the file names of the four archives that hold those runs.
    const PSO_ARCHIVES: [u32; 4] = [0xBC35_2010, 0x61CA_8E15, 0x6E66_352F, 0xCDF3_7CE5];
    /// The class byte of a nested archive's row.
    const NESTED_CLASS: u8 = 0x00;
    /// The class byte of a compressed resource's row, which every document holding a run has.
    const RESOURCE_CLASS: u8 = 0x0B;
    /// The hash values of one document a save tries as the one to take a new text.
    const TRIES: usize = 64;
    const ADDED: &str = "zq_openrage_added_text";

    fn keys_and_build(what: &str) -> Option<(GtaViKeys, PathBuf)> {
        let env_path = |var: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.exists())
        };
        let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV))
        else {
            or_test_support::skip_install(
                what,
                format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
            );
            return None;
        };
        let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
        if !keys.has_string_keys() {
            or_test_support::skip_install(
                what,
                format_args!("the snapshot carries no string section; rebuild it"),
            );
            return None;
        }
        Some((keys, build))
    }

    fn archives(root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut rpfs_in = |dir: &Path| {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("rpf") {
                    out.push(path);
                }
            }
        };
        rpfs_in(root);
        for pack in std::fs::read_dir(root.join("pack"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if pack.path().is_dir() {
                rpfs_in(&pack.path());
            }
        }
        out.retain(|path| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            name.is_some_and(|n| {
                PSO_ARCHIVES.contains(&crate::gta6::hash::name_hash32(n.as_bytes()))
            })
        });
        out.sort();
        out
    }

    /// Hands `visit` each PSO document of the archives that hold a run, clear or content-ciphered,
    /// until it returns `true`.
    // ⚠ The whole build is more than 600 s of reading; these archives' small resources and those of
    // the archives nested in them hold every run.
    fn each_document(build: &Path, keys: &GtaViKeys, visit: &mut dyn FnMut(&[u8]) -> bool) {
        let archives = archives(build);
        assert_eq!(
            archives.len(),
            PSO_ARCHIVES.len(),
            "the build holds the archives with the runs"
        );
        for path in archives {
            let mut file = File::open(&path).expect("open the archive");
            let mount = Gta6Mount::open_root(&mut file, keys)
                .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
            if walk(&mut file, &mount, keys, visit) {
                return;
            }
        }
    }

    fn walk(
        file: &mut File,
        mount: &Gta6Mount,
        keys: &GtaViKeys,
        visit: &mut dyn FnMut(&[u8]) -> bool,
    ) -> bool {
        for entry in &mount.archive.entries {
            if entry.class == Some(NESTED_CLASS) {
                // A nested archive that does not open holds no run this counts; the count says so.
                if let Ok(child) = mount.open_nested(&mut *file, entry, keys) {
                    if walk(file, &child, keys, visit) {
                        return true;
                    }
                }
                continue;
            }
            if entry.class != Some(RESOURCE_CLASS) || entry.real.is_some_and(|r| r > MAX_ENTRY) {
                continue;
            }
            // A body of another cipher, or no PSO body, holds no run.
            if let Ok(doc) = mount.read_entry_decrypted(&mut *file, entry, keys) {
                if doc.starts_with(b"PSIN") && visit(&doc) {
                    return true;
                }
            }
        }
        false
    }

    /// The `n`th hash value of `value`'s tree, hash-table keys aside.
    fn nth_hash<'v>(value: &'v mut Value, n: &mut usize) -> Option<&'v mut Value> {
        if matches!(value, Value::Hash(_)) {
            if *n == 0 {
                return Some(value);
            }
            *n -= 1;
            return None;
        }
        match value {
            Value::Struct(inst) | Value::Pointer(Some(inst)) => {
                inst.fields.iter_mut().find_map(|(_, v)| nth_hash(v, n))
            }
            Value::Array(items) => items.iter_mut().find_map(|v| nth_hash(v, n)),
            _ => None,
        }
    }

    fn nth_hash_of(instance: &mut MetaInstance, mut n: usize) -> Option<&mut Value> {
        (instance.fields.iter_mut()).find_map(|(_, v)| nth_hash(v, &mut n))
    }

    fn holds_category_1(doc: &[u8]) -> bool {
        split_sections(doc).unwrap_or_default().iter().any(|s| {
            s.ident.ident().to_be_bytes() == *b"LSNS"
                && (string_blob::parse(&s.bytes[8..]).unwrap_or_default())
                    .iter()
                    .any(|r| r.id == CATEGORY_1_RUN)
        })
    }

    /// The document saved with one value of `doc` holding [`ADDED`], and which value; `None` when
    /// it does not save unedited or no tried value takes the text into the category-1 run.
    fn saved_with_a_text(doc: &[u8], keys: &GtaViKeys) -> Option<(Vec<u8>, usize)> {
        let library = SchemaLibrary::default();
        let (instance, layout) =
            parse_meta_binary_full(&library, doc, &mut Diagnostics::lenient()).ok()?;
        if write_adding_strings(&layout, &instance, Some(keys)).ok()? != doc {
            return None;
        }
        let before = registered_strings(doc, Some(keys)).ok()?.len();
        (0..TRIES).find_map(|n| {
            let mut edited = instance.clone();
            *nth_hash_of(&mut edited, n)? = Value::String(ADDED.into());
            let saved = write_adding_strings(&layout, &edited, Some(keys)).ok()?;
            let strings = registered_strings(&saved, Some(keys)).ok()?;
            let added = strings.iter().any(|s| s.category == 1 && s.text == ADDED);
            (added && strings.len() == before + 1).then_some((saved, n))
        })
    }

    #[test]
    fn a_build_document_saved_with_an_added_text_reopens_with_it() {
        let Some((keys, build)) = keys_and_build("GTA VI PSO save with an added text over a build")
        else {
            return;
        };
        let mut found = None;
        each_document(&build, &keys, &mut |doc| {
            if holds_category_1(doc) {
                found = saved_with_a_text(doc, &keys).map(|(saved, n)| (doc.to_vec(), saved, n));
            }
            found.is_some()
        });
        let Some((doc, saved, n)) = found else {
            or_test_support::skip_install(
                "GTA VI PSO save with an added text over a build",
                format_args!(
                    "the walk met no document with a category-1 run that saves with a new text"
                ),
            );
            return;
        };
        assert_ne!(saved, doc);
        let library = SchemaLibrary::default();
        let (mut again, _) = parse_meta_binary_full(&library, &saved, &mut Diagnostics::lenient())
            .expect("the saved document reopens");
        assert_eq!(
            hash_of(nth_hash_of(&mut again, n).as_deref()),
            Some(crate::string_hash(ADDED.as_bytes())),
            "the edited value holds the new text's hash"
        );
        let end = saved.len();
        let stored = u32::from_be_bytes(saved[end - 8..end - 4].try_into().unwrap());
        assert_eq!(
            super::super::super::chks::checksum(&saved),
            Some(stored),
            "the saved checksum satisfies the loader's rule"
        );
    }
}
