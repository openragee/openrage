//! One declaration read typed and through the tree, saved to a fixed point,
//! edited, and held to `offset_of!` — on invented types, so hosted CI runs it.

mod synthetic;

use std::mem::{offset_of, size_of};
use std::sync::Arc;

use or_io::decl::{self, Aligned, Doc, Gen8, Gen9, Raw, View};
use or_io::desc::{self, FieldRepr, Pack};
use synthetic::*;

fn pack(target: &str) -> Arc<Pack> {
    let roots: &[fn(&mut decl::Reach)] = match target {
        "gen8" => &[decl::root::<Raw<Catalogue>>],
        _ => &[decl::root::<Raw<Frame<Gen9>>>],
    };
    Arc::new(
        decl::describe("synthetic", target, roots).expect("the synthetic declarations describe"),
    )
}

fn aligned(image: &synthetic::Image) -> (Aligned, usize) {
    (Aligned::from_bytes(&image.bytes), image.virtual_size)
}

/// Everything a typed read of a catalogue says, pointers followed and addresses left out.
fn facts(c: View<'_, Raw<Catalogue>>) -> Vec<String> {
    let mut out = vec![
        format!("header {:?}", *View::get(&c.header())),
        format!("shape {}", c.header.shape.get()),
        format!("name {:?}", c.name().unwrap()),
        format!("points {:?}", c.points().unwrap().as_slice()),
        format!(
            "flags {:#x} unknown {:#x} stamp {:#x}",
            c.flags, c.reserved, c.stamp
        ),
        format!("primary {:?}", c.primary().unwrap().map(|p| *View::get(&p))),
        format!("spare {:?}", c.spare().unwrap().map(|p| *View::get(&p))),
        format!("tags {:?}", c.tags().unwrap().as_slice()),
        format!("tail {:?}", c.tail().unwrap().as_slice()),
    ];
    let held = c.held().unwrap().expect("held");
    let slots = held.items().unwrap();
    for i in 0..slots.len() {
        out.push(format!(
            "held[{i}] {:?}",
            slots.follow(i).unwrap().map(|p| *View::get(&p))
        ));
    }
    let channels = c.held_channels().unwrap().expect("held channels");
    let channel = channels
        .items()
        .unwrap()
        .follow(0)
        .unwrap()
        .expect("a channel");
    out.push(format!(
        "channel {:?} {:?}",
        *View::get(&channel.first()),
        *View::get(&channel.second())
    ));
    out.push(format!(
        "selected {:?}",
        channel.selected().unwrap().map(|p| *View::get(&p))
    ));
    let order = channel.order().unwrap();
    out.push(format!("order len {}", order.len()));
    let frame = c.frame().unwrap().expect("frame");
    let swatch = frame.swatch().unwrap().expect("swatch");
    out.push(format!(
        "frame {} swatch {}x{} pixels {:?}",
        frame.index,
        swatch.width,
        swatch.height,
        swatch.pixels().unwrap().as_slice()
    ));
    out
}

#[test]
fn a_declaration_describes_itself_as_offset_of_does() {
    let pack = pack("gen8");
    let expect = |name: &str, size: usize, fields: &[(&str, usize)]| {
        let ty = pack
            .type_by_name(name)
            .unwrap_or_else(|| panic!("`{name}` is described"));
        assert_eq!(ty.size, size, "`{name}`'s size");
        let described: Vec<(&str, usize)> = ty
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect();
        assert_eq!(described, fields, "`{name}`'s fields");
    };
    expect(
        "Header",
        size_of::<Raw<Header>>(),
        &[
            ("magic", offset_of!(Raw<Header>, magic)),
            ("version", offset_of!(Raw<Header>, version)),
            ("shape", offset_of!(Raw<Header>, shape)),
            ("visible", offset_of!(Raw<Header>, visible)),
            ("id", offset_of!(Raw<Header>, id)),
            ("reserved", offset_of!(Raw<Header>, reserved)),
            ("centre", offset_of!(Raw<Header>, centre)),
        ],
    );
    expect(
        "Catalogue",
        size_of::<Raw<Catalogue>>(),
        &[
            ("header", offset_of!(Raw<Catalogue>, header)),
            ("name", offset_of!(Raw<Catalogue>, name)),
            ("points", offset_of!(Raw<Catalogue>, points)),
            ("point_count", offset_of!(Raw<Catalogue>, point_count)),
            ("flags", offset_of!(Raw<Catalogue>, flags)),
            ("reserved", offset_of!(Raw<Catalogue>, reserved)),
            ("primary", offset_of!(Raw<Catalogue>, primary)),
            ("spare", offset_of!(Raw<Catalogue>, spare)),
            ("tags", offset_of!(Raw<Catalogue>, tags)),
            ("held", offset_of!(Raw<Catalogue>, held)),
            ("held_channels", offset_of!(Raw<Catalogue>, held_channels)),
            ("channel", offset_of!(Raw<Catalogue>, channel)),
            ("frame", offset_of!(Raw<Catalogue>, frame)),
            ("tail_count", offset_of!(Raw<Catalogue>, tail_count)),
            ("stamp", offset_of!(Raw<Catalogue>, stamp)),
            ("tail", offset_of!(Raw<Catalogue>, tail)),
        ],
    );
    expect(
        "Holder<Point>",
        size_of::<Raw<Holder<Point>>>(),
        &[
            ("items", offset_of!(Raw<Holder<Point>>, items)),
            ("count", offset_of!(Raw<Holder<Point>>, count)),
        ],
    );
    expect(
        "Channel",
        size_of::<Raw<Channel>>(),
        &[
            ("first", offset_of!(Raw<Channel>, first)),
            ("second", offset_of!(Raw<Channel>, second)),
            ("selected", offset_of!(Raw<Channel>, selected)),
            ("order", offset_of!(Raw<Channel>, order)),
        ],
    );
    let frame = pack
        .type_by_name("Frame")
        .expect("a target parameter leaves no trace in the name");
    assert_eq!(frame.size, size_of::<Raw<Frame<Gen8>>>());
    assert_eq!(size_of::<Raw<Frame<Gen8>>>(), size_of::<Raw<Frame<Gen9>>>());

    let catalogue = pack.type_by_name("Catalogue").expect("described");
    let field = |n: &str| {
        catalogue
            .fields
            .iter()
            .find(|f| f.name == n)
            .unwrap()
            .repr
            .clone()
    };
    assert!(
        catalogue.fields.iter().all(|f| !f.name.starts_with("_pad")),
        "padding is left undescribed, so the writer writes it as zero"
    );
    assert!(matches!(field("tail"), FieldRepr::Trailing { .. }));
    assert!(matches!(field("tags"), FieldRepr::AtArray(_)));
    assert_eq!(
        catalogue
            .fields
            .iter()
            .find(|f| f.name == "stamp")
            .unwrap()
            .note
            .as_deref(),
        Some("a checksum nothing reads")
    );
}

#[test]
fn a_record_saves_to_a_fixed_point() {
    let pack = pack("gen8");
    let image = catalogue();
    let (bytes, virtual_size) = aligned(&image);
    let img = desc::Image::new(bytes.bytes(), virtual_size);
    let before = facts(View::at_offset(img, 0).unwrap());

    let first = Doc::<Raw<Catalogue>>::read(pack.clone(), img, 0)
        .unwrap()
        .save()
        .expect("first save");
    let after = facts(
        first
            .view::<Raw<Catalogue>>()
            .expect("the save reads back typed"),
    );
    assert_eq!(before, after, "the first save is value-equivalent");

    let second = Doc::<Raw<Catalogue>>::read(pack.clone(), first.image(), first.root)
        .unwrap()
        .save()
        .unwrap();
    assert_eq!(
        first.bytes.bytes(),
        second.bytes.bytes(),
        "the second save is byte-identical"
    );
    assert_eq!(first.virtual_size, second.virtual_size);
    let third = Doc::<Raw<Catalogue>>::read(pack, second.image(), second.root)
        .unwrap()
        .save()
        .unwrap();
    assert_eq!(second.bytes.bytes(), third.bytes.bytes(), "and stays so");
}

#[test]
fn unknown_regions_are_carried_and_padding_is_written_as_zero() {
    let pack = pack("gen8");
    let image = catalogue();
    let (bytes, virtual_size) = aligned(&image);
    let img = desc::Image::new(bytes.bytes(), virtual_size);
    let saved = Doc::<Raw<Catalogue>>::read(pack, img, 0)
        .unwrap()
        .save()
        .unwrap();
    let c = saved.view::<Raw<Catalogue>>().unwrap();
    assert_eq!(
        c.reserved, 0x1234_5678,
        "an unknown field survives the save untouched"
    );
    assert_eq!(c.header.reserved, 0xDEAD_BEEF);
    assert_eq!(
        c.header.centre.w.to_bits(),
        0x7FC0_0001,
        "a NaN's payload is carried"
    );
    let root = saved.root;
    assert_eq!(
        &saved.bytes.bytes()[root + 0x7c..root + 0x80],
        &[0; 4],
        "declared padding is zero"
    );
    let held = c.held().unwrap().unwrap();
    let at = View::offset(&held);
    assert_eq!(&saved.bytes.bytes()[at + 0x0a..at + 0x10], &[0; 6]);
    assert_eq!(
        &image.bytes[0x16a..0x170],
        &[0xAA; 6],
        "the source padding was dirty"
    );
}

/// ⚠ A variant's first doc line is pack data: it is what renders a value as `Geometry (4)`.
#[test]
fn every_declared_enum_variant_carries_its_note() {
    let mut silent = Vec::new();
    for format in or_io::gta5::formats::FORMATS {
        for target in format.targets() {
            let pack = format.description(target).expect("describes");
            for e in &pack.enums {
                for v in e.variants.iter().filter(|v| v.note.is_none()) {
                    silent.push(format!("{}::{} ({})", e.name, v.name, format.ext));
                }
            }
        }
    }
    silent.sort();
    silent.dedup();
    assert!(silent.is_empty(), "no note: {silent:#?}");
}
