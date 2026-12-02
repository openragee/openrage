//! The neutral world verbs over the fake title, which names no game: each answers through the
//! contract alone, and a verb whose capability the world lacks is refused with what it lacks.

use or_world::contract::{
    GameId, Keys, MapReader, ModelReader, Opening, WorldError, WorldIndexer, WorldInstall,
    WorldLook, WorldSpec, WorldTitle,
};
use or_world::fake::{FakeTitle, NEAR_EYE, NIGHT_EYE, WEATHER};
use or_world::model::Moment;

use super::*;

fn opened(config: &Path) -> Opened {
    open(&FakeTitle::new(), &FakeTitle::spec(), Keys::None, config).expect("the fake world opens")
}

fn at(hour: f32) -> Moment {
    Moment {
        hour,
        weather: WEATHER,
    }
}

/// The lines of `lines` that begin, past their indent, with `word`.
fn starting<'a>(lines: &'a [String], word: &str) -> Vec<&'a str> {
    let lines = lines.iter().map(|line| line.trim_start());
    lines.filter(|line| line.starts_with(word)).collect()
}

#[test]
fn the_ground_and_a_search_are_answered_where_the_world_states_them() {
    let config = tempfile::tempdir().expect("a scratch folder");
    let opened = opened(config.path());
    let ground = ground_lines(&opened, 3.0, 4.0, Some(5.0)).expect("the fake states its ground");
    assert_eq!(
        ground,
        ["Ground under (3, 4): 0 (the surface faces 0, 0, 1)"]
    );
    let found = find_lines(&opened, "YAR", None, 10, false).expect("the fake states a find");
    assert_eq!(
        found,
        [
            "Find `YAR`",
            "  Map: 1",
            "    map      yard  0x0000fa05  yard  look at (5000, 0, 0) from 600 m"
        ]
    );
    let by_number = find_lines(&opened, "0xFA05", None, 10, false).expect("a name as a number");
    assert_eq!(by_number[1..], found[1..]);
    assert_eq!(
        find_lines(&opened, "no such map", None, 10, false),
        Ok(vec![
            "Find `no such map`".to_string(),
            "  nothing answers".to_string()
        ])
    );
    // A place as a script writes one is a place, and what has its shape and is none is refused.
    let place = find_lines(&opened, "vector3(1, 2, 3)", None, 10, false).expect("a place");
    assert_eq!(
        place[1..],
        [
            "  Place: 1",
            "    place    (1, 2, 3)  look at (1, 2, 3) from 30 m"
        ]
    );
    assert!(find_lines(&opened, "vector3(1e39, 0, 0)", None, 10, false).is_err());
    // A model with how often it is placed, and with `--placements` each placement nearest first, cut at the count asked.
    let model = find_lines(&opened, "cub", Some(NIGHT_EYE), 2, true).expect("a model");
    assert_eq!(
        model,
        [
            "Find `cub`",
            "  Model: 1",
            "    model    cube  0x00000001  placed 4  look at (0, 5000, 0) from 6 m",
            "  Placed object: 2, 2 left out",
            "    placed   cube  0x00000001  night  address `night:0`  look at (0, 5000, 0) from 6 m",
            "    placed   cube  0x00000001  held  address `held:0`  look at (0, 10000, 0) from 6 m"
        ]
    );
}
/// A world that states no capability, over the fake's.
struct Bare(Arc<dyn WorldInstall>);

impl WorldInstall for Bare {
    fn caps(&self) -> or_world::caps::WorldCaps {
        or_world::caps::WorldCaps::none()
    }
    fn policy(&self) -> or_world::policy::StreamPolicy {
        self.0.policy()
    }
    fn extras(&self) -> or_world::slots::Extras {
        self.0.extras()
    }
    fn inputs(&self) -> or_world::kept::Inputs {
        self.0.inputs()
    }
    fn indexer(&self) -> &dyn WorldIndexer {
        self.0.indexer()
    }
    fn maps(&self) -> &dyn MapReader {
        self.0.maps()
    }
    fn models(&self) -> &dyn ModelReader {
        self.0.models()
    }
    fn look(&self) -> &dyn WorldLook {
        self.0.look()
    }
}

struct BareTitle(FakeTitle);

impl WorldTitle for BareTitle {
    fn id(&self) -> &'static str {
        "bare"
    }
    fn games(&self) -> &'static [GameId] {
        self.0.games()
    }
    fn options(&self) -> Vec<or_world::slots::OptionKind> {
        Vec::new()
    }
    fn open(
        &self,
        world: &WorldSpec,
        with: &Opening<'_>,
    ) -> Result<Arc<dyn WorldInstall>, WorldError> {
        Ok(Arc::new(Bare(self.0.open(world, with)?)))
    }
}

#[test]
fn a_verb_whose_capability_the_world_lacks_is_refused_with_what_it_lacks() {
    let config = tempfile::tempdir().expect("a scratch folder");
    let title = BareTitle(FakeTitle::new());
    let opened = open(&title, &FakeTitle::spec(), Keys::None, config.path()).expect("it opens");
    assert_eq!(
        ground_lines(&opened, 0.0, 0.0, None),
        Err("this world states no height of the ground".to_string())
    );
    assert_eq!(
        find_lines(&opened, "yard", None, 10, false),
        Err("this world states no find of what is typed".to_string())
    );
    let said = index_lines(&title, &FakeTitle::spec(), &opened);
    assert!(
        said.contains(&"  it states: no capability".to_string()),
        "{said:?}"
    );
    // What needs no capability is answered all the same.
    assert_eq!(
        starting(&select_lines(&opened, NEAR_EYE, &at(12.0)), "instance").len(),
        2
    );
}

#[test]
fn the_layers_a_world_states_are_said_within_a_radius_as_lines_and_as_json() {
    use or_world::fake::LAYERS_AT;
    let config = tempfile::tempdir().expect("a scratch folder");
    let opened = opened(config.path());
    let lines = layers_lines(&opened, LAYERS_AT, None, Some("posts"), false)
        .expect("the fake states layers");
    assert_eq!(lines[0], "Layers about (5000, 0, 0):");
    // Three of the yard's four posts are within the layer's own 20 m, the nearest first.
    assert_eq!(
        lines[1],
        "  posts within 20 m: 3 item(s), 0 left out past the nearest 3, 0 of no sound shape"
    );
    assert_eq!(
        lines[2],
        "    3.0 m  point at (5003.00, 0.00, 0.00)  sign  posts@posts/yard#1"
    );
    assert_eq!(
        lines.last().map(String::as_str),
        Some("Files opened: 1, held from before: 0, not read: 0")
    );
    // A radius of 50 m holds the fourth, which the layer's count of three leaves out.
    let wide =
        layers_lines(&opened, LAYERS_AT, Some(50.0), Some("posts"), false).expect("an answer");
    assert_eq!(
        wide[1],
        "  posts within 50 m: 3 item(s), 1 left out past the nearest 3, 0 of no sound shape"
    );
    assert_eq!(
        wide.last().map(String::as_str),
        Some("Files opened: 0, held from before: 1, not read: 0")
    );
    // Every layer where none is named, in the title's order, and the same as one JSON value.
    let every = layers_lines(&opened, LAYERS_AT, None, None, false).expect("an answer");
    let heads: Vec<&String> = (every.iter())
        .filter(|line| line.starts_with("  posts within") || line.starts_with("  zones within"))
        .collect();
    assert_eq!(heads.len(), 2);
    assert!(heads[0].starts_with("  posts") && heads[1].starts_with("  zones"));
    let json =
        layers_lines(&opened, LAYERS_AT, None, Some("zones,posts"), true).expect("an answer");
    let value: serde_json::Value = serde_json::from_str(&json[0]).expect("one JSON value");
    assert_eq!(value["layers"][0]["layer"], "zones");
    assert_eq!(
        value["layers"][1]["items"].as_array().map(Vec::len),
        Some(3)
    );
    assert_eq!(
        value["layers"][1]["items"][0]["address"],
        "posts@posts/yard#1"
    );
    assert_eq!(value["layers"][1]["items"][0]["shape"], "point");
    assert_eq!(value["layers"][0]["items"][0]["shape"], "box");

    let odd = layers_lines(&opened, LAYERS_AT, None, Some("posts,walls"), false);
    assert_eq!(
        odd,
        Err("`walls` is no layer of this world: it states posts, zones".to_string())
    );
    assert!(layers_lines(&opened, LAYERS_AT, Some(-1.0), None, false).is_err());
    // A world that lists layers and answers none says so.
    let (title, other) = (
        BareTitle(FakeTitle::new()),
        tempfile::tempdir().expect("a folder"),
    );
    let bare = open(&title, &FakeTitle::spec(), Keys::None, other.path()).expect("it opens");
    assert_eq!(
        layers_lines(&bare, LAYERS_AT, None, None, false),
        Err("the world states no layers".to_string())
    );
}

#[test]
fn where_the_layers_are_asked_is_read_before_a_world_is_opened_and_a_wrong_one_is_refused() {
    let args = |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
    // A folder no title opens a world of: what is wrong of the place is said first, since a world takes minutes to open.
    let dir = tempfile::tempdir().expect("a scratch folder");
    std::fs::write(dir.path().join("RDR2.exe"), []).expect("a file");
    let install = dir.path().to_string_lossy().into_owned();
    let layers = |rest: &[&str]| {
        let mut words = vec![install.as_str()];
        words.extend(rest);
        said("layers", &args(&words))
    };
    assert_eq!(layers(&[]), Err("`--at <x,y,z>` says where".to_string()));
    assert_eq!(
        layers(&["--at", "1,2"]),
        Err("`--at` is three numbers, x,y,z, not `1,2`".to_string())
    );
    assert_eq!(
        layers(&["--at", "1,2,north"]),
        Err("`--at` is a place, x,y,z, not `1,2,north`".to_string())
    );
    assert_eq!(
        layers(&["--at", "1,2,3", "--radius", "far"]),
        Err("`--radius` is a number of metres, not `far`".to_string())
    );
    for radius in ["-1", "inf", "NaN"] {
        assert_eq!(
            layers(&["--at", "1,2,3", "--radius", radius]),
            Err("`--radius` is a number of metres, not below nought".to_string()),
            "{radius}"
        );
    }
    // A place below nought and one apart by spaces are places, and the install is asked for next.
    for place in ["-1850,-1230.5,3", "1 2 3"] {
        assert_eq!(
            layers(&["--at", place, "--radius", "40", "--json"]),
            Err("no title of this build opens a world of that install".to_string()),
            "{place}"
        );
    }
    assert_eq!(
        layers_asked(&args(&["--at", "-1,2.5,3"])),
        Ok((Vec3::new(-1.0, 2.5, 3.0), None))
    );
}
