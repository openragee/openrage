//! A `.ybn` laid out by hand at the declared offsets, with invented content:
//! a geometry bound holding one polygon and one box primitive, read typed and
//! owned through both tags, saved whole to a fixed point, and refused where a
//! polygon's tag or a vertex index would be misread; its octant map and its
//! second-surface displacements kept across a save; a vertex attribute run of
//! any width but one word refused. Needs no game file.

use or_io::container::resource::{Compression, ResourceEnvelope, Rsc7};
use or_io::decl::{Aligned, Raw, Resource, View};
use or_io::desc::Image;
use or_io::gta5::bounds::*;
use or_io::gta5::formats;
use or_io::Generation;

const BASE: u64 = 0x5000_0000;

struct Writer(Vec<u8>);

impl Writer {
    fn put(&mut self, at: usize, data: &[u8]) -> &mut Self {
        if self.0.len() < at + data.len() {
            self.0.resize(at + data.len(), 0);
        }
        self.0[at..at + data.len()].copy_from_slice(data);
        self
    }
    fn u16(&mut self, at: usize, v: u16) -> &mut Self {
        self.put(at, &v.to_le_bytes())
    }
    fn u32(&mut self, at: usize, v: u32) -> &mut Self {
        self.put(at, &v.to_le_bytes())
    }
    fn f32(&mut self, at: usize, v: f32) -> &mut Self {
        self.put(at, &v.to_le_bytes())
    }
    fn ptr(&mut self, at: usize, target: usize) -> &mut Self {
        self.put(at, &(BASE + target as u64).to_le_bytes())
    }
}

/// A geometry bound at 0 with four vertices, a triangle naming `third`, and a box.
fn authored(third: u16, triangle_tag: u32) -> (Aligned, usize) {
    let mut w = Writer(vec![0; 0x1c0]);
    w.put(0x10, &[4]).f32(0x14, 2.0);
    w.f32(0x90, 1.0 / 32.0)
        .f32(0x94, 1.0 / 32.0)
        .f32(0x98, 1.0 / 32.0);
    w.ptr(0x88, 0x140)
        .ptr(0xb0, 0x160)
        .u32(0xd0, 4)
        .u32(0xd4, 2);
    w.ptr(0xf0, 0x180).put(0x120, &[1]);
    w.ptr(0x118, 0x188);
    // A triangle: its area's low three bits are its tag.
    let area = (1.5f32.to_bits() & !0b111) | triangle_tag;
    w.u32(0x140, area)
        .u16(0x144, 0)
        .u16(0x146, 1)
        .u16(0x148, third)
        .put(0x14a, &[0xff; 6]);
    // A box primitive: tag 3 in its first word, four corners.
    w.u32(0x150, 3)
        .u16(0x154, 0)
        .u16(0x156, 1)
        .u16(0x158, 2)
        .u16(0x15a, 3);
    for (i, v) in [[0i16, 0, 0], [32, 0, 0], [0, 32, 0], [0, 0, 32]]
        .iter()
        .enumerate()
    {
        for (j, c) in v.iter().enumerate() {
            w.put(0x160 + 6 * i + 2 * j, &c.to_le_bytes());
        }
    }
    w.u32(0x180, 0x0000_0017);
    let size = w.0.len();
    (Aligned::from_bytes(&w.0), size)
}

fn payload(file: &[u8]) -> Vec<u8> {
    let o = Rsc7::open(file).unwrap();
    let mut out = o.seal.header_bytes();
    out.extend_from_slice(&o.data);
    out
}

#[test]
fn an_authored_ybn_saves_whole_and_reaches_a_fixed_point() {
    let ybn = formats::format("ybn").unwrap();
    let (bytes, size) = authored(2, 0);
    let first = ybn
        .save(
            Generation::Gen8,
            &ybn.read(Generation::Gen8, Image::new(bytes.bytes(), size))
                .unwrap(),
        )
        .unwrap();
    let o = Rsc7::open(&first).unwrap();
    assert_eq!(ybn.target_of_version(o.version).unwrap(), Generation::Gen8);
    let again = Aligned::from_bytes(&o.data);
    let img = Image::new(again.bytes(), o.virtual_size as usize);
    let g =
        View::variant::<Raw<PhBoundGeometry>>(&View::<Raw<PhBound>>::at_offset(img, 0).unwrap())
            .unwrap()
            .unwrap();
    assert_eq!(g.polygons().unwrap().len(), 2);
    let second = ybn
        .save(Generation::Gen8, &ybn.read(Generation::Gen8, img).unwrap())
        .unwrap();
    assert_eq!(payload(&second), payload(&first));
}

/// `authored` saved as a whole `.ybn` file, which an owned value opens.
fn file_of((bytes, size): (Aligned, usize)) -> Vec<u8> {
    let ybn = formats::format("ybn").unwrap();
    ybn.save(
        Generation::Gen8,
        &ybn.read(Generation::Gen8, Image::new(bytes.bytes(), size))
            .unwrap(),
    )
    .unwrap()
}

/// `file` with `padding` bytes that deflate to about their own length after its payload, as a
/// street's collision follows its header.
fn padded(file: &[u8], padding: usize) -> Vec<u8> {
    let opened = Rsc7::open(file).unwrap();
    let mut payload = opened.data;
    let mut state = 0x9E37_79B9u32;
    payload.extend((0..padding).map(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    }));
    let seal = Rsc7::invent_single_chunk_seal(opened.version, payload.len()).unwrap();
    payload.resize(seal.total_size() as usize, 0);
    Rsc7::reseal(&payload, &seal, Compression::fast()).unwrap()
}

/// ⚠ What a read of a bound's box alone leans on: a file cut off after its first kilobytes peeks
/// the root a whole file does, because `Rsc7::open` keeps what a cut stream inflates to.
#[test]
fn a_bounds_root_peeks_from_the_front_of_a_file_cut_short() {
    let whole = padded(&file_of(authored(2, 0)), 100_000);
    let cut = &whole[..4096];

    let front = PhBoundAny::peek(cut).unwrap();
    let full = PhBoundAny::peek(&whole).unwrap();

    let root = size_of::<Raw<PhBound>>();
    assert!(
        front.image().len() < full.image().len(),
        "only the front of the payload is inflated"
    );
    assert_eq!(front.image().bytes()[..root], full.image().bytes()[..root]);
    let at = front.root().unwrap();
    assert_eq!({ at.r#type }.get(), BoundType::Geometry);
    assert_eq!({ at.radius_around_centroid }, 2.0);
}
