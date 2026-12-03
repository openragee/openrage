//! GTA VI's dialogue and radio as every view finds them while the app runs: the lines the
//! conversation bodies state, their texts by language, the streamed sounds of the sounds bodies,
//! the audio container that holds each stream, and the radio's track ids and station names. An
//! index of the open scans fills them on a worker, as a row of the job list; a body or a text
//! table opened by hand adds what it holds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9Content, Rpf9ScanFind, Rpf9ZlibRun};
use or_io::gta6::audio_data::{AudioData, AudioDataKind};
use or_io::gta6::audio_radio::{self, Station, StreamedSound, TrackText};
use or_io::gta6::dialogue::{plain, subtitles_in, Dialogue, DialogueLine};
use or_io::gta6::text::TextTable;
use or_io::gta6::text_language::{registered, LanguageArchives, Scanned};
use or_job::{Cancel, Progress};

use super::AudioSession;
use crate::state::gta6::session::Gta6Session;
use crate::state::jobs::{JobKind, RunningJob};
use crate::state::rpf9_scan::{body_path, Row, View};
use crate::state::{AppState, DocPayload};

/// The bytes a conversation body, a text table or a sounds body is read to.
const BODY_LIMIT: u64 = 64 << 20;
/// A change set that registers languages is a few kilobytes: a longer XML body is not read for one.
const CHANGE_SET_LIMIT: u64 = 1 << 20;
/// The language the texts of a table opened by hand are kept under: its archive is not looked at.
const OPENED: &str = "";
/// The bits of a stream table's word that are the stream's id.
const STREAM_ID: u32 = 0x1FFF_FFFF;

/// What the dialogue view shows: a speaker's initials, a text a label or a subtitle holds, and
/// the language of the subtitles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Filter {
    pub speaker: String,
    pub text: String,
    pub language: String,
}

/// The lines found so far and what joins them to their texts and their audio.
#[derive(Default)]
pub(crate) struct Lines {
    dialogue: Dialogue,
    by_label: BTreeMap<u32, DialogueLine>,
    /// Each line's label hash, in the order of its key and number.
    ordered: Vec<u32>,
    /// The label hash of the line each audio stream speaks.
    by_stream: BTreeMap<u32, u32>,
    /// The texts kept of each language: of a line's label, and of a key a view asked for.
    texts: BTreeMap<String, BTreeMap<u32, String>>,
    /// Keys that are no line's label whose texts are kept: a radio station's key names it, and
    /// a track's id keys its title and its artist.
    wanted: BTreeSet<u32>,
    /// The radio track ids the markers of each stream state, in the order of their positions.
    track_ids: BTreeMap<u32, Vec<u32>>,
    /// The keys of the stations of the music bodies opened, and the name found of each.
    stations: BTreeSet<u32>,
    station_names: BTreeMap<u32, String>,
    /// The languages a change set registers text archives for, in its order.
    registered: Vec<String>,
    /// The most language archives one scanned file held when the scans were last indexed.
    places: usize,
    sounds: BTreeMap<u32, StreamedSound>,
    /// The archives of `containers`, and the archive and offset of the container of each stream.
    archives: Vec<PathBuf>,
    containers: BTreeMap<u32, (usize, u64)>,
    /// How the last index ended.
    pub said: Option<Result<String, String>>,
    pub filter: Filter,
    /// The lines the filter keeps, and the filter and the state of the lines they were kept for.
    shown: Vec<u32>,
    shown_for: Option<(Filter, u64)>,
    changes: u64,
}

type RadioResults = BTreeMap<PathBuf, Arc<Result<Radio, String>>>;

/// Per-session dialogue, radio and RBF0 strict-note caches.
#[derive(Clone, Default)]
pub(super) struct DialogueCache {
    lines: Arc<Mutex<Lines>>,
    notes: Arc<Mutex<BTreeMap<PathBuf, String>>>,
    found: Arc<Mutex<BTreeMap<PathBuf, (usize, LanguageArchives)>>>,
    radios: Arc<Mutex<RadioResults>>,
    asked: Arc<Mutex<Option<(PathBuf, u32)>>>,
    indexing: Arc<Mutex<Option<Indexing>>>,
}

pub(crate) fn lines(audio: &AudioSession) -> MutexGuard<'_, Lines> {
    audio
        .dialogue
        .lines
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// A language archive's place among its file's, as a table with no registered name is told.
fn place(ordinal: usize) -> String {
    format!("#{}", ordinal + 1)
}

/// The language of a table of the language archive `ordinal` of a file that holds `of`: its
/// registered name where as many are registered, else the archive's place.
fn language_of(registered: &[String], ordinal: usize, of: usize) -> String {
    match registered.get(ordinal) {
        Some(name) if of == registered.len() => name.clone(),
        _ => place(ordinal),
    }
}

impl Lines {
    /// Reads the lines again from the conversation bodies added.
    fn refresh(&mut self) {
        let mut found: Vec<DialogueLine> = self.dialogue.lines().collect();
        self.by_stream = (found.iter())
            .map(|l| (l.stream_id(), l.label_hash()))
            .collect();
        self.by_label = found.drain(..).map(|l| (l.label_hash(), l)).collect();
        let mut ordered: Vec<&DialogueLine> = self.by_label.values().collect();
        ordered.sort_by(|a, b| (&a.key, a.number).cmp(&(&b.key, b.number)));
        self.ordered = ordered.iter().map(|l| l.label_hash()).collect();
        self.changes += 1;
    }

    pub fn count(&self) -> usize {
        self.by_label.len()
    }

    pub fn line(&self, label: u32) -> Option<&DialogueLine> {
        self.by_label.get(&label)
    }

    /// The languages a view offers: those registered, else each place a scanned file held, then
    /// any other whose texts are kept.
    pub fn languages(&self) -> Vec<String> {
        let mut out = self.registered.clone();
        if out.is_empty() {
            out.extend((0..self.places).map(place));
        }
        for kept in self.texts.keys() {
            if kept != OPENED && !out.contains(kept) {
                out.push(kept.clone());
            }
        }
        out
    }

    /// The language read where none is picked: the first registered, else the first archive's.
    pub fn first_language(&self) -> String {
        (self.registered.first().cloned()).unwrap_or_else(|| place(0))
    }

    /// Whether texts of `language` are kept.
    pub fn holds(&self, language: &str) -> bool {
        self.texts.contains_key(language)
    }

    /// The text of `key` in `language`, else in a table opened by hand.
    pub fn text(&self, key: u32, language: &str) -> Option<&str> {
        ([language, OPENED].iter())
            .find_map(|language| self.texts.get(*language)?.get(&key))
            .map(String::as_str)
    }

    /// The text of `key` in the first language that holds one, the registered ones first.
    fn any_text(&self, key: u32) -> Option<&str> {
        let registered = self.registered.iter().filter_map(|l| self.texts.get(l));
        (registered.chain(self.texts.values()))
            .find_map(|texts| texts.get(&key))
            .map(String::as_str)
    }

    pub fn sound(&self, key: u32) -> Option<&StreamedSound> {
        self.sounds.get(&key)
    }

    /// The ids of the radio tracks `sound` plays, as its streams' markers state them: one for a
    /// track, several for a mix, none where no marker states one.
    pub fn track_ids(&self, sound: &StreamedSound) -> &[u32] {
        let mut streams = sound.streams();
        streams
            .find_map(|id| self.track_ids.get(&(id & STREAM_ID)))
            .map_or(&[][..], |ids| ids.as_slice())
    }

    /// The name of the station `key` found among the names harvested and the stations' texts.
    pub fn station_name(&self, key: u32) -> Option<&str> {
        self.station_names.get(&key).map(String::as_str)
    }

    /// The archive and offset of the audio container that holds `stream`.
    pub fn container(&self, stream: u32) -> Option<(&Path, u64)> {
        let (archive, at) = self.containers.get(&(stream & STREAM_ID))?;
        Some((self.archives.get(*archive)?.as_path(), *at))
    }

    /// The label hashes of the lines the filter kept when [`Self::filter_lines`] last ran.
    pub fn shown(&self) -> &[u32] {
        &self.shown
    }

    /// Keeps the lines the filter keeps, in order, again where the filter or the lines changed.
    pub fn filter_lines(&mut self) {
        let key = (self.filter.clone(), self.changes);
        if self.shown_for.as_ref() != Some(&key) {
            let speaker = self.filter.speaker.trim().to_ascii_uppercase();
            let text = self.filter.text.trim().to_lowercase();
            let keeps = |hash: &u32| {
                let Some(line) = self.by_label.get(hash) else {
                    return false;
                };
                if !speaker.is_empty() && line.speaker() != Some(speaker.as_str()) {
                    return false;
                }
                let held = |t: &str| t.to_lowercase().contains(&text);
                text.is_empty()
                    || held(line.label.as_str())
                    || self.text(*hash, &self.filter.language).is_some_and(held)
            };
            let shown: Vec<u32> = self.ordered.iter().copied().filter(keeps).collect();
            self.shown = shown;
            self.shown_for = Some(key);
        }
    }

    /// Keeps `texts` of `language`, beside those kept of it before.
    fn keep(&mut self, language: &str, texts: BTreeMap<u32, String>) {
        (self.texts.entry(language.to_string()).or_default()).extend(texts);
        self.changes += 1;
    }

    /// The keys whose texts are kept: each line's label and each key a view asked for.
    fn keys(&self) -> BTreeSet<u32> {
        (self.by_label.keys().chain(&self.wanted))
            .copied()
            .collect()
    }
}

/// Why the strict tree of each RBF0 body opened does not read, by the body's path.
fn notes(audio: &AudioSession) -> MutexGuard<'_, BTreeMap<PathBuf, String>> {
    audio
        .dialogue
        .notes
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// What opening the metadata body `find` at `path` adds. An RBF0 body is read as its strict
/// element tree, and where that fails the body still opens as the lenient reader's tree, under
/// a note; a PSO body's dialogue lines are kept.
pub(in crate::state) fn opened(
    audio: &AudioSession,
    path: &Path,
    find: &Rpf9ScanFind,
    bytes: &[u8],
) {
    let Rpf9BodyKind::Zlib(run) = find.kind else {
        return;
    };
    if run.content != Rpf9Content::Rbf {
        return note_body(audio, bytes);
    }
    match or_io::gta6::ui_tree::read(bytes) {
        Ok(_) => notes(audio).remove(path),
        Err(e) => notes(audio).insert(
            path.to_path_buf(),
            tr!(
                "The strict RBF0 reader does not read this body ({e}), so the tree shown is the lenient reader's alone",
                e = e
            ),
        ),
    };
}

/// Why the tree of the RBF0 body at `path` is the lenient reader's alone; `None` where the strict
/// reader reads it too.
pub(crate) fn strict_note(audio: &AudioSession, path: &Path) -> Option<String> {
    notes(audio).get(path).cloned()
}

/// Keeps the dialogue lines `body` states.
fn note_body(audio: &AudioSession, body: &[u8]) {
    let mut lines = lines(audio);
    if lines.dialogue.add(body) > 0 {
        lines.refresh();
    }
}

/// Keeps the text `table` holds of each line found so far and of each key a view asked for,
/// where none is kept yet.
pub(in crate::state) fn note_table(audio: &AudioSession, table: &TextTable) {
    let mut lines = lines(audio);
    let keys = lines.keys();
    let kept = lines.texts.entry(OPENED.to_string()).or_default();
    for (key, text) in subtitles_in(table, &keys) {
        kept.entry(key).or_insert_with(|| text.to_string());
    }
    lines.changes += 1;
}

/// The audio stream's name and the label of the line whose label hashes to `key`.
pub(crate) fn line_of(audio: &AudioSession, key: u32) -> Option<(String, String)> {
    let lines = lines(audio);
    let line = lines.by_label.get(&key)?;
    Some((line.wave(), line.label.clone()))
}

/// The comments an exported audio stream `stream` carries: none unless it speaks a line found.
pub(crate) fn comments(audio: &AudioSession, stream: u32) -> Vec<(String, String)> {
    let lines = lines(audio);
    let Some(hash) = lines.by_stream.get(&(stream & STREAM_ID)) else {
        return Vec::new();
    };
    let subtitle = lines.any_text(*hash);
    (lines.by_label.get(hash)).map_or_else(Vec::new, |line| line.comments(subtitle))
}

/// The language of the text table opened at `path` from a scan: the one its language archive is
/// registered for, else that archive's place among its file's; `None` where no open scan of the
/// whole archive lists it in a language archive.
// The archives are found again only when the scan's list has grown.
pub(crate) fn table_language(state: &AppState, path: &Path) -> Option<String> {
    let archive = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    let at = u64::from_str_radix(stem.strip_prefix("0x")?, 16).ok()?;
    let scan = (state.documents.iter()).find_map(|d| match &d.payload {
        DocPayload::Rpf9(scan) if scan.start == 0 && scan.path == archive => Some(scan),
        _ => None,
    })?;
    let found = scan.found();
    let mut kept = state
        .gta6
        .audio
        .dialogue
        .found
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let known = kept.entry(archive.to_path_buf()).or_default();
    if known.0 != found.rows.len() {
        let bodies = found.rows.iter().filter_map(|row| match row {
            Row::Body(find) => Some((find.offset, Scanned::of(find))),
            Row::Missing { .. } => None,
        });
        *known = (found.rows.len(), LanguageArchives::of(bodies));
    }
    let ordinal = known.1.ordinal(at)?;
    Some(language_of(
        &lines(&state.gta6.audio).registered,
        ordinal,
        known.1.len(),
    ))
}

/// What a music body states of the radio: its stations and its tracks' texts.
pub(crate) struct Radio {
    pub stations: Vec<Station>,
    pub texts: BTreeMap<u32, TrackText>,
}

/// The radio of the music body `data` opened at `path`, read once; its stations' keys join the
/// keys whose texts are kept, since a station's key names it.
pub(crate) fn radio_of(
    gta6: &Gta6Session,
    path: &Path,
    data: &AudioData,
) -> Arc<Result<Radio, String>> {
    let mut radios = gta6
        .audio
        .dialogue
        .radios
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if let Some(radio) = radios.get(path) {
        return Arc::clone(radio);
    }
    let read = || -> Result<Radio, audio_radio::RadioError> {
        Ok(Radio {
            stations: audio_radio::stations(data)?,
            texts: audio_radio::track_texts(data)?,
        })
    };
    let read = read().map_err(|e| e.to_string());
    if let Ok(radio) = &read {
        let mut lines = lines(&gta6.audio);
        (lines.wanted).extend(radio.stations.iter().map(|s| s.key));
        (lines.stations).extend(radio.stations.iter().map(|s| s.key));
        // The index names the stations from the names harvested, which the first ask starts reading.
        crate::state::gta6_names::vocabulary(&gta6.install);
    }
    let radio = Arc::new(read);
    radios.insert(path.to_path_buf(), Arc::clone(&radio));
    radio
}

/// The stream a view asked to hear, by the path its audio container opens under.
fn asked(audio: &AudioSession) -> MutexGuard<'_, Option<(PathBuf, u32)>> {
    audio
        .dialogue
        .asked
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// The stream of the audio container opened at `path` that a view asked to hear, once: its
/// place among `rows`, where a row or one of its channels has the stream's id.
pub(crate) fn play_asked(
    audio: &AudioSession,
    path: &Path,
    rows: &[crate::audio::AwcStreamRow],
) -> Option<usize> {
    let mut asked = asked(audio);
    let stream = match asked.as_ref() {
        Some((container, stream)) if container == path => *stream,
        _ => return None,
    };
    *asked = None;
    let is = |id: u32| id & STREAM_ID == stream;
    (rows.iter())
        .find(|row| is(row.id) || row.opus_channels.iter().any(|c| is(c.0)))
        .map(|row| row.stream)
}

/// What the scan of one archive found that the index reads.
#[derive(Debug, Default, PartialEq, Eq)]
struct Archive {
    path: PathBuf,
    conversations: Vec<u64>,
    /// Each text table of a language archive, and that archive's place among the file's.
    tables: Vec<(u64, usize)>,
    /// How many language archives the file holds.
    languages: usize,
    change_sets: Vec<u64>,
    audio_data: Vec<u64>,
    /// Each audio container's offset, flags and stream count.
    containers: Vec<(u64, u16, u32)>,
}

impl Archive {
    fn of(path: &Path, rows: &[Row]) -> Self {
        let finds: Vec<&Rpf9ScanFind> = (rows.iter())
            .filter_map(|row| match row {
                Row::Body(find) => Some(&**find),
                Row::Missing { .. } => None,
            })
            .collect();
        let languages = LanguageArchives::of(finds.iter().map(|f| (f.offset, Scanned::of(f))));
        let mut out = Self {
            path: path.to_path_buf(),
            languages: languages.len(),
            ..Self::default()
        };
        for find in finds {
            let at = find.offset;
            match find.kind {
                Rpf9BodyKind::Awc { flags, streams, .. } => {
                    out.containers.push((at, flags, streams))
                }
                Rpf9BodyKind::Zlib(run) => match run.content {
                    Rpf9Content::Pso => out.conversations.push(at),
                    Rpf9Content::AudioData => out.audio_data.push(at),
                    Rpf9Content::TextTable => {
                        out.tables.extend(languages.ordinal(at).map(|n| (at, n)))
                    }
                    Rpf9Content::Xml
                        if find.inflated_len.is_none_or(|len| len <= CHANGE_SET_LIMIT) =>
                    {
                        out.change_sets.push(at)
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        out
    }

    /// The bodies an index reads of it, with the tables of one of its languages.
    fn bodies(&self) -> usize {
        self.conversations.len()
            + self.change_sets.len()
            + self.audio_data.len()
            + self.containers.len()
            + self.tables.len() / self.languages.max(1)
    }
}

/// An index of the open scans, running on a worker.
struct Indexing {
    cancel: Cancel,
    progress: Progress,
}

fn indexing(audio: &AudioSession) -> MutexGuard<'_, Option<Indexing>> {
    audio
        .dialogue
        .indexing
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

/// Whether an index is running.
pub(crate) fn running(audio: &AudioSession) -> bool {
    indexing(audio).is_some()
}

/// The index still running, as the job list draws it.
pub(in crate::state) fn job(audio: &AudioSession) -> Option<RunningJob> {
    let indexing = indexing(audio);
    let run = indexing.as_ref()?;
    Some(RunningJob {
        kind: JobKind::AudioLinks,
        doing: tr!("Indexing the dialogue, texts and radio streams of the open GTA VI scans")
            .to_string(),
        fraction: Some(run.progress.snapshot().fraction()),
        detail: String::new(),
        stopping: run.cancel.is_set(),
    })
}

/// Ask the index to stop.
pub(in crate::state) fn stop(audio: &AudioSession) {
    if let Some(run) = indexing(audio).as_ref() {
        run.cancel.set();
    }
}

/// How far an index is, and whether it was asked to stop.
struct Steps<'a> {
    done: u64,
    total: u64,
    cancel: &'a Cancel,
    progress: &'a Progress,
}

impl Steps<'_> {
    /// One more body read; `Err` once a stop is asked.
    fn step(&mut self) -> Result<(), String> {
        if self.cancel.is_set() {
            return Err(tr!("Stopped before it finished").to_string());
        }
        self.progress.reached(self.done.min(self.total), self.total);
        self.done += 1;
        Ok(())
    }
}

/// Reads what `archives` hold into the lines: the languages a change set registers, every
/// conversation body's lines, the sounds bodies' streamed sounds, the container of each stream,
/// the track ids the radio's streams state, the texts of `language` of the lines and of the keys
/// asked for, and the stations' names. Says what it kept.
fn index(
    gta6: &Gta6Session,
    archives: &[Archive],
    language: Option<String>,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<String, String> {
    let audio = &gta6.audio;
    let mut steps = Steps {
        done: 0,
        total: archives.iter().map(|a| a.bodies() as u64).sum(),
        cancel,
        progress,
    };
    let open = |a: &Archive| File::open(&a.path).map_err(|e| format!("{}: {e}", a.path.display()));

    if lines(audio).registered.is_empty() {
        'archives: for archive in archives {
            let file = open(archive)?;
            for &at in &archive.change_sets {
                steps.step()?;
                let Ok((_, bytes)) = read_rpf9_body(&file, at, CHANGE_SET_LIMIT) else {
                    continue;
                };
                let names = registered(&String::from_utf8_lossy(&bytes));
                if !names.is_empty() {
                    lines(audio).registered = names;
                    break 'archives;
                }
            }
        }
    }

    let mut bodies = 0;
    for archive in archives {
        let file = open(archive)?;
        for &at in &archive.conversations {
            steps.step()?;
            if let Ok((_, bytes)) = read_rpf9_body(&file, at, BODY_LIMIT) {
                bodies += usize::from(lines(audio).dialogue.add(&bytes) > 0);
            }
        }
        for &at in &archive.audio_data {
            steps.step()?;
            let Ok((_, bytes)) = read_rpf9_body(&file, at, BODY_LIMIT) else {
                continue;
            };
            // Only a sounds body is parsed: the others are as large and hold no streamed sound.
            let schema = bytes.first_chunk::<4>().map(|w| u32::from_le_bytes(*w));
            if schema.and_then(AudioDataKind::of_schema) != Some(AudioDataKind::Sounds) {
                continue;
            }
            let read = AudioData::read(&bytes).map_err(|e| e.to_string());
            match read.and_then(|d| audio_radio::streamed_sounds(&d).map_err(|e| e.to_string())) {
                Ok((sounds, _)) => lines(audio).sounds.extend(sounds),
                Err(e) => tracing::warn!(path = %archive.path.display(), at, "{e}"),
            }
        }
    }

    // ponytail: every stream id of the open scans is held at once, some tens of megabytes for
    // an install; a second pass over the stream tables if that grows.
    let mut held: HashMap<u32, (usize, u64)> = HashMap::new();
    let mut files = Vec::with_capacity(archives.len());
    for (n, archive) in archives.iter().enumerate() {
        let file = open(archive)?;
        for &(at, flags, streams) in &archive.containers {
            steps.step()?;
            let Ok(words) = crate::state::gta6_audio_links::stream_words(&file, at, flags, streams)
            else {
                continue;
            };
            for id in words.iter().map(|w| w & STREAM_ID) {
                held.entry(id).or_insert((n, at));
            }
        }
        files.push(file);
    }
    // A line's number is settled by the streams that exist before its stream is looked for.
    let sounds: BTreeSet<u32> = {
        let mut lines = lines(audio);
        lines.dialogue.settle(|id| held.contains_key(&id));
        lines.refresh();
        let streams = lines.sounds.values().flat_map(|s| s.streams());
        streams.map(|id| id & STREAM_ID).collect()
    };
    let radio: BTreeSet<(usize, u64)> = (sounds.iter())
        .filter_map(|id| held.get(id).copied())
        .collect();
    let mut track_ids = BTreeMap::new();
    for (n, at) in radio {
        steps.step()?;
        let Ok(found) = or_io::awc::read_markers(&files[n], at) else {
            continue;
        };
        for (id, markers) in found {
            let ids = or_io::awc::track_ids(&markers);
            if !ids.is_empty() {
                track_ids.insert(id & STREAM_ID, ids);
            }
        }
    }
    {
        let mut lines = lines(audio);
        let keys = (track_ids.values().flatten())
            .flat_map(|id| <[u32; 2]>::from(audio_radio::track_text_keys(*id)));
        lines.wanted.extend(keys);
        lines.track_ids = track_ids;
    }

    let (registered, keys) = {
        let lines = lines(audio);
        (lines.registered.clone(), lines.keys())
    };
    let language = language.unwrap_or_else(|| lines(audio).first_language());
    let (mut tables, mut kept) = (0, BTreeMap::new());
    for archive in archives {
        let file = open(archive)?;
        for &(at, ordinal) in &archive.tables {
            if language_of(&registered, ordinal, archive.languages) != language {
                continue;
            }
            steps.step()?;
            let Ok((find, bytes)) = read_rpf9_body(&file, at, BODY_LIMIT) else {
                continue;
            };
            let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
                resource: Some(resource),
                ..
            }) = find.kind
            else {
                continue;
            };
            let Ok((table, _)) = or_io::gta6::text::read(resource.sections(&bytes).0) else {
                continue;
            };
            tables += 1;
            kept.extend(subtitles_in(&table, &keys).map(|(key, text)| (key, text.to_string())));
        }
    }
    let texts = kept.len();

    let wanted: BTreeSet<u32> = {
        let lines = lines(audio);
        let sounds = lines.sounds.values().flat_map(|s| s.streams());
        (lines.by_stream.keys().copied().chain(sounds))
            .map(|id| id & STREAM_ID)
            .collect()
    };
    let containers: BTreeMap<u32, (usize, u64)> = (wanted.iter())
        .filter_map(|id| Some((*id, *held.get(id)?)))
        .collect();

    // A station is named by a name harvested or by the name its own text gives it.
    let stations = lines(audio).stations.clone();
    let named: Vec<String> = (stations.iter())
        .filter_map(|key| kept.get(key))
        .map(|text| audio_radio::name_of_text(&plain(text)))
        .collect();
    let vocabulary = crate::state::gta6_names::vocabulary(&gta6.install);
    let known = vocabulary.names().chain(named.iter().map(String::as_str));
    let station_names = audio_radio::station_names(&stations, known);

    let mut lines = lines(audio);
    lines.keep(&language, kept);
    lines.places = archives.iter().map(|a| a.languages).max().unwrap_or(0);
    lines.archives = archives.iter().map(|a| a.path.clone()).collect();
    let streams = containers.len();
    lines.containers = containers;
    lines.station_names = station_names;
    if lines.filter.language.is_empty() {
        lines.filter.language = language.clone();
    }
    Ok(tr!(
        "{lines} dialogue lines in {bodies} conversation bodies; {texts} texts of the language {language} kept from {tables} text tables; {streams} audio streams found in the audio containers of the open scans",
        lines = lines.count(),
        bodies = bodies,
        texts = texts,
        language = language,
        tables = tables,
        streams = streams
    ))
}

impl AppState {
    /// Index the open scans of whole GTA VI archives on a worker: their dialogue lines, the
    /// texts of `language` (the first registered where `None`), and the audio container of each
    /// line's and each streamed sound's stream.
    pub(crate) fn index_gta6_dialogue(&mut self, language: Option<String>) -> Result<(), String> {
        if running(&self.gta6.audio) {
            return Ok(());
        }
        let archives: Vec<Archive> = (self.documents.iter())
            .filter_map(|d| match &d.payload {
                DocPayload::Rpf9(scan) if scan.start == 0 => {
                    Some(Archive::of(&scan.path, &scan.found().rows))
                }
                _ => None,
            })
            .collect();
        if archives.is_empty() {
            return Err(tr!("Open the scan of a GTA VI archive first: the index reads the conversation bodies, text tables, sounds and audio containers the open scans found.").to_string());
        }
        let (cancel, progress) = (Cancel::new(), Progress::new());
        *indexing(&self.gta6.audio) = Some(Indexing {
            cancel: cancel.clone(),
            progress: progress.clone(),
        });
        lines(&self.gta6.audio).said = None;
        let gta6 = self.gta6.clone();
        std::thread::spawn(move || {
            // A panic still ends the job, or the views wait on it for ever.
            let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                index(&gta6, &archives, language, &cancel, &progress)
            }))
            .unwrap_or_else(|_| Err(tr!("It stopped on an internal error").to_string()));
            lines(&gta6.audio).said = Some(said);
            *indexing(&gta6.audio) = None;
        });
        Ok(())
    }

    /// Open the audio container that holds `stream` from the scan that lists it, and play the
    /// stream once the container has opened.
    pub(crate) fn play_gta6_stream(&mut self, stream: u32) {
        let held = lines(&self.gta6.audio)
            .container(stream)
            .map(|(a, at)| (a.to_path_buf(), at));
        let Some((archive, container)) = held else {
            self.show_error_toast(tr!("No audio container of the indexed scans holds this stream: index the open scans with the scan of its archive open."));
            return;
        };
        *asked(&self.gta6.audio) = Some((
            body_path(&archive, container, View::Audio),
            stream & STREAM_ID,
        ));
        self.open_gta6_stream(&archive, container, stream);
    }
}

#[cfg(test)]
mod tests;
