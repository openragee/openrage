//! A GTA VI stream's Opus decoded to play or to export as WAV, or encoded anew from a WAV, on a
//! worker as a row of the job list with its progress and Cancel.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::awc::opus::OpusStream;
#[cfg(test)]
use or_io::awc::wav::read_wav;
use or_io::awc::wav::wav_from_pcm16;
use or_io::awc::{AwcFile, AwcKey};
use or_job::{Cancel, Progress};
use or_media::replace::{replaced_with_markers, Length, Replaced, XmaMarkers};

use crate::state::DocumentId;

/// The rate every Opus stream decodes and encodes at.
pub(crate) const RATE: u32 = 48_000;

/// What the worker makes of a stream.
// One value a job, handed to its worker once: boxing its containers would buy nothing.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Work {
    /// Its samples, played, or written as a WAV at the path.
    Decode {
        groups: Vec<OpusStream>,
        wav: Option<PathBuf>,
    },
    /// The container with stream `stream` encoded anew from the WAV file at `from`.
    #[cfg(test)]
    Encode {
        file: AwcFile,
        stream: usize,
        from: PathBuf,
    },
    /// The same for a stream of any codec OpenRage encodes, the WAV fitted to it first.
    Fit {
        file: AwcFile,
        stream: usize,
        from: PathBuf,
        key: AwcKey,
        length: Length,
        markers: XmaMarkers,
        /// The container as it was opened, whose extents decide what a save into its archive writes.
        as_read: Option<AwcFile>,
    },
}

/// What the worker made.
pub(crate) enum Made {
    /// Interleaved samples and their channel count.
    Samples(Vec<i16>, u16),
    Written(PathBuf),
    /// The container with the stream replaced, and the WAV it was encoded from.
    #[cfg(test)]
    Replaced(AwcFile, PathBuf),
    /// The same, with what fitting the WAV to the stream did.
    Fitted(Box<Replaced>, PathBuf),
}

/// One stream's decode or encode on a worker.
pub(crate) struct OpusJob {
    pub(crate) doc: DocumentId,
    pub(crate) stream: usize,
    /// Where the document's history stood at the start, which a replace must still find.
    pub(crate) at: u64,
    pub(crate) doing: &'static str,
    pub(crate) cancel: Cancel,
    pub(crate) progress: Progress,
    ended: Arc<Mutex<Option<Result<Made, String>>>>,
}

impl OpusJob {
    pub(crate) fn start(
        doc: DocumentId,
        stream: usize,
        at: u64,
        doing: &'static str,
        work: Work,
    ) -> Self {
        let job = Self {
            doc,
            stream,
            at,
            doing,
            cancel: Cancel::new(),
            progress: Progress::new(),
            ended: Arc::default(),
        };
        let (cancel, progress, ended) = (
            job.cancel.clone(),
            job.progress.clone(),
            Arc::clone(&job.ended),
        );
        std::thread::spawn(move || {
            let watch = |done: u64, total: u64| {
                progress.reached(done, total);
                !cancel.is_set()
            };
            // A panic still ends the job, or the list shows it running for ever.
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(work, &watch)))
                .unwrap_or_else(|_| Err(tr!("It stopped on an internal error").to_string()));
            *ended.lock().unwrap_or_else(|p| p.into_inner()) = Some(made);
        });
        job
    }

    /// What the worker made, `None` while it runs.
    pub(crate) fn ended(&self) -> MutexGuard<'_, Option<Result<Made, String>>> {
        self.ended.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for OpusJob {
    fn drop(&mut self) {
        self.cancel.set();
    }
}

fn run(work: Work, watch: or_media::opus::Watch<'_>) -> Result<Made, String> {
    match work {
        Work::Decode { groups, wav } => {
            let pcm = or_media::awc::opus_pcm(&groups, watch).map_err(|e| e.to_string())?;
            let channels: u16 = groups.iter().map(|g| u16::from(g.channels)).sum();
            let Some(path) = wav else {
                return Ok(Made::Samples(pcm, channels));
            };
            let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
            std::fs::write(&path, wav_from_pcm16(&bytes, RATE, channels))
                .map_err(|e| tr!("Export failed: {e}", e = e))?;
            Ok(Made::Written(path))
        }
        #[cfg(test)]
        Work::Encode { file, stream, from } => {
            let wav = std::fs::read(&from).map_err(|e| {
                tr!(
                    "Read error ({file_path}): {e}",
                    file_path = from.display(),
                    e = e
                )
            })?;
            let (pcm, rate, channels) = read_wav(&wav).map_err(|e| e.to_string())?;
            let edited =
                or_media::opus::replaced_watched(&file, stream, &pcm, rate, channels, watch);
            Ok(Made::Replaced(edited.map_err(|e| e.to_string())?, from))
        }
        Work::Fit {
            file,
            stream,
            from,
            key,
            length,
            markers,
            as_read,
        } => {
            let wav = std::fs::read(&from).map_err(|e| {
                tr!(
                    "Read error ({file_path}): {e}",
                    file_path = from.display(),
                    e = e
                )
            })?;
            let replaced = replaced_with_markers(&file, stream, &wav, key, length, markers, watch);
            let mut replaced = replaced.map_err(|e| e.to_string())?;
            // An earlier edit may have moved chunks, so the extent said is the one as read.
            if let Some(source) = as_read {
                replaced.extent = (source.in_extent(&replaced.file))
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            }
            Ok(Made::Fitted(Box::new(replaced), from))
        }
    }
}
