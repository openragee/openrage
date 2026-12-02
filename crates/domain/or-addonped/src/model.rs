//! The model of addon peds: each ped a person streams into the game, with the files it is made of.
//!
//! It is the file `addonped.json` of an addon ped module, canonical like every source of OpenRage:
//! keys sorted, two-space indent, LF. A value left out is the default, so a ped that states only
//! its name and its files is a complete one.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file an addon ped module keeps its model in.
pub const FILE: &str = "addonped.json";
pub const FORMAT: &str = "openrage-addonped";
pub const SCHEMA: u32 = 1;

const SPEC: or_project::content::folder::ModelSpec = or_project::content::folder::ModelSpec {
    file: FILE,
    format: FORMAT,
    schema: SCHEMA,
    noun: "an addon ped file",
    item: "ped",
};

pub use or_project::content::folder::ModelError as Error;

/// The addon peds of one module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddonPeds {
    pub format: String,
    pub schema: u32,
    /// The data file that defines these peds to the game (`peds.meta`), a path inside the module's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    pub peds: Vec<Ped>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waivers: Vec<Waiver>,
}

/// One addon ped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ped {
    /// Stable for as long as the ped exists and never reused: a rename or an edit keeps it.
    pub id: String,
    /// A name for people; the game never sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The name the game resolves the ped by: its model streams under it, and the data file states it.
    pub name: String,
    /// Every file the ped is made of: its model, textures, components, clips and expressions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PedFile>,
}

/// One file of a ped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PedFile {
    /// The file, as a path inside the module's folder with `/`.
    pub path: String,
    /// Where it lands inside the resource, when it is not where [`crate::layout::resource_path`] puts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// A line of the model that says why a finding stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    pub code: String,
    /// The id of the ped it sets a finding aside for; every ped when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ped: Option<String>,
    pub reason: String,
}

impl Default for AddonPeds {
    fn default() -> Self {
        Self::new()
    }
}

impl AddonPeds {
    pub fn new() -> Self {
        Self {
            format: FORMAT.to_string(),
            schema: SCHEMA,
            meta: None,
            peds: Vec::new(),
            waivers: Vec::new(),
        }
    }

    pub fn ped(&self, id: &str) -> Option<&Ped> {
        self.peds.iter().find(|p| p.id == id)
    }

    pub fn to_json(&self) -> String {
        or_project::content::folder::to_canonical_json(self)
    }

    pub fn from_json(bytes: &[u8], shown: &str) -> Result<Self, Error> {
        // ⚠ An id is a plain file name: it is how a person's edit names a ped, and what the diff records.
        or_project::content::folder::from_model_json(
            bytes,
            shown,
            SPEC,
            |_| {},
            |m: &Self, f| {
                m.peds.iter().for_each(|p| f(&p.id));
            },
        )
    }

    pub fn read(folder: &Path) -> Result<Self, Error> {
        or_project::content::folder::read_model(folder, FILE, Self::from_json)
    }

    /// Write the model beside its files: to a temporary file first, so a failure leaves the one that was there.
    pub fn write(&self, folder: &Path) -> Result<(), Error> {
        or_project::content::folder::write_model(self, folder, FILE)
    }
}

impl Ped {
    /// A ped called `name` with a fresh id and no files.
    pub fn new(name: &str) -> Self {
        Self {
            id: new_id(),
            label: None,
            name: name.to_string(),
            files: Vec::new(),
        }
    }
}

pub use or_project::content::folder::{is_identifier, new_id};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_written_is_read_back_and_a_newer_or_foreign_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut model = AddonPeds::new();
        model.meta = Some("peds.meta".into());
        let mut ped = Ped::new("my_ped");
        ped.files.push(PedFile {
            path: "my_ped.yft".into(),
            at: None,
        });
        model.peds.push(ped);
        model.write(dir.path()).unwrap();
        assert_eq!(AddonPeds::read(dir.path()).unwrap(), model);
        assert!(model.to_json().ends_with("}\n"));

        let newer = model.to_json().replace("\"schema\": 1", "\"schema\": 2");
        assert!(matches!(
            AddonPeds::from_json(newer.as_bytes(), "x"),
            Err(Error::Newer { .. })
        ));
        let foreign = model
            .to_json()
            .replace("openrage-addonped", "openrage-wardrobe");
        assert!(matches!(
            AddonPeds::from_json(foreign.as_bytes(), "x"),
            Err(Error::Format { .. })
        ));
    }

    #[test]
    fn an_id_that_is_no_plain_file_name_is_refused_when_the_file_is_read() {
        let mut model = AddonPeds::new();
        let mut ped = Ped::new("my_ped");
        ped.id = "../up".into();
        model.peds.push(ped);
        assert!(matches!(
            AddonPeds::from_json(model.to_json().as_bytes(), "x"),
            Err(Error::Id { .. })
        ));
    }
}
