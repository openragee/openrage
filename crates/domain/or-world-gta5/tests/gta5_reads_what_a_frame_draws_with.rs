//! What a frame of GTA V's world is handed beside its instances, over installs built by hand: a
//! model however its file holds it and for either target, the reason of one that does not read,
//! a texture through the dictionaries its own falls through to, and a map's far lights and
//! occluders.

use or_world_gta5::test_fixtures::{forest_fixture, hand_built, world_fixture};

use std::path::Path;
use std::sync::Arc;

use glam::Vec3;
use or_io::Generation;
use or_world::contract::{WorldInstall, WorldSpec};
use or_world::kept;
use or_world::model::{
    AssetKey, ElementFormat, Index, Mesh, Semantic, Texture, TextureAsk, TextureFormat,
};
use or_world_gta5::{Gta5World, Materials, NoTexture, EMBEDDED, LEGACY, TITLE};

use forest_fixture::{arch, install, types_file, Arch, Files};
use hand_built::{badge, BADGE_SEED, LEVELS, MOSS, MOSS_SEED, OWN_TXD, WALL};
use world_fixture::{hash, mount};

/// The world of the install at `root`, its index through a kept file under `scratch`.
fn opened(root: &Path, scratch: &Path) -> (Arc<Gta5World>, Arc<Index>) {
    let world = Arc::new(Gta5World::over(mount(root), root.to_path_buf()));
    let spec = WorldSpec::of(LEGACY, root);
    let file = kept::file_for(scratch, TITLE, &spec);
    let install: &dyn WorldInstall = &*world;
    let (index, _) = kept::refresh(TITLE, &spec, install, &file).expect("the index builds");
    (world, Arc::new(index))
}

fn key(name: &str) -> AssetKey {
    AssetKey(u64::from(hash(name)))
}

/// An archetype named `name` whose asset is of its own name, in the drawable dictionary `dictionary` where it names one, with the scene's texture dictionary.
fn held(name: &'static str, dictionary: &'static str) -> Arch {
    Arch {
        files: (name, dictionary, OWN_TXD),
        ..arch(name, 80.0)
    }
}

/// The numbers of the element `semantic` of each vertex of `mesh`, read at the offset its layout states.
fn numbers(mesh: &Mesh, semantic: Semantic) -> Vec<Vec<f32>> {
    let element = (mesh.layout.elements.iter())
        .find(|element| element.semantic == semantic)
        .unwrap_or_else(|| panic!("no {semantic:?} among {:?}", mesh.layout.elements));
    let count = match element.format {
        ElementFormat::F32x2 => 2,
        ElementFormat::F32x3 => 3,
        other => panic!("{semantic:?} is stored as {other:?}"),
    };
    let stride = mesh.layout.stride as usize;
    (mesh.vertices.chunks_exact(stride))
        .map(|vertex| {
            let at = &vertex[element.offset as usize..][..4 * count];
            (at.as_chunks::<4>().0.iter())
                .map(|four| f32::from_le_bytes(*four))
                .collect()
        })
        .collect()
}

/// The corners, the one normal and the coordinates `hand_built::drawable` gives its triangle.
const CORNERS: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

#[test]
fn a_texture_bound_by_name_that_the_models_own_dictionary_holds_is_asked_for_there() {
    use or_io::decl::File;
    use or_io::gta5::drawable::gen8::GrcTextureReference;
    use or_io::gta5::gen8::EntryData;
    use or_io::gta5::TextureSlot;
    // The scene's drawable carries its badge; here its shader binds the badge by name instead.
    let mut built = hand_built::drawable("by_name", 1);
    let group = built.base.shader_group.as_deref_mut().expect("a group");
    let named = GrcTextureReference::named(badge("by_name"));
    group.shaders[0].entries[0].data = EntryData::Texture(TextureSlot::Reference(Box::new(named)));
    let legacy = built.to_bytes().expect("a drawable");
    let files: Files = vec![
        types_file("props", &[held("by_name", ""), held("by_name9", "")]),
        ("models/by_name.ydr".to_owned(), legacy.clone()),
        (
            "models/by_name9.ydr".to_owned(),
            hand_built::enhanced("by_name9.ydr", &legacy),
        ),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    let asks = [key("by_name"), key("by_name9")];
    let mut read = Vec::new();
    world.read_models(&index, &asks, &mut read);
    let mut wanted = Vec::new();
    for (outcome, target) in read.iter().zip([Generation::Gen8, Generation::Gen9]) {
        assert_eq!(outcome.target, Some(target));
        let model = outcome.model.as_ref().expect("the model reads");
        let materials = model.title.as_ref().expect("its materials");
        let materials = materials
            .downcast_ref::<Materials>()
            .expect("GTA V's record");
        let bound: Vec<(&str, bool)> = (materials.materials[0].textures.iter())
            .map(|bound| (bound.texture.as_str(), bound.embedded))
            .collect();
        // The badge is the model's own though bound by name; the wall, which it does not carry, is the archetype's dictionary's.
        assert_eq!(bound, [(badge("by_name").as_str(), true), (WALL, false)]);
        let surface = &model.lods[0].meshes[0].surface;
        let normal = surface.normal.expect("a bump");
        assert_eq!(normal.scope, AssetKey(EMBEDDED | outcome.ask.0));
        assert_eq!(surface.colour.expect("a colour").scope, key(OWN_TXD));
        wanted.push(normal);
    }
    let mut textures = Vec::new();
    world.read_textures(&index, &wanted, &mut textures);
    let store = hand_built::texture("any", BADGE_SEED).backing_store;
    assert_eq!(textures.len(), 2);
    for (ask, texture) in &textures {
        let texture = (texture.as_ref()).unwrap_or_else(|why| panic!("{ask:?}: {why}"));
        assert_eq!(texture.levels[0], store[..LEVELS[0]]);
    }
}

#[test]
fn a_material_carries_every_parameter_and_every_texture_its_file_states_and_how_its_mesh_is_skinned(
) {
    use or_io::decl::{File, Hash32, Vec4};
    use or_io::gta5::gen8::{EntryData, GrcInstanceDataEntry};
    use or_io::gta5::shaders::shader_defs::hash_name;
    let rows = [[0.5f32, 0.25, 2.0, -1.0], [3.0, 4.0, 5.0, 6.0]];
    let mut built = hand_built::drawable("fed", 1);
    let group = built.base.shader_group.as_deref_mut().expect("a group");
    // After the two textures: a material's textures lead in its file.
    group.shaders[0].entries.push(GrcInstanceDataEntry {
        register: 0,
        name_hash: Hash32::from_raw(hash_name(hand_built::CONSTANT)),
        data: EntryData::Float(
            (rows.iter())
                .map(|[x, y, z, w]| Vec4 {
                    x: *x,
                    y: *y,
                    z: *z,
                    w: *w,
                })
                .collect(),
        ),
    });
    let model = &mut built.base.lod_group.lods[0].models[0];
    model.skin_flag_and_tess = 1;
    model.geometries[0].matrix_palette = vec![5, 2];
    let legacy = built.to_bytes().expect("a drawable");
    let files: Files = vec![
        types_file(
            "props",
            &[held("fed", ""), held("fed9", ""), held("by_name", "")],
        ),
        ("models/fed.ydr".to_owned(), legacy.clone()),
        (
            "models/fed9.ydr".to_owned(),
            hand_built::enhanced("fed9.ydr", &legacy),
        ),
        (
            "models/by_name.ydr".to_owned(),
            hand_built::drawable_bytes("by_name", 1),
        ),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    let mut read = Vec::new();
    world.read_models(
        &index,
        &[key("fed"), key("fed9"), key("by_name")],
        &mut read,
    );
    // The outcomes come a file at a time, in the order of the files' names.
    let asked = |name: &str| {
        let found = read.iter().position(|outcome| outcome.ask == key(name));
        found.expect("an outcome an ask")
    };
    let materials = |name: &str| {
        let model = read[asked(name)].model.as_ref().expect("the model reads");
        let title = model.title.as_ref().expect("its materials");
        let materials = title.downcast_ref::<Materials>().expect("GTA V's record");
        assert_eq!(materials.of.len(), model.lods.len());
        assert_eq!(materials.of[0].len(), model.lods[0].meshes.len());
        (materials, model.lods[0].meshes[0].surface)
    };
    for (at, colour, bump) in [
        ("fed", "DiffuseSampler", "BumpSampler"),
        ("fed9", "DiffuseTex", "BumpTex"),
    ] {
        let (materials, surface) = materials(at);
        let (material, drawn_by) = materials.of_mesh(0, 0).expect("a shader draws the mesh");
        assert_eq!(material.shader, hash_name("default"));
        // The file's own byte, where the plain surface has only what it means to the plain modes.
        assert_eq!(material.draw_bucket, hand_built::CUTOUT_BUCKET);
        let expected: Vec<f32> = rows.iter().flatten().copied().collect();
        assert_eq!(
            material.parameters,
            [(hash_name(hand_built::CONSTANT), expected.clone())],
            "target {at}"
        );
        assert_eq!(
            material.parameter(hash_name(hand_built::CONSTANT)),
            Some(expected.as_slice())
        );
        assert_eq!(material.parameter(hash_name("DiffuseSampler")), None);
        // Each texture by the hash its target states the parameter under, asked for where the plain surface asks for it.
        let named: Vec<u32> = material.textures.iter().map(|b| b.parameter).collect();
        assert_eq!(named, [hash_name(bump), hash_name(colour)], "target {at}");
        let bound = |name: &str| material.texture(hash_name(name)).map(|bound| bound.ask);
        assert_eq!(bound(colour), surface.colour);
        assert_eq!(bound(bump), surface.normal);
        assert_eq!(bound(colour).expect("a colour").scope, key(OWN_TXD));
        assert_eq!(
            bound(bump).expect("a bump").scope,
            AssetKey(EMBEDDED | key(at).0)
        );
        assert!(drawn_by.skinned, "target {at}");
        assert_eq!(drawn_by.bones, [5, 2], "target {at}");
    }
    // A mesh whose model states no skinning and no bone is rigid, and its shader sets no constant.
    let (rigid, _) = materials("by_name");
    let (material, drawn_by) = rigid.of_mesh(0, 0).expect("a shader draws the mesh");
    assert!(!drawn_by.skinned && drawn_by.bones.is_empty());
    assert!(material.parameters.is_empty());
    assert!(rigid.of_mesh(0, 1).is_none() && rigid.of_mesh(1, 0).is_none());
}

#[test]
fn a_channel_an_enhanced_file_keeps_in_a_run_of_its_own_is_gathered_a_vertex_at_a_time() {
    use or_io::codec::mesh::elements_g9;
    use or_io::decl::{File, Gen9};
    use or_io::gta5::GtaDrawable;
    let legacy = hand_built::drawable_bytes("runs9", 1);
    let woven = hand_built::enhanced("runs9.ydr", &legacy);
    // The same vertices with each channel in a run of its own: every position, then every normal, then every coordinate.
    let mut apart = <GtaDrawable<Gen9> as File>::from_bytes(&woven).expect("the file reads");
    let lod = &mut apart.base.lod_group.lods[0];
    let buffer = &mut *lod.models[0].geometries[0].vertex_buffer;
    let together = std::mem::take(&mut buffer.data);
    let stride = together.len() / CORNERS.len();
    let info = buffer.info.as_deref_mut().expect("a declaration");
    let mut sizes = Vec::new();
    for element in elements_g9(&info.offsets, &info.sizes, &info.types) {
        let size = element.format.byte_size().expect("a size");
        info.offsets[element.slot] = buffer.data.len() as u32;
        info.sizes[element.slot] = size as u8;
        for vertex in 0..CORNERS.len() {
            let at = vertex * stride + element.offset as usize;
            buffer.data.extend_from_slice(&together[at..at + size]);
        }
        sizes.push(size as u32);
    }
    assert_ne!(buffer.data, together, "the runs are the woven bytes");
    let files: Files = vec![
        types_file("props", &[held("woven9", ""), held("runs9", "")]),
        ("models/woven9.ydr".to_owned(), woven),
        (
            "models/runs9.ydr".to_owned(),
            apart.to_bytes().expect("a drawable"),
        ),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    let mut read = Vec::new();
    world.read_models(&index, &[key("woven9"), key("runs9")], &mut read);
    let mesh_of = |name: &str| {
        let outcome = (read.iter().find(|outcome| outcome.ask == key(name))).expect("an outcome");
        assert_eq!(outcome.target, Some(Generation::Gen9));
        match &outcome.model {
            Ok(model) => model.lods[0].meshes[0].clone(),
            Err(why) => panic!("{name} does not read: {why}"),
        }
    };
    let (woven, runs) = (mesh_of("woven9"), mesh_of("runs9"));
    // A vertex of the gathered mesh is its kept elements end to end, in the order of the file's channels.
    let mut at = 0;
    for (element, size) in runs.layout.elements.iter().zip(&sizes) {
        assert_eq!((element.offset, element.format.size()), (at, *size));
        at += size;
    }
    assert_eq!(runs.layout.elements.len(), sizes.len());
    assert_eq!(runs.layout.stride, at);
    assert_eq!(runs.vertices.len(), CORNERS.len() * at as usize);
    for semantic in [Semantic::Position, Semantic::Normal, Semantic::TexCoord(0)] {
        assert_eq!(numbers(&runs, semantic), numbers(&woven, semantic));
    }
    assert_eq!(numbers(&runs, Semantic::Position), CORNERS);
    assert_eq!(runs.indices, woven.indices);
}

#[test]
fn a_texture_reads_in_the_format_its_file_states_and_one_that_cannot_says_why() {
    use or_io::decl::File;
    use or_io::gta5::gen8::GrcTexture;
    use or_io::gta5::gen9::{GrcTextureG9, TileMode};
    use or_io::gta5::PgDictionary;
    let four_cc = |code: &[u8; 4]| u32::from_le_bytes(*code);
    let made = |name: &str, change: &dyn Fn(&mut GrcTexture)| {
        let mut texture = hand_built::texture(name, 11);
        change(&mut texture);
        texture
    };
    let mut formats = PgDictionary::<GrcTexture>::default();
    // One level each, the first of colours the file says are sRGB; the last is a format's number and no four letters.
    let stated = [
        ("three", four_cc(b"DXT3"), TextureFormat::Bc2),
        ("five", four_cc(b"DXT5"), TextureFormat::Bc3),
        ("one_channel", four_cc(b"ATI1"), TextureFormat::Bc4),
        ("two_channels", four_cc(b"ATI2"), TextureFormat::Bc5),
        ("seven", four_cc(b"BC7 "), TextureFormat::Bc7),
        ("plain", 32, TextureFormat::Rgba8),
        ("coverage", 28, TextureFormat::A8),
    ];
    for (name, format, _) in stated {
        formats.insert(made(name, &|texture| {
            texture.format = format;
            texture.mip_count = 1;
            texture.info_bits |= u8::from(name == "five");
            texture.backing_store = (0..=255).collect();
        }));
    }
    // Luminance alone, by its number: a format the core's texture has no word for.
    formats.insert(made("grey", &|texture| texture.format = 50));
    formats.insert(made("cube", &|texture| texture.image_type = 1));
    formats.insert(made("deep", &|texture| texture.depth = 4));
    // Its first level alone is more bytes than its store holds.
    formats.insert(made("short", &|texture| {
        texture.width = 64;
        texture.height = 64;
        texture.mip_count = 1;
    }));
    let plain = hand_built::enhanced("tiles9.ytd", &hand_built::textures_bytes(&[("tile", 3)]));
    let mut tiled =
        <PgDictionary<GrcTextureG9> as File>::from_bytes(&plain).expect("the dictionary reads");
    let tile = tiled.entries[0].as_deref_mut().expect("a texture");
    tile.tile_mode = or_io::decl::Open::new(TileMode::Standard);
    let files: Files = vec![
        (
            "textures/formats.ytd".to_owned(),
            formats.to_bytes().expect("a dictionary"),
        ),
        ("textures/plain9.ytd".to_owned(), plain),
        (
            "textures/tiles9.ytd".to_owned(),
            tiled.to_bytes().expect("a dictionary"),
        ),
        (
            "textures/ring_a.ytd".to_owned(),
            hand_built::textures_bytes(&[(MOSS, MOSS_SEED)]),
        ),
        // Two dictionaries that each fall through to the other.
        (
            "data/gtxd.meta".to_owned(),
            hand_built::relationships_bytes(&[("ring_a", "ring_b"), ("ring_b", "ring_a")]),
        ),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    let ask = |scope: &str, name: &str| TextureAsk {
        scope: key(scope),
        name: u64::from(hash(name)),
        pixels: u32::MAX,
    };
    let mut asks = vec![
        ask("formats", "five"),
        ask("formats", "grey"),
        ask("formats", "cube"),
        ask("formats", "deep"),
        ask("formats", "short"),
        ask("plain9", "tile"),
        ask("tiles9", "tile"),
        ask("ring_a", "no_such_texture"),
        ask("ring_b", MOSS),
    ];
    asks.extend(stated.map(|(name, ..)| ask("formats", name)));
    let mut read: Vec<(TextureAsk, Result<Texture, NoTexture>)> = Vec::new();
    let opened = world.read_textures(&index, &asks, &mut read);
    assert_eq!(opened.files, 4);
    let of = |at: usize| {
        let (given, texture) = &read[at];
        assert_eq!(*given, asks[at]);
        texture
    };
    let store: Vec<u8> = (0..=255).collect();
    for (at, (name, _, format)) in stated.into_iter().enumerate() {
        assert_eq!(
            of(9 + at),
            &Ok(Texture {
                width: 8,
                height: 8,
                format,
                srgb: name == "five",
                levels: vec![store[..format.level_bytes(8, 8)].to_vec()],
            }),
            "{name}"
        );
    }
    assert_eq!(of(0), of(10));
    assert_eq!(of(1), &Err(NoTexture::Format("L8".to_owned())));
    assert_eq!(of(2), &Err(NoTexture::NotFlat));
    assert_eq!(of(3), &Err(NoTexture::NotFlat));
    assert_eq!(of(4), &Err(NoTexture::PartLevel));
    assert!(of(5).is_ok(), "{:?}", of(5));
    assert_eq!(of(6), &Err(NoTexture::Tiled));
    // A chain that comes back to where it began is walked once round and no further.
    assert_eq!(
        of(7),
        &Err(NoTexture::NotInChain {
            walked: 2,
            absent: 1,
            unread: 0
        })
    );
    assert!(of(8).is_ok(), "{:?}", of(8));
}

/// One item of a water file's quads: its corners, its type, whether it is hidden and its height.
fn water_item([west, east, south, north]: [i32; 4], kind: u8, hidden: bool, z: f32) -> String {
    format!(
        "<Item><minX value=\"{west}\" /><maxX value=\"{east}\" /><minY value=\"{south}\" />\
         <maxY value=\"{north}\" /><Type value=\"{kind}\" /><IsInvisible value=\"{hidden}\" />\
         <z value=\"{z:.2}\" /></Item>"
    )
}

#[test]
fn the_water_file_of_an_install_reaches_the_world_as_sheets_at_their_heights() {
    use or_world::caps::Capability;
    use or_world::model::{Corner, WaterQuad};
    // A whole rectangle, a half that keeps its north-west corner, one hidden and one the game leaves out.
    let items = [
        water_item([-8, 8, 0, 4], 0, false, 1.5),
        water_item([10, 20, -4, 6], 2, false, 30.25),
        water_item([30, 40, 0, 4], 0, true, 2.0),
        water_item([50, 60, 0, 4], 5, false, 3.0),
    ];
    let file = format!(
        "<WaterData><WaterQuads>{}</WaterQuads></WaterData>",
        items.concat()
    );
    let water: Files = vec![("data/levels/gta5/water.xml".to_owned(), file.into_bytes())];
    let dir = install(&[("common.rpf", water), ("x64a.rpf", hand_built::files())]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    assert!(world.caps().has(Capability::Water));
    let sheets = world.water(&index).expect("the water file reads");
    assert_eq!(
        sheets,
        [
            WaterQuad {
                min: [-8.0, 0.0],
                max: [8.0, 4.0],
                height: 1.5,
                half: None,
            },
            WaterQuad {
                min: [10.0, -4.0],
                max: [20.0, 6.0],
                height: 30.25,
                half: Some(Corner::NorthWest),
            },
        ]
    );
    // Every corner of a sheet's surface stands at its height, and a half is one triangle that keeps its corner.
    let half = sheets[1].triangles();
    assert_eq!(half.len(), 1);
    assert!(half[0].contains(&Vec3::new(10.0, 6.0, 30.25)));
    assert!(!half[0].contains(&Vec3::new(20.0, -4.0, 30.25)));
    for corner in sheets.iter().flat_map(|sheet| {
        let height = sheet.height;
        (sheet.triangles().into_iter().flatten()).map(move |corner| (corner, height))
    }) {
        assert_eq!(corner.0.z, corner.1);
    }

    // An install with no water file has no water, and a file that is no water file is refused.
    let dry = install(&[("x64a.rpf", hand_built::files())]);
    let (world, index) = opened(dry.path(), scratch.path());
    assert_eq!(world.water(&index).expect("no file is no fault"), []);
    let broken: Files = vec![(
        "data/levels/gta5/water.xml".to_owned(),
        b"<Other />".to_vec(),
    )];
    let bad = install(&[("common.rpf", broken), ("x64a.rpf", hand_built::files())]);
    let (world, index) = opened(bad.path(), scratch.path());
    assert!(world.water(&index).is_err());
}

#[test]
fn a_cut_quad_of_any_type_is_water_where_the_file_says_it_covers_and_nowhere_else() {
    use or_io::gta5::data::water::CWaterData;
    // Every type from the whole rectangle to past the last the game names, each on a rectangle of its own.
    let types: Vec<u8> = (0..=8).collect();
    let corners = |kind: u8| {
        let west = i32::from(kind) * 100;
        [west, west + 40, -30, 50]
    };
    let items: Vec<String> = (types.iter())
        .map(|kind| water_item(corners(*kind), *kind, false, 2.0))
        .collect();
    let file = format!(
        "<WaterData><WaterQuads>{}</WaterQuads></WaterData>",
        items.concat()
    );
    let stated = CWaterData::open(file.as_bytes()).expect("the file reads");
    let water: Files = vec![("data/levels/gta5/water.xml".to_owned(), file.into_bytes())];
    let dir = install(&[("common.rpf", water), ("x64a.rpf", hand_built::files())]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    let sheets = world.water(&index).expect("the water file reads");
    // Whether a point seen from above lies in a triangle that turns counter-clockwise.
    let inside = |[a, b, c]: [Vec3; 3], at: Vec3| {
        [(a, b), (b, c), (c, a)]
            .iter()
            .all(|(from, to)| (*to - *from).cross(at - *from).z >= 0.0)
    };
    for (kind, quad) in types.iter().zip(&stated.water_quads) {
        let mut wet = 0;
        let [west, east, south, north] = corners(*kind).map(|n| n as f32);
        let triangles: Vec<[Vec3; 3]> = (sheets.iter())
            .filter(|sheet| sheet.min == [west, south])
            .flat_map(|sheet| sheet.triangles())
            .collect();
        // Sixteen points of the rectangle, none on either of its diagonals.
        for (i, j) in (0..4).flat_map(|i| (0..4).map(move |j| (i, j))) {
            let x = west + (east - west) * (i as f32 + 0.5) / 4.0;
            let y = south + (north - south) * (j as f32 + 0.3) / 4.0;
            let drawn = (triangles.iter()).any(|triangle| inside(*triangle, Vec3::new(x, y, 2.0)));
            assert_eq!(drawn, quad.covers(x, y), "type {kind} at {x}, {y}");
            wet += usize::from(drawn);
        }
        // The whole rectangle is all water, the one the game leaves out none, and a cut one some.
        match kind {
            0 => assert_eq!(wet, 16),
            5 => assert_eq!(wet, 0),
            _ => assert!((1..16).contains(&wet), "type {kind}: {wet}"),
        }
    }
}

#[test]
fn a_weather_a_group_names_that_no_name_is_known_for_is_listed_by_its_number() {
    use forest_fixture::{manifest_bytes, map_around, map_file};
    use or_world_gta5::state::flags;
    // Two groups a weather switches: one names the rain, the other a weather of no known name.
    let odd = "A_WEATHER_OF_NO_KNOWN_NAME";
    let map = map_around(world_fixture::cube([0.0; 3], 100.0), Vec::new());
    let files = vec![
        map_file("m_rain", &map),
        map_file("m_odd", &map),
        (
            "levels/_manifest.ymf".to_string(),
            manifest_bytes(&[
                ("m_rain", flags::WEATHER, 0, &["RAIN"]),
                ("m_odd", flags::WEATHER, 0, &[odd]),
            ]),
        ),
    ];
    let dir = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (world, index) = opened(dir.path(), scratch.path());
    let weathers = world.look().weathers(&index);
    let of = |id: u32| {
        let same = weathers
            .iter()
            .filter(|weather| weather.id == u64::from(id));
        same.map(|weather| weather.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(weathers[0].name, "CLEAR");
    assert_eq!(of(hash("RAIN")), ["RAIN"]);
    // It can be chosen, so the map it gates can be seen: once, after the named ones, as its number.
    assert_eq!(of(hash(odd)), [format!("{:#010x}", hash(odd))]);
    assert_eq!(
        weathers.last().map(|last| last.id),
        Some(u64::from(hash(odd)))
    );
}
