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

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: {1}")]
    Io(String, #[source] std::io::Error),
    #[error("{0} is not a particles file: {1}")]
    Json(String, #[source] serde_json::Error),
    #[error("{0} is not a particles file: its format is `{1}`, not `{FORMAT}`")]
    Format(String, String),
    #[error(
        "{0} was written by a newer OpenRage (schema {1}) than this one reads (schema {SCHEMA})"
    )]
    Newer(String, u32),
    #[error("{0} is not a particles file: the asset id {1:?} is not one plain file name")]
    Id(String, String),
}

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
        let value = serde_json::to_value(self).expect("a particles model is JSON");
        let mut text = serde_json::to_string_pretty(&value).expect("a JSON value serialises");
        text.push('\n');
        text
    }

    pub fn from_json(bytes: &[u8], shown: &str) -> Result<Self, Error> {
        let model: Self =
            serde_json::from_slice(bytes).map_err(|e| Error::Json(shown.to_string(), e))?;
        if model.format != FORMAT {
            return Err(Error::Format(shown.to_string(), model.format));
        }
        if model.schema > SCHEMA {
            return Err(Error::Newer(shown.to_string(), model.schema));
        }
        // ⚠ An id is a plain file name: it is how a person's edit names an asset, and what the diff of two builds records.
        if let Some(bad) = model
            .assets
            .iter()
            .find(|a| !or_project::paths::is_component(&a.id))
        {
            return Err(Error::Id(shown.to_string(), bad.id.clone()));
        }
        Ok(model)
    }

    pub fn read(folder: &Path) -> Result<Self, Error> {
        let path = folder.join(FILE);
        let shown = path.display().to_string();
        let bytes = std::fs::read(&path).map_err(|e| Error::Io(shown.clone(), e))?;
        Self::from_json(&bytes, &shown)
    }

    /// Write the model beside its sources: to a temporary file first, so a failure leaves the one that was there.
    pub fn write(&self, folder: &Path) -> Result<(), Error> {
        let path = folder.join(FILE);
        let shown = path.display().to_string();
        or_project::content::folder::write_atomic(&path, &self.to_json())
            .map_err(|e| Error::Io(shown, e))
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
            Err(Error::Id(..))
        ));
    }
}
