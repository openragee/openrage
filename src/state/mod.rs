mod animation_session;
mod app_clusters;
pub mod asi_manager;
pub mod batch;
pub mod bone_numbers;
pub mod capabilities;
mod clip_regions;
pub mod clipboard;
mod closing;
pub(crate) mod cloth_helpers;
mod clothing;
pub mod compare;
pub mod convert;
mod convert_words;
pub mod cutscene;
pub mod dds_document;
pub mod defrag_job;
pub mod delete_prompt;
pub mod dependencies;
pub mod dlc_pack;
mod document;
mod document_io;
pub mod drivers;
mod edit_history;
pub mod entry_preview;
mod expander;
pub mod explorer;
pub mod extract_job;
pub mod extract_planning;
pub mod file_index;
pub(crate) mod file_io;
pub mod file_watcher;
pub mod files_view;
pub mod format_handlers;
pub mod frame_stats;
pub mod front_door;
pub mod game_discovery;
mod game_pack;
pub mod gltf;
pub(crate) mod gta6;
pub(crate) use gta6::anim::{
    gta6_anim_edit, gta6_anim_keys, gta6_anim_play, gta6_bone_edit, gta6_clip_finding,
    gta6_entry_skeletons, gta6_expression_edit, gta6_face, gta6_filter_edit, gta6_filter_entries,
    gta6_set_finding,
};
pub(crate) use gta6::audio::{gta6_audio_links, gta6_dialogue, gta6_text};
pub(crate) use gta6::bodies::{
    gta6_meta_save, gta6_other_bodies, gta6_other_bodies_save, gta6_resource, gta6_resource_save,
    gta6_save,
};
pub(crate) use gta6::drawable::{
    gta6_constant_types, gta6_edit, gta6_effect_facts, gta6_effects, gta6_export, gta6_fragment,
    gta6_fragment_records, gta6_gltf_import, gta6_head, gta6_material_declared,
    gta6_material_layout, gta6_morph, gta6_selected, gta6_shaders, gta6_summaries,
    gta6_weapon_parts,
};
pub(crate) use gta6::install::{
    gta6_first_entry, gta6_install_harvest, gta6_install_scan, gta6_key_words, gta6_learned_names,
    gta6_name_pool, gta6_names, gta6_object_trees, gta6_small, gta_vi,
};
pub(crate) use gta6::modding as gta6_modding;
pub(crate) use gta6::particles::{gta6_particle_models, gta6_particles, gta6_particles_save};
pub(crate) use gta6::physics::{
    gta6_bound, gta6_collision_edit, gta6_navmesh, gta6_navmesh_delete, gta6_navmesh_edit,
    gta6_physics_edit,
};
pub(crate) use gta6::textures::{
    gta6_dictionary_index, gta6_dictionary_write, gta6_embedded_edit, gta6_texture_index,
    gta6_texture_naming, gta6_textures,
};
pub use gta6::world::gta6_world_fits::{Fit as WorldFit, WorldFits};
pub(crate) use gta6::world::{gta6_map, gta6_map_edit, gta6_world, gta6_world_edit};
pub mod install_journal;
mod install_lifecycle;
pub mod jobs;
mod keys;
pub mod kinds;
mod load_error;
mod materials_palette;
mod media_playback;
pub mod memory;
pub(crate) mod meta_edit;
pub mod mod_manager;
pub mod models;
mod move_network;
pub mod name_index;
pub mod navigation;
mod navmesh_edit;
pub mod os_drop;
pub mod overlay_copy;
pub mod overlay_loader;
pub mod overlay_refresh;
pub mod pack_edit;
pub mod panel_ids;
pub mod panel_state;
pub(crate) mod particle_target;
mod particle_textures;
pub mod payload_handlers;
mod pending_prompts;
mod photo_documents;
pub use photo_documents::Gta6Model;
pub(crate) use photo_documents::{gta6_models, gta6_models_and_kits};
pub mod plugins;
pub mod prefs;
pub mod presets;
pub mod preview_scene;
mod project;
mod project_io;
mod project_shadow;
pub mod reference_names;
mod reload_open_file;
pub mod retail;
pub mod rpf;
pub use rpf::rpf9_scan;
pub(crate) use rpf::{
    rpf9_counted_names, rpf9_kept, rpf9_list, rpf_archive_open, rpf_node, rpf_session, rpf_undo,
};
pub mod save_destination;
mod scaleform;
pub mod search_index;
pub mod search_session;
mod selection;
pub mod selection_lookup;
mod shader_defs;
pub mod sim;
pub mod sinks;
mod sky_textures;
mod source_textures;
mod tabs;
mod texture_cache;
pub mod texture_edit;
pub mod texture_resolution;
mod texture_tiles;
pub mod textures;
pub mod toasts;
pub mod ttpf_document;
mod undo;
pub mod updater;
pub mod vfs_session;
mod viewport_camera;
pub mod workbench;
pub mod workspace;
pub mod world_session;

pub use app_clusters::{
    AnimationState, BackgroundControllers, ErrorDialog, FrameTelemetry, InstallReferenceData,
    PendingPrompts, SearchState, TextureResolutionState,
};
use app_clusters::{DocumentIoQueue, Gta6Finders};

pub use clip_regions::ClipRegionsLoadResult;
pub use closing::{AfterClose, CloseAnswer};
pub use clothing::{Clothing, ClothingVariant};
pub use document::{
    drawable_mut, enhanced_drawable_mut, enhanced_drawables_of, gta6_script,
    meta_names_from_the_text, meta_schema, name_table_text, natives_dir, ArchiveId, BaselineValue,
    DatTable, DocPayload, Document, DocumentId, DocumentKind, DocumentStrings, FxcDocument,
    Gta6ScriptDocument, HexDocument, LoadingState, MaterialAddress, MaterialBaseline, MetaDocument,
    RelDocument, ResourceImage, RpfNodeId, ScriptDocument, Slot, TextDocument,
    STRING_NAMES_NEED_KEYS,
};
pub(crate) use document::{hash_name_or_text, hash_text_name, meta_text_name};
pub use document_io::{described_root, never_written};
use document_io::{empty_file_bytes_for_kind, empty_payload_for_kind, unique_child_name};
pub use edit_history::{Change, ClipFieldSnapshot, EditDirection, EditHistory, Swap};
pub use expander::{
    DiskScanItem, ExpansionRequest, ExpansionResult, ResolvedArchive, WorkerArchiveSource,
};
pub use extract_job::{PendingExportFixes, TypeFilter};
pub use game_pack::GamePackStatus;
pub use keys::{
    apply_successful_extraction, gta_install_root_from_prefs, rpf_needs_keys, ExtractionResult,
    KeysController,
};
pub use materials_palette::{MaterialPaletteLoadResult, MaterialPaletteStatus};
pub use meta_edit::MetaEdit;
pub use models::{DocumentModel, ModelListing};
pub use or_title::format_recovery_hint;
pub(crate) use pending_prompts::retail_pending_message;
pub(in crate::state) use pending_prompts::RetailGuard;
pub use pending_prompts::{
    EnhancedOpenDecision, GateOutcome, PendingEnhancedOpen, PendingRetailEdit,
    PendingRetailEditPrompt, RetailEditDecision,
};
#[cfg(test)]
pub use prefs::{config_root, load_prefs_from, real_config_root, save_prefs_to};
pub use prefs::{
    load_prefs, save_prefs, AppearancePrefs, EditMode, ExportFixes, FontChoice, Game,
    PersistedBinding, Prefs, RecentFile, RpfOutputMode, ThemeChoice, ViewportPrefs,
    DEFAULT_GPU_TEXTURE_MIB,
};
pub use preview_scene::{MeshSource, PreviewScene, SkeletonSource};
pub use project::{ProjectDocument, PROJECT_EXTENSION};
pub use rpf::rpf_node::{ArchiveSource, RpfNodeBacking, RpfSessionNode, RpfSessionNodeKind};
pub use rpf::rpf_session::{RpfDocument, RpfEditSession, RpfEntryBinding};
pub use selection::{DictPart, Selection, SelectionKey, YptDomainKind};
pub use shader_defs::ShaderDefsStatus;
pub use texture_cache::{CachedTexture, DEFAULT_BUDGET_MIB};
pub use texture_resolution::TextureResolutionReport;
pub use texture_tiles::Tile;
pub use textures::{DocumentTexture, TextureListing, TextureResolution, TextureSource};
pub use toasts::{ToastType, Toasts};
pub use workspace::Workspace;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use crate::ui::dock::WorkspaceDocks;

#[allow(clippy::large_enum_variant)]
pub enum LoadResult {
    Success {
        path: PathBuf,
        payload: DocPayload,
        binding: Option<RpfEntryBinding>,
        resource: Option<Arc<document::ResourceImage>>,
    },
    Error {
        path: PathBuf,
        message: String,
    },
}

pub enum SaveResult {
    Success {
        doc_id: DocumentId,
        path: PathBuf,
        /// The step of its history the document stood at when the save took it.
        at: u64,
    },
    Error {
        message: String,
    },
    /// Stopped before its write began, so the file is as it was.
    Stopped,
}

pub struct AppState {
    pub documents: Vec<Document>,
    pub active_document: Option<DocumentId>,
    pub active_workspace: Workspace,
    pub workspace_docks: WorkspaceDocks,
    pub selection: Selection,
    pub records_selected: presets::RecordSelection,
    pub presets: presets::PresetLibrary,
    pub textures: TextureResolutionState,
    pub clothing: Clothing,
    pub closed_documents: Vec<DocumentId>,
    pub prefs: Prefs,
    pub project_path: Option<PathBuf>,
    pub project_carried: project::Carried,
    pub workbench: workbench::Workbench,
    /// The session of the world the World screen shows.
    pub world: world_session::Held,
    pub front_door: front_door::FrontDoor,
    pub loading: LoadingState,
    io_queue: DocumentIoQueue,
    pub error_dialog: ErrorDialog,
    pub toasts: Toasts,
    pub keys: KeysController,
    pub install: InstallReferenceData,
    pub find: SearchState,
    pub navigation: navigation::Navigation,
    pub tabs: tabs::Tabs,
    pub panels: panel_state::PanelStore,
    pub plugins: plugins::PluginSession,
    pub preview_scene: PreviewScene,
    pub cameras: viewport_camera::DocumentCameras,
    pub animation: AnimationState,
    pub last_window_title: String,
    pub perf: FrameTelemetry,
    next_doc_id: AtomicU64,
    pub bg: BackgroundControllers,
    gta6_finders: Gta6Finders,
    pub(crate) gta6: gta6::session::Gta6Session,
    /// The GTA VI character the Characters panel puts together from outfit kits.
    pub(crate) characters: gta6::characters::CharacterSession,
    pub jobs: jobs::JobLog,
    /// The daily check for a newer release, its notice and its install.
    pub updater: updater::Updater,
    pub prompts: PendingPrompts,
    /// Set once an exit's close has gone ahead; the editor loop exits on it.
    pub should_exit: bool,
    /// Counts the recooks that read an open tab again; what is drawn from another tab's file, as a model is from its dictionary, is built again when it moves.
    pub recooked: u64,
    pub sim: sim::SimSession,
    pub drivers: drivers::Drivers,
    pub audio: crate::audio::AudioOut,
}

/// Reads the languages, with the `.po` files of the configuration's `languages` folder laid over the built-in ones.
pub(crate) fn read_the_languages() {
    crate::i18n::init(
        prefs::config_root()
            .map(|root| root.join("languages"))
            .as_deref(),
    );
}

impl AppState {
    pub fn new() -> Self {
        Self::from_prefs(load_prefs())
    }

    /// The state a launch reading `prefs` starts with.
    pub fn from_prefs(prefs: Prefs) -> Self {
        read_the_languages();
        crate::i18n::apply(prefs.language.as_deref());
        let mut keys = KeysController::default();
        keys.try_load_cached(&prefs);
        let install_root = gta_install_root_from_prefs(&prefs);
        let install = InstallReferenceData::from_install(install_root.as_deref(), &keys, &prefs);
        let known_game_paths: Vec<(Game, PathBuf)> = Game::all()
            .filter_map(|g| prefs.game_paths.get(g).cloned().map(|p| (g, p)))
            .collect();
        let workspace_docks = WorkspaceDocks::restored(&prefs.dock_layouts);
        // ⚠ No project is open at launch, and the Project workspace is offered only while one is.
        let active_workspace = Some(crate::ui::dock_layout::restored_workspace(
            &prefs.dock_layouts,
        ))
        .filter(|ws| !ws.needs_a_project())
        .unwrap_or_default();
        let drivers = drivers::Drivers::restored(&prefs.viewport);
        let preview_scene = PreviewScene::restored(&prefs);
        if let Some(game) = prefs.active_game {
            crate::diagnostics::crash::note_edition(game.generation().edition_label());
        }
        let textures = TextureResolutionState::new(prefs.texture_cache_budget());
        let mut state = Self {
            documents: Vec::new(),
            active_document: None,
            active_workspace,
            workspace_docks,
            selection: Selection::default(),
            records_selected: Default::default(),
            presets: Default::default(),
            textures,
            clothing: Clothing::default(),
            closed_documents: Vec::new(),
            prefs,
            project_path: None,
            project_carried: Default::default(),
            workbench: Default::default(),
            world: Default::default(),
            front_door: Default::default(),
            loading: LoadingState::Idle,
            io_queue: DocumentIoQueue::default(),
            error_dialog: ErrorDialog::default(),
            toasts: Toasts::default(),
            keys,
            install,
            find: SearchState::default(),
            navigation: navigation::Navigation::default(),
            tabs: tabs::Tabs::default(),
            panels: Default::default(),
            plugins: Default::default(),
            preview_scene,
            cameras: Default::default(),
            animation: AnimationState::default(),
            last_window_title: String::new(),
            perf: FrameTelemetry::default(),
            next_doc_id: AtomicU64::new(1),
            bg: BackgroundControllers::spawn(known_game_paths),
            gta6_finders: Gta6Finders::default(),
            gta6: gta6::session::Gta6Session::default(),
            characters: Default::default(),
            jobs: jobs::JobLog::default(),
            updater: updater::Updater::default(),
            prompts: PendingPrompts::default(),
            should_exit: false,
            recooked: 0,
            sim: sim::SimSession::default(),
            drivers,
            audio: crate::audio::AudioOut::default(),
        };
        if let Some(root) = state
            .prefs
            .active_game_root()
            .cloned()
            .or_else(|| gta_install_root_from_prefs(&state.prefs))
        {
            let game = state.prefs.active_game.unwrap_or(Game::GtaVLegacy);
            if let Some(why) = gta_vi::refused_install(game, &root) {
                state.show_error_toast(why);
            } else if root.is_dir() {
                let install = state.open_game_root(root);
                state.set_active_document(install);
            }
        }
        state.maybe_start_name_scan();
        state.check_overlay_staleness();
        state.maybe_auto_extract_keys();
        state
    }

    /// Mount the install at `install_root` in place of any other, and return its document.
    pub fn open_game_root(&mut self, install_root: PathBuf) -> DocumentId {
        if let Some(existing) = self
            .documents
            .iter()
            .find(|d| d.kind() == DocumentKind::GameRoot)
        {
            if existing.path.as_deref() == Some(install_root.as_path()) {
                return existing.id;
            }
        }
        self.documents
            .retain(|d| d.kind() != DocumentKind::GameRoot);

        let doc = RpfDocument::new_game_root(install_root.clone(), self.keys.provider());
        let id = self.alloc_doc_id();
        let document = Document::new_game_root(id, install_root, doc);
        let root_node = match &document.payload {
            DocPayload::Rpf(rpf) => rpf.session.root_id(),
            _ => RpfNodeId(0),
        };
        self.documents.insert(0, document);
        self.request_expand(id, root_node);
        id
    }

    pub fn open_folder(&mut self, folder: PathBuf) {
        if !folder.is_dir() {
            self.show_error_toast(format!(
                "Folder not found or not a directory: {}",
                folder.display()
            ));
            return;
        }
        if let Some(existing) = self.documents.iter().find(|d| {
            d.kind() == DocumentKind::Folder && d.path.as_deref() == Some(folder.as_path())
        }) {
            let id = existing.id;
            self.set_active_document(id);
            return;
        }

        let doc = RpfDocument::new_folder(folder.clone(), self.keys.provider());
        let id = self.alloc_doc_id();
        let document = Document::new_folder(id, folder.clone(), doc);
        let root_node = match &document.payload {
            DocPayload::Rpf(rpf) => rpf.session.root_id(),
            _ => RpfNodeId(0),
        };
        let insert_at = self
            .documents
            .iter()
            .position(|d| d.kind() != DocumentKind::GameRoot)
            .unwrap_or(self.documents.len());
        self.documents.insert(insert_at, document);
        self.set_active_document(id);
        self.request_expand(id, root_node);
        // ⚠ A game's folder is never made a project, and the banner reads no disk to tell: decided here, once.
        if or_title::game::registry::detect(&folder).is_some() {
            self.decline_adoption(&folder);
        }
        match gta_vi::plain_folder_note(&self.gta6.rpf9, &folder) {
            Some((note, true)) => self.show_warning_toast(note),
            Some((note, false)) => self.show_info_toast(note),
            None => self.show_toast("Folder opened"),
        }
        self.prefs.touch_recent_folder(folder);
        save_prefs(&self.prefs);
    }

    pub fn tick_frame_stats(&mut self) {
        self.perf.frame_stats.tick();
    }

    /// Store the texture cache budget, save it, and evict down to it at once.
    pub fn set_texture_cache_budget_mib(&mut self, mib: u32) {
        self.prefs.texture_cache_mib = mib;
        self.textures
            .cache
            .set_budget(self.prefs.texture_cache_budget());
        save_prefs(&self.prefs);
    }

    /// Store the viewport's GPU texture budget and save it; the render bridge evicts down to it on its next frame.
    pub fn set_gpu_texture_budget_mib(&mut self, mib: u32) {
        self.prefs.gpu_texture_mib = mib;
        save_prefs(&self.prefs);
    }

    /// Store an appearance and save it; every window restyles on its next frame.
    pub fn set_appearance(&mut self, appearance: AppearancePrefs) {
        if self.prefs.appearance != appearance {
            self.prefs.appearance = appearance;
            save_prefs(&self.prefs);
        }
    }

    /// Store the interface language (none follows the system's own) and save it; the next frame draws in it.
    pub fn set_language(&mut self, code: Option<String>) {
        if self.prefs.language != code {
            self.prefs.language = code;
            save_prefs(&self.prefs);
        }
        crate::i18n::apply(self.prefs.language.as_deref());
        // The cards of the start page were said when they were read.
        self.front_door.cards.refresh();
        // The rows of the Project and Wardrobe say their kind in the language they were read in.
        self.workbench.want_scan();
    }

    /// Restyle at once without writing `prefs.json`, for a value still being dragged.
    pub fn preview_appearance(&mut self, appearance: AppearancePrefs) {
        self.prefs.appearance = appearance;
    }

    pub fn persist_appearance(&mut self) {
        save_prefs(&self.prefs);
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.loading, LoadingState::Loading | LoadingState::Saving)
    }

    fn alloc_doc_id(&self) -> DocumentId {
        DocumentId(self.next_doc_id.fetch_add(1, Ordering::Relaxed))
    }

    pub fn active_document(&self) -> Option<&Document> {
        let id = self.active_document?;
        self.documents.iter().find(|d| d.id == id)
    }

    pub fn tick_previews(&mut self) {
        let changed = self.io_queue.file_watcher.poll();
        for path in changed {
            self.reload_ypt_from_disk(&path, false);
        }

        match self.active_workspace {
            Workspace::Particle => self.tick_sim(),
            Workspace::Animation => self.tick_animation(),
            _ => {
                self.sim.last_built = None;
            }
        }
    }

    pub fn tick_sim(&mut self) {
        let Some(doc_id) = self.active_document else {
            self.sim.manager.clear_effect();
            self.sim.last_built = None;
            return;
        };
        let target = sim::SimSession::target_from_selection(self.selection.selected(doc_id));
        if !matches!(
            self.document(doc_id).map(|d| &d.payload),
            Some(DocPayload::Resource(or_io::Asset::Particles(_)))
        ) {
            self.sim.manager.clear_effect();
            self.sim.last_built = None;
            return;
        }
        if self.sim.needs_rebuild(doc_id, &target) {
            // Borrowed through the fields, not cloned: a clone copied the whole list each rebuild.
            let doc = self.documents.iter_mut().find(|d| d.id == doc_id);
            if let Some(doc) = doc {
                let unedited = (doc.history.at() == doc.history.base())
                    .then_some(doc.path.as_deref())
                    .flatten();
                if let DocPayload::Resource(or_io::Asset::Particles(asset)) = &mut doc.payload {
                    self.sim.rebuild(doc_id, asset, target, unedited);
                    self.give_gta6_domain_meshes(doc_id);
                }
            }
        }
        let dt = self.sim.step_real_dt();
        let start = std::time::Instant::now();
        self.drivers.apply_to_eff_with_pinned(&mut self.sim.manager);
        self.sim.manager.env.wind_velocity = self.drivers.weather.wind_velocity();
        self.sim.manager.wind_field = Some(std::sync::Arc::new(
            crate::state::drivers::weather::WeatherDrivenWindField::from_driver(
                &self.drivers.weather,
            ),
        ));
        self.sim.manager.wall_time_seconds += dt;
        self.sim
            .manager
            .set_collision_bvh(self.sim.collision_bvh.clone());
        self.sim.sinks.install(&mut self.sim.manager);
        self.sim.manager.tick(dt);
        self.sim.last_sim_ms = start.elapsed().as_secs_f32() * 1000.0;
    }
    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.iter().find(|d| d.id == id)
    }

    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.iter_mut().find(|d| d.id == id)
    }

    /// Before `next` comes in front: the workspace the document in front is left in comes back with its tab, so a model left in Model is not met in Texture because a dictionary was looked at since.
    fn remember_where_the_front_document_is_seen(&mut self, next: DocumentId) {
        let leaving = self.active_workspace;
        if let Some(left) = self.active_document.filter(|left| *left != next) {
            if let Some(doc) = self.document_mut(left) {
                doc.seen_in = Some(leaving);
            }
        }
    }

    pub fn set_active_document(&mut self, id: DocumentId) {
        self.remember_where_the_front_document_is_seen(id);
        if let Some(doc) = self.document(id) {
            let back = doc.seen_in.filter(|ws| ws.handles_kind(doc.kind()));
            if let Some(ws) = back {
                self.active_workspace = ws;
            } else if !self.active_workspace.handles_kind(doc.kind()) {
                self.active_workspace = Workspace::for_kind(doc.kind());
            }
            self.active_document = Some(id);
            self.hide_start_page();
        }
    }

    /// Close a tab without asking; an open project keeps its loose file as a member.
    fn discard_document(&mut self, id: DocumentId) {
        if let (Some(_), Some(doc)) = (&self.project_path, self.document(id)) {
            // ⚠ An archive entry's path is a display path no load can reopen.
            if let (Some(path), None, false) = (
                doc.path.clone(),
                doc.rpf_entry_binding,
                workbench::is_a_place(doc.kind()),
            ) {
                self.project_carried.member(&path, doc.kind());
            }
        }
        self.drop_document(id);
    }

    /// Close a document the app opened for itself, which joins no project.
    fn drop_document(&mut self, id: DocumentId) {
        let pos = match self.documents.iter().position(|d| d.id == id) {
            Some(p) => p,
            None => return,
        };
        let removed_binding = self.documents[pos].rpf_entry_binding;
        let cascaded_children: Vec<DocumentId> =
            if let DocPayload::Rpf(rpf) = &self.documents[pos].payload {
                rpf.entry_documents.values().copied().collect()
            } else {
                Vec::new()
            };

        self.documents.remove(pos);
        self.selection.forget(id);
        self.navigation.forget(id);
        self.textures.clear_for_document(id);
        self.closed_documents.push(id);
        self.sim.forget_doc(id);

        if let Some(binding) = removed_binding {
            if let Some(parent) = self.document_mut(binding.parent_doc_id) {
                if let DocPayload::Rpf(rpf) = &mut parent.payload {
                    rpf.entry_documents.remove(&binding.entry_id);
                }
            }
        }

        if self.active_document == Some(id) {
            self.active_document = self
                .documents
                .iter()
                .filter(|d| self.has_tab(d))
                .nth(pos.saturating_sub(1))
                .or_else(|| self.documents.iter().find(|d| self.has_tab(d)))
                .map(|d| d.id);
        }

        for child_id in cascaded_children {
            self.drop_document(child_id);
        }
        self.forget_clothing(id);
    }

    fn insert_document(
        &mut self,
        path: PathBuf,
        payload: DocPayload,
        binding: Option<RpfEntryBinding>,
        resource: Option<Arc<document::ResourceImage>>,
    ) -> DocumentId {
        let id = self.alloc_doc_id();
        let mut doc = Document::new(id, Some(path.clone()), payload)
            .with_rpf9(self.gta6.rpf9.clone())
            .with_resource(resource);
        doc.rpf_entry_binding = binding;
        if rpf9_scan::scanned_body(&path).is_some() {
            doc.read_only = Some(rpf9_scan::READ_ONLY_BODY);
        }
        let kind = doc.kind();
        self.install.name_index.absorb(&doc.payload);
        if let Some((names, keys)) =
            ttpf_document::texture_naming_work(&self.documents, &doc.payload)
        {
            (self.gta6_finders.texture_naming).push(gta6_texture_naming::TextureNaming::start(
                self.gta6.ttpf.clone(),
                names,
                keys,
            ));
        }
        if matches!(kind, DocumentKind::Ypt) {
            self.io_queue.file_watcher.watch(path.clone());
        }
        // A dictionary opens on its first entry: the viewport draws an entry only while it is selected.
        let first_entry = selection_lookup::ydd_first_entry_hash(&doc.payload);
        self.documents.push(doc);
        gta6_head::trim(&self.gta6.drawable, &self.documents);
        self.remember_where_the_front_document_is_seen(id);
        self.active_document = Some(id);
        self.hide_start_page();
        if let Some(hash) = first_entry {
            self.selection.select(id, SelectionKey::dict_entry(hash));
        }
        if !self.active_workspace.handles_kind(kind) {
            self.active_workspace = Workspace::for_kind(kind);
        }
        if let Some(binding) = binding {
            if let Some(parent) = self.document_mut(binding.parent_doc_id) {
                if let DocPayload::Rpf(rpf) = &mut parent.payload {
                    rpf.entry_documents.insert(binding.entry_id, id);
                }
            }
        }
        self.remember_recent(id);
        id
    }

    pub fn bump_sim_revision(&mut self) {
        self.sim.pending_rebuild = true;
    }

    pub fn set_weather_state(&mut self, state: drivers::WeatherState) -> bool {
        if self.drivers.weather.set_state(state) {
            self.sim.pending_rebuild = true;
            self.sim.manager.snapshots.clear();
            true
        } else {
            false
        }
    }

    pub fn any_dirty(&self) -> bool {
        self.documents.iter().any(|d| d.dirty)
    }

    pub fn new_empty_document(&mut self, kind: DocumentKind) -> DocumentId {
        // ⚠ The blank can be *absent* (`.fxc` is read-only), and an empty
        // text tab says so rather than a panic or a wrong file.
        let payload = empty_payload_for_kind(kind).unwrap_or_else(|| {
            tracing::warn!(
                kind = kind.label(),
                "a blank file of this format cannot be authored"
            );
            DocPayload::Text(document::TextDocument::empty())
        });

        let id = self.alloc_doc_id();
        let mut doc = Document::new(id, None, payload);
        // Untitled docs are "dirty" from creation so save dialogs surface
        // even if the user never edits — otherwise an explicit New + Save
        // would silently no-op.
        doc.mark_edited();
        doc.name = format!("Untitled.{}", kind.extension());
        let kind = doc.kind();
        self.documents.push(doc);
        self.active_document = Some(id);
        if !self.active_workspace.handles_kind(kind) {
            self.active_workspace = Workspace::for_kind(kind);
        }
        id
    }

    pub fn rpf_add_empty_file(
        &mut self,
        doc_id: DocumentId,
        parent_folder: RpfNodeId,
        kind: DocumentKind,
    ) -> Result<RpfNodeId, String> {
        let target = self.affected_disk_path(doc_id, parent_folder);
        self.gate_tree_edit(
            target.as_deref(),
            PendingRetailEdit::AddEmptyFile {
                doc_id,
                parent_folder,
                kind,
            },
            "add new file to",
        )?;
        self.rpf_add_empty_file_inner(doc_id, parent_folder, kind)
    }

    fn rpf_add_empty_file_inner(
        &mut self,
        doc_id: DocumentId,
        parent_folder: RpfNodeId,
        kind: DocumentKind,
    ) -> Result<RpfNodeId, String> {
        let bytes = empty_file_bytes_for_kind(kind)?;
        self.open_archive_row(doc_id, parent_folder)?;
        let doc = self
            .document(doc_id)
            .ok_or_else(|| format!("Document {doc_id} not found"))?;
        let DocPayload::Rpf(rpf) = &doc.payload else {
            return Err("Document is not an RPF".to_string());
        };
        let name = unique_child_name(&rpf.session, parent_folder, "untitled", kind.extension());
        self.add_file_to_row(doc_id, parent_folder, &name, bytes)
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
pub(crate) mod tests;
