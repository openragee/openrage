use or_io::gta6::world_state::{Condition, Config, Rule, RuleSet};

use super::*;

const OPEN: u64 = 0xA1;
const CLOSED: u64 = 0xB2;

/// A selector that opens a door by day, and by night from 22 to 6 closes it and opens the other.
pub(in crate::index) fn door() -> Selector {
    Selector {
        key: 1,
        default: 10,
        configs: vec![
            Config {
                key: 10,
                on: vec![OPEN],
                ..Config::default()
            },
            Config {
                key: 20,
                off: vec![OPEN],
                state2: vec![CLOSED],
                ..Config::default()
            },
        ],
        rule_sets: vec![RuleSet {
            priority: 10,
            rules: vec![Rule {
                config: 20,
                condition: Condition::TimeOfDay { start: 22, end: 6 },
            }],
        }],
    }
}

/// `selector` of the mode bit `mode` in a layer the level loads.
pub(in crate::index) fn at_start(mode: u8, selector: Selector) -> Placed {
    Placed {
        mode,
        layer: (7, 0),
        at_start: true,
        selector,
    }
}

#[test]
fn a_game_shape_archive_that_does_not_open_is_said_and_one_that_opens_is_not() {
    use or_io::gta6::hash::name_hash64;
    use or_title::gta6_mount::table::{Entry, Table};
    use or_title::gta6_mount::Registry;

    let folder = tempfile::tempdir().expect("a scratch folder");
    let every = vec![folder.path().join("common.rpf")];
    let registered = "platform:/levels/gameshapes/town.rpf";
    let pack = super::super::mount::tests::pack("core", &[registered], true);
    let entry = Entry {
        word: name_hash64(b"levels/gameshapes/town"),
        name: None,
        offset: 0x1000,
        stored: 16,
        stated: 16,
        kind: 0,
        ciphered: false,
        chunks: 0,
    };
    let mount = Mount {
        registry: Registry::of(vec![(every[0].clone(), pack)]),
        tables: vec![(0, Table::of_entries(vec![entry]))],
    };
    let opened = || {
        let (found, _, opened) = selectors(&mount, &every, &Cancel::new()).expect("not cancelled");
        assert!(found.is_empty(), "the archive holds no world state");
        opened
    };
    assert!(!opened(), "there is no such file");
    std::fs::write(&every[0], vec![0; 0x2000]).expect("the archive");
    assert!(opened());
}
