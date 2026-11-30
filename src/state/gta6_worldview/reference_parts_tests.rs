//! The parts of the reference of the GTA VI world, on data written by hand: what differs between
//! two sets of digests, a reference written and read back, what the variables ask, and the script's
//! shots.

use super::*;

#[test]
fn the_reference_script_gives_the_suite_its_cameras_hours_modes_and_weathers() {
    let read = stops(
        "# a comment\nsize 1600 900\ngame gta6 ${BUILD}\nworkspace World\nworld clean on\n\n\
         world hour 9\nworld camera 1 2 3 45 -10 60\nworld settle 30\nworld converge\nshot a\n\
         world dump a.json\nworld modes base story\nworld weather rain\nworld hour 21.5\nshot b",
    )
    .expect("a script");
    let (base, story) = (Mode::Base.bit(), Mode::Story.bit());
    let seen: Vec<_> = (read.iter())
        .map(|stop| (stop.name.as_str(), stop.hour, stop.modes, stop.weather))
        .collect();
    assert_eq!(
        seen,
        [
            ("a", 9.0, base, WeatherState::Clear),
            ("b", 21.5, base | story, WeatherState::Rain)
        ]
    );
    assert_eq!(read[0].pose.position, Vec3::new(1.0, 2.0, 3.0));
    assert!(stops("shot a").is_err(), "a shot before any camera");
    assert!(stops("world modes all").is_err());
    assert!(stops("world weather snow").is_err());
    // ⚠ A step that changes the world and that the digests do not follow is refused, not passed over.
    for unfollowed in [
        "world group 1A2B on",
        "world fly 10 0 0 2",
        "world glide 10 0 0 2",
        "world move 2 perf.json 1 2 3 45 -10",
        "mode wireframe",
        "click 10 10",
    ] {
        let script = format!("world camera 1 2 3 45 -10\n{unfollowed}\nshot a");
        let wrong = stops(&script).expect_err("a step the digests do not follow");
        assert!(wrong.starts_with("line 2:"), "{unfollowed}: {wrong}");
    }

    let script = stops(SCRIPT).expect("the script in the tree");
    let names: BTreeSet<&str> = script.iter().map(|stop| stop.name.as_str()).collect();
    assert_eq!(names.len(), script.len(), "no two shots share a name");
    let hours: BTreeSet<u32> = script.iter().map(|stop| stop.hour as u32).collect();
    assert!(hours.len() >= 3, "noon, dusk and night: {hours:?}");
}
