//! A `#[codec]` field on invented owned records shaped for the drawable
//! codecs: a Legacy parameter list, a bone-tag table and an Enhanced parameter
//! block. Each value built from scratch saves through the canonical writer,
//! reads back through the codecs' readers equal to itself, and saves again to
//! the same bytes; a save whose codec cannot state what it holds is refused.

use std::mem::size_of;
use std::sync::Arc;

use or_io::constants::FIXED_VIRTUAL_BASE;
use or_io::container::paging::ResourceHeap;
use or_io::decl::{self, Aligned, Hash32, Owned, Plain, Raw, Record, Vec4, WriteCtx};
use or_io::desc::{Pack, TypeName};
use or_io::gta5::drawable_codecs;
use or_io::gta5::drawable_codecs::gen8::{EntryData, GrcInstanceDataEntry};
use or_io::write::{build_into_with, read_using, ElementTypes};

pub mod legacy {
    use or_io::decl::*;
    use or_io::gta5::drawable_codecs::gen8::GrcInstanceDataEntry as OwnedEntry;
    use or_io::gta5::drawable_codecs::BoneTags;

    #[record(size = 0x10, target = "gen8")]
    pub struct GrcTextureReference {
        pub name: Hash32,
        pub width: u16,
        pub height: u16,
        pub depth: u32,
        _pad_0x0c: u32,
    }

    #[record(size = 0x10, target = "gen8")]
    pub struct GrcInstanceDataEntry {
        pub count: u8,
        pub register: u8,
        _pad_0x02: [u8; 6],
        pub data: Ptr<Opaque>,
    }

    #[record(size = 0x18, target = "gen8")]
    pub struct GrcInstanceData {
        #[codec(Ptr<[Raw<GrcInstanceDataEntry>]>)]
        #[len(field = "count")]
        pub entries: Vec<OwnedEntry<Option<Box<GrcTextureReference>>>>,
        pub shader: Hash32,
        count: u8,
        texture_count: u8,
        spu_size: u16,
        total_size: u16,
        _pad_0x12: [u8; 6],
    }

    #[record(size = 0x10, target = "gen8")]
    pub struct Bone {
        pub bone_id: u16,
        pub parent: i16,
        pub flags: u32,
        pub weight: f32,
        _pad_0x0c: u32,
    }

    #[record(size = 0x18, target = "gen8")]
    pub struct CrSkeletonData {
        #[codec(Ptr<Opaque>)]
        bone_tags: BoneTags,
        #[len(field = "num_bones")]
        pub bones: Vec<Bone>,
        #[init(7)]
        bone_tag_slot_count: u16,
        num_bones: u16,
        _pad_0x14: u32,
    }
}

pub mod enhanced {
    use or_io::decl::*;
    use or_io::gta5::drawable_codecs::gen9::Params;

    #[record(size = 0x08, target = "gen9")]
    pub struct GrcTextureReferenceG9 {
        pub name: Hash32,
        pub width: u16,
        pub height: u16,
    }

    #[record(size = 0x08, target = "gen9")]
    pub struct ShaderParamInfos {
        num_buffers: u8,
        num_textures: u8,
        num_unknowns: u8,
        num_samplers: u8,
        pub buffer_copies: u8,
        _pad_0x05: [u8; 3],
    }

    #[record(size = 0x30, target = "gen9")]
    pub struct GrcInstanceDataG9 {
        pub shader: Hash32,
        _pad_0x04: u32,
        #[codec(Ptr<Opaque>)]
        pub params: Params<Option<Box<GrcTextureReferenceG9>>>,
        texture_refs: Ptr<Opaque>,
        other_refs: Ptr<Opaque>,
        pub param_infos: Box<ShaderParamInfos>,
        param_data_size: u16,
        _pad_0x2a: [u8; 6],
    }
}

fn pack(target: &str) -> Arc<Pack> {
    let roots: &[fn(&mut decl::Reach)] = if target == "gen8" {
        &[
            decl::root::<Raw<legacy::GrcInstanceData>>,
            decl::root::<Raw<legacy::GrcTextureReference>>,
            decl::root::<Raw<legacy::CrSkeletonData>>,
        ]
    } else {
        &[
            decl::root::<Raw<enhanced::GrcInstanceDataG9>>,
            decl::root::<Raw<enhanced::GrcTextureReferenceG9>>,
        ]
    };
    Arc::new(decl::describe("synthetic", target, roots).expect("describes"))
}

/// A value laid out by the canonical writer with the drawable codecs: the image, its virtual size and its root.
fn save<T: Owned>(target: &str, value: &T) -> Result<(Aligned, usize, usize), String> {
    let pack = pack(target);
    let tree = value
        .to_element(&WriteCtx::new(pack.plans().clone()))
        .map_err(|e| e.to_string())?;
    let mut heap = ResourceHeap::new();
    let root = build_into_with(&mut heap, &pack, &tree, &drawable_codecs::writers())
        .map_err(|e| e.to_string())?;
    let (virtual_data, physical_data, _, _) = heap.finish_with_fixups();
    let virtual_size = virtual_data.len();
    let mut bytes = virtual_data;
    bytes.extend_from_slice(&physical_data);
    Ok((
        Aligned::from_bytes(&bytes),
        virtual_size,
        (root - FIXED_VIRTUAL_BASE) as usize,
    ))
}

fn open<T: Owned>(target: &str, saved: &(Aligned, usize, usize)) -> Result<T, String>
where
    Raw<T>: Record,
{
    let pack = pack(target);
    let image = or_io::desc::Image::new(saved.0.bytes(), saved.1);
    let name = TypeName(decl::intern(&<Raw<T> as decl::Described>::name()));
    let tree = read_using(
        &pack,
        name,
        image,
        saved.2,
        &ElementTypes::new(),
        &drawable_codecs::readers(),
    )
    .map_err(|e| e.to_string())?;
    T::from_element(&tree).map_err(|e| e.to_string())
}

/// The root's raw layout as the save wrote it.
fn peek<T: Owned>(saved: &(Aligned, usize, usize)) -> Raw<T> {
    <Raw<T> as Plain>::read_from(&saved.0.bytes()[saved.2..]).expect("the root")
}

fn row(i: u32) -> Vec4 {
    Vec4 {
        x: i as f32,
        y: -(i as f32),
        z: 0.5,
        w: 1.0 / (i as f32),
    }
}

fn texture(name: &str) -> Option<Box<legacy::GrcTextureReference>> {
    Some(Box::new(legacy::GrcTextureReference {
        name: Hash32::of(name),
        width: 64,
        height: 32,
        depth: 1,
        ..Default::default()
    }))
}

fn material() -> legacy::GrcInstanceData {
    legacy::GrcInstanceData {
        entries: vec![
            GrcInstanceDataEntry {
                register: 0,
                name_hash: Hash32::of("diffuse"),
                data: EntryData::Texture(texture("brick")),
            },
            GrcInstanceDataEntry {
                register: 1,
                name_hash: Hash32::of("normal"),
                data: EntryData::Texture(None),
            },
            GrcInstanceDataEntry {
                register: 4,
                name_hash: Hash32::of("tint"),
                data: EntryData::Float(vec![row(1)]),
            },
            GrcInstanceDataEntry {
                register: 5,
                name_hash: Hash32::of("matrix"),
                data: EntryData::Float(vec![row(2), row(3), row(4)]),
            },
        ],
        shader: Hash32::of("default"),
        ..Default::default()
    }
}

/// A file whose list has a texture behind a constant, as a tool that appends a sampler writes it.
#[test]
fn a_texture_a_file_puts_after_a_constant_opens_ahead_of_it() {
    let value = material();
    let (bytes, virtual_size, root) = save("gen8", &value).unwrap();
    let raw = peek::<legacy::GrcInstanceData>(&(bytes.clone(), virtual_size, root));
    let entry = size_of::<Raw<legacy::GrcInstanceDataEntry>>();
    let table = (raw.entries.raw() - FIXED_VIRTUAL_BASE) as usize;
    let hashes = table + usize::from(raw.spu_size);

    // Entries 1 and 2, `normal` and `tint`, trade places, each with its hash.
    let mut edited = bytes.bytes().to_vec();
    for (at, len) in [(table + entry, entry), (hashes + 4, 4)] {
        let (a, b) = edited[at..at + 2 * len].split_at_mut(len);
        a.swap_with_slice(b);
    }
    let file = (Aligned::from_bytes(&edited), virtual_size, root);

    let opened: legacy::GrcInstanceData = open("gen8", &file).unwrap();
    assert_eq!(opened, value, "the textures lead once it is open");
    assert_eq!(
        save("gen8", &opened).unwrap().0.bytes(),
        bytes.bytes(),
        "and it saves as the one that does"
    );
}
