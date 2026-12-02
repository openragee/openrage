//! Shared `Value` coercion helpers for binary metadata writers (PSO and RBM).

use crate::meta::error::{MetaError, Result};
use crate::meta::instance::value::Value;

pub(crate) fn as_bool(v: &Value) -> Result<bool> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::UInt(n) => Ok(*n != 0),
        Value::Int(n) => Ok(*n != 0),
        other => Err(MetaError::Other(format!(
            "expected a bool, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_int(v: &Value) -> Result<i64> {
    match v {
        Value::Int(n) => Ok(*n),
        Value::UInt(n) => Ok(*n as i64),
        Value::Bool(b) => Ok(i64::from(*b)),
        other => Err(MetaError::Other(format!(
            "expected an integer, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_uint(v: &Value) -> Result<u64> {
    match v {
        Value::UInt(n) => Ok(*n),
        Value::Int(n) => Ok(*n as u64),
        Value::Bool(b) => Ok(u64::from(*b)),
        Value::Color(c) => Ok(u64::from(*c)),
        other => Err(MetaError::Other(format!(
            "expected an integer, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_float(v: &Value) -> Result<f64> {
    match v {
        Value::Float(f) => Ok(*f),
        Value::Int(n) => Ok(*n as f64),
        Value::UInt(n) => Ok(*n as f64),
        other => Err(MetaError::Other(format!(
            "expected a float, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_bits(v: &Value) -> Result<u128> {
    match v {
        Value::Bitset { bits, .. } => Ok(*bits),
        Value::UInt(n) => Ok(*n as u128),
        other => Err(MetaError::Other(format!(
            "expected a bitset, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_str(v: &Value) -> Result<&str> {
    match v {
        Value::String(s) => Ok(s),
        Value::Hash(h) => Ok(&h.raw),
        other => Err(MetaError::Other(format!(
            "expected a string, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_hash(v: &Value) -> Result<u32> {
    match v {
        Value::Hash(h) => Ok(h.hash),
        Value::UInt(n) => Ok(*n as u32),
        Value::String(s) => Ok(crate::string_hash(s.as_bytes())),
        other => Err(MetaError::Other(format!(
            "expected a hash, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_vec2(v: &Value) -> Result<[f32; 2]> {
    match v {
        Value::Vec2(a) => Ok(*a),
        other => Err(MetaError::Other(format!(
            "expected a Vec2, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_vec3(v: &Value) -> Result<[f32; 3]> {
    match v {
        Value::Vec3(a) => Ok(*a),
        other => Err(MetaError::Other(format!(
            "expected a Vec3, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn as_vec4(v: &Value) -> Result<[f32; 4]> {
    match v {
        Value::Vec4(a) => Ok(*a),
        other => Err(MetaError::Other(format!(
            "expected a Vec4, found {}",
            kind_of(other)
        ))),
    }
}

pub(crate) fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a bool",
        Value::Int(_) => "an int",
        Value::UInt(_) => "a uint",
        Value::Float(_) => "a float",
        Value::String(_) => "a string",
        Value::Hash(_) => "a hash",
        Value::Vec2(_) => "a Vec2",
        Value::Vec3(_) => "a Vec3",
        Value::Vec4(_) => "a Vec4",
        Value::Mat34(_) => "a Mat34",
        Value::Color(_) => "a colour",
        Value::Enum { .. } => "an enum",
        Value::Bitset { .. } => "a bitset",
        Value::Struct(_) => "a struct",
        Value::Pointer(_) => "a pointer",
        Value::Array(_) => "an array",
        Value::Map(_) => "a map",
        Value::ByteArray(_) => "a byte array",
        Value::Raw(_) => "an undecoded placeholder",
    }
}
