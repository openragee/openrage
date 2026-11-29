//! What GTA V's world states that no rule of the kit asks and no comparison with the forest
//! sees: a map's gate by the weather, a drawable as the model its file states, the pieces of a
//! bound a box holds, a placement row, the link of an interior's entity, an instance's sphere,
//! a pack the title update patches, the hours of a time archetype, and the one copy of a map
//! the change sets of the packs leave in the game.

mod compare;
mod forest_fixture;
mod hand_built;
mod world_fixture;

use std::path::Path;
use std::sync::Arc;

use glam::{Quat, Vec3};
use or_job::{Cancel, Progress};
use or_world::caps::Capability;
use or_world::collision::OrientedBox;
use or_world::contract::{Keys, Opening, Worker, WorldInstall, WorldSpec, WorldTitle};
use or_world::driver::Driver;
use or_world::kept;
use or_world::model::{
    interior_key, AssetKey, Element, ElementFormat, Feed, FeedName, Gate, Index, Mesh, Model,
    Moment, PlacementRow, Semantic, SwitchId, Switched, EVERY_HOUR,
};
use or_world::streaming::{NodeState, ParentRef, View};
use or_world_gta5::state::{flags, NOT_BY_DEFAULT};
use or_world_gta5::WorldState;
use or_world_gta5::{Gta5Title, Gta5World, Linked, BOX, LEGACY, TITLE, WORDS};
use or_world_gta5::{MountedWorld, WorldIndex};

use forest_fixture::{
    arch, ent, install, manifest_bytes, map_around, map_file, types_file, Arch, Ent, Files, MapOf,
};
use world_fixture::{
    cube, dlc_list_bytes, hash, mount, mount_all, mount_in, write_archive, write_pack,
    write_pack_of,
};

/// The world of the install at `root` with no DLC, its index through the kept file under `scratch`, and the index `world_index` builds of the same mount by itself.
fn opened(root: &Path, scratch: &Path) -> (Arc<Gta5World>, Arc<Index>, WorldIndex) {
    let world = Arc::new(Gta5World::over(mount(root), root.to_path_buf()));
    let spec = WorldSpec::of(LEGACY, root);
    let file = kept::file_for(scratch, TITLE, &spec);
    let install: &dyn WorldInstall = &*world;
    let (index, _) = kept::refresh(TITLE, &spec, install, &file).expect("the index builds");
    let (reference, _) = WorldIndex::build(&MountedWorld::new(world.game(), root), None);
    (world, Arc::new(index), reference)
}

/// The kit's scene, opened.
fn scene() -> (
    tempfile::TempDir,
    Arc<Gta5World>,
    Arc<Index>,
    tempfile::TempDir,
) {
    let dir = install(&[("x64a.rpf", hand_built::files())]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, _) = opened(dir.path(), scratch.path());
    (dir, world, index, scratch)
}

fn key(name: &str) -> AssetKey {
    AssetKey(u64::from(hash(name)))
}

/// What the world's model reader gives for `asks`.
fn models(world: &Gta5World, index: &Index, asks: &[AssetKey]) -> Vec<(AssetKey, Model)> {
    let (mut out, mut worker) = (Vec::new(), Worker::new());
    WorldInstall::models(world).models(index, asks, &mut worker, &mut out);
    out
}

/// A map of one bench at `x` that only a request or its group lets in.
fn held_back(x: f32) -> MapOf {
    MapOf {
        flags: NOT_BY_DEFAULT,
        ..map_around(
            cube([x - 10.0, -10.0, -10.0], 20.0),
            vec![ent("bench", [x, 0.0, 0.0])],
        )
    }
}

#[test]
fn a_map_its_group_gates_by_the_weather_comes_in_under_the_weathers_the_group_names() {
    let both = flags::TIMED | flags::WEATHER;
    let files: Files = vec![
        map_file("m_rain", &held_back(0.0)),
        map_file("m_storm", &held_back(1000.0)),
        map_file("m_never", &held_back(2000.0)),
        types_file("props", &[arch("bench", 80.0)]),
        (
            "levels/_manifest.ymf".to_owned(),
            manifest_bytes(&[
                ("m_rain", flags::WEATHER, 0, &["RAIN"]),
                (
                    "m_storm",
                    both,
                    hand_built::NIGHT_HOURS,
                    &["RAIN", "THUNDER"],
                ),
                ("m_never", flags::WEATHER, 0, &[]),
            ]),
        ),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, reference) = opened(dir.path(), scratch.path());
    let weather = |name: &str| u64::from(WorldState::at(12, name).weather);
    let gate = |map: &str| {
        let id = index.named(u64::from(hash(map))).expect("a row");
        index.map(id).expect("a row").gate.clone()
    };
    assert_eq!(
        gate("m_rain"),
        Gate::When {
            hours: EVERY_HOUR,
            weathers: vec![weather("RAIN")]
        }
    );
    assert_eq!(
        gate("m_storm"),
        Gate::When {
            hours: hand_built::NIGHT_HOURS,
            weathers: vec![weather("RAIN"), weather("THUNDER")]
        }
    );
    // A group by the weather that names none lets its map in under no weather.
    assert_eq!(
        gate("m_never"),
        Gate::Held {
            switch: Some(SwitchId(hash("m_never")))
        }
    );
    let asked = [
        (0.0, 12, "RAIN", 1),
        (0.0, 12, "CLEAR", 0),
        (1000.0, 22, "RAIN", 1),
        (1000.0, 22, "THUNDER", 1),
        (1000.0, 12, "RAIN", 0),
        (1000.0, 22, "CLEAR", 0),
        (2000.0, 12, "RAIN", 0),
        (2000.0, 22, "CLEAR", 0),
    ];
    for (x, hour, under, draws) in asked {
        let eye = Vec3::new(x, 1.0, 1.0);
        let drawn = compare::compared(&world, &index, &reference, eye, (hour, under));
        assert_eq!(drawn, Ok(draws), "at {x}, {hour} h, {under}");
    }
}

#[test]
fn a_drawable_of_its_own_file_reads_as_the_levels_the_vertices_and_the_triangles_it_states() {
    let (_dir, world, index, _scratch) = scene();
    let read = models(&world, &index, &[key("hd_a"), key("lod_p")]);
    assert_eq!(
        read.iter().map(|(ask, _)| *ask).collect::<Vec<_>>(),
        [key("hd_a"), key("lod_p")]
    );
    let levels: Vec<usize> = read.iter().map(|(_, model)| model.lods.len()).collect();
    assert_eq!(levels, [2, 1]);
    // The file's own bytes, read back as the declared drawable, say what the model must.
    let bytes = hand_built::drawable_bytes("hd_a", 2);
    let stated =
        <or_io::gta5::GtaDrawable<or_io::decl::Gen8> as or_io::decl::File>::from_bytes(&bytes)
            .expect("the drawable reads");
    let geometry = &stated.base.lod_group.lods[0].models[0].geometries[0];
    let element = |semantic, format, offset| Element {
        semantic,
        format,
        offset,
    };
    for (level, lod) in read[0].1.lods.iter().enumerate() {
        assert_eq!(lod.distance, hand_built::LOD_DISTANCES[level]);
        let [mesh] = &lod.meshes[..] else {
            panic!("{} meshes at level {level}", lod.meshes.len());
        };
        assert_eq!(mesh.layout.stride, 32);
        assert_eq!(
            mesh.layout.elements,
            [
                element(Semantic::Position, ElementFormat::F32x3, 0),
                element(Semantic::Normal, ElementFormat::F32x3, 12),
                element(Semantic::TexCoord(0), ElementFormat::F32x2, 24),
            ]
        );
        assert_eq!(mesh.vertices, geometry.vertex_buffer.data);
        let stated: Vec<u32> = (geometry.index_buffer.indices.iter())
            .map(|index| u32::from(*index))
            .collect();
        assert_eq!(mesh.indices, stated);
        assert_eq!(mesh.indices, [0, 1, 2]);
    }
}

/// The corners of `mesh` as places, where its position is three floats at the front of a vertex.
fn corners(mesh: &Mesh) -> Vec<Vec3> {
    let stride = mesh.layout.stride as usize;
    let number = |bytes: &[u8]| f32::from_le_bytes(bytes.try_into().expect("four bytes"));
    (mesh.vertices.chunks_exact(stride))
        .map(|v| Vec3::new(number(&v[0..4]), number(&v[4..8]), number(&v[8..12])))
        .collect()
}

#[test]
fn the_box_is_a_closed_cube_of_side_one() {
    let files: Files = vec![types_file("props", &[arch("no_file", 80.0)])];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, _) = opened(dir.path(), scratch.path());
    let read = models(&world, &index, &[key("no_file"), BOX]);
    let [(BOX, cube)] = &read[..] else {
        panic!("{:?}", read.iter().map(|(ask, _)| *ask).collect::<Vec<_>>());
    };
    let [lod] = &cube.lods[..] else {
        panic!("{} levels", cube.lods.len());
    };
    let [mesh] = &lod.meshes[..] else {
        panic!("{} meshes", lod.meshes.len());
    };
    let corners = corners(mesh);
    assert_eq!(corners.len(), 8);
    assert!(corners.iter().all(|c| c.abs() == Vec3::splat(0.5)));
    assert_eq!(mesh.indices.len(), 36);
    // Every triangle faces out of the cube, and together they cover its six faces of area 1.
    let mut area = 0.0;
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|corner| corners[corner as usize]);
        let normal = (b - a).cross(c - a);
        assert!(normal.dot(a + b + c) > 0.0, "{triangle:?} faces inwards");
        area += normal.length() / 2.0;
    }
    assert_eq!(area, 6.0);
}

#[test]
fn the_last_copy_of_a_drawable_in_the_mounts_order_is_the_one_read() {
    let first: Files = vec![
        types_file("props", &[arch("bench", 80.0)]),
        (
            "models/bench.ydr".to_owned(),
            hand_built::drawable_bytes("bench", 2),
        ),
    ];
    let second: Files = vec![(
        "models/bench.ydr".to_owned(),
        hand_built::drawable_bytes("bench", 1),
    )];
    let dir = install(&[("x64a.rpf", first), ("x64b.rpf", second)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, reference) = opened(dir.path(), scratch.path());
    let files = reference.files();
    let last = (files.iter())
        .rfind(|(_, logical)| logical.ends_with("bench.ydr"))
        .expect("a copy");
    let levels = |bytes: &[u8]| {
        let read =
            <or_io::gta5::GtaDrawable<or_io::decl::Gen8> as or_io::decl::File>::from_bytes(bytes);
        let lods = read.expect("the drawable reads").base.lod_group.lods;
        lods.iter().filter(|lod| !lod.models.is_empty()).count()
    };
    let stated = levels(&world.source().open(last.0, last.1).expect("its bytes"));
    let read = models(&world, &index, &[key("bench")]);
    assert_eq!(read[0].1.lods.len(), stated);
    assert_eq!(stated, 1);
}

#[test]
fn a_box_about_the_floor_holds_pieces_of_its_bound_by_name_and_a_box_elsewhere_none() {
    let (_dir, world, index, _scratch) = scene();
    let install: &dyn WorldInstall = &*world;
    let mut worker = Worker::new();
    let about = |centre: Vec3| OrientedBox {
        centre,
        rotation: Quat::IDENTITY,
        half_extents: Vec3::splat(2.0),
    };
    let floor = Vec3::new(-5000.0, 0.0, hand_built::FLOOR);
    let held = install
        .overlap(&index, &about(floor), &mut worker)
        .expect("a world that states a collision query");
    let [(name, pieces)] = &held[..] else {
        panic!("{} bounds", held.len());
    };
    assert_eq!(*name, u64::from(hash("m_yard_0")));
    assert!(pieces.inside.len() + pieces.crossing.len() > 0);
    let above = install.overlap(&index, &about(floor + Vec3::Z * 30.0), &mut worker);
    assert_eq!(above.map(|held| held.len()).ok(), Some(0));
    let away = install.overlap(&index, &about(hand_built::NOWHERE), &mut worker);
    assert_eq!(away.map(|held| held.len()).ok(), Some(0));
    // A ray that stops short of the floor meets nothing, and one that reaches it meets it there.
    let from = floor + Vec3::Z * 5.0;
    let short = install.ray(&index, from, Vec3::NEG_Z, 4.0, &mut worker);
    assert_eq!(short.map(|hit| hit.is_none()).ok(), Some(true));
    let long = install.ray(&index, from, Vec3::NEG_Z, 6.0, &mut worker);
    let hit = long.ok().flatten().expect("the floor");
    assert!((hit.position - floor).length() < 1e-3, "{:?}", hit.position);
    assert!((hit.distance - 5.0).abs() < 1e-3 && hit.normal.z > 0.99);
}

#[test]
fn a_placement_row_states_the_entity_by_its_place_its_archetype_and_where_it_stands() {
    let (_dir, world, index, _scratch) = scene();
    let install: &dyn WorldInstall = &*world;
    let rows_of = |map: &str| {
        let id = index.named(u64::from(hash(map))).expect("a row");
        let mut rows = Vec::new();
        let read = install.indexer().placements(&index, id, &mut rows);
        read.map(|()| rows).map_err(|e| e.to_string())
    };
    let row = |node, archetype: &str, position| PlacementRow {
        node,
        archetype: u64::from(hash(archetype)),
        position,
    };
    assert_eq!(
        rows_of("m_hd"),
        Ok(vec![
            row(0, "hd_a", Vec3::new(150.0, 0.0, 0.0)),
            row(1, "hd_b", Vec3::new(-150.0, 0.0, 0.0)),
        ])
    );
    assert_eq!(
        rows_of("m_yard"),
        Ok(vec![row(0, "shop", Vec3::new(-5000.0, 0.0, 5.0))])
    );
}

#[test]
fn an_entity_of_an_interior_stands_under_the_instance_or_under_its_own_parent_there() {
    let inside = vec![
        Ent {
            lod_dist: 70.0,
            num_children: 1,
            ..ent("lamp", [1.0, 0.0, 0.0])
        },
        Ent {
            parent: Some((0, false)),
            lod_dist: 30.0,
            ..ent("bulb", [1.0, 0.0, 1.0])
        },
        ent("lamp", [3.0, 0.0, 0.0]),
    ];
    let types = [
        arch("lamp", 120.0),
        arch("bulb", 120.0),
        Arch {
            interior: Some(inside),
            ..arch("flat", 80.0)
        },
    ];
    let placing = map_around(
        cube([-50.0; 3], 100.0),
        vec![
            ent("lamp", [0.0, 0.0, 0.0]),
            Ent {
                interior: true,
                lod_dist: 80.0,
                ..ent("flat", [10.0, 10.0, 0.0])
            },
        ],
    );
    let files: Files = vec![map_file("m_flat", &placing), types_file("flat", &types)];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, _) = opened(dir.path(), scratch.path());
    let install: &dyn WorldInstall = &*world;
    let map = index.named(u64::from(hash("m_flat"))).expect("a row");
    let mut worker = Worker::new();
    let body = install.maps().read(&index, map, &mut worker);
    let body = body.unwrap_or_else(|e| panic!("{e}"));
    let [placed] = body.interiors() else {
        panic!("{} interiors", body.interiors().len());
    };
    assert_eq!((placed.node, placed.interior), (1, u64::from(hash("flat"))));
    let within = (install.maps()).interior(&index, map, &*body, placed, &mut worker);
    let within = within.unwrap_or_else(|e| panic!("{e}"));
    let links: Vec<_> = (within.nodes().iter())
        .map(|node| (node.parent, node.instance))
        .collect();
    let under = ParentRef {
        map: map.key(),
        node: 1,
    };
    let own = ParentRef {
        map: interior_key(map, 1),
        node: 0,
    };
    assert_eq!(
        links,
        [
            (Some(under), Some(0)),
            (Some(own), None),
            (Some(under), Some(2))
        ]
    );
}

#[test]
fn an_instance_is_laid_with_the_sphere_of_its_node_and_a_box_with_the_sphere_about_its_cube() {
    let scaled = Ent {
        scale: 4.0,
        ..ent("nowhere_declared", [10.0, 0.0, 0.0])
    };
    let map = map_around(
        cube([-50.0; 3], 100.0),
        vec![ent("bench", [0.0, 0.0, 0.0]), scaled],
    );
    let files: Files = vec![
        map_file("m_two", &map),
        types_file("props", &[arch("bench", 80.0)]),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, _) = opened(dir.path(), scratch.path());
    let install: Arc<dyn WorldInstall> = world.clone();
    let mut driver = Driver::new(install, Arc::clone(&index));
    let (view, noon) = (View::at(Vec3::new(5.0, 0.0, 1.0), 1.0), Moment::noon(0));
    driver.stream(&view, &noon, &Switched::default(), None, usize::MAX);
    let selected = driver.select(&view, &noon, &|_| NodeState::Ready);
    let of = &selected.instances;
    assert_eq!((of.len(), of.width()), (2, WORDS));
    let mut boxes = 0;
    for at in 0..of.len() {
        let node = driver.node(of.node[at]).expect("its node");
        let [x, y, z, radius] = of.sphere[at];
        assert_eq!(Vec3::new(x, y, z), node.position);
        match of.model_of(at) == Some(BOX) {
            // The cube of side 1 under the entity's scale of 4: half its diagonal.
            true => {
                boxes += 1;
                assert!((radius - 4.0 * 0.75f32.sqrt()).abs() < 1e-4, "{radius}");
            }
            // Half the diagonal of the box its archetype states, which the fixture makes of side 2.
            false => {
                assert_eq!(radius, node.radius);
                assert!((radius - 3.0f32.sqrt()).abs() < 1e-4, "{radius}");
            }
        }
    }
    assert_eq!(boxes, 1);
}

/// A driver of `world` that streamed and selected from `eye` at noon, every model ready.
fn seen_from(world: &Arc<Gta5World>, index: &Arc<Index>, eye: Vec3) -> Driver<'static> {
    let install: Arc<dyn WorldInstall> = world.clone();
    let mut driver = Driver::new(install, Arc::clone(index));
    let view = driver
        .policy()
        .view(eye, Vec3::ZERO, std::f32::consts::FRAC_PI_4);
    let noon = Moment::noon(hand_built::weather());
    driver.stream(&view, &noon, &Switched::default(), None, usize::MAX);
    driver.select(&view, &noon, &|_| NodeState::Ready);
    driver
}

#[test]
fn a_node_is_named_by_the_path_of_its_map_file_its_place_and_its_guid_there() {
    let (_dir, world, index, _scratch) = scene();
    let linked = index.title::<Linked>().expect("GTA V's link");
    let logical = |map: &str| {
        let row = linked.row_of(hash(map)).expect("a map of the scene");
        linked.map(row).expect("its file").logical.clone()
    };
    let row = |map: &str| linked.row_of(hash(map)).expect("a map of the scene");

    // The two children of the ladder, by their place in the file and the guid each states.
    let driver = seen_from(&world, &index, hand_built::NEAR_EYE);
    for (place, (archetype, guid)) in (0u32..).zip([("hd_a", 0), ("hd_b", 1)]) {
        let guid = hand_built::CHILD_GUIDS[guid];
        let node = (row("m_hd").key(), place);
        let name = driver.name(node).expect("a child of the ladder is named");
        let path = logical("m_hd");
        assert_eq!(name.address, format!("{path}  entity {place}  guid {guid}"));
        assert_eq!((name.file.as_str(), name.place), (path.as_str(), place));
        assert_eq!(name.archetype, u64::from(hash(archetype)));
        // Its drawable is a file of its own name, which is where the name is read from.
        assert_eq!(name.archetype_name.as_deref(), Some(archetype));
        assert_eq!(driver.node_at(&name.address).ok(), Some(node));
    }

    // An entity of the interior, through the instance that places the interior.
    let driver = seen_from(&world, &index, hand_built::YARD_EYE);
    let (yard, shop) = (logical("m_yard"), hand_built::SHOP_GUID);
    let table = (interior_key(row("m_yard"), 0), 1);
    let name = driver.name(table).expect("the interior is in the forest");
    assert_eq!(
        name.address,
        format!("{yard}  entity 0  guid {shop}  interior entity 1")
    );
    assert_eq!(name.archetype_name.as_deref(), Some("table"));
    assert_eq!(driver.node_at(&name.address).ok(), Some(table));
    // The instance itself draws nothing and is named as an entity of its map all the same.
    let instance = driver.name((row("m_yard").key(), 0)).expect("the instance");
    assert_eq!(instance.address, format!("{yard}  entity 0  guid {shop}"));
    assert_eq!(instance.archetype_name, None);

    let near = logical("m_hd");
    for bad in [
        String::new(),
        near.clone(),
        format!("{near}  entity 0"),
        format!("{near}  entity x  guid 1"),
        format!("{near}  entity 0  guid x"),
        format!("{near}  entity 0  guid 1  interior entity x"),
        "levels/absent.ymap  entity 0  guid 1".to_owned(),
    ] {
        assert!(driver.node_at(&bad).is_err(), "`{bad}` names no node");
    }
    // A node past the last entity of its body is not named.
    assert!(driver.name((row("m_yard").key(), 9)).is_err());
}

#[test]
fn the_world_states_its_capabilities_and_a_map_that_names_itself_has_no_parent() {
    let own = MapOf {
        parent: "m_own",
        ..map_around(cube([-50.0; 3], 100.0), vec![ent("bench", [0.0; 3])])
    };
    let files: Files = vec![
        map_file("m_own", &own),
        types_file("props", &[arch("bench", 80.0)]),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, _) = opened(dir.path(), scratch.path());
    let caps = WorldInstall::caps(&*world);
    let stated: Vec<Capability> = (Capability::ALL.into_iter())
        .filter(|capability| caps.has(*capability))
        .collect();
    assert_eq!(
        stated,
        [
            Capability::Ground,
            Capability::Collision,
            Capability::Placements,
            Capability::WeatherGate,
            Capability::Edits,
            Capability::Base,
            Capability::Water,
            Capability::Pick
        ]
    );
    let [row] = index.maps() else {
        panic!("{} maps", index.maps().len());
    };
    assert_eq!(row.parents, []);
}

#[test]
fn a_pack_the_title_update_patches_links_from_its_sections_as_or_depends_indexes_it() {
    use or_title::{ExtraTitleUpdateData, TitleUpdateMount};

    let dir = tempfile::tempdir().expect("a scratch folder");
    let root = dir.path();
    let list = dlc_list_bytes(&["beta"]);
    write_archive(root, "common.rpf", &[("data/dlclist.xml", list)]);
    let town = |x: f32| map_around(cube([x, 0.0, 0.0], 50.0), vec![ent("bench", [x; 3])]);
    let (types_path, types) = types_file("props", &[arch("bench", 80.0)]);
    let (map_path, base) = map_file("m_patched", &town(0.0));
    write_pack(
        root,
        "beta",
        10,
        Vec::new(),
        vec![(map_path.as_str(), base), (types_path.as_str(), types)],
    );
    let table = ExtraTitleUpdateData {
        mounts: vec![TitleUpdateMount {
            device_name: "dlc_beta".into(),
            path: "update:/dlc_patch/beta/".into(),
        }],
    };
    let (_, patch) = map_file("m_patched", &town(3000.0));
    std::fs::create_dir_all(root.join("update")).expect("mkdir");
    write_archive(
        root,
        "update/update.rpf",
        &[
            (
                "common/data/ExtraTitleUpdateData.meta",
                table.to_xml().into_bytes(),
            ),
            (&format!("dlc_patch/beta/{map_path}"), patch),
        ],
    );
    let config = tempfile::tempdir().expect("a folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config: config.path(),
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let world = WorldSpec::of(LEGACY, root);
    let file = kept::file_for(config.path(), TITLE, &world);
    let game = mount_all(root);
    let (reference, _) = WorldIndex::build(&MountedWorld::new(&game, root), None);
    let stated = reference.map(hash("m_patched")).expect("the map");
    assert!(
        stated.logical.starts_with("update:/dlc_patch/beta/"),
        "{}",
        stated.logical
    );
    // Built, and then linked again from the kept sections alone.
    for _ in 0..2 {
        let install = Gta5Title.open(&world, &opening).expect("the world opens");
        let (index, _) = kept::refresh(TITLE, &world, &*install, &file).expect("the index builds");
        let linked = index.title::<Linked>().expect("a GTA V link");
        assert_eq!(linked.world.seal().ok(), reference.seal().ok());
        let row = index.named(u64::from(hash("m_patched"))).expect("a row");
        // The box the patch's copy states, which stands 3,000 m from the pack's own.
        let boxes = index.map(row).and_then(|row| row.boxes);
        assert_eq!(boxes, or_world_gta5::world_forest::map_box(stated));
        assert!(boxes.is_some_and(|boxes| boxes.entities.0.x == 3000.0));
    }
}

/// A feed that keeps nothing.
struct Unfed;

impl Feed for Unfed {
    fn set(&mut self, _: FeedName<'_>, _: &[f32]) {}
}

#[test]
fn the_sun_rises_in_the_east_stands_in_the_south_at_noon_and_sets_in_the_west() {
    let (_dir, world, _index, _scratch) = scene();
    let install: &dyn WorldInstall = &*world;
    let sun = |hour: f32| {
        let at = Moment { hour, weather: 0 };
        install.look().frame(&at, &mut Unfed).sun
    };
    // East is +X and up is +Z, as the game's maps are laid.
    assert!((sun(6.0) - Vec3::X).length() < 1e-5, "{}", sun(6.0));
    // At noon it leans south of overhead, so that a wall is lit as the ground is; it is a unit vector at every hour.
    let noon = sun(12.0);
    assert!(
        noon.x.abs() < 1e-5 && noon.y < -0.4 && noon.z > 0.7,
        "{noon}"
    );
    assert!((sun(18.0) - Vec3::NEG_X).length() < 1e-5, "{}", sun(18.0));
    assert!(sun(9.0).x > 0.0 && sun(9.0).z > 0.0 && sun(0.0).z < -0.7);
    for hour in [0.0, 3.5, 9.0, 12.0, 15.25, 21.0] {
        assert!((sun(hour).length() - 1.0).abs() < 1e-5, "{hour}");
    }
}

#[test]
fn a_night_frame_keeps_a_floor_of_ambient_light_and_a_frame_is_cleared_to_its_skys_horizon() {
    let (_dir, world, _index, _scratch) = scene();
    let install: &dyn WorldInstall = &*world;
    let at = |hour: f32| Moment { hour, weather: 0 };
    let frame = |hour: f32| install.look().frame(&at(hour), &mut Unfed);
    let sky = |hour: f32| install.look().sky(&at(hour)).expect("GTA V states a sky");
    // The scene holds no time cycle: its sky is the plain one, darker at the zenith than at the horizon.
    for hour in [0.0, 6.0, 12.0, 17.5, 21.0] {
        let (frame, sky) = (frame(hour), sky(hour));
        assert_eq!(frame.clear, sky.horizon, "{hour} h");
        assert_ne!(sky.zenith, sky.horizon, "{hour} h");
    }
    assert_eq!((sky(0.0).night, sky(12.0).night), (1.0, 0.0));
    // By night the sun lights nothing, and the ambient light is twice what the plain day's sinks to and more.
    let (midnight, small_hours, noon) = (frame(0.0), frame(3.0), frame(12.0));
    assert_eq!(midnight.key, [0.0; 3]);
    let floor = midnight.ambient[0];
    assert!((0.1..0.2).contains(&floor), "{floor}");
    assert_eq!(small_hours.ambient, midnight.ambient);
    // The noon of the plain day is as it was.
    assert!((noon.ambient[0] - 0.3).abs() < 1e-6, "{:?}", noon.ambient);
    assert!(noon.ambient[0] > 2.0 * floor);
}

#[test]
fn a_kept_key_file_that_is_absent_and_an_executable_that_holds_no_key_are_refused() {
    let dir = install(&[("x64a.rpf", hand_built::files())]);
    let config = tempfile::tempdir().expect("a folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let absent = config.path().join("no_such_keys.dat");
    let empty = config.path().join("empty.exe");
    std::fs::write(&empty, [0u8; 4096]).expect("a file");
    let world = WorldSpec::of(LEGACY, dir.path());
    let refused = |keys| {
        let opening = Opening {
            config: config.path(),
            keys,
            cancel: &cancel,
            progress: &progress,
        };
        match Gta5Title.open(&world, &opening) {
            Ok(_) => "it opened".to_string(),
            Err(e) => e.to_string(),
        }
    };
    let said = refused(Keys::Snapshot(&absent));
    assert!(
        said.contains("no_such_keys.dat") && said.contains("there is no such file"),
        "{said}"
    );
    let said = refused(Keys::Executable(&empty));
    assert!(said.contains("empty.exe") && said != "it opened", "{said}");
    assert_eq!(refused(Keys::None), "it opened");
}

/// The archetypes the driver draws from `eye` in the hour `hour`, every model ready, lowest name first.
fn drawn_at(world: &Arc<Gta5World>, index: &Arc<Index>, eye: Vec3, hour: f32) -> Vec<u32> {
    let install: Arc<dyn WorldInstall> = world.clone();
    let mut driver = Driver::new(install, Arc::clone(index));
    let (view, at) = (View::at(eye, 1.0), Moment { hour, weather: 0 });
    driver.stream(&view, &at, &Switched::default(), None, usize::MAX);
    let selected = driver.select(&view, &at, &|_| NodeState::Ready);
    let of = &selected.instances;
    let mut names: Vec<u32> = (0..of.len()).map(|at| of.words[at * of.width()]).collect();
    names.sort_unstable();
    names
}

#[test]
fn an_instance_of_a_time_archetype_draws_in_the_hours_its_type_file_states_and_in_no_other() {
    let night = hand_built::NIGHT_HOURS;
    let day = EVERY_HOUR & !night;
    let timed = |name, lod_dist, hours| Arch {
        hours: Some(hours),
        ..arch(name, lod_dist)
    };
    let types = [
        timed("tower_day", 400.0, day),
        // Bit 24 says how the game swaps it and is no hour.
        timed("tower_night", 400.0, night | 1 << 24),
        timed("sign_far", 300.0, night),
        arch("sign", 60.0),
        arch("bench", 80.0),
        // An interior's own entity of a time archetype.
        timed("glow", 120.0, night),
        Arch {
            interior: Some(vec![ent("glow", [1.0, 0.0, 1.0])]),
            ..arch("flat", 80.0)
        },
    ];
    let map = map_around(
        cube([-50.0; 3], 100.0),
        vec![
            ent("tower_day", [0.0, 0.0, 0.0]),
            ent("tower_night", [0.0, 0.0, 0.0]),
            ent("bench", [5.0, 0.0, 0.0]),
            Ent {
                lod_dist: 300.0,
                child_lod_dist: 60.0,
                level: forest_fixture::LOD,
                num_children: 1,
                ..ent("sign_far", [20.0, 0.0, 0.0])
            },
            Ent {
                lod_dist: 60.0,
                parent: Some((3, false)),
                ..ent("sign", [20.0, 0.0, 0.0])
            },
            Ent {
                interior: true,
                lod_dist: 80.0,
                ..ent("flat", [10.0, 10.0, 0.0])
            },
        ],
    );
    let files: Files = vec![map_file("m_towers", &map), types_file("towers", &types)];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index, reference) = opened(dir.path(), scratch.path());
    let linked = index.title::<Linked>().expect("a GTA V link");
    let hours = |name: &str| linked.world.archetype(hash(name)).map(|row| row.hours());
    assert_eq!(hours("tower_day"), Some(day));
    assert_eq!(hours("tower_night"), Some(night));
    assert_eq!(hours("bench"), Some(EVERY_HOUR));
    let named = |names: &[&str]| {
        let mut names: Vec<u32> = names.iter().map(|name| hash(name)).collect();
        names.sort_unstable();
        names
    };
    let (near, far) = (Vec3::new(0.0, 0.0, 1.0), Vec3::new(150.0, 0.0, 0.0));
    // The last hour of the night, the first of the day, the last of the day and the first of the night.
    let asked: [(Vec3, u8, &[&str]); 8] = [
        (near, 12, &["tower_day", "bench", "sign"]),
        (near, 0, &["tower_night", "bench", "sign", "glow"]),
        (near, 5, &["tower_night", "bench", "sign", "glow"]),
        (near, 6, &["tower_day", "bench", "sign"]),
        (near, 19, &["tower_day", "bench", "sign"]),
        (near, 20, &["tower_night", "bench", "sign", "glow"]),
        // From afar the far model of the sign draws at night, and by day nothing stands for the sign.
        (far, 12, &["tower_day"]),
        (far, 22, &["tower_night", "sign_far"]),
    ];
    for (eye, hour, draws) in asked {
        assert_eq!(
            drawn_at(&world, &index, eye, f32::from(hour) + 0.5),
            named(draws),
            "at {eye}, {hour} h"
        );
        // And the forest's own loop selects the same.
        let drawn = compare::compared(&world, &index, &reference, eye, (hour, "CLEAR"));
        assert_eq!(drawn, Ok(draws.len()), "at {eye}, {hour} h");
    }
}

/// The archive of the town's maps, as the base game and each pack hold their copy of it.
const TOWN: &str = "levels/town.rpf";
/// An archive of the first pack that no data file registers.
const LEFT: &str = "levels/left.rpf";
/// An archive the last pack registers as on.
const OPEN: &str = "levels/open.rpf";
/// The map that places the shop's interior, which a change set invalidates by its name.
const SHOP: &str = "town_interior_v_shop_milo_";

/// A pack's content that registers its copy of the town's archive, off, with the change set `set` that turns it on, after invalidating the base game's where `takes_over`.
fn town_content(pack: &str, set: &str, takes_over: bool) -> or_title::ContentXml {
    use or_title::dlc::{ContentChangeSet, MapChangeSet};
    let own = format!("dlc_{pack}:/%PLATFORM%/{TOWN}");
    let base = format!("platform:/{TOWN}");
    let registered = or_title::DataFileEntry {
        filename: own.clone(),
        file_type: "RPF_FILE".into(),
        disabled: true,
        ..Default::default()
    };
    let change = match takes_over {
        true => ContentChangeSet {
            name: set.into(),
            map_change_set_data: vec![MapChangeSet {
                associated_map: "the_level".into(),
                files_to_invalidate: vec![base.into(), format!("{SHOP}.interior").into()],
                files_to_enable: vec![own.into()],
                ..Default::default()
            }],
            ..Default::default()
        },
        false => ContentChangeSet {
            name: set.into(),
            files_to_enable: vec![own.into()],
            ..Default::default()
        },
    };
    or_title::ContentXml {
        data_files: vec![registered],
        content_change_sets: vec![change],
        ..Default::default()
    }
}

/// `files` as an archive's writer takes them.
fn borrowed(files: &Files) -> Vec<(&str, Vec<u8>)> {
    let each = files.iter();
    each.map(|(path, bytes)| (path.as_str(), bytes.clone()))
        .collect()
}

/// An install whose town is placed by the base game, by a patch of it, by two packs that each take it over, the second after the first, and by a pack that mounts last and patches it from its start; the first pack registers one copy nowhere, and the title update patches its map and the second pack's setup.
// The bench at the origin is in every copy, so every copy that streams draws it once more.
fn install_of_a_town_two_packs_take_over() -> tempfile::TempDir {
    use or_title::{ExtraTitleUpdateData, TitleUpdateMount};

    let dir = tempfile::tempdir().expect("a scratch folder");
    let root = dir.path();
    let list = dlc_list_bytes(&["patch", "heist", "flats", "late"]);
    write_archive(root, "common.rpf", &[("data/dlclist.xml", list)]);
    let town = |more: &[(&'static str, f32)]| {
        let mut entities = vec![ent("bench", [0.0; 3]), ent("lamp", [10.0, 0.0, 0.0])];
        entities.extend(more.iter().map(|(name, x)| ent(name, [*x, 0.0, 0.0])));
        map_around(cube([-50.0; 3], 100.0), entities)
    };
    let in_town = |name: &str, map: &MapOf| {
        let (_, bytes) = map_file(name, map);
        (format!("{TOWN}/{name}.ymap"), bytes)
    };
    // ⚠ The crane is declared by the base game's archive alone, which alone holds its model, and placed by the packs' maps alone.
    let (_, types) = types_file(
        "town",
        &[arch("bench", 80.0), arch("lamp", 80.0), arch("crane", 80.0)],
    );
    let far = map_around(
        cube([1950.0, -50.0, -50.0], 100.0),
        vec![ent("bench", [2000.0, 0.0, 0.0])],
    );
    // ⚠ No pack carries a copy of the stall, which a group of the game would let in, and the packs that take the town over invalidate the shop's map by its name.
    let lone = |x: f32| {
        map_around(
            cube([x - 50.0, -50.0, -50.0], 100.0),
            vec![ent("bench", [x, 0.0, 0.0])],
        )
    };
    let stall = MapOf {
        flags: NOT_BY_DEFAULT,
        ..lone(3000.0)
    };
    let base: Files = vec![
        in_town("town", &town(&[])),
        in_town("stall", &stall),
        in_town(SHOP, &lone(4000.0)),
        (format!("{TOWN}/town.ytyp"), types),
        // A model is named and never opened, so its bytes are none of a drawable's.
        (format!("{TOWN}/crane.ydr"), vec![0; 16]),
        (
            format!("{TOWN}/town_0.ybn"),
            world_fixture::bound_bytes(cube([-50.0; 3], 100.0)),
        ),
        // A file that states no box, which is asked wherever the map its stem names stands.
        (format!("{TOWN}/town_1.ybn"), vec![0; 16]),
        map_file("far", &far),
    ];
    write_archive(root, "x64a.rpf", &borrowed(&base));
    let nested = |(path, bytes): (String, Vec<u8>)| (format!("x64/{path}"), bytes);
    let patch: Files = vec![nested(in_town("town", &town(&[("bench", 20.0)])))];
    write_pack_of(
        root,
        ("patch", 5),
        town_content("patch", "PATCH_STREAMING", false),
        &[("GROUP_UPDATE_STREAMING", &["PATCH_STREAMING"])],
        borrowed(&patch),
    );
    let (_, left) = map_file("lr_town", &town(&[]));
    // ⚠ The archive no data file registers holds a file of every kind the index reads, and the game holds none of them.
    let (_, ghost) = types_file("left", &[arch("ghost", 80.0)]);
    let in_left = |leaf: &str, bytes: Vec<u8>| (format!("x64/{LEFT}/{leaf}"), bytes);
    let heist: Files = vec![
        nested(in_town("hei_town", &town(&[("crane", 30.0)]))),
        in_left("lr_town.ymap", left),
        in_left("left.ytyp", ghost),
        in_left("ghost.ydr", vec![0; 16]),
        in_left(
            "left_0.ybn",
            world_fixture::bound_bytes(cube([-50.0; 3], 100.0)),
        ),
        in_left(
            "_manifest.ymf",
            manifest_bytes(&[("stall", flags::WEATHER, 0, &["RAIN"])]),
        ),
    ];
    write_pack_of(
        root,
        ("heist", 10),
        town_content("heist", "HEIST_TOWN", true),
        &[("GROUP_MAP", &["HEIST_TOWN"])],
        borrowed(&heist),
    );
    let flats: Files = vec![nested(in_town(
        "apa_town",
        &town(&[("crane", 30.0), ("bench", 40.0)]),
    ))];
    // ⚠ The pack's own setup names its change set under no group: the title update's copy of the setup does.
    write_pack_of(
        root,
        ("flats", 20),
        town_content("flats", "FLATS_TOWN", true),
        &[],
        borrowed(&flats),
    );
    // ⚠ It mounts after the packs that take the town over and its change set runs before theirs: when it starts.
    let (_, open) = map_file("open", &lone(6000.0));
    let late: Files = vec![
        nested(in_town("town", &town(&[("lamp", 50.0)]))),
        (format!("x64/{OPEN}/open.ymap"), open),
    ];
    // ⚠ A second archive it registers on from the first, which no change set names.
    let mut content = town_content("late", "LATE_STREAMING", false);
    content.data_files.push(or_title::DataFileEntry {
        filename: format!("dlc_late:/%PLATFORM%/{OPEN}"),
        file_type: "RPF_FILE".into(),
        disabled: false,
        ..Default::default()
    });
    write_pack_of(
        root,
        ("late", 30),
        content,
        &[("GROUP_UPDATE_STREAMING", &["LATE_STREAMING"])],
        borrowed(&late),
    );
    // The title update's copy of the first pack's map, which answers at the pack's own path.
    let patches = |pack: &str| TitleUpdateMount {
        device_name: format!("dlc_{pack}"),
        path: format!("update:/dlc_patch/{pack}/"),
    };
    let table = ExtraTitleUpdateData {
        mounts: vec![patches("heist"), patches("flats")],
    };
    let flats_setup = or_title::SetupData {
        name_hash: "flats".into(),
        device_name: "dlc_flats".into(),
        dat_file: "content.xml".into(),
        order: 20,
        content_change_set_groups: vec![or_title::dlc::ContentChangeSetGroup {
            name_hash: "GROUP_MAP".into(),
            content_change_sets: vec!["FLATS_TOWN".into()],
        }],
        ..Default::default()
    };
    let (patched, bytes) = nested(in_town(
        "hei_town",
        &town(&[("crane", 30.0), ("crane", 60.0)]),
    ));
    // ⚠ An archive nested in the title update itself, which no data file registers and the game holds: the update is no pack.
    let (_, updated) = map_file("upd", &lone(5000.0));
    std::fs::create_dir_all(root.join("update")).expect("mkdir");
    write_archive(
        root,
        "update/update.rpf",
        &[
            (
                "common/data/ExtraTitleUpdateData.meta",
                table.to_xml().into_bytes(),
            ),
            (&format!("dlc_patch/heist/{patched}"), bytes),
            ("x64/levels/extra.rpf/upd.ymap", updated),
            // With a content of its own the title update stands among the mount's packs.
            (
                "content.xml",
                or_title::ContentXml::default().to_xml().into_bytes(),
            ),
            (
                "dlc_patch/flats/setup2.xml",
                flats_setup.to_xml().into_bytes(),
            ),
        ],
    );
    dir
}

#[test]
fn of_a_map_and_the_copies_packs_carry_of_it_the_one_the_change_sets_leave_on_streams() {
    use or_title::MapMode;
    use or_world::slots::OptionValue;
    use or_world_gta5::{LEVEL, MODE, MULTIPLAYER, STORY};

    let dir = install_of_a_town_two_packs_take_over();
    let root = dir.path();
    let names = |names: &[&str]| {
        let mut names: Vec<u32> = names.iter().map(|name| hash(name)).collect();
        names.sort_unstable();
        names
    };
    let eye = Vec3::new(0.0, 0.0, 1.0);
    // A mount in each mode, held to the forest's own loop over the index `world_index` builds of it.
    let mounted: [(Option<MapMode>, &[&str], &[&str]); 3] = [
        // The story: the last patch's copy of the base game's map, and no copy of a pack that takes the town over.
        (
            Some(MapMode::Story),
            &["town", "far", "stall", SHOP, "upd", "open"],
            &["bench", "lamp", "lamp"],
        ),
        // Multiplayer: the copy of the last pack to take the town over, and neither the base game's nor the first pack's; the map no pack carries a copy of is the base game's still, and the one invalidated by name is gone.
        (
            Some(MapMode::Multiplayer),
            &["apa_town", "far", "stall", "upd", "open"],
            &["bench", "lamp", "crane", "bench"],
        ),
        // Every change set of every pack: what multiplayer runs, since no pack states one for the story alone.
        (
            None,
            &["apa_town", "far", "stall", "upd", "open"],
            &["bench", "lamp", "crane", "bench"],
        ),
    ];
    for (mode, maps, draws) in mounted {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let world = Arc::new(Gta5World::over(mount_in(root, mode), root.to_path_buf()));
        let spec = WorldSpec::of(LEGACY, root);
        let file = kept::file_for(scratch.path(), TITLE, &spec);
        let install: &dyn WorldInstall = &*world;
        let (index, _) = kept::refresh(TITLE, &spec, install, &file).expect("the index builds");
        let index = Arc::new(index);
        let (reference, _) = WorldIndex::build(&MountedWorld::new(world.game(), root), None);
        let linked = index.title::<Linked>().expect("a GTA V link");
        for stated in [&linked.world, &reference] {
            let mut held: Vec<u32> = stated.maps().iter().map(|map| map.hash).collect();
            held.sort_unstable();
            assert_eq!(held, names(maps), "{mode:?}");
        }
        assert_eq!(
            drawn_at(&world, &index, eye, 12.0),
            names(draws),
            "{mode:?}"
        );
        let drawn = compare::compared(&world, &index, &reference, eye, (12, "CLEAR"));
        assert_eq!(drawn, Ok(draws.len()), "{mode:?}");
        // An archive whose maps a pack took over gives every other file still: the type file that declares the crane, the crane's model and the town's bound.
        assert!(linked.world.archetype(hash("crane")).is_some(), "{mode:?}");
        let files = linked.world.files();
        let model = format!("platform:/{TOWN}/crane.ydr");
        assert!(
            files.iter().any(|(_, logical)| *logical == model),
            "{mode:?}"
        );
        // An archive that is off gives no file: no type file, no model, no bound, and no manifest to let the stall in under a weather.
        assert!(linked.world.archetype(hash("ghost")).is_none(), "{mode:?}");
        assert!(linked.world.type_file(hash("left")).is_none(), "{mode:?}");
        assert!(linked.world.bound(hash("left_0")).is_none(), "{mode:?}");
        let off = format!("dlc_heist:/x64/{LEFT}/");
        let of_left = (files.iter()).filter(|(_, logical)| logical.starts_with(&off));
        assert_eq!(of_left.count(), 0, "{mode:?}");
        let stall = index.named(u64::from(hash("stall"))).expect("a row");
        let gate = &index.map(stall).expect("a row").gate;
        assert!(matches!(gate, Gate::Held { .. }), "{mode:?}: {gate:?}");
        // And the bound the base game's map names by its stem stands in the world, whichever map streams over it.
        let carried = linked.world.bounds_at(Vec3::ZERO);
        assert!(
            carried.iter().any(|at| at.bound.hash == hash("town_0")),
            "{mode:?}"
        );
        let boxless = linked.world.boxless_bounds_near_column(0.0, 0.0, 0.0);
        assert!(
            boxless.iter().any(|at| at.bound.hash == hash("town_1")),
            "{mode:?}"
        );
        // And every row read is kept, whichever the game holds.
        assert_eq!(linked.world.shadowed(), reference.shadowed());
        assert!(linked.world.seal().ok() == reference.seal().ok());
    }
    // Through the title: a world that states no mode is the story's, and the options choose.
    let config = tempfile::tempdir().expect("a folder");
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config: config.path(),
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let opened = |options: Vec<_>| {
        let spec = WorldSpec {
            options,
            ..WorldSpec::of(LEGACY, root)
        };
        let install = Gta5Title.open(&spec, &opening).expect("the world opens");
        let file = kept::file_for(config.path(), TITLE, &spec);
        let (index, _) = kept::refresh(TITLE, &spec, &*install, &file).expect("the index builds");
        let mut held: Vec<u32> = index.maps().iter().map(|row| row.name as u32).collect();
        held.sort_unstable();
        held
    };
    let multiplayer = (MODE, OptionValue::Choice(MULTIPLAYER));
    let story = names(&["town", "far", "stall", SHOP, "upd", "open"]);
    assert_eq!(opened(Vec::new()), story);
    assert_eq!(opened(vec![(MODE, OptionValue::Choice(STORY))]), story);
    assert_eq!(
        opened(vec![multiplayer.clone()]),
        names(&["apa_town", "far", "stall", "upd", "open"])
    );
    // With the mount stopped at the first pack, that pack's copy is the one left on, as the title update patches it.
    let level = (LEVEL, OptionValue::Named("heist".to_owned()));
    let spec = WorldSpec {
        options: vec![level.clone(), multiplayer.clone()],
        ..WorldSpec::of(LEGACY, root)
    };
    assert_eq!(
        opened(vec![level, multiplayer]),
        names(&["hei_town", "far", "stall", "upd"])
    );
    let install = Gta5Title.open(&spec, &opening).expect("the world opens");
    let file = kept::file_for(config.path(), TITLE, &spec);
    let (index, _) = kept::refresh(TITLE, &spec, &*install, &file).expect("the index builds");
    let linked = index.title::<Linked>().expect("a GTA V link");
    let patched = linked.world.map(hash("hei_town")).expect("the pack's copy");
    assert!(
        patched.logical.starts_with("update:/dlc_patch/heist/"),
        "{}",
        patched.logical
    );
    let mut placed = vec![(hash("bench"), 1), (hash("crane"), 2), (hash("lamp"), 1)];
    placed.sort_unstable();
    assert_eq!(patched.placed, placed);
}
