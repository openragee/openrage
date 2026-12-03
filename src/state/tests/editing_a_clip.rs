use crate::state::*;

/// The active document's history.
fn history(state: &AppState) -> &EditHistory {
    state.focused_history().expect("a document is active")
}

fn state_with_clip() -> (AppState, DocumentId) {
    let mut state = AppState::new();
    state.documents.clear();
    let id: DocumentId = crate::state::DocumentId(1);
    state.documents.push(Document::new(
        id,
        Some(PathBuf::from("anim.ycd")),
        DocPayload::Resource(or_io::Asset::Clips(Default::default())),
    ));
    state.active_document = Some(id);
    state.preview_scene.set_clip(id, 0x1234);
    (state, id)
}

/// A dictionary of one clip, keyed `key`, that plays no animation over one second.
fn one_clip(key: u32, name: &str) -> or_io::gta5::CrClipDictionary {
    use or_io::gta5::{AtMap, AtMapEntry, AtString, CrClip, CrClipAnimation, CrClipAny, EClipType};
    let clip = CrClipAny::CrClipAnimation(CrClipAnimation {
        base: CrClip {
            r#type: or_io::decl::Open::new(EClipType::Animation),
            name: AtString::new(name),
            ..Default::default()
        },
        end_time: 1.0,
        rate: 1.0,
        ..Default::default()
    });
    or_io::gta5::CrClipDictionary {
        clips: AtMap {
            hash: vec![Some(Box::new(AtMapEntry {
                key,
                data: Some(Box::new(clip)),
                ..Default::default()
            }))],
            ..Default::default()
        },
        ..Default::default()
    }
}

fn edit_at(frame: u16, x: f32) -> (or_anim::EditKey, or_anim::EditValue) {
    (
        or_anim::EditKey {
            bone: 0,
            track: or_anim::EditTrack::Translation,
            frame,
        },
        or_anim::EditValue::Vector(glam::Vec3::new(x, 0.0, 0.0)),
    )
}

#[test]
fn viewing_a_clip_whose_rate_is_past_its_fields_range_edits_nothing() {
    let mut dictionary = one_clip(0x2000, "paused");
    if let Some(or_io::gta5::CrClipAny::CrClipAnimation(clip)) =
        or_anim::clip::clip_mut(&mut dictionary, 0x2000)
    {
        clip.rate = 0.0;
    }
    let mut state = AppState::new();
    state.documents.clear();
    let id: DocumentId = crate::state::DocumentId(1);
    state.documents.push(Document::new(
        id,
        Some(PathBuf::from("anim.ycd")),
        DocPayload::Resource(or_io::Asset::Clips(dictionary)),
    ));
    state.active_document = Some(id);
    state.preview_scene.set_clip(id, 0x2000);
    let before = state.clip_field_snapshot(id, 0x2000).expect("snapshot");
    assert_eq!(
        before.rate, 0.0,
        "precondition: a rate the field's range excludes"
    );

    let ctx = egui::Context::default();
    for _ in 0..2 {
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            crate::ui::panels::preview_settings::draw(ui, &mut state);
        });
    }
    assert_eq!(state.clip_field_snapshot(id, 0x2000), Some(before));
    assert!(!state.document(id).expect("open").dirty);
    assert!(
        !history(&state).can_undo(),
        "drawing recorded an edit to undo"
    );
}

#[test]
fn baking_without_a_skeleton_fails_and_keeps_the_edits() {
    let (mut state, _id) = state_with_clip();
    let (key, value) = edit_at(1, 1.0);
    state.animation.edits.set(key, value);

    assert!(state.bake_anim_edits().is_err());
    assert_eq!(
        state.animation.edits.len(),
        1,
        "edits were lost on a failed bake"
    );
}
