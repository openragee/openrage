//! A stream replaced from a WAV of any rate, depth and channel count, for every kind OpenRage
//! encodes: the WAV mixed and resampled to the stream's own, cut or padded to the stream's length
//! when asked, and encoded in the stream's codec.
//!
//! ⚠ Whether the new container lies in the extents of the one it was made from is said, not
//! enforced: a container that keeps every chunk where it was can be laid into its archive as a
//! patched copy, and one that does not makes a rebuilt archive.

use or_io::awc::codec::MP3_START;
use or_io::awc::replace::NotInExtent;
pub use or_io::awc::replace::XmaMarkers;
use or_io::awc::wav::read_wav_samples;
use or_io::awc::{AwcChunkKind, AwcFile, AwcKey};

use crate::opus::{self, Watch};
use crate::resample::{deinterleave, interleave, mix, resample, resampled_len};
use crate::{awc, spectra, Codec, MediaError};

mod from_xma;

/// The fractions of its own bit rate an Opus stream held to its own length is encoded at in turn,
/// until it lies where the stream was.
const OPUS_SCALES: [f64; 4] = [1.0, 0.8, 0.64, 0.512];

/// Why an XMA stream with no GTA VI format record of its own is not replaced.
pub const XMA_LEFT: &str = "this stream is XMA with no GTA VI format record of its own: it is \
                            GTA V's, or a channel of blocks its source's channels share in one \
                            codec, and no XMA encoder is in OpenRage, so it is not replaced; a \
                            GTA VI XMA stream of its own is stored anew as Opus";

/// How long a replaced stream is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    /// The stream's own: a longer WAV is cut and a shorter one padded with silence.
    Own,
    /// The WAV's, after it is resampled.
    Wav,
}

/// What was done to a WAV to fit it to its stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fitted {
    Mixed {
        from: u16,
        to: u16,
    },
    Resampled {
        from: u32,
        to: u32,
    },
    /// Samples per channel cut off the end.
    Cut {
        samples: u64,
    },
    /// Samples per channel of silence added at the end.
    Padded {
        samples: u64,
    },
    /// Samples past PCM16's range after mixing and resampling, held at its ends.
    Clipped {
        samples: u64,
    },
    /// An Opus stream encoded at this percentage of the bit rate its packets show, so that it fits.
    Bitrate {
        percent: u32,
    },
    /// The stream stored anew in another codec; `granular` when it still carries granular or marker
    /// chunks whose sample positions are the old codec's.
    Recoded {
        from: Codec,
        to: Codec,
        granular: bool,
    },
    /// `markers` marker positions moved from the old stream's length to the new one's, `clamped`
    /// of them past the old end and so set at the new end.
    Rescaled {
        markers: u64,
        clamped: u64,
    },
    /// `chunks` granular and marker chunks removed, which changes the container's chunk shape.
    Dropped {
        chunks: u64,
    },
}

/// What a stream takes: its codec, rate and channels, its own samples per channel, and whether its
/// records are GTA VI's; `from` is the codec it has now, another than `codec` when it is recoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub codec: Codec,
    pub rate: u32,
    pub channels: u16,
    pub samples: u64,
    pub gta6: bool,
    pub from: Codec,
}

/// A container with one stream replaced, and what fitting the WAV to it did.
#[derive(Debug, Clone)]
pub struct Replaced {
    pub file: AwcFile,
    pub target: Target,
    pub fitted: Vec<Fitted>,
    /// `Ok` when every chunk lies where the container it was made from holds it, else why not.
    pub extent: Result<(), String>,
}

fn refuse<T>(why: String) -> Result<T, MediaError> {
    Err(MediaError::Encode(why))
}

/// What stream `stream` of `file` is replaced as, or why OpenRage encodes none of its kind.
pub fn target(file: &AwcFile, stream: usize) -> Result<Target, MediaError> {
    let Some(s) = file.streams.get(stream) else {
        return refuse(format!("there is no stream {stream}"));
    };
    let Some(row) = awc::streams(file).into_iter().find(|r| r.stream == stream) else {
        return refuse(format!("stream {stream} has no format to replace it by"));
    };
    let info = row.info;
    match info.codec {
        Codec::Pcm16 | Codec::RageAdpcm | Codec::Mp3 | Codec::Opus | Codec::Spectra => {}
        Codec::Xma => return from_xma::target(s, info.sample_rate, info.frames),
        other => {
            return refuse(format!(
                "this stream is {}, which OpenRage has no encoder for",
                other.label()
            ))
        }
    }
    // An MP3 stream states its samples with the lead its encode puts before the audio.
    let samples = match info.codec {
        Codec::Mp3 => info.frames.saturating_sub(MP3_START as u64),
        _ => info.frames,
    };
    Ok(Target {
        codec: info.codec,
        rate: info.sample_rate,
        channels: info.channels,
        samples,
        gta6: s.chunk(AwcChunkKind::OpusFormat).is_some() || info.codec == Codec::Opus,
        from: info.codec,
    })
}

/// `file` with stream `stream` encoded from the WAV file `wav`, fitted to the stream's rate and
/// channels and, by `length`, to its samples; `watch` hears the resample and an Opus encode.
pub fn replaced(
    file: &AwcFile,
    stream: usize,
    wav: &[u8],
    key: AwcKey,
    length: Length,
    watch: Watch<'_>,
) -> Result<Replaced, MediaError> {
    replaced_with_markers(file, stream, wav, key, length, XmaMarkers::Keep, watch)
}

/// [`replaced`], an XMA stream's granular and marker chunks kept, rescaled or dropped by `markers`.
pub fn replaced_with_markers(
    file: &AwcFile,
    stream: usize,
    wav: &[u8],
    key: AwcKey,
    length: Length,
    markers: XmaMarkers,
    watch: Watch<'_>,
) -> Result<Replaced, MediaError> {
    let target = target(file, stream)?;
    let (samples, rate, channels) = read_wav_samples(wav).map_err(MediaError::Encode)?;
    let (pcm, mut fitted) = fit(&samples, rate, channels, &target, length, watch)?;
    if target.from == Codec::Xma {
        return from_xma::replaced(file, stream, &pcm, target, (length, markers), fitted, watch);
    }
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (rate, channels) = (target.rate, target.channels);
    let encode = |scale: f64| -> Result<(AwcFile, Result<(), NotInExtent>), MediaError> {
        let edited = match target.codec {
            Codec::Opus => {
                opus::replaced_scaled(file, stream, &bytes, rate, channels, scale, watch)?
            }
            Codec::Spectra => spectra::replaced(file, stream, &bytes, rate, channels)?,
            _ => (file.with_stream_replaced(stream, &bytes, rate, channels, key))
                .map_err(|e| MediaError::Encode(e.to_string()))?,
        };
        let extent = file.in_extent(&edited).map(|_| ());
        Ok((edited, extent))
    };
    let first = encode(OPUS_SCALES[0])?;
    let grows = |e: &Result<(), NotInExtent>| matches!(e, Err(NotInExtent::DoesNotFit { .. }));
    let own = opus_rates(file, stream, OPUS_SCALES[0]);
    let mut chosen = None;
    if target.codec == Codec::Opus && length == Length::Own && grows(&first.1) {
        // ⚠ A lower rate is kept only when it fits; else the first encode stands, at full quality.
        let mut last = own.clone();
        for scale in &OPUS_SCALES[1..] {
            // A scale the encoder's lowest rate clamps to the last one's would encode the same.
            let rates = opus_rates(file, stream, *scale);
            if !rates.is_empty() && rates == last {
                continue;
            }
            last = rates;
            let tried = encode(*scale)?;
            if tried.1.is_ok() {
                chosen = Some((tried, *scale));
                break;
            }
        }
    }
    let ((edited, extent), scale) = chosen.unwrap_or((first, OPUS_SCALES[0]));
    if scale < 1.0 {
        let (used, stated) = (opus_rates(file, stream, scale), own);
        let sum = |rates: &[u32]| rates.iter().map(|&r| u64::from(r)).sum::<u64>();
        let percent = match sum(&stated) {
            0 => (scale * 100.0).round() as u32,
            stated => ((100 * sum(&used) + stated / 2) / stated) as u32,
        };
        fitted.push(Fitted::Bitrate { percent });
    }
    Ok(Replaced {
        file: edited,
        target,
        fitted,
        extent: extent.map_err(|e| e.to_string()),
    })
}

/// The bit rate each Opus group of stream `stream` is encoded at under `scale`, as the encoder
/// clamps it; none where the stream holds no Opus group.
fn opus_rates(file: &AwcFile, stream: usize, scale: f64) -> Vec<u32> {
    (file.opus_streams(stream).unwrap_or_default().iter())
        .map(|group| opus::Settings::of(group).scaled(scale).bitrate)
        .collect()
}

/// Interleaved `samples` of `channels` at `rate` mixed, resampled and, by `length`, cut or padded
/// to `target`, as PCM16, and what was done.
fn fit(
    samples: &[f64],
    rate: u32,
    channels: u16,
    target: &Target,
    length: Length,
    watch: Watch<'_>,
) -> Result<(Vec<i16>, Vec<Fitted>), MediaError> {
    let mut fitted = Vec::new();
    let planar = deinterleave(samples, usize::from(channels));
    if planar.first().is_none_or(Vec::is_empty) {
        return refuse("the WAV holds no samples".to_string());
    }
    let to = usize::from(target.channels);
    if to == 0 {
        return refuse("this stream states no channels".to_string());
    }
    let mut planar = mix(planar, to);
    if target.channels != channels {
        fitted.push(Fitted::Mixed {
            from: channels,
            to: target.channels,
        });
    }
    if rate != target.rate {
        let each = resampled_len(planar[0].len(), rate, target.rate) as u64;
        let total = each * to as u64;
        let mut done = Vec::with_capacity(to);
        for (c, channel) in planar.iter().enumerate() {
            let going = |made: u64| watch(c as u64 * each + made, total);
            let Some(new) = resample(channel, rate, target.rate, &going) else {
                return Err(opus::stopped());
            };
            done.push(new);
        }
        planar = done;
        fitted.push(Fitted::Resampled {
            from: rate,
            to: target.rate,
        });
    }
    if length == Length::Own {
        let (have, want) = (planar[0].len() as u64, target.samples);
        if want == 0 {
            return refuse(
                "this stream states no samples, so it has no length of its own to fit the WAV to"
                    .to_string(),
            );
        }
        let Ok(len) = usize::try_from(want) else {
            return refuse(format!("this stream states {want} samples, more than fit"));
        };
        planar.iter_mut().for_each(|c| c.resize(len, 0.0));
        match have.cmp(&want) {
            std::cmp::Ordering::Greater => fitted.push(Fitted::Cut {
                samples: have - want,
            }),
            std::cmp::Ordering::Less => fitted.push(Fitted::Padded {
                samples: want - have,
            }),
            std::cmp::Ordering::Equal => {}
        }
    }
    let (pcm, clipped) = interleave(&planar);
    if clipped > 0 {
        fitted.push(Fitted::Clipped { samples: clipped });
    }
    Ok((pcm, fitted))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use or_io::awc::codec::{decode_adpcm, encode_adpcm, Accumulator};
    use or_io::awc::wav::wav_from_pcm16;

    use super::*;
    use crate::opus::Settings;

    /// A stream's chunks: each a kind byte and a payload.
    type Chunks = Vec<(u8, Vec<u8>)>;

    fn le(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// A container in GTA VI's layout, flag bits 0 and 5, its payloads on 16-byte steps.
    fn gta_vi(streams: &[(u32, Chunks)]) -> Vec<u8> {
        let mut out = b"ADAT".to_vec();
        out.extend(1u16.to_le_bytes());
        out.extend(0xFF21u16.to_le_bytes());
        out.extend(le(&[streams.len() as u32, 0]));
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

    /// A GTA V container of single streams, each a 20-byte `format` of `(id, codec, rate,
    /// samples)` and its data.
    fn gta_v(streams: &[(u32, u8, u16, u32, Vec<u8>)]) -> Vec<u8> {
        let tables = 16 + streams.len() * 4 + streams.len() * 2 * 8;
        let mut out = vec![0u8; tables];
        out[0..4].copy_from_slice(b"ADAT");
        out[4..6].copy_from_slice(&1u16.to_le_bytes());
        out[6..8].copy_from_slice(&0xFF00u16.to_le_bytes());
        out[8..12].copy_from_slice(&(streams.len() as u32).to_le_bytes());
        out[12..16].copy_from_slice(&(tables as u32).to_le_bytes());
        let mut entries = Vec::new();
        for (i, (id, codec, rate, samples, data)) in streams.iter().enumerate() {
            out[16 + i * 4..20 + i * 4].copy_from_slice(&(id | (2 << 29)).to_le_bytes());
            let mut format = vec![0u8; 20];
            format[0..4].copy_from_slice(&samples.to_le_bytes());
            format[4..8].copy_from_slice(&(-1i32).to_le_bytes());
            format[8..10].copy_from_slice(&rate.to_le_bytes());
            format[19] = *codec;
            for (kind, payload) in [(0xFAu8, format), (0x55u8, data.clone())] {
                out.resize(out.len().next_multiple_of(16), 0);
                entries.push(
                    (out.len() as u64) | ((payload.len() as u64) << 28) | (u64::from(kind) << 56),
                );
                out.extend_from_slice(&payload);
            }
        }
        let at = 16 + streams.len() * 4;
        for (i, raw) in entries.iter().enumerate() {
            out[at + i * 8..at + i * 8 + 8].copy_from_slice(&raw.to_le_bytes());
        }
        out
    }

    /// A GTA VI mono record of `codec` stating `stated` and `heard` samples at `rate`.
    fn record(codec: u8, stated: u32, heard: u32, rate: u16) -> Vec<u8> {
        let mut r = vec![0u8; 32];
        r[0x00..0x04].copy_from_slice(&stated.to_le_bytes());
        r[0x04..0x08].copy_from_slice(&(-1i32).to_le_bytes());
        r[0x08..0x0A].copy_from_slice(&rate.to_le_bytes());
        r[0x0C..0x10].copy_from_slice(&heard.to_le_bytes());
        r[0x16..0x1A].fill(0xFF);
        (r[0x1C], r[0x1D]) = (codec, 1);
        r
    }

    fn pcm16(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn tone(hz: f64, rate: u32, len: usize, amplitude: f64) -> Vec<f64> {
        (0..len)
            .map(|n| amplitude * (TAU * hz * n as f64 / f64::from(rate)).sin())
            .collect()
    }

    fn rounded(x: &[f64]) -> Vec<i16> {
        x.iter().map(|v| v.round() as i16).collect()
    }

    /// `channels` copies of `x`, interleaved, as a 16-bit WAV at `rate`.
    fn wav(x: &[f64], rate: u32, channels: u16) -> Vec<u8> {
        let frames: Vec<i16> = rounded(x)
            .into_iter()
            .flat_map(|s| std::iter::repeat_n(s, usize::from(channels)))
            .collect();
        wav_from_pcm16(&pcm16(&frames), rate, channels)
    }

    fn going(_: u64, _: u64) -> bool {
        true
    }

    fn samples_of(bytes: &[u8]) -> Vec<i16> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect()
    }

    /// Stream `stream`'s chunks' payloads.
    fn payloads(file: &AwcFile, stream: usize) -> Vec<Vec<u8>> {
        (file.streams[stream].chunks.iter())
            .map(|c| c.payload.clone())
            .collect()
    }

    /// The bytes `file`'s stream `stream`'s chunks span in `bytes`.
    fn spans(bytes: &[u8], file: &AwcFile, stream: usize) -> Vec<Vec<u8>> {
        (file.streams[stream].chunks.iter())
            .map(|c| bytes[c.offset as usize..c.offset as usize + c.payload.len()].to_vec())
            .collect()
    }

    #[test]
    fn a_gta_vi_pcm16_stream_held_to_its_length_takes_any_wav_and_keeps_every_other_byte() {
        let other: Vec<i16> = (0..1_000)
            .map(|i| (i * 37 % 4_000 - 2_000) as i16)
            .collect();
        let own = vec![0i16; 4_410];
        let bytes = gta_vi(&[
            (
                0x0C01,
                vec![(0x55, pcm16(&own)), (0x76, record(0, 4_410, 4_410, 44_100))],
            ),
            (
                0x0C02,
                vec![
                    (0x55, pcm16(&other)),
                    (0x76, record(0, 1_000, 1_000, 22_050)),
                ],
            ),
        ]);
        let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
        let want = Target {
            codec: Codec::Pcm16,
            rate: 44_100,
            channels: 1,
            samples: 4_410,
            gta6: true,
            from: Codec::Pcm16,
        };
        assert_eq!(target(&file, 0).expect("a PCM16 stream"), want);

        // 0.15 s of a stereo 1 kHz tone at 48 kHz: mixed, resampled to 6,615 samples and cut.
        let x = tone(1_000.0, 48_000, 7_200, 10_000.0);
        let r = replaced(
            &file,
            0,
            &wav(&x, 48_000, 2),
            AwcKey::default(),
            Length::Own,
            &going,
        )
        .expect("replaced");
        assert_eq!(
            r.fitted,
            [
                Fitted::Mixed { from: 2, to: 1 },
                Fitted::Resampled {
                    from: 48_000,
                    to: 44_100
                },
                Fitted::Cut { samples: 2_205 },
            ]
        );
        assert_eq!(r.extent, Ok(()));
        let laid = file.in_extent(&r.file).expect("in extent");
        let out = laid.to_bytes(AwcKey::default()).expect("written");
        assert_eq!(out.len(), bytes.len());
        let read = AwcFile::parse(&out, AwcKey::default()).expect("it reads back");
        assert_eq!(spans(&out, &read, 1), spans(&bytes, &file, 1));
        let data = read
            .stream_data(&read.streams[0], AwcKey::default())
            .expect("data");
        let heard = samples_of(&data);
        assert_eq!(heard.len(), 4_410);
        let expected = tone(1_000.0, 44_100, 4_410, 10_000.0);
        let off = (200..4_410)
            .map(|i| (f64::from(heard[i]) - expected[i]).abs())
            .fold(0.0, f64::max);
        assert!(off < 4.0, "off by {off} of 10,000");

        // A short WAV at the stream's own rate is padded with silence, and otherwise kept exactly.
        let short = rounded(&tone(300.0, 44_100, 1_000, 5_000.0));
        let wav16 = wav_from_pcm16(&pcm16(&short), 44_100, 1);
        let r =
            replaced(&file, 0, &wav16, AwcKey::default(), Length::Own, &going).expect("replaced");
        assert_eq!(r.fitted, [Fitted::Padded { samples: 3_410 }]);
        let data = r
            .file
            .stream_data(&r.file.streams[0], AwcKey::default())
            .expect("data");
        let heard = samples_of(&data);
        assert_eq!(heard[..1_000], short[..]);
        assert!(heard[1_000..].iter().all(|s| *s == 0));
    }

    #[test]
    fn a_gta_v_adpcm_stream_at_the_wavs_length_is_resampled_and_decodes_within_adpcm_error() {
        let pcm = pcm16(&rounded(&tone(700.0, 24_000, 2_400, 6_000.0)));
        let other = pcm16(&rounded(&tone(200.0, 32_000, 500, 3_000.0)));
        let bytes = gta_v(&[
            (0x0123_4567, 4, 24_000, 2_400, encode_adpcm(&pcm)),
            (0x0BAD_F00D & 0x1FFF_FFFF, 0, 32_000, 500, other),
        ]);
        let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
        assert!(!target(&file, 0).expect("ADPCM").gta6);

        // 4,000 samples at 32 kHz are 3,000 at 24 kHz.
        let x = tone(500.0, 32_000, 4_000, 8_000.0);
        let r = replaced(
            &file,
            0,
            &wav(&x, 32_000, 1),
            AwcKey::default(),
            Length::Wav,
            &going,
        )
        .expect("replaced");
        assert_eq!(
            r.fitted,
            [Fitted::Resampled {
                from: 32_000,
                to: 24_000
            }]
        );
        assert!(
            r.extent.is_err(),
            "3,000 samples do not fit where 2,400 were"
        );
        let out = r.file.to_bytes(AwcKey::default()).expect("written");
        let read = AwcFile::parse(&out, AwcKey::default()).expect("it reads back");
        let format = read.streams[0].format().expect("a format");
        assert_eq!((format.samples, format.samples_per_second), (3_000, 24_000));
        assert_eq!(payloads(&read, 1), payloads(&file, 1));
        let data = read
            .stream_data(&read.streams[0], AwcKey::default())
            .expect("data");
        let heard = samples_of(&decode_adpcm(&data, 3_000, Accumulator::Clamped));
        let expected = tone(500.0, 24_000, 3_000, 8_000.0);
        let error: f64 = (200..2_800)
            .map(|i| (f64::from(heard[i]) - expected[i]).powi(2))
            .sum::<f64>()
            / 2_600.0;
        assert!(error.sqrt() < 400.0, "{} rms of 8,000", error.sqrt());
    }

    /// A GTA VI codec-2 stream of `signal`: its blocks, zero blocks to the 19th and the trailer.
    fn spectra_stream(signal: &[f64]) -> Chunks {
        let mut data = spectra::encode(signal);
        let mut zero = vec![0u8; 8192];
        (1025..2048).step_by(2).for_each(|f| zero[4 * f + 3] = 0x80);
        while data.len() < 19 * 8192 {
            data.extend_from_slice(&zero);
        }
        let mut trailer = vec![0u8; 8192];
        trailer[0..4].copy_from_slice(&0xFFFF_ACE1u32.to_le_bytes());
        data.extend(trailer);
        let heard = signal.len() as u32;
        vec![(0x55, data), (0x76, record(2, 2048 * 20, heard, 48_000))]
    }

    #[test]
    fn a_codec_2_stream_held_to_its_length_decodes_to_the_wav_and_keeps_every_other_byte() {
        let signal: Vec<f64> = tone(300.0, 48_000, 3_000, 0.5);
        let other: Vec<i16> = (0..400).map(|i| (i * 13 % 900 - 450) as i16).collect();
        let bytes = gta_vi(&[
            (0x0D01, spectra_stream(&signal)),
            (
                0x0D02,
                vec![(0x55, pcm16(&other)), (0x76, record(0, 400, 400, 32_000))],
            ),
        ]);
        let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
        let x = tone(500.0, 48_000, 2_000, 9_000.0);
        let r = replaced(
            &file,
            0,
            &wav(&x, 48_000, 1),
            AwcKey::default(),
            Length::Own,
            &going,
        )
        .expect("replaced");
        assert_eq!(r.fitted, [Fitted::Padded { samples: 1_000 }]);
        assert_eq!(r.extent, Ok(()));
        let out = (file.in_extent(&r.file).expect("in extent"))
            .to_bytes(AwcKey::default())
            .expect("written");
        assert_eq!(out.len(), bytes.len());
        let read = AwcFile::parse(&out, AwcKey::default()).expect("it reads back");
        assert_eq!(spans(&out, &read, 1), spans(&bytes, &file, 1));
        let data = read
            .stream_data(&read.streams[0], AwcKey::default())
            .expect("data");
        let heard = spectra::decode(&data, 3_000).expect("it decodes");
        let want: Vec<f64> = rounded(&x)
            .iter()
            .map(|s| f64::from(*s) / 32_768.0)
            .collect();
        let off = (0..3_000)
            .map(|i| (f64::from(heard[i]) - want.get(i).copied().unwrap_or(0.0)).abs())
            .fold(0.0, f64::max);
        assert!(off < 1e-4, "off by {off}");
    }

    /// A GTA VI XMA stream of 64 frames in four packets, 32,000 samples heard at 32 kHz, gain −9,
    /// with a peak chunk of 6 words, a seek table of 8 and a grain chunk.
    fn xma_stream() -> Chunks {
        let mut data = vec![0u8; 4 * 2048];
        data.chunks_mut(2048).for_each(|p| p[0] = 16 << 2);
        let mut r = record(5, 64 * 512, 32_000, 32_000);
        r[0x0A..0x0C].copy_from_slice(&(-9i16).to_le_bytes());
        vec![
            (0x36, vec![7; 12]),
            (0x55, data),
            (0x76, r),
            (0xA3, vec![0; 32]),
            (0x5A, vec![0x5A; 32]),
        ]
    }

    #[test]
    fn an_xma_stream_is_stored_as_opus_that_plays_the_wav_and_keeps_every_other_byte() {
        let other: Vec<i16> = (0..400).map(|i| (i * 13 % 900 - 450) as i16).collect();
        let bytes = gta_vi(&[
            (0x0E01, xma_stream()),
            (
                0x0E02,
                vec![(0x55, pcm16(&other)), (0x76, record(0, 400, 400, 32_000))],
            ),
        ]);
        let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
        let want = Target {
            codec: Codec::Opus,
            rate: 48_000,
            channels: 1,
            samples: 48_000,
            gta6: true,
            from: Codec::Xma,
        };
        assert_eq!(target(&file, 0).expect("an XMA stream of its own"), want);

        let x = tone(1_000.0, 48_000, 48_000, 9_000.0);
        let r = replaced(
            &file,
            0,
            &wav(&x, 48_000, 1),
            AwcKey::default(),
            Length::Own,
            &going,
        )
        .expect("replaced");
        let recoded = Fitted::Recoded {
            from: Codec::Xma,
            to: Codec::Opus,
            granular: true,
        };
        assert_eq!(r.fitted[0], recoded, "{:?}", r.fitted);
        assert!(
            matches!(r.fitted[1], Fitted::Bitrate { .. }),
            "{:?}",
            r.fitted
        );
        assert_eq!(r.extent, Ok(()));
        let out = (file.in_extent(&r.file).expect("in extent"))
            .to_bytes(AwcKey::default())
            .expect("written");
        assert_eq!(out.len(), bytes.len());
        let read = AwcFile::parse(&out, AwcKey::default()).expect("it reads back");
        assert_eq!(spans(&out, &read, 1), spans(&bytes, &file, 1));
        let grains = read.streams[0].chunk(AwcChunkKind::GranularGrains);
        assert_eq!(grains.map(|c| c.payload.clone()), Some(vec![0x5A; 32]));
        let format = (read.streams[0].opus_format())
            .expect("read")
            .expect("an Opus record");
        assert_eq!((format.stated_rate, format.word_0a), (48_000, -9));

        let row = (awc::streams(&read).into_iter())
            .find(|row| row.stream == 0)
            .expect("listed");
        assert_eq!(
            (row.info.codec, row.info.sample_rate, row.info.frames),
            (Codec::Opus, 48_000, 48_000)
        );
        let heard = awc::open(&read, AwcKey::default(), 0)
            .and_then(|source| source.audio(&crate::Decoders::new()))
            .and_then(|mut audio| audio.read_all_i16())
            .expect("it plays");
        assert_eq!(heard.len(), 48_000);
        let (mut signal, mut error) = (0.0, 0.0);
        for (w, h) in rounded(&x)
            .iter()
            .zip(&heard)
            .skip(960)
            .take(48_000 - 1_920)
        {
            let (w, h) = (f64::from(*w), f64::from(*h));
            signal += w * w;
            error += (w - h) * (w - h);
        }
        let snr = 10.0 * (signal / f64::max(error, 1.0)).log10();
        assert!(snr > 12.0, "{snr:.1} dB");
    }

    #[test]
    fn an_xma_streams_markers_move_or_drop_by_the_choice_and_a_drop_is_not_laid_in_extent() {
        let mut chunks = xma_stream();
        let marker = [7u32, 0, 16_000, 0].into_iter().flat_map(u32::to_le_bytes);
        chunks.push((0xBD, marker.collect()));
        let bytes = gta_vi(&[(0x0E01, chunks)]);
        let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
        let x = wav(&tone(1_000.0, 48_000, 48_000, 9_000.0), 48_000, 1);
        let with = |markers| {
            let key = AwcKey::default();
            replaced_with_markers(&file, 0, &x, key, Length::Own, markers, &going)
                .expect("replaced")
        };
        let moved = with(XmaMarkers::Rescale);
        let rescaled = Fitted::Rescaled {
            markers: 1,
            clamped: 0,
        };
        assert!(moved.fitted.contains(&rescaled), "{:?}", moved.fitted);
        let read = moved.file.streams[0].markers().expect("a chunk");
        // 16,000 of the 32,000 samples heard is 24,000 of the Opus's 48,000.
        assert_eq!(read.expect("records")[0].position, 24_000);

        let dropped = with(XmaMarkers::Drop);
        let recoded = Fitted::Recoded {
            from: Codec::Xma,
            to: Codec::Opus,
            granular: false,
        };
        assert!(dropped.fitted.contains(&recoded), "{:?}", dropped.fitted);
        let gone = Fitted::Dropped { chunks: 2 };
        assert!(dropped.fitted.contains(&gone), "{:?}", dropped.fitted);
        assert_eq!(dropped.extent, Err(NotInExtent::Shape.to_string()));
    }

    #[test]
    fn an_xma_stream_with_no_record_of_its_own_and_a_file_that_is_not_a_wav_are_refused_by_name() {
        let bytes = gta_v(&[(0x0123_4567, 5, 32_000, 1_000, vec![0; 2048])]);
        let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
        let x = tone(100.0, 32_000, 100, 100.0);
        let why = replaced(
            &file,
            0,
            &wav(&x, 32_000, 1),
            AwcKey::default(),
            Length::Own,
            &going,
        )
        .expect_err("refused");
        assert_eq!(why, MediaError::Encode(XMA_LEFT.to_string()));
        assert!(XMA_LEFT.contains("stored anew as Opus"));

        let pcm = gta_vi(&[(
            0x0C01,
            vec![(0x55, vec![0; 20]), (0x76, record(0, 10, 10, 8_000))],
        )]);
        let file = AwcFile::parse(&pcm, AwcKey::default()).expect("the container parses");
        let why = replaced(
            &file,
            0,
            b"not a wav",
            AwcKey::default(),
            Length::Own,
            &going,
        )
        .expect_err("refused");
        assert!(why.to_string().contains("RIFF WAVE"), "{why}");
        let why = replaced(
            &file,
            3,
            &wav(&x, 8_000, 1),
            AwcKey::default(),
            Length::Own,
            &going,
        )
        .expect_err("refused");
        assert!(why.to_string().contains("no stream 3"), "{why}");
        let stopped = replaced(
            &file,
            0,
            &wav(&x, 32_000, 1),
            AwcKey::default(),
            Length::Own,
            &|_, _| false,
        );
        assert!(stopped
            .expect_err("stopped")
            .to_string()
            .contains("stopped"));
    }

    #[test]
    fn an_opus_stream_scaled_keeps_its_coding_within_the_rates_a_stream_takes() {
        let settings = Settings {
            bitrate: 64_000,
            voice: true,
        };
        assert_eq!(
            settings.scaled(0.8),
            Settings {
                bitrate: 51_200,
                voice: true
            }
        );
        assert_eq!(settings.scaled(0.01).bitrate, 6_000);
        assert_eq!(settings.scaled(100.0).bitrate, 510_000);
        assert_eq!(settings.scaled(1.0), settings);
    }

    /// Packets as `u16` lengths and bytes in 2,048-byte packets, and the count each holds.
    fn units(packets: &[Vec<u8>]) -> (Vec<u8>, Vec<u32>) {
        let (mut data, mut counts, mut at) = (vec![0u8; 2048], vec![0u32], 0);
        for p in packets {
            if at + 2 + p.len() > 2048 {
                data.resize(data.len() + 2048, 0);
                counts.push(0);
                at = 0;
            }
            let base = data.len() - 2048 + at;
            data[base..base + 2].copy_from_slice(&(p.len() as u16).to_le_bytes());
            data[base + 2..base + 2 + p.len()].copy_from_slice(p);
            at += 2 + p.len();
            if let Some(n) = counts.last_mut() {
                *n += 1;
            }
        }
        (data, counts)
    }

    /// A mono Opus stream of `samples` encoded from `x` at `bitrate`.
    fn opus_stream(x: &[f64], samples: u32, bitrate: u32) -> Chunks {
        let mut pcm = rounded(x);
        pcm.resize(samples as usize, 0);
        let settings = Settings {
            bitrate,
            voice: false,
        };
        let packets = opus::encode(&pcm, 1, settings).expect("encoded");
        let (data, counts) = units(&packets);
        let r = record(11, samples, samples, 48_000);
        let mut seek = Vec::new();
        let mut before = 0;
        for n in counts {
            seek.push(960 * before);
            before += n;
        }
        seek.push(960 * (before - 1));
        vec![(0x55, data), (0x76, r), (0xA3, le(&seek))]
    }

    #[test]
    fn an_opus_stream_held_to_its_length_keeps_its_samples_and_says_when_it_cannot_fit() {
        // 4 s of silence encoded at `bitrate`, replaced by noise. Either way the silence's packets
        // show no more than the least rate a stream is encoded at, 6 kbps, so the noise is encoded
        // at it and no lower rate is tried. Silence at 16 kbps takes more bytes a packet than noise
        // at 6 kbps, so the noise fits; silence at 500 bps takes fewer, so no rate makes it fit.
        let held = |bitrate: u32| {
            let samples = 4 * 48_000;
            let bytes = gta_vi(&[
                (0x0A01, opus_stream(&[], samples, bitrate)),
                (
                    0x0A02,
                    opus_stream(&tone(440.0, 48_000, 9_600, 4_000.0), 9_600, 32_000),
                ),
            ]);
            let file = AwcFile::parse(&bytes, AwcKey::default()).expect("the container parses");
            assert_eq!(target(&file, 0).expect("Opus").samples, u64::from(samples));
            assert_eq!(opus_rates(&file, 0, 1.0), [6_000]);
            let mut seed = 0x1234_5678u32;
            let noise: Vec<f64> = (0..samples)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    f64::from((seed >> 16) as u16 as i16) / 2.0
                })
                .collect();
            let r = replaced(
                &file,
                0,
                &wav(&noise, 44_100, 2),
                AwcKey::default(),
                Length::Own,
                &going,
            )
            .expect("replaced");
            assert!(r.fitted.contains(&Fitted::Mixed { from: 2, to: 1 }));
            assert!(
                !r.fitted.iter().any(|f| matches!(f, Fitted::Bitrate { .. })),
                "{:?}",
                r.fitted
            );
            let groups = awc::opus_groups(&r.file, 0).expect("the new packets split");
            assert_eq!(groups[0].samples, samples);
            assert_eq!(payloads(&r.file, 1), payloads(&file, 1));
            assert_eq!(
                r.extent.is_ok(),
                file.in_extent(&r.file).is_ok(),
                "the extent said is the container's own"
            );
            r.extent
        };
        held(16_000).expect("noise fits where silence at 16 kbps was");
        let why = held(500).expect_err("noise does not fit where silence at 500 bps was");
        assert!(why.contains("stream 0's"), "{why}");
        assert!(why.contains("not laid in extent"), "{why}");
    }
}
