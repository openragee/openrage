//! Invented declarations covering every feature `#[record]` has, and a
//! resource built by hand to their declared offsets. Nothing here is a game's.

#![allow(dead_code)]

use or_io::decl::*;
pub use or_io::test_fixtures::synthetic::Image;
pub use or_io::test_fixtures::synthetic::*;

mod aliases;
mod by_value;
mod codecs;
mod derived;
mod elsewhere;
mod empties;
mod generics;
mod maps;
mod references;
mod runs;
mod tagged_generics;
mod unions;

/// An owned leaf: four words, a name hash among them.
#[record(size = 0x10)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub weight: u32,
    pub id: Hash32,
}

/// One owned run per `#[len]` kind, each counted by fields of its own.
#[record(size = 0x58)]
pub struct Tally {
    #[len(field = "entry_count")]
    pub entries: Vec<u32>,
    #[len(count = "slot_count", capacity = "slot_capacity")]
    pub slots: Vec<u16>,
    /// Masked with `0x00FF_FFF0`, the byte count; the other bits are carried.
    #[len(masked = "packed", mask = 0x00FF_FFF0)]
    pub blob: Vec<u8>,
    #[len(product = "row_count * row_width")]
    pub grid: Vec<u8>,
    #[len(sum = "head_count + tail_count")]
    pub parts: Vec<u32>,
    #[len(fixed = 4)]
    pub corners: Vec<f32>,
    #[phys]
    #[len(bytes = "byte_count")]
    pub payload: Vec<u8>,
    /// One more mark than `box_count` when it is above one: their union leads.
    #[len(prefixed_above_one = "box_count")]
    pub boxes: Vec<Mark>,
    pub entry_count: u16,
    pub slot_count: u16,
    pub slot_capacity: u16,
    pub row_count: u16,
    pub row_width: u16,
    pub head_count: u16,
    pub tail_count: u16,
    pub box_count: u16,
    pub packed: u32,
    pub byte_count: u32,
}

/// Two runs one count states: a box per shelf with their union in front above one, and a weight per shelf.
#[record(size = 0x18)]
pub struct Shelves {
    #[len(prefixed_above_one = "shelf_count")]
    pub boxes: Vec<Mark>,
    #[len(field = "shelf_count")]
    pub weights: Vec<u16>,
    #[pad_after(6)]
    pub shelf_count: u16,
}

/// A tagged base: `kind` says which layout the object behind a pointer has.
#[record(size = 0x10, tag = "kind", variant(1 => Disc))]
pub struct Figure {
    pub vft: u64,
    #[pad_after(4)]
    pub kind: u32,
}

/// The one variant [`Figure`] declares.
#[record(size = 0x18)]
pub struct Disc {
    pub base: Figure,
    pub radius: f32,
    pub rim: u32,
}

/// Every pointer an owned record holds: to a member, never null, maybe null, and to a tagged base.
#[record(size = 0x50)]
pub struct Links {
    pub first: Mark,
    pub second: Mark,
    pub selected: Member<Mark>,
    pub primary: Box<Mark>,
    pub spare: Option<Box<Mark>>,
    pub figure: Option<Box<FigureAny>>,
    pub figures: Vec<Option<Box<FigureAny>>>,
}

/// An inline array longer than the standard library's `Default` reaches.
#[record(size = 0xd0)]
pub struct Palette {
    pub colours: [u32; 52],
}

/// Two runs one count states, which a file may point at one allocation as a
/// composite points its current and last matrices, and two marks the same way.
#[record(size = 0x28)]
pub struct Frames {
    #[len(field = "count")]
    pub current: Vec<Vec4>,
    #[shares(current)]
    #[len(field = "count")]
    pub last: Shared<Vec<Vec4>>,
    pub primary: Option<Box<Mark>>,
    #[shares(primary)]
    pub spare: Shared<Option<Box<Mark>>>,
    #[pad_after(4)]
    count: u32,
}

/// A root whose books each point back at it, as a clip points at its dictionary.
#[record(size = 0x10)]
pub struct Library {
    pub books: Vec<Option<Box<Book>>>,
}

#[record(size = 0x10)]
pub struct Book {
    pub library: Back<Library>,
    pub id: u32,
    pub pages: u32,
}

/// References by key, read before the records they name, as a clip names an animation.
#[record(size = 0x20)]
pub struct Catalog {
    pub picks: Vec<Pick>,
    pub items: Vec<Option<Box<Item>>>,
}

#[record(size = 0x08, key = "hash")]
pub struct Item {
    pub hash: Hash32,
    pub weight: u32,
}

#[record(size = 0x08)]
pub struct Pick {
    pub item: Keyed<Item>,
}

/// A table of string pointers whose length another field states, as a physics level names its groups.
#[record(size = 0x10)]
pub struct Names {
    #[len(field = "count")]
    pub names: Vec<String>,
    #[pad_after(4)]
    count: u32,
}

/// A word of named bit ranges, and eight bytes two of them say the layout of.
#[record(size = 0x0c)]
pub struct Slot {
    #[bits(name, 0, 10)]
    #[bits(place, 10, 21, "in blocks of 256 bytes")]
    #[bits(sealed, 31, 1)]
    pub word: u32,
    #[select(place = 0x1F_FFFF => Folder, sealed = 1 => Packed, _ => Stored)]
    pub body: Body,
}

/// A slot's eight bytes, laid out as whichever arm its word selects.
#[record(union, size = 0x08)]
pub enum Body {
    Folder(Folder),
    Packed(Packed),
    Stored(Stored),
}

#[record(size = 0x08)]
pub struct Folder {
    pub first: u32,
    pub count: u32,
}

#[record(size = 0x08)]
pub struct Packed {
    pub virtual_flags: u32,
    pub physical_flags: u32,
}

#[record(size = 0x08)]
pub struct Stored {
    pub length: u32,
    pub scheme: u32,
}

/// The same union selected by a whole field, with no arm for a kind it does not name.
#[record(size = 0x0c)]
pub struct Note {
    pub kind: u32,
    #[select(kind = 1 => Folder, kind = 2 => Packed)]
    pub body: Body,
}

#[record(size = 0x20)]
pub struct Shelf {
    pub slots: Vec<Slot>,
    pub notes: Vec<Note>,
}

/// A chained map entry whose key keys the value it owns, as a hashed map's entry does.
#[record(size = 0x18)]
pub struct Entry {
    #[pad_after(4)]
    pub key: Hash32,
    #[keyed_by(key)]
    pub data: Option<Box<Take>>,
    pub next: Option<Box<Entry>>,
}

/// What an entry owns: no key of its own, and a count of the pointers at it.
#[record(size = 0x10)]
pub struct Take {
    pub length: f32,
    pub frames: u32,
    #[refs]
    #[pad_after(4)]
    ref_count: u32,
}

/// Plays naming takes by the key of the entry that owns each, read before that map.
#[record(size = 0x20)]
pub struct Reel {
    pub plays: Vec<Play>,
    pub takes: Vec<Option<Box<Entry>>>,
}

#[record(size = 0x08)]
pub struct Play {
    pub take: Keyed<Take>,
}
