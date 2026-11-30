//! The elements of a state's run that are not placed in the world: a line each of its key and
//! its value's members, everything below them included, as the body declares them.

use or_io::gta6::mission_other::Declared;
use or_io::gta6::mission_tables::{Body, StateRecord};
use or_io::gta6::names::Vocabulary;
use or_io::meta::Value;

use super::said32;

/// A line per element of `record`'s run, or one that says why the run does not read.
pub(super) fn lines(
    bytes: &[u8],
    body: &Body,
    record: &StateRecord,
    vocabulary: &Vocabulary,
) -> Vec<String> {
    match Declared::open(bytes).and_then(|declared| declared.elements(body, record)) {
        Ok(elements) => (elements.iter())
            .map(|e| {
                let width: usize = if e.wide { 18 } else { 10 };
                format!(
                    "    element at {:#X}: key {:#0width$X}{}, {} {}",
                    e.at,
                    e.key,
                    key_said(vocabulary, e.wide, e.key),
                    e.value.type_name,
                    members(vocabulary, &e.value.fields)
                )
            })
            .collect(),
        Err(e) => vec![format!("    the elements do not read: {e}")],
    }
}

/// ` (name)` where `vocabulary` holds the name an element's key states, else nothing.
fn key_said(vocabulary: &Vocabulary, wide: bool, key: u64) -> String {
    match wide {
        true => (vocabulary.name64(key)).map_or_else(String::new, |name| format!(" ({name})")),
        // A narrow key came from four bytes, so it is whole as a u32.
        false => said32(vocabulary, key as u32),
    }
}

fn members(vocabulary: &Vocabulary, fields: &[(String, Value)]) -> String {
    let shown: Vec<String> = (fields.iter())
        .map(|(name, value)| format!("{name}={}", show(vocabulary, value)))
        .collect();
    format!("{{{}}}", shown.join(", "))
}

fn floats(lanes: &[f32]) -> String {
    (lanes.iter())
        .map(|c| format!("{c:.3}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A value as the line writes it, everything below it included.
fn show(vocabulary: &Vocabulary, value: &Value) -> String {
    let show = |value: &Value| show(vocabulary, value);
    match value {
        Value::Null | Value::Pointer(None) => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::UInt(n) => n.to_string(),
        Value::Float(f) => format!("{f:.3}"),
        Value::String(s) | Value::Raw(s) => s.clone(),
        Value::Hash(h) if h.raw.is_empty() => {
            format!("{:#010X}{}", h.hash, said32(vocabulary, h.hash))
        }
        Value::Hash(h) => h.raw.clone(),
        Value::Vec2(v) => floats(v),
        Value::Vec3(v) => floats(v),
        Value::Vec4(v) => floats(v),
        Value::Mat34(rows) => (rows.iter())
            .map(|row| floats(&row[..]))
            .collect::<Vec<_>>()
            .join("; "),
        Value::Color(argb) => format!("{argb:#010X}"),
        Value::Enum { variant, .. } => variant.clone(),
        Value::Bitset { bits, .. } => format!("{bits:#X}"),
        Value::ByteArray(bytes) => bytes.iter().map(|b| format!("{b:02X}")).collect(),
        Value::Struct(inner) | Value::Pointer(Some(inner)) => members(vocabulary, &inner.fields),
        Value::Array(items) => {
            format!(
                "[{}]",
                items.iter().map(show).collect::<Vec<_>>().join(", ")
            )
        }
        Value::Map(pairs) => {
            let shown: Vec<String> = (pairs.iter())
                .map(|(key, v)| format!("{}: {}", show(key), show(v)))
                .collect();
            format!("{{{}}}", shown.join(", "))
        }
    }
}
