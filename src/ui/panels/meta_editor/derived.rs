//! A field list derived from a decoded document rather than from a schema, so
//! the visual editor works on a build with no schema snapshot staged.
//!
//! ⚠ **Derive the widget from the `Value` variant, write the same variant
//! back, never choose a representation.** A [`FieldType`] chosen here picks a
//! *widget*; the `Value` keeps its own type, and the binary writer resolves
//! the real width from the file's own layout. A mapping that narrows a
//! `Value::UInt` into a signed control or flattens a `Value::Hash` into a
//! plain string makes this module a second model of the file.
//!
//! ⚠ **A variant that cannot be edited safely is rendered read-only with the
//! reason, not guessed at.** [`READ_ONLY`] is that list.

use or_io::meta::instance::{MetaInstance, Value};
use or_io::meta::schema::{
    ArrayKind, BitsetStorage, Field, FieldHint, FieldType, PointerPolicy, StringKind,
};

/// Variants no widget here will write, and why.
///
/// ⚠ Each reason names what the value *is*, never "unsupported", which a user
/// cannot tell from broken.
pub(super) const READ_ONLY: &[(&str, &str)] = &[
    ("Mat34", "a 3x4 matrix - edit it in the Text tab"),
    ("Raw", "an undecoded node - edit it in the Text tab"),
    ("Null", "absent - the document does not carry this field"),
];

fn read_only(kind: &str) -> FieldType {
    let reason = READ_ONLY
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, why)| *why)
        .unwrap_or(kind);
    FieldType::Unknown(reason.to_string())
}

/// The widget type for a value, chosen so the widget reads and writes the
/// value's own variant.
///
/// ⚠ **Widths are the widest of their family** — `S64`, `U64`, `Double`.
/// `Value::Int` does not say whether the file stored one byte or eight, and
/// guessing narrow silently truncates; the writer takes the real width from
/// the layout.
pub(super) fn widget_type(value: &Value) -> FieldType {
    match value {
        Value::Bool(_) => FieldType::Bool,
        Value::Int(_) => FieldType::S64,
        Value::UInt(_) => FieldType::U64,
        Value::Float(_) => FieldType::Double,
        Value::String(_) => FieldType::String(StringKind::Plain),
        // ⚠ Not `Plain`. A hashed string's widget keeps the hash beside the
        // text; `Plain` would render it as text and write back a
        // `Value::String`, losing the hash the file is keyed by.
        Value::Hash(_) => FieldType::String(StringKind::AtHashString),
        Value::Vec2(_) => FieldType::Vector2,
        Value::Vec3(_) => FieldType::Vector3,
        Value::Vec4(_) => FieldType::Vector4,
        Value::Color(_) => FieldType::Color32,
        Value::Enum { type_name, .. } => FieldType::Enum(type_name.clone()),
        // ⚠ `Variable` rather than a fixed width, for the same reason the
        // integers take the widest: `Value::Bitset` carries `u128` of bits
        // and does not say what the file allocated.
        Value::Bitset { type_name, .. } => FieldType::Bitset {
            storage: BitsetStorage::Variable,
            values: type_name.clone(),
        },
        Value::Struct(inner) => FieldType::Struct(inner.type_name.clone()),
        Value::Pointer(target) => FieldType::Pointer {
            base: target
                .as_ref()
                .map(|i| i.type_name.clone())
                .unwrap_or_default(),
            policy: PointerPolicy::default(),
        },
        Value::Array(items) => FieldType::Array {
            elem: Box::new(
                items
                    .first()
                    .map(widget_type)
                    // An empty array says nothing about its element, and
                    // inventing one would let the editor append a value of a
                    // type the file never held.
                    .unwrap_or_else(|| read_only("Null")),
            ),
            kind: ArrayKind::default(),
        },
        Value::Map(pairs) => FieldType::Map {
            key: Box::new(
                pairs
                    .first()
                    .map(|(k, _)| widget_type(k))
                    .unwrap_or_else(|| read_only("Null")),
            ),
            value: Box::new(
                pairs
                    .first()
                    .map(|(_, v)| widget_type(v))
                    .unwrap_or_else(|| read_only("Null")),
            ),
        },
        Value::Mat34(_) => read_only("Mat34"),
        Value::ByteArray(_) => FieldType::Unknown(super::bytes::TAG.to_string()),
        Value::Raw(_) => read_only("Raw"),
        Value::Null => read_only("Null"),
    }
}

/// The field list an instance describes about itself.
pub(super) fn fields_of(inst: &MetaInstance) -> Vec<Field> {
    inst.fields
        .iter()
        .map(|(name, value)| Field {
            name: name.clone(),
            ty: widget_type(value),
            init: None,
            min: None,
            max: None,
            step: None,
            ui_key: false,
            hide_widgets: false,
            description: None,
            hint: FieldHint::None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::discriminant;

    fn every_variant() -> Vec<(&'static str, Value)> {
        vec![
            ("Bool", Value::Bool(true)),
            ("Int", Value::Int(-7)),
            ("UInt", Value::UInt(7)),
            ("Float", Value::Float(1.5)),
            ("String", Value::String("s".into())),
            (
                "Hash",
                Value::Hash(or_io::meta::instance::HashedString {
                    raw: "prop_bench_01a".into(),
                    hash: 0x1234_5678,
                }),
            ),
            ("Vec2", Value::Vec2([1.0, 2.0])),
            ("Vec3", Value::Vec3([1.0, 2.0, 3.0])),
            ("Vec4", Value::Vec4([1.0, 2.0, 3.0, 4.0])),
            ("Mat34", Value::Mat34([[1.0; 4]; 3])),
            ("Color", Value::Color(0x11223344)),
            (
                "Enum",
                Value::Enum {
                    type_name: "eLodLevel".into(),
                    variant: "LODTYPES_DEPTH_HD".into(),
                },
            ),
            (
                "Bitset",
                Value::Bitset {
                    type_name: "eFlags".into(),
                    bits: 0b1011,
                },
            ),
            (
                "Struct",
                Value::Struct(Box::new(MetaInstance::new("CEntityDef"))),
            ),
            (
                "Pointer",
                Value::Pointer(Some(Box::new(MetaInstance::new("CEntityDef")))),
            ),
            ("Array", Value::Array(vec![Value::UInt(1)])),
            ("Map", Value::Map(vec![(Value::UInt(1), Value::Bool(true))])),
            ("ByteArray", Value::ByteArray(vec![1, 2, 3])),
            ("Raw", Value::Raw("<node/>".into())),
            ("Null", Value::Null),
        ]
    }

    /// Drawing a derived field is side-effect-free. ⚠ It proves nothing about
    /// what a widget writes: `egui::__run_test_ui` renders with no
    /// interaction, so mapping `Value::UInt` to `S64` still passes it.
    #[test]
    fn no_variant_is_widened_or_narrowed_by_being_rendered() {
        let ctx = super::super::ctx::EditorCtx::for_test();
        let mut changed = Vec::new();

        for (label, value) in every_variant() {
            let before = discriminant(&value);
            let mut inst = MetaInstance::new("T");
            inst.set("f".to_string(), value);
            let fields = fields_of(&inst);

            let mut dirty = false;
            egui::__run_test_ui(|ui| {
                super::super::widgets::draw_struct(ui, &ctx, &fields, &mut inst, &mut dirty);
            });

            let after = inst.get("f").expect("the field survives");
            if discriminant(after) != before {
                changed.push(format!("{label} rendered as {after:?}"));
            }
        }

        assert!(
            changed.is_empty(),
            "rendering changed a value's variant, so the widget writes a type the file did \
             not hold:\n  {}",
            changed.join("\n  ")
        );
    }

    /// Compares the mapping against its own inverse: `widgets::default_value`
    /// decides which `Value` a `FieldType` manufactures, so a derived type
    /// that manufactures a different variant has a widget that writes one.
    /// Mapping `Value::UInt` to `S64` fails this, naming both.
    #[test]
    fn a_derived_type_manufactures_the_variant_it_came_from() {
        use std::mem::discriminant;

        let read_only: Vec<&str> = READ_ONLY.iter().map(|(k, _)| *k).collect();
        let mut wrong = Vec::new();

        for (label, value) in every_variant() {
            if read_only.contains(&label) {
                // Its widget writes nothing, so there is no variant to agree
                // with; every_read_only_variant_says_what_it_is is its check.
                continue;
            }
            let ty = widget_type(&value);
            let manufactured = super::super::widgets::default_value(&ty);
            if discriminant(&manufactured) != discriminant(&value) {
                wrong.push(format!(
                    "{label} derives {ty:?}, which manufactures {manufactured:?}"
                ));
            }
        }

        assert!(
            wrong.is_empty(),
            "a derived widget type does not round-trip to its own variant, so the widget \\
             writes a type the file did not hold:\n  {}",
            wrong.join("\n  ")
        );
    }
}
