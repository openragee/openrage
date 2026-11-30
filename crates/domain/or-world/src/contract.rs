//! The contract a title's world sits behind: a title opens a world, an opened world answers with
//! its indexer, its map reader, its model reader and its look, and an edit store is opened the
//! same way. The shared code calls these and holds no test of which game it serves.
//!
//! ⚠ An id is a row of a linked [`Index`], and what it stands for is the title's: every reader is
//! handed the index its ids came from, and an id of another index names another map or none.

use std::any::Any;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec3;
use or_job::{Cancel, Progress};

use crate::caps::WorldCaps;
use crate::collision::{BoxOverlap, GroundProbe, Hit, OrientedBox};
use crate::kept::{Inputs, Section, SectionError};
use crate::layers::{LayerAsk, LayersAnswer};
use crate::model::{
    AssetKey, Drawn, Draws, Feed, FrameFacts, Gate, Index, IndexFault, Instances, InteriorPlaced,
    Light, MapId, Model, Moment, Occluders, PlacementRow, SkyFacts, Texture, TextureAsk, WaterQuad,
};
use crate::policy::StreamPolicy;
use crate::sentence::Sentence;
use crate::slots::{Extras, OptionId, OptionKind, OptionValue, SwitchKind, WeatherKind};
use crate::streaming::{MapBox, Node, NodeId};

/// A game by the id its profile registers under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameId(pub &'static str);

/// Why a world did not open or did not answer.
#[derive(Debug, thiserror::Error)]
pub enum WorldError {
    #[error("the title opens no world of the game `{0}`")]
    NotItsGame(&'static str),
    #[error("the option {0:?} is none of the title's, or holds a value it does not take")]
    Option(OptionId),
    #[error("{what} could not be read: {source}")]
    Io {
        what: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{what} does not read: {why}")]
    Unread { what: String, why: String },
    #[error("the rows of the index do not link: {0}")]
    Index(#[from] IndexFault),
    #[error("a section of the kept index does not read: {0}")]
    Section(#[from] SectionError),
    #[error("the map {0:?} is no row of the index")]
    NoSuchMap(MapId),
    #[error("the world states no {0}")]
    Lacks(&'static str),
    #[error("it was cancelled")]
    Cancelled,
}

impl WorldError {
    /// Why, as a sentence the catalogs hold; what the error names beside it is [`Self::detail`].
    pub fn sentence(&self) -> Sentence {
        match self {
            Self::NotItsGame(_) => crate::sentence!("This build opens no world of that game"),
            Self::Option(_) => {
                crate::sentence!("An option chosen for the world is none its game takes")
            }
            Self::Io { .. } => crate::sentence!("A file of the world could not be read"),
            Self::Unread { .. } => crate::sentence!("A file of the world does not read"),
            Self::Index(_) => crate::sentence!("The rows of the world's index do not link"),
            Self::Section(_) => crate::sentence!("The kept index of the world does not read"),
            Self::NoSuchMap(_) => crate::sentence!("The map is no row of the world's index"),
            Self::Lacks(_) => crate::sentence!("The world does not state what was asked of it"),
            Self::Cancelled => crate::sentence!("The opening was cancelled"),
        }
    }

    /// What the error names that its sentence does not, in the title's own words: a file and what its reader said; empty where the sentence says it all.
    pub fn detail(&self) -> String {
        match self {
            Self::NotItsGame(game) => (*game).to_owned(),
            Self::Option(option) => format!("{option:?}"),
            Self::Io { what, source } => format!("{what}: {source}"),
            Self::Unread { what, why } => format!("{what}: {why}"),
            Self::Index(fault) => fault.to_string(),
            Self::Section(fault) => fault.to_string(),
            Self::NoSuchMap(map) => format!("{map:?}"),
            Self::Lacks(what) => (*what).to_owned(),
            Self::Cancelled => String::new(),
        }
    }
}

/// A folder or an archive read above the install, which nothing writes to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Layer {
    pub path: PathBuf,
}

/// What is opened: all of it keys the session and the kept file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSpec {
    pub game: GameId,
    pub install: PathBuf,
    /// What the title lets a person choose at open, each by its id.
    pub options: Vec<(OptionId, OptionValue)>,
    /// Read only, above the install, in order.
    pub layers: Vec<Layer>,
}

impl WorldSpec {
    /// The install of `game` at `install`, with no option set and no layer.
    pub fn of(game: GameId, install: impl Into<PathBuf>) -> Self {
        Self {
            game,
            install: install.into(),
            options: Vec::new(),
            layers: Vec::new(),
        }
    }

    /// What the option `id` was set to.
    pub fn option(&self, id: OptionId) -> Option<&OptionValue> {
        (self.options.iter()).find_map(|(at, value)| (*at == id).then_some(value))
    }

    /// The world as a text of lines: two worlds that differ in anything but the order of their options differ in it.
    // ⚠ A path is written quoted and escaped: a line break in one starts no line of the text.
    pub fn identity(&self) -> String {
        let mut options = self.options.clone();
        options.sort();
        let mut out = format!("{}\n{:?}", self.game.0, self.install);
        for (id, value) in options {
            out.push_str(&format!("\n{}={value:?}", id.0));
        }
        for layer in &self.layers {
            out.push_str(&format!("\n+{:?}", layer.path));
        }
        out
    }
}

/// The keys a title may read an install with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys<'a> {
    /// None: a hand-built install opens with no key.
    None,
    /// A key snapshot.
    Snapshot(&'a Path),
    /// The user's own executable.
    Executable(&'a Path),
}

/// What an opening is given beside the world it opens.
#[derive(Clone, Copy)]
pub struct Opening<'a> {
    /// Where kept files and translated programs live.
    pub config: &'a Path,
    pub keys: Keys<'a>,
    pub cancel: &'a Cancel,
    pub progress: &'a Progress,
}

/// One value for each adapter crate.
pub trait WorldTitle: Sync {
    /// What names the title in a kept file's head and in the kept file's name.
    fn id(&self) -> &'static str;
    /// The games it opens a world of.
    fn games(&self) -> &'static [GameId];
    /// What is chosen at open, as data.
    fn options(&self) -> Vec<OptionKind>;
    fn open(
        &self,
        world: &WorldSpec,
        with: &Opening<'_>,
    ) -> Result<Arc<dyn WorldInstall>, WorldError>;
}

/// One world, opened; a title's is its own, and one made over values a caller lends is driven for as long as they are lent.
pub trait WorldInstall: Send + Sync {
    fn caps(&self) -> WorldCaps;
    fn policy(&self) -> StreamPolicy;
    fn extras(&self) -> Extras;
    /// The archives, and what else the index reads, each with what tells it changed.
    fn inputs(&self) -> Inputs;
    fn indexer(&self) -> &dyn WorldIndexer;
    fn maps(&self) -> &dyn MapReader;
    fn models(&self) -> &dyn ModelReader;
    fn look(&self) -> &dyn WorldLook;
    /// The ground under `at` as `probe` looks for it, `None` where there is none; an error where the world states no height of the ground.
    fn ground(
        &self,
        _index: &Index,
        _at: Vec3,
        _probe: &GroundProbe,
        _worker: &mut Worker,
    ) -> Result<Option<Hit>, WorldError> {
        Err(WorldError::Lacks("height of the ground"))
    }
    /// What a ray from `origin` along the unit vector `direction` first meets within `reach` metres; an error where the world states no collision query.
    fn ray(
        &self,
        _index: &Index,
        _origin: Vec3,
        _direction: Vec3,
        _reach: f32,
        _worker: &mut Worker,
    ) -> Result<Option<Hit>, WorldError> {
        Err(WorldError::Lacks("collision query"))
    }
    /// The pieces of each bound the box `region` holds or crosses, each bound by the title's name of it; an error where the world states no collision query.
    fn overlap(
        &self,
        _index: &Index,
        _region: &OrientedBox,
        _worker: &mut Worker,
    ) -> Result<Vec<(u64, BoxOverlap)>, WorldError> {
        Err(WorldError::Lacks("collision query"))
    }
    /// The level sheets of water of the world; an error where the world states no water.
    fn water(&self, _index: &Index) -> Result<Vec<WaterQuad>, WorldError> {
        Err(WorldError::Lacks("water"))
    }
    /// How node `node` of `body`, which stands under `key` in the forest, is named; an error where the world states no pick.
    fn name_of(
        &self,
        _index: &Index,
        _key: u64,
        _body: &dyn MapBody,
        _node: u32,
    ) -> Result<NodeName, WorldError> {
        Err(WorldError::Lacks("pick"))
    }
    /// The node the address `address` names, as [`Self::name_of`] wrote it; an error where it names none, or where the world states no pick.
    fn node_at(&self, _index: &Index, _address: &str) -> Result<NodeId, WorldError> {
        Err(WorldError::Lacks("pick"))
    }
    /// The node of `body`, the body of a map an edit session states as its own, that `address` names as [`Self::name_of`] wrote it; `None` where it names none of that body.
    fn node_in(&self, _body: &dyn MapBody, _address: &str) -> Option<u32> {
        None
    }
    /// What there is of each layer of `asks` within its radius of `at`, nearest first and cut at its count; an error where the world states no layer, or `asks` names one it does not state.
    // ⚠ Only a file whose box meets a radius is opened, and what one gave is kept within a bound the
    // title states, so the same question asked again opens nothing.
    fn layers(
        &self,
        _index: &Index,
        _at: Vec3,
        _asks: &[LayerAsk],
        _worker: &mut Worker,
    ) -> Result<LayersAnswer, WorldError> {
        Err(WorldError::Lacks("layers"))
    }
    /// The world as its title's own type, for the title's edit store to find; `None` for a world that lends none, as one made over borrowed values.
    fn own(&self) -> Option<&(dyn Any + Send + Sync)> {
        None
    }
}

/// How a title names one node: what an edit and a person find it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeName {
    /// The file that places it, by the title's own name of the file.
    pub file: String,
    /// Its place among what that file places.
    pub place: u32,
    /// All of it as one line, which the title reads back to the node.
    pub address: String,
    /// The title's name of its archetype.
    pub archetype: u64,
    /// That name as a word, where the title knows one.
    pub archetype_name: Option<String>,
}

/// What reads an install's rows and links them.
pub trait WorldIndexer: Sync {
    /// The version of what a build reads of each file: a kept file of another is read again whole.
    fn rules(&self) -> u32;
    /// The rows of the archive at `archive` among the inputs, with names unresolved.
    fn rows(&self, archive: usize, out: &mut Section) -> Result<(), WorldError>;
    /// What is derived across the archives' rows.
    fn whole(&self, archives: &[Section], out: &mut Section) -> Result<(), WorldError>;
    /// The linked index, names turned to ids: called after every load, from nothing but the sections.
    fn link(&self, archives: &[Section], whole: &Section) -> Result<Index, WorldError>;
    /// What the map `map` places; an error where the world states no placement rows.
    fn placements(
        &self,
        index: &Index,
        map: MapId,
        out: &mut Vec<PlacementRow>,
    ) -> Result<(), WorldError>;
}

/// What one reading thread keeps between reads, such as its open files.
#[derive(Default)]
pub struct Worker {
    state: Option<Box<dyn Any + Send>>,
}

impl Worker {
    pub fn new() -> Self {
        Self::default()
    }

    /// The state of the kind `T` this worker keeps, made where it holds none or another kind.
    pub fn state<T: Default + Send + 'static>(&mut self) -> &mut T {
        if !self.state.as_ref().is_some_and(|held| held.is::<T>()) {
            self.state = Some(Box::new(T::default()));
        }
        match self.state.as_mut().and_then(|held| held.downcast_mut()) {
            Some(state) => state,
            // The line above put a `T` there.
            None => unreachable!("a worker's state is of the kind just made"),
        }
    }
}

/// What reads a map's body.
pub trait MapReader: Sync {
    fn read(
        &self,
        index: &Index,
        map: MapId,
        worker: &mut Worker,
    ) -> Result<Arc<dyn MapBody>, WorldError>;
    /// The body of the interior `placed` of `map`, its nodes placed in the world by its instance in `body`.
    // ⚠ `body` is the map's as it stands, an edit session's where an apply changed it: where the
    // instance stands is read from it and never from the map as the install holds it.
    fn interior(
        &self,
        index: &Index,
        map: MapId,
        body: &dyn MapBody,
        placed: &InteriorPlaced,
        worker: &mut Worker,
    ) -> Result<Arc<dyn MapBody>, WorldError>;
}

/// A map body, the title's own type, read once; a title finds its own type in one it is handed back through `Any`.
pub trait MapBody: Any + Send + Sync {
    /// Its nodes, a parent named by [`MapId::key`] or by [`crate::model::interior_key`].
    fn nodes(&self) -> &[Node];
    /// What draws each of its nodes at `at`, pushed in the nodes' order: asked once a body where the moment or the body changed, never once a node.
    fn draws(&self, at: &Moment, out: &mut Vec<Draws>);
    fn lights(&self) -> &[Light];
    fn occluders(&self) -> &Occluders;
    fn interiors(&self) -> &[InteriorPlaced];
    /// How many lists of instances its file states that it lays out none of: what a frame cannot draw, for a panel to say.
    fn unlaid_lists(&self) -> u32 {
        0
    }
    /// The instances of what `drawn` draws of it: called once a loaded body a selection.
    fn lay(&self, drawn: &Drawn<'_>, at: &Moment, out: &mut Instances);
    /// The bytes it holds, as the budget counts them.
    fn bytes(&self) -> u64;
}

/// Why a model or a texture gave nothing: the reason as a sentence the catalogs hold, and what the file said of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub why: Sentence,
    /// What the file said of itself, in the title's own words; empty where the reason says it all.
    pub detail: String,
}

impl Refused {
    /// A refusal for the reason `why`, with nothing a file said.
    pub fn because(why: Sentence) -> Self {
        Self {
            why,
            detail: String::new(),
        }
    }
}

/// Each of `asks` with what `read` holds for it, and `unsaid` for one it holds nothing for.
fn or_unsaid<K: Copy + Eq + std::hash::Hash, T>(
    asks: &[K],
    read: Vec<(K, T)>,
    unsaid: Sentence,
    out: &mut Vec<(K, Result<T, Refused>)>,
) {
    let mut read: HashMap<K, T> = read.into_iter().collect();
    for ask in asks {
        let answer = read.remove(ask).ok_or(Refused::because(unsaid));
        out.push((*ask, answer));
    }
}

/// What reads models and textures, in batches the title groups as its files hold them.
pub trait ModelReader: Sync {
    /// Each model of `asks` that reads, with its ask.
    fn models(
        &self,
        index: &Index,
        asks: &[AssetKey],
        worker: &mut Worker,
        out: &mut Vec<(AssetKey, Model)>,
    );
    /// Each texture of `asks` that reads, with its ask.
    fn textures(
        &self,
        index: &Index,
        asks: &[TextureAsk],
        worker: &mut Worker,
        out: &mut Vec<(TextureAsk, Texture)>,
    );
    /// Each model of `asks`, read or refused with why: one answer an ask, a second ask of one model refused.
    // ⚠ A title that words its reasons answers here itself: this default knows only that nothing came.
    fn models_or_why(
        &self,
        index: &Index,
        asks: &[AssetKey],
        worker: &mut Worker,
        out: &mut Vec<(AssetKey, Result<Model, Refused>)>,
    ) {
        let mut read = Vec::with_capacity(asks.len());
        self.models(index, asks, worker, &mut read);
        let unsaid = crate::sentence!("The title read no model and gave no reason");
        or_unsaid(asks, read, unsaid, out);
    }
    /// Each texture of `asks`, read or refused with why: one answer an ask, a second ask of one texture refused.
    fn textures_or_why(
        &self,
        index: &Index,
        asks: &[TextureAsk],
        worker: &mut Worker,
        out: &mut Vec<(TextureAsk, Result<Texture, Refused>)>,
    ) {
        let mut read = Vec::with_capacity(asks.len());
        self.textures(index, asks, worker, &mut read);
        let unsaid = crate::sentence!("The title read no texture and gave no reason");
        or_unsaid(asks, read, unsaid, out);
    }
}

/// What a title's day is to the shared frame.
pub trait WorldLook: Sync {
    /// What is switched while the world of `index` is open: a title whose switches its files state reads them from its link.
    fn switches(&self, index: &Index) -> Vec<SwitchKind>;
    /// The weathers a world is looked at under, the one it opens under first; none where the title names no weather.
    fn weathers(&self, _index: &Index) -> Vec<WeatherKind> {
        Vec::new()
    }
    /// What the moment alone decides, the rest of the title's day handed to `out` by name.
    fn frame(&self, at: &Moment, out: &mut dyn Feed) -> FrameFacts;
    /// The sky of the moment for the plain pass to draw; `None` where the title states none, and the frame is cleared to one colour.
    fn sky(&self, _at: &Moment) -> Option<SkyFacts> {
        None
    }
}

/// An operation by the title's number of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperationId(pub u32);

/// One operation a title's store applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationKind {
    pub id: OperationId,
    pub label: Sentence,
}

/// A file an edit changes, by the title's own name of it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address(pub String);

/// What says a file stands as an operation took it to stand.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Guard {
    /// A token of a file no edit of the session has written.
    Unwritten(u64),
    /// A digest of what the session holds of it.
    Written(Box<[u8]>),
}

/// One operation as any title's store takes it: its kind, the files it changes each with its guard, and the title's own encoding of the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub kind: OperationId,
    pub at: Vec<(Address, Guard)>,
    pub body: Box<[u8]>,
}

/// What an apply came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// What takes the store back to where it stood.
    pub inverse: Envelope,
    /// The maps whose body changed.
    pub maps: Vec<MapId>,
}

/// One file a flush wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub at: Address,
    pub bytes: u64,
}

/// What a file stood as before any edit, to compare with, put back to and merge against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base(pub Arc<[u8]>);

/// Why an edit store did not open or did not apply.
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("`{}` changed since the operation was made", .0 .0)]
    Stale(Address),
    #[error("the store applies no operation {0:?}")]
    NoSuchOperation(OperationId),
    #[error("the operation does not read: {0}")]
    Malformed(String),
    #[error("the operation names `{}`, which the store does not hold", .0 .0)]
    NoSuchAddress(Address),
    #[error("{0}")]
    Refused(String),
    #[error("{what} could not be written: {source}")]
    Io {
        what: String,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    World(#[from] WorldError),
}

/// Where an edit store is opened: over an opened world, lent for `'w`, and a folder where the store is one.
#[derive(Clone, Copy)]
pub struct EditPlace<'a, 'w> {
    pub install: &'a Arc<dyn WorldInstall + 'w>,
    /// The index the session's map ids are rows of.
    pub index: &'a Arc<Index>,
    pub folder: Option<&'a Path>,
}

/// A map an edit session holds that the index has no row of: the row the session states of it, whose body it answers by the row's id.
// ⚠ It streams by the rules a row of the index streams by, and is never asked of the install's reader.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnMap {
    /// Its id, past the last row of the index, and the same for as long as the session states the map.
    pub id: MapId,
    /// The title's own name of it.
    // ⚠ Never the name of a row of the index: a session that holds the map a row names answers that row's body, and one map streams.
    pub name: u64,
    /// What a person reads it as.
    pub label: String,
    /// The boxes it streams by; `None` where it holds nothing to stream by, and then it is wanted only as a parent.
    pub boxes: Option<MapBox>,
    /// The maps wanted with it, rows of the index or maps of the session's own.
    pub parents: Vec<MapId>,
    pub gate: Gate,
}

/// A title's edit store, opened as a world is.
pub trait EditTitle: Sync {
    fn operations(&self) -> Vec<OperationKind>;
    /// A session over the world of `place`, which it may hold for as long as that world is lent.
    fn open<'w>(&self, place: &EditPlace<'_, 'w>) -> Result<Box<dyn EditSession + 'w>, EditError>;
}

/// An open edit store: what was applied is held, and written at a flush.
pub trait EditSession: Send {
    /// What says `at` stands as it does now.
    fn guard(&self, at: &Address) -> Guard;
    /// Apply `op`, refused where one of its guards is stale.
    fn apply(&mut self, op: &Envelope) -> Result<Applied, EditError>;
    /// The body of `map` where an apply changed it: asked before the reader, and the same value until the next apply changes it.
    fn body(&self, map: MapId) -> Option<Arc<dyn MapBody>>;
    /// The maps the session holds that the index has no row of, each with the row it states of it; one it stops stating leaves the world.
    fn own_maps(&self) -> Vec<OwnMap> {
        Vec::new()
    }
    fn flush(&mut self) -> Result<Vec<Written>, EditError>;
    /// What `at` stood as before any edit; `None` where the store has no comparison, put-back or merge.
    fn base(&self, at: &Address) -> Option<Base>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_keeps_its_state_between_reads_and_makes_another_for_another_kind() {
        let mut worker = Worker::new();
        worker.state::<Vec<u32>>().push(7);
        worker.state::<Vec<u32>>().push(9);
        assert_eq!(*worker.state::<Vec<u32>>(), [7, 9]);
        assert_eq!(*worker.state::<String>(), "");
        assert!(
            worker.state::<Vec<u32>>().is_empty(),
            "a worker holds one kind"
        );
    }

    #[test]
    fn a_world_answers_the_option_it_was_set_and_no_other() {
        let mut world = WorldSpec::of(GameId("a-game"), "an-install");
        assert_eq!(world.option(OptionId(2)), None);
        world.options = vec![
            (OptionId(1), OptionValue::On(true)),
            (OptionId(2), OptionValue::Choice(5)),
        ];
        assert_eq!(world.option(OptionId(2)), Some(&OptionValue::Choice(5)));
        assert_eq!(world.option(OptionId(3)), None);
    }
}
