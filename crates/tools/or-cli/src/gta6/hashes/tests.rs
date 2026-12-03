//! Checks of `hashes census` on an archive laid out by hand and enciphered under a synthetic
//! white-box key, a document and a program built here, so no game byte is involved; and, gated on
//! the install, a run over the build.

use super::*;

const REGISTRY_ID: u64 = 0xDEAD_BEEF_0200_0000;
const KEY_ID: u32 = 0xDEAD_BEEF;
const BOOTSTRAP_REGISTRY_ID: u64 = 0x1000_0001_0200_0000;
/// The round tables feeding each output lane of the cipher.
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
    let (mut y, mut acc) = (0u8, 0u8);
    for i in (0..8).rev() {
        acc ^= (b >> i) & 1;
        y |= acc << i;
    }
    y
}

/// A synthetic white-box snapshot holding the bootstrap key and one archive key: byte permutations
/// for the maps and invertible affine round tables, the shape the encrypt side inverts.
fn keys() -> GtaViKeys {
    let mut slot_of = [0usize; 16];
    for lane in LANES.iter() {
        for (slot, &k) in lane.iter().enumerate() {
            slot_of[k] = slot;
        }
    }
    let mut out = b"ORGTAVIK".to_vec();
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
    GtaViKeys::parse(&out).expect("the synthetic snapshot parses")
}

/// What a walk opens and names with, with no lifted listings.
fn with<'a>(keys: &'a GtaViKeys, names: &'a [Source]) -> Gta6<'a> {
    Gta6 {
        keys,
        names,
        natives: None,
    }
}

/// A virtual section the resource writer takes: a zero head, a block-map pointer at 0x08.
fn virtual_section() -> Vec<u8> {
    let mut v: Vec<u8> = (0..0x200)
        .map(|i| ((i * 13 + 2) % 251) as u8 | 0x80)
        .collect();
    v[..8].fill(0);
    v[8..16].copy_from_slice(&0x5000_0040u64.to_le_bytes());
    v[0x40..0x70].fill(0);
    v
}

/// A clear headerless resource stands under a 20-byte row, its body past a 16-byte slot: the row
/// reads past the slot as the resource it holds, and the census counts it read.
#[test]
fn a_clear_headerless_row_is_read_past_its_slot_and_counted() {
    use or_io::container::rpf::gta6_container_write::{build, Rpf9IndexKey, Rpf9NewBody};
    use or_io::container::rpf::{write_rpf9_resource, Rpf9Form, Rpf9Sections};
    use or_io::platform::Platform;
    use std::io::Cursor;

    let loose = write_rpf9_resource(&Rpf9Sections {
        form: Rpf9Form::BlockMapped,
        virtual_section: virtual_section(),
        physical: Vec::new(),
    })
    .expect("a loose resource");
    let (_, want) = read_rpf9_body(Cursor::new(&loose), 0, u64::MAX).expect("the loose file reads");
    let resource = Rpf9NewBody::Resource {
        type_code: 0x02,
        loose,
    };
    let key = Rpf9IndexKey {
        key_id: KEY_ID,
        iv: [0x33; 16],
    };
    let keys = keys();
    let plan = build(
        &[("zq/a.ydr".to_owned(), resource)],
        Platform::XboxSeries,
        &key,
        &keys,
    )
    .expect("it builds");
    let mut bytes = Vec::new();
    (plan.write_to(&mut Cursor::new(Vec::<u8>::new()), &mut bytes)).expect("it is laid out");
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("headerless.rpf");
    std::fs::write(&path, bytes).expect("write the archive");

    let mut file = File::open(&path).expect("the archive");
    let mount = Gta6Mount::open_root(&mut file, &keys).expect("it mounts");
    let entry = &mount.archive.entries[0];
    assert!(
        entry.stored.is_none() && entry.cipher.is_none(),
        "a clear 20-byte row"
    );
    let read = read_row(&mut file, &mount, entry, &keys, DEFAULT_LIMIT);
    assert_eq!(
        read.expect("the row reads"),
        want,
        "the resource past the slot"
    );

    let archives = or_title::install::gta6_files::list(dir.path()).archive_paths();
    let options = Options::default();
    let census = census_gta6(
        dir.path(),
        &archives,
        &options,
        &Cancel::new(),
        &with(&keys, &[]),
    );
    assert_eq!((census.bodies, census.unread), (1, 0));
}

/// The key snapshot and the build the install-gated checks read; `None`, said as a skip, without.
fn the_build(what: &str) -> Option<(GtaViKeys, PathBuf)> {
    let present = |var: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.exists())
    };
    let (Some(snapshot), Some(build)) = (
        present(or_io::container::rpf::GTA6_SNAPSHOT_ENV),
        present("OPENRAGE_GTA6_BUILD"),
    ) else {
        or_test_support::skip_install(
            what,
            format_args!(
                "set {} and OPENRAGE_GTA6_BUILD",
                or_io::container::rpf::GTA6_SNAPSHOT_ENV
            ),
        );
        return None;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    Some((keys, build))
}

/// The clear 20-byte rows met first in the build, which a read at the row's start refused every
/// one of, read past their slot. Install-gated.
#[test]
fn clear_headerless_rows_of_the_build_read_past_their_slot() {
    /// The rows tried, and the deepest nesting walked to find them.
    const TRIES: usize = 16;
    const DEPTH: usize = 3;

    /// Try the clear 20-byte rows of `mount` and of the tables it nests, depth first.
    fn rows(
        file: &mut File,
        mount: &Gta6Mount,
        keys: &GtaViKeys,
        depth: usize,
        tried: &mut Vec<bool>,
    ) {
        for entry in &mount.archive.entries {
            if tried.len() >= TRIES {
                return;
            }
            if mount
                .entry_begins_archive(&mut *file, entry)
                .unwrap_or(false)
            {
                if depth < DEPTH {
                    if let Ok(child) = mount.open_nested(&mut *file, entry, keys) {
                        rows(file, &child, keys, depth + 1, tried);
                    }
                }
                continue;
            }
            let clear_slot = entry.cipher.is_none() && slot_extent(mount, entry).is_some();
            if clear_slot && row_size(mount, entry).is_some_and(|s| s <= 1 << 20) {
                tried.push(read_row(file, mount, entry, keys, DEFAULT_LIMIT).is_ok());
            }
        }
    }

    let what = "clear 20-byte rows of a GTA VI build";
    let Some((keys, build)) = the_build(what) else {
        return;
    };
    let mut tried = Vec::new();
    for path in or_title::install::gta6_files::list(&build).archive_paths() {
        let mut file = File::open(&path).expect("the archive opens");
        if let Ok(root) = Gta6Mount::open_root(&mut file, &keys) {
            rows(&mut file, &root, &keys, 0, &mut tried);
        }
        if tried.len() >= TRIES {
            break;
        }
    }
    if tried.is_empty() {
        or_test_support::skip_install(what, format_args!("no clear 20-byte row was met"));
        return;
    }
    let read = tried.iter().filter(|ok| **ok).count();
    assert!(read > 0, "{read} of {} rows read", tried.len());
}

#[test]
fn the_census_runs_on_the_build_and_prints_its_table() {
    let Some((keys, build)) = the_build("hashes census over a GTA VI build") else {
        return;
    };
    let archives = or_title::install::gta6_files::list(&build).archive_paths();
    assert_eq!(game_of(&archives), Some(Game::Gta6));
    // Top-level tables and a handful of bodies keep the run short.
    let options = Options {
        top_only: true,
        bodies: Cap::at(16, CapUnit::Count("bodies")),
        ..Options::default()
    };
    let census = census_gta6(
        &build,
        &archives,
        &options,
        &Cancel::new(),
        &with(&keys, &[]),
    );
    let table = report(&census, Game::Gta6, &options);
    assert!(census.archives > 0, "{table}");
    assert!(census.count(Space::Name64).seen() > 0, "{table}");
    assert!(census.count(Space::Column).seen() > 0, "{table}");
    for space in SPACES {
        assert!(table.contains(space.label()), "{table}");
    }
}
