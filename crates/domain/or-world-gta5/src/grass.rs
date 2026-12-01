//! The grass lists of a map as lists of the contract: each batch a node that is its box, and its
//! instances laid out as its file states them.
//!
//! ⚠ What a file states of an instance is read by the members its own type table names: a place
//! inside the batch's box as three 16-bit shares of it, the ground's normal as two bytes, a colour
//! as three, a scale as one and how shaded it is as one. The game's own grass programs turn those
//! into a tuft ([`GrassList::raw_instances`] lays them as those programs read them). A plain mode
//! stands an instance upright and unturned, at a size that is a share of the way from the first
//! to the second number of the batch's `ScaleRange`, which is not measured against the game.

use crate::field;
use crate::keys;
use glam::Vec3;
use or_io::literal_string_hash;
use or_io::meta::{MetaInstance, Value};

const POSITION: u32 = literal_string_hash(b"Position");
const COLOR: u32 = literal_string_hash(b"Color");
const SCALE: u32 = literal_string_hash(b"Scale");
const SCALE_RANGE: u32 = literal_string_hash(b"ScaleRange");
const NORMAL_X: u32 = literal_string_hash(b"NormalX");
const NORMAL_Y: u32 = literal_string_hash(b"NormalY");
const AO: u32 = literal_string_hash(b"Ao");
const ORIENT_TO_TERRAIN: u32 = literal_string_hash(b"OrientToTerrain");

/// The variables of a grass program the game sets for a batch: the lowest corner of its box and the box's size, the range of its sizes, where the player stands with how far an instance leans to the ground in the fourth number, what its coverage is multiplied by, and the turns and sizes every batch shares.
pub const AABB_MIN: &str = "vecBatchAabbMin";
pub const AABB_DELTA: &str = "vecBatchAabbDelta";
pub const SIZES: &str = "gScaleRange";
pub const PLAYER_AND_LEAN: &str = "vecPlayerPos";
pub const COVERAGE_SCALE: &str = "gAlphaToCoverageScale";
pub const SHARED_VARS: &str = "gInstanceVars";
/// The variables a frame gives every batch: two numbers of a fade by distance the game leaves off, then the clock the blades move by; and how far the wind leans them.
pub const FADE_AND_TIMER: &str = "fadeAlphaDistUmTimer";
pub const WIND_BENDING: &str = "gWindBendingGlobals";
/// The buffer a grass program reads a batch's instances from, and the one it reads the instances a cull kept from where it is told one ran.
pub const RAW_INSTANCES: &str = "RawInstanceBuffer";
pub const KEPT_INSTANCES: &str = "InstanceBuffer";

/// What [`FADE_AND_TIMER`] holds `seconds` into the game's clock: no fade by distance, and the clock as an angle.
pub fn fade_and_timer(seconds: f32) -> [f32; 4] {
    [0.0, 1.0, std::f32::consts::TAU * seconds, 0.0]
}

/// The bytes of one instance as the game's grass programs read it.
pub const RAW_INSTANCE: usize = 16;
/// How many turns and sizes the instances of every batch share, an instance taking the one its number picks.
pub const SHARED: usize = 8;
/// The rows of the shared buffer one of them takes.
pub const SHARED_ROWS: usize = 3;

/// The most a share of a batch's box counts to.
const WHOLE: f32 = 65535.0;

/// One instance of a grass list as its file packs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packed {
    /// Its place as shares of the batch's box, along x, y and z.
    pub position: [u16; 3],
    /// The first two parts of the ground's normal under it, each from nought for minus one to 255 for one.
    pub normal: [u8; 2],
    /// Red, green and blue as a screen holds them.
    pub colour: [u8; 3],
    pub scale: u8,
    /// How much of the light from all around reaches it, of 255.
    pub ao: u8,
}

impl Packed {
    /// The instance as the game's grass programs read one: its place as three 16-bit shares, the two bytes of the ground's normal, its colour and scale, and how shaded it is, the low byte first.
    pub fn raw(&self) -> [u8; RAW_INSTANCE] {
        let [x, y, z] = self.position.map(u16::to_le_bytes);
        let [red, green, blue] = self.colour;
        let [across, along] = self.normal;
        [
            x[0], x[1], y[0], y[1], z[0], z[1], across, along, red, green, blue, self.scale,
            self.ao, 0, 0, 0,
        ]
    }
}

/// What every batch's instances share: for each of [`SHARED`], the three axes of a turn about the upright by that many eighths of a circle, with the share of the batch's range of sizes it takes in the fourth number of the first.
pub fn shared_rows() -> [[f32; 4]; SHARED * SHARED_ROWS] {
    let mut rows = [[0.0; 4]; SHARED * SHARED_ROWS];
    for (at, turn) in rows.as_chunks_mut::<SHARED_ROWS>().0.iter_mut().enumerate() {
        let (sin, cos) = (std::f32::consts::TAU * at as f32 / SHARED as f32).sin_cos();
        turn[0] = [cos, sin, 0.0, at as f32 / (SHARED - 1) as f32];
        turn[1] = [-sin, cos, 0.0, 0.0];
        turn[2] = [0.0, 0.0, 1.0, 0.0];
    }
    rows
}

/// One grass list of a map.
#[derive(Debug, Clone, PartialEq)]
pub struct GrassList {
    pub archetype: u32,
    /// How far it draws, in metres.
    pub lod_dist: f32,
    /// The lowest and the highest corner of its box.
    pub min: Vec3,
    pub max: Vec3,
    /// The size an instance of scale 0 and one of scale 255 are multiplied by.
    pub scale_range: (f32, f32),
    /// The share of the larger of those sizes an instance's size varies by either way, by the size it shares.
    pub scale_variation: f32,
    /// How far an instance leans from the upright to the ground's normal under it, from nought to one.
    pub orient_to_terrain: f32,
    pub instances: Vec<Packed>,
}

/// The numbers of `value` where it is a run of exactly `N` whole numbers, each of which `T` holds.
fn numbers<T: TryFrom<u64> + Copy + Default, const N: usize>(value: &Value) -> Option<[T; N]> {
    let mut out = [T::default(); N];
    match value {
        Value::Array(items) if items.len() == N => {
            for (to, item) in out.iter_mut().zip(items) {
                *to = match item {
                    Value::UInt(v) => T::try_from(*v).ok()?,
                    Value::Int(v) => T::try_from(u64::try_from(*v).ok()?).ok()?,
                    _ => return None,
                };
            }
        }
        Value::ByteArray(bytes) if bytes.len() == N => {
            for (to, byte) in out.iter_mut().zip(bytes) {
                *to = T::try_from(u64::from(*byte)).ok()?;
            }
        }
        _ => return None,
    }
    Some(out)
}

fn packed(inst: &MetaInstance) -> Option<Packed> {
    let byte = |member: u32| match field::get(inst, member)? {
        Value::UInt(v) => u8::try_from(*v).ok(),
        Value::Int(v) => u8::try_from(*v).ok(),
        _ => None,
    };
    Some(Packed {
        position: numbers(field::get(inst, POSITION)?)?,
        normal: [byte(NORMAL_X)?, byte(NORMAL_Y)?],
        colour: numbers(field::get(inst, COLOR)?)?,
        scale: byte(SCALE)?,
        ao: byte(AO)?,
    })
}

impl GrassList {
    /// The list `inst` states; `None` where it states no box or a member of an instance is not the numbers named above.
    pub fn read(inst: &MetaInstance) -> Option<Self> {
        let aabb = field::struct_at(inst, keys::BATCH_AABB)?;
        let corner = |key| field::vec4_at(aabb, key).map(|v| Vec3::new(v[0], v[1], v[2]));
        let (min, max) = (corner(keys::MIN)?, corner(keys::MAX)?);
        let range = field::vec3_at(inst, SCALE_RANGE)?;
        let stated = field::array_at(inst, keys::INSTANCE_LIST);
        let instances: Option<Vec<Packed>> = (stated.iter())
            .map(|item| packed(field::as_struct(item)?))
            .collect();
        let whole = [min, max].iter().all(|corner| corner.is_finite());
        Some(Self {
            archetype: field::hash_at(inst, keys::ARCHETYPE_NAME)?,
            lod_dist: field::f32_at(inst, keys::LOD_DIST)?,
            min,
            max,
            scale_range: (range[0], range[1]),
            scale_variation: range[2],
            // A list that states none stands its instances upright.
            orient_to_terrain: field::f32_at(inst, ORIENT_TO_TERRAIN).unwrap_or(0.0),
            instances: instances.filter(|_| whole && min.cmple(max).all())?,
        })
    }

    /// Where instance `at` stands, and the size it is multiplied by.
    pub fn placed(&self, at: &Packed) -> (Vec3, f32) {
        let share = Vec3::from(at.position.map(f32::from)) / WHOLE;
        let (least, most) = self.scale_range;
        let scale = least + (most - least) * f32::from(at.scale) / 255.0;
        (self.min + (self.max - self.min) * share, scale)
    }

    /// What the game sets for a draw of the batch, each by its variable's name.
    // ⚠ The coverage is multiplied by one where a frame has one sample a pixel, which is every frame drawn here; the player stands nowhere.
    pub fn draw_parameters(&self) -> Vec<(&'static str, Vec<f32>)> {
        let (least, most) = self.scale_range;
        vec![
            (AABB_MIN, self.min.to_array().to_vec()),
            (AABB_DELTA, (self.max - self.min).to_array().to_vec()),
            (SIZES, vec![least, most, self.scale_variation]),
            (PLAYER_AND_LEAN, vec![0.0, 0.0, 0.0, self.orient_to_terrain]),
            (COVERAGE_SCALE, vec![1.0]),
            (SHARED_VARS, shared_rows().as_flattened().to_vec()),
        ]
    }

    /// Every instance as the game's grass programs read one, in the file's order.
    pub fn raw_instances(&self) -> Vec<u8> {
        self.instances.iter().flat_map(Packed::raw).collect()
    }

    /// The bytes it holds.
    pub fn bytes(&self) -> u64 {
        (std::mem::size_of::<Self>() + self.instances.len() * std::mem::size_of::<Packed>()) as u64
    }
}

/// What an instance's colour multiplies its surface by: each byte over the most it holds.
// ⚠ Read as the far lights' colours are, and not measured against the game.
pub fn tint(colour: [u8; 3]) -> [f32; 3] {
    colour.map(|byte| f32::from(byte) / 255.0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A grass list of `archetype` in the box from `min` to `max`, each instance a place, a colour and a scale.
    pub(crate) fn batch(
        archetype: &str,
        (min, max): ([f32; 3], [f32; 3]),
        instances: &[([u16; 3], [u8; 3], u8)],
    ) -> MetaInstance {
        let run = |numbers: &[u64]| Value::Array(numbers.iter().map(|n| Value::UInt(*n)).collect());
        let wide = |[x, y, z]: [f32; 3]| Value::Vec4([x, y, z, 0.0]);
        let mut aabb = MetaInstance::new("rage__spdAABB");
        aabb.set("min", wide(min));
        aabb.set("max", wide(max));
        let packed = |(position, colour, scale): &([u16; 3], [u8; 3], u8)| {
            let mut inst = MetaInstance::new("rage__fwGrassInstanceListDef__InstanceData");
            inst.set("Position", run(&position.map(u64::from)));
            inst.set("NormalX", Value::UInt(127));
            inst.set("NormalY", Value::UInt(64));
            inst.set("Color", run(&colour.map(u64::from)));
            inst.set("Scale", Value::UInt(u64::from(*scale)));
            inst.set("Ao", Value::UInt(255));
            Value::Struct(Box::new(inst))
        };
        let mut list = MetaInstance::new("rage__fwGrassInstanceListDef");
        list.set("BatchAABB", Value::Struct(Box::new(aabb)));
        list.set("ScaleRange", Value::Vec3([0.5, 1.5, 9.0]));
        list.set(
            "archetypeName",
            Value::Hash(or_io::meta::instance::value::HashedString::new(archetype)),
        );
        list.set("lodDist", Value::Float(80.0));
        list.set(
            "InstanceList",
            Value::Array(instances.iter().map(packed).collect()),
        );
        list
    }

    #[test]
    fn a_grass_list_reads_each_instance_as_its_file_packs_it_and_stands_it_inside_its_box() {
        let stated = [
            ([0, 0, 0], [255, 255, 255], 0),
            ([65535, 65535, 65535], [0, 128, 255], 255),
            ([13107, 32768, 0], [10, 20, 30], 51),
        ];
        let inst = batch(
            "proc_grass",
            ([10.0, 20.0, 5.0], [20.0, 40.0, 7.0]),
            &stated,
        );
        let list = GrassList::read(&inst).expect("every member is the numbers named");
        assert_eq!(list.archetype, or_io::string_hash(b"proc_grass"));
        assert_eq!((list.lod_dist, list.scale_range), (80.0, (0.5, 1.5)));
        // The third number of the range, and a list that states no lean stands upright.
        assert_eq!((list.scale_variation, list.orient_to_terrain), (9.0, 0.0));
        assert_eq!(list.instances.len(), stated.len());
        for (packed, (position, colour, scale)) in list.instances.iter().zip(stated) {
            assert_eq!(
                (packed.position, packed.colour, packed.scale),
                (position, colour, scale)
            );
        }
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-3;
        let (low, small) = list.placed(&list.instances[0]);
        let (high, large) = list.placed(&list.instances[1]);
        assert!(near(low, list.min) && near(high, list.max), "{low} {high}");
        assert_eq!((small, large), (0.5, 1.5));
        let (third, size) = list.placed(&list.instances[2]);
        assert!(near(third, Vec3::new(12.0, 30.0, 5.0)), "{third}");
        assert!((size - 0.7).abs() < 1e-6);
        assert_eq!(tint([255, 0, 51]), [1.0, 0.0, 0.2]);
    }

    #[test]
    fn an_instance_is_laid_as_the_games_programs_read_one_and_the_shared_turns_go_once_about() {
        let stated = [([0x1234, 0xabcd, 0x00ff], [10, 20, 30], 51)];
        let mut inst = batch("g", ([0.0; 3], [1.0; 3]), &stated);
        inst.set("OrientToTerrain", Value::Float(0.75));
        let list = GrassList::read(&inst).expect("it reads");
        assert_eq!(list.orient_to_terrain, 0.75);
        let raw = list.raw_instances();
        assert_eq!(raw.len(), RAW_INSTANCE);
        // The four words a program takes it apart by, the low byte first.
        let word = |at: usize| u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]);
        assert_eq!(word(0) & 0xffff, 0x1234);
        assert_eq!(word(0) >> 16, 0xabcd);
        assert_eq!(word(4) & 0xffff, 0x00ff);
        // The builder's normal bytes and shade.
        assert_eq!(((word(4) >> 16) & 0xff, word(4) >> 24), (127, 64));
        assert_eq!(
            [
                word(8) & 0xff,
                (word(8) >> 8) & 0xff,
                (word(8) >> 16) & 0xff,
                word(8) >> 24
            ],
            [10, 20, 30, 51]
        );
        assert_eq!(word(12), 255);
        let set: std::collections::BTreeMap<_, _> = list.draw_parameters().into_iter().collect();
        assert_eq!(set[AABB_MIN], [0.0; 3]);
        assert_eq!(set[AABB_DELTA], [1.0; 3]);
        assert_eq!(set[SIZES], [0.5, 1.5, 9.0]);
        assert_eq!(set[PLAYER_AND_LEAN], [0.0, 0.0, 0.0, 0.75]);
        assert_eq!(set[SHARED_VARS].len(), 4 * SHARED * SHARED_ROWS);
        assert_eq!(
            fade_and_timer(0.25),
            [0.0, 1.0, std::f32::consts::FRAC_PI_2, 0.0]
        );
        let rows = shared_rows();
        assert_eq!(rows.len(), SHARED * SHARED_ROWS);
        for (at, turn) in rows.as_chunks::<SHARED_ROWS>().0.iter().enumerate() {
            let angle = std::f32::consts::TAU * at as f32 / SHARED as f32;
            let turned = glam::Mat3::from_rotation_z(angle);
            let axes = [turned.x_axis, turned.y_axis, turned.z_axis];
            for (row, axis) in turn.iter().zip(axes) {
                assert!((Vec3::new(row[0], row[1], row[2]) - axis).length() < 1e-6);
            }
            assert_eq!(turn[0][3], at as f32 / 7.0);
        }
    }

    #[test]
    fn a_grass_list_whose_instance_states_a_member_no_number_fits_is_not_read() {
        let whole = batch("g", ([0.0; 3], [1.0; 3]), &[([1, 2, 3], [4, 5, 6], 7)]);
        assert!(GrassList::read(&whole).is_some());
        let broken = |member: &str, value: Value| {
            let mut list = whole.clone();
            let Some(Value::Array(items)) = field::get_mut(&mut list, keys::INSTANCE_LIST) else {
                panic!("the list holds its instances");
            };
            let Value::Struct(first) = &mut items[0] else {
                panic!("an instance is a struct");
            };
            first.set(member, value);
            GrassList::read(&list)
        };
        let two = Value::Array(vec![Value::UInt(1), Value::UInt(2)]);
        assert_eq!(broken("Position", two), None);
        assert_eq!(broken("Scale", Value::UInt(256)), None);
        assert_eq!(broken("NormalX", Value::Float(0.5)), None);
        assert_eq!(broken("Ao", Value::UInt(300)), None);
        assert_eq!(broken("Color", Value::Float(1.0)), None);
        let mut boxless = whole.clone();
        boxless.set("BatchAABB", Value::Null);
        assert_eq!(GrassList::read(&boxless), None);
        // A box whose corners are the wrong way round, or are no place, puts an instance nowhere.
        let boxed =
            |min, max| GrassList::read(&batch("g", (min, max), &[([1, 2, 3], [4, 5, 6], 7)]));
        assert_eq!(boxed([1.0; 3], [0.0, 2.0, 2.0]), None);
        assert_eq!(boxed([0.0; 3], [1.0, f32::INFINITY, 1.0]), None);
        assert_eq!(boxed([f32::NAN, 0.0, 0.0], [1.0; 3]), None);
        assert!(
            boxed([1.0; 3], [1.0; 3]).is_some(),
            "a box of no size is a place still"
        );
    }
}
