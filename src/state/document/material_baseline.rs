//! What a material's parameters were when the document arrived, so
//! "reset to the file's value" can mean something.

use std::collections::HashMap;

use or_io::decl::{Gen8, Gen9};
use or_io::gta5::gen8::{EntryData, GrcInstanceData, GrcTexture, GrcTextureReference};
use or_io::gta5::{GrmShaderGroup, RmcDrawable, TextureSlot};

use super::DocPayload;

/// What a Legacy material binds a texture slot to.
pub type Slot = TextureSlot<GrcTexture, GrcTextureReference>;

/// Which drawable inside a document a material belongs to.
///
/// ⚠ **A `.ydr` is one drawable and a `.ydd` or `.yft` is many**, so a
/// material is not addressed by shader index alone. Keying the baseline on the
/// shader index only would make every dictionary entry's first material share
/// one remembered value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MaterialAddress {
    pub owner: u32,
    pub shader: u32,
}

impl MaterialAddress {
    pub fn new(owner: usize, shader: usize) -> Self {
        Self {
            owner: owner as u32,
            shader: shader as u32,
        }
    }
}

/// The value one entry held.
#[derive(Debug, Clone, PartialEq)]
pub enum BaselineValue {
    Texture(String),
    Registers(Vec<[f32; 4]>),
}

impl BaselineValue {
    fn of(data: &EntryData<Slot>, group: &GrmShaderGroup<Gen8>) -> Self {
        match data {
            EntryData::Texture(slot) => {
                Self::Texture(group.slot_name(slot).unwrap_or_default().into())
            }
            EntryData::Float(rows) => {
                Self::Registers(rows.iter().map(|v| [v.x, v.y, v.z, v.w]).collect())
            }
        }
    }
}

/// Every material entry's value as of the last time this document agreed with
/// its file.
///
/// ⚠ **"The file's value" means as of load or last save.** The payload is the
/// live edited model, and re-reading the file needs a path an in-archive
/// document may not have. [`Document::mark_saved`] re-captures.
#[derive(Debug, Clone, Default)]
pub struct MaterialBaseline {
    entries: HashMap<(MaterialAddress, u32), BaselineValue>,
    /// Which entries existed at all, so a *removed* one can be told from one
    /// that was never there.
    present: HashMap<MaterialAddress, Vec<u32>>,
}

impl MaterialBaseline {
    pub fn of(payload: &DocPayload) -> Self {
        let mut out = Self::default();
        for (owner, drawable) in drawables_of(payload) {
            let Some(group) = drawable.shader_group.as_deref() else {
                continue;
            };
            for (shader_index, shader) in group.shaders.iter().enumerate() {
                let at = MaterialAddress::new(owner, shader_index);
                out.present.insert(
                    at,
                    shader.entries.iter().map(|e| e.name_hash.get()).collect(),
                );
                for entry in &shader.entries {
                    out.entries.insert(
                        (at, entry.name_hash.get()),
                        BaselineValue::of(&entry.data, group),
                    );
                }
            }
        }
        out
    }

    pub fn value(&self, at: MaterialAddress, name_hash: u32) -> Option<&BaselineValue> {
        self.entries.get(&(at, name_hash))
    }

    /// Entries the file had that this material no longer carries.
    pub fn removed(&self, at: MaterialAddress, shader: &GrcInstanceData) -> Vec<u32> {
        self.present
            .get(&at)
            .map(|was| {
                was.iter()
                    .copied()
                    .filter(|h| shader.entry(*h).is_none())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Every drawable a document holds that can carry materials, with the owner
/// index the baseline keys on.
///
/// ⚠ **Gen9 payloads are absent.** A `BaselineValue` is a Legacy material
/// entry, and an Enhanced material's values live in a constant buffer its own
/// descriptor places, so the Enhanced inspector (through
/// [`enhanced_drawable_mut`]) offers no reset-to-file.
pub fn drawables_of(payload: &DocPayload) -> Vec<(usize, &RmcDrawable<Gen8>)> {
    match payload {
        DocPayload::Resource(or_io::Asset::Drawable(d)) => vec![(0, &d.base)],
        DocPayload::Resource(or_io::Asset::DrawableDict(dict)) => (dict.entries.iter())
            .enumerate()
            .filter_map(|(i, d)| Some((i, &d.as_deref()?.base)))
            .collect(),
        DocPayload::Resource(or_io::Asset::Fragment(frag)) => {
            (frag.drawables().into_iter().map(|d| &d.base).enumerate()).collect()
        }
        _ => Vec::new(),
    }
}

/// The mutable half, addressed by owner index.
pub fn drawable_mut(payload: &mut DocPayload, owner: u32) -> Option<&mut RmcDrawable<Gen8>> {
    let owner = owner as usize;
    match payload {
        DocPayload::Resource(or_io::Asset::Drawable(d)) if owner == 0 => Some(&mut d.base),
        DocPayload::Resource(or_io::Asset::DrawableDict(dict)) => dict
            .entries
            .get_mut(owner)?
            .as_deref_mut()
            .map(|d| &mut d.base),
        DocPayload::Resource(or_io::Asset::Fragment(frag)) => {
            frag.drawables_mut().into_iter().nth(owner)
        }
        _ => None,
    }
}

/// Every Enhanced drawable a document holds, read-only.
pub fn enhanced_drawables_of(payload: &DocPayload) -> Vec<(usize, &RmcDrawable<Gen9>)> {
    match payload {
        DocPayload::Resource(or_io::Asset::DrawableGen9(d)) => vec![(0, &d.base)],
        DocPayload::Resource(or_io::Asset::DrawableDictGen9(dict)) => (dict.entries.iter())
            .enumerate()
            .filter_map(|(i, d)| Some((i, &d.as_deref()?.base)))
            .collect(),
        DocPayload::Resource(or_io::Asset::FragmentGen9(frag)) => {
            (frag.drawables().into_iter().map(|d| &d.base).enumerate()).collect()
        }
        _ => Vec::new(),
    }
}

/// The mutable half, addressed by owner index.
///
/// Not generic over the target: `RmcDrawable<Gen8>` and `RmcDrawable<Gen9>`
/// hold different materials.
pub fn enhanced_drawable_mut(
    payload: &mut DocPayload,
    owner: u32,
) -> Option<&mut RmcDrawable<Gen9>> {
    let owner = owner as usize;
    match payload {
        DocPayload::Resource(or_io::Asset::DrawableGen9(d)) if owner == 0 => Some(&mut d.base),
        DocPayload::Resource(or_io::Asset::DrawableDictGen9(dict)) => dict
            .entries
            .get_mut(owner)?
            .as_deref_mut()
            .map(|d| &mut d.base),
        DocPayload::Resource(or_io::Asset::FragmentGen9(frag)) => {
            frag.drawables_mut().into_iter().nth(owner)
        }
        _ => None,
    }
}
