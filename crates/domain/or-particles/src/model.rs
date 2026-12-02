//! The model of a pack of particle effects: each `.ypt` a person streams into the game, as the source it is kept in.
//!
//! It is the file `effects.json` of a particles module, canonical like every source of OpenRage: keys sorted, two-space indent, LF.
//! An asset names the source folder of its module (`fx_smoke.particles.src`); what the asset holds, its effects, its textures and its
//! models, comes from the source, so none of that is written twice.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file a particles module keeps its model in.
pub const FILE: &str = "effects.json";
pub const FORMAT: &str = "openrage-particles";
pub const SCHEMA: u32 = 1;

const SPEC: or_project::content::folder::ModelSpec = or_project::content::folder::ModelSpec {
    file: FILE,
    format: FORMAT,
    schema: SCHEMA,
    noun: "a particles file",
    item: "asset",
};

pub use or_project::content::folder::ModelError as Error;

/// The particle assets of one module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Particles {
    pub format: String,
    pub schema: u32,
    pub assets: Vec<Asset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waivers: Vec<Waiver>,
}

/// One `.ypt` of the pack, kept as a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    /// Stable for as long as the asset exists and never reused: a rename or an edit keeps it.
    pub id: String,
    /// A name for people; the game never sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The source it is kept as, a folder of the module with `/`: `fx_smoke.particles.src`.
    pub source: String,
}

/// A line of the model that says why a finding stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    pub code: String,
    /// The id of the asset it sets a finding aside for; every asset when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    pub reason: String,
}

impl Default for Particles {
    fn default() -> Self {
        Self::new()
    }
}

impl Particles {
    pub fn new() -> Self {
        Self {
            format: FORMAT.to_string(),
            schema: SCHEMA,
            assets: Vec::new(),
            waivers: Vec::new(),
        }
    }

    pub fn asset(&self, id: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.id == id)
    }

    pub fn to_json(&self) -> String {
        or_project::content::folder::to_canonical_json(self)
    }

    pub fn from_json(bytes: &[u8], shown: &str) -> Result<Self, Error> {
        // ⚠ An id is a plain file name: it is how a person's edit names an asset, and what the diff of two builds records.
        or_project::content::folder::from_model_json(
            bytes,
            shown,
            SPEC,
            |_| {},
            |m: &Self, f| {
                m.assets.iter().for_each(|a| f(&a.id));
            },
        )
    }

    pub fn read(folder: &Path) -> Result<Self, Error> {
        or_project::content::folder::read_model(folder, FILE, Self::from_json)
    }

    /// Write the model beside its sources: to a temporary file first, so a failure leaves the one that was there.
    pub fn write(&self, folder: &Path) -> Result<(), Error> {
        or_project::content::folder::write_model(self, folder, FILE)
    }
}

impl Asset {
    /// An asset kept as `source`, with a fresh id.
    pub fn new(source: &str) -> Self {
        Self {
            id: new_id(),
            label: None,
            source: source.to_string(),
        }
    }
}

pub use or_project::content::folder::new_id;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_is_no_plain_file_name_is_refused_when_the_file_is_read() {
        let mut model = Particles::new();
        let mut asset = Asset::new("x.particles.src");
        asset.id = "../up".into();
        model.assets.push(asset);
        assert!(matches!(
            Particles::from_json(model.to_json().as_bytes(), "x"),
            Err(Error::Id { .. })
        ));
    }
}
