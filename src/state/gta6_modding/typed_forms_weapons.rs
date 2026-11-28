//! The weapon descriptions: a weapon's own structure and the parts it holds as structures.
// A structure is named by its hash. The members named here are the ones the schema names as GTA
// V's shipped weapon files do; every other member shows under Other by its schema name.

use super::{Description, Group};

pub(super) static DESCRIPTIONS: &[Description] = &[
    Description {
        title: tr_key!("Weapon"),
        structure: 0x454C_2E3B,
        groups: &[
            Group {
                heading: tr_key!("Identity"),
                members: &[
                    ("Name", tr_key!("Name")),
                    ("Group", tr_key!("Group")),
                    ("Slot", tr_key!("Slot")),
                ],
            },
            Group {
                heading: tr_key!("Firing"),
                members: &[
                    ("FireType", tr_key!("Fire type")),
                    ("Speed", tr_key!("Speed")),
                    ("BatchSpread", tr_key!("Batch spread")),
                    (
                        "BulletDirectionOffsetInDegrees",
                        tr_key!("Bullet direction offset"),
                    ),
                    (
                        "VerticalLaunchAdjustment",
                        tr_key!("Vertical launch adjustment"),
                    ),
                ],
            },
            Group {
                heading: tr_key!("Impact"),
                members: &[
                    ("FragImpulse", tr_key!("Fragment impulse")),
                    (
                        "MeleeRightFistTargetHealthDamageScaler",
                        tr_key!("Right fist damage scale"),
                    ),
                ],
            },
            Group {
                heading: tr_key!("Aiming"),
                members: &[
                    ("TorsoIKAngleLimit", tr_key!("Torso aim limit")),
                    ("VehicleAttackAngle", tr_key!("Vehicle attack angle")),
                    (
                        "AirborneAircraftLockOnMultiplier",
                        tr_key!("Lock-on to aircraft in flight"),
                    ),
                    ("ExpandPedCapsuleRadius", tr_key!("Capsule radius growth")),
                ],
            },
            Group {
                heading: tr_key!("Links"),
                members: &[
                    ("Audio", tr_key!("Audio")),
                    ("AudioCollisionHash", tr_key!("Collision audio")),
                    ("PickupHash", tr_key!("Pickup")),
                    ("VehicleWeaponHash", tr_key!("Vehicle weapon")),
                    ("MovementModeConditionalIdle", tr_key!("Movement idle")),
                ],
            },
            Group {
                heading: tr_key!("Flags"),
                members: &[("WeaponFlags", tr_key!("Weapon flags"))],
            },
        ],
    },
    Description {
        title: tr_key!("Weapon force"),
        structure: 0xDA07_619F,
        groups: &[
            Group {
                heading: tr_key!("Force"),
                members: &[
                    ("Force", tr_key!("Force")),
                    ("ForceHitPed", tr_key!("On peds")),
                    ("ForceHitVehicle", tr_key!("On vehicles")),
                    ("ForceHitFlyingHeli", tr_key!("On helicopters in flight")),
                    ("ProjectileForce", tr_key!("Projectile force")),
                    ("ForceMaxStrengthMult", tr_key!("Strength limit")),
                ],
            },
            Group {
                heading: tr_key!("Falloff"),
                members: &[
                    ("ForceFalloffRangeStart", tr_key!("Falloff start")),
                    ("ForceFalloffRangeEnd", tr_key!("Falloff end")),
                    ("ForceFalloffMin", tr_key!("Falloff floor")),
                ],
            },
        ],
    },
    Description {
        title: tr_key!("Weapon ranges"),
        structure: 0x9638_12C2,
        groups: &[Group {
            heading: tr_key!("Ranges"),
            members: &[
                ("WeaponRange", tr_key!("Weapon range")),
                ("LockOnRange", tr_key!("Lock-on range")),
                ("AiSoundRange", tr_key!("Sound range for AI")),
                ("AiPotentialBlastEventRange", tr_key!("Blast range for AI")),
            ],
        }],
    },
    Description {
        title: tr_key!("Weapon timing"),
        structure: 0xE487_E6DA,
        groups: &[
            Group {
                heading: tr_key!("Spin"),
                members: &[
                    ("SpinUpTime", tr_key!("Spin-up time")),
                    ("SpinTime", tr_key!("Spin time")),
                    ("SpinDownTime", tr_key!("Spin-down time")),
                ],
            },
            Group {
                heading: tr_key!("Shots"),
                members: &[
                    (
                        "TimeLeftBetweenShotsWhereShouldFireIsCached",
                        tr_key!("Cached fire window"),
                    ),
                    ("AlternateWaitTime", tr_key!("Alternate wait")),
                ],
            },
        ],
    },
    Description {
        title: tr_key!("Weapon reload"),
        structure: 0x8E2C_22C9,
        groups: &[Group {
            heading: tr_key!("Reload"),
            members: &[
                ("VehicleReloadTime", tr_key!("In a vehicle")),
                ("AnimReloadRate", tr_key!("Animation rate")),
            ],
        }],
    },
    Description {
        title: tr_key!("Head shots"),
        structure: 0xB705_4779,
        groups: &[Group {
            heading: tr_key!("Distance"),
            members: &[
                ("MinHeadShotDistanceAI", tr_key!("Nearest, by AI")),
                ("MaxHeadShotDistanceAI", tr_key!("Farthest, by AI")),
                (
                    "MinHeadShotDistancePlayer",
                    tr_key!("Nearest, by the player"),
                ),
                (
                    "MaxHeadShotDistancePlayer",
                    tr_key!("Farthest, by the player"),
                ),
            ],
        }],
    },
    Description {
        title: tr_key!("Damage timing"),
        structure: 0xB77D_E861,
        groups: &[Group {
            heading: tr_key!("Damage time"),
            members: &[
                ("DamageTime", tr_key!("On foot")),
                ("DamageTimeInVehicle", tr_key!("In a vehicle")),
                (
                    "DamageTimeInVehicleHeadShot",
                    tr_key!("Head shot in a vehicle"),
                ),
            ],
        }],
    },
];
