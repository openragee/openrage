//! What the app says once a stream is replaced from a WAV of any rate and channel count: what
//! fitting the WAV to the stream did, and for a GTA VI stream what kind of archive saving it writes.

use std::path::Path;

use or_io::awc::replace::XMA_POSITIONED;
use or_io::awc::AwcFile;
use or_media::replace::{Fitted, Length, Replaced, Target};

/// The length a stream is replaced at: a GTA VI stream keeps its own, so its archive can save as a
/// patched copy; a GTA V one takes the WAV's, as its archive is rebuilt.
pub(crate) fn length_for(target: &Target) -> Length {
    if target.gta6 {
        Length::Own
    } else {
        Length::Wav
    }
}

/// Whether stream `stream` of `file` is an XMA stream stored anew as Opus that carries chunks
/// stating its old sample positions, so a replace asks what they become.
pub(crate) fn asks_markers(file: &AwcFile, stream: usize) -> bool {
    let xma = or_media::replace::target(file, stream)
        .is_ok_and(|target| target.from == or_media::Codec::Xma);
    let positioned = (file.streams.get(stream))
        .is_some_and(|s| XMA_POSITIONED.iter().any(|kind| s.chunk(*kind).is_some()));
    xma && positioned
}

/// One clause per thing fitting the WAV did.
fn fitted(fitted: &Fitted) -> String {
    match *fitted {
        Fitted::Mixed { from, to } => tr!(
            "mixed from {from} channels to the stream's {to}",
            from = from,
            to = to
        ),
        Fitted::Resampled { from, to } => tr!(
            "resampled from {from} Hz to the stream's {to} Hz by a Kaiser-windowed sinc of {crossings} zero crossings a side",
            from = from,
            to = to,
            crossings = or_media::resample::ZERO_CROSSINGS
        ),
        Fitted::Cut { samples } => tr_n!(
            "cut {count} sample off its end to the stream's own length",
            "cut {count} samples off its end to the stream's own length",
            samples
        ),
        Fitted::Padded { samples } => tr_n!(
            "padded with {count} sample of silence to the stream's own length",
            "padded with {count} samples of silence to the stream's own length",
            samples
        ),
        Fitted::Clipped { samples } => tr_n!(
            "{count} sample past the 16-bit range clipped",
            "{count} samples past the 16-bit range clipped",
            samples
        ),
        Fitted::Bitrate { percent } => tr!(
            "encoded at {percent} % of the stream's own bit rate so that it fits where the stream was",
            percent = percent
        ),
        Fitted::Recoded { from, to, granular } => {
            let recoded = tr!(
                "the stream changed codec: stored anew as {to} in place of {from}, which the game picks a decoder for from the stream's own format record",
                to = to.label(),
                from = from.label()
            );
            if !granular {
                return recoded;
            }
            let carried = tr!(
                "its granular and marker chunks are carried as they were, their sample positions still the old codec's"
            );
            format!("{recoded}; {carried}")
        }
        Fitted::Rescaled { markers, clamped } => tr_n!(
            "moved {count} marker position from the old stream's length to the new one's, {clamped} past the old end set at the new end; its granular chunks, whose layout is not read, are carried as they were",
            "moved {count} marker positions from the old stream's length to the new one's, {clamped} past the old end set at the new end; its granular chunks, whose layout is not read, are carried as they were",
            markers,
            clamped = clamped
        ),
        Fitted::Dropped { chunks } => tr_n!(
            "dropped {count} granular or marker chunk: the container's chunk shape changed, so saving it into its archive writes a rebuilt archive, which the game refuses because only its maker can sign the table",
            "dropped {count} granular and marker chunks: the container's chunk shape changed, so saving it into its archive writes a rebuilt archive, which the game refuses because only its maker can sign the table",
            chunks
        ),
    }
}

/// The sentence a finished replace from the WAV at `from` says.
pub(crate) fn said(replaced: &Replaced, from: &Path) -> String {
    let mut out = tr!("Replaced the stream from {path}", path = from.display()).to_string();
    let clauses: Vec<String> = replaced.fitted.iter().map(fitted).collect();
    if !clauses.is_empty() {
        out = format!("{out}: {}", clauses.join("; "));
    }
    if replaced.target.gta6 {
        let kind = match &replaced.extent {
            Ok(()) => tr!(
                "Every chunk lies where the container held it, so saving it into its archive writes a patched copy: the table is unchanged and no check read in the game's code rejects it, but no run of the game was made with one"
            )
            .to_string(),
            Err(why) => tr!(
                "The container no longer fits where it was read ({why}), so saving it into its archive writes a rebuilt archive, which the game refuses because only its maker can sign the table",
                why = why
            )
            .to_string(),
        };
        out = format!("{out}. {kind}");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use or_io::awc::wav::wav_from_pcm16;
    use or_io::awc::{AwcFile, AwcKey};
    use or_media::replace::XmaMarkers;
    use or_media::Codec;

    use crate::state::jobs::{JobKind, Outcome};
    use crate::state::opening_an_awc::{opened, three_streams};
    use crate::state::AppState;

    /// Waits out the audio job, then polls the jobs once, which says how it ended.
    fn worked(state: &mut AppState) -> (Outcome, String) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while (state.running_jobs().iter()).any(|job| job.kind == JobKind::OpusAudio) {
            assert!(Instant::now() < deadline, "the audio job never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        state.poll_jobs();
        let ended = (state.jobs.ended().iter()).find(|job| job.kind == JobKind::OpusAudio);
        let ended = ended.expect("the audio job is in the log");
        (ended.outcome.clone(), ended.said.clone())
    }

    fn tone(len: usize, step: i32) -> Vec<u8> {
        (0..len as i32)
            .flat_map(|i| (((i * step) % 16_000 - 8_000) as i16).to_le_bytes())
            .collect()
    }

    fn written(dir: &Path, name: &str, wav: Vec<u8>) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, wav).expect("the WAV is written");
        path
    }

    #[test]
    fn a_gta_v_stream_takes_a_wav_of_another_rate_and_channel_count_on_a_worker() {
        let (dir, mut state, doc, _) = opened(&three_streams());
        let rows = state.awc_streams(doc).expect("the streams list");
        assert_eq!((rows[0].codec, rows[0].sample_rate), (Codec::Pcm16, 32_000));

        // 300 stereo samples at 48 kHz are 200 at the stream's 32 kHz, mixed to its one channel.
        let stereo = written(
            dir.path(),
            "stereo.wav",
            wav_from_pcm16(&tone(600, 91), 48_000, 2),
        );
        state
            .awc_replace_from(doc, rows[0].stream, stereo)
            .expect("the replace starts");
        let (outcome, said) = worked(&mut state);
        assert!(matches!(outcome, Outcome::Done(_)), "{said}");
        assert!(said.contains("mixed from 2 channels"), "{said}");
        assert!(said.contains("resampled from 48000 Hz"), "{said}");
        assert!(!said.contains("patched copy"), "a GTA V stream: {said}");
        let rows = state.awc_streams(doc).expect("listed");
        assert_eq!((rows[0].samples, rows[0].sample_rate), (200, 32_000));
        assert!(
            state.document(doc).is_some_and(|d| d.dirty),
            "the replace is an edit"
        );

        // An ADPCM stream at 24 kHz takes a WAV at 22,050 Hz.
        let mono = written(
            dir.path(),
            "mono.wav",
            wav_from_pcm16(&tone(2_205, 37), 22_050, 1),
        );
        state
            .awc_replace_from(doc, rows[1].stream, mono)
            .expect("the replace starts");
        let (outcome, said) = worked(&mut state);
        assert!(matches!(outcome, Outcome::Done(_)), "{said}");
        let rows = state.awc_streams(doc).expect("listed");
        assert_eq!((rows[1].codec, rows[1].samples), (Codec::RageAdpcm, 2_400));
    }

    /// A GTA VI PCM16 stream of `samples` at 44,100 Hz and the container holding it.
    fn gta_vi_pcm(samples: u32) -> Vec<u8> {
        let mut record = vec![0u8; 32];
        record[0x00..0x04].copy_from_slice(&samples.to_le_bytes());
        record[0x04..0x08].copy_from_slice(&(-1i32).to_le_bytes());
        record[0x08..0x0A].copy_from_slice(&44_100u16.to_le_bytes());
        record[0x0C..0x10].copy_from_slice(&samples.to_le_bytes());
        (record[0x1C], record[0x1D]) = (0, 1);
        let data = tone(samples as usize, 13);
        crate::state::opening_a_gta_vi_awc::gta_vi(
            0xFF21,
            &[(0x0C01, vec![(0x55, data), (0x76, record)])],
        )
    }

    #[test]
    fn a_gta_vi_stream_keeps_its_length_and_says_what_its_archive_saves_as() {
        let (dir, mut state, doc, _) = opened(&gta_vi_pcm(4_410));
        let long = written(
            dir.path(),
            "long.wav",
            wav_from_pcm16(&tone(9_600, 7), 48_000, 1),
        );
        state
            .awc_replace_from(doc, 0, long)
            .expect("the replace starts");
        let (outcome, said) = worked(&mut state);
        assert!(matches!(outcome, Outcome::Done(_)), "{said}");
        assert!(
            said.contains("off its end to the stream's own length"),
            "{said}"
        );
        assert!(said.contains("writes a patched copy"), "{said}");
        let rows = state.awc_streams(doc).expect("listed");
        assert_eq!(rows[0].samples, 4_410);
        let file = state.awc_file(doc).expect("the container");
        let bytes = file.to_bytes(AwcKey::default()).expect("it writes");
        let read = AwcFile::parse(&bytes, AwcKey::default()).expect("it reads back");
        assert_eq!(
            read.streams[0]
                .coded_format()
                .ok()
                .flatten()
                .map(|f| f.stated_rate),
            Some(44_100)
        );
    }

    #[test]
    fn an_xma_stream_is_replaced_as_opus_and_says_it_changed_codec() {
        let mut record = vec![0u8; 32];
        record[0x00..0x04].copy_from_slice(&2_048u32.to_le_bytes());
        record[0x04..0x08].copy_from_slice(&(-1i32).to_le_bytes());
        record[0x08..0x0A].copy_from_slice(&32_000u16.to_le_bytes());
        record[0x0C..0x10].copy_from_slice(&1_000u32.to_le_bytes());
        (record[0x1C], record[0x1D]) = (5, 1);
        let mut packet = vec![0u8; 2048];
        packet[0] = 4 << 2;
        let chunks = vec![(0x55, packet), (0x76, record), (0xA3, vec![0; 16])];
        let bytes = crate::state::opening_a_gta_vi_awc::gta_vi(0xFF21, &[(0x0E01, chunks)]);
        let (dir, mut state, doc, _) = opened(&bytes);
        let rows = state.awc_streams(doc).expect("the streams list");
        assert_eq!(rows[0].codec, Codec::Xma);
        let wav = written(
            dir.path(),
            "any.wav",
            wav_from_pcm16(&tone(100, 3), 32_000, 1),
        );
        state
            .awc_replace_from(doc, 0, wav)
            .expect("the replace starts");
        let (outcome, said) = worked(&mut state);
        assert!(matches!(outcome, Outcome::Done(_)), "{said}");
        assert!(said.contains("the stream changed codec"), "{said}");
        assert!(said.contains("in place of XMA"), "{said}");
        let rows = state.awc_streams(doc).expect("listed");
        // 1,000 samples heard at 32 kHz are 1,500 at Opus's 48 kHz.
        assert_eq!((rows[0].codec, rows[0].samples), (Codec::Opus, 1_500));
    }

    #[test]
    fn an_xma_streams_markers_are_moved_or_dropped_as_asked_and_a_drop_saves_a_rebuilt_archive() {
        let mut record = vec![0u8; 32];
        record[0x00..0x04].copy_from_slice(&2_048u32.to_le_bytes());
        record[0x04..0x08].copy_from_slice(&(-1i32).to_le_bytes());
        record[0x08..0x0A].copy_from_slice(&32_000u16.to_le_bytes());
        record[0x0C..0x10].copy_from_slice(&1_000u32.to_le_bytes());
        (record[0x1C], record[0x1D]) = (5, 1);
        let mut packet = vec![0u8; 2048];
        packet[0] = 4 << 2;
        let marker = [7u32, 0, 500, 0].into_iter().flat_map(u32::to_le_bytes);
        let chunks = vec![
            (0x55, packet),
            (0x76, record),
            (0xA3, vec![0; 16]),
            (0xBD, marker.collect()),
        ];
        let bytes = crate::state::opening_a_gta_vi_awc::gta_vi(0xFF21, &[(0x0E01, chunks)]);

        let (dir, mut state, doc, _) = opened(&bytes);
        assert!(super::asks_markers(state.awc_file(doc).expect("open"), 0));
        let wav = written(
            dir.path(),
            "any.wav",
            wav_from_pcm16(&tone(100, 3), 32_000, 1),
        );
        (state.awc_replace_with(doc, 0, wav.clone(), XmaMarkers::Rescale))
            .expect("the replace starts");
        let (outcome, said) = worked(&mut state);
        assert!(matches!(outcome, Outcome::Done(_)), "{said}");
        assert!(said.contains("moved 1 marker position"), "{said}");
        let file = state.awc_file(doc).expect("the container");
        let markers = file.streams[0]
            .markers()
            .expect("a chunk")
            .expect("records");
        // 500 of the 1,000 samples heard is 750 of the 1,500 the Opus states.
        assert_eq!(markers[0].position, 750);
        assert!(!super::asks_markers(file, 0), "the stream is Opus now");

        let (_dropped_dir, mut state, doc, _) = opened(&bytes);
        (state.awc_replace_with(doc, 0, wav, XmaMarkers::Drop)).expect("the replace starts");
        let (outcome, said) = worked(&mut state);
        assert!(matches!(outcome, Outcome::Done(_)), "{said}");
        assert!(said.contains("chunk shape changed"), "{said}");
        assert!(said.contains("writes a rebuilt archive"), "{said}");
        let file = state.awc_file(doc).expect("the container");
        assert!(file.streams[0].markers().is_none());
    }
}
