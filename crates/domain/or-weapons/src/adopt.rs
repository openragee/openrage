//! The kind of content that is weapons: how a project hands a build what a module holds, how a folder of weapons is recognised
//! when a project adopts it, and how an empty module is started.
//!
//! A folder is recognised by its `weapons.json`, and a folder without one is not weapons however many `.meta` files it holds: the
//! engine ships a data file as it is, and a model's name settles nothing about which weapon it is.

use std::path::{Path, PathBuf};

use or_project::adopt::{Recognised, Recogniser};
use or_project::content::Content;
use or_project::{Contribution, Module, ModuleKind};

use crate::model::{Weapons, FILE};
use crate::plan::{contribution, module_folder};

/// The id of the weapons content an adoption makes.
const ID: &str = "weapons";

/// The kind of content that is weapons.
pub struct WeaponPack;

impl Content for WeaponPack {
    fn contribution(&self, project_folder: &Path, module: &Module) -> Contribution {
        contribution(project_folder, module)
    }

    fn start(&self, project_folder: &Path, module: &Module, _name: &str) -> Result<(), String> {
        start_module(project_folder, module)
    }
}

impl Recogniser for WeaponPack {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Weapons
    }

    fn holds(&self, folder: &Path) -> bool {
        folder.join(FILE).is_file()
    }

    fn recognise(&self, folder: &Path, files: &[PathBuf]) -> Result<Option<Recognised>, String> {
        if !self.holds(folder) {
            return Ok(None);
        }
        let model = Weapons::read(folder).map_err(|e| e.to_string())?;
        let sources: Vec<PathBuf> = model
            .weapons
            .iter()
            .flat_map(|w| &w.sources)
            .map(|s| folder.join(s.replace('/', std::path::MAIN_SEPARATOR_STR)))
            .collect();
        // The file of the model, and everything inside a source it names.
        let claimed: Vec<PathBuf> = files
            .iter()
            .filter(|file| {
                **file == folder.join(FILE) || sources.iter().any(|s| file.starts_with(s))
            })
            .cloned()
            .collect();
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
pub fn start_module(project_folder: &Path, module: &Module) -> Result<(), String> {
    let folder = module_folder(project_folder, module).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    if folder.join(FILE).exists() {
        return Ok(());
    }
    Weapons::new().write(&folder).map_err(|e| e.to_string())
}
