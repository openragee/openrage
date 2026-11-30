use or_io::desc::value::{self, ScalarValue};
use or_io::desc::{
    CountSource, FieldRepr, IntWidth, Pack, PackField, PackType, Pointee, Scalar, Value,
};
use or_io::write::build;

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

fn u32_in(heap: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(heap[at..at + 4].try_into().expect("four bytes"))
}

fn f32_in(heap: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(heap[at..at + 4].try_into().expect("four bytes"))
}

fn menagerie() -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Root",
        0x30,
        vec![
            field("flags", 0x00, int(IntWidth::U32)),
            field("ratio", 0x04, FieldRepr::Scalar(Scalar::F32)),
            field(
                "kind",
                0x08,
                FieldRepr::Enum {
                    type_name: "Kind".into(),
                    width: IntWidth::U8,
                },
            ),
            field("gap", 0x09, FieldRepr::Padding { size: 3 }),
            field("count", 0x0C, int(IntWidth::U16)),
            field(
                "items",
                0x10,
                FieldRepr::Ptr(Pointee::Many {
                    type_name: Some("Item".into()),
                    count: CountSource::Field("count".into()),
                    element_size: None,
                }),
            ),
            field(
                "nested",
                0x18,
                FieldRepr::Inline {
                    type_name: "Item".into(),
                },
            ),
            field("mystery", 0x20, FieldRepr::Opaque { size: 8 }),
            field(
                "slots",
                0x28,
                FieldRepr::PtrSlots {
                    pointee: Pointee::One {
                        type_name: "Item".into(),
                    },
                    count: 1,
                },
            ),
        ],
    ));
    pack.types.push(ty(
        "Item",
        8,
        vec![
            field("id", 0x00, int(IntWidth::U32)),
            field("weight", 0x04, FieldRepr::Scalar(Scalar::F32)),
        ],
    ));
    pack
}

#[test]
fn a_blank_filled_in_lands_where_the_description_says() {
    let pack = menagerie();
    let mut root = value::empty(&pack, "Root").expect("a described type");

    let record = root.record_mut().expect("a struct");
    record
        .set_scalar("flags", ScalarValue::Int(0xDEAD_BEEF))
        .expect("flags");
    record
        .set_scalar("ratio", ScalarValue::F32(1.5))
        .expect("ratio");
    record
        .set_structural("count", ScalarValue::Int(2))
        .expect("count");
    record
        .set_scalar("nested.id", ScalarValue::Int(7))
        .expect("nested.id");
    let mystery = record.plan().field("mystery").expect("mystery").offset;
    record.bytes_mut()[mystery..mystery + 8].copy_from_slice(&[0xC0; 8]);

    let mut items = Vec::new();
    for (id, weight) in [(10i128, -1.0f32), (20, 2.0)] {
        let mut item = value::empty(&pack, "Item").expect("Item");
        let fields = item.record_mut().expect("a struct");
        fields.set_scalar("id", ScalarValue::Int(id)).expect("id");
        fields
            .set_scalar("weight", ScalarValue::F32(weight))
            .expect("weight");
        items.push(item);
    }
    record
        .set_child(
            "items",
            Value::ptr_to(Value::Array {
                elements: items,
                capacity: None,
            }),
        )
        .expect("items");

    let built = build(&pack, &root).expect("an authored tree builds");
    let heap = &built.virtual_data;
    let base = (built.root - or_io::container::paging::FIXED_VIRTUAL_BASE) as usize;

    let at = |offset: usize| base + offset;

    assert_eq!(u32_in(heap, at(0x00)), 0xDEAD_BEEF);
    assert_eq!(f32_in(heap, at(0x04)), 1.5);
    assert_eq!(heap[at(0x0C)], 2, "the count field the run is read by");
    assert_eq!(u32_in(heap, at(0x18)), 7, "the embedded struct's id");
    assert_eq!(&heap[at(0x20)..at(0x28)], &[0xC0u8; 8]);

    let items_at = (u64::from_le_bytes(heap[at(0x10)..at(0x18)].try_into().unwrap())
        - or_io::container::paging::FIXED_VIRTUAL_BASE) as usize;
    assert_eq!(u32_in(heap, items_at), 10);
    assert_eq!(f32_in(heap, items_at + 4), -1.0);
    assert_eq!(u32_in(heap, items_at + 8), 20);
    assert_eq!(f32_in(heap, items_at + 12), 2.0);
}
