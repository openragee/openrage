//! The grass lists of a map as lists of the contract: each batch a node that is its box, and its
//! instances laid out as its file states them.
//!
//! ⚠ What a file states of an instance is read by the members its own type table names: a place
//! inside the batch's box as three 16-bit shares of it, a colour as three bytes and a scale as one.
//! How the game turns the scale byte into a size is its programs': it is read here as a share of
//! the way from the first to the second number of the batch's `ScaleRange`, which is what the
//! member's name says and is not measured against the game. An instance stands upright and
//! unturned: the two bytes of its ground normal and its `Ao` byte are read by nothing.

use crate::field;
use crate::keys;
use glam::Vec3;
use or_io::literal_string_hash;
use or_io::meta::{MetaInstance, Value};

const POSITION: u32 = literal_string_hash(b"Position");
const COLOR: u32 = literal_string_hash(b"Color");
const SCALE: u32 = literal_string_hash(b"Scale");
const SCALE_RANGE: u32 = literal_string_hash(b"ScaleRange");

/// The most a share of a batch's box counts to.
const WHOLE: f32 = 65535.0;

/// One instance of a grass list as its file packs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packed {
    /// Its place as shares of the batch's box, along x, y and z.
    pub position: [u16; 3],
    /// Red, green and blue as a screen holds them.
    pub colour: [u8; 3],
    pub scale: u8,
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
    let scale = match field::get(inst, SCALE)? {
        Value::UInt(v) => u8::try_from(*v).ok()?,
        Value::Int(v) => u8::try_from(*v).ok()?,
        _ => return None,
    };
    Some(Packed {
        position: numbers(field::get(inst, POSITION)?)?,
        colour: numbers(field::get(inst, COLOR)?)?,
        scale,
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
            inst.set("NormalY", Value::UInt(127));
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
