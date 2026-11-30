use super::*;

const SETUP2: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<SSetupData>
  <deviceName>dlc_mpChristmas3</deviceName>
  <datFile>content.xml</datFile>
  <timeStamp>02/10/2022 12:00:00</timeStamp>
  <nameHash>mpchristmas3</nameHash>
  <contentChangeSets />
  <type>EXTRACONTENT_COMPAT_PACK</type>
  <order value="24" />
  <minorOrder value="0" />
  <isLevelPack value="false" />
  <requiredVersion value="0" />
  <subPackCount value="0" />
</SSetupData>"#;

/// ⚠ An empty `<requiredVersion />` states no version, and a writer that
/// reads it as `0` puts a number into a file that did not carry one.
#[test]
fn an_empty_element_is_not_a_zero() {
    let stated = SetupData::parse(SETUP2).unwrap();
    assert_eq!(stated.required_version, Some(0));
    assert!(stated.to_xml().contains("<requiredVersion value=\"0\" />"));

    let empty =
        SetupData::parse(br#"<SSetupData><nameHash>x</nameHash><requiredVersion /></SSetupData>"#)
            .unwrap();
    assert_eq!(empty.required_version, None);
    assert!(empty.to_xml().contains("<requiredVersion />"));

    let absent = SetupData::parse(br#"<SSetupData><nameHash>x</nameHash></SSetupData>"#).unwrap();
    assert_eq!(absent.required_version, None);
}

#[test]
fn mount_order_matches_engine_rules() {
    let tu = SetupData {
        content_type: SetupContentType::TitleUpdate,
        order: 100,
        ..Default::default()
    };
    let compat_a = SetupData {
        content_type: SetupContentType::CompatPack,
        order: 1,
        name_hash: "a".into(),
        ..Default::default()
    };
    let compat_b = SetupData {
        content_type: SetupContentType::CompatPack,
        order: 2,
        name_hash: "b".into(),
        ..Default::default()
    };
    let mut packs = [compat_b.clone(), tu.clone(), compat_a.clone()];
    packs.sort_by(|x, y| x.mount_cmp(y));
    assert_eq!(packs[0].content_type, SetupContentType::TitleUpdate);
    assert_eq!(packs[1].order, 1);
    assert_eq!(packs[2].order, 2);

    let lvl_low = SetupData {
        content_type: SetupContentType::LevelPack,
        is_level_pack: true,
        order: 1,
        ..Default::default()
    };
    let lvl_high = SetupData {
        content_type: SetupContentType::LevelPack,
        is_level_pack: true,
        order: 5,
        ..Default::default()
    };
    let mut lvls = [lvl_low.clone(), lvl_high.clone()];
    lvls.sort_by(|x, y| x.mount_cmp(y));
    assert_eq!(lvls[0].order, 5);
    assert_eq!(lvls[1].order, 1);
}

/// ⚠ The defect this pair holds is **asymmetric**: a writer that escapes and a
/// reader that drops entities let a value survive being written and die being
/// read back. Every expectation here is the variable that was written, never a
/// transcription of what the escape should look like.
#[test]
fn every_escaped_value_comes_back_as_itself() {
    let cases = [
        "Zapp & Roger",
        "a < b",
        "a > b",
        "quote \" and apos '",
        "&",
        "&amp;",
        "<>&\"'",
        "dlc_a&b:/x64/thing.rpf",
    ];

    let mut checked = 0;
    for value in cases {
        let list = DlcList {
            paths: vec![value.into()],
        };
        let back = DlcList::parse(list.to_xml().as_bytes()).unwrap();
        assert_eq!(back.paths, vec![ListItem::from(value)], "dlclist path");

        let setup = SetupData {
            name_hash: value.to_string(),
            device_name: value.to_string(),
            time_stamp: value.to_string(),
            ..Default::default()
        };
        let back = SetupData::parse(setup.to_xml().as_bytes()).unwrap();
        assert_eq!(back.name_hash, value, "setup2 nameHash");
        assert_eq!(back.device_name, value, "setup2 deviceName");

        let content = ContentXml {
            data_files: vec![DataFileEntry {
                filename: value.to_string(),
                file_type: "RPF_FILE".into(),
                ..Default::default()
            }],
            included_xml_files: vec![value.to_string()],
            ..Default::default()
        };
        let back = ContentXml::parse(content.to_xml().as_bytes()).unwrap();
        assert_eq!(back.data_files[0].filename, value, "content filename");
        assert_eq!(back.included_xml_files, vec![value.to_string()], "href");

        checked += 3;
    }

    assert_eq!(
        checked,
        cases.len() * 3,
        "every case must reach all three documents"
    );
    eprintln!("checked {checked} escaped value round trips across three documents");
}

#[test]
fn an_unresolvable_entity_keeps_its_spelling() {
    let parsed = DlcList::parse(
        br#"<SMandatoryPacksData><Paths><Item>a&nbsp;b</Item></Paths></SMandatoryPacksData>"#,
    )
    .unwrap();
    assert_eq!(parsed.paths, vec![ListItem::from("a&nbsp;b")]);
}

#[test]
fn a_generated_pack_enables_every_file_it_registers() {
    let mut spec = DlcPackSpec::new("mymod");
    spec.files.push(PackFile::new("x64/models/a.rpf", "a.rpf"));
    spec.files
        .push(PackFile::new("common/data/b.ityp", "b.ityp"));

    let content = spec.content();
    assert_eq!(content.data_files.len(), 2);
    assert!(
        content.data_files.iter().all(|d| d.disabled),
        "a shipped pack registers every file disabled"
    );

    let enabled = content.files_to_enable();
    assert_eq!(enabled.len(), content.data_files.len());
    for df in &content.data_files {
        assert!(
            enabled.iter().any(|e| e.value == df.filename),
            "{} is registered and never enabled, so the pack would do nothing",
            df.filename
        );
    }

    // The group is what makes the change set run at all.
    let setup = spec.setup();
    let referenced: Vec<&str> = setup
        .content_change_set_groups
        .iter()
        .flat_map(|g| g.content_change_sets.iter())
        .map(|c| c.value.as_str())
        .collect();
    assert!(
        referenced.contains(&content.content_change_sets[0].name.as_str()),
        "the startup group must name the change set: {referenced:?}"
    );
}

#[test]
fn a_generated_pack_writes_its_paths_against_the_device_the_mount_registers() {
    let mut spec = DlcPackSpec::new("mymod");
    spec.files.push(PackFile::new("x64/models/a.rpf", "a.rpf"));

    // minorOrder 0 means the CRC device, which is what `content_device` says.
    assert_eq!(spec.content_device(), "dlc_mymodCRC");
    assert!(spec.content().data_files[0]
        .filename
        .starts_with("dlc_mymodCRC:/"));

    spec.minor_order = 1;
    assert_eq!(spec.content_device(), "dlc_mymod");
    assert!(spec.content().data_files[0]
        .filename
        .starts_with("dlc_mymod:/"));
}

// ⚠ **These cannot say the game loads a pack.** Nothing in this repository can
// run GTA V, so what is checked is that the archive reads back, that the two
// documents inside it parse, and that the pack's own files are where
// `content.xml` says they are. Whether the engine mounts it needs a person
// with the game.

use or_io::container::rpf::{NoOpCryptoProvider, RpfArchive, RpfCryptoProvider, RpfEncryption};
use std::sync::Arc;

fn no_keys() -> Arc<dyn RpfCryptoProvider> {
    Arc::new(NoOpCryptoProvider)
}

/// A folder removed when the first of the pair drops, so hold it as long as the second is used.
fn lane_scratch(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let scratch = tempfile::Builder::new()
        .prefix(&format!("openrage-dlc-pack-tests-{name}-"))
        .tempdir()
        .expect("a scratch directory");
    let dir = scratch.path().to_path_buf();
    (scratch, dir)
}

#[test]
fn a_built_pack_reads_back_as_the_pack_that_was_specified() {
    let (_scratch, dir) = lane_scratch("built");
    let payload = dir.join("models.rpf");
    std::fs::write(&payload, b"not really an archive, but it is a file").unwrap();
    let ityp = dir.join("props.ityp");
    std::fs::write(&ityp, b"nor is this").unwrap();

    let mut spec = DlcPackSpec::new("mymod");
    spec.files
        .push(PackFile::new("x64/levels/gta5/props/models.rpf", &payload));
    spec.files
        .push(PackFile::new("x64/levels/gta5/props/props.ityp", &ityp));

    let out = dir.join("dlc.rpf");
    let docs = build_pack(&spec, &out, RpfEncryption::Open, no_keys()).expect("the pack builds");

    let archive = RpfArchive::open(&out).expect("the archive opens");

    let paths: Vec<String> = archive
        .nodes
        .iter()
        .filter(|n| !n.is_dir())
        .map(|n| n.path().replace('\\', "/").to_ascii_lowercase())
        .collect();

    for want in [
        "setup2.xml",
        "content.xml",
        "x64/levels/gta5/props/models.rpf",
        "x64/levels/gta5/props/props.ityp",
    ] {
        assert!(
            paths.contains(&want.to_string()),
            "{want} missing: {paths:?}"
        );
    }

    let read = |name: &str| {
        archive
            .read(name)
            .unwrap_or_else(|e| panic!("{name} is in the archive and reads: {e}"))
    };

    let setup = SetupData::parse(&read("setup2.xml")).expect("setup2.xml parses");
    assert_eq!(setup, spec.setup());
    assert_eq!(setup.to_xml(), docs.setup2);

    let content = ContentXml::parse(&read("content.xml")).expect("content.xml parses");
    assert_eq!(content, spec.content());

    // ⚠ The registered paths must name files the archive actually holds, with
    // the device prefix stripped. A pack that registers a path it does not
    // ship mounts and then fails one file at a time, at load.
    let device = format!("{}:/", spec.content_device().to_ascii_lowercase());
    let mut checked = 0;
    for df in &content.data_files {
        let lower = df.filename.to_ascii_lowercase();
        let inside = lower
            .strip_prefix(&device)
            .unwrap_or_else(|| panic!("`{}` is not under `{device}`", df.filename));
        assert!(
            paths.contains(&inside.to_string()),
            "`{}` is registered and not shipped",
            df.filename
        );
        checked += 1;
    }
    assert_eq!(
        checked,
        spec.files.len(),
        "every file in the spec must have been checked"
    );

    let payload_bytes = read("x64/levels/gta5/props/models.rpf");
    assert_eq!(payload_bytes, std::fs::read(&payload).unwrap());
}

#[test]
fn a_pack_that_would_not_load_is_refused_before_anything_is_written() {
    let (_scratch, dir) = lane_scratch("refused");
    let out = dir.join("dlc.rpf");

    let spec = DlcPackSpec::new("mymod");
    let err = build_pack(&spec, &out, RpfEncryption::Open, no_keys())
        .expect_err("a pack with no files is refused");
    assert!(
        err.to_string().contains("registers nothing"),
        "the refusal should name its cause: {err}"
    );
    assert!(
        !out.exists(),
        "a refused pack must leave no half-written archive behind"
    );
}

/// ⚠ Without this the suite above proves only that `build_pack` returns `Ok`.
#[test]
fn the_archive_would_notice_a_file_that_was_never_added() {
    let (_scratch, dir) = lane_scratch("negative");
    let payload = dir.join("a.rpf");
    std::fs::write(&payload, b"x").unwrap();

    let mut spec = DlcPackSpec::new("mymod");
    spec.files.push(PackFile::new("x64/a.rpf", &payload));
    let out = dir.join("dlc.rpf");
    build_pack(&spec, &out, RpfEncryption::Open, no_keys()).expect("builds");

    let archive = RpfArchive::open(&out).unwrap();
    let has = |want: &str| {
        archive
            .nodes
            .iter()
            .any(|n| !n.is_dir() && n.path().replace('\\', "/").eq_ignore_ascii_case(want))
    };
    assert!(has("x64/a.rpf"));
    assert!(
        !has("x64/never_added.rpf"),
        "the lookup this suite relies on must be able to say no"
    );
}

/// ⚠ A `dlc.rpf` cut short still mounts, as a pack missing what it registers.
#[test]
fn a_build_told_to_stop_leaves_no_archive_behind() {
    let (_scratch, dir) = lane_scratch("stopped");
    let payload = dir.join("a.rpf");
    std::fs::write(&payload, vec![7u8; 4096]).unwrap();
    let mut spec = DlcPackSpec::new("mymod");
    spec.files.push(PackFile::new("x64/a.rpf", &payload));

    let out = dir.join("stopped").join("dlc.rpf");
    let mut heard = Vec::new();
    let built = build_pack_with(
        &spec,
        &out,
        RpfEncryption::Open,
        no_keys(),
        &mut |written| {
            heard.push(written);
            written < 1024
        },
    );
    assert!(
        built.is_err(),
        "a build told to stop says it did not finish"
    );
    assert!(
        heard.len() > 1 && heard.windows(2).all(|pair| pair[0] <= pair[1]),
        "it is told how far it has got, as it gets there: {heard:?}"
    );
    assert!(
        !out.exists(),
        "a stopped build leaves no half-written archive to mount"
    );

    let (whole, plain) = (dir.join("whole.rpf"), dir.join("plain.rpf"));
    build_pack_with(&spec, &whole, RpfEncryption::Open, no_keys(), &mut |_| true)
        .expect("a build told to go on finishes");
    build_pack(&spec, &plain, RpfEncryption::Open, no_keys()).expect("builds");
    assert!(
        std::fs::read(&whole).unwrap() == std::fs::read(&plain).unwrap(),
        "being told how far it has got changes nothing it writes"
    );
}

#[test]
fn every_reader_refuses_a_document_of_another_kind_by_its_root() {
    let change_set =
        b"<CDataFileMgr__ContentChangeSetDef><id>x</id></CDataFileMgr__ContentChangeSetDef>";
    let content_def = b"<CDataFileMgr__ContentDef><includedSets /></CDataFileMgr__ContentDef>";
    let setup = b"<SSetupData><nameHash>x</nameHash></SSetupData>";
    let refusals = [
        ("dlclist", DlcList::parse(setup).err(), "SSetupData"),
        (
            "setup",
            SetupData::parse(content_def).err(),
            "CDataFileMgr__ContentDef",
        ),
        (
            "content",
            ContentXml::parse(change_set).err(),
            "CDataFileMgr__ContentChangeSetDef",
        ),
        (
            "content",
            ContentXml::parse(content_def).err(),
            "CDataFileMgr__ContentDef",
        ),
        (
            "etud",
            ExtraTitleUpdateData::parse(setup).err(),
            "SSetupData",
        ),
        (
            "change set",
            ContentChangeSetDef::parse(content_def).err(),
            "CDataFileMgr__ContentDef",
        ),
        (
            "content def",
            ContentDef::parse(change_set).err(),
            "CDataFileMgr__ContentChangeSetDef",
        ),
        ("content def", ContentDef::parse(SETUP2).err(), "SSetupData"),
    ];
    for (reader, err, root) in refusals {
        let err = err.unwrap_or_else(|| panic!("the {reader} reader took a `{root}` document"));
        assert!(err.to_string().contains(root), "{reader}: {err}");
    }
    assert!(
        SetupData::parse(b"<?xml version=\"1.0\"?>").is_err(),
        "no root at all"
    );
}

fn a_change_set(id: &str, map: &str) -> ContentChangeSetDef {
    ContentChangeSetDef {
        id: id.into(),
        registration_group: format!("GROUP_{id}"),
        associated_map: map.into(),
        file_list: vec![
            RegisteredFile {
                filename: format!("$(target)/{id}/a & b.rpf"),
                file_type: "RPF_FILE".into(),
                flags: vec!["Persistent".into(), "Locked".into()],
                contents: "CONTENTS_MAP".into(),
            },
            RegisteredFile {
                filename: format!("$(root)/{id}.meta"),
                file_type: "ELEVATOR_FILE".into(),
                ..Default::default()
            },
        ],
        flags: vec!["MapChange".into()],
        changeset_include_flags: vec!["kDefault".into()],
        map_add_at_phase: Some("1".into()),
        map_remove_at_phase: map.is_empty().then(|| "3".into()),
        execution_conditions: (!map.is_empty()).then(|| ExecutionConditions {
            active_changeset_conditions: format!("$level={map}"),
            generic_conditions: "<b>".into(),
        }),
        unread: Vec::new(),
    }
}

#[test]
fn a_gta_vi_change_set_and_content_definition_write_what_they_read_back() {
    for set in [a_change_set("one", "levels/a"), a_change_set("two", "")] {
        let xml = set.to_xml();
        assert_eq!(
            ContentChangeSetDef::parse(xml.as_bytes()).unwrap(),
            set,
            "{xml}"
        );
    }
    let def = ContentDef {
        content_sets: vec![a_change_set("three", "levels/b"), a_change_set("four", "")],
        included_sets: vec![ListItem::from("common:/data/a.meta")],
        included_changesets: vec![
            IncludedChangeset {
                load_path: "$(root)/include/a.meta".into(),
                changeset_include_flags: vec!["kDefault".into(), "kOther".into()],
                platform: "ps5".into(),
                subplatform: "trinity".into(),
            },
            IncludedChangeset {
                load_path: "$(root)/changesets/ccs_b.meta".into(),
                platform: "xbsx".into(),
                ..Default::default()
            },
        ],
        unread: Vec::new(),
    };
    let xml = def.to_xml();
    assert_eq!(ContentDef::parse(xml.as_bytes()).unwrap(), def, "{xml}");
    assert_eq!(
        ContentDef::parse(ContentDef::default().to_xml().as_bytes()).unwrap(),
        ContentDef::default()
    );
}
