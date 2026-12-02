//! The model of a pack of weapons: each weapon a person streams into the game, with the sources it is made of.
//!
//! It is the file `weapons.json` of a weapons module, canonical like every source of OpenRage: keys sorted, two-space indent, LF.
//! A weapon names its sources by the folders of its module (`w_pi_pistol.drawable.src`, `weapons.metadata.src`); what each is for
//! comes from the source (a model, a texture dictionary, a metadata file), and what the weapon is made of, its components and the bone
//! each attaches to, comes from the metadata that defines it, so none of that is written twice.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// The file a weapons module keeps its model in.
pub const FILE: &str = "weapons.json";
pub const FORMAT: &str = "openrage-weapons";
pub const SCHEMA: u32 = 1;

const SPEC: or_project::content::folder::ModelSpec = or_project::content::folder::ModelSpec {
    file: FILE,
    format: FORMAT,
    schema: SCHEMA,
    noun: "a weapons file",
    item: "weapon",
};

pub use or_project::content::folder::ModelError as Error;

/// The weapons of one module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weapons {
    pub format: String,
    pub schema: u32,
    pub weapons: Vec<Weapon>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waivers: Vec<Waiver>,
}

/// One weapon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapon {
    /// Stable for as long as the weapon exists and never reused: a rename or an edit keeps it.
    pub id: String,
    /// A name for people; the game never sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The name the game resolves the weapon by, such as `WEAPON_PISTOL`: the `Name` its metadata defines it under.
    pub name: String,
    /// The sources it is made of, as folders of the module with `/`: its models, its textures and the metadata that defines it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

/// A line of the model that says why a finding stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waiver {
    pub code: String,
    /// The id of the weapon it sets a finding aside for; every weapon when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    pub reason: String,
}

impl Default for Weapons {
    fn default() -> Self {
        Self::new()
    }
}

impl Weapons {
    pub fn new() -> Self {
        Self {
            format: FORMAT.to_string(),
            schema: SCHEMA,
            weapons: Vec::new(),
            waivers: Vec::new(),
        }
    }

    pub fn weapon(&self, id: &str) -> Option<&Weapon> {
        self.weapons.iter().find(|w| w.id == id)
    }

    pub fn weapon_mut(&mut self, id: &str) -> Option<&mut Weapon> {
        self.weapons.iter_mut().find(|w| w.id == id)
    }

    pub fn to_json(&self) -> String {
        or_project::content::folder::to_canonical_json(self)
    }

    pub fn from_json(bytes: &[u8], shown: &str) -> Result<Self, Error> {
        // ⚠ An id is a plain file name: it is how a person's edit names a weapon, and what the diff of two builds records.
        or_project::content::folder::from_model_json(
            bytes,
            shown,
            SPEC,
            |_| {},
            |m: &Self, f| {
                m.weapons.iter().for_each(|w| f(&w.id));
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

impl Weapon {
    /// A weapon called `name` with a fresh id and no sources.
    pub fn new(name: &str) -> Self {
        Self {
            id: new_id(),
            label: None,
            name: name.to_string(),
            sources: Vec::new(),
        }
    }
}

pub use or_project::content::folder::new_id;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_that_is_no_plain_file_name_is_refused_when_the_file_is_read() {
        let mut model = Weapons::new();
        let mut weapon = Weapon::new("WEAPON_X");
        weapon.id = "../up".into();
        model.weapons.push(weapon);
        assert!(matches!(
            Weapons::from_json(model.to_json().as_bytes(), "x"),
            Err(Error::Id { .. })
        ));
    }
}
