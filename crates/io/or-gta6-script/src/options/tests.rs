use super::*;

#[test]
fn a_level_runs_its_own_passes_and_those_below() {
    assert!(Options::at(Level::Lifted).passes.is_empty());

    let structured = Options::at(Level::Structured);
    assert!(structured.on(Pass::Values) && structured.on(Pass::RoleNames));
    // No source construct is rebuilt below `Source`.
    assert!(!structured.on(Pass::Fields) && !structured.on(Pass::Tuples));

    let baseline = Options::baseline();
    assert_eq!(baseline.level, Level::Structured);
    assert_eq!(
        baseline.passes.iter().collect::<Vec<_>>(),
        Pass::BASELINE.to_vec()
    );
    assert!(!baseline.on(Pass::Forward));
}

#[test]
fn the_exact_profile_turns_off_every_likely_reading_and_names_itself() {
    let source = Options::default();
    assert_eq!(source.profile(), Profile::Source);
    assert_eq!(source.profiled(Profile::Source), source);
    let exact = source.profiled(Profile::Exact);
    assert_eq!(exact.profile(), Profile::Exact);
    for pass in [
        Pass::Floats,
        Pass::Tests,
        Pass::HashValues,
        Pass::SlotLikely,
        Pass::WidenedInts,
        Pass::LikelyParams,
        Pass::RoleNames,
        Pass::NativeParams,
        Pass::StatedRoles,
        Pass::AcrossNames,
        Pass::ShapeNames,
        Pass::FilledLocals,
        Pass::FieldRefs,
    ] {
        assert!(
            pass.likely() && source.on(pass) && !exact.on(pass),
            "{pass:?}"
        );
    }
    // Every other pass stays as it was, and the level too.
    let kept = Pass::ALL.into_iter().filter(|pass| !pass.likely());
    assert!(kept.into_iter().all(|pass| exact.on(pass)));
    assert_eq!(exact.level, source.level);
    // One likely reading left on is still the source profile.
    assert_eq!(exact.with(Pass::Tests).profile(), Profile::Source);
    for profile in Profile::ALL {
        assert_eq!(Profile::from_name(profile.name()), Some(profile));
    }
    assert_eq!(Profile::from_name("loose"), None);
}

#[test]
fn every_pass_is_a_place_of_its_own_in_a_set() {
    for (n, pass) in Pass::ALL.into_iter().enumerate() {
        let alone = PassSet::of(&[pass]);
        assert!(Pass::ALL[n + 1..]
            .iter()
            .all(|other| PassSet::of(&[*other]) != alone && PassSet::of(&[pass, *other]) != alone));
        assert!(Options::baseline().with(pass).on(pass), "{pass:?}");
    }
}
