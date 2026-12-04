//! The Mods panel's ASI plugins enabled, disabled, installed and removed, each a step of the
//! install journal that History undoes.

use or_project::asi::{self, AsiError};
use or_title::OVERLAY_DIR;

use super::{AppState, GateOutcome};
use crate::platform::file_dialogs;

/// What the user asked of one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsiAction {
    Enable(String),
    Disable(String),
    Remove(String),
    /// Pick a `.asi` file and copy it into the game folder.
    Install,
}

impl AppState {
    /// Do `action` on the active install, through its journal.
    pub fn apply_asi_action(&mut self, action: AsiAction) {
        let Some(root) = self.prefs.active_game_root().cloned() else {
            return;
        };
        // ⚠ Asks about the `mods` folder, as Enable and Disable of a mod do: a plugin is the
        // user's own file, never a shipped one.
        if !matches!(
            self.gate_permits(Some(&root.join(OVERLAY_DIR))),
            GateOutcome::Proceed
        ) {
            return;
        }
        let source = match &action {
            AsiAction::Install => {
                let picked = file_dialogs::ask(tr!("Install an ASI plugin"), |dialog| {
                    dialog.add_filter("ASI plugin", &["asi"]).pick_file()
                });
                let Some(picked) = picked else {
                    return;
                };
                Some(picked)
            }
            AsiAction::Enable(name) | AsiAction::Disable(name) | AsiAction::Remove(name) => {
                let held = [root.join(name), asi::disabled_dir(&root).join(name)]
                    .iter()
                    .find_map(|path| self.install_path_held(path).err());
                if let Some(why) = held {
                    self.show_error_toast(why);
                    return;
                }
                None
            }
        };
        let Some(mut journal) = self.open_install_journal(&root) else {
            return;
        };
        let done: Result<_, AsiError> = match (&action, &source) {
            (AsiAction::Enable(name), _) => {
                asi::enable(&mut journal, name, &tr!("Enable {name}", name = name))
            }
            (AsiAction::Disable(name), _) => {
                asi::disable(&mut journal, name, &tr!("Disable {name}", name = name))
            }
            (AsiAction::Remove(name), _) => {
                asi::remove(&mut journal, name, &tr!("Remove {name}", name = name))
            }
            (AsiAction::Install, Some(source)) => {
                let label = tr!("Install {file}", file = source.display());
                asi::install(&mut journal, source, &label)
            }
            (AsiAction::Install, None) => return,
        };
        drop(journal);
        match done {
            Ok(_) => self.show_info_toast(tr!("Done. History undoes it.")),
            Err(e) => self.show_error_toast(e.to_string()),
        }
        self.after_install_write(&root);
    }
}
