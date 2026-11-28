use std::collections::HashSet;

use or_io::meta::{Field, FieldHint, FieldType, MetaInstance, Value};

use super::*;
use crate::state::{AppState, DocPayload, DocumentKind};

#[test]
fn no_description_names_a_structure_or_a_member_twice() {
    let mut structures = HashSet::new();
    for description in descriptions() {
        let title = description.title;
        assert!(structures.insert(description.structure), "{title} twice");
        assert!(!description.groups.is_empty(), "{title} has no group");
        let mut members = HashSet::new();
        for group in description.groups {
            assert!(!group.members.is_empty(), "{title}: {}", group.heading);
            for (member, label) in group.members {
                assert!(members.insert(*member), "{title} names {member} twice");
                assert!(!label.trim().is_empty(), "{title}: {member}");
            }
        }
    }
    assert!(
        structures.len() >= 4,
        "handling, weapons, peds and population"
    );
}

#[test]
fn a_unit_is_given_only_where_the_member_name_states_it() {
    assert_eq!(
        unit_stated_by("BulletDirectionOffsetInDegrees"),
        Some(Unit::Degrees)
    );
    assert_eq!(unit_stated_by("fDistanceInMetres"), Some(Unit::Metres));
    assert_eq!(unit_stated_by("ReloadTimeMS"), Some(Unit::Milliseconds));
    assert_eq!(unit_stated_by("fMassKg"), Some(Unit::Kilograms));
    assert_eq!(
        unit_stated_by("fTopSpeed_Kph"),
        Some(Unit::KilometresPerHour)
    );
    for none in [
        "fMass",
        "SpinUpTime",
        "SecondaryHandBlackboardString",
        "DegradationInfo",
        "MaxTotalPedsMP",
        "hash_0A1B2C3D",
    ] {
        assert_eq!(unit_stated_by(none), None, "{none}");
    }
}

fn field(ty: FieldType, min: Option<f64>, max: Option<f64>) -> Field {
    Field {
        name: "zq".to_string(),
        ty,
        init: None,
        min,
        max,
        step: None,
        ui_key: false,
        hide_widgets: false,
        description: None,
        hint: FieldHint::None,
    }
}

#[test]
fn a_range_is_the_declared_type_s_unless_the_schema_states_both_ends() {
    assert_eq!(
        range_of(&field(FieldType::U8, None, None)),
        Some((0.0, 255.0))
    );
    assert_eq!(
        range_of(&field(FieldType::S16, None, None)),
        Some((-32768.0, 32767.0))
    );
    assert_eq!(
        range_of(&field(FieldType::U8, Some(1.0), Some(5.0))),
        Some((1.0, 5.0))
    );
    assert_eq!(range_of(&field(FieldType::Float, None, None)), None);
    assert_eq!(range_of(&field(FieldType::Float, Some(0.0), None)), None);
    assert_eq!(range_of(&field(FieldType::S64, None, None)), None);
}

#[test]
fn a_member_or_a_structure_is_matched_by_its_name_or_the_hash_it_spells() {
    let hash = or_io::literal_string_hash(b"MaxTotalPeds");
    assert!(is_member("MaxTotalPeds", "MaxTotalPeds"));
    assert!(is_member(&format!("hash_{hash:08X}"), "MaxTotalPeds"));
    assert!(is_member(&format!("_0x{hash:08x}"), "MaxTotalPeds"));
    assert!(!is_member("MaxTotalPeds_Base", "MaxTotalPeds"));

    let population = description_of("CPopulationConfig").expect("described");
    let spelled = format!("hash_{:08X}", population.structure);
    assert_eq!(
        description_of(&spelled).map(|d| d.title),
        Some(population.title)
    );
    let ped = description_of("CPedModelInfo__InitData").expect("described");
    assert_eq!(
        description_of("CPedModelInfo::InitData").map(|d| d.title),
        Some(ped.title),
        "the friendly spelling names the same structure"
    );
    assert!(description_of("CZqUndescribed").is_none());
    assert!(description_of("").is_none());
}

#[test]
fn members_fall_in_their_groups_a_base_twin_after_its_member_and_the_rest_under_other() {
    let population = description_of("CPopulationConfig").expect("described");
    let spelled = format!(
        "hash_{:08X}",
        or_io::literal_string_hash(b"VehicleUpperLimit")
    );
    let names = [
        "zq_unnamed",
        "MaxTotalPeds_Base",
        spelled.as_str(),
        "MaxTotalPeds",
    ];
    let (groups, other) = grouped(population, &names);
    assert_eq!(other, [0]);
    let headings: Vec<&str> = groups.iter().map(|(heading, _)| *heading).collect();
    assert_eq!(
        headings,
        ["Peds", "Vehicles"],
        "in order, empty groups left out"
    );
    let rows = |at: usize| -> Vec<(usize, bool)> {
        groups[at].1.iter().map(|r| (r.field, r.base)).collect()
    };
    assert_eq!(rows(0), [(3, false), (1, true)]);
    assert_eq!(rows(1), [(2, false)]);
    assert_eq!(groups[0].1[0].label, groups[0].1[1].label);
}

#[test]
fn the_search_box_matches_a_label_or_a_schema_name_in_any_case() {
    assert!(shown("", "Mass", "fMass"));
    assert!(shown(" fmass ", "Weight", "fMass"));
    assert!(shown("WEI", "Weight", "fMass"));
    assert!(!shown("drag", "Mass", "fMass"));
}

fn model(name: Option<&str>, probability: f64) -> MetaInstance {
    let mut model = MetaInstance::new("CAmbientModel");
    if let Some(name) = name {
        model.set("Name", Value::String(name.to_string()));
    }
    model.set("Probability", Value::Float(probability));
    model
}

fn set(name: &str, models: Vec<MetaInstance>) -> MetaInstance {
    let mut set = MetaInstance::new("CAmbientModelSet");
    set.set("Name", Value::String(name.to_string()));
    let models = models.into_iter().map(|m| Value::Struct(Box::new(m)));
    set.set("Models", Value::Array(models.collect()));
    set
}

#[test]
fn a_described_structure_is_found_where_it_sits_and_named_by_what_holds_it() {
    let mut root = MetaInstance::new("CZqSets");
    let first = set(
        "zq_set",
        vec![model(None, 0.25), model(Some("zq_model"), 0.75)],
    );
    root.set(
        "Sets",
        Value::Array(vec![Value::Pointer(Some(Box::new(first)))]),
    );
    // A second field of the same name, as a document read without a schema repeats one.
    let second = Value::Struct(Box::new(set("zq_other", Vec::new())));
    root.fields.push(("Sets".to_string(), second));

    let found = described_in(&root);
    let field = |name: &str| MetaStep::Field(name.to_string());
    let paths: Vec<Vec<MetaStep>> = found.iter().map(|f| f.path.clone()).collect();
    let model_at = |index| {
        vec![
            field("Sets"),
            MetaStep::Index(0),
            field("Models"),
            MetaStep::Index(index),
        ]
    };
    assert_eq!(
        paths,
        [
            vec![field("Sets"), MetaStep::Index(0)],
            model_at(0),
            model_at(1),
            vec![MetaStep::Nth("Sets".to_string(), 1)],
        ]
    );
    let titles: Vec<Option<&str>> = found.iter().map(|f| f.title.as_deref()).collect();
    assert_eq!(
        titles,
        [
            Some("zq_set"),
            Some("zq_set"),
            Some("zq_model"),
            Some("zq_other")
        ]
    );

    let path = found[2].path.clone();
    let second = instance_at_mut(&mut root, &path).expect("the second model");
    assert_eq!(second.get("Probability"), Some(&Value::Float(0.75)));
    second.set("Probability", Value::Float(1.0));
    let again = instance_at_mut(&mut root, &path).expect("the second model");
    assert_eq!(again.get("Probability"), Some(&Value::Float(1.0)));
    let nth = instance_at_mut(&mut root, &found[3].path).expect("the second set");
    assert_eq!(nth.get("Name"), Some(&Value::String("zq_other".into())));
    assert!(instance_at_mut(&mut root, &[field("Sets"), MetaStep::Index(5)]).is_none());
    assert!(instance_at_mut(&mut root, &[field("Absent")]).is_none());
}

const SCHEMA: &str = "every_description_names_only_structures_and_members_the_gta_vi_schema_has";

/// Schema-gated: GTA VI's schema snapshot, read only where the shared store or the named file holds it.
#[test]
fn every_description_names_only_structures_and_members_the_gta_vi_schema_has() {
    let Some(path) = or_title::schema::find_gta6_snapshot(None) else {
        or_test_support::skip_schema(SCHEMA);
        return;
    };
    let library = or_io::meta::load_snapshot(&path).expect("GTA VI's schema snapshot decodes");
    for description in descriptions() {
        let title = description.title;
        let name = (library.structs.keys())
            .find(|name| name_hash(name) == description.structure)
            .unwrap_or_else(|| panic!("{title}: no structure {:08X}", description.structure));
        let resolved = library
            .resolve(name)
            .expect("a structure the library holds resolves");
        for group in description.groups {
            for (member, _) in group.members {
                assert!(
                    resolved.fields.iter().any(|f| is_member(&f.name, member)),
                    "{title} ({name}) has no member {member}"
                );
            }
        }
    }
}

const XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
    "<CPopulationConfig>\n",
    "  <MaxTotalPeds value=\"12\"/>\n",
    "</CPopulationConfig>\n",
);

/// The bytes a save writes after `34` is typed over the `12` of [`XML`], and whether the typed form showed.
fn saved_after_typing(every_field: bool) -> (Vec<u8>, bool) {
    let mut state = AppState::new();
    let doc = state.new_empty_document(DocumentKind::Meta);
    let mut instance = MetaInstance::new("CPopulationConfig");
    instance.set("MaxTotalPeds", Value::Int(12));
    let meta = crate::state::MetaDocument::from_gta_vi_xml(XML.as_bytes().to_vec(), instance, None);
    let opened = state.document_mut(doc).expect("the document");
    opened.payload = DocPayload::Meta(meta);
    opened.kind = DocumentKind::Meta;
    state.set_active_document(doc);

    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(EVERY_FIELD), every_field));
    let mut typed_form = false;
    let mut frame = |state: &mut AppState, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 1000.0),
            )),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| crate::ui::panels::meta_editor::draw(ui, state));
        typed_form |= format!("{:?}", output.shapes).contains("Most peds");
        let update = output.platform_output.accesskit_update;
        (update.into_iter().flat_map(|u| u.nodes))
            .filter(|(_, n)| n.value() == Some("12"))
            .find_map(|(_, n)| n.bounds())
            .map(|b| egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32))
    };
    frame(&mut state, Vec::new());
    let at = frame(&mut state, Vec::new()).expect("the field holding 12");
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&mut state, vec![egui::Event::PointerMoved(at), press(true)]);
    frame(&mut state, vec![press(false)]);
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    frame(
        &mut state,
        vec![key(egui::Key::A, egui::Modifiers::COMMAND)],
    );
    frame(&mut state, vec![egui::Event::Text("34".into())]);
    frame(
        &mut state,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    frame(&mut state, Vec::new());

    let Some(DocPayload::Meta(meta)) = state.document(doc).map(|d| &d.payload) else {
        panic!("a metadata document");
    };
    let mut meta = meta.clone();
    meta.ensure_text_current();
    let saved = crate::state::gta6_meta_save::meta_bytes(&meta, || None).expect("it saves");
    (saved, typed_form)
}

#[test]
fn an_edit_in_the_typed_form_saves_the_bytes_the_same_edit_in_every_field_saves() {
    let _serial = crate::ui::theme::serial();
    let (typed, shown) = saved_after_typing(false);
    assert!(shown, "the typed form was drawn");
    assert_ne!(typed, XML.as_bytes(), "the typed form took the edit");
    assert!(String::from_utf8_lossy(&typed).contains("34"));
    let (generic, shown) = saved_after_typing(true);
    assert!(!shown, "every field was drawn instead of the typed form");
    assert_eq!(typed, generic);
}
