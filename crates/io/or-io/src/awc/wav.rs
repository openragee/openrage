//! PCM16 as a `.wav`, for exporting one stream, and a `.wav` read back as PCM16 for replacing one.

/// Wrap PCM16 little-endian samples in a canonical 44-byte RIFF header.
pub fn wav_from_pcm16(pcm: &[u8], sample_rate: u32, channels: u16) -> Vec<u8> {
    let bits = 16u16;
    let block_align = channels * bits / 8;
    let byte_rate = sample_rate * block_align as u32;

    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // WAVE_FORMAT_PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

/// PCM16 channels as one interleaved buffer, each padded with silence to the longest.
pub fn interleave_pcm16(channels: &[Vec<u8>]) -> Vec<u8> {
    let longest = channels.iter().map(Vec::len).max().unwrap_or(0);
    let mut pcm = Vec::with_capacity(longest * channels.len());
    for at in (0..longest).step_by(2) {
        for channel in channels {
            pcm.extend_from_slice(channel.get(at..at + 2).unwrap_or(&[0, 0]));
        }
    }
    pcm
}

/// Why a `.wav` does not read as samples.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WavError {
    #[error("not a RIFF WAVE file")]
    NotRiff,
    #[error("a WAV chunk runs past the end of the file")]
    ChunkPastEnd,
    #[error("the WAV's data comes before its format")]
    DataBeforeFormat,
    #[error("the WAV has no data chunk")]
    NoData,
    #[error("the WAV is {bits}-bit, format {tag:#06x}: save it as {wanted} PCM")]
    Unsupported {
        bits: u16,
        tag: u16,
        wanted: &'static str,
    },
    #[error(
        "the WAV states {channels} channel(s) at {rate} Hz, so it holds no samples to replace a stream with"
    )]
    NoSamples { channels: u16, rate: u32 },
    #[error("the WAV holds a float sample that is not a number")]
    NotANumber,
}

/// PCM16 samples, sample rate and channel count from a RIFF WAVE file.
pub fn read_wav(bytes: &[u8]) -> Result<(Vec<u8>, u32, u16), WavError> {
    let (format, body) = wav_parts(bytes)?;
    let (tag, channels, rate, bits) = format_words(format);
    let pcm = tag == 1 || (tag == 0xFFFE && format.get(24..26) == Some(&[1, 0]));
    if !pcm || bits != 16 || channels == 0 {
        return Err(WavError::Unsupported {
            bits,
            tag,
            wanted: "16-bit",
        });
    }
    let frame = usize::from(channels) * 2;
    Ok((body[..body.len() / frame * frame].to_vec(), rate, channels))
}

/// Interleaved samples in PCM16's units, sample rate and channel count from a RIFF WAVE file of
/// 8-, 16-, 24- or 32-bit integer or 32- or 64-bit float samples.
pub fn read_wav_samples(bytes: &[u8]) -> Result<(Vec<f64>, u32, u16), WavError> {
    let (format, body) = wav_parts(bytes)?;
    let (tag, channels, rate, bits) = format_words(format);
    // An extensible format's sub-format GUID opens with the plain format's tag.
    let kind = match tag {
        0xFFFE => format
            .get(24..26)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]])),
        other => other,
    };
    let width = match (kind, bits) {
        (1, 8 | 16 | 24 | 32) | (3, 32 | 64) => usize::from(bits / 8),
        _ => {
            return Err(WavError::Unsupported {
                bits,
                tag,
                wanted: "8-, 16-, 24- or 32-bit integer or 32- or 64-bit float",
            })
        }
    };
    if channels == 0 || rate == 0 {
        return Err(WavError::NoSamples { channels, rate });
    }
    let frame = usize::from(channels) * width;
    let whole = &body[..body.len() / frame * frame];
    let mut out = Vec::with_capacity(whole.len() / width);
    for b in whole.chunks_exact(width) {
        let v = match (kind, width) {
            (1, 1) => (f64::from(b[0]) - 128.0) * 256.0,
            (1, 2) => f64::from(i16::from_le_bytes([b[0], b[1]])),
            (1, 3) => f64::from(i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) / 256.0,
            (1, _) => f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]])) / 65_536.0,
            (_, 4) => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])) * 32_768.0,
            _ => {
                let bytes = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
                f64::from_le_bytes(bytes) * 32_768.0
            }
        };
        if !v.is_finite() {
            return Err(WavError::NotANumber);
        }
        out.push(v);
    }
    Ok((out, rate, channels))
}

/// A `fmt ` chunk's format tag, channel count, sample rate and bits per sample.
fn format_words(format: &[u8]) -> (u16, u16, u32, u16) {
    let u16_at = |o: usize| u16::from_le_bytes([format[o], format[o + 1]]);
    let rate = u32::from_le_bytes([format[4], format[5], format[6], format[7]]);
    (u16_at(0), u16_at(2), rate, u16_at(14))
}

/// A RIFF WAVE file's `fmt ` chunk of at least 16 bytes and the `data` chunk after it.
fn wav_parts(bytes: &[u8]) -> Result<(&[u8], &[u8]), WavError> {
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(WavError::NotRiff);
    }
    let mut format: Option<&[u8]> = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let body = bytes
            .get(at + 8..at + 8 + len)
            .ok_or(WavError::ChunkPastEnd)?;
        match &bytes[at..at + 4] {
            b"fmt " if len >= 16 => format = Some(body),
            b"data" => {
                let format = format.ok_or(WavError::DataBeforeFormat)?;
                return Ok((format, body));
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    Err(WavError::NoData)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `wav`'s format tag, bits and block align set to those of `tag` at `bits`, and its data `data`.
    fn wav_of(tag: u16, bits: u16, channels: u16, data: &[u8]) -> Vec<u8> {
        let mut wav = wav_from_pcm16(data, 48_000, channels);
        wav[20..22].copy_from_slice(&tag.to_le_bytes());
        wav[32..34].copy_from_slice(&(channels * bits / 8).to_le_bytes());
        wav[34..36].copy_from_slice(&bits.to_le_bytes());
        wav
    }

    #[test]
    fn a_wav_of_every_integer_depth_and_float_reads_in_pcm16_units() {
        let read = |wav: &[u8]| read_wav_samples(wav).expect("read").0;
        assert_eq!(
            read(&wav_of(1, 8, 1, &[0, 128, 255])),
            [-32_768.0, 0.0, 32_512.0]
        );
        let pcm16: Vec<u8> = [-32_768i16, -1, 7, 32_767]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(
            read(&wav_of(1, 16, 2, &pcm16)),
            [-32_768.0, -1.0, 7.0, 32_767.0]
        );
        // 0x800000 is the most negative 24-bit sample, 0x000100 one PCM16 step.
        let pcm24 = [0x00, 0x00, 0x80, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00];
        assert_eq!(read(&wav_of(1, 24, 1, &pcm24)), [-32_768.0, 1.0, 0.5]);
        let pcm32: Vec<u8> = [i32::MIN, 1 << 16]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(read(&wav_of(1, 32, 1, &pcm32)), [-32_768.0, 1.0]);
        let float: Vec<u8> = [-1.0f32, 0.25]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(read(&wav_of(3, 32, 1, &float)), [-32_768.0, 8_192.0]);
        let double: Vec<u8> = [0.5f64].iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(read(&wav_of(3, 64, 1, &double)), [16_384.0]);
        // A trailing part of a frame is dropped, as `read_wav` drops it.
        assert_eq!(read(&wav_of(1, 16, 2, &pcm16[..6])), [-32_768.0, -1.0]);

        let nan: Vec<u8> = f32::NAN.to_le_bytes().to_vec();
        let why = read_wav_samples(&wav_of(3, 32, 1, &nan)).expect_err("refused");
        assert!(why.to_string().contains("not a number"), "{why}");
        let why = read_wav_samples(&wav_of(3, 16, 1, &[0, 0])).expect_err("refused");
        assert!(why.to_string().contains("16-bit, format 0x0003"), "{why}");
        let why = read_wav_samples(&wav_of(1, 16, 0, &[])).expect_err("refused");
        assert!(why.to_string().contains("0 channel(s)"), "{why}");
    }
}
