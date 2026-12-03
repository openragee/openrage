//! Audio (`.awc`) and video (`.bik`/`.bk2`) playback, export and replacement operations on [`AppState`].

use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

use or_io::awc::wav;
#[cfg(test)]
use or_io::awc::wav::read_wav;
use or_io::awc::{ogg, AwcFile, AwcKey};
use or_media::replace::XmaMarkers;
#[cfg(test)]
use or_media::Codec;

use crate::audio::opus_job::{Made, OpusJob, Work, RATE};
use crate::audio::{
    refused_streams, stream_pcm, stream_replaced_change, stream_rows, AwcStreamRow,
};
use crate::video::{Preview, SoundCue};

use super::jobs::{JobKind, Outcome, RunningJob, Then};
use super::{AppState, DocPayload, DocumentId, DocumentKind, GateOutcome};

impl AppState {
    // ── AWC audio containers ──────────────────────────────────────────────────

    fn awc_key(&self) -> AwcKey {
        self.keys
            .keys()
            .map_or_else(AwcKey::default, |keys| AwcKey(keys.awc_key))
    }

    fn awc_file_mut(&mut self, doc: DocumentId) -> Result<&mut AwcFile, String> {
        let key = self.awc_key();
        match self.document_mut(doc).map(|d| &mut d.payload) {
            Some(DocPayload::Awc(awc)) => awc.file(key),
            _ => Err("not an .awc document".to_string()),
        }
    }

    /// The container of `doc` as it was opened, before any edit.
    fn awc_as_opened(&self, doc: DocumentId) -> Option<AwcFile> {
        match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Awc(awc)) => awc.as_opened(),
            _ => None,
        }
    }

    /// The parsed container, once the AWC key, if it needs one, has unscrambled it.
    pub fn awc_file(&mut self, doc: DocumentId) -> Result<&AwcFile, String> {
        self.awc_file_mut(doc).map(|file| &*file)
    }

    pub fn awc_streams(&mut self, doc: DocumentId) -> Result<Vec<AwcStreamRow>, String> {
        self.awc_file(doc).map(stream_rows)
    }

    /// Opens the GTA VI animation resource stream `stream` stores beside its audio, read on the loader.
    pub fn awc_open_animation(&mut self, doc: DocumentId, stream: usize) -> Result<(), String> {
        let path = self
            .document(doc)
            .and_then(|d| d.path.clone())
            .unwrap_or_default();
        let file = self.awc_file(doc)?;
        let chunk = (file.streams.get(stream))
            .and_then(|s| Some((s.id, s.chunk(or_io::awc::AwcChunkKind::Animation)?)))
            .ok_or_else(|| tr!("This stream stores no animation.").to_string())?;
        let (id, chunk) = chunk;
        let path = path.join(format!("0x{id:08X}.anim"));
        let bytes = chunk.payload.clone();
        self.open_bytes(path, DocumentKind::Gta6Anim, bytes);
        Ok(())
    }

    /// Writes the edited animation opened from stream `stream` back as its chunk, a step of undo.
    pub fn awc_put_animation(&mut self, doc: DocumentId, stream: usize) -> Result<(), String> {
        if let Some(why) = self.document(doc).and_then(|d| d.read_only) {
            return Err(crate::i18n::tr(why).to_string());
        }
        let path = self
            .document(doc)
            .and_then(|d| d.path.clone())
            .unwrap_or_default();
        let id = (self.awc_file(doc)?.streams.get(stream))
            .filter(|s| s.chunk(or_io::awc::AwcChunkKind::Animation).is_some())
            .map(|s| s.id)
            .ok_or_else(|| tr!("This stream stores no animation.").to_string())?;
        let opened = path.join(format!("0x{id:08X}.anim"));
        let (animation, sections) = (self.documents.iter())
            .find(|d| d.path.as_deref() == Some(opened.as_path()))
            .and_then(|d| match &d.payload {
                DocPayload::Gta6Anim(r) if r.edited => Some((d.id, r.sections.clone()?)),
                _ => None,
            })
            .ok_or_else(|| {
                tr!("Open this stream's animation and edit it first: no edited animation of it is open.")
                    .to_string()
            })?;
        let bytes =
            or_io::container::rpf::write_rpf9_resource(&sections).map_err(|e| e.to_string())?;
        let file = self.awc_file_mut(doc)?;
        let mut edited = file.clone();
        (edited.set_chunk_payload(stream, or_io::awc::AwcChunkKind::Animation, bytes))
            .map_err(|e| e.to_string())?;
        let before = std::mem::replace(file, edited);
        let change = stream_replaced_change(stream, before);
        self.record(doc, tr!("Write the edited animation back"), change);
        self.say_the_animation_hashes_are_kept(animation);
        Ok(())
    }

    /// [`refused_streams`] of `doc`, whose streams listed are `rows`.
    pub fn awc_refused(
        &mut self,
        doc: DocumentId,
        rows: &[AwcStreamRow],
    ) -> Option<(usize, String)> {
        refused_streams(self.awc_file(doc).ok()?, rows)
    }

    /// A stream as a `.wav` file's bytes.
    pub fn awc_wav(&mut self, doc: DocumentId, stream: usize) -> Result<Vec<u8>, String> {
        let key = self.awc_key();
        let (samples, rate, channels) = stream_pcm(self.awc_file(doc)?, stream, key)?;
        let pcm: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        Ok(wav::wav_from_pcm16(&pcm, rate, channels))
    }

    /// A GTA VI stream's Opus packets as `awc export` writes them: Ogg Opus files named for each stream's or channel's id.
    pub fn awc_ogg_opus(
        &mut self,
        doc: DocumentId,
        stream: usize,
    ) -> Result<Vec<(String, Vec<u8>)>, String> {
        let groups = (self.awc_file(doc)?.opus_streams(stream)).map_err(|e| e.to_string())?;
        groups
            .iter()
            .map(|g| {
                // A stream that speaks a dialogue line found carries the line as comments.
                let comments = super::gta6_dialogue::comments(&self.gta6.audio, g.id);
                Ok((
                    format!("{:08X}.opus", g.id),
                    ogg::ogg_opus_tagged(g, &comments).map_err(|e| e.to_string())?,
                ))
            })
            .collect()
    }

    pub fn awc_play(&mut self, doc: DocumentId, stream: usize) -> Result<(), String> {
        let key = self.awc_key();
        let (samples, rate, channels) = stream_pcm(self.awc_file(doc)?, stream, key)?;
        self.audio.play_stream(doc, stream, rate, channels, samples)
    }

    /// Replace a stream's samples from a `.wav` file's bytes, re-encoded to the stream's codec.
    #[cfg(test)]
    pub fn awc_replace(
        &mut self,
        doc: DocumentId,
        stream: usize,
        wav: &[u8],
    ) -> Result<(), String> {
        self.awc_writable(doc)?;
        let (pcm, rate, channels) = read_wav(wav).map_err(|e| e.to_string())?;
        let key = self.awc_key();
        let file = self.awc_file_mut(doc)?;
        let rows = or_media::awc::streams(file);
        let opus = rows
            .iter()
            .any(|r| r.stream == stream && r.info.codec == Codec::Opus);
        let spectra = (rows.iter()).any(|r| r.stream == stream && r.info.codec == Codec::Spectra);
        let edited = if opus {
            let edited = or_media::opus::replaced(file, stream, &pcm, rate, channels);
            edited.map_err(|e| e.to_string())
        } else if spectra {
            let edited = or_media::spectra::replaced(file, stream, &pcm, rate, channels);
            edited.map_err(|e| e.to_string())
        } else {
            let edited = file.with_stream_replaced(stream, &pcm, rate, channels, key);
            edited.map_err(|e| e.to_string())
        }?;
        self.awc_replaced(doc, stream, edited)
    }

    /// `Err` saying why `doc` takes no replace: read-only for any reason but being a body a scan
    /// found, whose Save As writes the replaced container.
    fn awc_writable(&self, doc: DocumentId) -> Result<(), String> {
        match self.document(doc).and_then(|d| d.read_only) {
            Some(why) if why != super::rpf9_scan::READ_ONLY_BODY => {
                Err(crate::i18n::tr(why).to_string())
            }
            _ => Ok(()),
        }
    }

    /// `edited`, stream `stream` of `doc` replaced in it, made the document's container as an edit.
    fn awc_replaced(
        &mut self,
        doc: DocumentId,
        stream: usize,
        edited: AwcFile,
    ) -> Result<(), String> {
        let file = self.awc_file_mut(doc)?;
        let before = std::mem::replace(file, edited);
        self.audio.stop_stream(doc, stream);
        let change = stream_replaced_change(stream, before);
        self.record(doc, format!("Replace stream {stream}"), change);
        Ok(())
    }

    // ── Opus background decode / encode ───────────────────────────────────────

    /// Plays Opus stream `stream` of `doc`, or writes it as a WAV at `wav`, decoded on a worker.
    pub fn awc_opus_decode(
        &mut self,
        doc: DocumentId,
        stream: usize,
        wav: Option<PathBuf>,
    ) -> Result<(), String> {
        if let Some(ref path) = wav {
            match self.gate_permits(Some(path)) {
                GateOutcome::Proceed => {}
                GateOutcome::Refused => return Ok(()),
                GateOutcome::Confirm(_) => {
                    return Err(super::gta6_modding::mod_package::in_game_folder(path));
                }
            }
        }
        let groups = or_media::awc::opus_groups(self.awc_file(doc)?, stream);
        let groups = groups.map_err(|e| e.to_string())?;
        let doing = if wav.is_some() {
            tr!("Decoding an Opus stream to WAV")
        } else {
            tr!("Decoding an Opus stream to play it")
        };
        self.start_opus(doc, stream, doing, Work::Decode { groups, wav });
        Ok(())
    }

    /// Replaces Opus stream `stream` of `doc` from the WAV at `from`, encoded on a worker.
    #[cfg(test)]
    pub fn awc_opus_replace(
        &mut self,
        doc: DocumentId,
        stream: usize,
        from: PathBuf,
    ) -> Result<(), String> {
        self.awc_writable(doc)?;
        let file = self.awc_file(doc)?.clone();
        let doing = tr!("Encoding an Opus stream from a WAV");
        self.start_opus(doc, stream, doing, Work::Encode { file, stream, from });
        Ok(())
    }

    /// Replaces stream `stream` of `doc`, of any codec OpenRage encodes, from the WAV at `from`,
    /// fitted to the stream and encoded on a worker.
    pub fn awc_replace_from(
        &mut self,
        doc: DocumentId,
        stream: usize,
        from: PathBuf,
    ) -> Result<(), String> {
        self.awc_replace_with(doc, stream, from, XmaMarkers::Keep)
    }

    /// [`Self::awc_replace_from`], an XMA stream's granular and marker chunks as `markers` says.
    pub fn awc_replace_with(
        &mut self,
        doc: DocumentId,
        stream: usize,
        from: PathBuf,
        markers: XmaMarkers,
    ) -> Result<(), String> {
        self.awc_writable(doc)?;
        let key = self.awc_key();
        let file = self.awc_file(doc)?.clone();
        let target = or_media::replace::target(&file, stream).map_err(|e| e.to_string())?;
        let length = super::gta6_modding::audio_replace::length_for(&target);
        let as_read = self.awc_as_opened(doc);
        let doing = tr!("Encoding an audio stream from a WAV");
        let work = Work::Fit {
            file,
            stream,
            from,
            key,
            length,
            markers,
            as_read,
        };
        self.start_opus(doc, stream, doing, work);
        Ok(())
    }

    fn start_opus(&mut self, doc: DocumentId, stream: usize, doing: &'static str, work: Work) {
        let at = self.document(doc).map_or(0, |d| d.history.at());
        self.audio
            .set_opus(OpusJob::start(doc, stream, at, doing, work));
    }

    /// The Opus job, while it runs, as the job list draws it.
    pub(crate) fn awc_opus_job(&self) -> Option<RunningJob> {
        let job = self.audio.opus()?;
        if job.ended().is_some() {
            return None;
        }
        Some(RunningJob {
            kind: JobKind::OpusAudio,
            doing: job.doing.to_string(),
            fraction: Some(job.progress.snapshot().fraction()),
            detail: String::new(),
            stopping: job.cancel.is_set(),
        })
    }

    /// Asks the Opus job to stop; [`Self::poll_awc_opus`] says how it ended.
    pub(crate) fn stop_awc_opus(&self) {
        if let Some(job) = self.audio.opus() {
            job.cancel.set();
        }
    }

    /// Plays, reports or applies what the Opus job made, once it has ended.
    pub(crate) fn poll_awc_opus(&mut self) {
        let Some(made) = (self.audio.opus()).and_then(|job| job.ended().take()) else {
            return;
        };
        let Some(job) = self.audio.take_opus() else {
            return;
        };
        let kind = JobKind::OpusAudio;
        if job.cancel.is_set() {
            let said = tr!("Stopped before it finished");
            self.jobs
                .record(kind, Outcome::Stopped(Then::Nothing), said);
            return;
        }
        let at = self.document(job.doc).map(|d| d.history.at());
        let ended = match made {
            Err(why) => Err(why),
            // A stream of a document closed since is not played.
            Ok(Made::Samples(..)) if at.is_none() => Ok(None),
            Ok(Made::Samples(pcm, channels)) => self
                .audio
                .play_stream(job.doc, job.stream, RATE, channels, pcm)
                .map(|()| None),
            Ok(Made::Written(path)) => {
                let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
                let said = tr!("Wrote {path}", path = path.display());
                Ok(Some((Then::OpenFolder(folder), said)))
            }
            // An edit made or undone while the worker ran is not dropped by the replace.
            #[cfg(test)]
            Ok(Made::Replaced(..)) if at != Some(job.at) => {
                let why = tr!(
                    "The container changed while its stream was encoded, so the replace is dropped: replace it again"
                );
                Err(why.to_string())
            }
            Ok(Made::Fitted(..)) if at != Some(job.at) => {
                let why = tr!(
                    "The container changed while its stream was encoded, so the replace is dropped: replace it again"
                );
                Err(why.to_string())
            }
            #[cfg(test)]
            Ok(Made::Replaced(edited, from)) => {
                let said = tr!("Replaced the stream from {path}", path = from.display());
                let replaced = self.awc_replaced(job.doc, job.stream, edited);
                replaced.map(|()| Some((Then::Show(job.doc), said)))
            }
            Ok(Made::Fitted(replaced, from)) => {
                let said = super::gta6_modding::audio_replace::said(&replaced, &from);
                let edited = self.awc_replaced(job.doc, job.stream, replaced.file);
                edited.map(|()| Some((Then::Show(job.doc), said)))
            }
        };
        match ended {
            Ok(None) => {}
            Ok(Some((then, said))) => {
                self.show_toast(said.clone());
                self.jobs.record(kind, Outcome::Done(then), said);
            }
            Err(why) => {
                self.show_error_toast(why.clone());
                self.jobs.record(kind, Outcome::Failed, why);
            }
        }
    }

    // ── Bink video preview ────────────────────────────────────────────────────

    /// The document's preview, started on first use.
    pub fn video_preview(&self, doc: DocumentId) -> Option<MutexGuard<'_, Preview>> {
        let DocPayload::Bik(bik) = &self.document(doc)?.payload else {
            return None;
        };
        Some(bik.lock_prepared())
    }

    /// Gives the speaker what `doc`'s preview owes it: the movie's sound started where the picture
    /// stands, or stopped.
    pub fn sound_the_movie(&mut self, doc: DocumentId) {
        let owed = self
            .video_preview(doc)
            .map(|mut preview| (preview.take_cue(), preview.position));
        match owed {
            Some((Some(SoundCue::Play(sound)), position)) => {
                if let Err(why) = self.audio.play_movie(doc, &sound, position) {
                    if let Some(mut preview) = self.video_preview(doc) {
                        preview.set_sound_problem(why);
                    }
                }
            }
            Some((Some(SoundCue::Stop), _)) => self.audio.stop_movie(doc),
            _ => {}
        }
    }
}
