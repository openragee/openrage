use std::sync::Arc;

use or_io::container::paging::{ResourceHeap, FIXED_VIRTUAL_BASE};
use or_io::desc::value::{BlobCodecs, BlobReader, BlobSource, ScalarValue, ValueError};
use or_io::desc::TypeName;
use or_io::desc::{FieldRepr, Image, IntWidth, Pack, PackField, PackType, Pointee, Scalar, Value};
use or_io::write::{
    build_into_with, read_using, BlobHeap, BlobWriter, BlobWriters, BuildError, ElementTypes,
    Owner, Placement,
};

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

fn probe_pack() -> Pack {
    let mut pack = Pack::new("probe", "gen8");
    pack.types.push(ty(
        "Root",
        0x10,
        vec![
            field("blob", 0x00, FieldRepr::Ptr(Pointee::Opaque)),
            field("blob_size", 0x08, int(IntWidth::U32)),
            field("other", 0x0C, int(IntWidth::U32)),
        ],
    ));
    pack
}

// A 24-byte allocation at 0x40 whose first word points sixteen bytes into itself.
fn probe_bytes() -> Bytes {
    let mut bytes = Bytes::new(0x80);
    bytes.ptr(0x00, 0x40);
    bytes.put(0x08, &24u32.to_le_bytes());
    bytes.put(0x0C, &7u32.to_le_bytes());
    bytes.ptr(0x40, 0x50);
    bytes.put(0x48, &0xABCD_EF01u32.to_le_bytes());
    bytes.put(0x50, &0xC0DEu32.to_le_bytes());
    bytes
}

const BLOB_CODEC: &str = "Root::blob";

fn carried(bytes: Vec<u8>, interior: u64) -> Value {
    Value::Blob {
        codec: BLOB_CODEC.into(),
        parts: vec![
            ("bytes".into(), Value::Opaque(bytes)),
            (
                "interior".into(),
                Value::Scalar(ScalarValue::Int(interior as i128)),
            ),
        ],
    }
}

#[derive(Debug, Clone, Copy)]
struct Carry;

impl BlobReader for Carry {
    fn read(&self, blob: &dyn BlobSource) -> Result<Value, ValueError> {
        let (owner, owner_at) = blob.owner();
        let (address, at) = blob.blob();
        let image = blob.image();

        let size_field = owner.field_by_name("blob_size").expect("declared");
        let size = IntWidth::U32
            .read(image.bytes(), owner_at + size_field.offset)
            .expect("in bounds") as usize;

        let bytes = image.slice_at(at, size).expect("in bounds").to_vec();
        let interior = image.pointer_at(at).expect("in bounds") - address;

        Ok(carried(bytes, interior))
    }
}

impl BlobWriter for Carry {
    fn write(
        &self,
        heap: &mut dyn BlobHeap,
        owner: Owner<'_>,
        value: &Value,
    ) -> Result<Placement, BuildError> {
        let refuse = |m: &str| BuildError::Blob {
            type_name: owner.ty.name.clone(),
            field: "blob".into(),
            message: m.into(),
        };
        let bytes = value
            .part("bytes")
            .and_then(Value::as_bytes)
            .ok_or_else(|| refuse("no bytes"))?
            .to_vec();
        let interior = value
            .part("interior")
            .and_then(Value::as_int)
            .ok_or_else(|| refuse("no interior offset"))? as u64;

        let declared = owner.int("blob_size").ok_or_else(|| refuse("no size"))?;
        if declared != bytes.len() as i128 {
            return Err(refuse("the size the header states is not the run's length"));
        }

        let address = heap.alloc(bytes.len(), 16);
        let base = heap.offset_of(address);
        heap.put(base, &bytes)?;
        let target = address + interior;
        heap.put(base, &target.to_le_bytes())?;
        heap.fixup(base, target)?;
        Ok(Placement {
            address,
            siblings: Vec::new(),
        })
    }
}

fn codecs() -> (BlobCodecs, BlobWriters) {
    (
        BlobCodecs::new().at("Root", "blob", Arc::new(Carry)),
        BlobWriters::new().at("Root", "blob", Arc::new(Carry)),
    )
}

fn round_trip(pack: &Pack, bytes: &Bytes) -> (Value, Value, Vec<u8>) {
    let (readers, writers) = codecs();
    let before = read_using(
        pack,
        TypeName("Root"),
        bytes.image(),
        0,
        &ElementTypes::new(),
        &readers,
    )
    .expect("the codec read it");

    let mut heap = ResourceHeap::new();
    build_into_with(&mut heap, pack, &before, &writers).expect("the codec wrote it");
    let (virtual_data, physical_data, _, _) = heap.finish_with_fixups();
    assert!(
        physical_data.is_empty(),
        "this probe is virtual-only and the build put something in graphics memory"
    );

    let image = Image::new(&virtual_data, virtual_data.len());
    let after = read_using(
        pack,
        TypeName("Root"),
        image,
        0,
        &ElementTypes::new(),
        &readers,
    )
    .expect("the codec read what it wrote");
    (before, after, virtual_data)
}

#[test]
fn a_codec_carries_an_allocation_the_description_declines_to_follow() {
    let pack = probe_pack();
    let bytes = probe_bytes();

    let without = read_using(
        &pack,
        TypeName("Root"),
        bytes.image(),
        0,
        &ElementTypes::new(),
        &BlobCodecs::new(),
    )
    .expect("read");
    assert!(
        matches!(without.child("blob"), Some(Value::UndescribedPtr(a)) if *a != 0),
        "with no codec an opaque pointer must still read as an address nobody \
         describes, or this test is not about the codec: {:?}",
        without.child("blob")
    );

    let (before, after, _) = round_trip(&pack, &bytes);
    let payload = |v: &Value| -> Vec<u8> {
        v.child("blob")
            .and_then(Value::target)
            .and_then(|blob| blob.part("bytes"))
            .and_then(Value::as_bytes)
            .expect("the codec's bytes")
            .to_vec()
    };
    assert_eq!(payload(&before).len(), 24, "the declared size was not read");
    assert_eq!(
        payload(&before)[8..],
        payload(&after)[8..],
        "everything past the interior pointer is carried verbatim and must come \
         back identical"
    );
    assert_eq!(
        before.get("other"),
        after.get("other"),
        "an ordinary scalar beside a codec's field must be untouched by it"
    );
}
