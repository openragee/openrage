//! What a `.ymap` says it contains, derived from what it contains.
//!
//! ⚠ `flags` and `contentFlags` decide whether the streamer looks inside a map
//! at all, so an edit that adds the first interior instance and leaves them
//! alone produces a file the game loads and ignores. A stored bit the contents
//! do not imply is normal — a map group is authored as a set and a member can
//! carry its neighbour's claim — so [`Divergence`] matters in the other
//! direction: a bit the contents imply and the file does not set.

use or_io::meta::typed::CMapData;
use or_io::meta::Value;

use crate::map_data::{self, MapData};

/// Bit positions in `contentFlags`, named for what sets them.
pub mod content {
    pub const HD: u32 = 1 << 0;
    pub const LOD: u32 = 1 << 1;
    pub const SLOD2_PLUS: u32 = 1 << 2;
    pub const INTERIOR: u32 = 1 << 3;
    pub const SLOD: u32 = 1 << 4;
    pub const OCCLUSION: u32 = 1 << 5;
    pub const PHYSICS: u32 = 1 << 6;
    pub const LOD_LIGHTS: u32 = 1 << 7;
    pub const DISTANT_LOD_LIGHTS: u32 = 1 << 8;
    /// Loaded with the area rather than by distance.
    ///
    /// ⚠ An authoring decision that [`ContentFlags::of`] never sets: measured
    /// over a retail Legacy install, every `_critical_` map sets it and no
    /// `_strm_` or `_long_` map does. Recomputing flags must preserve it, so
    /// an overstated bit is reported rather than cleared.
    pub const CRITICAL: u32 = 1 << 9;
    pub const GRASS: u32 = 1 << 10;
}

/// Bit positions in `flags`.
pub mod map {
    /// Set by anything below HD: the streamer treats the map as a LOD layer.
    pub const SCRIPTED_OR_LOD: u32 = 1 << 1;
}

/// The two flag words a map's contents imply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContentFlags {
    pub flags: u32,
    pub content: u32,
}

struct ContentSummary {
    has_physics: bool,
    has_grass: bool,
    has_lod_lights: bool,
    has_distant_lod_lights: bool,
    has_occlusion: bool,
}

impl ContentFlags {
    /// What this map's contents imply.
    pub fn of(map: &MapData<'_>) -> Self {
        Self::from_parts(
            map.entities()
                .map(|entity| (entity.lod_level(), entity.is_interior_instance())),
            ContentSummary {
                has_physics: map.physics_dictionary_count() > 0,
                has_grass: map.grass_batches().next().is_some(),
                has_lod_lights: map.has_lod_lights(),
                has_distant_lod_lights: map.has_distant_lod_lights(),
                has_occlusion: map.box_occluder_count() > 0 || map.occlude_model_count() > 0,
            },
        )
    }

    /// What a typed [`CMapData`]'s contents imply, using the same rules as [`Self::of`].
    pub fn of_typed(map: &CMapData) -> Self {
        Self::from_parts(
            map.entities.iter().map(|entity| {
                let lod = match entity.carried("lodLevel") {
                    Some(Value::Enum { variant, .. }) => Some(variant.as_str()),
                    _ => None,
                };
                (lod, entity.as_mlo_instance().is_some())
            }),
            ContentSummary {
                has_physics: !map.physics_dictionaries.is_empty(),
                has_grass: map_data::grass_batches_of_typed(map).next().is_some(),
                has_lod_lights: !map.lod_lights_soa.is_empty(),
                has_distant_lod_lights: !map.distant_lod_lights_soa.is_empty(),
                has_occlusion: !map.box_occluders.is_empty() || !map.occlude_models.is_empty(),
            },
        )
    }

    fn from_parts<'a>(
        entities: impl Iterator<Item = (Option<&'a str>, bool)>,
        summary: ContentSummary,
    ) -> Self {
        let mut flags = 0u32;
        let mut content = 0u32;

        for (lod_level, is_interior_instance) in entities {
            // ⚠ An entity whose class states no `lodLevel` is read at the enum's zero, which is HD, as a variant with no name is.
            match lod_level.map_or(LodDepth::Hd, lod_depth) {
                LodDepth::Hd => content |= content::HD,
                LodDepth::Lod => {
                    content |= content::LOD;
                    flags |= map::SCRIPTED_OR_LOD;
                }
                LodDepth::Slod1 => {
                    content |= content::SLOD;
                    flags |= map::SCRIPTED_OR_LOD;
                }
                LodDepth::Slod2Plus => {
                    content |= content::SLOD2_PLUS | content::SLOD;
                    flags |= map::SCRIPTED_OR_LOD;
                }
            }
            if is_interior_instance {
                content |= content::INTERIOR;
            }
        }

        if summary.has_physics {
            content |= content::PHYSICS;
        }
        if summary.has_grass {
            content |= content::GRASS;
        }
        if summary.has_lod_lights {
            content |= content::LOD_LIGHTS;
        }
        if summary.has_distant_lod_lights {
            content |= content::DISTANT_LOD_LIGHTS;
            flags |= map::SCRIPTED_OR_LOD;
        }
        if summary.has_occlusion {
            content |= content::OCCLUSION;
        }

        Self { flags, content }
    }
}

/// How a map's stored flags differ from what its contents imply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divergence {
    /// Bits the contents imply that the file does not set.
    ///
    /// ⚠ This is the direction that breaks a map: content the streamer is
    /// not told about is content it does not load.
    pub missing: u32,
    /// Bits the file sets that the contents do not imply.
    pub extra: u32,
}

impl Divergence {
    pub fn of(map: &MapData<'_>) -> Self {
        let implied = ContentFlags::of(map);
        let stored = map.content_flags();
        Self {
            missing: implied.content & !stored,
            extra: stored & !implied.content,
        }
    }

    pub fn is_exact(&self) -> bool {
        self.missing == 0 && self.extra == 0
    }
}

/// Which LOD layer an entity belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LodDepth {
    Hd,
    Lod,
    Slod1,
    Slod2Plus,
}

/// ⚠ Matched on the variant name rather than the number: a `.ymap` carries its
/// own enum table, so the value behind `LODTYPES_DEPTH_HD` is the file's to
/// choose and two files need not agree.
fn lod_depth(variant: &str) -> LodDepth {
    match variant {
        "LODTYPES_DEPTH_LOD" => LodDepth::Lod,
        "LODTYPES_DEPTH_SLOD1" => LodDepth::Slod1,
        "LODTYPES_DEPTH_SLOD2" | "LODTYPES_DEPTH_SLOD3" | "LODTYPES_DEPTH_SLOD4" => {
            LodDepth::Slod2Plus
        }
        _ => LodDepth::Hd,
    }
}
