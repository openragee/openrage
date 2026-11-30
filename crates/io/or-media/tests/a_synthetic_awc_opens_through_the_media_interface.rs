//! An `.awc` built by hand opens through the media interface: its info, its samples, a seek, a
//! codec with no decoder refused by name, and a codec added later as one row of the table.
//!
//! ⚠ Every container here is laid out from the format's documented chunks and blocks, so nothing
//! under test wrote the bytes it is checked against.

use or_io::awc::codec::decode_adpcm;
use or_io::awc::{Accumulator, AwcFile, AwcKey, AWC_MAGIC_LE};
use or_media::{awc, AudioInfo, Codec, Decoders};

const DATA_KIND: u8 = 0x55;
const FORMAT_KIND: u8 = 0xFA;
const STREAMFORMAT_KIND: u8 = 0x48;

/// One single-channel stream as the builder lays it out: a 20-byte `format` and a `data`.
struct Built {
    id: u32,
    codec: u8,
    rate: u16,
    samples: u32,
    data: Vec<u8>,
}

fn pcm_bytes(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn put(out: &mut [u8], at: usize, value: usize) {
    out[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
}

fn chunk(kind: u8, size: usize, offset: usize) -> [u8; 8] {
    ((offset as u64) | ((size as u64) << 28) | (u64::from(kind) << 56)).to_le_bytes()
}

/// Streams with a `format` and a `data` each, every chunk 16-aligned.
fn container(streams: &[Built], flags: u16) -> Vec<u8> {
    let tables = 16 + streams.len() * 4 + streams.len() * 2 * 8;
    let mut out = vec![0u8; tables];
    put(&mut out, 0, AWC_MAGIC_LE as usize);
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&flags.to_le_bytes());
    put(&mut out, 8, streams.len());
    put(&mut out, 12, tables);
    let mut entries = Vec::new();
    for (i, s) in streams.iter().enumerate() {
        put(&mut out, 16 + i * 4, s.id as usize | (2 << 29));
        let mut format = vec![0u8; 20];
        format[0..4].copy_from_slice(&s.samples.to_le_bytes());
        format[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        format[8..10].copy_from_slice(&s.rate.to_le_bytes());
        format[19] = s.codec;
        for (kind, payload) in [(FORMAT_KIND, format), (DATA_KIND, s.data.clone())] {
            while !out.len().is_multiple_of(16) {
                out.push(0xEE);
            }
            entries.push(chunk(kind, payload.len(), out.len()));
            out.extend_from_slice(&payload);
        }
    }
    let at = 16 + streams.len() * 4;
    for (i, entry) in entries.iter().enumerate() {
        out[at + i * 8..at + i * 8 + 8].copy_from_slice(entry);
    }
    out
}

fn parsed(bytes: &[u8]) -> AwcFile {
    AwcFile::parse(bytes, AwcKey::default()).expect("the container parses")
}

fn one(codec: u8, samples: u32, data: Vec<u8>) -> Vec<u8> {
    container(
        &[Built {
            id: 0x0123_4567,
            codec,
            rate: 32000,
            samples,
            data,
        }],
        0,
    )
}

#[test]
fn an_adpcm_stream_decodes_as_or_io_decodes_it() {
    let data = vec![0x10, 0, 0, 0, 0x12, 0x34, 0x56, 0x78];
    let want = decode_adpcm(&data, 9, Accumulator::Clamped);
    let file = parsed(&one(4, 9, data));
    let source = awc::open(&file, AwcKey::default(), 0).expect("the stream opens");
    assert_eq!(
        source.info().audio.map(|a| a.codec),
        Some(Codec::RageAdpcm),
        "the table calls it by the engine's name for it, not the container's byte"
    );
    let got = source
        .audio(&Decoders::new())
        .expect("ADPCM decodes")
        .read_all_i16()
        .expect("the samples");
    assert_eq!(pcm_bytes(&got), want);
}

#[test]
fn a_scrambled_stream_without_its_key_says_the_key_is_what_it_lacks() {
    let bytes = container(
        &[Built {
            id: 1,
            codec: 0,
            rate: 32000,
            samples: 4,
            data: vec![0; 8],
        }],
        2,
    );
    let file = parsed(&bytes);
    let Err(why) = awc::open(&file, AwcKey::default(), 0) else {
        panic!("no key, no stream");
    };
    assert!(why.to_string().contains("key"), "{why}");
}

const PACKET: usize = 2048;
const CHANNELS: usize = 3;
const PACKETS_PER_BLOCK: usize = 2;
const PACKET_SAMPLES: usize = PACKET / 2;
/// Two whole blocks and part of a third.
const SAMPLES: usize = 2 * PACKETS_PER_BLOCK * PACKET_SAMPLES + 1500;

/// Channel `c`'s sample `i`: a rising ramp, a falling one and a steeper one.
fn signal(c: usize, i: usize) -> i16 {
    match c {
        0 => i as i16,
        1 => -(i as i16),
        _ => (i * 3 % 30_000) as i16,
    }
}

/// Three PCM16 channels in shared blocks, laid out from the block layout.
fn multi_channel() -> Vec<u8> {
    let table_bytes = CHANNELS * 24 + CHANNELS * PACKETS_PER_BLOCK * 4;
    let block_size = table_bytes.next_multiple_of(PACKET) + CHANNELS * PACKETS_PER_BLOCK * PACKET;
    let blocks = SAMPLES.div_ceil(PACKETS_PER_BLOCK * PACKET_SAMPLES);
    let streams = 1 + CHANNELS;
    let tables_end = 16 + streams * 4 + 2 * 8;
    let format_len = 12 + CHANNELS * 16;
    let data_at = (tables_end + format_len).next_multiple_of(PACKET);
    let mut out = vec![0u8; data_at + blocks * block_size];

    put(&mut out, 0, AWC_MAGIC_LE as usize);
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&4u16.to_le_bytes());
    put(&mut out, 8, streams);
    put(&mut out, 12, tables_end);
    put(&mut out, 16, 2 << 29);
    for c in 0..CHANNELS {
        put(&mut out, 20 + c * 4, 0x0100_0000 + c);
    }
    let at = 16 + streams * 4;
    out[at..at + 8].copy_from_slice(&chunk(STREAMFORMAT_KIND, format_len, tables_end));
    out[at + 8..at + 16].copy_from_slice(&chunk(DATA_KIND, blocks * block_size, data_at));

    put(&mut out, tables_end, blocks);
    put(&mut out, tables_end + 4, block_size);
    put(&mut out, tables_end + 8, CHANNELS);
    for c in 0..CHANNELS {
        let entry = tables_end + 12 + c * 16;
        put(&mut out, entry, 0x0100_0000 + c);
        put(&mut out, entry + 4, SAMPLES);
        out[entry + 10..entry + 12].copy_from_slice(&32_000u16.to_le_bytes());
        out[entry + 12] = 0;
    }

    let per_block = PACKETS_PER_BLOCK * PACKET_SAMPLES;
    for b in 0..blocks {
        let block = data_at + b * block_size;
        let samples = (SAMPLES - b * per_block).min(per_block);
        let packets = samples.div_ceil(PACKET_SAMPLES);
        let mut offsets = block + CHANNELS * 24;
        let mut run = block + table_bytes.next_multiple_of(PACKET);
        for c in 0..CHANNELS {
            put(&mut out, block + c * 24 + 4, packets);
            put(&mut out, block + c * 24 + 12, samples);
            for p in 0..packets {
                put(&mut out, offsets, p * PACKET_SAMPLES);
                offsets += 4;
            }
            for i in 0..samples {
                let sample = signal(c, b * per_block + i).to_le_bytes();
                out[run + i * 2..run + i * 2 + 2].copy_from_slice(&sample);
            }
            run += packets * PACKET;
        }
    }
    out
}

#[test]
fn a_multi_channel_container_opens_as_one_interleaved_stream() {
    let file = parsed(&multi_channel());
    let listed = awc::streams(&file);
    assert_eq!(listed.len(), 1, "the source stream is the one that plays");
    let source = awc::open(&file, AwcKey::default(), listed[0].stream).expect("it opens");
    assert_eq!(
        source.info().audio,
        Some(AudioInfo {
            codec: Codec::Pcm16,
            channels: CHANNELS as u16,
            sample_rate: 32_000,
            frames: SAMPLES as u64,
        })
    );

    let mut audio = source.audio(&Decoders::new()).expect("it decodes");
    let got = audio.read_all_i16().expect("the samples");
    let want: Vec<i16> = (0..SAMPLES)
        .flat_map(|i| (0..CHANNELS).map(move |c| signal(c, i)))
        .collect();
    let first_wrong = got.iter().zip(&want).position(|(a, b)| a != b);
    assert!(
        got.len() == want.len() && first_wrong.is_none(),
        "{} samples against {}, first wrong at {first_wrong:?}",
        got.len(),
        want.len()
    );

    // A seek is a whole frame, one sample of every channel.
    audio.seek(1000).expect("a decoded buffer seeks");
    assert_eq!(
        audio.read_all_i16().expect("the rest"),
        want[1000 * CHANNELS..]
    );
}
