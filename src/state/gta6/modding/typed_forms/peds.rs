//! The ped definition description: one entry of a ped definitions list.
// The members named here are the ones the schema names as GTA V's shipped ped definitions do;
// every other member shows under Other by its schema name.

use super::{Description, Group};

pub(super) static DESCRIPTIONS: &[Description] = &[Description {
    title: tr_key!("Ped definition"),
    structure: or_io::literal_string_hash(b"CPedModelInfo__InitData"),
    groups: &[
        Group {
            heading: tr_key!("Identity"),
            members: &[("Name", tr_key!("Name"))],
        },
        Group {
            heading: tr_key!("Animation"),
            members: &[
                ("CreatureMetadataName", tr_key!("Creature metadata")),
                ("FullBodyDamageClipSet", tr_key!("Full-body damage clips")),
                ("AdditiveDamageClipSet", tr_key!("Additive damage clips")),
                ("DefaultVisemeClipSet", tr_key!("Viseme clips")),
                ("SidestepClipSet", tr_key!("Sidestep clips")),
                ("FacialClipsetGroupName", tr_key!("Facial clip group")),
                ("GetupSetHash", tr_key!("Get-up set")),
                ("MotionTaskDataSetName", tr_key!("Motion task data")),
            ],
        },
        Group {
            heading: tr_key!("Body"),
            members: &[
                ("PedCapsuleName", tr_key!("Capsule")),
                ("PedLayoutName", tr_key!("Layout")),
                ("PedComponentSetName", tr_key!("Component set")),
                ("PedIKSettingsName", tr_key!("IK settings")),
                ("SuperlodType", tr_key!("Super-LOD type")),
            ],
        },
        Group {
            heading: tr_key!("Behaviour"),
            members: &[
                ("TaskDataName", tr_key!("Task data")),
                ("RelationshipGroup", tr_key!("Relationship group")),
                ("NavCapabilitiesName", tr_key!("Navigation")),
                ("PerceptionInfo", tr_key!("Perception")),
                ("Personality", tr_key!("Personality")),
                ("DefaultBrawlingStyle", tr_key!("Brawling style")),
                ("DefaultUnarmedWeapon", tr_key!("Unarmed weapon")),
                (
                    "KilledPerceptionRangeModifer",
                    tr_key!("Perception range when killed"),
                ),
                (
                    "MinActivationImpulse",
                    tr_key!("Smallest activation impulse"),
                ),
                ("AmbulanceShouldRespondTo", tr_key!("Ambulances respond")),
                ("DefaultSpawningPreference", tr_key!("Spawning preference")),
            ],
        },
        Group {
            heading: tr_key!("Sound and effects"),
            members: &[
                ("PedVoiceGroup", tr_key!("Voice group")),
                ("AnimalAudioObject", tr_key!("Animal audio")),
                ("VfxInfoName", tr_key!("Effects")),
            ],
        },
        Group {
            heading: tr_key!("Appearance"),
            members: &[("Sexiness", tr_key!("Sexiness"))],
        },
    ],
}];
