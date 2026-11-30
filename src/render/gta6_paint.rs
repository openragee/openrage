//! A GTA VI vehicle's paint as the game hands it to a pixel program: a table that turns a vertex's
//! surface id into a record's number, a record a surface, and three paint records a surface.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use or_cli::{Gta6Feed as Filled, Gta6ShadingPass};
use or_renderer::game_shaders::meshlets::Feed;

/// The game's names of the buffers filled here.
const IDS: u32 = 0x6437_8121;
const PAINTS: u32 = 0x025B_5B12;
const SECONDS: u32 = 0x0FE0_DE3C;
/// A tyre's record, one an instance.
const TYRES: u32 = 0x9EFA_1CC8;
/// A draw's own record, and its bytes.
const DRAW: u32 = 0x3D71_7C13;
const DRAW_STRIDE: u32 = 68;

/// The surface ids a vertex can name.
const COUNT: usize = 256;
/// The bytes of a paint record. A surface's own record of 100 bytes is left at nought, which is
/// a plain surface and a pane of glass no part tints, as a stock window's is.
const PAINT: usize = 76;
/// Where a paint record holds its colour, red lowest, and its metal and roughness, each twice:
/// the two ends a map of the drawable mixes.
const COLOUR: usize = 16;
const FINISH: usize = 24;
/// Where a paint record holds its clear coat: the coat's strength, then its roughness, of 255.
/// The pixel program writes a surface whose strength is not nought as one under a coat.
// The program's answer to the two bytes is measured; that the build's finish items state them
// as their two coat members is an estimate.
const COAT: usize = 60;
/// Where a paint record holds its flake: how many of the paint's cells hold one, how large a
/// cell is, and how far a flake tilts from the surface, of 255. The pixel program turns the
/// normal of a cell that holds one, and samples no map for it.
const FLAKE: usize = 64;
/// A vehicle's own record, and where it holds what scales the place a flake's cell is found by.
const VEHICLE: u32 = 0xA86A_5F60;
const VEHICLE_BYTES: usize = 1024;
const FLAKE_SCALE: usize = 956;

/// A vehicle's record at rest but for the scale of its flake's cells.
// ponytail: one, an estimate: at nought every pixel falls in one cell and no flake shows; the
// game's own value is not read.
fn vehicle() -> Vec<u8> {
    let mut record = vec![0u8; VEHICLE_BYTES];
    record[FLAKE_SCALE..FLAKE_SCALE + 4].copy_from_slice(&1f32.to_le_bytes());
    record
}

/// A painted panel's roughness, of 255.
// ponytail: one roughness for every paint and one for chrome; the finish's own row is not read.
const ROUGH: u8 = 0x8C;
const CHROME: ([u8; 3], u8) = ([190, 190, 195], 0x18);

/// The colour of each surface id of each model drawn, by the model's name, where a run gave them.
type Painted = HashMap<String, Arc<Vec<[u8; 3]>>>;
static PAINTED: Mutex<Option<Painted>> = Mutex::new(None);

/// The finish of a surface as its paint record holds it: its metal at the two ends a map of
/// the drawable mixes, then its roughness at the two, then its clear coat's strength and
/// roughness, then its flake's amount, size and tilt, of 255.
pub(crate) type Finish = [u8; 9];

/// The finish of each surface id of each model drawn, where the build's tables state one.
type Finished = HashMap<String, Arc<Vec<Option<Finish>>>>;
static FINISHED: Mutex<Option<Finished>> = Mutex::new(None);

/// Have the models drawn from now on finished as `finishes` state, a surface id each, by the
/// model's name; an id with none keeps the finish the editor gives its kind of model.
pub(crate) fn finish_with(finishes: HashMap<String, Vec<Option<Finish>>>) {
    let finishes = finishes
        .into_iter()
        .map(|(name, ids)| (name, Arc::new(ids)));
    *FINISHED.lock().unwrap_or_else(|p| p.into_inner()) = Some(finishes.collect());
}

/// Have the models drawn from now on painted with `colours`: one a surface id, by the model's name.
pub(crate) fn paint_with(colours: HashMap<String, Vec<[u8; 3]>>) {
    let colours = colours.into_iter().map(|(name, ids)| (name, Arc::new(ids)));
    *PAINTED.lock().unwrap_or_else(|p| p.into_inner()) = Some(colours.collect());
}

/// The table of surface ids: each id names the record of its own number, from a base of nought.
fn ids() -> Vec<u8> {
    let table = (0..COUNT as u32).chain([0]);
    table.flat_map(u32::to_le_bytes).collect()
}

/// A tyre's records at rest: 112 bytes an instance, floats.
///
/// ⚠ A tyre is drawn only where the radius at +20 is past the one at +16: at nought its mesh stage
/// takes every vertex to the wheel's middle and the tyre is a point. The float at +28 divides
/// the radii where the tyre is squashed, which a record whose +80 is nought never is.
fn tyres() -> Vec<u8> {
    let mut record = [0u8; 112];
    record[20..24].copy_from_slice(&1f32.to_le_bytes());
    record[28..32].copy_from_slice(&1f32.to_le_bytes());
    record.repeat(COUNT)
}

/// The dwords of `table`'s ids, one at the start of each stride of a draw's record.
fn spread(table: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; COUNT * DRAW_STRIDE as usize];
    for (id, entry) in table.as_chunks::<4>().0.iter().take(COUNT).enumerate() {
        bytes[id * DRAW_STRIDE as usize..][..4].copy_from_slice(entry);
    }
    bytes
}

/// The records a vertex's second byte names, each of which adds to the two top bytes of the word
/// the mesh stage hands the pixel stage.
///
/// ⚠ At nought those bytes are 0xFF and 0xFF, which makes the word a float that is no number: a
/// device hands on one such float for another, and the surface id in its low byte is lost. One
/// added to each takes them to 0x40 and nought, a float that is a number, and the pixel stage
/// takes a byte under 0xFF as it takes 0xFF while the vehicle's record is at nought.
fn seconds() -> Vec<u8> {
    let mut record = [0u8; 16];
    record[12] = 0x41;
    record[13] = 0x01;
    record.repeat(COUNT)
}

/// The metal and the roughness, of 255, of the surfaces of the model named `model` that are no chrome.
// ponytail: by the model's name; a wheel's own finish rows are not read.
fn finish_of(model: &str) -> (u8, u8) {
    match model {
        tyre if tyre.starts_with("tyre") => (0, 0xF0),
        rim if rim.starts_with("rim") => (255, 0x60),
        _ => (0, ROUGH),
    }
}

/// The paint records of `colours`: three a surface id, the first of which is the paint. A
/// surface is finished as `finishes` state it, else `plain` is the metal and the roughness of
/// one that is no chrome.
fn paints(colours: &[[u8; 3]], finishes: &[Option<Finish>], plain: (u8, u8)) -> Vec<u8> {
    let mut bytes = vec![0; 3 * COUNT * PAINT];
    for (id, colour) in colours.iter().take(COUNT).enumerate() {
        let record = &mut bytes[3 * id * PAINT..][..PAINT];
        // The bytes are linear light, as the game's own colours are stated, and a colour of
        // nought is the record's way of naming a palette: black is written as near it.
        let stated = colour.map(|channel| channel.max(1));
        record[COLOUR..COLOUR + 3].copy_from_slice(&stated);
        let (metal, rough) = match *colour == CHROME.0 {
            true => (255, CHROME.1),
            false => plain,
        };
        let stated = finishes.get(id).copied().flatten();
        let finish = stated.unwrap_or([metal, metal, rough, rough, 0, 0, 0, 0, 0]);
        record[FINISH..FINISH + 4].copy_from_slice(&finish[..4]);
        record[COAT..COAT + 2].copy_from_slice(&finish[4..6]);
        record[FLAKE..FLAKE + 3].copy_from_slice(&finish[6..]);
    }
    bytes
}

/// Fill what `pass` reads of a vehicle's paint from the colours [`paint_with`] kept for the model
/// named `name`; nothing where none is kept, which leaves each buffer as the editor leaves what
/// only the game fills.
pub(crate) fn fill(pass: &Gta6ShadingPass, name: &str, feeds: &mut BTreeMap<(u32, u32), Feed>) {
    let model = super::gta6_drawable::model_name(name).to_ascii_lowercase();
    let painted = PAINTED.lock().unwrap_or_else(|p| p.into_inner());
    let Some(colours) = painted.as_ref().and_then(|all| all.get(&model)).cloned() else {
        return;
    };
    drop(painted);
    let finished = FINISHED.lock().unwrap_or_else(|p| p.into_inner());
    let finishes = finished.as_ref().and_then(|all| all.get(&model)).cloned();
    drop(finished);
    let finishes = finishes.as_deref().map_or(&[][..], Vec::as_slice);
    for fed in pass.mesh.feeds.iter().chain(&pass.pixel.feeds) {
        let bytes = match fed.feed {
            Filled::Zero(Some(IDS)) => ids(),
            Filled::Zero(Some(PAINTS)) => paints(&colours, finishes, finish_of(&model)),
            Filled::Zero(Some(SECONDS)) => seconds(),
            Filled::Zero(Some(TYRES)) => tyres(),
            Filled::Zero(Some(VEHICLE)) => vehicle(),
            // A skinned mesh stage reads the table of ids through its draw's own record, an
            // entry every stride of that record.
            Filled::Zero(Some(DRAW)) if fed.header == Some(DRAW_STRIDE) => spread(&ids()),
            _ => continue,
        };
        let bytes = super::gta6_meshlets::headed(fed.header, &bytes);
        feeds.insert((fed.group, fed.binding), Feed::Bytes(bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_names_its_own_record_and_its_first_paint_record_holds_its_colour() {
        let table = ids();
        assert_eq!(table.len(), 4 * COUNT + 4);
        assert_eq!(table[4 * 7..4 * 8], 7u32.to_le_bytes());
        assert_eq!(table[4 * COUNT..], [0; 4], "the base of the draw");

        let stated = [None, None, Some([1, 2, 3, 4, 5, 6, 7, 8, 9])];
        let records = paints(
            &[[255, 128, 0], CHROME.0, [9, 9, 9]],
            &stated,
            finish_of("granger"),
        );
        // A finish the build states is the record's, whatever the model.
        assert_eq!(records[6 * PAINT + FINISH..][..4], [1, 2, 3, 4]);
        assert_eq!(records[6 * PAINT + COAT..][..8], [5, 6, 0, 0, 7, 8, 9, 0]);
        let scale = &vehicle()[FLAKE_SCALE..FLAKE_SCALE + 4];
        assert_eq!(scale, 1f32.to_le_bytes(), "or no flake shows");
        assert_eq!(
            records[COAT..COAT + 4],
            [0; 4],
            "no coat where none is stated"
        );
        assert_eq!(records.len(), 3 * COUNT * PAINT);
        // Black in a channel is written as one: a colour of nought names a palette.
        assert_eq!(records[COLOUR..COLOUR + 4], [255, 128, 1, 0]);
        assert_eq!(records[FINISH..FINISH + 4], [0, 0, ROUGH, ROUGH]);
        let chrome = &records[3 * PAINT..][..PAINT];
        assert_eq!(chrome[FINISH..FINISH + 4], [255, 255, CHROME.1, CHROME.1]);
        // The second and third records of an id, and every id given no colour, stay at nought.
        assert!(records[PAINT..3 * PAINT].iter().all(|byte| *byte == 0));
        assert!(records[9 * PAINT..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_skinned_stage_finds_each_id_at_the_start_of_a_stride_of_its_draw_s_record() {
        let spread = spread(&ids());
        let stride = DRAW_STRIDE as usize;
        assert_eq!(spread.len(), COUNT * stride);
        assert_eq!(spread[9 * stride..][..4], 9u32.to_le_bytes());
        assert!(spread[9 * stride + 4..10 * stride].iter().all(|b| *b == 0));
    }

    #[test]
    fn a_tyre_s_record_states_a_radius_past_its_inner_one_and_a_finish_goes_by_the_model() {
        let tyres = tyres();
        let float = |at: usize| f32::from_le_bytes(tyres[at..at + 4].try_into().unwrap());
        assert!(float(112 + 20) > float(112 + 16), "or the tyre is a point");
        assert_eq!(float(112 + 28), 1.0, "what divides the radii");
        assert_eq!(finish_of("tyre_sport_01"), (0, 0xF0));
        assert_eq!(finish_of("rim_sport_01"), (255, 0x60));
        assert_eq!(finish_of("granger"), (0, ROUGH));
        // The word a mesh stage hands on is a float that is a number.
        assert_eq!(seconds()[12..14], [0x41, 0x01]);
    }
}
