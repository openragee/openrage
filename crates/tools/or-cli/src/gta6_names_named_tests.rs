use super::super::fixture::{self, Body};
use super::super::{archives, parse, read_tables, DEFAULT_BODIES, USAGE};
use super::*;
use crate::census_cap::{Cap, CapUnit};
use or_io::container::rpf::{Gta6Entry, NameResolver, GTA6_EXE_ENV, GTA6_SNAPSHOT_ENV};
use or_io::gta6::hash::name_hash32;
use or_job::Cancel;

fn entry(index: u32, path: &str) -> Gta6Entry {
    Gta6Entry {
        index,
        name64: name_hash64(path.as_bytes()),
        name32: Some(name_hash32(path.as_bytes())),
        name: None,
        start: None,
        stored: None,
        real: None,
        class: None,
        cipher: None,
    }
}

/// A miner holding a table of each of `tables`' rows, with the resolver naming `named`.
fn miner(tables: &[&[&str]], named: &[&str]) -> Miner {
    let mut resolver = NameResolver::new();
    for &name in named {
        resolver.insert(name_hash64(name.as_bytes()), name);
    }
    let mut miner = Miner::new();
    for rows in tables {
        let entries: Vec<Gta6Entry> = (rows.iter().zip(0..))
            .map(|(path, at)| entry(at, path))
            .collect();
        miner.place((0, None), &entries);
        miner.add_table(&entries, &resolver);
    }
    miner
}

fn found(miner: &Miner, name: &str) -> bool {
    (miner.found64.get(&name_hash64(name.as_bytes()))).is_some_and(|f| f == name)
}

/// Runs the rule `name` alone; its report line.
fn ran(miner: &mut Miner, name: &str) -> String {
    let lines = miner.named_rules(
        Some(rule(name).expect("a rule of that name")),
        &Cancel::new(),
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines[0].clone()
}

/// A body that states each `(key, label)` as two NUL-terminated names, bytes of no name before
/// each key and zeros after each label.
fn dialogue(stated: &[(&str, &str)]) -> Vec<u8> {
    let mut out = b"PSIN\x01\x02".to_vec();
    for (key, label) in stated {
        out.extend([0xFF, 0x80, 0x00]);
        out.extend(key.as_bytes());
        out.push(0);
        out.extend(label.as_bytes());
        out.extend([0, 0, 0, 0]);
    }
    out
}

#[test]
fn a_line_label_names_its_speech_container_its_conversation_body_and_its_text_table() {
    let rows = [
        "zq_test_line_a.awc",
        "zq_testau",
        "zq_test",
        "zq_other_qlist",
        "zq_test_qlist",
        "zq_never.awc",
    ];
    let mut miner = miner(&[&rows], &["zq_test_qlist"]);
    let named = dialogue(&[("ZQ_TESTAU_AB12", "ZQ_TEST_LINE_A_3")]);
    assert!(miner.said.body(&named, Some("zq_test_qlist")));
    assert!(miner
        .said
        .body(&dialogue(&[("ZQ_OTHERAU_CD34", "ZQ_OTHER_LINE_1")]), None));
    assert!(!miner.said.body(b"nothing said here", None));
    assert_eq!(
        miner.said.list_endings,
        BTreeSet::from(["_qlist".to_string()]),
        "what the named body's name adds to its keys' root"
    );

    let line = ran(&mut miner, "speech");
    assert!(found(&miner, "zq_test_line_a.awc"), "{line}");
    assert!(
        line.starts_with("  rule speech ") && line.contains(" 1 named"),
        "{line}"
    );
    assert!(
        !found(&miner, "zq_other_qlist"),
        "the speech rule names no list"
    );
    ran(&mut miner, "lists");
    assert!(found(&miner, "zq_other_qlist"));
    ran(&mut miner, "text-tables");
    assert!(found(&miner, "zq_testau") && found(&miner, "zq_test"));
    assert!(!found(&miner, "zq_never.awc"));
    assert_eq!(miner.source, Source::Install, "the source is put back");
}

#[test]
fn the_tokens_of_the_labels_name_a_recording_and_a_kit() {
    let kits = ["kq_tok_m_01", "kq_oth_f_02", "kq_lbl_f_00"];
    let mut miner = miner(&[&["zq_msn_cd_02"], &kits], &kits[..2]);
    let said = dialogue(&[
        ("ZQ_MSNAU_AB12", "ZQ_MSN_AB_CD_1"),
        ("ZQ_MSNAU_AB13", "ZQ_LBL_XY_2"),
    ]);
    miner.said.body(&said, None);
    ran(&mut miner, "label-words");
    assert!(found(&miner, "zq_msn_cd_02"));
    ran(&mut miner, "kits");
    assert!(
        found(&miner, kits[2]),
        "a label's token between a kit head and tail"
    );
}

#[test]
fn a_kit_with_a_middle_no_label_states_is_met_by_its_32_bit_name() {
    let kits = [
        "kq_tok_m_01",
        "kq_oth_f_02",
        "kq_x7z_m_03",
        "kq_longer_m_03",
    ];
    let mut miner = miner(&[&kits], &kits[..2]);
    let line = ran(&mut miner, "kits-joaat");
    assert!(found(&miner, kits[2]), "{line}");
    assert!(
        !found(&miner, kits[3]),
        "six characters are past the middle"
    );
}

#[test]
fn the_numbering_of_named_siblings_is_filled_in_a_little_past_its_largest() {
    let rows = [
        "zq/a/blk_01_02",
        "zq/a/blk_03_01",
        "zq/a/blk_02_05",
        "zq/a/blk_09_09",
    ];
    let mut miner = miner(&[&rows], &rows[..2]);
    ran(&mut miner, "numbering");
    assert!(found(&miner, rows[2]));
    assert!(!found(&miner, rows[3]), "9 is past 3 and the slack");
}

#[test]
fn one_token_and_two_tokens_are_swapped_among_named_siblings() {
    let rows = ["zq_a_b_c_d", "zq_e_f_g_h", "zq_a_f_c_d", "zq_a_b_g_h"];
    let mut miner = miner(&[&rows], &rows[..2]);
    ran(&mut miner, "swap");
    assert!(found(&miner, rows[2]));
    assert!(
        !found(&miner, rows[3]),
        "two tokens differ from either sibling"
    );
    ran(&mut miner, "swap2");
    assert!(found(&miner, rows[3]));
}

#[test]
fn a_named_row_takes_the_cell_a_named_swap_shows_by_its_32_bit_name() {
    let rows = [
        "zq_area_mesh[10][20]",
        "zq_place",
        "zq_place_mesh[12][25]",
        "zq_place_mesh[80][1]",
        "zq_place_mesh[85][1]",
    ];
    let mut miner = miner(&[&rows], &rows[..2]);
    let line = ran(&mut miner, "cells");
    assert!(found(&miner, rows[2]), "{line}");
    assert!(
        found(&miner, rows[3]),
        "within the slack of the numbers seen"
    );
    assert!(!found(&miner, rows[4]), "past it");
}

#[test]
fn a_model_another_table_names_joins_the_prefix_a_set_shares() {
    let sets = ["pp_set_alpha_01", "pp_set_beta", "pp_set_gamma_02"];
    let models = ["alpha", "gamma", "delta"];
    let mut miner = miner(&[&sets, &models], &[&sets[..2], &models[..]].concat());
    ran(&mut miner, "prop-sets");
    assert!(found(&miner, sets[2]));
}

#[test]
fn an_audio_text_names_a_container_and_a_row_by_its_cuts() {
    let mut miner = miner(&[&["zq_amb_loop.awc", "zq_amb"]], &[]);
    miner.said.audio.insert("zq_amb_loop_04".to_string());
    ran(&mut miner, "audio-texts");
    assert!(found(&miner, "zq_amb_loop.awc") && found(&miner, "zq_amb"));
}

/// An archive whose table holds conversation bodies past its sample, one of them named, and one
/// of plain bodies only: the first is read whole, the second only as far as its sample.
#[test]
fn a_table_whose_sample_states_dialogue_is_read_whole_and_another_only_sampled() {
    let keys = fixture::keys();
    let dir = tempfile::tempdir().expect("a scratch folder");
    let plain: Vec<String> = (0..20).map(|i| format!("zq/plain/body_{i:02}")).collect();
    let other = || Body::Zlib(dialogue(&[("ZQ_OTHERAU_AB12", "ZQ_OTHER_LINE_1")]));
    let mut first = vec![
        (
            "zq_test_qlist",
            Body::Zlib(dialogue(&[("ZQ_TESTAU_AB12", "ZQ_TEST_LINE_1")])),
        ),
        ("zq_other_qlist", other()),
    ];
    first.extend(plain[..10].iter().map(|p| (p.as_str(), other())));
    let second: Vec<(&str, Body)> = (plain[10..].iter())
        .chain(&plain[..10])
        .map(|p| (p.as_str(), Body::Zlib(fixture::pso("zq"))))
        .collect();
    std::fs::write(dir.path().join("a.rpf"), fixture::archive(&first)).expect("written");
    std::fs::write(dir.path().join("b.rpf"), fixture::archive(&second)).expect("written");
    let mut resolver = NameResolver::new();
    resolver.insert(name_hash64(b"zq_test_qlist"), "zq_test_qlist");
    let paths = archives(dir.path());
    let mut miner = Miner::new();
    assert_eq!(read_tables(&mut miner, &paths, &keys, &resolver), 0);
    let cancel = Cancel::new();
    let bounds = Bounds::new(Cap::new(DEFAULT_BODIES, CapUnit::Count("bodies")), &cancel);
    assert_eq!(read_said(&mut miner, &paths, &keys, &bounds), 0);
    assert_eq!(
        (miner.said.tables, miner.said.bodies),
        (1, 12 + SAMPLE as u64)
    );
    assert_eq!(
        miner.said.list_endings,
        BTreeSet::from(["_qlist".to_string()])
    );
    assert!(miner
        .said
        .line()
        .contains("2 dialogue keys, 2 line labels, 1 list endings"));
    ran(&mut miner, "lists");
    assert!(found(&miner, "zq_other_qlist"));
}

#[test]
fn a_rule_is_asked_for_by_its_name_and_the_usage_names_every_rule() {
    let args = |rest: &[&str]| {
        let all: Vec<String> = (["install", "--out", "o.tsv"].iter().chain(rest))
            .map(|a| a.to_string())
            .collect();
        parse(&all)
    };
    let options = args(&["--rule", "swap2"]).expect("a rule's name parses");
    assert_eq!(options.rule.map(|r| r.name), Some("swap2"));
    assert!(args(&[]).expect("no rule").rule.is_none());
    let refused = args(&["--rule", "nope"]).err().unwrap_or_default();
    assert!(refused.contains("the rules are speech, lists"), "{refused}");
    for rule in RULES {
        assert!(USAGE.contains(rule.name), "{}", rule.name);
    }
}

#[test]
fn a_rule_stops_at_its_candidate_ceiling_and_says_so() {
    let mut tries = Tries::new(&Cancel::new());
    assert!(tries.more() && tries.note().is_empty());
    tries.candidates = RULE_CAP;
    assert!(!tries.more() && !tries.more());
    assert_eq!(tries.candidates, RULE_CAP);
    assert_eq!(tries.note(), "; stopped at its candidate ceiling");

    let cancel = Cancel::new();
    let mut tries = Tries::new(&cancel);
    cancel.set();
    assert!(!tries.alive());
    assert_eq!(tries.note(), "; stopped at Ctrl-C");
}

#[test]
fn the_cuts_and_shapes_the_rules_read() {
    assert_eq!(uncounted("zq_a_12_3"), "zq_a");
    assert_eq!(uncounted("zq_a7"), "zq_a");
    assert_eq!(uncounted("zq_"), "zq_");
    let mut seen = Vec::new();
    prefixes("zq_ab_cd_ef", &mut |p| seen.push(p.to_string()));
    assert_eq!(seen, ["zq_ab_cd_ef", "zq_ab_cd", "zq_ab"]);
    assert_eq!(cell("zq_a_mesh[12][345]"), Some(("zq_a_mesh", 12, 345)));
    assert_eq!(cell("zq_a_mesh[12]"), None);
    assert_eq!(kit("kq_a_b_m_07"), Some(("kq", vec!["a", "b"], "m", 7)));
    assert_eq!(kit("kq_m_07"), None, "a kit has a middle");
    assert_eq!(
        digit_runs("a1b22"),
        Some((vec!["a", "b", ""], vec!["1", "22"]))
    );
    assert_eq!(digit_runs("ab"), None);
    let lasts = ["pp_set_a".to_string(), "pp_set_b".to_string()];
    assert_eq!(shared_prefix(&lasts).as_deref(), Some("pp_set_"));
    assert_eq!(shared_prefix(&lasts[..1]), None, "one row shares nothing");
    assert!(prop_tails(&["w".to_string()]).contains(&"_w_02".to_string()));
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
        crate::gta6_keys::load(Some(snapshot.as_path()), exe.as_deref()).expect("the keys load");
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
