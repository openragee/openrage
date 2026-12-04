//! The World screen's session: one world of one game's install, opened by the game the active
//! install is of, behind a seam the screen, its panel and the render bridge read it through.
//!
//! ⚠ A session is keyed by its game, its install and its options: another key drops the session
//! held and opens another, and two sessions share no state.
//!
//! ⚠ GTA VI's session is a shell over the owning `AppState`'s `gta6.world` viewer: its screen and
//! its bridge reach that viewer through `AppState.gta6.world`, and only what is asked here goes
//! through the seam.

use std::path::PathBuf;
use std::sync::Arc;

use or_renderer::FlyCamera;
use or_world::caps::WorldCaps;
use or_world::contract::{MapBody, OwnMap, WorldInstall};
use or_world::model::{AssetKey, Index, Instances, MapId, Texture, TextureAsk};
use or_world::pick::{Picked, Ray};
use or_world::sentence::Sentence;
use or_world::slots::{OptionId, OptionKind, OptionValue, WeatherKind};
use or_world::streaming::{NodeId, NodeState};

use super::prefs::{Game, Prefs};
use super::AppState;

pub mod driven;
pub mod gta6;
pub mod layers;
pub mod mesh;
#[cfg(test)]
pub(crate) mod tests;

pub use mesh::ArrivedModel;

/// What a session is of: all of it keys the session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorldKey {
    pub game: Game,
    pub install: PathBuf,
    /// What the title lets a person choose at open, each by its id, sorted.
    pub options: Vec<(OptionId, OptionValue)>,
}

/// Where a session stands between its opening and its world.
#[derive(Debug, Clone, PartialEq)]
pub enum Standing {
    /// Its index is being taken: how far, from 0 to 1.
    Opening(f32),
    /// It did not open, and why.
    Failed(String),
    Open,
}

/// What a world still waits for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Waiting {
    pub maps: usize,
    pub models: usize,
    pub textures: usize,
}

impl Waiting {
    pub fn any(&self) -> bool {
        self.maps + self.models + self.textures > 0
    }
}

/// What a selection holds that the plain pass does not draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Undrawn {
    /// The instances of a thing nothing says what draws, which would stand as a box.
    pub stand_ins: usize,
    /// The lists of instances of the maps loaded that are not laid out.
    pub lists: usize,
}

/// What a thing that could not be read is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Map,
    Model,
    Texture,
}

/// Why a thing could not be read.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    /// A sentence the catalogs hold.
    Said(Sentence),
    /// What the reader said, in its own words.
    Told(String),
    /// A sentence the catalogs hold, and what it is said of: a file and its reader's words.
    SaidOf(Sentence, String),
}

impl Reason {
    /// The reason in the language in use.
    pub fn shown(&self) -> String {
        match self {
            Self::Said(sentence) => crate::i18n::tr(sentence.key()).to_string(),
            Self::Told(text) => text.clone(),
            Self::SaidOf(sentence, of) => {
                let said = crate::i18n::tr(sentence.key());
                match of.is_empty() {
                    true => said.to_string(),
                    false => format!("{said} ({of})"),
                }
            }
        }
    }
}

/// How many things of one kind could not be read for one reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    pub kind: Kind,
    pub why: Reason,
    pub count: usize,
}

/// What a click of the World view came to.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Picking {
    /// Nothing was clicked yet, or what was picked was let go.
    #[default]
    Nothing,
    /// A click met nothing a person can pick, and why.
    Missed(Reason),
    /// What the last click met.
    Picked(Arc<Picked>),
}

impl Picking {
    /// What is picked.
    pub fn picked(&self) -> Option<&Picked> {
        match self {
            Self::Picked(picked) => Some(picked),
            Self::Nothing | Self::Missed(_) => None,
        }
    }
}

/// What a frame draws of a world: the instances a selection laid out, each naming its model.
#[derive(Clone, Default)]
pub struct Selection {
    /// Counted up whenever the instances changed.
    pub version: u64,
    pub instances: Instances,
    /// Whether a fade in time is under way.
    pub fading: bool,
    /// The maps the selection stands on, whose far lights a Shaded frame is lit by.
    pub bodies: Vec<Arc<dyn or_world::contract::MapBody>>,
    /// The key of each of [`Self::bodies`], which the node of an instance it laid names it by.
    pub body_keys: Vec<u64>,
}

/// What a session gives a frame, and what the frame tells it back: models and textures as plain data, with no type of a game.
pub trait WorldFeed {
    /// What tells this session from any other the device held data of.
    fn id(&self) -> u64;
    fn camera(&self) -> FlyCamera;
    /// The last selection, where one was made.
    fn selection(&self) -> Option<Arc<Selection>>;
    /// A model that arrived, or `None` for one that never will.
    fn take_model(&mut self) -> Option<(AssetKey, Option<ArrivedModel>)>;
    /// A texture that arrived, or `None` for one that never will.
    fn take_texture(&mut self) -> Option<(TextureAsk, Option<Texture>)>;
    /// Where `model` stands on the device: there, never to come, or let go and to be read again.
    fn tell(&mut self, model: AssetKey, stands: NodeState);
    /// The textures the frame waits for, each with how soon it is needed, in place of those asked before.
    fn want_textures(&mut self, asks: Vec<(f32, TextureAsk)>);
    /// The node a person picked, which the frame draws apart from the rest.
    fn picked_node(&self) -> Option<NodeId> {
        None
    }
    /// What the frame draws the picked node through, over where its body stands it: a drag not yet applied.
    fn picked_shift(&self) -> Option<glam::Mat4> {
        None
    }
}

/// What a place a probe answered stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbedBy {
    /// What the world draws along the ray.
    Drawn,
    /// The ground under the point ahead, by the world's own query.
    Ground,
    /// Nothing: the point ahead itself.
    Ahead,
}

/// Where a probe along a ray came to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probed {
    pub at: glam::Vec3,
    pub by: ProbedBy,
}

/// A map as an edit store holds it, which a session draws in place of the install's.
#[derive(Clone)]
pub struct LaidMap {
    pub body: Arc<dyn MapBody>,
    /// The row the store states of it, for a map the index has no row of.
    pub own: Option<OwnMap>,
}

/// A map as its document holds it, for a session to draw.
pub struct LaidTree<'a> {
    /// What tells this tree from any other the session drew of the document's path.
    pub revision: u64,
    pub tree: &'a or_io::meta::MetaInstance,
    /// The two sections the tree is written back as, where its document writes them: the body a session reads in place of the archive's.
    pub sections: &'a dyn Fn() -> Option<(Vec<u8>, Vec<u8>)>,
}

/// Document-backed edits of a world whose maps open as metadata documents (GTA VI).
pub trait DocumentWorldEdit {
    /// The document that holds what is picked, as the Map screen opens it, and the place of what is picked in it; `None` where nothing is picked and for a world whose maps the Map screen opens no document of.
    fn picked_document(&self) -> Option<(PathBuf, usize)>;
    /// Why what is picked takes no edit of a document, said before a document is opened for it.
    fn picked_takes_edits(&self) -> Result<(), Sentence>;
    /// The documents of the maps a removal of an entity of the map of the document at `path` renumbers, as the world's index states them: each map that names that map as a level-of-detail parent, and the map named `parent`; `None` where the world holds no index, or no row of that map.
    fn renumbered_with(&self, path: &std::path::Path, parent: Option<u32>) -> Option<Vec<PathBuf>>;
    /// The documents whose maps the session draws as their trees place them, each with the number its tree was drawn under; none for a world whose edits no document holds.
    fn laid_documents(&self) -> Vec<(PathBuf, u64)>;
    /// Draw the map of the document at `path` as its document holds it under the number `tree` gives, or as the install has it for `None`, and say what is picked of it again; why the map is drawn as the install has it instead, where what the document holds cannot be drawn.
    fn lay_document(
        &mut self,
        path: &std::path::Path,
        tree: Option<LaidTree<'_>>,
    ) -> Result<(), String>;
}

/// Capabilities of a contract-driven world session (weathers, layers, edit-store map overrides, probing).
pub trait DrivenWorldSession {
    /// The weathers the world is looked at under, the one it opened under first; none where its title names no weather.
    fn weathers(&self) -> Vec<WeatherKind>;
    /// The weather it is looked at under, by the title's name of it.
    fn weather(&self) -> u64;
    fn set_weather(&mut self, weather: u64);
    /// What the last selection holds that is not drawn.
    fn undrawn(&self) -> Undrawn;
    /// The layers of the world and what is shown of them; `None` for a session whose world states no layer.
    fn layers(&mut self) -> Option<&mut layers::Layers>;
    /// The opened world and its index, for an edit store to read; `None` until it is open and for a session that lends none.
    fn opened(&self) -> Option<Opened>;
    /// Draw each map of `bodies` as the body given for it in place of the install's, or as the install's again where none is given; a map of the store's own, which the index has no row of, is drawn while a body is given for it.
    fn lay(&mut self, bodies: Vec<(MapId, Option<LaidMap>)>);
    /// Say again what is picked, as the next selection draws it: an edit moved it or what stands for it.
    fn pick_again(&mut self);
    /// Select the node `node` once a selection draws it: what an edit just put in the world.
    fn pick_node(&mut self, node: NodeId);
    /// Ask where `ray` first meets what the world draws, else the ground under the point `ahead` metres along it, else that point: [`Self::probed`] answers, and the selection stays.
    fn probe(&mut self, ray: Ray, ahead: f32);
    /// The answer to the last [`Self::probe`], given once.
    fn probed(&mut self) -> Option<Probed>;
}

/// One world session, as the World screen, its panel and the bridge read it.
pub trait WorldSession {
    fn key(&self) -> &WorldKey;
    /// Take what the session's threads sent: called once a frame.
    fn poll(&mut self);
    fn standing(&self) -> Standing;
    /// What the world states it has; none of them until it is open.
    fn caps(&self) -> WorldCaps;
    /// What its title lets a person choose at open.
    fn option_kinds(&self) -> Vec<OptionKind>;
    fn camera(&self) -> FlyCamera;
    fn set_camera(&mut self, camera: FlyCamera);
    /// The hour of the day, from 0 and below 24.
    fn hour(&self) -> f32;
    fn set_hour(&mut self, hour: f32);
    fn waiting(&self) -> Waiting;
    /// What could not be read, each kind and reason once, the most first.
    fn unread(&self) -> Vec<Unread>;
    /// What the bridge's neutral path draws; `None` where the session draws through a path of its own.
    fn feed(&mut self) -> Option<&mut dyn WorldFeed>;
    /// Ask what stands first along `ray`: a later poll answers, and nothing is tested on the caller's thread.
    fn click(&mut self, ray: Ray);
    /// Let go of what was picked.
    fn clear_pick(&mut self);
    /// What the last click came to, as the last poll took it.
    fn picking(&self) -> Picking;
    /// Whether a click is still to be answered.
    fn pick_pending(&self) -> bool;
    /// Draw what is picked through `shift` over where its body stands it, or as its body stands it for `None`.
    fn shift_picked(&mut self, shift: Option<glam::Mat4>);
    /// Document-backed edit operations for a world whose maps open as metadata documents.
    fn document_edits(&self) -> Option<&dyn DocumentWorldEdit> {
        None
    }
    /// Mutable document-backed edit operations for a world whose maps open as metadata documents.
    fn document_edits_mut(&mut self) -> Option<&mut dyn DocumentWorldEdit> {
        None
    }
    /// Contract-driven session facet (weathers, layers, edit-store map overrides, probing).
    fn contract_session(&self) -> Option<&dyn DrivenWorldSession> {
        None
    }
    /// Mutable contract-driven session facet.
    fn contract_session_mut(&mut self) -> Option<&mut dyn DrivenWorldSession> {
        None
    }
}

/// An opened world with the index its maps are rows of.
pub type Opened = (Arc<dyn WorldInstall>, Arc<Index>);

/// The ray from `camera` through the place `across` and `down` a view of `aspect`, each from 0 at the left and the top to 1; `None` where the camera states no view.
pub fn ray_through(camera: &FlyCamera, aspect: f32, across: f32, down: f32) -> Option<Ray> {
    let to_world = camera.view_proj(aspect).inverse();
    // Any depth inside the view lies on the ray: halfway is far from both planes.
    let through = glam::Vec3::new(across * 2.0 - 1.0, 1.0 - down * 2.0, 0.5);
    let point = to_world.project_point3(through);
    Ray::along(camera.position, point - camera.position)
}

/// The session the World screen holds, and how many it has opened.
#[derive(Default)]
pub struct Held {
    pub(super) session: Option<Box<dyn WorldSession>>,
    /// What a person chose at open for each game, kept while the app runs.
    pub options: Vec<(Game, Vec<(OptionId, OptionValue)>)>,
    pub opened: u64,
    /// The session, by its count, and the project whose maps were last laid over its world.
    pub laid_for: Option<(u64, Option<PathBuf>)>,
    /// The maps a body of a project is laid over.
    pub laid: Vec<MapId>,
}

impl Held {
    /// The key of the session held.
    pub fn key(&self) -> Option<&WorldKey> {
        self.session.as_deref().map(WorldSession::key)
    }

    pub fn session(&mut self) -> Option<&mut (dyn WorldSession + 'static)> {
        self.session.as_deref_mut()
    }

    /// The session held, to read alone.
    pub fn peek(&self) -> Option<&(dyn WorldSession + 'static)> {
        self.session.as_deref()
    }

    /// The options chosen for `game`.
    pub fn options_of(&self, game: Game) -> Vec<(OptionId, OptionValue)> {
        let chosen = self.options.iter().find(|(of, _)| *of == game);
        chosen.map_or_else(Vec::new, |(_, options)| options.clone())
    }

    /// Choose `options` for `game`: the next frame opens its world with them.
    pub fn choose(&mut self, game: Game, mut options: Vec<(OptionId, OptionValue)>) {
        options.sort();
        self.options.retain(|(of, _)| *of != game);
        self.options.push((game, options));
    }

    /// Hold `session` in place of the one held.
    pub fn hold(&mut self, session: Box<dyn WorldSession>) {
        self.session = Some(session);
        self.opened += 1;
    }

    pub fn drop_session(&mut self) {
        self.session = None;
    }
}

/// The world the World screen shows under `prefs`: the active game's where a title opens a world of it and its folder stands, else the first GTA VI build's with a folder set.
pub fn wanted(prefs: &Prefs, held: &Held) -> Option<WorldKey> {
    let active = prefs.active_game.and_then(|game| {
        let opens = game.is_gta_vi() || or_world_registry::of_game(game).is_some();
        let install = prefs.game_paths.get(game)?;
        opens.then_some((game, install))
    });
    let (game, install) = active.or_else(|| super::gta_vi::install(prefs))?;
    install.is_dir().then(|| WorldKey {
        game,
        install: install.clone(),
        options: held.options_of(game),
    })
}

impl AppState {
    /// The session of the world the World screen shows, opened where the game, the install or the options changed; `None` with no install to show.
    pub fn world_session(&mut self) -> Option<&mut (dyn WorldSession + 'static)> {
        let wanted = wanted(&self.prefs, &self.world);
        if self.world.key() != wanted.as_ref() {
            // A game's world opened again with other options is flown from where the camera stands, at the hour it stood at.
            let stood = (self.world.peek().zip(wanted.as_ref()))
                .filter(|(held, wanted)| {
                    let held = held.key();
                    !wanted.game.is_gta_vi()
                        && (held.game, &held.install) == (wanted.game, &wanted.install)
                })
                .map(|(held, _)| (held.camera(), held.hour()));
            // ⚠ The session held is let go first and its thread told to stop, but not waited for: one still taking its index ends at the next archive it reads.
            self.world.drop_session();
            if let Some(key) = wanted {
                let session: Box<dyn WorldSession> = match key.game.is_gta_vi() {
                    true => Box::new(gta6::Gta6Session::new(
                        key,
                        self.gta6.install.clone(),
                        self.gta6.world.clone(),
                    )),
                    false => Box::new(driven::DrivenSession::of_install(key, &self.prefs)),
                };
                self.world.hold(session);
                if let Some(((camera, hour), session)) = stood.zip(self.world.session()) {
                    session.set_camera(camera);
                    session.set_hour(hour);
                }
            }
        }
        self.world.session()
    }
}
