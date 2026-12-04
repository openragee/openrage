//! AWC containers built by hand, Legacy and GTA VI, and the states that open them.

use crate::audio::{AudioOut, Heard, NullSink};
use crate::state::{AppState, DocumentId, DocumentKind, LoadingState};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A lone animation set named `dict_a` with no animation, stored whole in an RSC8 of version 65.
pub(crate) fn stored_set() -> Vec<u8> {
    let mut root = vec![0u8; 0xC0];
    root[0x38..0x3E].copy_from_slice(b"dict_a");
    root[0x47] = 0x80 | 6;
    root[0x5F] = 1;
    root[0x68..0x6C].copy_from_slice(&or_io::gta6::hash::name_hash32(b"dict_a").to_le_bytes());
    root[0x08..0x10].copy_from_slice(&0x5000_00B0u64.to_le_bytes());
    root[0xB8] = 1;
    let mut stored = b"RSC8".to_vec();
    for word in [0x1F41u32, root.len() as u32 | 4, 1] {
        stored.extend(word.to_le_bytes());
    }
    stored.extend_from_slice(&root);
    stored
}

/// An `ADAT` container of one stream, id 0x123, whose one chunk is `animation`.
pub(crate) fn adat(animation: &[u8]) -> Vec<u8> {
    let tables = 16 + 4 + 8;
    let mut bytes = b"ADAT".to_vec();
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(0xFF02u16.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.extend((tables as u32).to_le_bytes());
    bytes.extend((1u32 << 29 | 0x123).to_le_bytes());
    let entry = 0x5Cu64 << 56 | (animation.len() as u64) << 28 | tables as u64;
    bytes.extend(entry.to_le_bytes());
    bytes.extend_from_slice(animation);
    bytes
}

/// `count` Opus packets of one 20 ms frame, each a TOC byte and nonzero bytes.
pub(crate) fn opus_packets(toc: u8, count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|i| {
            let mut p = vec![toc];
            p.extend((0..40 + i % 30).map(|j| (j % 200 + 1) as u8));
            p
        })
        .collect()
}

/// Packets as `u16` lengths and bytes in 2,048-byte packets, and the count each holds.
pub(crate) fn opus_units(packets: &[Vec<u8>]) -> (Vec<u8>, Vec<u32>) {
    let (mut data, mut counts, mut at) = (vec![0u8; PACKET], vec![0u32], 0);
    for p in packets {
        if at + 2 + p.len() > PACKET {
            data.resize(data.len() + PACKET, 0);
            counts.push(0);
            at = 0;
        }
        let base = data.len() - PACKET + at;
        data[base..base + 2].copy_from_slice(&(p.len() as u16).to_le_bytes());
        data[base + 2..base + 2 + p.len()].copy_from_slice(p);
        at += 2 + p.len();
        *counts.last_mut().expect("a packet") += 1;
    }
    (data, counts)
}

pub(crate) fn le(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A stream's chunks: each a kind byte and a payload.
pub(crate) type Chunks = Vec<(u8, Vec<u8>)>;

/// The samples per channel a stream of `frames` Opus frames states.
fn per_channel(frames: usize) -> u32 {
    960 * frames as u32 - 2000
}

/// A single Opus stream's chunks: its format record, its data, and a seek table of each
/// packet's first sample and the last frame's.
pub(crate) fn opus_single(packets: &[Vec<u8>], channels: u8, loop_point: i32) -> Chunks {
    let (data, counts) = opus_units(packets);
    let step = 960 * u32::from(channels);
    let samples = per_channel(packets.len());
    let mut record = vec![0u8; 32];
    record[0..4].copy_from_slice(&(samples * u32::from(channels)).to_le_bytes());
    record[4..8].copy_from_slice(&loop_point.to_le_bytes());
    record[8..10].copy_from_slice(&48_000u16.to_le_bytes());
    record[12..16].copy_from_slice(&samples.to_le_bytes());
    record[0x1C] = 11;
    record[0x1D] = channels;
    let mut seek = Vec::new();
    let mut before = 0;
    for n in counts {
        seek.push(step * before);
        before += n;
    }
    seek.push(step * (before - 1));
    vec![(0x55, data), (0x76, record), (0xA3, le(&seek))]
}

/// A container in GTA VI's layout: flag bits 0 and 5, a word when bit 6 is set, the first-chunk
/// index, `streams + 1` words, the stream and chunk tables, then payloads on 16-byte steps.
pub(crate) fn gta_vi(flags: u16, streams: &[(u32, Chunks)]) -> Vec<u8> {
    let mut out = b"ADAT".to_vec();
    out.extend(1u16.to_le_bytes());
    out.extend(flags.to_le_bytes());
    out.extend(le(&[streams.len() as u32, 0]));
    if flags & 0x40 != 0 {
        out.extend(le(&[0x1230]));
    }
    let mut first = 0u16;
    for (_, chunks) in streams {
        out.extend(first.to_le_bytes());
        first += chunks.len() as u16;
    }
    out.extend(le(&vec![0x0BAD_F00D; streams.len() + 1]));
    for (id, chunks) in streams {
        out.extend(le(&[(chunks.len() as u32) << 29 | id]));
    }
    let table = out.len();
    out.resize(table + usize::from(first) * 8, 0);
    let data_offset = out.len() as u32;
    out[12..16].copy_from_slice(&data_offset.to_le_bytes());
    let mut word = table;
    for (kind, bytes) in streams.iter().flat_map(|(_, c)| c) {
        out.resize(out.len().next_multiple_of(16), 0);
        let raw = u64::from(*kind) << 56 | (bytes.len() as u64) << 28 | out.len() as u64;
        out[word..word + 8].copy_from_slice(&raw.to_le_bytes());
        word += 8;
        out.extend_from_slice(bytes);
    }
    out
}

const PCM_ID: u32 = 0x0BAD_F00D & 0x1FFF_FFFF;

const ADPCM_ID: u32 = 0x0123_4567;

const MP3_ID: u32 = 0x0765_4321;

/// One stream as the builder lays it out: a 20-byte `format` and a `data`.
pub(crate) struct Built {
    id: u32,
    pub(crate) codec: u8,
    pub(crate) rate: u16,
    pub(crate) samples: u32,
    pub(crate) data: Vec<u8>,
}

pub(crate) fn ramp(samples: u32) -> Vec<u8> {
    (0..samples as i32)
        .flat_map(|i| (((i * 137) % 20000 - 10000) as i16).to_le_bytes())
        .collect()
}

/// A PCM16 stream, an ADPCM stream and an MP3 stream, each chunk 16-aligned
/// with non-zero filler between them so a rewrite that zeroes padding shows.
fn container(streams: &[Built]) -> Vec<u8> {
    let tables = 16 + streams.len() * 4 + streams.len() * 2 * 8;
    let mut out = vec![0u8; tables];
    out[0..4].copy_from_slice(b"ADAT");
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&0xFF00u16.to_le_bytes());
    out[8..12].copy_from_slice(&(streams.len() as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(tables as u32).to_le_bytes());
    let mut entries = Vec::new();
    for (i, s) in streams.iter().enumerate() {
        let head = s.id | (2 << 29);
        out[16 + i * 4..20 + i * 4].copy_from_slice(&head.to_le_bytes());
        let mut format = vec![0u8; 20];
        format[0..4].copy_from_slice(&s.samples.to_le_bytes());
        format[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        format[8..10].copy_from_slice(&s.rate.to_le_bytes());
        format[19] = s.codec;
        for (kind, payload) in [(0xFAu8, format), (0x55u8, s.data.clone())] {
            while !out.len().is_multiple_of(16) {
                out.push(0xEE);
            }
            let raw = (out.len() as u64) | ((payload.len() as u64) << 28) | ((kind as u64) << 56);
            entries.push(raw);
            out.extend_from_slice(&payload);
        }
    }
    let table_at = 16 + streams.len() * 4;
    for (i, raw) in entries.iter().enumerate() {
        out[table_at + i * 8..table_at + i * 8 + 8].copy_from_slice(&raw.to_le_bytes());
    }
    out
}

pub(crate) fn three_streams() -> Vec<u8> {
    container(&[
        Built {
            id: PCM_ID,
            codec: 0,
            rate: 32000,
            samples: 100,
            data: ramp(100),
        },
        Built {
            id: ADPCM_ID,
            codec: 4,
            rate: 24000,
            samples: 9,
            data: vec![0x10, 0, 0, 0, 0x12, 0x34, 0x56, 0x78],
        },
        Built {
            id: MP3_ID,
            codec: 7,
            rate: 32000,
            samples: 1152,
            data: vec![0xFF, 0xFB, 0x88, 0xC4, 0, 0, 0, 0],
        },
    ])
}

pub(crate) fn open(state: &mut AppState, path: PathBuf) -> DocumentId {
    state.load_file(path);
    let deadline = Instant::now() + Duration::from_secs(30);
    while state.io_queue.load_receiver.is_some() && Instant::now() < deadline {
        state.poll_load_result();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        matches!(state.loading, LoadingState::Idle),
        "the load did not finish: {}",
        state.error_dialog.message
    );
    let doc = state
        .active_document
        .expect("the .awc opened as a document");
    assert_eq!(
        state.document(doc).map(|d| d.kind()),
        Some(DocumentKind::Awc)
    );
    doc
}

pub(crate) fn quiet(state: &mut AppState) -> Heard {
    let sink = NullSink::default();
    let heard = Arc::clone(&sink.heard);
    state.audio = AudioOut::new(Box::new(sink));
    heard
}

pub(crate) fn opened(bytes: &[u8]) -> (tempfile::TempDir, AppState, DocumentId, Heard) {
    let dir = tempfile::tempdir().expect("a scratch directory");
    let path = dir.path().join("sounds.awc");
    std::fs::write(&path, bytes).expect("the container is written");
    let mut state = AppState::new();
    let heard = quiet(&mut state);
    let doc = open(&mut state, path);
    (dir, state, doc, heard)
}

pub(crate) const PACKET: usize = 2048;
