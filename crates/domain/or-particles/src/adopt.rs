//! The kind of content that is particle effects: how a project hands a build what a module holds, how a folder of them is recognised
//! when a project adopts it, and how an empty module is started.
//!
//! A folder is recognised by its `effects.json`, and a folder without one is not particles however many `.ypt` files it holds: a
//! project holds sources, and a file is imported into one by the doors.

use std::path::{Path, PathBuf};

use or_project::adopt::{claimed, Recognised, Recogniser};
use or_project::content::folder::{start_folder, FolderError};
use or_project::content::{Content, ContentError};
use or_project::{Contribution, Module, ModuleKind};

use crate::model::{Particles, FILE};
use crate::plan::{contribution, WHAT};

/// The id of the particles content an adoption makes.
const ID: &str = "particles";

/// The kind of content that is particle effects.
pub struct ParticlePack;

impl Content for ParticlePack {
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

impl Recogniser for ParticlePack {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Particles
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
        let model = Particles::read(folder).map_err(ContentError::new)?;
        let sources = model.assets.iter().map(|a| a.source.as_str());
        let claimed = claimed(folder, FILE, sources, files);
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
pub fn start_module(project_folder: &Path, module: &Module) -> Result<(), FolderError> {
    let empty = |folder: &Path| Particles::new().write(folder);
    start_folder(project_folder, module, WHAT, FILE, empty)
}
