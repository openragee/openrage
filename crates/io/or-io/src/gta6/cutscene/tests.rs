use super::*;
use crate::meta::instance::HashedString;

const DICTIONARY: u32 = 0xD1C7_0001;
const PED: u32 = 0x0000_0E01;
const CAMERA: u32 = 0x0000_0CA1;
const LAMP: u32 = 0x0000_1A01;
const MODIFIER: u32 = 0x0000_7C01;

fn event(kind: EventKind, start: f32, end: f32) -> SceneEvent {
    SceneEvent {
        class: String::new(),
        kind,
        entity: None,
        start,
        end,
        clip: None,
        rate: 1.0,
        offset: 0.0,
        modifiers: Vec::new(),
        children: Vec::new(),
    }
}

/// A cut from `start` to `end` whose camera clip spans it, with a lamp and a modifier.
fn cut(start: f32, end: f32) -> SceneEvent {
    let mut camera = event(EventKind::PlayCamera, 0.0, end - start);
    camera.entity = Some(CAMERA);
    camera.clip = Some(ClipRef {
        dictionary: DICTIONARY,
        clip: CAMERA,
    });
    let mut lamp = event(EventKind::LightUpdate, 0.0, end - start);
    lamp.entity = Some(LAMP);
    let mut tone = event(EventKind::TimeCycle, 0.0, end - start);
    tone.modifiers = vec![MODIFIER];
    let mut cut = event(EventKind::CameraCut, start, end);
    cut.children = vec![camera, lamp, tone];
    cut
}

/// Section 1: two cuts over 9 s. Section 2: a composite of the ped's clip and one cut, 10 s.
fn two_sections() -> SceneFile {
    let mut walk = event(EventKind::PlayAnim, 0.0, 10.0);
    walk.entity = Some(PED);
    walk.clip = Some(ClipRef {
        dictionary: DICTIONARY,
        clip: PED,
    });
    SceneFile {
        sections: vec![
            (1, Section::Events(vec![cut(0.0, 4.0), cut(4.0, 9.0)])),
            (2, Section::Composite(vec![3, 4])),
            (3, Section::Events(vec![walk])),
            (4, Section::Events(vec![cut(0.0, 10.0)])),
        ],
        playlists: vec![(0x5CE7, vec![1, 2])],
        ..SceneFile::default()
    }
}

#[test]
fn the_shot_on_screen_cuts_hard_at_each_shot_s_start() {
    let laid = lay_out(&two_sections(), 0, &|_| None);
    assert_eq!(laid.duration, 19.0);
    let starts: Vec<f32> = laid.shots.iter().map(|s| s.start).collect();
    assert_eq!(starts, [0.0, 4.0, 9.0]);
    for (t, shot) in [
        (-1.0, 0),
        (0.0, 0),
        (3.99, 0),
        (4.0, 1),
        (8.5, 1),
        (9.0, 2),
        (18.9, 2),
        (25.0, 2),
    ] {
        assert_eq!(laid.shot_at(t), Some(shot), "at {t} s");
    }
    assert_eq!(laid.shots[0].lights, [LAMP]);
    assert_eq!(laid.shots[0].modifiers, [MODIFIER]);
    assert_eq!(laid.shots[2].camera, Some(CAMERA));
    assert_eq!(Cutscene::default().shot_at(1.0), None);
}

#[test]
fn a_cast_clip_plays_on_its_scene_s_clock_and_a_shot_s_clip_from_the_cut() {
    let laid = lay_out(&two_sections(), 0, &|_| None);
    let track = laid.track_at(PED, 12.0).expect("the ped plays a clip");
    assert_eq!((track.play.start, track.play.base), (9.0, 9.0));
    // The ped's clip spans the play list: 3 s into its window is 12 s into the clip.
    assert_eq!(track.play.clip_time(12.0, 19.0), 12.0);
    let camera = laid.shots[2].play.expect("the last shot has a camera clip");
    // The camera's clip spans its shot alone: 3 s into the shot is 3 s into the clip.
    assert_eq!(camera.clip_time(12.0, 10.0), 3.0);
}

#[test]
fn a_reference_section_plays_the_other_scene_s_section_and_one_not_found_is_named() {
    let other = Arc::new(two_sections());
    let master = SceneFile {
        sections: vec![(
            9,
            Section::Reference {
                scene: 0x5CE7,
                section: 2,
            },
        )],
        playlists: vec![(0, vec![9])],
        ..SceneFile::default()
    };
    let found = lay_out(&master, 0, &|hash| {
        (hash == 0x5CE7).then(|| Arc::clone(&other))
    });
    assert_eq!(found.duration, 10.0);
    let track = found
        .track_at(PED, 1.0)
        .expect("the referenced section's clip");
    // Section 2 starts 9 s into the other scene's own play list, which keyed by its name it starts on.
    assert_eq!((track.play.start, track.play.base), (0.0, 9.0));
    let missing = lay_out(&master, 0, &|_| None);
    assert_eq!(
        (missing.duration, missing.unresolved.as_slice()),
        (0.0, &[0x5CE7][..])
    );
}

#[test]
fn a_tree_named_by_hashes_alone_reads_as_one_named_in_words() {
    let hashed = |name: &str| format!("hash_{:08X}", literal_string_hash(name.as_bytes()));
    let mut clip = MetaInstance::new(hashed("ClipData"));
    clip.fields = vec![
        (
            hashed("clipDictionaryName"),
            Value::Hash(HashedString::from_hash(DICTIONARY)),
        ),
        ("clipName".into(), Value::Hash(HashedString::new("Lead"))),
    ];
    let mut target = MetaInstance::new("ref");
    target.fields = vec![("entityId".into(), Value::Hash(HashedString::new("Lead")))];
    let mut play = MetaInstance::new(hashed("fwAnimScenePlayAnimEventData"));
    play.fields = vec![
        (hashed("entity"), Value::Struct(Box::new(target))),
        (hashed("startTime"), Value::Float(1.5)),
        ("endTime".into(), Value::Float(4.0)),
        ("clip".into(), Value::Struct(Box::new(clip))),
    ];
    let mut list = MetaInstance::new("fwAnimSceneEventListData");
    list.fields = vec![(
        "events".into(),
        Value::Array(vec![Value::Pointer(Some(Box::new(play)))]),
    )];
    let mut section = MetaInstance::new("fwAnimSceneSectionData");
    section.fields = vec![("events".into(), Value::Struct(Box::new(list)))];
    let mut ped = MetaInstance::new("fwAnimScenePedData");
    ped.fields = vec![("debugModelName".into(), Value::UInt(0x0123_4567_89AB_CDEF))];
    let mut root = MetaInstance::new("fwAnimSceneData");
    root.fields = vec![
        (
            hashed("entities"),
            Value::Map(vec![(
                Value::Hash(HashedString::new("Lead")),
                Value::Pointer(Some(Box::new(ped))),
            )]),
        ),
        (
            "sections".into(),
            Value::Map(vec![(
                Value::Hash(HashedString::from_hash(7)),
                Value::Pointer(Some(Box::new(section))),
            )]),
        ),
    ];
    let scene = SceneFile::of(&root);
    let lead = string_hash(b"Lead");
    let cast = scene.entity(lead).expect("the ped is read");
    assert_eq!(
        (cast.kind, cast.model, cast.label.as_str()),
        (EntityKind::Ped, Some(0x0123_4567_89AB_CDEF), "Lead")
    );
    let Some(Section::Events(events)) = scene.section(7) else {
        panic!("section 7 is a list of events");
    };
    assert_eq!(events[0].kind, EventKind::PlayAnim);
    assert_eq!(
        (events[0].start, events[0].end, events[0].entity),
        (1.5, 4.0, Some(lead))
    );
    assert_eq!(
        events[0].clip,
        Some(ClipRef {
            dictionary: DICTIONARY,
            clip: lead
        })
    );
}
