//! What a mesh's material is on the CPU: the one colour map a plain surface draws with, found by
//! the record hash its drawable states.
//!
//! ⚠ A drawable's record states the effect record's annotation hash, not its variable's: `BumpTex`,
//! never `bumpTexture`, in a one-layer effect. A record's key is its slot in the drawable's own
//! order, never the effect's.

use or_io::gta6::hash::name_hash32;
use or_io::gta6::headerless::{ParameterValue, Shader};

/// A mesh's material: its first layer's colour map, as a texture-pack key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CpuMaterial {
    /// `None` too for a material that states a normal map alone: a normal map is no colour.
    pub colour: Option<u64>,
}

/// A layer's records: colour, normal, material A, material B; each the first of its hashes stated.
type Slots = [&'static [u32]; 4];

/// The one layer of a one-layer material; the second hash of each is a terrain LOD's.
const ONE: Slots = [
    &[name_hash32(b"DiffuseTex")],
    &[name_hash32(b"BumpTex"), name_hash32(b"bumpTexture")],
    &[name_hash32(b"SpecularTex"), name_hash32(b"SpecularTexture")],
    &[
        name_hash32(b"SpecularTex2"),
        name_hash32(b"MaterialBTexture"),
    ],
];
const TWO: [Slots; 2] = [
    [
        &[name_hash32(b"lyr0DiffuseTex")],
        &[name_hash32(b"lyr0NormalTex")],
        &[name_hash32(b"lyr0MaterialATex")],
        &[name_hash32(b"lyr0MaterialBTex")],
    ],
    [
        &[name_hash32(b"lyr1DiffuseTex")],
        &[name_hash32(b"lyr1NormalTex")],
        &[name_hash32(b"lyr1MaterialATex")],
        &[name_hash32(b"lyr1MaterialBTex")],
    ],
];
const FOUR: [Slots; 4] = [
    [
        &[name_hash32(b"DiffuseTexture_layer0")],
        &[name_hash32(b"BumpTexture_layer0")],
        &[name_hash32(b"MaterialMapATexture_layer0")],
        &[],
    ],
    [
        &[name_hash32(b"DiffuseTexture_layer1")],
        &[name_hash32(b"BumpTexture_layer1")],
        &[name_hash32(b"MaterialMapATexture_layer1")],
        &[],
    ],
    [
        &[name_hash32(b"DiffuseTexture_layer2")],
        &[name_hash32(b"BumpTexture_layer2")],
        &[name_hash32(b"MaterialMapATexture_layer2")],
        &[],
    ],
    [
        &[name_hash32(b"DiffuseTexture_layer3")],
        &[name_hash32(b"BumpTexture_layer3")],
        &[name_hash32(b"MaterialMapATexture_layer3")],
        &[],
    ],
];
const LOOKUP: [u32; 2] = [
    name_hash32(b"lookupTexture"),
    name_hash32(b"controlTextureTex"),
];
/// The record of a tint palette.
const PALETTE: u32 = name_hash32(b"TintPaletteTex");
const TINT: u32 = name_hash32(b"tintTexture");
const TINT_NORMAL: u32 = name_hash32(b"tintBumpTexture");
const DIRT: [u32; 2] = [name_hash32(b"DiffuseTex2"), name_hash32(b"dirtDiffuseTex")];
const EMISSIVE_MAP: u32 = name_hash32(b"EmissiveTex");

/// The interior effect's records, by the annotation hash its drawables state: the cube of the room's colour, the cube of its light and the back plane.
const ROOM: [u32; 3] = [0x17D3_B5C2, 0x633A_EF4D, 0x6994_EF3F];

/// A shader's records, by the hash its drawable states for each.
struct Records<'a>(&'a Shader);

impl Records<'_> {
    /// Whether the shader states a texture record of `hash`, bound or not.
    fn states(&self, hash: u32) -> bool {
        (self.0.parameters.iter())
            .any(|p| p.hash == hash && matches!(p.value, ParameterValue::Texture { .. }))
    }

    /// The key bound to the texture record of `hash`.
    fn key(&self, hash: u32) -> Option<u64> {
        self.0.parameters.iter().find_map(|p| match p.value {
            ParameterValue::Texture { slot } if p.hash == hash => self
                .0
                .texture_keys
                .get(usize::from(slot))
                .copied()
                .flatten(),
            _ => None,
        })
    }

    fn first_key(&self, hashes: &[u32]) -> Option<u64> {
        hashes.iter().find_map(|h| self.key(*h))
    }

    fn states_layer(&self, records: &Slots) -> bool {
        records
            .iter()
            .any(|hashes| hashes.iter().any(|h| self.states(*h)))
    }
}

/// The material `shader` states; for a colour map its records do not name, the first key `srgb`
/// holds, else the first it knows nothing of.
///
/// ⚠ A key a pack states as linear is a data or normal map: drawn as a colour it tints the whole
/// mesh green and blue.
pub fn material_of(shader: &Shader, srgb: &dyn Fn(u64) -> Option<bool>) -> CpuMaterial {
    let r = Records(shader);
    let layers: &[Slots] = if FOUR.iter().any(|l| r.states_layer(l)) {
        &FOUR
    } else if TWO.iter().any(|l| r.states_layer(l)) {
        &TWO
    } else {
        &[ONE]
    };
    if let Some(colour) = r.first_key(layers[0][0]) {
        return CpuMaterial {
            colour: Some(colour),
        };
    }
    // A key a record names is that record's map, never the colour.
    let of_layers = layers.iter().flatten().filter_map(|h| r.first_key(h));
    let beside = [PALETTE, TINT, TINT_NORMAL, EMISSIVE_MAP].into_iter();
    let beside = (beside.chain(ROOM)).filter_map(|h| r.key(h));
    let first = [r.first_key(&LOOKUP), r.first_key(&DIRT)];
    let named: Vec<u64> = (of_layers.chain(beside).chain(first.into_iter().flatten())).collect();
    let others = || {
        let keys = shader.texture_keys.iter().flatten().copied();
        keys.filter(|k| !named.contains(k))
    };
    CpuMaterial {
        colour: (others().find(|k| srgb(*k) == Some(true)))
            .or_else(|| others().find(|k| srgb(*k).is_none())),
    }
}
