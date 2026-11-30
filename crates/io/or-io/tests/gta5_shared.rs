//! The engine's shared primitives, embedded in an invented record: each type's
//! description is what `offset_of!` says, each round-trips owned, and each
//! lays out its leaves as the private description's type of the same name.

use std::mem::{offset_of, size_of};
use std::sync::Arc;

use or_io::decl::{self, Raw};
use or_io::desc::{FieldRepr, Pack};
use or_io::gta5::shared::{
    AtBitSet, DatBase, Mat33V, Mat34V, PgBaseRefCounted, QuatV, SpdAABB, SpdSphere,
};

mod specimen {
    use or_io::decl::*;
    use or_io::gta5::shared::*;

    /// Every shared primitive once, by value; nothing here is a game's.
    #[record(size = 0xe0)]
    pub struct Specimen {
        pub counted: PgBaseRefCounted,
        pub data: DatBase,
        pub rotation: QuatV,
        pub basis: Mat33V,
        pub transform: Mat34V,
        pub sphere: SpdSphere,
        pub aabb: SpdAABB,
        pub pins: AtBitSet,
    }
}
use specimen::Specimen;

const SHARED: [&str; 8] = [
    "PgBaseRefCounted",
    "DatBase",
    "QuatV",
    "Mat33V",
    "Mat34V",
    "SpdSphere",
    "SpdAABB",
    "AtBitSet",
];

fn description() -> Arc<Pack> {
    Arc::new(
        decl::describe("synthetic", "gen8", &[decl::root::<Raw<Specimen>>]).expect("describes"),
    )
}

#[test]
fn each_description_is_what_offset_of_says() {
    let pack = description();
    let ty = |n: &str| pack.type_by_name(n).unwrap_or_else(|| panic!("{n}"));
    let at = |t: &str, f: &str| {
        ty(t)
            .field_by_name(f)
            .unwrap_or_else(|| panic!("{t}.{f}"))
            .offset
    };
    for (name, size) in [
        ("PgBaseRefCounted", size_of::<Raw<PgBaseRefCounted>>()),
        ("DatBase", size_of::<Raw<DatBase>>()),
        ("QuatV", size_of::<Raw<QuatV>>()),
        ("Mat33V", size_of::<Raw<Mat33V>>()),
        ("Mat34V", size_of::<Raw<Mat34V>>()),
        ("SpdSphere", size_of::<Raw<SpdSphere>>()),
        ("SpdAABB", size_of::<Raw<SpdAABB>>()),
        ("AtBitSet", size_of::<Raw<AtBitSet>>()),
        ("Specimen", size_of::<Raw<Specimen>>()),
    ] {
        assert_eq!(ty(name).size, size, "{name}");
    }
    for (f, o) in [
        ("x", offset_of!(Raw<QuatV>, x)),
        ("y", offset_of!(Raw<QuatV>, y)),
        ("z", offset_of!(Raw<QuatV>, z)),
        ("w", offset_of!(Raw<QuatV>, w)),
    ] {
        assert_eq!(at("QuatV", f), o, "QuatV.{f}");
    }
    for (f, o) in [
        ("col0", offset_of!(Raw<Mat33V>, col0)),
        ("col1", offset_of!(Raw<Mat33V>, col1)),
        ("col2", offset_of!(Raw<Mat33V>, col2)),
    ] {
        assert_eq!(at("Mat33V", f), o, "Mat33V.{f}");
    }
    for (f, o) in [
        ("col0", offset_of!(Raw<Mat34V>, col0)),
        ("col1", offset_of!(Raw<Mat34V>, col1)),
        ("col2", offset_of!(Raw<Mat34V>, col2)),
        ("col3", offset_of!(Raw<Mat34V>, col3)),
    ] {
        assert_eq!(at("Mat34V", f), o, "Mat34V.{f}");
    }
    assert_eq!(
        at("SpdSphere", "center_and_radius"),
        offset_of!(Raw<SpdSphere>, center_and_radius)
    );
    assert_eq!(at("SpdAABB", "min"), offset_of!(Raw<SpdAABB>, min));
    assert_eq!(at("SpdAABB", "max"), offset_of!(Raw<SpdAABB>, max));
    assert_eq!(at("AtBitSet", "bits"), offset_of!(Raw<AtBitSet>, bits));
    assert_eq!(
        at("AtBitSet", "bit_size"),
        offset_of!(Raw<AtBitSet>, bit_size)
    );
    for name in SHARED {
        assert!(
            ty("Specimen")
                .fields
                .iter()
                .any(|f| matches!(&f.repr, FieldRepr::Inline { type_name } if type_name == name)),
            "{name} is embedded by value"
        );
    }
}
