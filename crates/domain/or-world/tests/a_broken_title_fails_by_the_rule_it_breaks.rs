//! The conformance kit refuses a broken title by the name of the rule it breaks: the fake title
//! built with each of its faults breaks one rule and no other, and every rule has its fault.

use or_world::fake::{fixture, FakeTitle, Fault};
use or_world::kit::{self, Rule};

/// The rule the fake title breaks when built with `fault`.
fn breaks(fault: Fault) -> Rule {
    match fault {
        Fault::LinkForgets => Rule::KeptLinks,
        Fault::ParentUnlinked => Rule::ChildNamesParent,
        Fault::ChildrenMiscounted => Rule::ParentUntilChildren,
        Fault::HoursIgnored => Rule::TimedMap,
        Fault::HeldStreams => Rule::HeldMap,
        Fault::InteriorUnread => Rule::Interior,
        Fault::ListLaysOne => Rule::List,
        Fault::WordsShort => Rule::Columns,
        Fault::LightsDropped => Rule::Lit,
        Fault::CapsLie
        | Fault::BaseStated
        | Fault::StoreUnstated
        | Fault::GroundUnstated
        | Fault::WaterUnstated
        | Fault::WaterAskew => Rule::Caps,
        Fault::SessionHidesBody => Rule::ApplyShows,
        Fault::GuardIgnored => Rule::StaleGuard,
        Fault::InverseWrong => Rule::Inverse,
        Fault::SwitchTwice | Fault::WeatherTwice => Rule::Slots,
        Fault::StreamsEverywhere => Rule::Streams,
        Fault::BandOfNought => Rule::Policy,
        Fault::IndexPastVertices
        | Fault::ModelUnread
        | Fault::TextureUnread
        | Fault::ElementPastStride => Rule::Models,
        Fault::HourNoNumber => Rule::Frame,
        Fault::DrawsShort => Rule::Draws,
        Fault::SessionBodyAfresh => Rule::SessionBody,
        Fault::NameShared | Fault::PickUnstated => Rule::Named,
        Fault::OwnBodyHidden
        | Fault::OwnIdARow
        | Fault::OwnBoxUnbounded
        | Fault::OwnUnnamed
        | Fault::OwnNotReadBack
        | Fault::OwnKept => Rule::OwnMap,
        Fault::LayerFurthestFirst
        | Fault::LayerCutUnsaid
        | Fault::LayerReadsAgain
        | Fault::LayerPastRadius
        | Fault::LayerUnstatedAnswered => Rule::Layers,
        Fault::FindUnstated
        | Fault::FindPlaceLost
        | Fault::FindCutUnsaid
        | Fault::FindPastMost
        | Fault::FindFurthestFirst
        | Fault::FindAddressDead
        | Fault::FindCountLies
        | Fault::FindGroupUnstated => Rule::Find,
    }
}

#[test]
fn each_broken_fake_breaks_the_rule_it_was_built_to_break_and_no_other() {
    let mut wrong = Vec::new();
    let scratch = tempfile::tempdir().expect("a scratch folder");
    for fault in Fault::ALL {
        let under = scratch.path().join(format!("{fault:?}"));
        let broken = kit::broken(&fixture(FakeTitle::broken(fault)), &under);
        let rules: Vec<Rule> = broken.iter().map(|(rule, _)| *rule).collect();
        if rules != [breaks(fault)] {
            wrong.push(format!(
                "{fault:?} should break {:?} alone and breaks {broken:#?}",
                breaks(fault)
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_broken_fake_fails_the_test_of_its_rule_and_the_failure_names_the_rule() {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    for fault in Fault::ALL {
        let (rule, under) = (breaks(fault), scratch.path().join(format!("{fault:?}")));
        // What the test the macro writes for the rule runs, over the broken title.
        let held = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            kit::hold(&fixture(FakeTitle::broken(fault)), rule, &under)
        }));
        let said = match held {
            Ok(()) => panic!("{fault:?} passes the test of the rule {rule:?}"),
            Err(panic) => match panic.downcast::<String>() {
                Ok(said) => *said,
                Err(_) => panic!("{fault:?} fails the test of {rule:?} with no words"),
            },
        };
        let names = format!("the title `fake` breaks the rule `{}`: ", rule.name());
        assert!(said.starts_with(&names), "{fault:?} fails with: {said}");
    }
}
