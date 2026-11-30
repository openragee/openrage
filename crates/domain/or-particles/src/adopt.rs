//! The kind of content that is particle effects: how a project hands a build what a module holds, how a folder of them is recognised
//! when a project adopts it, and how an empty module is started.
//!
//! A folder is recognised by its `effects.json`, and a folder without one is not particles however many `.ypt` files it holds: a
//! project holds sources, and a file is imported into one by the doors.

use std::path::{Path, PathBuf};

use or_project::adopt::{Recognised, Recogniser};
use or_project::content::Content;
use or_project::{Contribution, Module, ModuleKind};

use crate::model::{Particles, FILE};
use crate::plan::{contribution, module_folder};

/// The id of the particles content an adoption makes.
const ID: &str = "particles";

/// The kind of content that is particle effects.
pub struct ParticlePack;

impl Content for ParticlePack {
    fn contribution(&self, project_folder: &Path, module: &Module) -> Contribution {
        contribution(project_folder, module)
    }

    fn start(&self, project_folder: &Path, module: &Module, _name: &str) -> Result<(), String> {
        start_module(project_folder, module)
    }
}

impl Recogniser for ParticlePack {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Particles
    }

    fn holds(&self, folder: &Path) -> bool {
        folder.join(FILE).is_file()
    }

    fn recognise(&self, folder: &Path, files: &[PathBuf]) -> Result<Option<Recognised>, String> {
        if !self.holds(folder) {
            return Ok(None);
        }
        let model = Particles::read(folder).map_err(|e| e.to_string())?;
        let sources: Vec<PathBuf> = model
            .assets
            .iter()
            .map(|a| folder.join(a.source.replace('/', std::path::MAIN_SEPARATOR_STR)))
            .collect();
        // The file of the model, and everything inside a source it names.
        let claimed: Vec<PathBuf> = files
            .iter()
            .filter(|file| {
                **file == folder.join(FILE) || sources.iter().any(|s| file.starts_with(s))
            })
            .cloned()
            .collect();
        let names: Vec<&str> = model.assets.iter().map(|a| a.source.as_str()).collect();
        let summary = format!(
            "{} particle file(s): {}",
            model.assets.len(),
            names.join(", ")
        );
        Ok(Some(Recognised {
            module: Module::particles(ID, "."),
            summary,
            claimed,
            unplaced: Vec::new(),
            writes: Vec::new(),
        }))
    }
}

/// Make the folder of the particles module `module`: the folder, and an empty `effects.json` in it unless it has one.
pub fn start_module(project_folder: &Path, module: &Module) -> Result<(), String> {
    let folder = module_folder(project_folder, module).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    if folder.join(FILE).exists() {
        return Ok(());
    }
    Particles::new().write(&folder).map_err(|e| e.to_string())
}
