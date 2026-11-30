//! A GTA VI XMA stream stored anew as Opus in its own chunks. The game builds each voice's decoder
//! from its own stream's format record, so the streams beside it keep their codec.

use super::{refuse, Refused};
use crate::awc::opus::OpusStream;
use crate::awc::{AwcChunkKind, AwcFile, Codec};

/// The rate an Opus stream's record states and decodes at.
const OPUS_RECORD_RATE: u32 = 48_000;

/// Samples of one unit of an XMA record's play and loop words at 0x12 to 0x18.
const XMA_LOOP_UNIT: u32 = 128;

/// Bytes of one marker record, and where its sample position sits in it.
const MARKER_RECORD: usize = 16;
const MARKER_POSITION: usize = 8;

/// The chunks an XMA stream may carry that state sample positions of its own audio.
pub const XMA_POSITIONED: [AwcChunkKind; 3] = [
    AwcChunkKind::GranularGrains,
    AwcChunkKind::GranularLoops,
    AwcChunkKind::Markers,
];

/// What an XMA stream stored anew as Opus does with its [`XMA_POSITIONED`] chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XmaMarkers {
    /// Carried as stated, their positions still the XMA's.
    #[default]
    Keep,
    /// The markers' positions moved from the XMA's length to the new stream's; granular chunks,
    /// whose layout is not read, carried as stated.
    Rescale,
    /// Removed, which changes the container's chunk shape.
    Drop,
}

impl AwcFile {
    /// This container with mono XMA stream `stream` storing the mono Opus `opus` instead, `peaks`
    /// its decode's peak windows from window 0, and its positioned chunks as `markers` says; with
    /// how many marker positions stood past the XMA's end and were clamped to the new one's.
    ///
    /// ⚠ **The peak chunk keeps the XMA's length when the new envelope is longer.** The game clamps
    /// its index to the count, so its last kept word holds the largest of the windows past it, and
    /// the chunk stays where it was. Nothing read says how the game reads granular or marker
    /// positions against Opus, whichever `markers` is.
    pub fn with_xma_as_opus(
        &self,
        stream: usize,
        opus: &OpusStream,
        peaks: &[u16],
        markers: XmaMarkers,
    ) -> Result<(AwcFile, usize), Refused> {
        let Some(s) = self.streams.get(stream) else {
            return refuse("no such stream".to_string());
        };
        let format = match s.coded_format() {
            Ok(Some(format)) if format.codec == Codec::Xma => format,
            Ok(_) => {
                return refuse(format!(
                    "stream {stream} has no GTA VI XMA format record to store it anew as Opus"
                ))
            }
            Err(e) => return refuse(e.to_string()),
        };
        let Some(chunk) = s.chunk(AwcChunkKind::OpusFormat) else {
            return refuse(format!("stream {stream} has no format record"));
        };
        if s.chunk(AwcChunkKind::SeekTable).is_none() {
            return refuse(format!(
                "XMA stream {stream} has no seek table chunk, which the game hands an Opus \
                 decoder at its start, so it is not stored as Opus"
            ));
        }
        let rate = u64::from(format.stated_rate);
        if rate == 0 {
            return refuse(format!(
                "XMA stream {stream}'s record states a rate of 0 Hz"
            ));
        }
        if opus.channels != 1 {
            return refuse(format!(
                "the new packets are {} channel(s) and an XMA stream is mono",
                opus.channels
            ));
        }
        // A looped XMA stream starts its loop at word 0x16 in 128-sample units; Opus states it
        // at 0x04, in samples at the decode's rate.
        let looped = (format.loop_point != -1).then(|| {
            let at = u64::from(format.word_16) * u64::from(XMA_LOOP_UNIT);
            (at * u64::from(OPUS_RECORD_RATE) + rate / 2) / rate
        });
        let loop_point = looped.and_then(|l| i32::try_from(l).ok()).unwrap_or(-1);

        let mut record = chunk.payload.clone();
        record[0x00..0x04].copy_from_slice(&opus.samples.to_le_bytes());
        record[0x04..0x08].copy_from_slice(&loop_point.to_le_bytes());
        record[0x08..0x0A].copy_from_slice(&(OPUS_RECORD_RATE as u16).to_le_bytes());
        // 0x0A, read as a gain, is carried.
        record[0x0C..0x10].copy_from_slice(&opus.samples.to_le_bytes());
        // 0x10 is taken off the length; 0x12 and 0x14 are read for XMA only.
        record[0x10..0x16].fill(0);
        record[0x16..0x18].copy_from_slice(&0xFFFFu16.to_le_bytes());
        // The last sample, which the Opus writer then states for the new samples.
        let last = opus.samples.wrapping_sub(1) as u16;
        record[0x18..0x1A].copy_from_slice(&last.to_le_bytes());
        (record[0x1C], record[0x1D]) = (Codec::Opus.as_byte(), 1);
        // An appended header is read for codec 8 alone.
        record[0x1E..0x20].fill(0);

        let mut recoded = self.clone();
        (recoded.set_chunk_payload(stream, AwcChunkKind::OpusFormat, record))
            .map_err(|e| Refused(e.to_string()))?;
        let mut edited = recoded.with_opus_replaced(stream, opus, peaks, &[])?;
        if let Some(old) = s.chunk(AwcChunkKind::Peak) {
            let held = held_peaks(&peaks[1..], old.payload.len() / 2);
            let payload = held.iter().flat_map(|p| p.to_le_bytes()).collect();
            (edited.set_chunk_payload(stream, AwcChunkKind::Peak, payload))
                .map_err(|e| Refused(e.to_string()))?;
        }
        let mut clamped = 0;
        match markers {
            XmaMarkers::Keep => {}
            XmaMarkers::Rescale => {
                if let Some(old) = s.chunk(AwcChunkKind::Markers) {
                    let heard = format.samples_per_channel;
                    let (moved, past) = rescaled(&old.payload, heard, opus.samples)?;
                    clamped = past;
                    // The same length, so nothing after it moves.
                    (edited.set_chunk_payload(stream, AwcChunkKind::Markers, moved))
                        .map_err(|e| Refused(e.to_string()))?;
                }
            }
            XmaMarkers::Drop => edited.without(stream, &XMA_POSITIONED),
        }
        Ok((edited, clamped))
    }

    /// Stream `stream` without its chunks of `kinds`, the first-chunk index stated again.
    // ⚠ The removed bytes are left as zeros where they were, and a GTA VI container's words beside
    // its first-chunk index are carried as read: what they mean is not known.
    fn without(&mut self, stream: usize, kinds: &[AwcChunkKind]) {
        if let Some(s) = self.streams.get_mut(stream) {
            s.chunks.retain(|c| !kinds.contains(&c.kind));
        }
        if self.chunk_indices.len() == self.streams.len() {
            let mut first = 0u16;
            for (index, s) in self.chunk_indices.iter_mut().zip(&self.streams) {
                *index = first;
                first += s.chunks.len() as u16;
            }
        }
    }
}

/// A markers chunk with each position moved from a stream of `from` samples to one of `to`, and
/// how many stood past `from` and were clamped to `to`.
fn rescaled(payload: &[u8], from: u32, to: u32) -> Result<(Vec<u8>, usize), Refused> {
    crate::awc::markers(payload).map_err(|e| Refused(e.to_string()))?;
    if from == 0 {
        return refuse(
            "the XMA record states no samples heard, so its markers have no length to be moved \
             from"
                .to_string(),
        );
    }
    let (from, to) = (u64::from(from), u64::from(to));
    let mut out = payload.to_vec();
    let mut clamped = 0;
    for record in out.as_chunks_mut::<MARKER_RECORD>().0 {
        let field = &mut record[MARKER_POSITION..MARKER_POSITION + 4];
        let at = u64::from(u32::from_le_bytes([field[0], field[1], field[2], field[3]]));
        let moved = if at > from {
            clamped += 1;
            to
        } else {
            (at * to + from / 2) / from
        };
        // `moved` is at most `to`, a u32.
        field.copy_from_slice(&(moved as u32).to_le_bytes());
    }
    Ok((out, clamped))
}

/// `peaks` cut to `room` words when longer, the last kept one raised to the largest it drops.
fn held_peaks(peaks: &[u16], room: usize) -> Vec<u16> {
    if peaks.len() <= room {
        return peaks.to_vec();
    }
    let mut held = peaks[..room].to_vec();
    if let Some(last) = held.last_mut() {
        *last = peaks[room - 1..].iter().copied().max().unwrap_or(*last);
    }
    held
}

#[cfg(test)]
mod tests {
    use super::super::super::opus::tests::{container, mono, Chunks};
    use super::super::super::opus::OPUS_FRAME;
    use super::super::opus_peak_windows;
    use super::*;
    use crate::awc::AwcKey;

    const MULTI_CHANNEL_PACKET: usize = crate::awc::MULTI_CHANNEL_PACKET;

    /// A mono XMA record of `frames` frames of 512, `heard` samples heard at 32,000 Hz, gain −9,
    /// looped at word 0x16 when `loop_word` is given.
    fn xma_record(frames: u32, heard: u32, loop_word: Option<u16>) -> Vec<u8> {
        let mut r = vec![0u8; 32];
        r[0x00..0x04].copy_from_slice(&(512 * frames).to_le_bytes());
        let looped: i32 = if loop_word.is_some() { 0 } else { -1 };
        r[0x04..0x08].copy_from_slice(&looped.to_le_bytes());
        r[0x08..0x0A].copy_from_slice(&32_000u16.to_le_bytes());
        r[0x0A..0x0C].copy_from_slice(&(-9i16).to_le_bytes());
        r[0x0C..0x10].copy_from_slice(&heard.to_le_bytes());
        r[0x12..0x14].copy_from_slice(&7u16.to_le_bytes());
        r[0x16..0x18].copy_from_slice(&loop_word.unwrap_or(0).to_le_bytes());
        r[0x18..0x1A].copy_from_slice(&9u16.to_le_bytes());
        r[0x1A..0x1C].copy_from_slice(&500u16.to_le_bytes());
        r[0x1E..0x20].copy_from_slice(&3u16.to_le_bytes());
        (r[0x1C], r[0x1D]) = (5, 1);
        r
    }

    /// An XMA stream of `packets` packets of 20 frames each, with a peak chunk of `peak_words`,
    /// a seek table and a grain chunk.
    fn xma_stream(packets: usize, peak_words: usize, loop_word: Option<u16>) -> Chunks {
        let mut data = vec![0u8; packets * MULTI_CHANNEL_PACKET];
        (data.chunks_mut(MULTI_CHANNEL_PACKET)).for_each(|p| p[0] = 20 << 2);
        let frames = 20 * packets as u32;
        vec![
            (0x36, vec![1; 2 * peak_words]),
            (0x55, data),
            (0x76, xma_record(frames, 512 * frames - 400, loop_word)),
            (0xA3, vec![0; 4 * packets]),
            (0x5A, vec![0x5A; 24]),
        ]
    }

    fn parse(streams: &[(u32, Chunks)]) -> AwcFile {
        let bytes = container(0xFF21, &vec![0; streams.len() + 1], streams);
        AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses")
    }

    fn opus(frames: usize) -> OpusStream {
        OpusStream {
            id: 0x0E01,
            channels: 1,
            samples: OPUS_FRAME * frames as u32 - 2000,
            packets: mono(frames, 3),
        }
    }

    #[test]
    fn an_xma_stream_stored_as_opus_states_the_opus_record_and_keeps_its_gain_and_grains() {
        let file = parse(&[
            (0x0E01, xma_stream(3, 2, Some(100))),
            (0x0E02, xma_stream(2, 1, None)),
        ]);
        let new = opus(40);
        let peaks: Vec<u16> = (0..opus_peak_windows(new.samples) as u16)
            .map(|w| 10 + w)
            .collect();
        let keep = XmaMarkers::Keep;
        let (edited, _) = file
            .with_xma_as_opus(0, &new, &peaks, keep)
            .expect("stored");
        let bytes = edited.to_bytes(AwcKey::default()).expect("written");
        let read = AwcFile::parse(&bytes, AwcKey::default()).expect("it reads back");
        let s = &read.streams[0];
        let format = s.opus_format().expect("read").expect("an Opus record");
        assert_eq!((format.codec, format.channels), (Codec::Opus, 1));
        assert_eq!(
            (format.samples, format.samples_per_channel),
            (new.samples, new.samples)
        );
        assert_eq!(
            (u32::from(format.stated_rate), format.word_0a, format.peak),
            (OPUS_RECORD_RATE, -9, 10)
        );
        // 100 units of 128 at 32 kHz are 19,200 samples at 48 kHz.
        assert_eq!((format.loop_point, format.word_16), (19_200, 19_200));
        assert_eq!(format.word_18, (new.samples - 1) as u16);
        let record = &s.chunk(AwcChunkKind::OpusFormat).expect("kept").payload;
        assert!(record[0x10..0x16].iter().all(|b| *b == 0), "{record:02X?}");
        assert_eq!(record[0x1E..0x20], [0, 0]);
        assert_eq!(read.opus_streams(0).expect("split"), vec![new]);
        let grains = s.chunk(AwcChunkKind::GranularGrains).expect("carried");
        assert_eq!(grains.payload, vec![0x5A; 24]);
        // Its neighbour is still XMA, as it was.
        let chunks = |f: &AwcFile| -> Vec<(AwcChunkKind, Vec<u8>)> {
            (f.streams[1].chunks.iter())
                .map(|c| (c.kind, c.payload.clone()))
                .collect()
        };
        assert_eq!(chunks(&read), chunks(&file));
        let xma = read.streams[1].coded_format().expect("read").expect("XMA");
        assert_eq!(xma.codec, Codec::Xma);
    }
}
