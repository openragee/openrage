//! The neutral world verbs over the fake title, which names no game: each answers through the
//! contract alone, and a verb whose capability the world lacks is refused with what it lacks.

use or_world::contract::{
    GameId, Keys, MapReader, ModelReader, Opening, WorldError, WorldIndexer, WorldInstall,
    WorldLook, WorldSpec, WorldTitle,
};
use or_world::fake::{
    FakeTitle, FAR_EYE, HELD_EYE, INTERIOR_NODES, LIST_INSTANCES, NEAR_EYE, NIGHT_EYE, NOWHERE,
    WEATHER, YARD_EYE,
};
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
fn the_index_of_any_title_is_built_kept_and_said_with_its_options() {
    let config = tempfile::tempdir().expect("a scratch folder");
    let (title, world) = (FakeTitle::new(), FakeTitle::spec());
    let first = index_lines(&title, &world, &opened(config.path()));
    assert!(first[0].contains("(fake, fake-world)"), "{first:?}");
    assert!(first[1].ends_with("none was kept, so every archive was read"));
    assert_eq!(first[2], "  2 archive(s), 2 read");
    assert_eq!(
        first[3],
        "  5 map(s): 0 that state no box, 1 only a request lets in, 1 by the clock or the weather"
    );
    assert_eq!(starting(&first, "option").len(), title.options().len());
    let second = index_lines(&title, &world, &opened(config.path()));
    assert!(second[1].ends_with("of the world as it stands, so nothing was read"));
    assert_eq!(second[2], "  2 archive(s), 0 read");
    assert_eq!(first[3..], second[3..]);
}

#[test]
fn what_streams_at_a_place_is_said_with_whether_its_gate_lets_it_in() {
    let config = tempfile::tempdir().expect("a scratch folder");
    let opened = opened(config.path());
    let night = at_lines(&opened, NIGHT_EYE, &at(22.0));
    assert_eq!(
        starting(&night, "map"),
        ["map       night  during the hours 0xf0003f, under any weather (in)"]
    );
    let noon = at_lines(&opened, NIGHT_EYE, &at(12.0));
    assert!(noon[1].ends_with("(held back)"), "{noon:?}");
    let held = at_lines(&opened, HELD_EYE, &at(12.0));
    assert_eq!(
        starting(&held, "map"),
        ["map       held  only when asked for (held back)"]
    );
    assert_eq!(at_lines(&opened, NOWHERE, &at(12.0)).len(), 1);
}

#[test]
fn a_view_is_streamed_and_selected_through_the_driver_for_any_title() {
    let config = tempfile::tempdir().expect("a scratch folder");
    let opened = opened(config.path());
    let far = select_lines(&opened, FAR_EYE, &at(12.0));
    assert_eq!(starting(&far, "instance").len(), 1, "{far:?}");
    let near = select_lines(&opened, NEAR_EYE, &at(12.0));
    assert_eq!(starting(&near, "instance").len(), 2, "{near:?}");
    assert_eq!(
        starting(&near, "map"),
        [
            "map       far  the view is within its box",
            "map       near  the view is within its box"
        ]
    );
    let yard = select_lines(&opened, YARD_EYE, &at(12.0));
    assert_eq!(starting(&yard, "interior").len(), 1, "{yard:?}");
    assert_eq!(
        starting(&yard, "instance").len(),
        INTERIOR_NODES + LIST_INSTANCES,
        "{yard:?}"
    );
    let nowhere = select_lines(&opened, NOWHERE, &at(12.0));
    assert!(nowhere[0].contains(": 0 map(s) wanted"), "{nowhere:?}");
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
    let found = find_lines(&opened, "YAR").expect("the fake states placement rows");
    assert_eq!(
        found,
        ["`YAR`: 1 map(s)", "  map       yard  0xfa05  places 2"]
    );
    let by_number = find_lines(&opened, "0xFA05").expect("a name as a number");
    assert_eq!(by_number[1], found[1]);
    assert_eq!(
        find_lines(&opened, "no such map"),
        Ok(vec!["`no such map`: 0 map(s)".to_string()])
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
        find_lines(&opened, "yard"),
        Err("this world states no placement rows".to_string())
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
fn an_option_is_read_as_its_kind_takes_it_and_a_moment_from_its_flags() {
    let args = |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
    let set = |words: &[&str]| -> Vec<String> {
        words.iter().flat_map(|w| args(&["--option", w])).collect()
    };
    // The fake's one option is a toggle.
    let toggle = FakeTitle::new().options();
    assert_eq!(
        options_of(
            &args(&["--option", "1=on", "x", "--option", "1=off"]),
            &toggle
        ),
        Ok(vec![
            (OptionId(1), OptionValue::On(true)),
            (OptionId(1), OptionValue::On(false)),
        ])
    );
    assert_eq!(
        options_of(&set(&["1=7"]), &toggle),
        Err("option 1 is `on` or `off`, not `7`".to_string())
    );
    assert_eq!(
        options_of(&set(&["2=on"]), &toggle),
        Err("the title has no option 2".to_string())
    );
    // GTA V's are a name, which may be all digits or a word a toggle takes, and one of two choices.
    let gta5 = or_worlds::by_id("gta5").expect("GTA V's title");
    let kinds = gta5.title.options();
    let (named, one_of) = (kinds[0].id, kinds[1].id);
    assert!(matches!(kinds[0].choices, Choices::Named));
    let Choices::OneOf(choices) = &kinds[1].choices else {
        panic!("{:?}", kinds[1].choices);
    };
    let (last, label) = *choices.last().expect("a choice");
    for name in ["a pack", "1234", "on"] {
        assert_eq!(
            options_of(&set(&[&format!("{}={name}", named.0)]), &kinds),
            Ok(vec![(named, OptionValue::Named(name.to_string()))])
        );
    }
    for word in [last.to_string(), label.key().to_uppercase()] {
        assert_eq!(
            options_of(&set(&[&format!("{}={word}", one_of.0)]), &kinds),
            Ok(vec![(one_of, OptionValue::Choice(last))])
        );
    }
    assert_eq!(
        options_of(&set(&[&format!("{}=77", one_of.0)]), &kinds),
        Err(format!("option {} has no choice `77`", one_of.0))
    );
    assert!(options_of(&args(&["--option", "level"]), &kinds).is_err());
    assert!(options_of(&args(&["--option"]), &kinds).is_err());
    let moment = moment_of(&args(&["--hour", "22", "--weather", "9"])).expect("a moment");
    assert_eq!((moment.hour, moment.weather), (22.0, 9));
    let hashed = moment_of(&args(&["--weather", "0x1F"])).expect("a weather in sixteens");
    assert_eq!((hashed.hour, hashed.weather), (12.0, 0x1f));
    assert!(moment_of(&args(&["--hour", "24"])).is_err());
    assert!(moment_of(&args(&["--weather", "RAIN"])).is_err());
    assert!(moment_of(&args(&["--weather", "0x"])).is_err());
}

#[test]
fn an_install_no_title_opens_a_world_of_and_a_flag_no_verb_knows_are_refused() {
    let args = |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
    let dir = tempfile::tempdir().expect("a scratch folder");
    let install = dir.path().to_string_lossy().into_owned();
    assert_eq!(
        said("index", &args(&[&install, "--neutral", "--levle", "x"])),
        Err("`--levle` is no flag of this verb".to_string())
    );
    assert_eq!(
        said("index", &args(&[&install, "--neutral", "--keys"])),
        Err("`--keys` takes a value".to_string())
    );
    // A folder detected as a game whose world no title of the registry opens.
    std::fs::write(dir.path().join("RDR2.exe"), []).expect("a file");
    assert_eq!(
        said("index", &args(&[&install, "--neutral"])),
        Err("no title of this build opens a world of that install".to_string())
    );
    assert_eq!(
        said("at", &args(&["--neutral"])).map_err(|e| e.contains("the install's folder")),
        Err(true)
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
