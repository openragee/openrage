//! The population descriptions: the population limits and the ambient model sets, which group the
//! models a population is drawn from.
// The members named here are the ones the schema names as GTA V's shipped population files do; a
// `_Base` twin shows beside its member, and every other member shows under Other.

use super::{Description, Group};

pub(super) static DESCRIPTIONS: &[Description] = &[
    Description {
        title: tr_key!("Population limits"),
        structure: or_io::literal_string_hash(b"CPopulationConfig"),
        groups: &[
            Group {
                heading: tr_key!("Peds"),
                members: &[
                    ("ScenarioPedsMultiplier", tr_key!("Scenario peds")),
                    ("AmbientPedsMultiplier", tr_key!("Ambient peds")),
                    ("MaxTotalPeds", tr_key!("Most peds")),
                    ("PedMemoryMultiplier", tr_key!("Ped memory")),
                    ("PedsForVehicles", tr_key!("Peds for vehicles")),
                ],
            },
            Group {
                heading: tr_key!("Vehicles"),
                members: &[
                    (
                        "VehicleAmbientDensityMultiplier",
                        tr_key!("Ambient vehicles"),
                    ),
                    ("VehicleParkedDensityMultiplier", tr_key!("Parked vehicles")),
                    (
                        "VehicleLowPrioParkedDensityMultiplier",
                        tr_key!("Low-priority parked vehicles"),
                    ),
                    ("VehicleUpperLimit", tr_key!("Most vehicles")),
                    ("VehicleUpperLimitMP", tr_key!("Most vehicles online")),
                    ("VehicleParkedUpperLimit", tr_key!("Most parked vehicles")),
                    ("VehicleMemoryMultiplier", tr_key!("Vehicle memory")),
                    (
                        "VehicleTimesliceMaxUpdatesPerFrame",
                        tr_key!("Vehicle updates a frame"),
                    ),
                    ("VehicleSpacing", tr_key!("Vehicle spacing")),
                ],
            },
            Group {
                heading: tr_key!("Creation distance"),
                members: &[
                    ("VehicleMaxCreationDistance", tr_key!("On screen")),
                    ("VehicleMaxCreationDistanceOffscreen", tr_key!("Off screen")),
                    (
                        "VehicleCullRangeOnScreenScale",
                        tr_key!("On-screen cull range"),
                    ),
                ],
            },
            Group {
                heading: tr_key!("Keyhole"),
                members: &[
                    (
                        "VehicleKeyholeShapeInnerThickness",
                        tr_key!("Inner thickness"),
                    ),
                    (
                        "VehicleKeyholeShapeOuterThickness",
                        tr_key!("Outer thickness"),
                    ),
                    ("VehicleKeyholeShapeInnerRadius", tr_key!("Inner radius")),
                    ("VehicleKeyholeShapeOuterRadius", tr_key!("Outer radius")),
                    (
                        "VehicleKeyholeSideWallThickness",
                        tr_key!("Side wall thickness"),
                    ),
                ],
            },
            Group {
                heading: tr_key!("Removal"),
                members: &[
                    ("DensityBasedRemovalRateScale", tr_key!("Removal rate")),
                    (
                        "DensityBasedRemovalTargetHeadroom",
                        tr_key!("Removal headroom"),
                    ),
                ],
            },
            Group {
                heading: tr_key!("Roads"),
                members: &[
                    ("PlayersRoadScanDistance", tr_key!("Road scan distance")),
                    (
                        "PlayerRoadDensityInc",
                        tr_key!("Density rise on the player's roads"),
                    ),
                    (
                        "NonPlayerRoadDensityDec",
                        tr_key!("Density fall on other roads"),
                    ),
                ],
            },
            Group {
                heading: tr_key!("Update rate"),
                members: &[
                    ("VehiclePopulationFrameRate", tr_key!("Vehicle rate")),
                    (
                        "VehiclePopulationCyclesPerFrame",
                        tr_key!("Vehicle cycles a frame"),
                    ),
                    (
                        "VehiclePopulationFrameRateMP",
                        tr_key!("Vehicle rate online"),
                    ),
                    (
                        "VehiclePopulationCyclesPerFrameMP",
                        tr_key!("Vehicle cycles a frame online"),
                    ),
                    ("PedPopulationFrameRate", tr_key!("Ped rate")),
                    ("PedPopulationCyclesPerFrame", tr_key!("Ped cycles a frame")),
                    ("PedPopulationFrameRateMP", tr_key!("Ped rate online")),
                    (
                        "PedPopulationCyclesPerFrameMP",
                        tr_key!("Ped cycles a frame online"),
                    ),
                ],
            },
        ],
    },
    Description {
        title: tr_key!("Model set"),
        structure: or_io::literal_string_hash(b"CAmbientModelSet"),
        groups: &[Group {
            heading: tr_key!("Models"),
            members: &[("Name", tr_key!("Name")), ("Models", tr_key!("Models"))],
        }],
    },
    // A ped model set is a structure of its own, with the set's name and models.
    Description {
        title: tr_key!("Model set"),
        structure: or_io::literal_string_hash(b"CAmbientPedModelSet"),
        groups: &[Group {
            heading: tr_key!("Models"),
            members: &[("Name", tr_key!("Name")), ("Models", tr_key!("Models"))],
        }],
    },
    Description {
        title: tr_key!("Model in a set"),
        structure: or_io::literal_string_hash(b"CAmbientModel"),
        groups: &[Group {
            heading: tr_key!("Model"),
            members: &[
                ("Name", tr_key!("Model")),
                ("Probability", tr_key!("Probability")),
                ("Variations", tr_key!("Variations")),
            ],
        }],
    },
];
