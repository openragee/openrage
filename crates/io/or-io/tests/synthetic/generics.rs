//! Owned records generic over their target and over their element, on
//! invented types: a root that opens as the target its file holds, Legacy by
//! default and refused by name at the other target; a generic record held by
//! another over the same element; one whose element is a scalar; and one
//! pointing back at its root, as a particle effect rule does. Each reads,
//! saves, reads back equal and reaches a fixed point.

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::Mark;
use or_io::constants::FIXED_VIRTUAL_BASE;
use or_io::container::resource::{Authoring, DatResourceFileType, ResourceEnvelope, Rsc7};
use or_io::decl::*;
use or_io::desc::{self, Pack};
use or_io::{Error, Generation};

pub mod gen8 {
    use or_io::decl::*;

    #[record(size = 0x08, target = "gen8")]
    pub struct Sheet {
        pub width: u16,
        pub height: u16,
        pub depth: u32,
    }
}

pub mod gen9 {
    use or_io::decl::*;

    #[record(size = 0x10, target = "gen9")]
    pub struct Sheet {
        pub depth: u32,
        pub width: u16,
        pub height: u16,
        #[pad_after(4)]
        pub layers: u32,
    }
}

/// What each target lays out its own way; an album points at it.
pub trait Edition: TargetMarker {
    type Sheet: Owned<Raw: Record> + Default + Debug + Clone + PartialEq;
}

impl Edition for Gen8 {
    type Sheet = gen8::Sheet;
}

impl Edition for Gen9 {
    type Sheet = gen9::Sheet;
}

/// A generic record another holds, over the same target.
#[record(size = 0x08)]
pub struct Page<T: Edition> {
    pub sheet: Option<Box<T::Sheet>>,
}

/// A root generic over its target, Legacy by default.
#[record(size = 0x30)]
pub struct Album<T: Edition = Gen8> {
    pub cover: Box<T::Sheet>,
    #[len(field = "sheet_count")]
    pub sheets: Vec<T::Sheet>,
    pub pages: Vec<Page<T>>,
    pub title: String,
    #[pad_after(4)]
    sheet_count: u32,
}

/// A run held in chunks, as a navmesh splits its pools: a generic record holding another over its element.
#[record(size = 0x18)]
pub struct Chunked<T> {
    #[len(field = "chunk_count")]
    pub chunks: Vec<Chunk<T>>,
    #[len(field = "chunk_count")]
    pub starts: Vec<u32>,
    #[pad_after(4)]
    chunk_count: u32,
}

#[record(size = 0x10)]
pub struct Chunk<T> {
    #[len(field = "count")]
    pub items: Vec<T>,
    #[pad_after(4)]
    count: u32,
}

/// One chunked run of a scalar and one of a record.
#[record(size = 0x10)]
pub struct Shelf {
    pub indices: Option<Box<Chunked<u16>>>,
    pub marks: Option<Box<Chunked<Mark>>>,
}

/// A record generic over its target that points back at its root, as a particle effect rule points at its list.
#[record(size = 0x10)]
pub struct Note<T: Edition> {
    binder: Back<Binder<T>>,
    #[pad_after(4)]
    pub number: u32,
}

#[record(size = 0x10)]
pub struct Binder<T: Edition = Gen8> {
    pub notes: Vec<Option<Box<Note<T>>>>,
}

fn pack(target: &str) -> Arc<Pack> {
    let roots: &[fn(&mut Reach)] = match target {
        "gen8" => &[
            root::<Raw<Album<Gen8>>>,
            root::<Raw<Shelf>>,
            root::<Raw<Binder<Gen8>>>,
        ],
        _ => &[root::<Raw<Album<Gen9>>>, root::<Raw<Binder<Gen9>>>],
    };
    Arc::new(describe("synthetic", target, roots).expect("describes"))
}

/// The RSC7 version an album file states for each target.
fn version_of(target: Generation) -> u32 {
    if target == Generation::Gen8 {
        1
    } else {
        2
    }
}

fn target_of(version: u32) -> Result<Generation, Error> {
    match version {
        1 => Ok(Generation::Gen8),
        2 => Ok(Generation::Gen9),
        v => Err(Error::NotAResource(format!(
            "version {v} is not an album's"
        ))),
    }
}

fn invalid(e: impl ToString) -> Error {
    Error::Invalid {
        what: "Invalid data".into(),
        why: e.to_string(),
    }
}

/// `value` laid out by the canonical writer: the image, its virtual size and where its root is.
fn build<T: Owned>(target: &str, value: &T) -> Result<(Vec<u8>, usize, usize), Error> {
    let pack = pack(target);
    let tree = value.to_element(&Cx::new(pack.plans().clone()))?;
    let built = or_io::write::build(&pack, &tree).map_err(invalid)?;
    let virtual_size = built.virtual_data.len();
    let mut bytes = built.virtual_data;
    bytes.extend_from_slice(&built.physical_data);
    Ok((
        bytes,
        virtual_size,
        (built.root - FIXED_VIRTUAL_BASE) as usize,
    ))
}

fn read<T: Owned>(target: &str, bytes: &[u8], virtual_size: usize, root: usize) -> Result<T, Error>
where
    Raw<T>: Record,
{
    let aligned = Aligned::from_bytes(bytes);
    let image = desc::Image::new(aligned.bytes(), virtual_size);
    let doc = Doc::<Raw<T>>::read(pack(target), image, root).map_err(invalid)?;
    T::from_element(doc.value())
}

/// An album as an RSC7 file whose version names its target, as a declared root is.
impl<T: Edition> File for Album<T> {
    const EXTENSION: &'static str = "album";

    fn from_bytes(file: &[u8]) -> Result<Self, Error> {
        let opened = Rsc7::open(file).map_err(|e| Error::NotAResource(e.to_string()))?;
        let found = target_of(opened.version)?;
        if Some(found) != Generation::from_slug(T::ID) {
            return Err(Error::WrongTarget {
                ext: Self::EXTENSION,
                type_name: <Raw<Self> as Described>::name().into(),
                found: found.edition_label(),
            });
        }
        read(T::ID, &opened.data, opened.virtual_size as usize, 0)
    }

    fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let (mut bytes, virtual_size, root) = build(T::ID, self)?;
        if root != 0 {
            return Err(invalid(format!("the root landed at {root:#x}")));
        }
        let physical = bytes.split_off(virtual_size);
        let target = Generation::from_slug(T::ID).expect("a target");
        let spec = Authoring::new(
            DatResourceFileType::Custom(version_of(target)),
            flate2::Compression::default(),
        );
        Rsc7::author(spec, bytes, physical).map_err(invalid)
    }
}

/// The Legacy default's own `open`: `Album::open` names no target, and an Enhanced file is refused.
impl Album {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        <Self as File>::open(path)
    }
}

fn dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("generic_owned");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn legacy_album() -> Album<Gen8> {
    let sheet = |w| gen8::Sheet {
        width: w,
        height: 2,
        depth: 1,
        ..Default::default()
    };
    Album {
        cover: Box::new(sheet(4)),
        sheets: vec![sheet(8), sheet(16)],
        pages: vec![
            Page {
                sheet: Some(Box::new(sheet(32))),
                ..Default::default()
            },
            Page::default(),
        ],
        title: "legacy".into(),
        ..Default::default()
    }
}

fn enhanced_album() -> Album<Gen9> {
    let sheet = |w| gen9::Sheet {
        depth: 1,
        width: w,
        height: 2,
        layers: 3,
        ..Default::default()
    };
    Album {
        cover: Box::new(sheet(4)),
        sheets: vec![sheet(8)],
        pages: vec![Page {
            sheet: Some(Box::new(sheet(64))),
            ..Default::default()
        }],
        title: "enhanced".into(),
        ..Default::default()
    }
}

#[test]
fn an_album_opened_as_the_other_target_is_refused_by_name() {
    let legacy = dir().join("wrong_legacy.album");
    let enhanced = dir().join("wrong_enhanced.album");
    legacy_album().save_as(&legacy).unwrap();
    enhanced_album().save_as(&enhanced).unwrap();

    let why = Album::open(&enhanced).unwrap_err();
    assert!(
        matches!(
            why,
            Error::WrongTarget {
                found: "Enhanced",
                ..
            }
        ),
        "{why:?}"
    );
    let why = why.to_string();
    assert!(
        why.contains("Enhanced") && why.contains("`or_io::open`"),
        "{why}"
    );
    let why = Album::<Gen9>::open(&legacy).unwrap_err().to_string();
    assert!(
        why.contains("Legacy") && why.contains("`or_io::open`"),
        "{why}"
    );
}
