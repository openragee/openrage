use std::path::{Path, PathBuf};

use super::gta6_modding::mod_package::inside;
use super::prefs::{Game, Prefs};
use super::{
    retail_pending_message, save_prefs, AppState, EditMode, GateOutcome, PendingRetailEdit,
    PendingRetailEditPrompt, RetailEditDecision, RetailGuard,
};

/// What a path is, as far as the edit gate is concerned.
///
/// More states than a bool: the overlay is *inside* an install and yet
/// writable, so "in an install?" alone would refuse it, and GTA VI's install is
/// refused in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathClass {
    /// Not in any game install. Always writable.
    Outside,
    /// Inside an install, under its `mods` directory.
    Overlay,
    /// Inside an install, and part of the game as shipped.
    ShippedGame,
    /// Inside GTA VI's install, which OpenRage writes into only when it installs a mod package.
    PackagesOnly,
}

/// ⚠ **Membership of an install, not a list of filenames.** A basename list
/// was measured and dropped: of 172 `.rpf` files in a Legacy install it matched
/// 27, missing 82 `dlc.rpf` and 4 `dlc1.rpf` under `update/x64/dlcpacks/`
/// (Enhanced: 27 of 169), and its 31 `patchday*.rpf` entries matched nothing
/// in either install. `the_guard_covers_every_archive_in_an_install` holds the
/// coverage total.
///
/// ⚠ **The overlay rule is `or-title`'s, the one the mount reads through.** A
/// second spelling of "mods" deciding what is writable could disagree with the
/// one deciding what is read, and nothing would see it.
///
/// ⚠ GTA VI's install is asked first and to the root, its `mods` folder and the
/// install's own folder included: no mode writes there.
pub fn classify(path: &Path, prefs: &Prefs) -> PathClass {
    if path.as_os_str().is_empty() {
        return PathClass::Outside;
    }
    if in_a_gta_vi_install(path, prefs) {
        return PathClass::PackagesOnly;
    }
    let Some(root) = install_root_of(path, prefs) else {
        return PathClass::Outside;
    };
    if or_title::is_under_overlay(root, path) {
        return PathClass::Overlay;
    }
    PathClass::ShippedGame
}

/// Which game's install `path` is inside: the configured one that holds it, else the one a folder above it is detected as, none where a marker there is no profile's.
pub fn game_of(path: &Path, prefs: &Prefs) -> Option<Game> {
    Game::all()
        .find(|&game| (prefs.game_paths.get(game)).is_some_and(|root| inside(root.as_path(), path)))
        .or_else(|| nearest_marked_install_root(path).and_then(Game::detect_from_root))
}

/// Where the mods overlay would hold its copy of this shipped `.rpf`; `None` for anything else.
pub fn overlay_copy_target(path: &Path, prefs: &Prefs) -> Option<PathBuf> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rpf"))
    {
        return None;
    }
    or_title::vfs::overlay_path_for(install_root_of(path, prefs)?, path)
}

/// Where the install holds what the mods overlay's copy at `path` stands in for; `None` outside the overlay.
pub fn install_original(path: &Path, prefs: &Prefs) -> Option<PathBuf> {
    or_title::vfs::install_path_for(install_root_of(path, prefs)?, path)
}

pub(super) fn install_root_of<'a>(path: &'a Path, prefs: &'a Prefs) -> Option<&'a Path> {
    configured_install_root(path, prefs).or_else(|| nearest_marked_install_root(path))
}

/// Which configured install this path is inside, if any.
fn configured_install_root<'a>(path: &Path, prefs: &'a Prefs) -> Option<&'a Path> {
    Game::all().find_map(|g| {
        prefs
            .game_paths
            .get(g)
            .map(|root| root.as_path())
            .filter(|root| inside(root, path))
    })
}

/// The nearest ancestor directory holding a title's install marker, if there is one.
fn nearest_marked_install_root(path: &Path) -> Option<&Path> {
    path.ancestors()
        .take(32)
        .filter(|dir| !dir.as_os_str().is_empty())
        .find(|dir| holds_install_marker(dir))
}

/// Whether `dir` is an install a title's profile claims, or holds a profile's executable or launcher.
///
/// ⚠ A console package has no executable on disk; what it carries is a marker only when a profile
/// claims it. The names are looked for in lowercase too: detection reads each as its profile spells
/// it, and a case-sensitive file system holds a lowercase copy as another file.
fn holds_install_marker(dir: &Path) -> bool {
    use or_title::game::registry;
    registry::detect(dir).is_some()
        || registry::all().into_iter().any(|title| {
            (title.executable_candidates().iter())
                .chain(title.launcher_candidates())
                .any(|name| dir.join(name.to_ascii_lowercase()).exists())
        })
}

/// Whether `path` is, or is under, an install of GTA VI: a configured one, as spelled or resolved,
/// or a folder its profile claims.
fn in_a_gta_vi_install(path: &Path, prefs: &Prefs) -> bool {
    let gta_vi = |game: Game| game.is_gta_vi() || super::gta_vi::read_by_scan(game);
    (Game::all().filter(|&game| gta_vi(game)))
        .filter_map(|game| prefs.game_paths.get(game))
        .any(|root| inside(root, path))
        || (path.ancestors()).any(|dir| Game::detect_from_root(dir).is_some_and(gta_vi))
}

impl AppState {
    /// Change the edit mode, by any route.
    ///
    /// ⚠ A base-game Yes, and a base-game question still waiting, belong to the
    /// mode they were given under: a switch to Read only and back asks again.
    pub fn set_edit_mode(&mut self, mode: EditMode) {
        if self.prefs.edit_mode == mode {
            return;
        }
        self.prefs.edit_mode = mode;
        self.prompts.retail_edit_session_allow = false;
        self.prompts.retail_edit = None;
        self.prompts.refused_write = None;
        save_prefs(&self.prefs);
    }

    /// What the current edit mode says about writing `target`.
    ///
    /// ⚠ Every write path must ask this; `the_gate_stands_in_front_of_every_write`
    /// holds that. A `None` target is allowed because no file is being written
    /// yet — a new document with no path — and the gate is asked again when it
    /// acquires one.
    ///
    /// ⚠ The session's base-game Yes answers `Everything`'s question and no
    /// other, so it is consulted only once the mode permits the write.
    pub(in crate::state) fn retail_guard_for(&self, target: Option<&Path>) -> RetailGuard {
        let path = match target {
            Some(p) => p,
            None => return RetailGuard::Allowed,
        };
        let mode = self.prefs.edit_mode;
        match classify(path, &self.prefs) {
            PathClass::Outside => RetailGuard::Allowed,
            PathClass::Overlay => {
                if mode.permits_overlay() {
                    RetailGuard::Allowed
                } else {
                    RetailGuard::Refused(tr!(
                        "`{path}` is inside a game install. {semantics}",
                        path = path.display(),
                        semantics = mode.semantics()
                    ))
                }
            }
            PathClass::ShippedGame => {
                if !mode.permits_shipped_game() {
                    RetailGuard::Refused(tr!(
                        "`{path}` is part of the game as shipped. {semantics}",
                        path = path.display(),
                        semantics = mode.semantics()
                    ))
                } else if self.prompts.retail_edit_session_allow {
                    RetailGuard::Allowed
                } else {
                    RetailGuard::NeedsConfirmation(path.to_path_buf())
                }
            }
            PathClass::PackagesOnly => RetailGuard::Refused(
                crate::state::gta6_modding::mod_package::in_game_folder(path),
            ),
        }
    }

    /// The edit mode a write of `target` needs where the current one refuses it, which a question offers as that change; none where the mode permits the write or no mode does.
    pub fn mode_a_write_needs(&self, target: &Path) -> Option<EditMode> {
        let mode = self.prefs.edit_mode;
        match classify(target, &self.prefs) {
            PathClass::Outside | PathClass::PackagesOnly => None,
            PathClass::Overlay => (!mode.permits_overlay()).then_some(EditMode::Overlay),
            PathClass::ShippedGame => {
                (!mode.permits_shipped_game()).then_some(EditMode::Everything)
            }
        }
    }

    /// Ask the gate, and report to the user if it refuses.
    ///
    /// Write paths call this rather than matching on [`RetailGuard`] themselves,
    /// so every refusal is toasted one way and offers to change the mode.
    pub(crate) fn gate_permits(&mut self, target: Option<&Path>) -> GateOutcome {
        if let Some(path) = target.filter(|p| self.bg.defrag.holds(p)) {
            self.show_error_toast(tr!(
                "`{path}` is being defragmented; try again once that is done",
                path = path.display()
            ));
            return GateOutcome::Refused;
        }
        match self.retail_guard_for(target) {
            RetailGuard::Allowed => {
                if let Some(path) = target {
                    self.warn_if_overlay_unread(path);
                }
                GateOutcome::Proceed
            }
            RetailGuard::Refused(because) => {
                self.show_error_toast(because);
                // A write no mode permits is offered neither a copy nor a mode.
                let target = target.filter(|path| self.mode_a_write_needs(path).is_some());
                // ⚠ One question at a time: the offer of an overlay copy answers the refusal, so the modes are offered only where it is not raised.
                let offered = target
                    .filter(|_| self.prefs.edit_mode.permits_overlay())
                    .is_some_and(|path| self.offer_overlay_copy(path));
                if !offered {
                    self.prompts.refused_write = target.map(Path::to_path_buf);
                }
                GateOutcome::Refused
            }
            RetailGuard::NeedsConfirmation(path) => GateOutcome::Confirm(path),
        }
    }

    /// Ask the gate for a write that raises no question of its own; false once it is refused, which is already said.
    pub(in crate::state) fn gate_permits_unasked(&mut self, target: &Path) -> bool {
        match self.gate_permits(Some(target)) {
            GateOutcome::Proceed => true,
            GateOutcome::Refused => false,
            GateOutcome::Confirm(path) => {
                self.show_warning_toast(tr!(
                    "`{path}` is part of the game as shipped, and this write does not ask to go there: choose a place outside the install or in its mods overlay",
                    path = path.display()
                ));
                false
            }
        }
    }

    /// Ask the gate before a tree edit; `Err` once it refused or raised `action`'s prompt, both already shown.
    pub(in crate::state) fn gate_tree_edit(
        &mut self,
        target: Option<&Path>,
        action: PendingRetailEdit,
        verb: &'static str,
    ) -> Result<(), String> {
        match self.gate_permits(target) {
            GateOutcome::Proceed => Ok(()),
            GateOutcome::Refused => Err(retail_pending_message()),
            GateOutcome::Confirm(target_path) => {
                self.prompts.retail_edit = Some(PendingRetailEditPrompt {
                    action,
                    target_path,
                    verb,
                });
                Err(retail_pending_message())
            }
        }
    }

    pub fn apply_pending_retail_edit(&mut self, decision: RetailEditDecision) {
        let prompt = match self.prompts.retail_edit.take() {
            Some(p) => p,
            None => return,
        };
        match decision {
            RetailEditDecision::No => {
                self.show_info_toast(tr!("Cancelled"));
                return;
            }
            RetailEditDecision::YesSession => {
                self.prompts.retail_edit_session_allow = true;
            }
        }
        match prompt.action {
            PendingRetailEdit::AddFolder {
                doc_id,
                parent_id,
                name,
            } => {
                if let Err(e) = self.rpf_add_folder_inner(doc_id, parent_id, &name) {
                    self.show_error_toast(e);
                }
            }
            PendingRetailEdit::AddEmptyFile {
                doc_id,
                parent_folder,
                kind,
            } => {
                if let Err(e) = self.rpf_add_empty_file_inner(doc_id, parent_folder, kind) {
                    self.show_error_toast(e);
                }
            }
            PendingRetailEdit::RenameNode {
                doc_id,
                node_id,
                name,
            } => {
                if let Err(e) = self.rpf_rename_node_inner(doc_id, node_id, &name) {
                    self.show_error_toast(e);
                }
            }
            PendingRetailEdit::DeleteNode { doc_id, node_id } => {
                if let Err(e) = self.ask_delete(doc_id, node_id) {
                    self.show_error_toast(e);
                }
            }
            PendingRetailEdit::MoveNode {
                doc_id,
                node_ids,
                new_parent,
            } => {
                if let Err(e) = self.rpf_move_nodes_inner(doc_id, &node_ids, new_parent) {
                    self.show_error_toast(e);
                }
            }
            PendingRetailEdit::ImportFileToFolder {
                doc_id,
                folder_id,
                file_path,
            } => {
                if let Err(e) = self.rpf_import_file_to_folder_inner(doc_id, folder_id, file_path) {
                    self.show_error_toast(e);
                }
            }
            PendingRetailEdit::ImportPaths {
                doc_id,
                folder_id,
                paths,
                staged,
            } => {
                self.import_paths_into_folder_inner(doc_id, folder_id, paths, staged.is_some());
            }
            PendingRetailEdit::PasteRows { doc_id, folder_id } => {
                self.paste_rows_inner(doc_id, folder_id);
            }
            PendingRetailEdit::Step { doc_id, direction } => {
                self.step(doc_id, direction);
            }
            PendingRetailEdit::SaveLooseFile { doc_id } => {
                self.save_loose_file_inner(doc_id);
            }
            PendingRetailEdit::SaveAs { doc_id, path } => {
                self.save_as_inner(doc_id, path);
            }
            PendingRetailEdit::SaveDirtyArchives { doc_id } => {
                self.save_dirty_archives_inner(doc_id);
            }
            PendingRetailEdit::Defragment { doc_id, node_id } => {
                self.defragment_archive_inner(doc_id, node_id);
            }
            PendingRetailEdit::SaveEntry { doc_id, dest } => {
                self.save_entry_to_inner(doc_id, dest, None);
            }
            PendingRetailEdit::ExtractInto {
                doc_id,
                nodes,
                dest,
                form,
                filter,
            } => {
                self.begin_extraction(doc_id, &nodes, dest, form, filter);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::prefs::Prefs;

    #[test]
    fn a_launcher_marks_an_install_and_gta_vi_s_is_written_by_its_packages_alone() {
        let prefs = Prefs::default();
        let gta_v = tempfile::tempdir().expect("scratch");
        std::fs::write(gta_v.path().join("playgtav.exe"), b"").expect("launcher");
        let shipped = gta_v.path().join("x64a.rpf");
        assert_eq!(classify(&shipped, &prefs), PathClass::ShippedGame);
        assert_eq!(classify(gta_v.path(), &prefs), PathClass::ShippedGame);

        let gta_vi = tempfile::tempdir().expect("scratch");
        let config = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Game configVersion=\"1\">\n  <TitleId>{}</TitleId>\n</Game>\n",
            Game::GtaVI.profile().gdk_title_id().expect("GTA VI's title id")
        );
        let marker = gta_vi.path().join(or_title::game::profile::GDK_CONFIG);
        std::fs::write(marker, config).expect("config");
        for path in [
            gta_vi.path().to_path_buf(),
            gta_vi.path().join("mods").join("a.rpf"),
        ] {
            assert_eq!(classify(&path, &prefs), PathClass::PackagesOnly, "{path:?}");
        }
    }
}
