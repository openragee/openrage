//! Growing and shrinking a described run, and the two naive edits that build
//! cleanly and are wrong: a whole-field write over a masked count, and a run
//! grown past its declared capacity.
//!
//! Every fixture is a synthetic pack, so this runs with no corpus and no staged
//! pack.

use or_io::desc::value::{self, ScalarValue};
use or_io::desc::{
    CountSource, FieldRepr, IntWidth, Pack, PackField, PackType, Pointee, Scalar, Value,
};
use or_io::write::{build, edit};

fn field(name: &str, offset: usize, repr: FieldRepr) -> PackField {
    PackField {
        name: name.into(),
        offset,
        repr,
        space: None,
        bits: Vec::new(),
        note: None,
    }
}

fn ty(name: &str, size: usize, fields: Vec<PackField>) -> PackType {
    PackType {
        name: name.into(),
        size,
        fields,
        selector: None,
    }
}

fn int(width: IntWidth) -> FieldRepr {
    FieldRepr::Scalar(Scalar::Int(width))
}

fn item_type() -> PackType {
    ty(
        "Item",
        8,
        vec![
            field("id", 0x00, int(IntWidth::U32)),
            field("weight", 0x04, FieldRepr::Scalar(Scalar::F32)),
        ],
    )
}

/// A root whose run counts through a whole field — the common shape.
fn simple_pack() -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Root",
        0x10,
        vec![
            field("count", 0x00, int(IntWidth::U16)),
            field(
                "items",
                0x08,
                FieldRepr::Ptr(Pointee::Many {
                    type_name: Some("Item".into()),
                    count: CountSource::Field("count".into()),
                    element_size: None,
                }),
            ),
        ],
    ));
    pack.types.push(item_type());
    pack
}

/// A blank of `type_name` with `scalars` written, counts included, and `children` put in place.
fn record(
    pack: &Pack,
    type_name: &str,
    scalars: &[(&str, ScalarValue)],
    children: Vec<(&str, Value)>,
) -> Value {
    let mut value = value::empty(pack, type_name).expect("a described type");
    let record = value.record_mut().expect("a struct");
    for (path, scalar) in scalars {
        record
            .set_structural(path, scalar.clone())
            .unwrap_or_else(|e| panic!("`{path}`: {e}"));
    }
    for (path, child) in children {
        record
            .set_child(path, child)
            .unwrap_or_else(|e| panic!("`{path}`: {e}"));
    }
    value
}

fn i(n: i128) -> ScalarValue {
    ScalarValue::Int(n)
}

fn an_item(pack: &Pack, id: i128) -> Value {
    record(
        pack,
        "Item",
        &[("id", i(id)), ("weight", ScalarValue::F32(1.0))],
        vec![],
    )
}

fn run_of(pack: &Pack, ids: &[i128]) -> Value {
    Value::Ptr {
        source: 0,
        target: Some(Box::new(Value::Array {
            elements: ids.iter().map(|id| an_item(pack, *id)).collect(),
            capacity: None,
        })),
    }
}

fn root_with(pack: &Pack, ids: &[i128]) -> Value {
    record(
        pack,
        "Root",
        &[("count", i(ids.len() as i128))],
        vec![("items", run_of(pack, ids))],
    )
}

/// A root whose count lives under `mask` in a word shared with flags.
fn masked_pack(mask: u64) -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Root",
        0x10,
        vec![
            field("packed", 0x00, int(IntWidth::U32)),
            field(
                "items",
                0x08,
                FieldRepr::Ptr(Pointee::Many {
                    type_name: Some("Item".into()),
                    count: CountSource::MaskedField {
                        field: "packed".into(),
                        mask,
                    },
                    element_size: None,
                }),
            ),
        ],
    ));
    pack.types.push(item_type());
    pack
}

fn int_of(value: &Value, name: &str) -> i128 {
    match value.get(name) {
        Some(Value::Scalar(ScalarValue::Int(n))) => n,
        other => panic!("`{name}` is not an integer: {other:?}"),
    }
}

/// The run's ids, whether it is an authored run of records or a read, packed one.
fn ids_in(value: &mut Value, field: &str) -> Vec<i128> {
    let run = value
        .child(field)
        .expect("the field")
        .target()
        .expect("a pointer with a target");
    (0..run.run_len().expect("a run"))
        .map(|i| run.struct_at(i).and_then(|e| e.int("id")).expect("an id"))
        .collect()
}

fn len_in(value: &mut Value, field: &str) -> usize {
    ids_in(value, field).len()
}

/// A bare `push` is caught by `build`, loudly.
///
/// ⚠ `build` carries a count rather than recomputing it, but that does not mean
/// it writes three items under a header saying two: it **validates** the count
/// against the run and refuses with `CountDisagrees`.
#[test]
fn a_bare_push_is_refused_by_the_builder_rather_than_written() {
    let pack = simple_pack();
    let mut root = root_with(&pack, &[10, 20]);

    root.child_mut("items")
        .expect("items")
        .target_mut()
        .expect("target")
        .elements_mut()
        .expect("array")
        .push(an_item(&pack, 30));

    assert_eq!(len_in(&mut root, "items"), 3, "the run really did grow");
    assert_eq!(
        int_of(&root, "count"),
        2,
        "and the count did not, because `build` carries counts rather than \
         recomputing them"
    );

    let refused = build(&pack, &root).expect_err(
        "a run longer than its count must be refused. If this ever builds, the \
         container layer has stopped validating counts and the silent corruption \
         this test was written expecting becomes real.",
    );
    let said = refused.to_string();
    assert!(
        said.contains("holds 3") && said.contains("says 2"),
        "the refusal must name both numbers so a user can see which is wrong, \
         got {said:?}"
    );
}

/// ⚠ **A count is not always a whole field.**
///
/// `CountSource::MaskedField` puts the length in part of a word and leaves the
/// rest to something else — in practice flags. A `set_count` that writes the
/// length into the whole field destroys them, and because the file still reads,
/// what the user sees is the asset behaving differently rather than an error.
#[test]
fn a_masked_count_keeps_the_bits_that_are_not_the_count() {
    const MASK: u64 = 0x0000_FFFF;
    /// Flags in the high half that must survive an edit to the low half.
    const FLAGS: i128 = 0x00AB_0000;

    let pack = masked_pack(MASK);

    let mut root = record(
        &pack,
        "Root",
        &[("packed", i(FLAGS | 2))],
        vec![("items", run_of(&pack, &[10, 20]))],
    );

    edit::insert(&pack, &mut root, "items", an_item(&pack, 30)).expect("insert into a masked run");

    let packed = int_of(&root, "packed");
    assert_eq!(
        packed & (MASK as i128),
        3,
        "the count under the mask must be the new length"
    );
    assert_eq!(
        packed & !(MASK as i128),
        FLAGS,
        "⚠ and everything outside the mask must be untouched. A whole-field write \
         would give {:#x} here instead of {FLAGS:#x} — and the file would still \
         load, with different flags.",
        3
    );
}

/// ⚠ Insert and remove are exact inverses, which is what undo/redo needs: an
/// undo stack stores `(field, index, element)` and replays it, and the inverse
/// has to restore the count and the bits beside it too.
#[test]
fn a_remove_and_an_insert_at_undo_each_other_exactly() {
    const MASK: u64 = 0x0000_FFFF;
    const FLAGS: i128 = 0x00AB_0000;

    let pack = masked_pack(MASK);
    let before = record(
        &pack,
        "Root",
        &[("packed", i(FLAGS | 3))],
        vec![("items", run_of(&pack, &[10, 20, 30]))],
    );

    let mut after = before.clone();
    let taken = edit::remove(&pack, &mut after, "items", 1).expect("remove");
    assert_ne!(after, before, "the remove changed something");

    edit::insert_at(&pack, &mut after, "items", 1, taken).expect("put it back");
    assert_eq!(
        after, before,
        "the tree must be identical after undoing, down to the flags sharing the \
         count's word. An inverse that is merely equivalent leaves an undo stack \
         drifting from the file it describes."
    );
}
