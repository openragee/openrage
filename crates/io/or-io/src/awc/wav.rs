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

/// PCM16 samples, sample rate and channel count from a RIFF WAVE file.
pub fn read_wav(bytes: &[u8]) -> Result<(Vec<u8>, u32, u16), String> {
    let (format, body) = wav_parts(bytes)?;
    let (tag, channels, rate, bits) = format_words(format);
    let pcm = tag == 1 || (tag == 0xFFFE && format.get(24..26) == Some(&[1, 0]));
    if !pcm || bits != 16 || channels == 0 {
        return Err(format!(
            "the WAV is {bits}-bit, format {tag:#06x}: save it as 16-bit PCM"
        ));
    }
    let frame = usize::from(channels) * 2;
    Ok((body[..body.len() / frame * frame].to_vec(), rate, channels))
}

/// Interleaved samples in PCM16's units, sample rate and channel count from a RIFF WAVE file of
/// 8-, 16-, 24- or 32-bit integer or 32- or 64-bit float samples.
pub fn read_wav_samples(bytes: &[u8]) -> Result<(Vec<f64>, u32, u16), String> {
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
            return Err(format!(
                "the WAV is {bits}-bit, format {tag:#06x}: save it as 8-, 16-, 24- or 32-bit \
                 integer or 32- or 64-bit float PCM"
            ))
        }
    };
    if channels == 0 || rate == 0 {
        return Err(format!(
            "the WAV states {channels} channel(s) at {rate} Hz, so it holds no samples to replace a \
             stream with"
        ));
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
            return Err("the WAV holds a float sample that is not a number".to_string());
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
fn wav_parts(bytes: &[u8]) -> Result<(&[u8], &[u8]), String> {
    if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("not a RIFF WAVE file".to_string());
    }
    let mut format: Option<&[u8]> = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let len = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]])
            as usize;
        let body = bytes
            .get(at + 8..at + 8 + len)
            .ok_or("a WAV chunk runs past the end of the file")?;
        match &bytes[at..at + 4] {
            b"fmt " if len >= 16 => format = Some(body),
            b"data" => {
                let format = format.ok_or("the WAV's data comes before its format")?;
                return Ok((format, body));
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    Err("the WAV has no data chunk".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_interleave_a_sample_at_a_time_and_the_short_one_is_padded() {
        let (a, b) = (vec![1, 0, 2, 0, 3, 0], vec![9, 0]);
        assert_eq!(
            interleave_pcm16(&[a, b]),
            vec![1, 0, 9, 0, 2, 0, 0, 0, 3, 0, 0, 0]
        );
        assert!(interleave_pcm16(&[]).is_empty());
    }

    #[test]
    fn a_wav_reads_back_what_the_writer_wrapped() {
        let pcm: Vec<u8> = (0..40u8).collect();
        assert_eq!(
            read_wav(&wav_from_pcm16(&pcm, 44100, 2)),
            Ok((pcm, 44100, 2))
        );
    }

    #[test]
    fn a_wav_that_is_not_16_bit_pcm_is_refused_by_what_it_is() {
        let mut float = wav_from_pcm16(&[0; 8], 48000, 1);
        float[20..22].copy_from_slice(&3u16.to_le_bytes());
        float[34..36].copy_from_slice(&32u16.to_le_bytes());
        let why = read_wav(&float).expect_err("float");
        assert!(
            why.contains("32-bit") && why.contains("16-bit PCM"),
            "{why}"
        );
        assert!(read_wav(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(read_wav(b"not a wav").is_err());
    }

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
        assert!(why.contains("not a number"), "{why}");
        let why = read_wav_samples(&wav_of(3, 16, 1, &[0, 0])).expect_err("refused");
        assert!(why.contains("16-bit, format 0x0003"), "{why}");
        let why = read_wav_samples(&wav_of(1, 16, 0, &[])).expect_err("refused");
        assert!(why.contains("0 channel(s)"), "{why}");
    }

    /// Every field is recomputed from the arguments rather than restated, so
    /// this fails if the header stops describing the payload.
    #[test]
    fn the_header_describes_the_payload_it_wraps() {
        let pcm: Vec<u8> = (0..800u32).map(|i| i as u8).collect();
        let wav = wav_from_pcm16(&pcm, 48000, 1);

        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + pcm.len());

        let u32_at = |o: usize| u32::from_le_bytes(wav[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(wav[o..o + 2].try_into().unwrap());
        assert_eq!(u32_at(4) as usize, wav.len() - 8);
        assert_eq!(u32_at(40) as usize, pcm.len());
        assert_eq!(u16_at(22), 1);
        assert_eq!(u32_at(24), 48000);
        assert_eq!(u32_at(28), 48000 * 2, "byte rate is rate * block align");
        assert_eq!(u16_at(32), 2, "block align is channels * 16 / 8");
        assert_eq!(&wav[44..], &pcm[..]);
    }

    #[test]
    fn stereo_doubles_the_block_align_and_the_byte_rate() {
        let wav = wav_from_pcm16(&[0u8; 16], 22050, 2);
        let u32_at = |o: usize| u32::from_le_bytes(wav[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(wav[o..o + 2].try_into().unwrap());
        assert_eq!(u16_at(32), 4);
        assert_eq!(u32_at(28), 22050 * 4);
    }
}
