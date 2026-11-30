use super::*;
use crate::gta6::audio_data::STAMP;

/// A body built item by item: an item's reference fields name a target's key, its wave fields a
/// bank and a wave.
struct Body {
    kind: AudioDataKind,
    data: Vec<u8>,
    index: Vec<(u32, u32)>,
    references: Vec<(u32, u32)>,
    reference_fields: Vec<u32>,
    wave_fields: Vec<u32>,
}

impl Body {
    fn new(kind: AudioDataKind) -> Self {
        Self {
            kind,
            data: STAMP.to_le_bytes().to_vec(),
            index: Vec::new(),
            references: Vec::new(),
            reference_fields: Vec::new(),
            wave_fields: Vec::new(),
        }
    }

    /// Adds `bytes` as the item of `key`, with a reference row to each `(offset, key)` of `rows`
    /// written at its offset, in ascending offsets, and a wave field at each offset of `waves`.
    fn item(&mut self, key: u32, mut bytes: Vec<u8>, rows: &[(usize, u32)], waves: &[usize]) {
        let start = self.data.len() as u32;
        for &(at, target) in rows {
            let row = match self.references.iter().position(|r| r.0 == target) {
                Some(row) => row,
                None => {
                    self.references.push((target, 2));
                    self.references.len() - 1
                }
            };
            bytes[at..at + 4].copy_from_slice(&(row as u32).to_le_bytes());
            self.reference_fields.push(start + at as u32 + 8);
        }
        self.wave_fields
            .extend(waves.iter().map(|at| start + *at as u32 + 8));
        self.index.push((key, start));
        self.data.extend(bytes);
    }

    fn done(self) -> AudioData {
        AudioData {
            schema: 0,
            kind: self.kind,
            data: self.data,
            groups: Vec::new(),
            group_hashes: Vec::new(),
            names: 0,
            name_bytes: 0,
            index: self.index,
            index_y: Vec::new(),
            hash_fields: Vec::new(),
            wave_fields: self.wave_fields,
            group_fields: Vec::new(),
            references: self.references,
            reference_fields: self.reference_fields,
        }
    }
}

fn put(bytes: &mut [u8], at: usize, word: u32) {
    bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
}

const STATION: u32 = 0x5747_0001;
const BAND: u32 = 7_000;
const LISTS: [u32; 2] = [0x1157_0001, 0x1157_0002];
const TRACKS: [u32; 3] = [0x7AC0_0001, 0x7AC0_0002, 0x7AC0_0003];
const SOUNDS: [u32; 3] = [0x50D0_0001, 0x50D0_0002, 0x50D0_0003];

/// A station of `lists` track lists, then `pairs` 8-byte entries and `extras` 12-byte entries.
fn station_bytes(lists: usize, pairs: usize, extras: usize) -> Vec<u8> {
    let mut bytes = vec![0x11; 64 + 12 * lists + 4 + 8 * pairs + 4 + 12 * extras];
    bytes[0] = STATION_CLASS;
    put(&mut bytes, 8, STATION);
    put(&mut bytes, 12, BAND);
    put(&mut bytes, 60, lists as u32);
    put(&mut bytes, 64 + 12 * lists, pairs as u32);
    put(&mut bytes, 64 + 12 * lists + 4 + 8 * pairs, extras as u32);
    bytes
}

fn list_bytes(tracks: usize) -> Vec<u8> {
    let mut bytes = vec![0x22; 76 + 4 * tracks];
    bytes[0] = TRACK_LIST_CLASS;
    put(&mut bytes, 72, tracks as u32);
    bytes
}

fn track_bytes() -> Vec<u8> {
    let mut bytes = vec![0x33; 20];
    bytes[0] = TRACK_CLASS;
    put(&mut bytes, 16, u32::MAX);
    bytes
}

/// A music body: one station of two lists, the first of two tracks and the second of one.
fn music() -> Body {
    let mut body = Body::new(AudioDataKind::Music);
    for (track, sound) in TRACKS.iter().zip(SOUNDS) {
        body.item(*track, track_bytes(), &[(12, sound)], &[]);
    }
    body.item(
        LISTS[0],
        list_bytes(2),
        &[(76, TRACKS[0]), (80, TRACKS[1])],
        &[],
    );
    body.item(LISTS[1], list_bytes(1), &[(76, TRACKS[2])], &[]);
    let rows = [(64, LISTS[0]), (76, LISTS[1])];
    body.item(STATION, station_bytes(2, 1, 1), &rows, &[]);
    body
}

fn track(key: u32, sound: u32) -> Track {
    Track {
        key,
        sound: Some(sound),
        text: None,
    }
}

#[test]
fn a_station_lists_its_track_lists_and_their_tracks_in_order() {
    // A list's flags are the word after its class byte, which the fixture fills.
    let list = |key: u32, tracks: Vec<Track>| TrackList {
        key,
        flags: Some(0x2222_2222),
        category: None,
        tracks: Some(tracks),
    };
    let want = Station {
        key: STATION,
        flags: 0x1111_1111,
        band: BAND,
        lists: vec![
            list(
                LISTS[0],
                vec![track(TRACKS[0], SOUNDS[0]), track(TRACKS[1], SOUNDS[1])],
            ),
            list(LISTS[1], vec![track(TRACKS[2], SOUNDS[2])]),
        ],
    };
    assert_eq!(stations(&music().done()), Ok(vec![want]));
}
#[test]
fn a_station_that_leaves_its_layout_is_refused() {
    let refused = |station: Vec<u8>, rows: &[(usize, u32)]| {
        let mut body = music();
        // The station is the last item: another takes its place.
        let start = body.index.pop().expect("the station").1 as usize;
        body.reference_fields.retain(|f| (*f as usize) < start + 8);
        body.data.truncate(start);
        body.item(STATION, station, rows, &[]);
        stations(&body.done()).expect_err("refused")
    };
    let rows = [(64, LISTS[0]), (76, LISTS[1])];
    let intact = station_bytes(2, 1, 1);

    let mut other_key = intact.clone();
    put(&mut other_key, 8, STATION + 1);
    let why = refused(other_key, &rows).to_string();
    assert!(why.contains("its own key"), "{why}");

    let mut too_many = intact.clone();
    put(&mut too_many, 60, 200);
    let why = refused(too_many, &rows).to_string();
    assert!(why.contains("counts 200 entries at +60"), "{why}");

    let mut pairs = intact.clone();
    put(&mut pairs, 64 + 24, 9);
    let why = refused(pairs, &rows).to_string();
    assert!(why.contains("counts 9 entries at +88"), "{why}");

    // A list's word that the reference fields do not list is no row.
    let why = refused(intact, &rows[..1]).to_string();
    assert!(why.contains("no reference row at +76"), "{why}");
}
