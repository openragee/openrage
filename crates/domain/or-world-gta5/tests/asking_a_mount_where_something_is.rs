//! Asking a mount built by hand where something is: a pasted place, a hash in each spelling, a model and a map by name, a
//! model's placements read from the maps that place it, and each copied as a script takes it.
//!
//! ⚠ Every expected value is computed from the fixture's own lists: a hash by the hash function, a spelling by formatting it, a
//! heading by the function a script's heading is read with, a height from the bound the fixture built.

use or_world_gta5::test_fixtures::world_fixture;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};
use or_io::NameIndex;
use or_title::vfs::EntryFacts;
use or_world::place::{read_pasted, Pasted, PastedPlace};
use or_world::transform::Pose;
use or_world_gta5::find::{
    find, names_of, place_maps, placements_of, Asked, Budget, Detail, Found, Install, Rank,
    SearchNames, Unread,
};
use or_world_gta5::script_text::{heading_of, ScriptForms};
use or_world_gta5::world_index::Archive;
use or_world_gta5::{Catalogue, MountedWorld, PlacementIndex, WorldIndex, WorldSource};
use world_fixture::{
    cube, hash, level_square, manifest_bytes, mesh_bound_bytes, mount, placing_map_bytes,
    types_bytes, write_archive, MapSpec, Placed, Span,
};

/// More than every map of a fixture comes to.
const ROOMY: Budget = Budget {
    placements: usize::MAX,
    bytes: u64::MAX,
};

/// Every index a question is answered from, built from one source.
struct Built {
    world: WorldIndex,
    catalogue: Catalogue,
    names: NameIndex,
    search: SearchNames,
    placements: PlacementIndex,
}

impl Built {
    fn of(source: &dyn WorldSource) -> Self {
        let (world, _) = WorldIndex::build(source, None);
        let (catalogue, names) = names_of(source);
        let search = SearchNames::new(&world, &names);
        let mut placements = PlacementIndex::new();
        assert_eq!(place_maps(&world, source, &mut placements), 0);
        Self {
            world,
            catalogue,
            names,
            search,
            placements,
        }
    }

    fn install(&self) -> Install<'_> {
        Install {
            world: &self.world,
            catalogue: &self.catalogue,
            names: &self.names,
            search: &self.search,
            placements: &self.placements,
        }
    }

    fn find(&self, text: &str, near: Option<Vec3>, limit: usize) -> Found {
        let asked = Asked { near, limit };
        find(text, &self.install(), &asked, None).expect("the text is read")
    }
}

/// A source that records each file opened whole, by where the mount lists it.
struct Opened<'a> {
    source: &'a dyn WorldSource,
    opened: RefCell<Vec<String>>,
}

impl WorldSource for Opened<'_> {
    fn identity(&self) -> String {
        self.source.identity()
    }

    fn archives(&self) -> Vec<Archive> {
        self.source.archives()
    }

    fn entries(&self, archive: usize, visit: &mut dyn FnMut(&EntryFacts)) {
        self.source.entries(archive, visit);
    }

    fn open(&self, archive: usize, logical: &str) -> Option<Vec<u8>> {
        self.opened.borrow_mut().push(logical.to_string());
        self.source.open(archive, logical)
    }

    fn open_head(&self, archive: usize, logical: &str, limit: usize) -> Option<Vec<u8>> {
        self.source.open_head(archive, logical, limit)
    }

    fn patch_of(&self, archive: usize) -> Option<String> {
        self.source.patch_of(archive)
    }
}

const TOWN: [f32; 3] = [100.0, 100.0, 0.0];
const DOCK: [f32; 3] = [400.0, 100.0, 0.0];
const HILL: [f32; 3] = [100.0, 400.0, 0.0];

/// The height of the town's floor as the fixture asks for it; the file's own is read back from the bound.
const FLOOR: f32 = 10.0;

/// Every archetype the type file declares. `prop_nameless` has no model file, so no file of the install states its name.
const MODELS: &[&str] = &[
    "bench",
    "bench_press",
    "prop_bench",
    "park_bench_long",
    "workbench",
    "prop_lamp",
    "prop_unplaced",
    "prop_nameless",
];

/// What each map places, in the order of its entities.
fn placed() -> Vec<(&'static str, [f32; 3], Vec<Placed>)> {
    vec![
        (
            "m_town",
            TOWN,
            vec![
                Placed::new("prop_lamp", [120.0, 120.0, 10.0], 0.0, 10),
                Placed::new("prop_bench", [110.0, 110.0, 10.0], 90.0, 11),
                Placed::new("prop_nameless", [130.0, 130.0, 10.0], 0.0, 12),
            ],
        ),
        (
            "m_dock",
            DOCK,
            vec![
                Placed::new("prop_bench", [410.0, 110.0, 5.0], 45.0, 21),
                Placed::new("workbench", [420.0, 120.0, 5.0], 0.0, 22),
                // Two of one model at one place are two entities.
                Placed::new("prop_bench", [410.0, 110.0, 5.0], 135.0, 23),
            ],
        ),
        (
            "m_hill",
            HILL,
            vec![
                // Another model at the very place of the bench, before it: a placement is paired with an entity of its
                // own model.
                Placed::new("prop_lamp", [150.0, 450.0, 30.0], 180.0, 30),
                Placed::new("prop_bench", [150.0, 450.0, 30.0], 270.0, 31),
            ],
        ),
    ]
}

/// The archive a mount is not made without, holding a manifest that names nothing.
fn write_common(root: &Path) {
    let manifest = manifest_bytes(&[], &[]);
    write_archive(root, "common.rpf", &[("data/_manifest.ymf", manifest)]);
}

/// An install of three maps a hundred metres square, a type file, a model file for each archetype but one, and a floor under
/// the town.
fn install() -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let root = scratch.path().join("install");
    std::fs::create_dir(&root).expect("mkdir");
    let unit: Span = cube([-1.0; 3], 2.0);
    let declared: Vec<(&str, Span, f32)> = MODELS.iter().map(|name| (*name, unit, 80.0)).collect();
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("types/props.ytyp".into(), types_bytes("props", &declared)),
        (
            "levels/m_town_0.ybn".into(),
            mesh_bound_bytes(level_square([TOWN[0], TOWN[1], FLOOR], 100.0, 0x21)),
        ),
    ];
    for (map, corner, entities) in placed() {
        let spec = MapSpec::around(cube(corner, 100.0));
        files.push((
            format!("levels/{map}.ymap"),
            placing_map_bytes(map, &spec, &entities),
        ));
    }
    for model in MODELS.iter().filter(|model| **model != "prop_nameless") {
        files.push((format!("models/{model}.ydr"), b"a model".to_vec()));
    }
    let files: Vec<(&str, Vec<u8>)> = (files.iter())
        .map(|(path, bytes)| (path.as_str(), bytes.clone()))
        .collect();
    write_archive(&root, "x64a.rpf", &files);
    write_common(&root);
    (scratch, root)
}

/// The heading a script reads of an entity the fixture turned `degrees` about the vertical axis.
fn heading(degrees: f32) -> f32 {
    heading_of(&Pose {
        position: Vec3::ZERO,
        rotation: Quat::from_rotation_z(degrees.to_radians()),
        scale_xy: 1.0,
        scale_z: 1.0,
    })
}

fn names(found: &Found) -> Vec<(&str, Rank)> {
    (found.models.iter())
        .map(|model| (model.name.as_deref().unwrap_or(""), model.rank))
        .collect()
}

#[test]
fn a_models_exact_name_ranks_first_then_a_prefix_then_a_part_after_an_underscore_then_contained() {
    let (_scratch, root) = install();
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let built = Built::of(&source);

    let found = built.find("Bench", None, 8);
    assert_eq!(
        names(&found),
        [
            ("bench", Rank::Exact),
            ("bench_press", Rank::Prefix),
            // By the part that answers: `bench` before `bench_long`.
            ("prop_bench", Rank::PartPrefix),
            ("park_bench_long", Rank::PartPrefix),
            ("workbench", Rank::Contained),
        ]
    );
    assert!(!found.more_models && found.place.is_none() && found.hash.is_none());
    // Text that neither begins nor ends a name or a part of one is contained all the same.
    assert_eq!(
        names(&built.find("orkb", None, 8)),
        [("workbench", Rank::Contained)]
    );
    // Each says the type file that declares it and how many placements the index holds.
    let file = built.world.type_file(hash("props")).expect("the type file");
    for model in &found.models {
        let declares = model.type_file.as_ref().expect("a type file");
        assert_eq!(
            (&declares.name, &declares.logical),
            (&file.name, &file.logical)
        );
        let name = model.name.as_deref().expect("a name");
        let count = placed()
            .iter()
            .flat_map(|(_, _, entities)| entities)
            .filter(|entity| entity.archetype == name)
            .count();
        assert_eq!(model.placements, count, "{name}");
        assert_eq!(model.hash, hash(name));
    }
    assert_eq!(found.models[2].placements, 4);

    // An index that states a name in capitals, as a name table may, names the model in lower case, which is what its hash
    // folds it to: by a part of it and by its hash alike.
    let mut capitals = NameIndex::new("test");
    capitals.insert("Prop_LAMP");
    assert_eq!(
        capitals
            .resolve(hash("prop_lamp"))
            .map(|stated| stated.name),
        Some("Prop_LAMP")
    );
    let search = SearchNames::new(&built.world, &capitals);
    let install = Install {
        names: &capitals,
        search: &search,
        ..built.install()
    };
    let asked = Asked {
        near: None,
        limit: 8,
    };
    let by_part = find("LAMP", &install, &asked, None).expect("text");
    assert_eq!(names(&by_part), [("prop_lamp", Rank::PartPrefix)]);
    let by_hash = find(&hash("prop_lamp").to_string(), &install, &asked, None).expect("a hash");
    assert_eq!(names(&by_hash), [("prop_lamp", Rank::Exact)]);
    let said = by_hash.hash.expect("a hash");
    assert_eq!(said.spellings.name.as_deref(), Some("prop_lamp"));

    // A name no file states is found typed in full, and by no part of it.
    assert_eq!(built.search.unnamed(), 1);
    assert_eq!(built.search.models(), MODELS.len() - 1);
    let whole = built.find("prop_nameless", None, 8);
    assert_eq!(names(&whole), [("prop_nameless", Rank::Exact)]);
    assert!(built.find("nameless", None, 8).models.is_empty());
}

#[test]
fn a_models_placements_are_read_under_a_budget_and_a_model_nothing_places_says_so() {
    let (_scratch, root) = install();
    let game = mount(&root);
    let mounted = MountedWorld::new(&game, &root);
    let built = Built::of(&mounted);
    let source = Opened {
        source: &mounted,
        opened: RefCell::new(Vec::new()),
    };
    let model = hash("prop_bench");
    let view = Vec3::new(400.0, 100.0, 5.0);

    // One byte of budget opens the nearest map and no other: the rest are listed where the index holds them, unread.
    let tight = Budget {
        placements: usize::MAX,
        bytes: 1,
    };
    let found = placements_of(model, &built.install(), &source, Some(view), &tight);
    assert_eq!(found.maps_read, 1);
    assert_eq!(source.opened.borrow().len(), 1);
    let read: Vec<bool> = (found.listed.iter())
        .map(|p| matches!(p.detail, Detail::Entity { .. }))
        .collect();
    assert_eq!(read, [true, true, false, false]);
    assert_eq!(found.listed[2].detail, Detail::Unread(Unread::Budget));
    assert_eq!(
        found.listed[2].position,
        Some(Vec3::new(110.0, 110.0, 10.0))
    );
    assert_eq!(found.listed[2].heading(), None);

    // No budget of bytes reads nothing, and a count lists the nearest only.
    source.opened.borrow_mut().clear();
    let none = Budget {
        placements: 3,
        bytes: 0,
    };
    let found = placements_of(model, &built.install(), &source, Some(view), &none);
    assert_eq!(
        (found.known, found.listed.len(), found.maps_read),
        (4, 3, 0)
    );
    assert!(source.opened.borrow().is_empty());
    assert_eq!(found.listed[2].map, hash("m_town"));

    // A model nothing places: the row says none, and there is nothing to list or to open.
    let row = &built.find("prop_unplaced", Some(view), 8).models[0];
    assert_eq!((row.placements, row.nearest), (0, None));
    let found = placements_of(
        hash("prop_unplaced"),
        &built.install(),
        &source,
        Some(view),
        &ROOMY,
    );
    assert_eq!(
        (found.known, found.listed.len(), found.maps_read),
        (0, 0, 0)
    );
    assert!(source.opened.borrow().is_empty());
}

/// Whether `text` reads back as a place within half of the last of `decimals` decimals of `position`, with `heading`.
fn reads_back(text: &str, position: Vec3, heading: Option<f32>, decimals: i32) {
    let Ok(Pasted::Place(PastedPlace {
        x,
        y,
        z: Some(z),
        heading: read,
    })) = read_pasted(text)
    else {
        panic!("{text:?} does not read as a place with a height");
    };
    let half = 0.5 * 10f32.powi(-decimals) + 1e-4;
    for (read, written) in [(x, position.x), (y, position.y), (z, position.z)] {
        assert!(
            (read - written).abs() <= half,
            "{text:?}: {read} is not {written}"
        );
    }
    match (read, heading) {
        (Some(read), Some(written)) => {
            assert!(
                (read - written).abs() <= half,
                "{text:?}: heading {read} is not {written}"
            )
        }
        (None, None) => {}
        other => panic!("{text:?}: the heading read and the one written are {other:?}"),
    }
}

#[test]
fn a_result_copied_for_a_script_reads_back_as_the_place_it_was_copied_from() {
    let (_scratch, root) = install();
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let built = Built::of(&source);
    let forms = ScriptForms::built_in().expect("the forms of the tree");
    assert_eq!(forms.forms.len(), 3);
    let view = Vec3::new(400.0, 100.0, 5.0);
    let found = placements_of(
        hash("prop_bench"),
        &built.install(),
        &source,
        Some(view),
        &ROOMY,
    );
    let unread = placements_of(
        hash("prop_bench"),
        &built.install(),
        &source,
        Some(view),
        &Budget {
            placements: usize::MAX,
            bytes: 0,
        },
    );
    let place = built.find("vector4(12.5, -340.25, 28, 271.5)", None, 8);
    let place = place.place.expect("a place");
    let flat = built.find("12.5, -340.25", None, 8).place.expect("a place");

    for form in &forms.forms {
        for decimals in [0usize, 2, 4] {
            // A placement: where it stands and the heading its map states.
            for placement in &found.listed {
                let text = placement.script(form, decimals).expect("written");
                let text = text.expect("an entity has a position");
                let position = placement.position.expect("a position");
                assert!(placement.heading().is_some());
                reads_back(&text, position, placement.heading(), decimals as i32);
            }
            // One whose map was not read has no heading to write.
            let text = unread.listed[0].script(form, decimals).expect("written");
            let position = unread.listed[0].position.expect("a position");
            reads_back(&text.expect("a position"), position, None, decimals as i32);

            // The place typed, with the heading typed; one of two numbers and no ground has nothing to copy.
            let text = place
                .script(form, decimals)
                .expect("written")
                .expect("a height");
            let typed = Vec3::new(12.5, -340.25, 28.0);
            reads_back(&text, typed, Some(271.5), decimals as i32);
            assert_eq!(flat.script(form, decimals).expect("nothing to write"), None);

            // The list of a model's placements holds each placement as the form writes it, in the list's order, under its name.
            let list = found.script("prop_bench", form, decimals).expect("written");
            let mut rest = list.as_str();
            for placement in &found.listed {
                let one = placement.script(form, decimals).expect("written");
                let one = one.expect("a position");
                let at = rest
                    .find(&one)
                    .unwrap_or_else(|| panic!("{list} lacks {one}"));
                rest = &rest[at + one.len()..];
            }
            assert_eq!(
                list.matches("\"prop_bench\"").count(),
                found.listed.len(),
                "{list}"
            );
        }
    }
}

/// An install of `models` archetypes, each with its model file and placed three times, over maps of ten entities.
fn sized(root: &Path, models: usize) {
    std::fs::create_dir(root).expect("mkdir");
    let name = |at: usize| format!("prop_{at:05}_crate");
    let unit: Span = cube([-1.0; 3], 2.0);
    let all: Vec<String> = (0..models).map(name).collect();
    let declared: Vec<(&str, Span, f32)> =
        all.iter().map(|name| (name.as_str(), unit, 80.0)).collect();
    let mut files: Vec<(String, Vec<u8>)> =
        vec![("types/props.ytyp".into(), types_bytes("props", &declared))];
    let entities: Vec<Placed> = (0..models * 3)
        .map(|at| {
            Placed::new(
                &all[at % models],
                [at as f32, (at % 7) as f32, 0.0],
                0.0,
                at as u32,
            )
        })
        .collect();
    for (at, entities) in entities.chunks(10).enumerate() {
        let spec = MapSpec::around(cube([at as f32 * 10.0, 0.0, 0.0], 10.0));
        let map = format!("m_{at:05}");
        files.push((
            format!("levels/{map}.ymap"),
            placing_map_bytes(&map, &spec, entities),
        ));
    }
    files.extend(
        all.iter()
            .map(|name| (format!("models/{name}.ydr"), b"a model".to_vec())),
    );
    let files: Vec<(&str, Vec<u8>)> = (files.iter())
        .map(|(path, bytes)| (path.as_str(), bytes.clone()))
        .collect();
    write_archive(root, "x64a.rpf", &files);
    write_common(root);
}

/// What five questions cost a mount of `models` models: the names compared, the placements visited, the map files opened to
/// list one model's placements, and the seconds the questions took.
fn cost(scratch: &Path, models: usize) -> (usize, usize, usize, f64) {
    let root = scratch.join(format!("install_{models}"));
    sized(&root, models);
    let game = mount(&root);
    let mounted = MountedWorld::new(&game, &root);
    let built = Built::of(&mounted);
    assert_eq!(built.search.models(), models);
    assert_eq!(built.placements.held(), models as u64 * 3);
    let source = Opened {
        source: &mounted,
        opened: RefCell::new(Vec::new()),
    };
    let view = Some(Vec3::ZERO);
    let started = std::time::Instant::now();
    let (mut names, mut placements) = (0, 0);
    let exact = "prop_00007_crate";
    let questions = [
        (exact, 1),
        ("prop_0000", 8),
        ("crate", 8),
        ("7_cr", 8),
        ("no_such_thing", 0),
    ];
    let maps = built.world.maps().len();
    // The names two binary searches compare, over the names and over their parts, of the models and of the maps, and the
    // rows each of the three passes may reach before it stops at one past the count asked for.
    let searched = 4 * (2 * models).ilog2() as usize + 4 * (8 + 2);
    for (text, rows) in questions {
        let found = built.find(text, view, 8);
        assert_eq!(found.models.len(), rows, "{text}");
        // ⚠ At most one pass over the names: a second would be as many names again.
        assert!(
            found.work.names <= models + maps + searched,
            "{text}: {} name(s) compared over {models} models and {maps} maps",
            found.work.names
        );
        // ⚠ The placements visited are those of the rows listed, three a model, whatever the mount holds.
        assert_eq!(found.work.placements, rows * 3, "{text}");
        names += found.work.names;
        placements += found.work.placements;
    }
    let by_hash = built.find(&format!("0x{:08X}", hash(exact)), view, 8);
    assert_eq!(
        (
            by_hash.models.len(),
            by_hash.work.names,
            by_hash.work.placements
        ),
        (1, 0, 3)
    );
    let listed = placements_of(hash(exact), &built.install(), &source, view, &ROOMY);
    assert_eq!((listed.known, listed.listed.len()), (3, 3));
    let seconds = started.elapsed().as_secs_f64();
    let opened = source.opened.borrow().len();
    (names, placements, opened, seconds)
}

/// The profile of a question over a mount of `n` names, counted by [`or_world_gta5::find::Work`]: two binary searches of about
/// log2 n names each, for the name and its prefix and for a prefix of a part after an underscore, then at most one pass over
/// the n names for text only contained, which ends at the count asked for; once over the models and once over the maps. A
/// hash compares no name. The placements visited are those of the rows listed, and a model's placements open the maps that
/// place it and no other. So a mount four times the size costs under four times the names, where a question that looked at
/// every placement for every name would cost sixteen, and the placements visited and the maps opened do not grow at all. The
/// test prints what it measured at 200 and at 800 models.
#[test]
fn a_question_costs_no_more_than_the_names_of_a_mount_and_never_their_square() {
    let scratch = tempfile::tempdir().expect("a scratch directory");
    let (small, large) = (200, 800);
    let (names_small, placements_small, opened_small, seconds_small) = cost(scratch.path(), small);
    let (names_large, placements_large, opened_large, seconds_large) = cost(scratch.path(), large);
    eprintln!(
        "\n=== five questions and a model's placements: {small} models, {names_small} name(s) compared, \
         {placements_small} placement(s) visited, {opened_small} map(s) opened, {seconds_small:.6} s; {large} models, \
         {names_large} name(s) compared, {placements_large} placement(s) visited, {opened_large} map(s) opened, \
         {seconds_large:.6} s ==="
    );
    // What does not grow at all: the placements visited and the maps opened are the answer's, three of each.
    assert_eq!(placements_small, placements_large);
    assert_eq!((opened_small, opened_large), (3, 3));
    // What grows with the names: the two questions that pass over every name, and no faster than the names do.
    assert!(
        names_small >= 2 * small && names_large >= 2 * large,
        "{names_small} {names_large}"
    );
    let grew = names_large as f64 / names_small as f64;
    let size = large as f64 / small as f64;
    assert!(
        grew <= size,
        "the names compared grew {grew:.2} times over a mount {size} times the size"
    );
}

/// The install at `root` opened through its title, its index kept under `scratch`: the world a find is asked of through the contract.
fn opened(
    root: &Path,
    scratch: &Path,
) -> (
    std::sync::Arc<dyn or_world::contract::WorldInstall>,
    or_world::model::Index,
) {
    use or_world::contract::{Keys, Opening, WorldSpec, WorldTitle};
    let (cancel, progress) = (or_job::Cancel::new(), or_job::Progress::new());
    let opening = Opening {
        config: scratch,
        keys: Keys::None,
        cancel: &cancel,
        progress: &progress,
    };
    let world = WorldSpec::of(or_world_gta5::LEGACY, root);
    let title = or_world_gta5::Gta5Title;
    let install = title.open(&world, &opening).expect("the install opens");
    let file = or_world::kept::file_for(scratch, title.id(), &world);
    let (index, _) =
        or_world::kept::refresh(title.id(), &world, &*install, &file).expect("an index");
    (install, index)
}

/// What the world answers `what`, asked from `near` with each group cut at `most`.
fn asked_of(
    world: &(
        std::sync::Arc<dyn or_world::contract::WorldInstall>,
        or_world::model::Index,
    ),
    what: or_world::find::Asked,
    near: Option<Vec3>,
    most: usize,
) -> or_world::find::FindAnswer {
    let ask = or_world::find::FindAsk { what, near, most };
    let mut worker = or_world::contract::Worker::new();
    (world.0.find(&world.1, &ask, &mut worker)).expect("the question is answered")
}

#[test]
fn through_the_contract_a_typed_model_is_listed_with_its_count_and_a_hash_finds_its_model() {
    use or_world::find::{Asked as What, Found as Row, Group};
    let (scratch, root) = install();
    let world = opened(&root, scratch.path());
    let model = hash("prop_bench");
    let placements = placed().into_iter().flat_map(|(_, _, entities)| entities);
    let count = (placements.filter(|entity| entity.archetype == "prop_bench")).count();
    assert!(count > 1, "the fixture places the model more than once");

    let typed = asked_of(&world, What::Typed("Prop_Bench".into()), None, 8);
    let models = typed.group(Group::Models).expect("models answer");
    assert_eq!(
        models.rows[0].found,
        Row::Model {
            hash: u64::from(model),
            name: Some("prop_bench".to_owned()),
            placed: Some(count),
        },
        "the model the text names is first, with how often the maps place it"
    );
    // A model no map places is listed all the same, placed no time.
    let unplaced = asked_of(&world, What::Typed("prop_unplaced".into()), None, 8);
    let unplaced = &unplaced.group(Group::Models).expect("a model").rows[0];
    assert!(matches!(
        unplaced.found,
        Row::Model {
            placed: Some(0),
            ..
        }
    ));
    // A part of a name lists every model that holds it, and a list cut at a count says how many it left out.
    let every = asked_of(&world, What::Typed("bench".into()), None, 64);
    let every = every.group(Group::Models).expect("models").rows.len();
    let benches = MODELS.iter().filter(|name| name.contains("bench")).count();
    assert_eq!(every, benches);
    let two = asked_of(&world, What::Typed("bench".into()), None, 2);
    let two = two.group(Group::Models).expect("models");
    assert_eq!((two.rows.len(), two.left_out), (2, benches - 2));

    // The hash in each spelling a script and a tool write finds the one model.
    for spelling in [
        format!("0x{model:08X}"),
        model.to_string(),
        (model as i32).to_string(),
    ] {
        let hashed = asked_of(&world, What::Typed(spelling.clone()), None, 8);
        let rows = &hashed.group(Group::Models).expect("a model").rows;
        assert_eq!(rows.len(), 1, "`{spelling}` names one model");
        assert!(
            matches!(&rows[0].found, Row::Model { hash, placed, .. } if *hash == u64::from(model) && *placed == Some(count)),
            "`{spelling}` finds {:?}",
            rows[0]
        );
    }
    // A map's name lists the map with its file and the middle of its box to look at.
    let maps = asked_of(&world, What::Typed("m_doc".into()), None, 8);
    let [dock] = &maps.group(Group::Maps).expect("a map").rows[..] else {
        panic!("one map answers");
    };
    let Row::Map {
        hash: named, file, ..
    } = &dock.found
    else {
        panic!("a map's row");
    };
    assert_eq!(*named, u64::from(hash("m_dock")));
    assert!(file.ends_with("m_dock.ymap"), "{file}");
    let centre = Vec3::from(DOCK) + Vec3::splat(50.0);
    assert_eq!(dock.look.map(|look| look.at), Some(centre));
}

#[test]
fn through_the_contract_the_placements_of_a_model_list_each_with_its_map_file_and_the_address_a_pick_names_it_by(
) {
    use or_world::find::{Asked as What, Found as Row, Group};
    let (scratch, root) = install();
    let world = opened(&root, scratch.path());
    let (install, index) = (&world.0, &world.1);
    let model = hash("prop_bench");
    let view = Vec3::new(400.0, 100.0, 5.0);
    let mut expected: Vec<(&str, usize, Placed)> = Vec::new();
    for (map, _, entities) in placed() {
        for (at, entity) in entities.into_iter().enumerate() {
            if entity.archetype == "prop_bench" {
                expected.push((map, at, entity));
            }
        }
    }
    let far = |entity: &Placed| Vec3::from(entity.position).distance(view);
    expected.sort_by(|a, b| far(&a.2).total_cmp(&far(&b.2)));

    let whole = asked_of(&world, What::PlacedOf(u64::from(model)), Some(view), 64);
    let listed = whole.group(Group::Placed).expect("placements");
    assert_eq!((listed.rows.len(), listed.left_out), (expected.len(), 0));
    let mut worker = or_world::contract::Worker::new();
    for (row, (map, at, entity)) in listed.rows.iter().zip(&expected) {
        let Row::Placed {
            model: of,
            model_name,
            file,
            address,
            heading: turned,
        } = &row.found
        else {
            panic!("a placement's row");
        };
        assert_eq!(
            (*of, model_name.as_deref()),
            (u64::from(model), Some("prop_bench"))
        );
        assert!(
            file.ends_with(&format!("{map}.ymap")),
            "{file} is the file of {map}"
        );
        assert_eq!(*turned, Some(heading(entity.heading)));
        assert_eq!(
            row.look.map(|look| look.at),
            Some(Vec3::from(entity.position))
        );
        // The address is the one the world names that entity by when a pick meets it, and reads back to its node.
        let id = index.named(u64::from(hash(map))).expect("the map's row");
        let body = (install.maps().read(index, id, &mut worker)).expect("the map reads");
        let named = (install.name_of(index, id.key(), &*body, *at as u32)).expect("a name");
        assert_eq!(address.as_deref(), Some(named.address.as_str()));
        assert_eq!(named.archetype, u64::from(model));
        let node = install.node_at(index, &named.address).expect("a node");
        assert_eq!(node, (id.key(), *at as u32));
    }
    // Cut at two: the two nearest, and the rest counted.
    let two = asked_of(&world, What::PlacedOf(u64::from(model)), Some(view), 2);
    let two = two.group(Group::Placed).expect("placements");
    assert_eq!(two.rows, listed.rows[..2]);
    assert_eq!(two.left_out, expected.len() - 2);
    // A model no map places, and a number no archetype is named by, list nothing.
    for none in [u64::from(hash("prop_unplaced")), u64::MAX] {
        let none = asked_of(&world, What::PlacedOf(none), Some(view), 8);
        assert!(none.groups.is_empty(), "{none:?}");
    }
}

#[test]
fn through_the_contract_coordinates_pasted_as_a_script_vector_are_a_place_and_two_numbers_go_to_the_ground(
) {
    use or_world::find::{Asked as What, Found as Row, Group, PLACE_BACK};
    let (scratch, root) = install();
    let world = opened(&root, scratch.path());
    let floor = level_square([TOWN[0], TOWN[1], FLOOR], 100.0, 0x21);
    let height = floor.vertex_position(0).expect("a vertex")[2];
    let typed = Vec3::new(150.0, 150.0, height + 0.5);
    let text = format!("vector4({}, {}, {}, 90.0)", typed.x, typed.y, typed.z);
    let found = asked_of(&world, What::Typed(text), None, 8);
    let first = found.groups.first().expect("a place");
    assert_eq!(first.group, Group::Places, "the place is the first group");
    let [place] = &first.rows[..] else {
        panic!("one place");
    };
    let Row::Place(pasted) = &place.found else {
        panic!("a place's row");
    };
    assert_eq!(
        (pasted.x, pasted.y, pasted.z, pasted.heading),
        (typed.x, typed.y, Some(typed.z), Some(90.0))
    );
    let look = place.look.expect("somewhere to look");
    assert_eq!((look.at, look.back), (typed, PLACE_BACK));
    // The map that streams there follows, and no model is searched for.
    let maps = found.group(Group::Maps).expect("the map there");
    assert!(
        matches!(&maps.rows[..], [row] if matches!(&row.found, Row::Map { hash: map, .. } if *map == u64::from(hash("m_town"))))
    );
    assert!(found.group(Group::Models).is_none());

    // Two numbers have no height: the place is looked at on the ground of its column.
    let flat = asked_of(&world, What::Typed("150, 150".into()), None, 8);
    let place = &flat.group(Group::Places).expect("a place").rows[0];
    assert_eq!(
        place.look.map(|look| look.at),
        Some(Vec3::new(150.0, 150.0, height))
    );
    // Over no ground, two numbers are a place with nowhere to look.
    let nowhere = asked_of(&world, What::Typed("-5000, -5000".into()), None, 8);
    let place = &nowhere.group(Group::Places).expect("a place").rows[0];
    assert_eq!(place.look, None);
    // What has the shape of a place and is none is refused, with why.
    let ask = or_world::find::FindAsk {
        what: What::Typed("vector3(1e39, 0, 0)".into()),
        near: None,
        most: 8,
    };
    let mut worker = or_world::contract::Worker::new();
    let refused = world.0.find(&world.1, &ask, &mut worker);
    assert!(
        matches!(refused, Err(or_world::contract::WorldError::Asked(_))),
        "{:?}",
        refused.map(|answer| answer.groups.len())
    );
}
