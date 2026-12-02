//! The kind of content that is weapons: how a project hands a build what a module holds, how a folder of weapons is recognised
//! when a project adopts it, and how an empty module is started.
//!
//! A folder is recognised by its `weapons.json`, and a folder without one is not weapons however many `.meta` files it holds: the
//! engine ships a data file as it is, and a model's name settles nothing about which weapon it is.

use std::path::{Path, PathBuf};

use or_project::adopt::{claimed, Recognised, Recogniser};
use or_project::content::folder::{start_folder, FolderError};
use or_project::content::{Content, ContentError};
use or_project::{Contribution, Module, ModuleKind};

use crate::model::{Weapons, FILE};
use crate::plan::{contribution, WHAT};

/// The id of the weapons content an adoption makes.
const ID: &str = "weapons";

/// The kind of content that is weapons.
pub struct WeaponPack;

impl Content for WeaponPack {
    fn contribution(&self, project_folder: &Path, module: &Module) -> Contribution {
        contribution(project_folder, module)
    }

    fn start(
        &self,
        project_folder: &Path,
        module: &Module,
        _name: &str,
    ) -> Result<(), ContentError> {
        start_module(project_folder, module).map_err(ContentError::from)
    }
}

impl Recogniser for WeaponPack {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Weapons
    }

    fn holds(&self, folder: &Path) -> bool {
        folder.join(FILE).is_file()
    }

    fn recognise(
        &self,
        folder: &Path,
        files: &[PathBuf],
    ) -> Result<Option<Recognised>, ContentError> {
        if !self.holds(folder) {
            return Ok(None);
        }
        let model = Weapons::read(folder).map_err(ContentError::new)?;
        let sources = model.weapons.iter().flat_map(|w| &w.sources);
        let claimed = claimed(folder, FILE, sources.map(String::as_str), files);
        let names: Vec<&str> = model.weapons.iter().map(|w| w.name.as_str()).collect();
        let summary = format!("{} weapon(s): {}", model.weapons.len(), names.join(", "));
        Ok(Some(Recognised {
            module: Module::weapons(ID, "."),
            summary,
            claimed,
            unplaced: Vec::new(),
            writes: Vec::new(),
        }))
    }
}

/// Make the folder of the weapons module `module`: the folder, and an empty `weapons.json` in it unless it has one.
pub fn start_module(project_folder: &Path, module: &Module) -> Result<(), FolderError> {
    let empty = |folder: &Path| Weapons::new().write(folder);
    start_folder(project_folder, module, WHAT, FILE, empty)
}
