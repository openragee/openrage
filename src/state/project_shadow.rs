//! What an open project changes about what the application reads: its copies first.
//!
//! ⚠ **Read-only.** A project's `vfs` folder is read ahead of the overlay and
//! the install; nothing here copies a file into it, writes to `mods`, or asks
//! the edit gate anything.

use std::path::PathBuf;

use or_title::FileDevice;
use or_title::FolderDevice;

use super::keys::gta_install_root_from_prefs;
use super::project::shadow_root;
use super::texture_resolution::{stem_missing_textures, wanted_dictionaries};
use super::AppState;

impl AppState {
    /// The open project's `vfs` folder, when there is a project and it has one.
    pub fn project_shadow_root(&self) -> Option<PathBuf> {
        let root = shadow_root(self.project_path.as_deref()?);
        root.is_dir().then_some(root)
    }

    /// Re-read what the install supplies, through whichever project is now open.
    ///
    /// ⚠ **The re-read is what makes it live.** The clip-region table is
    /// built once from the install, so a project whose copy is only consulted
    /// on the next launch is one a user concludes does nothing.
    pub(super) fn reread_through_project(&mut self) {
        self.textures.attempted_project.clear();
        if !self.keys.has_keys() {
            return;
        }
        let Some(install_root) = gta_install_root_from_prefs(&self.prefs) else {
            return;
        };
        let shadow = self.project_shadow_root();
        self.install.clip_regions.start_load(
            install_root,
            self.keys.provider(),
            self.prefs.mount_options(),
            shadow,
        );
    }

    /// Files in the project's `vfs` folder that could serve a drawable called `stem`, best first.
    ///
    /// ⚠ By name, anywhere in the folder: the shadow mirrors the VFS, and a
    /// drawable does not say which archive its dictionary lives in.
    pub fn project_texture_candidates(&self, stem: &str) -> Vec<PathBuf> {
        let Some(root) = self.project_shadow_root() else {
            return Vec::new();
        };
        let mut files = FolderDevice::new(&root).walk().unwrap_or_default();
        files.sort_by_key(|f| f.to_ascii_lowercase());
        let mut out = Vec::new();
        for want in wanted_dictionaries(stem) {
            for file in &files {
                let leaf = file.rsplit('/').next().unwrap_or(file);
                if leaf.eq_ignore_ascii_case(&want) {
                    out.push(root.join(file));
                }
            }
        }
        out
    }

    /// Open the project's copy of a dictionary the active drawable is missing textures from.
    pub fn try_open_texture_from_project(&mut self) -> bool {
        if self.project_shadow_root().is_none() {
            return false;
        }
        let Some((doc_id, stem)) = stem_missing_textures(self) else {
            return false;
        };
        if !self.textures.attempted_project.insert(doc_id) {
            return false;
        }
        for path in self.project_texture_candidates(&stem) {
            if self.open_texture_dictionary_file(&path) {
                return true;
            }
        }
        false
    }

    /// Open the dictionary the active model is drawn with, best source first; whether one opened.
    ///
    /// ⚠ **The project outranks the archive sibling.** The sibling is the
    /// game's copy of the same dictionary, and a project exists to be read in
    /// preference to it.
    pub fn try_open_missing_textures(&mut self) -> bool {
        self.ensure_garment_dressed()
            || self.try_open_texture_from_project()
            || self.try_auto_open_texture_sibling()
            || self.try_auto_open_shared_dictionary()
            || self.try_open_texture_from_search_paths()
            || self.try_open_texture_pack()
            || self.try_open_texture_dictionary()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::document::{DocPayload, Document, DocumentId};
    use super::*;

    fn open(state: &mut AppState, path: &Path) -> DocumentId {
        let id = DocumentId(state.documents.len() as u64 + 1);
        state.documents.push(Document::new(
            id,
            Some(path.to_path_buf()),
            DocPayload::Resource(or_io::Asset::DrawableDict(Default::default())),
        ));
        id
    }

    #[test]
    fn a_member_with_unsaved_edits_is_not_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = AppState::new();
        let a = dir.path().join("a.ydr");
        let id = open(&mut state, &a);
        state
            .save_project_to(dir.path().join("p.openrage-proj"))
            .unwrap();
        state.document_mut(id).unwrap().mark_edited();

        assert!(!state.remove_from_project(&a));
        assert!(state.document(id).is_some());
        assert!(!state.project_carried.changed);
    }
}
