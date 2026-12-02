//! Hermetic checks of the in-place patch writer, on archives the container writer builds under a
//! synthetic white-box key and on rows laid out by hand; no game byte is involved.

use std::io::Cursor;
use std::path::PathBuf;

use super::*;
use crate::container::rpf::gta6_archive::{Gta6Archive, Gta6Cipher};
use crate::container::rpf::gta6_chunk_table::{author, one_entry_archive, Table};
use crate::container::rpf::gta6_container_write::{build, Rpf9IndexKey, Rpf9NewBody};
use crate::platform::Platform;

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

fn built(entries: Vec<(&str, Rpf9NewBody)>) -> Vec<u8> {
    let entries: Vec<(String, Rpf9NewBody)> = entries
        .into_iter()
        .map(|(n, b)| (n.to_owned(), b))
        .collect();
    let key = Rpf9IndexKey {
        key_id: KEY_ID,
        iv: [0x33; 16],
    };
    let plan = build(&entries, Platform::XboxSeries, &key, &keys()).expect("built");
    let mut out = Vec::new();
    plan.write_to(&mut Cursor::new(Vec::<u8>::new()), &mut out)
        .expect("written");
    out
}

/// `bytes` as a source file in a scratch folder, and where its copy goes.
fn on_disk(bytes: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("a scratch folder");
    let src = dir.path().join("source.rpf");
    std::fs::write(&src, bytes).expect("the source is written");
    let out = dir.path().join("patched.rpf");
    (dir, src, out)
}

/// Row `entry` of the archive at `base` in `file`, read by the mount's own reader.
fn read_back(file: &Path, base: u64, entry: u32) -> Vec<u8> {
    let mut f = File::open(file).expect("open the copy");
    let mount = Gta6Mount {
        base,
        archive: open_at(&mut f, base, &keys()).expect("the copy's table opens"),
    };
    let e = &mount.archive.entries[entry as usize];
    mount.read_entry(&mut f, e).expect("the row reads back")
}

fn toc_end(file: &[u8], base: usize) -> u64 {
    let header = Rpf9Header::parse(&file[base..base + RPF9_HEADER_SIZE]).expect("a header");
    base as u64 + u64::from(header.toc_end)
}

#[test]
fn a_changed_chunk_that_fits_is_written_and_reads_back_with_every_table_byte_kept() {
    let file = built(vec![
        ("docs/a.txt", Rpf9NewBody::Chunked(body())),
        ("docs/b.txt", Rpf9NewBody::Chunked(letters(30_000, 9))),
    ]);
    let (_dir, src, out) = on_disk(&file);
    let mount = Gta6Mount::open_root(&mut Cursor::new(&file[..]), &keys()).expect("opens");
    let index = |len: usize| {
        mount
            .archive
            .entries
            .iter()
            .position(|e| e.real == Some(len as u64))
            .expect("the entry") as u32
    };
    let (a, b) = (index(body().len()), index(30_000));

    // Letters made runs of one letter deflate shorter than the tail's stored size.
    let mut new = body();
    new[0x20000 + 100..0x20000 + 4100].fill(b'a');
    let patch = BodyPatch {
        base: 0,
        entry: a,
        body: new.clone(),
    };
    let report = write_patched_copy(&src, &out, &keys(), &[patch]).expect("patched");
    assert_eq!(
        std::fs::read(&src).unwrap(),
        file,
        "the source is untouched"
    );

    let plan = &report.plans[0];
    let shape: Vec<(bool, bool)> = plan.chunks.iter().map(|c| (c.zlib, c.changed)).collect();
    assert_eq!(shape, [(true, false), (false, false), (true, true)]);
    assert_eq!(report.chunks_changed, 1);
    let tail = plan.chunks[2];
    assert_eq!(report.bytes_written, u64::from(tail.ceiling));
    assert!(tail.new_stored < tail.ceiling, "{tail:?}");

    // Every byte but the one chunk's is the source's, the table among them.
    let copy = std::fs::read(&out).unwrap();
    assert_eq!(copy.len(), file.len());
    let (at, bytes) = &plan.writes[0];
    let (from, to) = (*at as usize, *at as usize + bytes.len());
    assert!(copy[..from] == file[..from] && copy[to..] == file[to..]);
    assert!(report.table_spans.contains(&(0, toc_end(&file, 0))));
    assert!(from as u64 >= toc_end(&file, 0));

    assert_eq!(read_back(&out, 0, a), new);
    assert_eq!(read_back(&out, 0, b), letters(30_000, 9));
}

#[test]
fn an_unchanged_body_patches_to_a_byte_identical_copy() {
    let file = built(vec![("docs/a.txt", Rpf9NewBody::Chunked(body()))]);
    let (_dir, src, out) = on_disk(&file);
    let patch = BodyPatch {
        base: 0,
        entry: 0,
        body: body(),
    };
    let report = write_patched_copy(&src, &out, &keys(), &[patch]).expect("patched");
    assert_eq!((report.chunks_changed, report.bytes_written), (0, 0));
    assert_eq!(std::fs::read(&out).unwrap(), file);
    let mut partial = out.as_os_str().to_owned();
    partial.push(".partial");
    assert!(
        !std::path::Path::new(&partial).exists(),
        "the partial copy is renamed"
    );
}

#[test]
fn a_stopped_copy_leaves_no_file_and_a_whole_one_is_told_to_its_end() {
    let file = built(vec![("docs/a.txt", Rpf9NewBody::Chunked(body()))]);
    let (_dir, src, out) = on_disk(&file);
    let mut new = body();
    new[0x10000..0x20000].copy_from_slice(&noise(0x10000, 8));
    let patch = BodyPatch {
        base: 0,
        entry: 0,
        body: new.clone(),
    };
    let plan = || plan_patch(&mut Cursor::new(&file[..]), &keys(), &patch).expect("planned");
    let mut partial = out.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let len = file.len() as u64;

    // Stopped before a byte is copied, and stopped once every byte is.
    for stop_at in [0, len] {
        let mut asked_after = 0;
        let mut stopped = false;
        let refused = write_planned_copy_with(&src, &out, &keys(), vec![plan()], &mut |done, _| {
            asked_after += usize::from(stopped);
            stopped = stopped || done >= stop_at;
            !stopped
        });
        assert!(
            matches!(&refused, Err(CopyRefusal::Stopped { out: o }) if *o == out),
            "{refused:?}"
        );
        assert!(refused.unwrap_err().to_string().contains("stopped"));
        assert_eq!(asked_after, 0, "a stopped copy is not asked again");
        assert!(
            !out.exists() && !partial.exists(),
            "a stopped copy leaves no file"
        );
        assert_eq!(
            std::fs::read(&src).unwrap(),
            file,
            "the source is untouched"
        );
    }

    let mut told = Vec::new();
    let report = write_planned_copy_with(&src, &out, &keys(), vec![plan()], &mut |done, total| {
        told.push((done, total));
        true
    })
    .expect("the copy is written");
    assert_eq!(told.first(), Some(&(0, len)));
    assert_eq!(told.last(), Some(&(len, len)), "the tick reaches the total");
    assert!(told.windows(2).all(|w| w[0].0 <= w[1].0), "{told:?}");
    assert_eq!(report.chunks_changed, 1);
    assert_eq!(read_back(&out, 0, 0), new);
    assert!(!partial.exists(), "the partial copy is renamed");
}

#[test]
fn what_cannot_go_in_place_is_refused_by_name_and_writes_nothing() {
    let file = built(vec![("docs/a.txt", Rpf9NewBody::Chunked(body()))]);
    let (_dir, src, out) = on_disk(&file);
    let plan = |body: Vec<u8>, entry: u32| {
        let patch = BodyPatch {
            base: 0,
            entry,
            body,
        };
        plan_patch(&mut Cursor::new(&file[..]), &keys(), &patch)
    };
    let want = body().len() as u64;
    assert!(matches!(
        plan([body(), vec![0]].concat(), 0),
        Err(PatchRefusal::Length { entry: 0, got, want: w }) if got == want + 1 && w == want
    ));
    let mut noisy = body();
    noisy[..0x10000].copy_from_slice(&noise(0x10000, 7));
    let refused = plan(noisy.clone(), 0).expect_err("noise fits no deflated chunk");
    let PatchRefusal::ChunkDoesNotFit {
        entry: 0,
        chunk: 0,
        deflated,
        optimal,
        ceiling,
        ..
    } = &refused
    else {
        panic!("{refused}");
    };
    let ceiling = *ceiling as usize;
    assert!(*deflated > ceiling && *optimal > ceiling, "{refused}");
    let said = refused.to_string();
    assert!(
        said.contains(&format!("{deflated} bytes by the tree's deflater"))
            && said.contains(&format!("to {optimal} by an optimal parse")),
        "{said}"
    );
    assert!(matches!(plan(body(), 5), Err(PatchRefusal::NoRow { .. })));

    let patch = |body: Vec<u8>| BodyPatch {
        base: 0,
        entry: 0,
        body,
    };
    assert!(write_patched_copy(&src, &out, &keys(), &[patch(noisy)]).is_err());
    assert!(!out.exists(), "a refused patch writes no copy");
    assert!(write_patched_copy(&src, &src, &keys(), &[]).is_err());
    std::fs::write(&out, b"kept").unwrap();
    let refused = write_patched_copy(&src, &out, &keys(), &[patch(body())]).unwrap_err();
    assert!(
        refused.to_string().contains("only to a new file"),
        "{refused}"
    );
    assert_eq!(
        std::fs::read(&out).unwrap(),
        b"kept",
        "an existing file is left as it is"
    );
    std::fs::remove_file(&out).unwrap();
    assert!(write_patched_copy(&src, &out, &keys(), &[patch(body()), patch(body())]).is_err());
    assert_eq!(std::fs::read(&src).unwrap(), file);
}

/// Words of a small vocabulary in a random order: text whose matches an optimal parse chooses
/// better than the tree's deflater at its best level.
fn words(n: usize, seed: u32) -> Vec<u8> {
    let vocabulary: Vec<Vec<u8>> = xorshift(64, seed)
        .map(|x| letters(3 + (x % 7) as usize, x))
        .collect();
    let mut out = Vec::with_capacity(n + 16);
    for x in xorshift(n, seed ^ 0x5A5A) {
        if out.len() >= n {
            break;
        }
        out.extend_from_slice(&vocabulary[(x >> 26) as usize]);
        out.push(b' ');
    }
    out.truncate(n);
    out
}

fn pad16(v: &mut Vec<u8>) {
    v.resize(v.len().next_multiple_of(16), 0);
}

/// A two-entry archive whose entry 0 has `chunks` for its table (mode 3 where its sizes fit 64 KiB,
/// else mode 4) and entry 1 none.
fn tabled(chunks: Vec<Chunk>) -> Gta6Archive {
    let small = |c: &Chunk| c.inflated <= 0x10000 && c.stored <= 0x10000;
    let mode = if chunks.iter().all(small) { 3 } else { 4 };
    let (u1, words) = author(&Table { mode, chunks }).expect("authored");
    let mut cell_and_heap = 8u32.to_le_bytes().to_vec();
    cell_and_heap.extend_from_slice(&u1.to_le_bytes());
    for word in words {
        cell_and_heap.extend_from_slice(&word.to_le_bytes());
    }
    one_entry_archive(&cell_and_heap)
}

fn row(index: u32, stored: usize, real: usize, cipher: Option<Gta6Cipher>) -> Gta6Entry {
    Gta6Entry {
        index,
        name64: 0,
        name32: None,
        name: None,
        start: Some(0x40),
        stored: Some(stored as u64),
        real: Some(real as u64),
        class: Some(0x0B),
        cipher,
    }
}

#[test]
fn a_ciphered_row_is_re_enciphered_where_its_framing_covers_it() {
    let keys = keys();
    let (a, b, c) = (letters(0x2000, 11), noise(0x3000, 12), letters(0x1800, 13));
    let (za, zc) = (deflate(&a, 9, true).unwrap(), deflate(&c, 9, true).unwrap());
    let mut plain = za.clone();
    pad16(&mut plain);
    let b_off = plain.len();
    plain.extend_from_slice(&b);
    plain.extend_from_slice(&zc);
    pad16(&mut plain);
    let chunk = |inflated: usize, stored: usize, zlib| Chunk {
        inflated: inflated as u32,
        stored: stored as u32,
        zlib,
    };
    let mut archive = tabled(vec![
        chunk(a.len(), za.len(), true),
        chunk(b.len(), b.len(), false),
        chunk(c.len(), zc.len(), true),
    ]);

    // Head and first window enciphered to 0x800, clear to 0x2400, enciphered to 0x2800, …
    let framing = [0x400, 0x400, 0x1C00, 0, 4];
    let iv = [0x11u8; 16];
    let mut enciphered = plain.clone();
    decrypt_extent(&mut enciphered, &framing, &iv, |slice, ctr| {
        keys.content_decrypt(CONTENT_KEY_ID, ctr, slice).unwrap()
    });
    let file = [vec![0u8; 0x40], enciphered.clone()].concat();
    let cipher = Gta6Cipher {
        key_id: CONTENT_KEY_ID,
        cipher_type: 17,
        iv,
        framing,
    };
    let entry = row(
        0,
        enciphered.len(),
        a.len() + b.len() + c.len(),
        Some(cipher),
    );
    archive.entries = vec![entry.clone()];
    let mount = Gta6Mount { base: 0, archive };
    let old = [a.clone(), b.clone(), c.clone()].concat();
    let read = |bytes: &[u8]| {
        mount
            .read_entry_decrypted(&mut Cursor::new(bytes), &entry, &keys)
            .unwrap()
    };
    assert_eq!(read(&file), old);

    let mut new = old.clone();
    new[a.len()..a.len() + b.len()].copy_from_slice(&noise(0x3000, 14));
    let patch = BodyPatch {
        base: 0,
        entry: 0,
        body: new.clone(),
    };
    let plan = plan_in(
        &mount,
        &mut Cursor::new(&file[..]),
        &keys,
        &patch,
        OPTIMAL_CAP,
        &mut |_, _| true,
    )
    .expect("planned");
    assert!(plan.ciphered);
    let changed: Vec<bool> = plan.chunks.iter().map(|c| c.changed).collect();
    assert_eq!(changed, [false, true, false]);
    let mut copy = file.clone();
    for (at, bytes) in &plan.writes {
        copy[*at as usize..][..bytes.len()].copy_from_slice(bytes);
    }
    assert_eq!(read(&copy), new);

    // The stored chunk crosses a clear window, which holds the new plaintext, and an enciphered one.
    assert!(b_off <= 0x2000 && b_off + b.len() >= 0x2500);
    let body_at = |extent: usize| a.len() + extent - b_off;
    assert_eq!(
        copy[0x40 + 0x2000..0x40 + 0x2100],
        new[body_at(0x2000)..body_at(0x2100)]
    );
    assert_ne!(
        copy[0x40 + 0x2400..0x40 + 0x2500],
        new[body_at(0x2400)..body_at(0x2500)]
    );
    // The deflated chunks are the source's bytes.
    assert!(copy[..0x40 + b_off] == file[..0x40 + b_off]);
    assert!(copy[0x40 + b_off + b.len()..] == file[0x40 + b_off + b.len()..]);
}

/// A one-entry archive whose row holds `chunks`' stored bytes, each laid at a 16-aligned offset.
fn laid(chunks: &[(Vec<u8>, Chunk)]) -> (Gta6Mount, Gta6Entry, Vec<u8>) {
    let mut held = Vec::new();
    for (bytes, _) in chunks {
        held.extend_from_slice(bytes);
        pad16(&mut held);
    }
    let mut archive = tabled(chunks.iter().map(|(_, c)| *c).collect());
    let real = chunks.iter().map(|(_, c)| c.inflated as usize).sum();
    let entry = row(0, held.len(), real, None);
    archive.entries = vec![entry.clone()];
    let file = [vec![0u8; 0x40], held].concat();
    (Gta6Mount { base: 0, archive }, entry, file)
}

/// The words an [`OPTIMAL_PART`] of [`sparse_words`] opens with.
const SPARSE: usize = OPTIMAL_PART / 8;

/// Each part a run of one text's words then zeros: a chunk of many parts whose optimal parse is quick.
fn sparse_words(n: usize, seed: u32) -> Vec<u8> {
    let text = words(n / 8 + SPARSE, seed);
    let mut out = vec![0u8; n];
    for (i, part) in out.chunks_mut(OPTIMAL_PART).enumerate() {
        let k = part.len().min(SPARSE);
        part[..k].copy_from_slice(&text[i * SPARSE..][..k]);
    }
    out
}

/// A one-chunk row whose chunk the optimal parse alone fits, and its old content filling that ceiling.
fn only_optimal_fits(new: &[u8]) -> (Gta6Mount, Gta6Entry, Vec<u8>) {
    let (shortest, ceiling, _) =
        deflate_to(new, true, 0, OPTIMAL_CAP, &mut |_| true).expect_err("nothing fits no bytes");
    assert!(
        shortest > ceiling,
        "the tree's deflater makes {shortest} bytes and the optimal parse {ceiling}: the case needs \
         content the optimal parse deflates shorter"
    );
    let mut old = new.to_vec();
    for part in old.chunks_mut(OPTIMAL_PART) {
        let k = part.len().min(SPARSE);
        part[..k].fill(b'a');
    }
    let (stored, _, _) = deflate_to(&old, true, ceiling, OPTIMAL_CAP, &mut |_| true)
        .expect("the old content fills the ceiling");
    let chunk = Chunk {
        inflated: new.len() as u32,
        stored: ceiling as u32,
        zlib: true,
    };
    let (mount, entry, file) = laid(&[(stored, chunk)]);
    assert_eq!(
        mount.read_entry(&mut Cursor::new(&file), &entry).unwrap(),
        old
    );
    (mount, entry, file)
}

#[test]
fn a_one_mebibyte_chunk_past_the_old_cap_is_patched_by_the_optimal_parse() {
    let new = sparse_words(1 << 20, 71);
    let (mount, entry, file) = only_optimal_fits(&new);
    let patch = BodyPatch {
        base: 0,
        entry: 0,
        body: new.clone(),
    };
    let mut ticks = Vec::new();
    let plan = plan_in(
        &mount,
        &mut Cursor::new(&file[..]),
        &keys(),
        &patch,
        OPTIMAL_CAP,
        &mut |d, t| {
            ticks.push((d, t));
            true
        },
    )
    .expect("the optimal parse fits a 1 MiB chunk");
    let chunk = plan.chunks[0];
    assert!(chunk.changed && chunk.optimal, "{chunk:?}");
    assert_eq!(chunk.new_stored, chunk.ceiling);
    // The count climbs a part at a time to the body's length, which every tick states.
    let total = new.len() as u64;
    assert!(ticks.iter().all(|&(_, t)| t == total), "{ticks:?}");
    assert!(ticks.windows(2).all(|w| w[0].0 <= w[1].0), "{ticks:?}");
    assert_eq!(ticks.last().map(|t| t.0), Some(total));
    let parts = (ticks.iter()).filter(|&&(d, _)| d > 0 && d < total).count();
    assert!(parts >= (1 << 20) / OPTIMAL_PART - 1, "{ticks:?}");
    let mut copy = file.clone();
    for (at, bytes) in &plan.writes {
        copy[*at as usize..][..bytes.len()].copy_from_slice(bytes);
    }
    assert_eq!(
        mount.read_entry(&mut Cursor::new(&copy), &entry).unwrap(),
        new
    );
}
