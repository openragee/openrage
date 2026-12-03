//! Reading a metadata field by the hash it is stored under.
//!
//! ⚠ **A field's spelling in a [`MetaInstance`] depends on whether a schema
//! snapshot is staged**, so no world type may key on one. The reader resolves
//! a name where it can and falls back to the literal `hash_HHHHHHHH`, which
//! means the same `.ymap` presents `entities` on one machine and
//! `hash_CCAB9307` on another. Everything here keys on the number both spellings
//! stand for.

use or_io::hash::literal_string_hash;
use or_io::meta::instance::value::HashedString;
use or_io::meta::{MetaInstance, Value};

/// The hash a field name stands for, whichever way the reader spelt it.
pub fn name_hash(field_name: &str) -> u32 {
    or_io::meta::binary::synth::name_hash(field_name)
}

/// The value stored under `hash`, whatever the field is called.
pub fn get(inst: &MetaInstance, hash: u32) -> Option<&Value> {
    inst.fields
        .iter()
        .find(|(name, _)| name_hash(name) == hash)
        .map(|(_, value)| value)
}

/// The value stored under `hash`, for a caller about to change it.
pub fn get_mut(inst: &mut MetaInstance, hash: u32) -> Option<&mut Value> {
    inst.fields
        .iter_mut()
        .find(|(name, _)| name_hash(name) == hash)
        .map(|(_, value)| value)
}

/// Whether this instance is of the named type, whichever way it was spelt.
pub fn is_type(inst: &MetaInstance, name: &str) -> bool {
    name_hash(&inst.type_name) == literal_string_hash(name.as_bytes())
}

pub fn f32_at(inst: &MetaInstance, hash: u32) -> Option<f32> {
    match get(inst, hash)? {
        Value::Float(v) => Some(*v as f32),
        Value::Int(v) => Some(*v as f32),
        Value::UInt(v) => Some(*v as f32),
        _ => None,
    }
}

pub fn u32_at(inst: &MetaInstance, hash: u32) -> Option<u32> {
    match get(inst, hash)? {
        Value::UInt(v) => Some(*v as u32),
        Value::Int(v) => Some(*v as u32),
        Value::Bitset { bits, .. } => Some(*bits as u32),
        Value::Color(v) => Some(*v),
        _ => None,
    }
}

pub fn i32_at(inst: &MetaInstance, hash: u32) -> Option<i32> {
    match get(inst, hash)? {
        Value::Int(v) => Some(*v as i32),
        Value::UInt(v) => Some(*v as i32),
        _ => None,
    }
}

pub fn vec3_at(inst: &MetaInstance, hash: u32) -> Option<[f32; 3]> {
    match get(inst, hash)? {
        Value::Vec3(v) => Some(*v),
        Value::Vec4(v) => Some([v[0], v[1], v[2]]),
        _ => None,
    }
}

pub fn vec4_at(inst: &MetaInstance, hash: u32) -> Option<[f32; 4]> {
    match get(inst, hash)? {
        Value::Vec4(v) => Some(*v),
        Value::Vec3(v) => Some([v[0], v[1], v[2], 0.0]),
        _ => None,
    }
}

/// The hash a `Hash` or `String` field carries.
///
/// ⚠ A `HashedString`'s `raw` is filled from the name index, so it is not a
/// reliable preimage of its own number and must not be re-hashed. Read
/// [`HashedString::hash`].
pub fn hash_at(inst: &MetaInstance, hash: u32) -> Option<u32> {
    match get(inst, hash)? {
        Value::Hash(h) => Some(h.hash),
        Value::UInt(v) => Some(*v as u32),
        Value::String(s) if !s.is_empty() => Some(or_io::string_hash(s.as_bytes())),
        _ => None,
    }
}

/// The text of a `String` field, or a named `Hash`'s name.
pub fn string_at(inst: &MetaInstance, hash: u32) -> Option<String> {
    match get(inst, hash)? {
        Value::String(s) => Some(s.clone()),
        Value::Hash(HashedString { raw, .. }) if !raw.is_empty() => Some(raw.clone()),
        _ => None,
    }
}

pub fn bool_at(inst: &MetaInstance, hash: u32) -> Option<bool> {
    match get(inst, hash)? {
        Value::Bool(b) => Some(*b),
        Value::UInt(v) => Some(*v != 0),
        Value::Int(v) => Some(*v != 0),
        _ => None,
    }
}

/// The elements of an array field, or an empty slice when it is absent.
///
/// Absent and empty are the same answer: a `.ymap` whose `carGenerators` the
/// reader could not resolve has no car generators, like one with none.
pub fn array_at(inst: &MetaInstance, hash: u32) -> &[Value] {
    match get(inst, hash) {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// The struct instances in an array field, following pointers.
pub fn structs_at(inst: &MetaInstance, hash: u32) -> impl Iterator<Item = &MetaInstance> {
    array_at(inst, hash).iter().filter_map(as_struct)
}

/// Whether every item of an array field is a struct, so a place among [`structs_at`]'s is a place in the array.
// ⚠ A lenient read leaves a pointer it could not follow null and a member it could not decode raw.
pub fn structs_fill(inst: &MetaInstance, hash: u32) -> bool {
    match get(inst, hash) {
        Some(Value::Array(items)) => items.iter().all(|item| as_struct(item).is_some()),
        Some(Value::Raw(_)) => false,
        _ => true,
    }
}

/// The instance a value holds, whether inline or behind a pointer.
pub fn as_struct(value: &Value) -> Option<&MetaInstance> {
    match value {
        Value::Struct(inner) => Some(inner),
        Value::Pointer(Some(inner)) => Some(inner),
        _ => None,
    }
}

/// The instance a struct-valued field holds.
pub fn struct_at(inst: &MetaInstance, hash: u32) -> Option<&MetaInstance> {
    as_struct(get(inst, hash)?)
}
