//! Mod packages installed into, reordered in and removed from installs laid out in temp directories,
//! on archives synthesised here under a synthetic key, so no game byte is involved; one install-gated
//! check only reads a build.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use or_io::container::rpf::gta6_patch::read_row_by_chunks;
use or_io::container::rpf::{decode_masked, is_masked, Gta6Mount, GtaViKeys};
use or_io::test_fixtures::rpf9_fixture::{self as fixture, Body};
use or_project::gta6_mod::{install, installed, plan_install, uninstall_all, ModFile, ModPackage};

/// Bytes no DEFLATE level shrinks much.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9u32;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 24) as u8
        })
        .collect()
}

fn tail() -> Vec<u8> {
    b"kept".repeat(8)
}

/// A deflated chunk of noise, which a run of one byte deflates far under, then a stored chunk.
fn roomy() -> Body {
    Body::Chunked(vec![(noise(4096), true), (tail(), false)])
}

/// A body a [`roomy`] row takes: 4096 bytes of `fill`, then the stored chunk as it is.
fn body_of(fill: u8) -> Vec<u8> {
    let mut body = vec![fill; 4096];
    body.extend(tail());
    body
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// An install holding `x64/a.rpf` (rows `data/body.bin`, `data/other.bin`, `data/tight.bin`, which
/// takes no noise, and `maps/inner.rpf` holding `data/deep.bin`) and `b.rpf` (`data/body.bin`).
fn an_install() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("a temp install");
    let inner = fixture::archive(&[
        ("a.bin", Body::Raw(b"a".to_vec())),
        ("data/deep.bin", roomy()),
    ]);
    let a = fixture::archive(&[
        ("data/body.bin", roomy()),
        ("data/other.bin", roomy()),
        (
            "data/tight.bin",
            Body::Chunked(vec![(vec![0u8; 4096], true)]),
        ),
        ("maps/inner.rpf", Body::Nested(inner)),
    ]);
    put(&root.path().join("x64/a.rpf"), &a);
    put(
        &root.path().join("b.rpf"),
        &fixture::archive(&[("data/body.bin", roomy())]),
    );
    root
}

/// A package named `name` in a folder of `root`, each file `(archive, row, body)` with the row's
/// nesting levels split by `>`, written and read back.
fn package(root: &Path, name: &str, files: &[(&str, &str, Vec<u8>)]) -> (PathBuf, ModPackage) {
    let dir = root.join(name);
    let mut listed = Vec::new();
    for (i, (archive, row, body)) in files.iter().enumerate() {
        let at = format!("bodies/{i}.bin");
        put(&dir.join(&at), body);
        listed.push(ModFile {
            archive: archive.to_string(),
            row: row.split('>').map(str::to_owned).collect(),
            body: at,
        });
    }
    let made = ModPackage {
        name: name.to_owned(),
        version: "1.0".to_owned(),
        author: "a test".to_owned(),
        about: String::new(),
        files: listed,
    };
    made.write(&dir).expect("the manifest is written");
    let read = ModPackage::read(&dir).expect("the package reads back");
    assert_eq!(read, made);
    (dir, read)
}

/// Every file under `root` by its path from it, with its bytes.
fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(&folder).unwrap() {
            let path = item.unwrap().path();
            // The install journal records each install and stays, as History lists it.
            if path.ends_with(".openrage/journal") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                files.insert(name.replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// Row `entry` of the archive at `path` read through its table, inside the nested archive at top
/// entry `nested` where one is given.
fn row(path: &Path, nested: Option<usize>, entry: u32) -> Vec<u8> {
    let keys = fixture::keys();
    let bytes = std::fs::read(path).unwrap();
    let mut file = Cursor::new(&bytes[..]);
    let mut mount = Gta6Mount::open_root(&mut file, &keys).expect("the table opens");
    if let Some(at) = nested {
        let entry = mount.archive.entries[at].clone();
        mount = mount
            .open_nested(&mut file, &entry, &keys)
            .expect("the nested table opens");
    }
    read_row_by_chunks(&mount, &mut file, &keys, entry).expect("the row reads")
}

fn go() -> impl FnMut(u64, u64) -> bool {
    |_: u64, _: u64| true
}

#[test]
fn uninstalling_and_a_shorter_list_restore_byte_identical_originals() {
    let root = an_install();
    let packs = tempfile::tempdir().unwrap();
    let one = package(
        packs.path(),
        "one",
        &[("x64/a.rpf", "data/body.bin", body_of(1))],
    );
    let other = package(
        packs.path(),
        "other",
        &[("b.rpf", "data/body.bin", body_of(2))],
    );
    let keys = fixture::keys();
    let before = snapshot(root.path());

    install(root.path(), &keys, &[one.clone(), other.clone()], &mut go()).expect("both install");
    assert_eq!(row(&root.path().join("b.rpf"), None, 0), body_of(2));
    let report =
        install(root.path(), &keys, std::slice::from_ref(&one), &mut go()).expect("one is left");
    assert_eq!(report.restored, ["b.rpf"]);
    assert_eq!(report.unchanged, ["x64/a.rpf"]);
    assert!(std::fs::read(root.path().join("b.rpf")).unwrap() == before["b.rpf"]);
    assert_eq!(installed(root.path()).unwrap().archives, ["x64/a.rpf"]);

    uninstall_all(root.path()).expect("it uninstalls");
    assert!(
        snapshot(root.path()) == before,
        "every original is back, the state gone"
    );
    assert_eq!(installed(root.path()).unwrap().order, Vec::<String>::new());

    install(root.path(), &keys, &[one, other], &mut go()).expect("both install");
    install(root.path(), &keys, &[], &mut go()).expect("an empty list");
    assert!(snapshot(root.path()) == before, "an empty list is no mod");
}

/// Over the smallest archive at a real build's root holding a clear chunk-tabled row, a package giving
/// that row its own body plans as a patched copy. Install-gated, and it only reads the build: a plan
/// writes nothing.
#[test]
fn a_gta6_build_row_given_its_own_body_plans_as_a_patched_copy() {
    const BUILD_ENV: &str = "OPENRAGE_GTA6_BUILD";
    let what = "gta6 mod plan over a build's row";
    let env = |var: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.exists())
    };
    let snapshot_env = or_io::container::rpf::GTA6_SNAPSHOT_ENV;
    let (Some(snapshot), Some(build)) = (env(snapshot_env), env(BUILD_ENV)) else {
        or_test_support::skip_install(what, format_args!("set {snapshot_env} and {BUILD_ENV}"));
        return;
    };
    let bytes = std::fs::read(&snapshot).expect("the snapshot reads");
    let keys = if is_masked(&bytes) {
        let Some(exe) = env(or_io::container::rpf::GTA6_EXE_ENV) else {
            or_test_support::skip_install(what, "the snapshot is masked: set the executable too");
            return;
        };
        let plain = decode_masked(&bytes, &std::fs::read(exe).unwrap()).expect("it unmasks");
        GtaViKeys::parse(&plain).expect("the keys open")
    } else {
        GtaViKeys::parse(&bytes).expect("the keys open")
    };
    let mut archives: Vec<(u64, PathBuf)> = std::fs::read_dir(&build)
        .unwrap()
        .filter_map(|item| item.ok().map(|i| i.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpf")))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p)))
        .filter(|(len, _)| *len <= 64 << 20)
        .collect();
    archives.sort();
    let found = archives.into_iter().find_map(|(_, source)| {
        let mut file = std::fs::File::open(&source).ok()?;
        let mount = Gta6Mount::open_root(&mut file, &keys).ok()?;
        let name = source.file_name()?.to_string_lossy().into_owned();
        let row = mount.archive.entries.iter().find_map(|entry| {
            let small = entry.real.is_some_and(|n| n <= 4 << 20);
            let chunked = or_io::container::rpf::gta6_chunk_table::entry_chunks(
                &mount.archive,
                entry.index as usize,
            )
            .is_ok_and(|t| t.is_some());
            if !small || !chunked || entry.cipher.is_some() || entry.name64 == 0 {
                return None;
            }
            let body = read_row_by_chunks(&mount, &mut file, &keys, entry.index).ok()?;
            Some((entry.name64, body))
        });
        row.map(|(name64, body)| (name, name64, body))
    });
    let Some((archive, name64, body)) = found else {
        panic!("{what}: no root archive of at most 64 MiB holds a clear chunk-tabled row");
    };
    let packs = tempfile::tempdir().unwrap();
    let row = format!("hash_{name64:016x}");
    let own = package(
        packs.path(),
        "own",
        &[(archive.as_str(), row.as_str(), body)],
    );
    let report = plan_install(&build, &keys, &[own], &mut go()).expect("it plans");
    assert_eq!(report.patched, [archive]);
}
