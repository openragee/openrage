//! A pointer at what another pointer owns, on invented owned records: derived
//! on save when it points back at its root, held by key when its target is
//! keyed, held once when two pointers share an allocation, and a table of
//! string pointers; held by the key of the map entry that owns its target
//! where the target has none, that target counting the pointers at it. Each
//! reads, saves, reads back equal and reaches a fixed point, and a value built
//! from scratch writes every pointer it implies.

use std::sync::Arc;

use super::*;
use or_io::constants::FIXED_VIRTUAL_BASE;
use or_io::decl::{self, Aligned, Doc, Hash32, Owned, Raw, Record, Shared, Vec4, View, WriteCtx};
use or_io::desc::{self, Pack, Value};

fn pack() -> Arc<Pack> {
    let roots: &[fn(&mut decl::Reach)] = &[
        decl::root::<Raw<Frames>>,
        decl::root::<Raw<Library>>,
        decl::root::<Raw<Catalog>>,
        decl::root::<Raw<Names>>,
        decl::root::<Raw<Reel>>,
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

/// `tree` laid out by the canonical writer.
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

fn v(i: u32) -> Vec4 {
    Vec4 {
        x: i as f32,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    }
}

fn mark(i: u32) -> Mark {
    Mark {
        x: i as f32,
        weight: i,
        id: Hash32::of(&format!("mark{i}")),
        ..Default::default()
    }
}

fn frames() -> Frames {
    Frames {
        current: vec![v(1), v(2)],
        last: Shared::Same,
        primary: Some(Box::new(mark(1))),
        spare: Shared::Same,
        ..Default::default()
    }
}

#[test]
fn two_pointers_at_one_allocation_are_held_once() {
    let saved = round_trip(&frames());
    let f = View::<Raw<Frames>>::at_offset(saved.image(), saved.root).unwrap();
    let (current, last) = ({ f.current }.raw(), { f.last }.raw());
    assert!(current != 0 && current == last, "{current:#x} {last:#x}");
    let (primary, spare) = ({ f.primary }.raw(), { f.spare }.raw());
    assert!(primary != 0 && primary == spare, "{primary:#x} {spare:#x}");
    assert_eq!(
        f.last().unwrap().len(),
        2,
        "the count states the shared run"
    );

    let mut apart = frames();
    apart.last = Shared::Own(vec![v(1), v(2)]);
    let saved = round_trip(&apart);
    let f = View::<Raw<Frames>>::at_offset(saved.image(), saved.root).unwrap();
    assert_ne!(
        { f.current }.raw(),
        { f.last }.raw(),
        "an owned run is its own"
    );
}
