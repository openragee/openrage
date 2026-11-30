use or_io::meta::{MetaInstance, Value};

use super::*;
use crate::state::{AppState, DocPayload, DocumentKind};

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
