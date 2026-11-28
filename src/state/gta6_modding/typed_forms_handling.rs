//! The vehicle handling descriptions: the parts a handling entry holds, each its own structure.
// A part's structure is named by its hash, the only name the schema gives it. The members named
// here are the ones the schema names as GTA V's shipped handling files do; every other member
// shows under Other by its schema name.

use super::{Description, Group};

pub(super) static DESCRIPTIONS: &[Description] = &[
    Description {
        title: tr_key!("Vehicle driving"),
        structure: 0xEDF4_8412,
        groups: &[
            Group {
                heading: tr_key!("Steering"),
                members: &[("fSteeringLock", tr_key!("Steering lock"))],
            },
            Group {
                heading: tr_key!("Drive"),
                members: &[("fDriveBiasFront", tr_key!("Front drive bias"))],
            },
            Group {
                heading: tr_key!("Brakes"),
                members: &[
                    ("fBrakeForce", tr_key!("Brake force")),
                    ("fHandBrakeForce", tr_key!("Handbrake force")),
                ],
            },
            Group {
                heading: tr_key!("Traction"),
                members: &[(
                    "fLowSpeedTractionLossMult",
                    tr_key!("Low-speed traction loss"),
                )],
            },
        ],
    },
    Description {
        title: tr_key!("Vehicle body"),
        structure: 0xB4E0_F8B0,
        groups: &[Group {
            heading: tr_key!("Mass and drag"),
            members: &[
                ("fMass", tr_key!("Mass")),
                ("fInitialDragCoeff", tr_key!("Drag coefficient")),
            ],
        }],
    },
    Description {
        title: tr_key!("Vehicle damage"),
        structure: 0x7475_B8EA,
        groups: &[Group {
            heading: tr_key!("Damage taken"),
            members: &[
                ("fCollisionDamageMult", tr_key!("From collisions")),
                ("fWeaponDamageMult", tr_key!("From weapons")),
                ("fDeformationDamageMult", tr_key!("Deformation")),
                ("fEngineDamageMult", tr_key!("To the engine")),
                (
                    "fWeaponDamageScaledToVehHealthMult",
                    tr_key!("From weapons, scaled to health"),
                ),
            ],
        }],
    },
    Description {
        title: tr_key!("Bike handling"),
        structure: 0x53C1_E998,
        groups: &[
            Group {
                heading: tr_key!("Lean"),
                members: &[
                    ("fLeanFwdForceMult", tr_key!("Forward lean force")),
                    ("fLeanBakForceMult", tr_key!("Backward lean force")),
                    ("fMaxBankAngle", tr_key!("Largest bank angle")),
                    ("fFullAnimAngle", tr_key!("Full animation angle")),
                    ("fDesLeanReturnFrac", tr_key!("Lean return rate")),
                    ("fStickLeanMult", tr_key!("Stick lean")),
                ],
            },
            Group {
                heading: tr_key!("Balance"),
                members: &[
                    ("fBrakingStabilityMult", tr_key!("Braking stability")),
                    ("fInAirSteerMult", tr_key!("Steering in the air")),
                    ("fWheelieBalancePoint", tr_key!("Wheelie balance point")),
                    ("fStoppieBalancePoint", tr_key!("Stoppie balance point")),
                    ("fWheelieSteerMult", tr_key!("Wheelie steering")),
                    ("fRearBalanceMult", tr_key!("Rear balance")),
                    ("fFrontBalanceMult", tr_key!("Front balance")),
                ],
            },
            Group {
                heading: tr_key!("Ground"),
                members: &[
                    ("fBikeGroundSideFrictionMult", tr_key!("Side friction")),
                    ("fBikeOnStandLeanAngle", tr_key!("Lean on the stand")),
                    ("fBikeOnStandSteerAngle", tr_key!("Steering on the stand")),
                    ("fJumpForce", tr_key!("Jump force")),
                ],
            },
        ],
    },
    Description {
        title: tr_key!("Diving handling"),
        structure: 0x7514_9623,
        groups: &[
            Group {
                heading: tr_key!("Resistance"),
                members: &[
                    ("vTurnRes", tr_key!("Turn resistance")),
                    ("fMoveResXY", tr_key!("Horizontal resistance")),
                    ("fMoveResZ", tr_key!("Vertical resistance")),
                ],
            },
            Group {
                heading: tr_key!("Attitude"),
                members: &[
                    ("fPitchMult", tr_key!("Pitch")),
                    ("fPitchAngle", tr_key!("Pitch angle")),
                    ("fYawMult", tr_key!("Yaw")),
                    ("fRollMult", tr_key!("Roll")),
                    ("fRollStab", tr_key!("Roll stability")),
                ],
            },
            Group {
                heading: tr_key!("Diving"),
                members: &[("fDiveSpeed", tr_key!("Dive speed"))],
            },
        ],
    },
];
