//! An inline union on invented owned records: eight bytes whose arm a bit
//! range or a whole sibling field selects, read as the arm selected and saved
//! with the selecting bits the arm implies.

use std::sync::Arc;

use super::*;
use or_io::constants::FIXED_VIRTUAL_BASE;
use or_io::decl::{self, Aligned, Doc, Owned, Raw, Record, View, WriteCtx};
use or_io::desc::{self, Pack};

fn pack() -> Arc<Pack> {
    let roots: &[fn(&mut decl::Reach)] = &[decl::root::<Raw<Shelf>>];
    Arc::new(decl::describe("synthetic", "gen8", roots).expect("describes"))
}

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

fn save(shelf: &Shelf) -> Result<Saved, String> {
    let pack = pack();
    let tree = shelf
        .to_element(&WriteCtx::new(pack.plans().clone()))
        .map_err(|e| e.to_string())?;
    let built = or_io::write::build(&pack, &tree).map_err(|e| e.to_string())?;
    let virtual_size = built.virtual_data.len();
    let mut bytes = built.virtual_data;
    bytes.extend_from_slice(&built.physical_data);
    Ok(Saved {
        bytes: Aligned::from_bytes(&bytes),
        virtual_size,
        root: (built.root - FIXED_VIRTUAL_BASE) as usize,
    })
}

fn open<T: Owned>(saved: &Saved) -> Result<T, String>
where
    Raw<T>: Record,
{
    let doc = Doc::<Raw<T>>::read(pack(), saved.image(), saved.root).map_err(|e| e.to_string())?;
    T::from_element(doc.value()).map_err(|e| e.to_string())
}

/// A word with `name` and `place` set and the sealed bit as given.
fn word(name: u32, place: u32, sealed: bool) -> u32 {
    name | (place << 10) | (u32::from(sealed) << 31)
}

fn shelf() -> Shelf {
    Shelf {
        slots: vec![
            Slot {
                word: word(3, 0, false),
                body: Body::Folder(Folder {
                    first: 1,
                    count: 4,
                    ..Default::default()
                }),
                ..Default::default()
            },
            Slot {
                word: word(9, 0x40, false),
                body: Body::Packed(Packed {
                    virtual_flags: 0xAB,
                    physical_flags: 0xCD,
                    ..Default::default()
                }),
                ..Default::default()
            },
            Slot {
                word: word(12, 0x41, false),
                body: Body::Stored(Stored {
                    length: 700,
                    scheme: 2,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ],
        notes: vec![
            Note {
                body: Body::Packed(Packed {
                    virtual_flags: 5,
                    physical_flags: 6,
                    ..Default::default()
                }),
                ..Default::default()
            },
            Note {
                kind: 1,
                body: Body::Folder(Folder {
                    first: 7,
                    count: 8,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

#[test]
fn a_selector_that_names_no_arm_is_refused_on_open() {
    let saved = save(&shelf()).unwrap();
    let s = View::<Raw<Shelf>>::at_offset(saved.image(), saved.root).unwrap();
    let notes = ({ s.notes }.raw() - FIXED_VIRTUAL_BASE) as usize;
    let mut bytes = saved.bytes.bytes().to_vec();
    bytes[notes..notes + 4].copy_from_slice(&3u32.to_le_bytes());
    let broken = Saved {
        bytes: Aligned::from_bytes(&bytes),
        ..saved
    };
    let why = open::<Shelf>(&broken).unwrap_err();
    assert!(why.starts_with("Note.body"), "{why}");
}
