//! Hermetic checks of the mods folder: manifests parsed and written, mods listed, applied to
//! archives the container writer builds under a synthetic white-box key, and restored. No game
//! byte is involved.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use super::*;
use crate::container::rpf::gta6_container_write::{build, Rpf9IndexKey, Rpf9NewBody};

const KEY_ID: u32 = 0xDEAD_BEEF;
const REGISTRY_ID: u64 = 0xDEAD_BEEF_0200_0000;
const BOOTSTRAP_REGISTRY_ID: u64 = 0x1000_0001_0200_0000;
const CONTENT_KEY_ID: u32 = 0x1000_0029;
/// The round tables feeding each output lane of the index cipher.
const LANES: [[usize; 4]; 4] = [[0, 13, 10, 7], [1, 14, 4, 11], [5, 2, 8, 15], [9, 6, 12, 3]];
const WORDS: usize = 60;
const MAPS: usize = 16;
const MAP_LEN: usize = 256;
const BLOB_LEN: usize = 4 + WORDS * 4 + MAPS * MAP_LEN;

fn push_perm(out: &mut Vec<u8>, k: usize) {
    for x in 0..256usize {
        out.push(((x + k * 7 + 1) % 256) as u8);
    }
}

fn mix8(b: u8) -> u8 {
    let mut y = 0u8;
    let mut acc = 0u8;
    for i in (0..8).rev() {
        acc ^= (b >> i) & 1;
        y |= acc << i;
    }
    y
}

/// A synthetic snapshot: the bootstrap and one archive index key (byte permutations and invertible
/// affine round tables, the shape the encrypt side inverts), then one content key.
fn snapshot() -> Vec<u8> {
    let mut slot_of = [0usize; 16];
    for lane in LANES.iter() {
        for (slot, &k) in lane.iter().enumerate() {
            slot_of[k] = slot;
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"ORGTAVIK");
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0x4342u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 32]);
    out.extend_from_slice(&[0x11u8; 16]);
    out.extend_from_slice(&((MAPS * MAP_LEN) as u32).to_le_bytes());
    for k in 0..MAPS {
        push_perm(&mut out, k);
    }
    out.extend_from_slice(&((MAPS * MAP_LEN * 4) as u32).to_le_bytes());
    for (k, &slot) in slot_of.iter().enumerate() {
        let constant = 0x0A0B_0C0Du32.wrapping_mul(k as u32 + 1);
        for x in 0..256u32 {
            let s = (x as u8).rotate_left(3) ^ (k as u8).wrapping_mul(0x5B);
            out.extend_from_slice(&(constant ^ (u32::from(mix8(s)) << (slot * 8))).to_le_bytes());
        }
    }
    out.extend_from_slice(&2u32.to_le_bytes());
    for &id in &[BOOTSTRAP_REGISTRY_ID, REGISTRY_ID] {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&(BLOB_LEN as u32).to_le_bytes());
        out.extend_from_slice(&[0x8e, 0x9b, 0x3b, 0x4e]);
        for w in 0..WORDS as u32 {
            out.extend_from_slice(&(w.wrapping_mul(2_654_435_761) ^ id as u32).to_le_bytes());
        }
        for k in 0..MAPS {
            push_perm(&mut out, k + 3);
        }
    }
    // The content section: CTR tag, the two shared tables, one key blob.
    out.extend_from_slice(&0x5243u32.to_le_bytes());
    out.extend_from_slice(&4096u32.to_le_bytes());
    out.extend((0..4096).map(|i| (i * 3 + 1) as u8));
    out.extend_from_slice(&16384u32.to_le_bytes());
    out.extend((0..16384).map(|i| (i * 5 + 7) as u8));
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&((u64::from(CONTENT_KEY_ID) << 32) | 0x0200_0000).to_le_bytes());
    out.extend_from_slice(&4340u32.to_le_bytes());
    out.extend_from_slice(&[0x5d, 0xce, 0x18, 0x27]);
    out.extend((0..60u32).flat_map(|w| w.wrapping_mul(0x12345).to_le_bytes()));
    out.extend((0..4096).map(|i| (i * 7 + 3) as u8));
    out
}

fn keys() -> GtaViKeys {
    GtaViKeys::parse(&snapshot()).expect("the synthetic snapshot parses")
}

fn xorshift(n: usize, seed: u32) -> impl Iterator<Item = u32> {
    let mut x = seed.wrapping_mul(0x9E37_79B9) | 1;
    (0..n).map(move |_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    })
}

/// Bytes of sixteen letters, which deflate to about half.
fn letters(n: usize, seed: u32) -> Vec<u8> {
    xorshift(n, seed).map(|x| b'a' + (x >> 28) as u8).collect()
}

/// Bytes that do not deflate.
fn noise(n: usize, seed: u32) -> Vec<u8> {
    xorshift(n, seed).map(|x| (x >> 24) as u8).collect()
}

/// A body the writer stores as a zlib chunk, a stored chunk and a zlib tail.
fn body() -> Vec<u8> {
    [letters(0x10000, 1), noise(0x10000, 2), letters(20_000, 3)].concat()
}

/// A body of the same length as `body` with a run of one letter in its tail chunk, so its changed
/// chunk still fits the stored size its table states.
fn changed_body() -> Vec<u8> {
    let mut new = body();
    new[0x20000 + 100..0x20000 + 4100].fill(b'a');
    new
}

fn built(entries: Vec<(&str, Rpf9NewBody)>) -> Vec<u8> {
    let entries: Vec<(String, Rpf9NewBody)> = entries
        .into_iter()
        .map(|(n, b)| (n.to_owned(), b))
        .collect();
    let key = Rpf9IndexKey {
        key_id: KEY_ID,
        iv: [0x33; 16],
    };
    let plan = build(
        &entries,
        crate::platform::Platform::XboxSeries,
        &key,
        &keys(),
    )
    .expect("built");
    let mut out = Vec::new();
    plan.write_to(&mut Cursor::new(Vec::<u8>::new()), &mut out)
        .expect("written");
    out
}

/// The archive the mods of a test apply to: two chunked rows.
fn archive() -> Vec<u8> {
    built(vec![
        ("docs/a.txt", Rpf9NewBody::Chunked(body())),
        ("docs/b.txt", Rpf9NewBody::Chunked(letters(30_000, 9))),
    ])
}

/// A build folder holding `archive` as `test.rpf`, and the folder beside it for its mods.
fn build_root(archive: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let root = dir.path().join("build");
    std::fs::create_dir_all(&root).expect("the build folder");
    std::fs::write(root.join("test.rpf"), archive).expect("the archive is written");
    let mods = root.join(MODS_FOLDER);
    std::fs::create_dir_all(&mods).expect("the mods folder");
    (dir, root, mods)
}

/// A mod folder holding a manifest for one replacement and the file it ships.
fn write_mod(mods: &Path, name: &str, game_path: &str, body: &[u8]) {
    let dir = mods.join(name);
    std::fs::create_dir_all(dir.join("files")).expect("the mod folder");
    std::fs::write(
        dir.join(MANIFEST_FILE),
        write_manifest(&ModManifest {
            name: name.to_owned(),
            author: "a test".into(),
            version: "1.0".into(),
            replacements: vec![Replacement {
                archive: game_path
                    .split_once('/')
                    .map(|(a, _)| a.to_owned())
                    .unwrap_or_default(),
                row: game_path
                    .split_once('/')
                    .map(|(_, r)| r.to_owned())
                    .unwrap_or_default(),
                file: "files/body.bin".into(),
            }],
        }),
    )
    .expect("the manifest is written");
    std::fs::write(dir.join("files/body.bin"), body).expect("the body is written");
}

/// Row `entry` of the archive at `path`, read by the mount's own reader.
fn read_back(path: &Path, entry: u32) -> Vec<u8> {
    read_back_nested(path, &[], entry)
}

/// Row `entry` of the archive at `path`, through the nested archives the indices name.
fn read_back_nested(path: &Path, nested: &[u32], entry: u32) -> Vec<u8> {
    let mut file = std::fs::File::open(path).expect("open the archive");
    let mut mount = Gta6Mount::open_root(&mut file, &keys()).expect("the table opens");
    for &index in nested {
        let step = mount.archive.entries[index as usize].clone();
        mount = mount
            .open_nested(&mut file, &step, &keys())
            .expect("the nested archive");
    }
    let row = &mount.archive.entries[entry as usize];
    mount
        .read_entry(&mut file, row)
        .expect("the row reads back")
}

fn resolver() -> NameResolver {
    NameResolver::new()
}

#[test]
fn a_manifest_round_trips_its_fields_and_escapes_its_text() {
    let manifest = ModManifest {
        name: "Tom & Jerry <team>".into(),
        author: "a person".into(),
        version: "1.2".into(),
        replacements: vec![Replacement {
            archive: "packs.rpf".into(),
            row: "nested.rpf/0x1234abcd".into(),
            file: "files/new body.bin".into(),
        }],
    };
    let written = write_manifest(&manifest);
    let parsed = parse_manifest(&written).expect("the manifest parses back");
    assert_eq!(parsed, manifest, "what is written is what parses back");
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(&written);
    assert_eq!(
        parse_manifest(&with_bom).expect("a byte-order mark is passed over"),
        manifest,
        "a Windows editor's byte-order mark changes nothing"
    );
}

#[test]
fn a_manifest_of_another_dialect_still_reads() {
    // Lenny's Mod Loader's own shape, with the elements a GTA VI manifest does not name.
    let xml = br#"<?xml version="1.0" encoding="utf-8"?>
<EasyInstall>
    <Name>Replace game strings</Name>
    <Author>LMS</Author>
    <Version>1.0.0</Version>
    <Link>https://example.com</Link>
    <Metadata></Metadata>
    <ResourceGroups>
        <ResourceGroup name="More assertive peds">
            <Description>Skipped whole with what it holds.</Description>
            <Resources><Resource>peds_assertive</Resource></Resources>
        </ResourceGroup>
    </ResourceGroups>
    <Resources>
        <Resource>
            <FileReplacement>
                <GamePath>textures.rpf/0x9E54B50629F7833A</GamePath>
                <FilePath>files\strings.gxt2</FilePath>
            </FileReplacement>
        </Resource>
    </Resources>
</EasyInstall>"#;
    let parsed = parse_manifest(xml).expect("the manifest parses");
    assert_eq!(parsed.name, "Replace game strings");
    assert_eq!(
        parsed.replacements,
        vec![Replacement {
            archive: "textures.rpf".into(),
            row: "0x9E54B50629F7833A".into(),
            // A backslash is read as a separator, as a person writing Windows paths means it.
            file: "files/strings.gxt2".into(),
        }]
    );
}

#[test]
fn a_manifest_refuses_what_it_cannot_apply() {
    let bad = |bytes: &[u8], why: &str| {
        let error = parse_manifest(bytes).expect_err(why);
        assert!(error.to_string().contains(why), "{error}");
    };
    bad(b"<Other/>no root", "no EasyInstall element");
    bad(
        br#"<EasyInstall><Resources><Resource><FileReplacement>
            <GamePath>textures.rpf</GamePath><FilePath>files/a</FilePath>
        </FileReplacement></Resource></Resources></EasyInstall>"#,
        "names no row",
    );
    bad(
        br#"<EasyInstall><Resources><Resource><FileReplacement>
            <GamePath>docs/a.txt</GamePath><FilePath>files/a</FilePath>
        </FileReplacement></Resource></Resources></EasyInstall>"#,
        "names no archive",
    );
    bad(
        br#"<EasyInstall><Resources><Resource><FileReplacement>
            <GamePath>textures.rpf/a</GamePath><FilePath>../outside</FilePath>
        </FileReplacement></Resource></Resources></EasyInstall>"#,
        "leaves its mod folder",
    );
    bad(
        br#"<EasyInstall><Resources><Resource><FileReplacement>
            <GamePath>textures.rpf/a</GamePath><FilePath></FilePath>
        </FileReplacement></Resource></Resources></EasyInstall>"#,
        "names no FilePath",
    );
    bad(
        br#"<EasyInstall><Resources><Resource>
        </Resource></Resources></EasyInstall>"#,
        "no FileReplacement",
    );
}

#[test]
fn list_mods_lists_a_disabled_mod_and_refuses_a_broken_manifest() {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let mods = dir.path().join(MODS_FOLDER);
    assert!(
        list_mods(&dir.path().join("nowhere")).unwrap().is_empty(),
        "a mods folder that does not exist is no error"
    );
    std::fs::create_dir_all(mods.join("zeta/files")).expect("a mod folder");
    std::fs::write(
        mods.join("zeta").join(MANIFEST_FILE),
        write_manifest(&ModManifest {
            name: "Zeta".into(),
            replacements: vec![Replacement {
                archive: "test.rpf".into(),
                row: "0".into(),
                file: "files/body.bin".into(),
            }],
            ..ModManifest::default()
        }),
    )
    .expect("the manifest");
    std::fs::create_dir_all(mods.join("alpha.disabled")).expect("a disabled folder");
    std::fs::write(
        mods.join("alpha.disabled").join(MANIFEST_FILE),
        write_manifest(&ModManifest {
            name: "Alpha".into(),
            replacements: vec![Replacement {
                archive: "test.rpf".into(),
                row: "0".into(),
                file: "files/body.bin".into(),
            }],
            ..ModManifest::default()
        }),
    )
    .expect("the manifest");
    let listed = list_mods(&mods).expect("the mods are listed");
    assert_eq!(
        listed.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["alpha.disabled", "zeta"],
        "by folder name"
    );
    assert!(!listed[0].enabled, "the disabled mod does not apply");
    assert!(listed[1].enabled);

    std::fs::create_dir_all(mods.join("broken")).expect("a broken folder");
    std::fs::write(mods.join("broken").join(MANIFEST_FILE), b"<nope/>").expect("the manifest");
    let error = list_mods(&mods).expect_err("the broken mod refuses the listing");
    assert!(error.to_string().contains("broken"), "{error}");
}

#[test]
fn apply_writes_a_patched_copy_per_archive_that_reads_back() {
    let (dir, root, mods) = build_root(&archive());
    write_mod(&mods, "zeta", "test.rpf/0", &changed_body());
    let out = dir.path().join("out");
    let report = apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::Folder(out.clone()),
    )
    .expect("applied");
    assert!(report.written, "{}", report.lines.join("\n"));
    let copy = out.join("test.rpf");
    assert_eq!(copy.metadata().unwrap().len(), archive().len() as u64);
    assert_eq!(
        read_back(&copy, 0),
        changed_body(),
        "the row the mod names holds its body"
    );
    assert_eq!(
        read_back(&copy, 1),
        letters(30_000, 9),
        "the row no mod names is untouched"
    );
    assert_eq!(
        std::fs::read(root.join("test.rpf")).unwrap(),
        archive(),
        "the build's own archive is untouched"
    );
}

#[test]
fn apply_in_place_keeps_the_original_once_and_restores_what_no_mod_names() {
    let (dir, root, mods) = build_root(&archive());
    write_mod(&mods, "zeta", "test.rpf/0", &changed_body());
    let list = list_mods(&mods).unwrap();
    let report =
        apply(&root, &list, &keys(), &resolver(), &ApplyTarget::InPlace).expect("applied in place");
    assert!(report.written, "{}", report.lines.join("\n"));
    let original = root.join(format!("test.rpf{BACKUP_SUFFIX}"));
    assert_eq!(
        std::fs::read(&original).unwrap(),
        archive(),
        "the original is kept once, as it was"
    );
    assert_eq!(
        read_back(&root.join("test.rpf"), 0),
        changed_body(),
        "the build's archive holds the mod"
    );

    // The mod is taken out: the mods folder is the state, and the build follows it.
    std::fs::rename(mods.join("zeta"), mods.join("zeta.disabled")).expect("the mod is disabled");
    let report = apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::InPlace,
    )
    .expect("applied again");
    assert!(report.written, "{}", report.lines.join("\n"));
    assert!(
        report
            .lines
            .iter()
            .any(|line| line.contains("restored to its original")),
        "{}",
        report.lines.join("\n")
    );
    assert_eq!(
        std::fs::read(root.join("test.rpf")).unwrap(),
        archive(),
        "the archive is its original again"
    );
    assert!(!original.exists(), "the kept original is taken back");
    let _ = dir;
}

#[test]
fn apply_takes_a_row_two_mods_name_from_the_later_mod() {
    let (dir, root, mods) = build_root(&archive());
    write_mod(&mods, "aaa", "test.rpf/0", &changed_body());
    let later = {
        let mut body = body();
        body[0x20000 + 100..0x20000 + 4100].fill(b'b');
        body
    };
    write_mod(&mods, "zzz", "test.rpf/0", &later);
    let out = dir.path().join("out");
    let report = apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::Folder(out.clone()),
    )
    .expect("applied");
    assert!(report.written);
    assert!(
        report
            .lines
            .iter()
            .any(|line| line.contains("name one row; the later mod wins")),
        "{}",
        report.lines.join("\n")
    );
    assert_eq!(
        read_back(&out.join("test.rpf"), 0),
        later,
        "the later mod's body is what reads back"
    );
}

#[test]
fn apply_writes_nothing_where_a_row_does_not_fit() {
    let (dir, root, mods) = build_root(&archive());
    // A body longer than the row's real size cannot go in place; the table states the size.
    let mut too_long = body();
    too_long.extend(noise(4096, 7));
    write_mod(&mods, "zeta", "test.rpf/0", &too_long);
    let out = dir.path().join("out");
    let report = apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::Folder(out.clone()),
    )
    .expect("planned");
    assert!(!report.written, "nothing is written");
    assert!(
        report
            .lines
            .iter()
            .any(|line| line.contains("does not fit in place")),
        "{}",
        report.lines.join("\n")
    );
    assert!(!out.join("test.rpf").exists(), "no copy was written");
    assert_eq!(
        std::fs::read(root.join("test.rpf")).unwrap(),
        archive(),
        "the build's archive is untouched"
    );
}

#[test]
fn apply_names_a_row_of_a_nested_archive() {
    let inner = built(vec![("deep/b.txt", Rpf9NewBody::Chunked(body()))]);
    let outer = built(vec![
        ("docs/a.txt", Rpf9NewBody::Chunked(letters(30_000, 9))),
        ("inner.rpf", Rpf9NewBody::Archive(inner)),
    ]);
    let (dir, root, mods) = build_root(&outer);
    write_mod(&mods, "zeta", "test.rpf/1/0", &changed_body());
    let out = dir.path().join("out");
    let report = apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::Folder(out.clone()),
    )
    .expect("applied");
    assert!(report.written, "{}", report.lines.join("\n"));
    assert_eq!(
        read_back_nested(&out.join("test.rpf"), &[1], 0),
        changed_body(),
        "the row of the nested archive holds the mod's body"
    );
    assert_eq!(
        read_back(&out.join("test.rpf"), 0),
        letters(30_000, 9),
        "the outer row is untouched"
    );
}

#[test]
fn apply_with_no_enabled_mod_writes_nothing() {
    let (_dir, root, mods) = build_root(&archive());
    write_mod(&mods, "zeta", "test.rpf/0", &changed_body());
    std::fs::rename(mods.join("zeta"), mods.join("zeta.disabled")).expect("disabled");
    let report = apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::InPlace,
    )
    .expect("applied");
    assert!(!report.written);
    assert_eq!(
        std::fs::read(root.join("test.rpf")).unwrap(),
        archive(),
        "the build is untouched"
    );
}

#[test]
fn revert_restores_every_kept_original() {
    let (_dir, root, mods) = build_root(&archive());
    write_mod(&mods, "zeta", "test.rpf/0", &changed_body());
    apply(
        &root,
        &list_mods(&mods).unwrap(),
        &keys(),
        &resolver(),
        &ApplyTarget::InPlace,
    )
    .expect("applied in place");
    assert!(root.join(format!("test.rpf{BACKUP_SUFFIX}")).exists());
    let lines = revert(&root).expect("reverted");
    assert_eq!(
        std::fs::read(root.join("test.rpf")).unwrap(),
        archive(),
        "the archive is its original again"
    );
    assert!(
        !root.join(format!("test.rpf{BACKUP_SUFFIX}")).exists(),
        "the kept original is taken back"
    );
    assert!(lines.iter().any(|line| line.contains("restored")));
    let again = revert(&root).expect("reverted again");
    assert!(
        again
            .iter()
            .any(|line| line.contains("never applied in place")),
        "{}",
        again.join("\n")
    );
}
