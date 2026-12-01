//! The two scripts of the World screen's reference, held to each other: the one that draws its
//! shots and dumps, and the one that holds a run's shots and dumps to a reference's.

use std::path::PathBuf;

use super::script::{parse_with, Step};
use super::world::WorldStep;

const DRAWS: &str = include_str!("../../../scripts/shots/gta6_world_reference.shots");
const HOLDS: &str = include_str!("../../../scripts/shots/gta6_world_reference_compare.shots");

/// The steps of `script`, each variable standing for its own name.
fn steps(script: &str) -> Vec<Step> {
    let steps = parse_with(script, &|name| Some(format!("<{name}>"))).expect("the script reads");
    steps.into_iter().map(|(_, _, step)| step).collect()
}

#[test]
fn every_shot_of_the_reference_is_settled_then_converged_then_dumped() {
    let drawn = steps(DRAWS);
    assert!(
        drawn.contains(&Step::Game(
            crate::state::prefs::Game::GtaVI,
            Some(PathBuf::from("<OPENRAGE_GTA6_BUILD>"))
        )),
        "the build's folder is the environment's, never a folder written in the tree"
    );
    let (mut settled, mut converged, mut shots) = (false, false, 0);
    for (at, step) in drawn.iter().enumerate() {
        match step {
            Step::World(WorldStep::Settle(_)) => (settled, converged) = (true, false),
            Step::World(WorldStep::Converge(_)) => converged = settled,
            // A dump reads what the frame before it drew and changes nothing of it.
            Step::World(WorldStep::Dump(_)) => {}
            Step::Shot(name) => {
                assert!(
                    settled && converged,
                    "`shot {name}` comes after a settle and then a converge of what was set before it"
                );
                assert_eq!(
                    drawn.get(at + 1),
                    Some(&Step::World(WorldStep::Dump(format!("{name}.json")))),
                    "`shot {name}` is followed by the dump of the frame it took"
                );
                shots += 1;
            }
            Step::Compare(_) | Step::CompareDump(_) => {
                panic!("the script that draws judges nothing: a reference is a run of it")
            }
            // ⚠ Every other step may move the camera or change what streams or how it is lit: a flight, a group, a size. It undoes the wait before it.
            _ => (settled, converged) = (false, false),
        }
    }
    assert!(shots > 0, "the script takes no shot");
}

#[test]
fn the_script_that_holds_names_every_shot_and_dump_of_the_script_that_draws_and_draws_nothing() {
    let shots: Vec<String> = (steps(DRAWS).into_iter())
        .filter_map(|step| match step {
            Step::Shot(name) => Some(name),
            _ => None,
        })
        .collect();
    let (mut compared, mut dumps) = (Vec::new(), Vec::new());
    for step in steps(HOLDS) {
        match step {
            Step::Compare(compare) => {
                let reference = format!("<OPENRAGE_WORLD_REFERENCE>/{}.png", compare.shot);
                assert_eq!(compare.reference, PathBuf::from(reference));
                // ⚠ The widest bounds pass any frame: a shot held by one of them is not held.
                assert!(
                    compare.tolerance < 255.0 && compare.share < 100.0,
                    "`{}` is held by a bound that passes anything",
                    compare.shot
                );
                compared.push(compare.shot);
            }
            Step::CompareDump(compare) => {
                let reference = format!("<OPENRAGE_WORLD_REFERENCE>/{}", compare.dump);
                assert_eq!(compare.reference, PathBuf::from(reference));
                dumps.push(compare.dump);
            }
            // ⚠ It runs over the folder a run of the first script wrote: a step that drew would write over what it judges.
            other => panic!("the script that holds only compares: {other:?}"),
        }
    }
    assert_eq!(compared, shots, "each shot is compared once, in its order");
    let named: Vec<String> = shots.iter().map(|name| format!("{name}.json")).collect();
    assert_eq!(dumps, named, "each dump is compared once, in its order");
}

const FED: &str = include_str!("../../../scripts/shots/gta5_world.shots");

#[test]
fn the_gta_v_script_takes_its_install_from_the_environment_and_only_steps_a_fed_world_takes() {
    let variable = |name: &str| match name {
        "OPENRAGE_GTA5_EDITION" => Some("enhanced".to_owned()),
        "OPENRAGE_GTA5_INSTALL" => Some("an install".to_owned()),
        _ => None,
    };
    let steps = parse_with(FED, &variable).expect("the script reads");
    let steps: Vec<Step> = steps.into_iter().map(|(_, _, step)| step).collect();
    assert!(steps.contains(&Step::Game(
        crate::state::prefs::Game::GtaVEnhanced,
        Some(PathBuf::from("an install"))
    )));
    let (mut settled, mut shots) = (false, 0);
    for (at, step) in steps.iter().enumerate() {
        match step {
            Step::World(WorldStep::Settle(_)) => settled = true,
            Step::World(WorldStep::Dump(_) | WorldStep::Clean(_)) => {}
            Step::World(WorldStep::Camera(_) | WorldStep::Hour(_)) => settled = false,
            Step::World(other) => panic!("{other:?} is refused by a world drawn through the seam"),
            Step::Shot(name) => {
                assert!(settled, "`shot {name}` comes after a settle of its camera");
                assert_eq!(
                    steps.get(at + 1),
                    Some(&Step::World(WorldStep::Dump(format!("{name}.json"))))
                );
                shots += 1;
            }
            _ => {}
        }
    }
    assert_eq!(shots, 6);
}

const FED_SHADED: &str = include_str!("../../../scripts/shots/gta5_world_shaded.shots");

#[test]
fn the_shaded_gta_v_script_stops_where_the_material_one_does_and_records_each_frame_it_shoots() {
    let variable = |name: &str| match name {
        "OPENRAGE_GTA5_EDITION" => Some("legacy".to_owned()),
        "OPENRAGE_GTA5_INSTALL" => Some("an install".to_owned()),
        _ => None,
    };
    let steps_of = |script: &str| -> Vec<Step> {
        let steps = parse_with(script, &variable).expect("the script reads");
        steps.into_iter().map(|(_, _, step)| step).collect()
    };
    let cameras = |steps: &[Step]| -> Vec<Step> {
        let camera = |step: &&Step| matches!(step, Step::World(WorldStep::Camera(_)));
        steps.iter().filter(camera).cloned().collect()
    };
    let steps = steps_of(FED_SHADED);
    // The same six places as the script of the plain modes, by day and then by night, in the Legacy game, whose programs are the ones translated.
    let places = cameras(&steps_of(FED));
    assert_eq!(cameras(&steps), [places.clone(), places].concat());
    let midnight = Step::World(WorldStep::Hour(0.0));
    let night_falls = steps.iter().position(|step| *step == midnight);
    let night_falls = night_falls.expect("the hour is set to midnight for the second pass");
    assert!(steps.contains(&Step::Game(
        crate::state::prefs::Game::GtaVLegacy,
        Some(PathBuf::from("an install"))
    )));
    // Shaded is chosen once, and every shot after it is of a settled frame, whose passes and draws are recorded and whose counts are dumped.
    let shaded = Step::World(WorldStep::Mode(or_renderer::ShadingMode::Shaded));
    let chosen: Vec<usize> = (steps.iter().enumerate())
        .filter(|(_, step)| **step == shaded)
        .map(|(at, _)| at)
        .collect();
    let [chosen] = chosen[..] else {
        panic!("Shaded is chosen {} times", chosen.len());
    };
    let (mut settled, mut shots) = (false, 0);
    for (at, step) in steps.iter().enumerate().skip(chosen) {
        match step {
            Step::World(WorldStep::Settle(_)) => settled = true,
            Step::World(WorldStep::Camera(_) | WorldStep::Mode(_)) => settled = false,
            Step::Shot(name) => {
                assert!(settled, "`shot {name}` comes after a settle");
                let recorded = Step::FrameRecord(format!("{name}_frame.json"));
                let dumped = Step::World(WorldStep::Dump(format!("{name}.json")));
                assert_eq!(steps.get(at + 1), Some(&recorded));
                assert_eq!(steps.get(at + 2), Some(&dumped));
                // A shot of the night is named for it, and no shot of the day is.
                assert_eq!(name.ends_with("_night"), at > night_falls, "{name}");
                shots += 1;
            }
            _ => {}
        }
    }
    assert_eq!(shots, 12);
}
