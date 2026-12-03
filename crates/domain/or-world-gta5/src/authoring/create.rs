//! A map, an entity, a type file and a base archetype made from nothing: no donor file and no schema snapshot.
//!
//! The records are the typed world family's (`or_io::meta::typed`), built with the members that family types and saved by its
//! own save, which lays a root built here out from the classes `or-io` declares (`or_io::meta::typed::world_types`). What a
//! person does not choose is derived by the code that derives it for a file that arrived: a guid by [`free_guid`], the content
//! flags by [`crate::write::apply_flags_typed`], the extents by [`crate::write::apply_extents_typed`]; an entity has no parent and no child.
//!
//! ⚠ **The file is a PSO, and RBM is refused.** An RBM class carries a `signature` word that nothing in this tree derives
//! ([`CreateError::NoSignature`]), and the game's own world files are RBM, so whether the game loads a world file written as PSO
//! is not known here: nothing in the tree runs the game.
//!
//! ⚠ **Only what the family types is stated.** An entity states no `lodLevel`, `priorityLevel` or extension and an archetype no
//! `assetType`, so each is read at its class's zero. An interior, a timed archetype and an interior instance are not made here.

use glam::{Quat, Vec3};
use or_io::decl::File;
use or_io::meta::instance::HashedString;
use or_io::meta::typed::{
    CBaseArchetypeDef, CBaseArchetypeDefAny, CEntityDef, CEntityDefAny, CMapData, CMapTypes,
};
use or_io::meta::BinaryFormat;

use crate::archetypes::ArchetypeIndex;
use crate::generate::{Authoring, DrawableFacts};
use crate::transform::Placement;
use crate::write::{self, WriteError};

/// Why a world file was not made from nothing.
#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    #[error("the {0} of an entity is not a finite number, and a file stores none that is not")]
    NotANumber(&'static str),
    #[error("a level-of-detail distance of {0} is below zero")]
    NegativeLodDist(f32),
    #[error("a scale of {0} across and {1} up is not above nought, and the box a map streams by is spread from an entity by its scale")]
    ScaleNotAboveNought(f32, f32),
    #[error(
        "a world file made from nothing is not written as RBM: an RBM class carries a signature \
         word that nothing derives, and there is no file to take it from; write it as PSO, or copy \
         a file that holds the class"
    )]
    NoSignature,
    #[error("a world file is written as PSO or RBM, and {0} is neither")]
    NotAWorldContainer(&'static str),
    #[error("the file arrived as {0} and saves as it arrived, so it is not written as {1}")]
    SavesAs(&'static str, &'static str),
    #[error(transparent)]
    Save(#[from] or_io::Error),
    #[error(transparent)]
    Derive(#[from] WriteError),
}

/// What a person chooses of a new entity: what it places, where it stands and how far it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The archetype, by its name or by the hash of one.
    pub archetype: HashedString,
    pub position: Vec3,
    /// The rotation that places it, which the file stores conjugated ([`Placement::Entity`]).
    pub rotation: Quat,
    /// The scale of X and Y together.
    pub scale_xy: f32,
    pub scale_z: f32,
    /// The distance it is drawn to, in world units; zero leaves it to the archetype.
    pub lod_dist: f32,
    pub flags: u32,
}

impl Placed {
    /// `archetype` at `position`, unturned and unscaled, drawn to `lod_dist`, with no flag set.
    pub fn at(archetype: HashedString, position: Vec3, lod_dist: f32) -> Self {
        Self {
            archetype,
            position,
            rotation: Quat::IDENTITY,
            scale_xy: 1.0,
            scale_z: 1.0,
            lod_dist,
            flags: 0,
        }
    }

    /// Refuses a number a file cannot store or a map cannot stream by: one that is not finite, a distance below zero, or a scale that is not above nought.
    pub fn check(&self) -> Result<(), CreateError> {
        for (what, finite) in [
            ("position", self.position.is_finite()),
            ("rotation", self.rotation.is_finite()),
            (
                "scale",
                self.scale_xy.is_finite() && self.scale_z.is_finite(),
            ),
            ("level-of-detail distance", self.lod_dist.is_finite()),
        ] {
            if !finite {
                return Err(CreateError::NotANumber(what));
            }
        }
        if self.lod_dist < 0.0 {
            return Err(CreateError::NegativeLodDist(self.lod_dist));
        }
        if !(self.scale_xy > 0.0 && self.scale_z > 0.0) {
            return Err(CreateError::ScaleNotAboveNought(
                self.scale_xy,
                self.scale_z,
            ));
        }
        Ok(())
    }
}

/// A guid none of `stated` is: one more than the largest, or the smallest above zero that is free when the largest is the last number; none when every number is stated.
pub fn free_guid_among(stated: &std::collections::BTreeSet<u32>) -> Option<u32> {
    match stated.last() {
        None => Some(1),
        Some(&largest) if largest < u32::MAX => Some(largest + 1),
        Some(_) => (1..=u32::MAX).find(|guid| !stated.contains(guid)),
    }
}

/// A guid no entity of `map` states, as [`free_guid_among`] gives one; zero when every number is stated.
pub fn free_guid(map: &CMapData) -> u32 {
    let stated = map.entities.iter().map(|e| e.guid).collect();
    free_guid_among(&stated).unwrap_or(0)
}

/// The record of an entity that is no copy: `placed`, with `guid`, no parent and no child.
pub fn entity(placed: &Placed, guid: u32) -> Result<CEntityDefAny, CreateError> {
    placed.check()?;
    let stored = Placement::Entity.store(placed.rotation);
    let mut entity = CEntityDef::default();
    entity.archetype_name = placed.archetype.clone();
    entity.flags = placed.flags;
    entity.guid = guid;
    entity.position.x = placed.position.x;
    entity.position.y = placed.position.y;
    entity.position.z = placed.position.z;
    entity.rotation.x = stored[0];
    entity.rotation.y = stored[1];
    entity.rotation.z = stored[2];
    entity.rotation.w = stored[3];
    entity.scale_xy = placed.scale_xy;
    entity.scale_z = placed.scale_z;
    entity.parent_index = -1;
    entity.lod_dist = placed.lod_dist;
    Ok(CEntityDefAny::Base(entity))
}

/// Add an entity that is no copy to `map`, with a guid of its own; its index.
pub fn place(map: &mut CMapData, placed: &Placed) -> Result<usize, CreateError> {
    let built = entity(placed, free_guid(map))?;
    map.entities.push(built);
    Ok(map.entities.len() - 1)
}

/// A name as a file stores it, or no name for empty text.
///
/// ⚠ `0xHHHHHHHH` and `hash_HHHHHHHH` are taken as the number and not hashed as text: most names of an install survive only as
/// their hash.
fn named(text: &str) -> HashedString {
    match text.is_empty() {
        true => HashedString::from_hash(0),
        false => HashedString::from_xml_text(text),
    }
}

/// An empty map called `name`.
pub fn map(name: &str) -> CMapData {
    let mut map = CMapData::default();
    map.name = named(name);
    map
}

/// An empty type file called `name`.
pub fn types(name: &str) -> CMapTypes {
    let mut types = CMapTypes::default();
    types.name = named(name);
    types
}

/// A base archetype for `facts`, with what `authoring` states of it: the typed members [`crate::generate::archetype`] sets.
pub fn archetype(facts: &DrawableFacts, authoring: &Authoring) -> CBaseArchetypeDefAny {
    let vec3 = |v: Vec3| or_io::decl::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    };
    let optional = |text: &Option<String>| named(text.as_deref().unwrap_or(""));
    let mut archetype = CBaseArchetypeDef::default();
    archetype.lod_dist = authoring.lod_dist;
    archetype.flags = authoring.flags;
    archetype.special_attribute = authoring.special_attribute;
    archetype.bb_min = vec3(facts.bb_min);
    archetype.bb_max = vec3(facts.bb_max);
    archetype.bs_centre = vec3(facts.bs_centre);
    archetype.bs_radius = facts.bs_radius;
    archetype.hd_texture_dist = authoring.hd_texture_dist;
    archetype.name = named(&facts.name);
    archetype.texture_dictionary = named(
        authoring
            .texture_dictionary
            .as_deref()
            .unwrap_or(&facts.name),
    );
    archetype.clip_dictionary = optional(&authoring.clip_dictionary);
    archetype.drawable_dictionary = optional(&facts.dictionary);
    archetype.physics_dictionary = optional(&authoring.physics_dictionary);
    archetype.asset_name = named(&facts.name);
    CBaseArchetypeDefAny::Base(archetype)
}

/// Refuses a container a world file made from nothing is not written in.
pub fn writable(format: BinaryFormat) -> Result<(), CreateError> {
    match format {
        BinaryFormat::Pso => Ok(()),
        BinaryFormat::Rbm => Err(CreateError::NoSignature),
        BinaryFormat::Rbf => Err(CreateError::NotAWorldContainer(format.label())),
    }
}

/// `saved`, refused when it is not a `format`: a root that arrived saves in the container it arrived in, whatever is asked for.
fn held_to(saved: Vec<u8>, format: BinaryFormat) -> Result<Vec<u8>, CreateError> {
    match or_io::meta::detect_binary_format(&saved) {
        Some(written) if written == format => Ok(saved),
        Some(written) => Err(CreateError::SavesAs(written.label(), format.label())),
        None => Err(CreateError::SavesAs("text", format.label())),
    }
}

/// The file `map` saves as, with the content flags and the extents that what it places implies; `index` gives each archetype's box.
pub fn map_file(
    map: &CMapData,
    index: &ArchetypeIndex,
    format: BinaryFormat,
) -> Result<Vec<u8>, CreateError> {
    writable(format)?;
    let mut map = map.clone();
    write::refuse_if_broken_typed(&map)?;
    write::apply_flags_typed(&mut map)?;
    // ⚠ Refused when `index` lacks an entity's archetype: extents that leave it out are too small, and the game does not stream a
    // map by extents its entities stand outside.
    write::apply_extents_typed(&mut map, index)?;
    held_to(map.to_bytes()?, format)
}

/// The file `types` saves as.
pub fn types_file(types: &CMapTypes, format: BinaryFormat) -> Result<Vec<u8>, CreateError> {
    writable(format)?;
    held_to(types.to_bytes()?, format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_flags::content;
    use crate::generate::AssetKind;
    use crate::map_data::MapData;
    use crate::map_types::MapTypes;
    use or_io::meta::binary::parse_meta_binary_full;
    use or_io::meta::{DecodeGaps, MetaInstance, SchemaLibrary};

    const BENCH: &str = "prop_bench_01a";

    fn tree(bytes: &[u8]) -> MetaInstance {
        let mut diagnostics = DecodeGaps::lenient();
        parse_meta_binary_full(&SchemaLibrary::default(), bytes, &mut diagnostics)
            .expect("the file reads")
            .0
    }

    /// A type file made from nothing that declares the bench with the box `bb_min` to `bb_max`.
    fn types_declaring(bb_min: Vec3, bb_max: Vec3) -> Vec<u8> {
        let mut types = types("hills_types");
        types.archetypes.push(archetype(
            &DrawableFacts {
                name: BENCH.into(),
                kind: AssetKind::Drawable,
                dictionary: None,
                bb_min,
                bb_max,
                bs_centre: Vec3::new(0.0, 0.0, 1.5),
                bs_radius: 2.5,
            },
            &Authoring::default(),
        ));
        types_file(&types, BinaryFormat::Pso).expect("a type file made from nothing saves")
    }

    /// A type file made from nothing that declares the bench, two units wide, four deep and three high.
    fn bench_types() -> Vec<u8> {
        types_declaring(Vec3::new(-1.0, -2.0, 0.0), Vec3::new(1.0, 2.0, 3.0))
    }

    fn index_of(types: &[u8]) -> ArchetypeIndex {
        let tree = tree(types);
        let mut index = ArchetypeIndex::new();
        index.add(MapTypes::new(&tree).expect("a CMapTypes"));
        index
    }

    fn bench_at(position: Vec3) -> Placed {
        Placed {
            flags: 32,
            ..Placed::at(HashedString::new(BENCH), position, 60.0)
        }
    }

    fn vec3(v: or_io::decl::Vec3) -> Vec3 {
        Vec3::new(v.x, v.y, v.z)
    }

    #[test]
    fn a_scale_that_is_not_above_nought_is_refused_before_anything_is_placed() {
        // ⚠ The extents spread an entity's distance by its scale: at nought or below the streaming box came out holding nothing.
        let good = bench_at(Vec3::new(1.0, 2.0, 3.0));
        for (scale_xy, scale_z) in [
            (0.0, 1.0),
            (1.0, 0.0),
            (-1.0, 1.0),
            (1.0, -1.0),
            (-0.0, -0.0),
        ] {
            let placed = Placed {
                scale_xy,
                scale_z,
                ..good.clone()
            };
            let mut made = map("hills");
            let refused = place(&mut made, &placed).expect_err("a scale not above nought");
            assert!(
                matches!(refused, CreateError::ScaleNotAboveNought(xy, z) if xy == scale_xy && z == scale_z),
                "{refused}"
            );
            assert!(made.entities.is_empty(), "nothing was placed");
        }
        let small = Placed {
            scale_xy: 0.25,
            scale_z: 0.5,
            ..good
        };
        place(&mut map("hills"), &small).expect("a scale above nought is placed");
    }

    #[test]
    fn a_map_whose_entity_states_a_scale_of_nought_is_not_saved_with_streaming_extents_that_hold_nothing(
    ) {
        // An entity that arrived with such a scale, which no check of a placement saw.
        let mut made = map("hills");
        place(&mut made, &bench_at(Vec3::ZERO)).expect("placed");
        (made.entities[0].scale_xy, made.entities[0].scale_z) = (0.0, 0.0);
        let refused = map_file(&made, &index_of(&bench_types()), BinaryFormat::Pso)
            .expect_err("streaming extents that hold nothing are not written");
        assert!(
            matches!(refused, CreateError::Derive(WriteError::NoStreamingExtents)),
            "{refused}"
        );

        // A mirrored entity is drawn as far as one that is not: its distance is spread by the size of its scale.
        (made.entities[0].scale_xy, made.entities[0].scale_z) = (-1.0, -1.0);
        let saved =
            map_file(&made, &index_of(&bench_types()), BinaryFormat::Pso).expect("it saves");
        let back = CMapData::from_bytes(&saved).expect("opens");
        let reach = Vec3::splat(60.0);
        let (min, max) = (
            vec3(back.entities_extents_min),
            vec3(back.entities_extents_max),
        );
        assert!(min.abs_diff_eq(Vec3::new(-1.0, -2.0, -3.0), 1e-3), "{min}");
        assert!(max.abs_diff_eq(Vec3::new(1.0, 2.0, 0.0), 1e-3), "{max}");
        let wide_min = vec3(back.streaming_extents_min);
        let wide_max = vec3(back.streaming_extents_max);
        assert!(wide_min.abs_diff_eq(min - reach, 1e-3), "{wide_min}");
        assert!(wide_max.abs_diff_eq(max + reach, 1e-3), "{wide_max}");
    }

    #[test]
    fn rbm_is_refused_with_the_word_nothing_derives_named() {
        let refused = map_file(&map("hills"), &ArchetypeIndex::new(), BinaryFormat::Rbm)
            .expect_err("no signature to write");
        assert!(matches!(refused, CreateError::NoSignature), "{refused}");
        assert!(refused.to_string().contains("signature"), "{refused}");
        assert!(matches!(
            types_file(&types("hills_types"), BinaryFormat::Rbm),
            Err(CreateError::NoSignature)
        ));
        assert!(matches!(
            types_file(&types("hills_types"), BinaryFormat::Rbf),
            Err(CreateError::NotAWorldContainer("RBF"))
        ));
    }

    #[test]
    fn map_file_derives_flags_and_extents_directly_on_typed_map_without_snapshot() {
        let mut made = map("hills");
        made.content_flags = content::CRITICAL;
        place(&mut made, &bench_at(Vec3::new(10.0, 20.0, 30.0))).expect("placed first");
        place(
            &mut made,
            &Placed {
                rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_4),
                scale_xy: 2.0,
                scale_z: 1.5,
                ..bench_at(Vec3::new(-40.0, 50.0, 5.0))
            },
        )
        .expect("placed second");

        let index = index_of(&bench_types());
        let saved = map_file(&made, &index, BinaryFormat::Pso).expect("saves typed directly");
        let back = CMapData::from_bytes(&saved).expect("reopens typed");

        // Additive bit-OR preserves authoring bits (CRITICAL) alongside implied bits (HD).
        assert_eq!(back.content_flags, content::CRITICAL | content::HD);
        assert_eq!(back.flags, 0);

        let raw = tree(&saved);
        let expected = crate::extents::compute(&MapData::new(&raw).expect("a CMapData"), &index);
        assert_eq!(vec3(back.entities_extents_min), expected.entities.min);
        assert_eq!(vec3(back.entities_extents_max), expected.entities.max);
        assert_eq!(vec3(back.streaming_extents_min), expected.streaming.min);
        assert_eq!(vec3(back.streaming_extents_max), expected.streaming.max);

        // Missing archetypes refuse with IncompleteExtents.
        let incomplete = map_file(&made, &ArchetypeIndex::new(), BinaryFormat::Pso)
            .expect_err("unresolved archetypes are refused");
        assert!(
            matches!(
                incomplete,
                CreateError::Derive(WriteError::IncompleteExtents(2))
            ),
            "{incomplete}"
        );

        // Structural problems (out-of-range parent and parent cycle) are refused before encoding.
        let mut out_of_range = made.clone();
        out_of_range.entities[0].parent_index = 99;
        let refused = map_file(&out_of_range, &index, BinaryFormat::Pso)
            .expect_err("out-of-range parent is refused");
        assert!(
            matches!(refused, CreateError::Derive(WriteError::Structural(1, _))),
            "{refused}"
        );

        let mut cycle = made.clone();
        cycle.entities[0].parent_index = 1;
        cycle.entities[1].parent_index = 0;
        let refused =
            map_file(&cycle, &index, BinaryFormat::Pso).expect_err("parent cycle is refused");
        assert!(
            matches!(refused, CreateError::Derive(WriteError::Structural(1, _))),
            "{refused}"
        );
    }
}
