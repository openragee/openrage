use super::super::{archives, read_tables};
use super::*;
use crate::census::cap::{Cap, CapUnit};
use or_io::container::rpf::{NameResolver, GTA6_EXE_ENV, GTA6_SNAPSHOT_ENV};
use or_job::Cancel;

/// Runs the rule `name` alone; its report line.
fn ran(miner: &mut Miner, name: &str) -> String {
    let lines = miner.named_rules(
        Some(rule(name).expect("a rule of that name")),
        &Cancel::new(),
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines[0].clone()
}

/// The speech rule over the build with no name known: the speech containers the conversation
/// bodies' labels name. Install-gated and read-only.
#[test]
fn the_speech_rule_names_the_speech_of_the_build() {
    // Measured on the build, the rule over every string of the conversation bodies named 44 220.
    const FLOOR: usize = 40_000;
    let present = |var: &str| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.exists())
    };
    let (Some(snapshot), Some(build)) =
        (present(GTA6_SNAPSHOT_ENV), present("OPENRAGE_GTA6_BUILD"))
    else {
        or_test_support::skip_install(
            "the speech rule over a GTA VI build",
            format_args!("set {GTA6_SNAPSHOT_ENV} and OPENRAGE_GTA6_BUILD"),
        );
        return;
    };
    let exe = present(GTA6_EXE_ENV);
    let keys =
        crate::gta6::keys::load(Some(snapshot.as_path()), exe.as_deref()).expect("the keys load");
    let paths = archives(&build);
    let mut miner = Miner::new();
    read_tables(&mut miner, &paths, &keys, &NameResolver::new());
    let cancel = Cancel::new();
    let bounds = Bounds::new(Cap::new(0, CapUnit::Count("bodies")).lifted(), &cancel);
    read_said(&mut miner, &paths, &keys, &bounds);
    let line = ran(&mut miner, "speech");
    assert!(
        miner.found64.len() >= FLOOR,
        "{}\n{line}",
        miner.said.line()
    );
    assert!(
        miner.found64.values().all(|name| name.ends_with(AUDIO_EXT)),
        "the rule names speech containers only"
    );
}
