//! Pointers a file aims at what another pointer in the tree owns, on invented
//! owned records: a run a descendant owns, an element of an embedded record's
//! pointer array, a slot that owns its target or names one a keyed map owns, a
//! keyed map entry a slot reached first, read as a copy and saved as the alias,
//! and a pointer slot holding a word that is not an address. Each opens, saves,
//! reads back equal and reaches a fixed point, and a value built from scratch
//! writes every pointer it implies.

use std::sync::Arc;

use or_io::constants::FIXED_VIRTUAL_BASE;
use or_io::decl::{self, Aligned, Doc, Owned, OwnedOrKeyed, Raw, Record, Shared, View, WriteCtx};
use or_io::desc::{self, Pack, Value};

#[decl::record(size = 0x10)]
pub struct Strip {
    #[len(field = "count")]
    pub bytes: Vec<u8>,
    #[pad_after(4)]
    count: u32,
}

/// A run that is its strip's run again, as a geometry points at its vertex buffer's vertices.
#[decl::record(size = 0x18)]
pub struct Mesh {
    pub strip: Box<Strip>,
    #[shares(strip.bytes)]
    #[len(field = "count")]
    pub data: Shared<Vec<u8>>,
    #[pad_after(4)]
    count: u32,
}

#[decl::record(size = 0x08)]
pub struct Lod {
    pub distance: f32,
    pub flags: u32,
}

#[decl::record(size = 0x10)]
pub struct Levels {
    pub lods: Vec<Option<Box<Lod>>>,
}

/// A pointer at the first level again, as a drawable's models block is.
#[decl::record(size = 0x18)]
pub struct Model {
    pub levels: Levels,
    #[shares(levels.lods[0])]
    pub first: Shared<Option<Box<Lod>>>,
}

#[decl::record(size = 0x20)]
pub struct Group {
    pub lods: [Option<Box<Lod>>; 4],
}

/// A pointer at the first of an embedded group's levels, which a reader reaches first, as a drawable's container is.
#[decl::record(size = 0x30)]
pub struct Tower {
    pub group: Group,
    #[shares(group.lods[0])]
    pub first: Shared<Option<Box<Lod>>>,
    pub name: String,
}

#[decl::record(size = 0x08)]
pub struct Tile {
    pub width: u32,
    pub height: u32,
}

/// Tiles by code in two runs of one length, as a dictionary holds textures.
#[decl::record(size = 0x20)]
pub struct Rack {
    pub codes: Vec<u32>,
    #[keyed_by(codes)]
    pub entries: Vec<Option<Box<Tile>>>,
}

#[decl::record(size = 0x08)]
pub struct Binding {
    pub tile: OwnedOrKeyed<Tile>,
}

/// Bindings that own a tile or point into the rack, as a material's textures do.
#[decl::record(size = 0x18)]
pub struct Sheet {
    pub rack: Option<Box<Rack>>,
    pub bindings: Vec<Binding>,
}

/// Bindings before the rack, so a binding reaches a tile first and owns it, as a
/// particle rule's spawner owns the effect rule its list's dictionary holds again.
#[decl::record(size = 0x18)]
pub struct Board {
    pub bindings: Vec<Binding>,
    pub rack: Option<Box<Rack>>,
}

/// A name slot and a pointer slot a file may fill with words that are not addresses.
#[decl::record(size = 0x18)]
pub struct Label {
    pub name: String,
    pub tile: Option<Box<Tile>>,
    pub width: u32,
    pub height: u32,
}

fn pack() -> Arc<Pack> {
    let roots: &[fn(&mut decl::Reach)] = &[
        decl::root::<Raw<Mesh>>,
        decl::root::<Raw<Model>>,
        decl::root::<Raw<Sheet>>,
        decl::root::<Raw<Board>>,
        decl::root::<Raw<Label>>,
        decl::root::<Raw<Tower>>,
    ];
    Arc::new(decl::describe("synthetic", "gen8", roots).expect("describes"))
}

/// A saved image: its bytes, its virtual size and where its root is.
struct Saved {
    bytes: Aligned,
    virtual_size: usize,
    root: usize,
}

impl Saved {
    fn image(&self) -> desc::Image<'_> {
        desc::Image::new(self.bytes.bytes(), self.virtual_size)
    }
}

fn build(pack: &Arc<Pack>, tree: &Value) -> Result<Saved, String> {
    let built = or_io::write::build(pack, tree).map_err(|e| e.to_string())?;
    let virtual_size = built.virtual_data.len();
    let mut bytes = built.virtual_data;
    bytes.extend_from_slice(&built.physical_data);
    Ok(Saved {
        bytes: Aligned::from_bytes(&bytes),
        virtual_size,
        root: (built.root - FIXED_VIRTUAL_BASE) as usize,
    })
}

fn tree<T: Owned>(value: &T) -> Value {
    value
        .to_element(&WriteCtx::new(pack().plans().clone()))
        .unwrap()
}

fn save<T: Owned>(value: &T) -> Result<Saved, String> {
    let pack = pack();
    let tree = value
        .to_element(&WriteCtx::new(pack.plans().clone()))
        .map_err(|e| e.to_string())?;
    build(&pack, &tree)
}

fn open<T: Owned>(saved: &Saved) -> Result<T, String>
where
    Raw<T>: Record,
{
    let doc = Doc::<Raw<T>>::read(pack(), saved.image(), saved.root).map_err(|e| e.to_string())?;
    T::from_element(doc.value()).map_err(|e| e.to_string())
}

/// `value` saved, opened and saved again: equal to itself, and the second save byte-identical.
fn round_trip<T: Owned + PartialEq + std::fmt::Debug>(value: &T) -> Saved
where
    Raw<T>: Record,
{
    let first = save(value).unwrap();
    let again: T = open(&first).unwrap();
    assert_eq!(&again, value);
    let second = save(&again).unwrap();
    assert_eq!(second.bytes.bytes(), first.bytes.bytes(), "a fixed point");
    first
}

fn kids(tree: &mut Value) -> &mut desc::Record {
    match tree {
        Value::Struct(record) => record,
        other => panic!("a struct, not {other:?}"),
    }
}

/// The source the pointer `v` owns its target under, set to `address`.
fn own_at(v: &mut Value, address: u64) {
    match v {
        Value::Ptr {
            source,
            target: Some(_),
        } => *source = address,
        other => panic!("a live pointer, not {other:?}"),
    }
}

const SHARED: u64 = 0x5000_1000;

fn strip(bytes: &[u8]) -> Box<Strip> {
    Box::new(Strip {
        bytes: bytes.to_vec(),
        ..Default::default()
    })
}

/// A file whose mesh points its run at its strip's.
fn mesh_file() -> Saved {
    mesh_file_with(Value::Alias(SHARED))
}

/// A file whose strip owns its run and whose mesh's run slot holds `slot`.
fn mesh_file_with(slot: Value) -> Saved {
    let mesh = Mesh {
        strip: strip(&[1, 2, 3, 4]),
        data: Shared::Own(vec![1, 2, 3, 4]),
        ..Default::default()
    };
    let mut t = tree(&mesh);
    let record = kids(&mut t);
    let bytes = std::mem::offset_of!(Raw<Strip>, bytes);
    match record.child_at_mut(std::mem::offset_of!(Raw<Mesh>, strip)) {
        Some(Value::Ptr {
            target: Some(s), ..
        }) => own_at(kids(s).child_at_mut(bytes).unwrap(), SHARED),
        other => panic!("{other:?}"),
    }
    *record
        .child_at_mut(std::mem::offset_of!(Raw<Mesh>, data))
        .unwrap() = slot;
    build(&pack(), &t).unwrap()
}

/// Where a saved mesh's run and its strip's run are, and the count the mesh states.
fn mesh_runs(saved: &Saved) -> (u64, u64, u32) {
    let m = View::<Raw<Mesh>>::at_offset(saved.image(), saved.root).unwrap();
    let s = View::<Raw<Strip>>::at_address(saved.image(), { m.strip }.raw()).unwrap();
    ({ m.data }.raw(), { s.bytes }.raw(), m.count)
}

#[test]
fn a_run_that_is_a_descendants_run_opens_as_one() {
    let mesh: Mesh = open(&mesh_file()).unwrap();
    assert_eq!(mesh.data, Shared::Same);
    assert_eq!(mesh.strip.bytes, [1, 2, 3, 4]);
    let saved = round_trip(&mesh);
    let (data, bytes, count) = mesh_runs(&saved);
    assert!(data != 0 && data == bytes, "{data:#x} {bytes:#x}");
    assert_eq!(count, 4, "the count states the strip's run");
}

fn tile(width: u32) -> Option<Box<Tile>> {
    Some(Box::new(Tile {
        width,
        height: width * 2,
        ..Default::default()
    }))
}

fn rack() -> Option<Box<Rack>> {
    Some(Box::new(Rack {
        codes: vec![0x10, 0x20],
        entries: vec![tile(1), tile(2)],
        ..Default::default()
    }))
}

const NAME_WORD: u64 = 0x120;
const TILE_WORD: u64 = 0x7bc0;

/// A file whose name and tile slots hold small words that are not addresses.
fn label_file() -> Saved {
    let label = Label {
        width: 5,
        height: 6,
        ..Default::default()
    };
    let mut t = tree(&label);
    let record = kids(&mut t);
    *record
        .child_at_mut(std::mem::offset_of!(Raw<Label>, name))
        .unwrap() = Value::NotAnAddress(NAME_WORD);
    *record
        .child_at_mut(std::mem::offset_of!(Raw<Label>, tile))
        .unwrap() = Value::NotAnAddress(TILE_WORD);
    build(&pack(), &t).unwrap()
}

fn label_words(saved: &Saved) -> (u64, u64) {
    let l = View::<Raw<Label>>::at_offset(saved.image(), saved.root).unwrap();
    ({ l.name }.raw(), { l.tile }.raw())
}

#[test]
fn a_word_that_is_not_an_address_reads_empty_and_is_written_back() {
    let label: Label = open(&label_file()).unwrap();
    assert_eq!((label.name.as_str(), &label.tile), ("", &None));
    assert_eq!((label.width, label.height), (5, 6));
    let saved = round_trip(&label);
    assert_eq!(label_words(&saved), (NAME_WORD, TILE_WORD));

    let mut named = label;
    named.name = "hull".into();
    named.tile = tile(7);
    let saved = round_trip(&named);
    let (name, tile) = label_words(&saved);
    assert!(
        name != NAME_WORD && name != 0 && tile != TILE_WORD && tile != 0,
        "a slot given a value points at it: {name:#x} {tile:#x}"
    );

    let fresh = Label::default();
    assert_eq!(label_words(&round_trip(&fresh)), (0, 0));
}
