//! Cohesive sub-state structs owned by [`super::AppState`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use super::clip_regions::ClipRegionsController;
use super::closing::PendingClose;
use super::compare::Comparisons;
use super::convert::Conversions;
use super::defrag_job::DefragJobs;
use super::delete_prompt::PendingDelete;
use super::dependencies::Dependencies;
use super::dlc_pack::DlcPacks;
use super::expander::ExpansionWorker;
use super::extract_job::{ExtractJobs, PendingExportFixes};
use super::file_index::FileIndex;
use super::file_io::SaveJob;
use super::file_watcher::FileWatcher;
use super::frame_stats::FrameStats;
use super::game_discovery::DiscoveryWorker;
use super::game_pack::GamePackController;
use super::gltf::Interchange;
use super::gta6::{
    anim::{gta6_clip_finding, gta6_set_finding},
    particles::gta6_particle_models,
    physics::gta6_navmesh,
    textures::{gta6_texture_index, gta6_texture_naming},
    world::gta6_map,
};
use super::keys::KeysController;
use super::materials_palette::MaterialsPaletteController;
use super::mod_manager::ModManager;
use super::name_index::NameIndex;
use super::overlay_copy::OverlayCopy;
use super::overlay_loader::OverlayLoaderChecks;
use super::pending_prompts::{PendingEnhancedOpen, PendingRetailEditPrompt};
use super::prefs::{Game, Prefs};
use super::preview_scene::AnimSession;
use super::reference_names::{InstallInteriors, InstallTables};
use super::save_destination::SaveDestinationChoice;
use super::search_session::{SearchQuery, SearchSession};
use super::shader_defs::ShaderDefsController;
use super::texture_cache::TextureCache;
use super::texture_resolution::{AttachedDictionary, TextureResolutionReport};
use super::vfs_session::VfsSession;
use super::{DocumentId, LoadResult};
use or_title::KnownArchiveNames;

/// Modal error window state on [`super::AppState`].
#[derive(Default)]
pub struct ErrorDialog {
    pub show: bool,
    /// The operation that failed, as the error window's title names it, and the file when it was an open.
    pub title: String,
    /// What the reader said, which the window keeps for its details.
    pub message: String,
    /// One plain sentence in place of `message`, for an open that failed.
    pub plain: Option<String>,
}

impl ErrorDialog {
    /// Open the error dialog with a title and detailed message.
    pub fn open(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.title = title.into();
        self.message = message.into();
        self.plain = None;
        self.show = true;
    }

    /// Open the error dialog with a plain-language summary alongside the detailed message.
    pub fn open_plain(
        &mut self,
        title: impl Into<String>,
        plain: Option<String>,
        message: impl Into<String>,
    ) {
        self.title = title.into();
        self.message = message.into();
        self.plain = plain;
        self.show = true;
    }

    /// Hide the error dialog and clear its message state.
    pub fn dismiss(&mut self) {
        self.show = false;
        self.message.clear();
        self.plain = None;
    }

    /// Whether the error dialog is currently open.
    pub fn is_open(&self) -> bool {
        self.show
    }
}

/// Interactive confirmation and conflict prompts waiting on user answers.
#[derive(Default)]
pub struct PendingPrompts {
    /// A delete in the archive tree waiting on its answer.
    pub delete: Option<PendingDelete>,
    pub retail_edit_session_allow: bool,
    pub retail_edit: Option<PendingRetailEditPrompt>,
    /// A write the edit mode refused, offering to change the mode until answered.
    pub refused_write: Option<PathBuf>,
    /// An export waiting on whether to apply OpenRage's export fixes.
    pub export_fixes: Option<PendingExportFixes>,
    /// The answer a drag out asked for, held for the next drag out.
    pub drag_out_fixes: Option<bool>,
    pub enhanced_open: Option<PendingEnhancedOpen>,
    /// A save of an archive entry waiting on where it goes.
    pub save_destination: Option<SaveDestinationChoice>,
    /// A close waiting on whether to save what it would drop.
    pub close: Option<PendingClose>,
    /// Files that changed on disk while they hold unsaved edits, waiting on whether to reload.
    pub reload_conflicts: Vec<PathBuf>,
}

/// Decoded texture cache, attached/pinned dictionaries, automatic lookup tracking and report.
pub struct TextureResolutionState {
    pub cache: TextureCache,
    pub pinned_docs: HashMap<DocumentId, Vec<DocumentId>>,
    pub auto_opened_docs: HashSet<DocumentId>,
    pub attached_docs: Vec<AttachedDictionary>,
    pub attempted_siblings: HashSet<DocumentId>,
    pub attempted_shared: HashSet<(DocumentId, &'static str)>,
    pub attempted_search_paths: HashSet<DocumentId>,
    pub attempted_project: HashSet<DocumentId>,
    pub report: TextureResolutionReport,
}

impl TextureResolutionState {
    pub fn new(cache_budget: usize) -> Self {
        Self {
            cache: TextureCache::new(cache_budget),
            pinned_docs: HashMap::new(),
            auto_opened_docs: HashSet::new(),
            attached_docs: Vec::new(),
            attempted_siblings: HashSet::new(),
            attempted_shared: HashSet::new(),
            attempted_search_paths: HashSet::new(),
            attempted_project: HashSet::new(),
            report: TextureResolutionReport::default(),
        }
    }

    /// Clear cached textures, pins, attachments, search attempts and report entries for `doc_id`.
    pub fn clear_for_document(&mut self, doc_id: DocumentId) {
        self.cache.forget_document(doc_id);
        self.pinned_docs.remove(&doc_id);
        self.pinned_docs.retain(|_, pins| {
            pins.retain(|pinned| *pinned != doc_id);
            !pins.is_empty()
        });
        self.auto_opened_docs.remove(&doc_id);
        self.attached_docs
            .retain(|attached| attached.document != doc_id);
        self.attempted_siblings.remove(&doc_id);
        self.attempted_shared.retain(|(doc, _)| *doc != doc_id);
        self.attempted_search_paths.remove(&doc_id);
        self.attempted_project.remove(&doc_id);
        if self.report.document == Some(doc_id) {
            self.report = TextureResolutionReport::default();
        }
    }

    /// Allow automatic texture dictionary lookups to retry after attachments change.
    pub fn clear_automatic_attempts(&mut self) {
        self.attempted_siblings.clear();
        self.attempted_shared.clear();
        self.attempted_search_paths.clear();
    }
}

/// Background GTA VI lookup and search sessions owned by [`super::AppState`].
#[derive(Default)]
pub(super) struct Gta6Finders {
    pub(super) texture_naming: Vec<gta6_texture_naming::TextureNaming>,
    pub(super) texture_packs: gta6_texture_index::PackIndex,
    pub(super) set_finding: Vec<gta6_set_finding::SetFinding>,
    pub(super) clip_finding: Option<gta6_clip_finding::ClipFinding>,
    pub(super) particle_model_finding: Option<gta6_particle_models::ModelFinding>,
    pub(super) map_search: Vec<gta6_map::ArchetypeSearch>,
    pub(super) neighbour_search: Option<gta6_navmesh::Search>,
}

/// Asynchronous document load/save channels and on-disk reload watcher.
#[derive(Default)]
pub(super) struct DocumentIoQueue {
    /// The file being opened, and where its result arrives.
    pub(super) load_receiver: Option<(PathBuf, Receiver<LoadResult>)>,
    pub(super) pending_loads: VecDeque<PathBuf>,
    pub(super) batch_loading: bool,
    pub(super) save_receiver: Option<SaveJob>,
    pub(super) file_watcher: FileWatcher,
}

impl DocumentIoQueue {
    pub(super) fn has_active_or_queued_loads(&self) -> bool {
        !self.pending_loads.is_empty() || self.load_receiver.is_some()
    }
}

/// Per-frame CPU and GPU timing and memory telemetry.
#[derive(Default)]
pub struct FrameTelemetry {
    pub frame_stats: FrameStats,
    /// What the viewport holds on the GPU, as the render bridge last published it.
    pub gpu_usage: crate::render::gpu_budget::GpuUsage,
    /// The stages of the last viewport frame the device timed, each with its milliseconds; none where it cannot time them.
    pub gpu_stages: Vec<(&'static str, f32)>,
}

/// Animation playback session, pose edits and transport clock.
pub struct AnimationState {
    pub session: AnimSession,
    pub edits: or_anim::PoseEdits,
    pub transport: or_transport::Transport,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self {
            session: AnimSession::default(),
            edits: or_anim::PoseEdits::new(),
            transport: or_transport::Transport::default(),
        }
    }
}

/// Reference tables, palettes, indices and shader assets derived from the active install.
pub struct InstallReferenceData {
    pub materials_palette: MaterialsPaletteController,
    pub clip_regions: ClipRegionsController,
    pub name_index: NameIndex,
    pub interiors: InstallInteriors,
    pub game_tables: InstallTables,
    pub known_archive_names: KnownArchiveNames,
    /// The game's shaders as a SPIR-V pack, which a helper program bakes.
    pub game_pack: GamePackController,
    pub shader_defs: ShaderDefsController,
}

impl InstallReferenceData {
    pub(super) fn from_install(
        install_root: Option<&Path>,
        keys: &KeysController,
        prefs: &Prefs,
    ) -> Self {
        let mut materials_palette = MaterialsPaletteController::default();
        let mut clip_regions = ClipRegionsController::default();
        let game_pack = GamePackController::aimed(install_root);
        let mut shader_defs = ShaderDefsController::default();
        shader_defs.start_staged();
        if let Some(root) = install_root {
            if keys.has_keys() {
                materials_palette.start_load(root.to_path_buf(), keys.provider());
                clip_regions.start_load(
                    root.to_path_buf(),
                    keys.provider(),
                    prefs.mount_options(),
                    None,
                );
            }
        }
        Self {
            materials_palette,
            clip_regions,
            name_index: NameIndex::new(),
            interiors: InstallInteriors::default(),
            game_tables: InstallTables::default(),
            known_archive_names: KnownArchiveNames::with_stock(),
            game_pack,
            shader_defs,
        }
    }
}

/// Background worker controllers owned by [`super::AppState`].
pub struct BackgroundControllers {
    pub discovery: DiscoveryWorker,
    pub extract_jobs: ExtractJobs,
    pub defrag: DefragJobs,
    pub convert: Conversions,
    pub dlc_pack: DlcPacks,
    pub mod_manager: ModManager,
    pub gltf: Interchange,
    pub dependencies: Dependencies,
    pub compare: Comparisons,
    pub overlay_copy: OverlayCopy,
    pub overlay_loader: OverlayLoaderChecks,
    pub expander: ExpansionWorker,
}

impl BackgroundControllers {
    pub(super) fn spawn(known_game_paths: Vec<(Game, PathBuf)>) -> Self {
        Self {
            discovery: DiscoveryWorker::spawn(known_game_paths),
            extract_jobs: ExtractJobs::default(),
            defrag: DefragJobs::default(),
            convert: Conversions::default(),
            dlc_pack: DlcPacks::default(),
            mod_manager: ModManager::default(),
            gltf: Interchange::default(),
            dependencies: Dependencies::default(),
            compare: Comparisons::default(),
            overlay_copy: OverlayCopy::default(),
            overlay_loader: OverlayLoaderChecks::default(),
            expander: ExpansionWorker::default(),
        }
    }
}

/// Search query, session, deep-find VFS and archive file index.
#[derive(Default)]
pub struct SearchState {
    pub session: SearchSession,
    pub query: SearchQuery,
    pub deep: VfsSession,
    pub file_index: FileIndex,
}
