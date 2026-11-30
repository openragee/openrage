//! The world index of a mount built by hand: what it names, what it answers at a position, and
//! what it reads again of an install it has kept.
//!
//! ⚠ Every expected value is computed from the fixture's own lists, and each test says how many
//! things it compared: an index that named nothing would agree with a mount that listed nothing.

#[path = "../../or-world-gta5/tests/world_fixture/mod.rs"]
mod world_fixture;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use glam::Vec3;
use or_title::MountedGame;
use or_world_gta5::world_index::{
    refresh, Archive, Kept, KeptError, KeptState, Stamp, RULES, VERSION,
};
use or_world_gta5::{MountedWorld, Via, WorldIndex, WorldSource};
use world_fixture::{
    bound_bytes, cube, hash, held_to_its_mount, manifest_bytes, map_bytes, mount, mount_all,
    types_bytes, write_archive, Counting, MapSpec, Span,
};

/// One file of the fixture: where it sits in its archive, and what it is.
#[derive(Clone)]
enum What {
    Map(MapSpec),
    Types(Vec<(&'static str, Span, f32)>),
    Manifest,
    /// A manifest naming these bounds for these map groups, and none for an interior.
    Groups(Vec<(&'static str, Vec<&'static str>)>),
    Bound(Span),
    /// Bytes as they are, whatever the file's name says they are.
    Raw(Vec<u8>),
}

type Files = Vec<(&'static str, What)>;

/// The bounds the manifest names for a map group, one of them a file the install lacks.
const GROUP_BOUNDS: &[&str] = &["m_group_0", "hi@m_group_0", "m_group_9"];
const INTERIOR_BOUNDS: &[&str] = &["v_int_shop_0"];

fn north() -> Span {
    cube([100.0, 100.0, 0.0], 100.0)
}

fn group() -> Span {
    cube([1000.0, 0.0, 0.0], 100.0)
}

fn south() -> Span {
    cube([100.0, -300.0, 0.0], 100.0)
}

/// The three archives of the fixture, in mount order.
///
/// `x64b.rpf` holds a second `m_north.ymap`, which shadows `x64a.rpf`'s, a type file that
/// declares `prop_a` again, and an archive nested in it that holds a map and a bound.
fn archives() -> Vec<(&'static str, Files)> {
    let child = MapSpec {
        parent: "m_north",
        content_flags: 1,
        ..MapSpec::around(cube([120.0, 120.0, 0.0], 20.0))
    };
    let shadowed = MapSpec {
        content_flags: 2,
        ..MapSpec::around(cube([-900.0, -900.0, 0.0], 50.0))
    };
    let later = MapSpec {
        content_flags: 4,
        flags: 1,
        ..MapSpec::around(north())
    };
    let south = MapSpec {
        interiors: vec!["v_int_shop"],
        ..MapSpec::around(south())
    };
    let unit = cube([-1.0, -1.0, -1.0], 2.0);
    vec![
        (
            "common.rpf",
            vec![("data/levels/gta5/_manifest.ymf", What::Manifest)],
        ),
        (
            "x64a.rpf",
            vec![
                ("levels/m_north.ymap", What::Map(shadowed)),
                ("levels/m_north_child.ymap", What::Map(child)),
                ("levels/m_group.ymap", What::Map(MapSpec::around(group()))),
                (
                    "levels/m_north_0.ybn",
                    What::Bound(cube([110.0, 110.0, 0.0], 30.0)),
                ),
                (
                    "levels/hi@m_north_0.ybn",
                    What::Bound(cube([110.0, 110.0, 0.0], 30.0)),
                ),
                // Named after the map and lying outside its streaming extents.
                (
                    "levels/ma@m_north_1.ybn",
                    What::Bound(cube([500.0, 500.0, 0.0], 10.0)),
                ),
                (
                    "levels/m_group_0.ybn",
                    What::Bound(cube([1010.0, 10.0, 0.0], 30.0)),
                ),
                (
                    "levels/hi@m_group_0.ybn",
                    What::Bound(cube([1010.0, 10.0, 0.0], 30.0)),
                ),
                // Named after the group's map, which the manifest names other bounds for.
                (
                    "levels/m_group_7.ybn",
                    What::Bound(cube([1050.0, 50.0, 0.0], 30.0)),
                ),
                // An archetype's own collision, about its origin, twice: one stem no map could
                // name, and one that reads as `<map>_N` of a map the install lacks.
                ("props/prop_col.ybn", What::Bound(unit)),
                ("props/prop_bench_01.ybn", What::Bound(unit)),
                (
                    "types/types_a.ytyp",
                    What::Types(vec![("prop_a", unit, 100.0), ("prop_b", unit, 60.0)]),
                ),
            ],
        ),
        (
            "x64b.rpf",
            vec![
                ("patch/m_north.ymap", What::Map(later)),
                ("levels/pack.rpf/m_south.ymap", What::Map(south)),
                (
                    "levels/pack.rpf/v_int_shop_0.ybn",
                    What::Bound(cube([120.0, -280.0, 0.0], 20.0)),
                ),
                (
                    "types/types_b.ytyp",
                    What::Types(vec![
                        ("prop_a", cube([-2.0, -2.0, -2.0], 4.0), 250.0),
                        ("prop_c", unit, 30.0),
                    ]),
                ),
            ],
        ),
    ]
}

fn bytes_of(path: &str, what: &What) -> Vec<u8> {
    let stem = path.rsplit('/').next().expect("a leaf");
    let stem = stem.rsplit_once('.').expect("an extension").0;
    match what {
        What::Map(spec) => map_bytes(stem, spec),
        What::Types(archetypes) => types_bytes(stem, archetypes),
        What::Manifest => manifest_bytes(
            &[("m_group", GROUP_BOUNDS)],
            &[("v_int_shop", INTERIOR_BOUNDS)],
        ),
        What::Groups(groups) => {
            let groups: Vec<(&str, &[&str])> = (groups.iter())
                .map(|(name, bounds)| (*name, bounds.as_slice()))
                .collect();
            manifest_bytes(&groups, &[])
        }
        What::Bound(span) => bound_bytes(*span),
        What::Raw(bytes) => bytes.clone(),
    }
}

fn write(root: &Path, name: &str, files: &Files) {
    let files: Vec<(&str, Vec<u8>)> = (files.iter())
        .map(|(path, what)| (*path, bytes_of(path, what)))
        .collect();
    write_archive(root, name, &files);
}

/// An install holding `archives`, and the folder's guard.
fn install_of(archives: &[(&'static str, Files)]) -> (tempfile::TempDir, PathBuf) {
    let scratch = tempfile::Builder::new()
        .prefix("or-depends-world-")
        .tempdir()
        .expect("mkdir");
    let root = scratch.path().join("install");
    std::fs::create_dir(&root).expect("mkdir");
    for (name, files) in archives {
        write(&root, name, files);
    }
    (scratch, root)
}

fn install() -> (tempfile::TempDir, PathBuf) {
    install_of(&archives())
}

fn built(game: &MountedGame, root: &Path) -> WorldIndex {
    WorldIndex::build(&MountedWorld::new(game, root), None).0
}

fn vec3(v: [f32; 3]) -> Vec3 {
    Vec3::from(v)
}

fn span(s: Span) -> (Vec3, Vec3) {
    (vec3(s.0), vec3(s.1))
}

fn centre(s: Span) -> Vec3 {
    (vec3(s.0) + vec3(s.1)) * 0.5
}

fn names<'a>(
    maps: impl IntoIterator<Item = &'a or_world_gta5::world_index::Map>,
) -> BTreeSet<String> {
    maps.into_iter().map(|map| map.name.clone()).collect()
}

#[test]
fn a_point_answers_the_bounds_something_carries_whose_box_holds_it() {
    let (_scratch, root) = install();
    let game = mount(&root);
    let index = built(&game, &root);
    let at = |point: Vec3| -> BTreeMap<String, Vec<(u32, Via)>> {
        (index.bounds_at(point).iter())
            .map(|found| {
                let carriers = found.carriers.iter().map(|c| (c.name, c.via));
                (found.bound.name.clone(), carriers.collect())
            })
            .collect()
    };
    let stem = |inside| Via::MapStemConvention {
        inside_streaming_box: Some(inside),
    };

    let north = at(centre(cube([110.0, 110.0, 0.0], 30.0)));
    let expected: BTreeMap<String, Vec<(u32, Via)>> = [
        ("m_north_0".to_string(), vec![(hash("m_north"), stem(true))]),
        (
            "hi@m_north_0".to_string(),
            vec![(hash("m_north"), stem(true))],
        ),
    ]
    .into();
    assert_eq!(north, expected);

    let group = at(centre(cube([1010.0, 10.0, 0.0], 30.0)));
    let by_group = vec![(hash("m_group"), Via::ManifestMapDataGroup)];
    let expected: BTreeMap<String, Vec<(u32, Via)>> = [
        ("m_group_0".to_string(), by_group.clone()),
        ("hi@m_group_0".to_string(), by_group),
    ]
    .into();
    assert_eq!(group, expected);

    // An interior carries this one alone, so its box is about the interior and holds no place.
    let shop = index.bound(hash("v_int_shop_0")).and_then(|b| b.span);
    assert_eq!(
        shop.map(|(min, max)| (min + max) * 0.5).map(at),
        Some(BTreeMap::new())
    );

    // Its box holds this point, and nothing carries it: the manifest names the group's bounds.
    let uncarried = Vec3::new(1075.0, 75.0, 25.0);
    let span = index
        .bound(hash("m_group_7"))
        .and_then(|b| b.span)
        .expect("read");
    assert!(uncarried.cmpge(span.0).all() && uncarried.cmple(span.1).all());
    assert_eq!(at(uncarried), BTreeMap::new());

    // Two archetypes' own collision hold the origin in their boxes, and are no place in the world.
    for prop in ["prop_col", "prop_bench_01"] {
        let span = index.bound(hash(prop)).and_then(|b| b.span).expect("read");
        assert!(Vec3::ZERO.cmpge(span.0).all() && Vec3::ZERO.cmple(span.1).all());
    }
    assert_eq!(at(Vec3::ZERO), BTreeMap::new());
    assert_eq!(at(Vec3::splat(5000.0)), BTreeMap::new());

    let carried: usize = 3 + GROUP_BOUNDS.len() + INTERIOR_BOUNDS.len();
    assert_eq!(index.carried_bounds(), carried);
    assert_eq!(
        index.bounds().len(),
        9,
        "every `.ybn` is named, carried or not"
    );
}

/// An interior stands far from the origin and its bound states a box about the interior's own
/// origin, as every such bound of both installs does: that box holds no place of the world.
#[test]
fn an_interiors_bound_whose_box_is_about_the_interior_is_answered_at_no_position_and_named_by_its_map(
) {
    let far = cube([2000.0, 2000.0, 0.0], 100.0);
    let town = cube([-50.0, -50.0, 0.0], 100.0);
    let room = cube([-8.0, -8.0, -1.0], 16.0);
    let manifest = manifest_bytes(&[], &[("int_far", &["int_far_col"])]);
    let archives: Vec<(&'static str, Files)> = vec![
        (
            "common.rpf",
            vec![("data/levels/gta5/_manifest.ymf", What::Raw(manifest))],
        ),
        (
            "x64a.rpf",
            vec![
                (
                    "levels/m_far.ymap",
                    What::Map(MapSpec {
                        interiors: vec!["int_far"],
                        ..MapSpec::around(far)
                    }),
                ),
                ("levels/m_town.ymap", What::Map(MapSpec::around(town))),
                ("levels/m_town_0.ybn", What::Bound(town)),
                ("levels/int_far_col.ybn", What::Bound(room)),
            ],
        ),
    ];
    let (_scratch, root) = install_of(&archives);
    let game = mount(&root);
    let index = built(&game, &root);
    let names = |found: Vec<or_world_gta5::world_index::BoundAt<'_>>| -> Vec<String> {
        found.iter().map(|at| at.bound.name.clone()).collect()
    };

    // The origin is in the interior's box and in the town's: the town alone is there.
    let origin = centre(room);
    assert!(origin.cmpge(Vec3::from(town.0)).all() && origin.cmple(Vec3::from(town.1)).all());
    assert_eq!(names(index.bounds_at(origin)), ["m_town_0"]);
    assert_eq!(
        names(index.bounds_in_column(origin.x, origin.y)),
        ["m_town_0"]
    );
    assert_eq!(
        names(index.bounds_near_column(origin.x, origin.y, 500.0)),
        ["m_town_0"]
    );

    // It is carried, and named where the map that places its interior streams.
    let carried = index.bounds_of_map(hash("m_far"));
    let by_interior: Vec<&str> = (carried.iter())
        .filter(|c| matches!(c.via, Via::ManifestInterior))
        .filter_map(|c| Some(c.bound?.name.as_str()))
        .collect();
    assert_eq!(by_interior, ["int_far_col"]);
    assert_eq!(index.carried_bounds(), 2);
    let there = centre(far);
    assert_eq!(
        names(index.interior_bounds_near_column(there.x, there.y, 0.0)),
        ["int_far_col"]
    );
    assert!(index.bounds_at(there).is_empty());
    assert!(index
        .interior_bounds_near_column(origin.x, origin.y, 0.0)
        .is_empty());
}

/// How many files of the fixture's archive `name` an index opens: each map, type file, manifest
/// and bound once.
fn files_of(archives: &[(&'static str, Files)], name: &str) -> u32 {
    let (_, files) = archives.iter().find(|(n, _)| *n == name).expect(name);
    files.len() as u32
}

fn kept_file(scratch: &tempfile::TempDir) -> PathBuf {
    scratch.path().join("kept").join("world.index")
}

/// What an index answers, as text: every map, type file and bound, and what lies at a few points.
fn answers(index: &WorldIndex) -> String {
    let mut out = format!(
        "{:#?}\n{:#?}\n{:#?}\n{:#?}\n",
        index.maps(),
        index.type_files(),
        archetypes(index),
        index.bounds()
    );
    for point in [
        centre(north()),
        centre(group()),
        centre(south()),
        Vec3::ZERO,
    ] {
        out += &format!("{point}: {:?}\n", names(index.maps_at(point)));
        out += &format!("{point}: {:?}\n", index.bounds_at(point));
    }
    for map in index.maps() {
        out += &format!("{}: {:?}\n", map.name, index.bounds_of_map(map.hash));
    }
    out
}

fn modified(path: &Path) -> SystemTime {
    let meta = std::fs::metadata(path).expect("there");
    meta.modified().expect("a modification time")
}

/// Write the archive `name` again and date it ten seconds after it stood.
///
/// ⚠ Some file systems keep a time to the tick of a coarse clock, and an archive is whole blocks:
/// two writes a few milliseconds apart can bear one time and one size.
fn write_later(root: &Path, name: &str, files: &Files) {
    let path = root.join(name);
    let stood = modified(&path);
    write(root, name, files);
    set_modified(&path, stood + Duration::from_secs(10));
}

fn set_modified(path: &Path, time: SystemTime) {
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .expect("opened");
    file.set_modified(time).expect("timed");
}

#[test]
fn after_one_archive_changes_only_its_entries_are_read_again() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let game = mount(&root);
    let (first, _) = refresh(&MountedWorld::new(&game, &root), &file);
    assert_eq!(
        names(first.maps_at(centre(south()))),
        ["m_south".to_string()].into()
    );
    drop(game);

    // `x64b.rpf` is written again: `m_south` has moved and a map is new.
    let moved = cube([3000.0, 3000.0, 0.0], 100.0);
    let mut changed = archives();
    let (_, files) = changed
        .iter_mut()
        .find(|(n, _)| *n == "x64b.rpf")
        .expect("x64b");
    for (path, what) in files.iter_mut() {
        if *path == "levels/pack.rpf/m_south.ymap" {
            *what = What::Map(MapSpec::around(moved));
        }
    }
    files.push(("levels/m_new.ymap", What::Map(MapSpec::around(south()))));
    write_later(&root, "x64b.rpf", files);

    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let counting = Counting::new(&source);
    let (second, report) = refresh(&counting, &file);
    assert!(
        matches!(report.kept, KeptState::Changed),
        "{:?}",
        report.kept
    );
    assert_eq!(report.read, ["x64b.rpf"]);
    let opened = files_of(&changed, "x64b.rpf");
    assert_eq!(counting.counts(), (vec![0, 0, 1], vec![0, 0, opened]));
    assert_eq!(report.opened, u64::from(opened));

    assert_eq!(
        names(second.maps_at(centre(south()))),
        ["m_new".to_string()].into()
    );
    assert_eq!(
        names(second.maps_at(centre(moved))),
        ["m_south".to_string()].into()
    );
    // What the unchanged archive holds is answered as before, from the kept file.
    assert_eq!(
        names(second.maps_at(centre(group()))),
        ["m_group".to_string()].into()
    );
    assert_eq!(
        second.bounds_of_map(hash("m_group")),
        first.bounds_of_map(hash("m_group"))
    );
    assert_eq!(second.maps().len(), first.maps().len() + 1);

    // The same bytes written ten seconds later are another archive to the key: read again.
    let x64a = root.join("x64a.rpf");
    set_modified(&x64a, modified(&x64a) + Duration::from_secs(10));
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let counting = Counting::new(&source);
    let (third, report) = refresh(&counting, &file);
    assert_eq!(report.read, ["x64a.rpf"]);
    assert_eq!(counting.counts().0, vec![0, 1, 0]);
    assert_eq!(answers(&third), answers(&second));

    // And then nothing has changed.
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let counting = Counting::new(&source);
    let (_, report) = refresh(&counting, &file);
    assert!(
        matches!(report.kept, KeptState::Current),
        "{:?}",
        report.kept
    );
    assert_eq!(counting.counts(), (vec![0, 0, 0], vec![0, 0, 0]));
}

/// A build over `root` from the file as it is, and the number of archives it read again.
fn read_again(root: &Path, file: &Path) -> (WorldIndex, KeptState, usize) {
    let game = mount(root);
    let source = MountedWorld::new(&game, root);
    let counting = Counting::new(&source);
    let (index, report) = refresh(&counting, file);
    let listed: u32 = counting.counts().0.iter().sum();
    assert_eq!(listed as usize, report.read.len());
    (index, report.kept, report.read.len())
}

#[test]
fn a_kept_file_of_another_version_or_another_key_is_rebuilt_never_trusted() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let (first, ..) = read_again(&root, &file);
    let sealed = std::fs::read(&file).expect("kept");
    assert!(Kept::unseal(&sealed).is_ok());

    // The version is the second word of the file and the rules the third.
    assert_eq!(sealed[4..8], VERSION.to_le_bytes());
    assert_eq!(sealed[8..12], RULES.to_le_bytes());
    let mut another_version = sealed.clone();
    another_version[4] += 1;
    let mut other_rules = sealed.clone();
    other_rules[8] += 1;
    let refused = Kept::unseal(&another_version).expect_err("another version");
    assert!(
        matches!(refused, KeptError::Version { found } if found == VERSION + 1),
        "{refused}"
    );
    let refused = Kept::unseal(&other_rules).expect_err("other rules");
    assert!(
        matches!(refused, KeptError::Rules { found } if found == RULES + 1),
        "{refused}"
    );
    for other in [&another_version, &other_rules] {
        std::fs::write(&file, other).expect("written");
        let (index, kept, read) = read_again(&root, &file);
        assert!(matches!(kept, KeptState::Refused(_)), "{kept:?}");
        assert_eq!(read, 3, "every archive is read again");
        assert_eq!(answers(&index), answers(&first));
        let (_, kept, read) = read_again(&root, &file);
        assert!(
            matches!(kept, KeptState::Current) && read == 0,
            "not kept anew: {kept:?}"
        );
    }

    // The key is the first word of what the file seals: one that is not its archives' is refused.
    let stream = &sealed[20..];
    let mut plain = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(stream), &mut plain)
        .expect("inflates");
    assert_eq!(plain[..8], first.key().to_le_bytes());
    plain[0] ^= 1;
    let mut other_key = sealed[..20].to_vec();
    let mut stream = flate2::write::ZlibEncoder::new(&mut other_key, flate2::Compression::fast());
    std::io::Write::write_all(&mut stream, &plain).expect("deflates");
    stream.finish().expect("deflates");
    let refused = Kept::unseal(&other_key).expect_err("a key that is not its archives'");
    assert!(matches!(refused, KeptError::Malformed(_)), "{refused}");
    std::fs::write(&file, &other_key).expect("written");
    let (_, kept, read) = read_again(&root, &file);
    assert!(
        matches!(kept, KeptState::Refused(KeptError::Malformed(_))),
        "{kept:?}"
    );
    assert_eq!(read, 3);

    // Another install whose archives are the same bytes, sizes and times: its key is another,
    // and nothing of the kept file answers for it.
    let other = scratch.path().join("other-install");
    std::fs::create_dir(&other).expect("mkdir");
    let mut shifted = archives();
    for (name, _) in &shifted {
        std::fs::copy(root.join(name), other.join(name)).expect("copied");
        set_modified(&other.join(name), modified(&root.join(name)));
    }
    let same_stamps = |a: &Path, b: &Path| {
        let game = (mount(a), mount(b));
        let stamps = |game, root| {
            let source = MountedWorld::new(game, root);
            let archives = or_world_gta5::WorldSource::archives(&source);
            assert!(archives.iter().all(|archive| archive.stamp.is_some()));
            archives
        };
        stamps(&game.0, a) == stamps(&game.1, b)
    };
    assert!(
        same_stamps(&root, &other),
        "the copy is the same archives to a stamp"
    );
    let (index, kept, read) = read_again(&other, &file);
    assert!(matches!(kept, KeptState::Foreign), "{kept:?}");
    assert_eq!(read, 3, "every archive of the other install is read");
    assert_ne!(index.key(), first.key());

    // Its archives then change under the names the first install's had: the kept file of the
    // first, put back, answers nothing for them.
    std::fs::write(&file, &sealed).expect("written");
    let (_, files) = shifted
        .iter_mut()
        .find(|(n, _)| *n == "x64b.rpf")
        .expect("x64b");
    files.retain(|(path, _)| *path != "levels/pack.rpf/m_south.ymap");
    write_later(&other, "x64b.rpf", files);
    let (index, kept, read) = read_again(&other, &file);
    assert!(matches!(kept, KeptState::Foreign), "{kept:?}");
    assert_eq!(read, 3);
    assert!(
        index.map(hash("m_south")).is_none(),
        "the kept file's map answered"
    );
    assert!(first.map(hash("m_south")).is_some());
}

#[test]
fn a_truncated_or_corrupt_kept_file_is_refused_with_an_error_and_rebuilt() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let (first, ..) = read_again(&root, &file);
    let sealed = std::fs::read(&file).expect("kept");
    assert!(sealed.len() > 200, "{} bytes", sealed.len());

    // Cut at every length: none reads as an index.
    for len in 0..sealed.len() {
        let refused = Kept::unseal(&sealed[..len]);
        assert!(refused.is_err(), "the first {len} bytes read as an index");
    }
    // With every byte in turn inverted: the file is refused, or it says what it said. A byte of
    // the stream can spell the same bytes another way (a run of zeros copied from one byte back
    // or from two), and the checksum then holds because nothing it sums has changed.
    let whole = Kept::unseal(&sealed).expect("whole");
    let (head, checksum) = (20, sealed.len() - 4);
    let mut refused = 0;
    for at in 0..sealed.len() {
        let mut altered = sealed.clone();
        altered[at] ^= 0xFF;
        match Kept::unseal(&altered) {
            Err(_) => refused += 1,
            Ok(same) => {
                assert!(
                    (head..checksum).contains(&at),
                    "byte {at} of the head or the checksum inverted reads as an index"
                );
                assert_eq!(same, whole, "byte {at} inverted reads as another index");
            }
        }
    }
    assert!(
        refused >= sealed.len() * 9 / 10,
        "{refused} of {} refused",
        sealed.len()
    );
    let mut longer = sealed.clone();
    longer.push(0);
    assert!(
        Kept::unseal(&longer).is_err(),
        "a byte after the stream's end reads as an index"
    );

    // Cut in half, and with the last byte of its checksum inverted.
    let mut altered = sealed.clone();
    altered[sealed.len() - 1] ^= 0xFF;
    for damaged in [&sealed[..sealed.len() / 2], &altered[..]] {
        let refused = Kept::unseal(damaged).expect_err("damaged");
        assert!(matches!(refused, KeptError::Damaged), "{refused}");
        std::fs::write(&file, damaged).expect("written");
        let (index, kept, read) = read_again(&root, &file);
        assert!(
            matches!(kept, KeptState::Refused(KeptError::Damaged)),
            "{kept:?}"
        );
        assert_eq!(read, 3, "every archive is read again");
        assert_eq!(answers(&index), answers(&first));
        assert_eq!(std::fs::read(&file).expect("kept anew"), sealed);
        let (_, kept, read) = read_again(&root, &file);
        assert!(
            matches!(kept, KeptState::Current) && read == 0,
            "not kept anew: {kept:?}"
        );
    }

    // A file that is not an index at all.
    std::fs::write(&file, b"not an index").expect("written");
    let (_, kept, read) = read_again(&root, &file);
    assert!(
        matches!(kept, KeptState::Refused(KeptError::NotAnIndex)),
        "{kept:?}"
    );
    assert_eq!(read, 3);
}

/// What an index says of every archetype, lowest name first.
fn archetypes(index: &WorldIndex) -> Vec<or_world_gta5::world_index::Archetype> {
    let mut all: Vec<_> = index.archetypes().copied().collect();
    all.sort_by_key(|archetype| archetype.name);
    all
}

/// A mount of archives that hold no file: what a kept index is matched against, and nothing else.
struct Bare {
    identity: &'static str,
    archives: Vec<Archive>,
    listed: std::cell::RefCell<Vec<usize>>,
}

impl Bare {
    fn new(identity: &'static str, archives: &[Archive]) -> Self {
        Self {
            identity,
            archives: archives.to_vec(),
            listed: Vec::new().into(),
        }
    }

    /// The index of this mount from `kept`, the state it found `kept` in, and the archives it read.
    fn built_from(&self, kept: Option<&WorldIndex>) -> (WorldIndex, KeptState, Vec<usize>) {
        let kept = kept.map(|index| {
            let sealed = index.seal().expect("seals");
            Kept::unseal(&sealed).expect("unseals")
        });
        self.listed.borrow_mut().clear();
        let (index, report) = WorldIndex::build(self, kept);
        let listed = self.listed.borrow().clone();
        assert_eq!(report.read.len(), listed.len());
        assert_eq!(report.archives, self.archives.len());
        (index, report.kept, listed)
    }
}

impl WorldSource for Bare {
    fn identity(&self) -> String {
        self.identity.to_string()
    }

    fn archives(&self) -> Vec<Archive> {
        self.archives.clone()
    }

    fn entries(&self, archive: usize, _visit: &mut dyn FnMut(&or_title::vfs::EntryFacts)) {
        self.listed.borrow_mut().push(archive);
    }

    fn open(&self, _archive: usize, _logical: &str) -> Option<Vec<u8>> {
        None
    }

    fn open_head(&self, _archive: usize, _logical: &str, _limit: usize) -> Option<Vec<u8>> {
        None
    }
}

fn archive(device: &str, container: &str, size: u64, modified: u64) -> Archive {
    Archive {
        device: device.to_string(),
        container: container.to_string(),
        stamp: Some(Stamp { size, modified }),
    }
}

/// A content list may name one pack twice, and the mount then lists its archive twice.
#[test]
fn an_archive_the_mount_lists_twice_is_kept_twice_and_a_second_build_reads_neither() {
    let archives = [
        archive("common", "common.rpf", 100, 7),
        archive("dlc_twice", "dlcpacks/twice/dlc.rpf", 300, 9),
        archive("dlc_twice", "dlcpacks/twice/dlc.rpf", 300, 9),
        archive("platform", "x64a.rpf", 200, 8),
    ];
    let bare = Bare::new("install", &archives);
    let (first, kept, read) = bare.built_from(None);
    assert!(matches!(kept, KeptState::Absent), "{kept:?}");
    assert_eq!(read, [0, 1, 2, 3]);
    let (second, kept, read) = bare.built_from(Some(&first));
    assert_eq!(read, [0usize; 0], "an archive that stands was read again");
    assert!(matches!(kept, KeptState::Current), "{kept:?}");
    assert_eq!(second.archives().count(), archives.len());
    assert_eq!(second.key(), first.key());

    // One of the two changed: the other is still taken from the kept index.
    let mut changed = archives.clone();
    changed[2] = archive("dlc_twice", "dlcpacks/twice/dlc.rpf", 301, 9);
    let (_, kept, read) = Bare::new("install", &changed).built_from(Some(&first));
    assert_eq!(read, [2]);
    assert!(matches!(kept, KeptState::Changed), "{kept:?}");
}

#[test]
fn an_archive_of_another_size_or_one_that_left_is_not_answered_from_the_kept_file() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let (first, ..) = read_again(&root, &file);
    assert!(first.map(hash("m_south")).is_some());

    // `x64b.rpf` written again without `m_south`, longer, and with the time it had: only its size
    // says so. An archive is whole blocks, so it takes a file of some blocks to lengthen one.
    let x64b = root.join("x64b.rpf");
    let (stood, size) = (
        modified(&x64b),
        std::fs::metadata(&x64b).expect("there").len(),
    );
    let mut changed = archives();
    let (_, files) = changed
        .iter_mut()
        .find(|(n, _)| *n == "x64b.rpf")
        .expect("x64b");
    files.retain(|(path, _)| *path != "levels/pack.rpf/m_south.ymap");
    files.push(("levels/filler.dat", What::Raw(vec![0x5A; 1 << 14])));
    write(&root, "x64b.rpf", files);
    set_modified(&x64b, stood);
    assert_eq!(modified(&x64b), stood);
    assert_ne!(std::fs::metadata(&x64b).expect("there").len(), size);
    let (second, kept, read) = read_again(&root, &file);
    assert!(matches!(kept, KeptState::Changed), "{kept:?}");
    assert_eq!(read, 1, "the archive of another size is read again");
    assert!(second.map(hash("m_south")).is_none());

    // The archive leaves the install: nothing is read, what it held is gone, the copy it
    // shadowed is the one loaded, and the file is kept anew for the mount as it stands.
    std::fs::remove_file(&x64b).expect("removed");
    set_modified(&file, SystemTime::now() - Duration::from_secs(3600));
    let before = modified(&file);
    let (third, kept, read) = read_again(&root, &file);
    assert!(matches!(kept, KeptState::Changed), "{kept:?}");
    assert_eq!(read, 0);
    assert_eq!(third.type_files().len(), 1);
    assert!(third.archetype(hash("prop_c")).is_none());
    let north = third.map(hash("m_north")).expect("in x64a.rpf too");
    assert_eq!(north.logical, "platform:/levels/m_north.ymap");
    assert_eq!(north.content_flags, 2);
    assert_eq!(third.shadowed(), 0);
    assert_ne!(modified(&file), before, "the index is kept anew");
    let (_, kept, read) = read_again(&root, &file);
    assert!(
        matches!(kept, KeptState::Current) && read == 0,
        "not kept anew: {kept:?}"
    );
}

/// The kept file `sealed` with `change` made to what it seals, sealed again.
fn resealed(sealed: &[u8], change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut plain = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::ZlibDecoder::new(&sealed[20..]),
        &mut plain,
    )
    .expect("inflates");
    change(&mut plain);
    let mut out = sealed[..12].to_vec();
    out.extend((plain.len() as u64).to_le_bytes());
    let mut stream = flate2::write::ZlibEncoder::new(&mut out, flate2::Compression::fast());
    std::io::Write::write_all(&mut stream, &plain).expect("deflates");
    stream.finish().expect("deflates");
    out
}

#[test]
fn a_kept_file_that_states_what_no_index_holds_is_refused() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let (first, ..) = read_again(&root, &file);
    let sealed = std::fs::read(&file).expect("kept");
    assert_eq!(
        Kept::unseal(&resealed(&sealed, |_| ())).expect("sealed again as it was"),
        Kept::unseal(&sealed).expect("whole")
    );

    let malformed = |sealed: &[u8], why: &str| {
        let refused = Kept::unseal(sealed).expect_err(why);
        assert!(
            matches!(refused, KeptError::Malformed(_)),
            "{why}: {refused}"
        );
        assert!(refused.to_string().contains(why), "{refused}");
    };
    malformed(
        &resealed(&sealed, |plain| plain.push(0)),
        "bytes after its last archive",
    );

    // Whether the first archive has a stamp is the byte after its two names, which follow the
    // key, the install's path and the number of archives.
    let identity = root.to_string_lossy().into_owned();
    let stamped = 8 + (4 + identity.len()) + 4 + (4 + "common".len()) + (4 + "common.rpf".len());
    let neither = resealed(&sealed, |plain| {
        assert_eq!(plain[stamped], 1, "the first archive has a stamp");
        assert_eq!(&plain[stamped - "common.rpf".len()..stamped], b"common.rpf");
        plain[stamped] = 2;
    });
    malformed(&neither, "a flag that is neither 0 nor 1");

    let not_text = resealed(&sealed, |plain| plain[stamped - 1] = 0xFF);
    malformed(&not_text, "a name that is not text");

    // A list said to be longer than the bytes left is cut short, whatever it says.
    let endless = resealed(&sealed, |plain| {
        let count = 8 + 4 + identity.len();
        assert_eq!(plain[count..count + 4], 3u32.to_le_bytes());
        plain[count..count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    });
    let refused = Kept::unseal(&endless).expect_err("more archives than bytes");
    assert!(matches!(refused, KeptError::Damaged), "{refused}");

    for refused in [&neither, &endless] {
        std::fs::write(&file, refused).expect("written");
        let (index, kept, read) = read_again(&root, &file);
        assert!(matches!(kept, KeptState::Refused(_)), "{kept:?}");
        assert_eq!(read, 3);
        assert_eq!(answers(&index), answers(&first));
        assert_eq!(std::fs::read(&file).expect("kept anew"), sealed);
    }
}

/// ⚠ A mount holds each archive's table as it was when the mount was made. Stamped by the file as
/// it is when the index asks, what a mount read of the archive before would be kept as the
/// archive that replaced it, and no later start would read that one.
#[test]
fn an_archive_written_after_its_mount_was_made_is_not_kept_as_what_that_mount_read() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let before = mount(&root);

    // `x64b.rpf` is written again without `m_south`, ten seconds on, under the mount made before.
    let mut changed = archives();
    let (_, files) = changed
        .iter_mut()
        .find(|(n, _)| *n == "x64b.rpf")
        .expect("x64b");
    files.retain(|(path, _)| *path != "levels/pack.rpf/m_south.ymap");
    write_later(&root, "x64b.rpf", files);

    // What it reads of the archive through the table of the one before is whatever lies there.
    let (_, report) = refresh(&MountedWorld::new(&before, &root), &file);
    assert_eq!(report.read.len(), 3);
    assert!(report.not_kept.is_none(), "{:?}", report.not_kept);

    // A mount made now reads the archive as it is, whatever the mount before it kept.
    let (index, kept, read) = read_again(&root, &file);
    assert!(matches!(kept, KeptState::Changed), "{kept:?}");
    assert_eq!(read, 1, "the archive written since is read again");
    assert!(
        index.map(hash("m_south")).is_none(),
        "what the mount before read of the archive answered for it"
    );
    let (_, kept, read) = read_again(&root, &file);
    assert!(
        matches!(kept, KeptState::Current) && read == 0,
        "not kept anew: {kept:?}"
    );
}

/// ⚠ A level of DLC keeps the walk of a root out of the folders of the packs it leaves out, and the
/// file that holds the root is the same file at every level: kept by its stamp, what one level
/// walked of it would answer for a mount at another.
#[test]
fn a_root_a_level_keeps_folders_out_of_is_read_at_every_build_and_never_kept_for_another_level() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let (whole, ..) = read_again(&root, &file);
    assert!(whole.map(hash("m_south")).is_some());

    // The same install as a level leaves it: `levels/` of `x64b.rpf` is out of the walk.
    let mut game = mount(&root);
    let cut = (game.roots.iter_mut())
        .find(|root| root.container == "x64b.rpf")
        .expect("x64b");
    cut.left_out.push("levels/".to_string());
    for _ in 0..2 {
        let (at_level, report) = refresh(&MountedWorld::new(&game, &root), &file);
        assert_eq!(report.read, ["x64b.rpf"], "nothing says the archive stands");
        assert!(
            at_level.map(hash("m_south")).is_none(),
            "what the whole mount walked answered at the level"
        );
        assert!(
            at_level.map(hash("m_north")).is_some(),
            "a folder the level keeps was left out with the one it does not"
        );
    }

    // The whole mount again, over the file the level left.
    let (again, _, read) = read_again(&root, &file);
    assert_eq!(read, 1, "what the level walked was kept as the archive");
    assert_eq!(answers(&again), answers(&whole));
}

/// The names of what the folder that holds `file` holds.
fn beside(file: &Path) -> Vec<String> {
    let folder = std::fs::read_dir(file.parent().expect("a folder")).expect("listed");
    let mut names: Vec<String> = folder
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_index_is_kept_as_one_file_and_one_that_cannot_be_kept_leaves_none() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let (_, report) = refresh(&source, &file);
    assert!(report.not_kept.is_none(), "{:?}", report.not_kept);
    assert_eq!(beside(&file), ["world.index"]);

    // A folder stands where the index is to be kept: the index answers, says it was not kept,
    // and leaves no half of itself beside the folder.
    std::fs::remove_file(&file).expect("removed");
    std::fs::create_dir(&file).expect("mkdir");
    std::fs::write(file.join("held"), b"so the folder is not empty").expect("written");
    let (index, report) = refresh(&source, &file);
    assert!(
        matches!(report.kept, KeptState::Refused(KeptError::Io(_))),
        "{:?}",
        report.kept
    );
    assert!(report.not_kept.is_some(), "kept over a folder");
    assert_eq!(index.maps().len(), 4);
    assert_eq!(beside(&file), ["world.index"]);
    assert!(file.is_dir());
}

/// A source whose files do not open: an archive the game holds open, or a key not loaded yet.
struct Shut<'a>(&'a dyn WorldSource);

impl WorldSource for Shut<'_> {
    fn identity(&self) -> String {
        self.0.identity()
    }
    fn archives(&self) -> Vec<Archive> {
        self.0.archives()
    }
    fn entries(&self, archive: usize, visit: &mut dyn FnMut(&or_title::vfs::EntryFacts)) {
        self.0.entries(archive, visit);
    }
    fn open(&self, _: usize, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn open_head(&self, _: usize, _: &str, _: usize) -> Option<Vec<u8>> {
        None
    }
}

/// ⚠ A file that could not be opened once is not a file that does not read: an index kept from such a build is not trusted for that
/// archive, whose size and time say nothing changed.
#[test]
fn a_file_that_did_not_open_is_read_again_by_the_next_build_though_its_archive_stands() {
    let (scratch, root) = install();
    let file = kept_file(&scratch);
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);

    let (shut, _) = refresh(&Shut(&source), &file);
    let unread = |index: &WorldIndex| index.maps().iter().filter(|map| !map.read).count();
    assert!(unread(&shut) > 0 && unread(&shut) == shut.maps().len());
    assert!(shut.maps_at(centre(north())).is_empty());

    // A second start, on a mount whose files open.
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let (second, report) = refresh(&source, &file);
    let afresh = built(&game, &root);
    assert_eq!(unread(&second), unread(&afresh));
    assert_eq!(answers(&second), answers(&afresh));
    assert!(names(second.maps_at(centre(north()))).contains("m_north"));
    assert!(report.opened > 0, "the files were opened again");

    // And once every file opened, the archives are kept as before.
    let game = mount(&root);
    let source = MountedWorld::new(&game, &root);
    let (_, report) = refresh(&source, &file);
    assert!(
        matches!(report.kept, KeptState::Current) && report.opened == 0,
        "{:?}, {} opened",
        report.kept,
        report.opened
    );
}

/// An install whose DLC list names `listed`, with each pack of `packs` on disk under its name, and a title update that patches the
/// pack `beta` from the folder `dlc_patch/beta/`, which holds `patch`.
fn patched_install(
    listed: &[&str],
    packs: &[(&str, Files)],
    patch: &Files,
) -> (tempfile::TempDir, PathBuf) {
    use or_title::{ContentXml, DlcList, ExtraTitleUpdateData, SetupData, TitleUpdateMount};

    let (scratch, root) = install_of(&[]);
    let paths = listed
        .iter()
        .map(|pack| format!("dlcpacks:/{pack}/").into());
    let list = DlcList {
        paths: paths.collect(),
    };
    let list = ("data/dlclist.xml", list.to_xml().into_bytes());
    write_archive(&root, "common.rpf", &[list]);
    for (order, (pack, files)) in packs.iter().enumerate() {
        let setup = SetupData {
            name_hash: pack.to_string(),
            device_name: format!("dlc_{pack}"),
            dat_file: "content.xml".into(),
            order: order as i32,
            ..Default::default()
        };
        let mut held = vec![
            ("setup2.xml", setup.to_xml().into_bytes()),
            ("content.xml", ContentXml::default().to_xml().into_bytes()),
        ];
        held.extend(
            files
                .iter()
                .map(|(path, what)| (*path, bytes_of(path, what))),
        );
        let folder = format!("x64/dlcpacks/{pack}");
        std::fs::create_dir_all(root.join(&folder)).expect("mkdir");
        write_archive(&root, &format!("{folder}/dlc.rpf"), &held);
    }
    // ⚠ In another case than the archive spells the folder, as a table may.
    let table = ExtraTitleUpdateData {
        mounts: vec![TitleUpdateMount {
            device_name: "dlc_beta".into(),
            path: "update:/DLC_Patch/beta/".into(),
        }],
    };
    let patched: Vec<(String, Vec<u8>)> = (patch.iter())
        .map(|(path, what)| (format!("dlc_patch/beta/{path}"), bytes_of(path, what)))
        .collect();
    let mut held = vec![(
        "common/data/ExtraTitleUpdateData.meta",
        table.to_xml().into_bytes(),
    )];
    held.extend(
        patched
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.clone())),
    );
    std::fs::create_dir_all(root.join("update")).expect("mkdir");
    write_archive(&root, "update/update.rpf", &held);
    (scratch, root)
}

/// ⚠ The title update mounts before every pack, so by the order of the archives alone the pack's own copy would be the last, and
/// the mount opens the patch's at the pack's path.
#[test]
fn a_file_the_title_update_patches_is_named_where_the_mount_opens_it() {
    let own = MapSpec {
        content_flags: 1,
        ..MapSpec::around(north())
    };
    let patched = MapSpec {
        content_flags: 2,
        ..MapSpec::around(south())
    };
    let later = MapSpec {
        content_flags: 4,
        ..MapSpec::around(group())
    };
    let unit = cube([-1.0, -1.0, -1.0], 2.0);
    let beta: Files = vec![
        ("levels/m_patched.ymap", What::Map(own.clone())),
        ("levels/m_plain.ymap", What::Map(own.clone())),
        ("levels/m_later.ymap", What::Map(own)),
        (
            "levels/m_types.ytyp",
            What::Types(vec![("prop_a", unit, 10.0)]),
        ),
        ("levels/m_patched_0.ybn", What::Bound(north())),
        (
            "levels/_manifest.ymf",
            What::Groups(vec![("m_patched", vec!["m_patched_0"])]),
        ),
    ];
    let patch: Files = vec![
        ("levels/m_patched.ymap", What::Map(patched.clone())),
        ("levels/m_later.ymap", What::Map(patched.clone())),
        (
            "levels/m_types.ytyp",
            What::Types(vec![("prop_a", unit, 20.0)]),
        ),
        ("levels/m_patched_0.ybn", What::Bound(south())),
        (
            "levels/_manifest.ymf",
            What::Groups(vec![("m_patched", vec!["m_patched_0", "hi@m_patched_0"])]),
        ),
    ];
    let gamma: Files = vec![("levels/m_later.ymap", What::Map(later))];
    let (scratch, root) = patched_install(
        &["beta", "gamma"],
        &[("beta", beta), ("gamma", gamma)],
        &patch,
    );
    let game = mount_all(&root);
    let place = |container: &str| {
        (game.roots.iter()).position(|root| root.container.replace('\\', "/") == container)
    };
    let (update, pack) = (
        place("update/update.rpf"),
        place("x64/dlcpacks/beta/dlc.rpf"),
    );
    assert!(
        update.is_some() && update < pack,
        "the update is mounted before the pack it patches: {update:?} {pack:?}"
    );
    let source = MountedWorld::new(&game, &root);
    let (index, _) = WorldIndex::build(&source, None);

    // The patched map is the patch's copy, by the path it is listed at, with what that copy states.
    let at_the_pack = "dlc_beta:/levels/m_patched.ymap";
    let map = index.map(hash("m_patched")).expect("m_patched");
    assert_eq!(map.logical, "update:/dlc_patch/beta/levels/m_patched.ymap");
    assert_eq!(Some(map.archive), update);
    assert_eq!(map.content_flags, 2);
    assert_eq!(map.streaming, Some(span(patched.streaming)));
    let opened = game.vfs.open(at_the_pack);
    assert!(opened.is_some() && opened == source.open(map.archive, &map.logical));
    assert_ne!(opened, source.open(pack.expect("the pack"), at_the_pack));

    // A file the patch does not hold is the pack's own, and a later pack's copy lies over the patch of an earlier one.
    let plain = index.map(hash("m_plain")).expect("m_plain");
    assert_eq!(plain.logical, "dlc_beta:/levels/m_plain.ymap");
    let later = index.map(hash("m_later")).expect("m_later");
    assert_eq!(later.logical, "dlc_gamma:/levels/m_later.ymap");
    assert_eq!(later.content_flags, 4);

    // A type file, a bound and a manifest follow the same rule.
    let types = index.type_file(hash("m_types")).expect("m_types");
    assert_eq!(types.logical, "update:/dlc_patch/beta/levels/m_types.ytyp");
    assert_eq!(
        index.archetype(hash("prop_a")).map(|a| a.lod_dist),
        Some(20.0)
    );
    assert_eq!(
        index.redefined(),
        0,
        "the pack's own type file was read as a second one"
    );
    let bound = index.bound(hash("m_patched_0")).expect("m_patched_0");
    assert_eq!(
        bound.logical,
        "update:/dlc_patch/beta/levels/m_patched_0.ybn"
    );
    assert_eq!(bound.span, Some(span(south())));
    assert_eq!(
        index.tables().static_bounds_of(hash("m_patched")),
        [hash("m_patched_0"), hash("hi@m_patched_0")]
    );

    // And everything the install suite checks holds of it, the second start from the kept file included.
    let held = held_to_its_mount(&|| mount_all(&root), &root, &kept_file(&scratch));
    assert_eq!((held.maps, held.type_files, held.bounds), (3, 1, 1));
}

/// ⚠ A DLC list can name a pack twice, and the mount then lists its archive twice under one device and one container.
#[test]
fn an_archive_the_mount_lists_twice_is_kept_both_times() {
    let beta: Files = vec![("levels/m_patched.ymap", What::Map(MapSpec::around(north())))];
    let (scratch, root) = patched_install(&["beta", "beta"], &[("beta", beta)], &Vec::new());
    let file = kept_file(&scratch);
    let game = mount_all(&root);
    let twice = (game.roots.iter())
        .filter(|root| root.container.replace('\\', "/") == "x64/dlcpacks/beta/dlc.rpf")
        .count();
    assert_eq!(twice, 2, "the fixture's mount lists the pack once");

    let (first, report) = refresh(&MountedWorld::new(&game, &root), &file);
    assert_eq!(report.read.len(), game.roots.len());
    for _ in 0..2 {
        let game = mount_all(&root);
        let (again, report) = refresh(&MountedWorld::new(&game, &root), &file);
        assert!(
            matches!(report.kept, KeptState::Current),
            "{:?}: read again {:?}",
            report.kept,
            report.read
        );
        assert_eq!(report.opened, 0);
        assert_eq!(answers(&again), answers(&first));
    }
}
