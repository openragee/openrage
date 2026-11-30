use or_io::container::paging::{PgRscBuilder, FIXED_VIRTUAL_BASE};
use or_io::desc::value::ScalarValue;
use or_io::desc::TypeName;
use or_io::desc::{
    CountSource, FieldRepr, Image, IntWidth, Pack, PackField, PackType, Pointee, Scalar,
};
use or_io::write::{build, read};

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

struct Bytes(Vec<u8>);

impl Bytes {
    fn new(len: usize) -> Self {
        Self(vec![0u8; len])
    }
    fn put(&mut self, at: usize, data: &[u8]) -> &mut Self {
        self.0[at..at + data.len()].copy_from_slice(data);
        self
    }
    fn ptr(&mut self, at: usize, target: usize) -> &mut Self {
        self.put(at, &(FIXED_VIRTUAL_BASE | target as u64).to_le_bytes())
    }
    fn image(&self) -> Image<'_> {
        Image::new(&self.0, self.0.len())
    }
}

fn pointer_in(heap: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(heap[at..at + 8].try_into().expect("eight bytes"))
}

#[test]
fn an_at_arrays_capacity_survives_a_rebuild() {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Composite",
        0x10,
        vec![field(
            "children",
            0x00,
            FieldRepr::AtArray(Pointee::Many {
                type_name: Some("Item".into()),
                count: CountSource::Inline,
                element_size: None,
            }),
        )],
    ));
    pack.types.push(ty(
        "Item",
        0x04,
        vec![field("id", 0x00, int(IntWidth::U32))],
    ));

    let mut bytes = Bytes::new(0x100);
    bytes.ptr(0x00, 0x40);
    bytes.put(0x08, &2u16.to_le_bytes());
    bytes.put(0x0A, &6u16.to_le_bytes());
    bytes.put(0x40, &11u32.to_le_bytes());
    bytes.put(0x44, &22u32.to_le_bytes());

    let value = read(&pack, TypeName("Composite"), bytes.image(), 0).expect("read");
    let built = build(&pack, &value).expect("build");

    assert_eq!(&built.virtual_data[0x08..0x0A], &2u16.to_le_bytes());
    assert_eq!(
        &built.virtual_data[0x0A..0x0C],
        &6u16.to_le_bytes(),
        "the capacity is the file's, not the element count"
    );
}

/// A non-address in a **fixed slot array** is carried as it is in a field.
///
/// ⚠ Refusing it here with a `Mismatch` left 21 of 48 `.ydd` files unbuildable:
/// `RmcLodGroup::lods` holds a small integer in a slot exactly as
/// `RmcDrawable::name` does in a field.
#[test]
fn a_slot_of_a_fixed_array_holding_something_else_is_carried_too() {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Group",
        0x20,
        vec![field(
            "lods",
            0x00,
            FieldRepr::PtrSlots {
                pointee: Pointee::One {
                    type_name: "Lod".into(),
                },
                count: 4,
            },
        )],
    ));
    pack.types.push(ty(
        "Lod",
        0x08,
        vec![field("value", 0x00, int(IntWidth::U32))],
    ));

    let mut bytes = Bytes::new(0x200);
    bytes.ptr(0x00, 0x100);
    bytes.put(0x08, &0x210u64.to_le_bytes());
    bytes.ptr(0x18, 0x110);
    bytes.put(0x100, &7u32.to_le_bytes());
    bytes.put(0x110, &9u32.to_le_bytes());

    let value = read(&pack, TypeName("Group"), bytes.image(), 0).expect("read");
    let built = build(&pack, &value).expect("a non-address in a slot must not refuse the build");
    let heap = &built.virtual_data;

    assert_eq!(
        pointer_in(heap, 0x08),
        0x210,
        "the slot's bytes go back as they were"
    );
    assert_eq!(pointer_in(heap, 0x10), 0, "and the null slot stays null");
    assert_eq!(
        built.report.carried.len(),
        1,
        "the carried slot is reported once"
    );
    assert_eq!(built.report.carried[0].field, "lods");

    // A fixup on the carried slot would ask the resource layer to rebase a
    // number that is not an address.
    let fixed: Vec<u32> = built
        .virtual_pointers
        .iter()
        .map(|f| f.write_offset)
        .collect();
    assert_eq!(
        fixed,
        vec![0x00, 0x18],
        "only the two addresses are fixed up"
    );
    let first = (pointer_in(heap, 0x00) - FIXED_VIRTUAL_BASE) as usize;
    let last = (pointer_in(heap, 0x18) - FIXED_VIRTUAL_BASE) as usize;
    assert_eq!(&heap[first..first + 4], &7u32.to_le_bytes());
    assert_eq!(&heap[last..last + 4], &9u32.to_le_bytes());
}

// The interpreter writes into a builder's heap and never calls its bucket packer.
#[test]
fn nothing_here_reaches_the_bucket_packer() {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Root",
        0x04,
        vec![field("value", 0x00, int(IntWidth::U32))],
    ));

    let mut value = or_io::desc::value::empty(&pack, "Root").expect("Root");
    value
        .record_mut()
        .expect("a struct")
        .set_scalar("value", ScalarValue::Int(9))
        .expect("value");

    let mut builder = PgRscBuilder::new_bucketed_default();
    let root = or_io::write::build_into(builder.heap_mut(), &pack, &value).expect("build");
    assert_eq!(root, FIXED_VIRTUAL_BASE);
    assert_eq!(builder.heap().virtual_data().len(), 4);

    let (virtual_buckets, _) = builder.ready_build();
    assert!(
        virtual_buckets > 0,
        "the builder still packs; only the interpreter's reach was narrowed"
    );
}
