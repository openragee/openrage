//! `openrage-cli world new-map` and `world archetypes` with no donor make a map and a type file from nothing: each opens as its
//! typed root, an entity asked for stands where it was put inside the extents, and what cannot be written is refused with no
//! file left behind.

use std::path::Path;
use std::process::ExitCode;

use glam::Vec3;
use or_io::decl::File;
use or_io::meta::instance::HashedString;
use or_io::meta::typed::CMapData;
use or_io::meta::{BinaryFormat, MetaDocument, SchemaLibrary};
use or_world_gta5::archetypes::ArchetypeIndex;
use or_world_gta5::create::{self, Placed};
use or_world_gta5::generate::{AssetKind, Authoring, DrawableFacts};

const BENCH: &str = "prop_bench_01a";

fn world(args: &[&str]) -> ExitCode {
    let mut all = vec!["world".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    or_cli::run(&all)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a scratch path is UTF-8")
}

fn vec3(v: or_io::decl::Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// A type file on disk that declares the bench, a cube two units on a side.
fn bench_types(dir: &Path) -> std::path::PathBuf {
    let mut types = create::types("hills_types");
    types.archetypes.push(create::archetype(
        &DrawableFacts {
            name: BENCH.into(),
            kind: AssetKind::Drawable,
            dictionary: None,
            bb_min: Vec3::splat(-1.0),
            bb_max: Vec3::splat(1.0),
            bs_centre: Vec3::ZERO,
            bs_radius: 3.0_f32.sqrt(),
        },
        &Authoring::default(),
    ));
    let path = dir.join("hills_types.ytyp");
    std::fs::write(
        &path,
        create::types_file(&types, BinaryFormat::Pso).expect("saves"),
    )
    .unwrap();
    path
}

#[test]
fn a_map_made_with_an_entity_places_it_where_it_was_put_inside_its_extents() {
    let scratch = tempfile::tempdir().unwrap();
    let types = bench_types(scratch.path());
    let map = scratch.path().join("hills.ymap");

    // ⚠ Made before the first command runs: a command installs the schema snapshot it finds, and under nextest this process has
    // none until then, so the two files below are one made with no snapshot and one made with whatever this machine has.
    let without_a_command = {
        let tree = MetaDocument::parse(&SchemaLibrary::default(), std::fs::read(&types).unwrap())
            .expect("the type file reads")
            .instance;
        let mut index = ArchetypeIndex::new();
        index.add(or_world_gta5::map_types::MapTypes::new(&tree).expect("a CMapTypes"));
        let mut made = create::map("hills");
        let placed = Placed {
            scale_xy: 2.0,
            scale_z: 3.0,
            flags: 0x20,
            ..Placed::at(
                HashedString::new(BENCH),
                Vec3::new(2000.0, -3000.0, 50.0),
                60.0,
            )
        };
        create::place(&mut made, &placed).expect("placed");
        create::map_file(&made, &index, BinaryFormat::Pso).expect("saves")
    };

    assert_eq!(
        world(&[
            "new-map",
            "--name",
            "hills",
            "--entity",
            BENCH,
            "--at",
            "2000,-3000,50",
            "--lod-dist",
            "60",
            "--scale",
            "2,3",
            "--flags",
            "0x20",
            "--types",
            text(&types),
            text(&map),
        ]),
        ExitCode::SUCCESS
    );
    let written = std::fs::read(&map).unwrap();
    assert_eq!(
        written, without_a_command,
        "the command writes the bytes the library writes with no snapshot installed"
    );
    let opened = CMapData::from_bytes(&written).expect("opens");
    assert!(opened.name == "hills");
    assert_eq!(opened.entities.len(), 1);
    let entity = &opened.entities[0];
    assert!(entity.archetype_name == BENCH);
    let at = Vec3::new(2000.0, -3000.0, 50.0);
    assert_eq!(vec3(entity.position), at);
    assert_eq!((entity.scale_xy, entity.scale_z), (2.0, 3.0));
    assert_eq!((entity.lod_dist, entity.flags), (60.0, 0x20));
    assert_eq!((entity.guid, entity.parent_index), (1, -1));
    // The cube is two on a side, scaled by two across and three up.
    assert_eq!(
        vec3(opened.entities_extents_min),
        at - Vec3::new(2.0, 2.0, 3.0)
    );
    assert_eq!(
        vec3(opened.entities_extents_max),
        at + Vec3::new(2.0, 2.0, 3.0)
    );
}
