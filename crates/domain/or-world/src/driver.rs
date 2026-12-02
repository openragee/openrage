//! The driver every title's world streams and selects through: a synchronous machine around the
//! forest of [`crate::streaming`]. The maps a view wants go out, their bodies come in, and a
//! selection comes out as instances each body laid out once.
//!
//! ⚠ A map's parents are wanted with it whatever switches them, and a parent the view does not
//! hold yet leaves its children standing alone, each by its own distance.
//!
//! ⚠ An edit session is asked for a map's body before any reader: after an apply the edited map
//! is neither in the mount nor on disk.
//!
//! ⚠ A map the edit session states as its own has no row: it is wanted by the box, the gate and
//! the parents the session states, its body is the session's alone and no reader is asked for it,
//! and it leaves the forest at the first view after the session stops stating it.
//!
//! ⚠ Nothing of a title is called once a node: a body says what draws every node of it in one
//! call, where the moment or the body changed, and lays out what a selection draws of it in one.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::contract::{EditSession, MapBody, NodeName, OwnMap, Worker, WorldError, WorldInstall};
use crate::model::{
    interior_key, AssetKey, Drawn, Draws, Index, Instances, InteriorPlaced, MapId, Moment,
    Switched, MOST_KEYED,
};
use crate::policy::StreamPolicy;
use crate::streaming::{Forest, ListDraw, Node, NodeDraw, NodeId, NodeState, Selection, View};

/// Why a map is in the forest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamReason {
    /// The view is where its policy streams it in, and its gate lets it in.
    Own,
    /// It is a parent of this map, which is wanted.
    ParentOf(MapId),
}

/// An interior whose nodes a view brought in or could not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InteriorAt {
    /// The map that places it.
    pub map: MapId,
    pub placed: InteriorPlaced,
}

impl InteriorAt {
    /// The key its nodes stand under in the forest.
    pub fn key(&self) -> u64 {
        interior_key(self.map, self.placed.node)
    }
}

/// What streaming for a view came to, each list in the index's order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Streamed {
    /// The maps in the forest, each with why.
    pub wanted: Vec<(MapId, StreamReason)>,
    /// Those of them whose body came in for this view.
    pub read: Vec<MapId>,
    /// The maps wanted whose body has not come in.
    pub waiting: Vec<MapId>,
    /// The maps wanted that gave no body, each with why.
    pub unread: Vec<(MapId, String)>,
    /// The interiors within their instance's distance whose nodes stand in the forest.
    pub interiors: Vec<InteriorAt>,
    /// The interiors within their instance's distance whose body has not come in.
    pub interiors_waiting: Vec<InteriorAt>,
    /// The interiors within their instance's distance that gave no body, each with why.
    pub interiors_unread: Vec<(InteriorAt, String)>,
}

/// What a selection draws and what it waits for.
#[derive(Clone, Default)]
pub struct Selected {
    /// Body after body by forest key, each as its body laid it out.
    pub instances: Instances,
    /// The models in range that are loading, each once, nearest ancestors first.
    pub waiting: Vec<AssetKey>,
    /// Whether a fade in time is under way: the next selection differs though nothing moves.
    pub fading: bool,
    /// The bodies in the forest, each by its key: their lights and occluders ride with the selection.
    pub bodies: Vec<(u64, Arc<dyn MapBody>)>,
    /// What the forest selected, its entities and its lists sorted by node.
    pub selection: Selection,
}

struct Held {
    body: Arc<dyn MapBody>,
    bytes: u64,
    /// The last view that wanted the map, by its number.
    used: u64,
    /// It came from an edit session, not from the reader.
    edited: bool,
}

/// What draws each node of a body in the forest, as the body said at the moment it was last asked.
#[derive(Default)]
struct Told {
    at: Option<Moment>,
    draws: Vec<Draws>,
}

/// The body given of an interior, with the body of its map that placed it.
struct Given {
    placing: Arc<dyn MapBody>,
    body: Arc<dyn MapBody>,
}

/// The forest of one opened world near the views asked about; `'w` is how long the world is lent for, `'static` where the install owns what it reads.
pub struct Driver<'w> {
    install: Arc<dyn WorldInstall + 'w>,
    index: Arc<Index>,
    policy: StreamPolicy,
    words: usize,
    forest: Forest,
    held: HashMap<MapId, Held>,
    held_bytes: u64,
    /// The maps in the forest.
    streamed: BTreeSet<MapId>,
    /// What the last view wanted, each with why and how far its entities stand from the eye.
    wanted: BTreeMap<MapId, (StreamReason, f32)>,
    /// The maps whose body came in since the last [`Self::settle`].
    came_in: Vec<MapId>,
    interiors: BTreeMap<u64, (InteriorAt, Arc<dyn MapBody>)>,
    /// The bodies of interiors that came in since the last [`Self::settle`], each by its key.
    interiors_in: HashMap<u64, Given>,
    /// What draws each node of each body in the forest, by the body's key.
    told: HashMap<u64, Told>,
    /// ⚠ Kept for the world's life, so a body that does not read is asked for once and not at every view.
    refused: HashMap<MapId, String>,
    refused_interiors: HashMap<u64, String>,
    /// The maps the edit session of the last view stated as its own, each by its id past the index's last row.
    own: BTreeMap<MapId, OwnMap>,
    asked: u64,
    worker: Worker,
}

/// Why a map of a session's own that is wanted gave the forest nothing.
const NO_BODY_OF_ITS_OWN: &str = "the edit session states the map and answers no body of it";

impl<'w> Driver<'w> {
    /// No map yet, over `install` and the index linked from its rows.
    pub fn new(install: Arc<dyn WorldInstall + 'w>, index: Arc<Index>) -> Self {
        let (policy, words) = (install.policy(), install.caps().instance_words);
        Self {
            install,
            index,
            policy,
            words,
            forest: Forest::waiting_for(policy.children).crossing(policy.crossing),
            held: HashMap::new(),
            held_bytes: 0,
            streamed: BTreeSet::new(),
            wanted: BTreeMap::new(),
            came_in: Vec::new(),
            interiors: BTreeMap::new(),
            interiors_in: HashMap::new(),
            told: HashMap::new(),
            refused: HashMap::new(),
            refused_interiors: HashMap::new(),
            own: BTreeMap::new(),
            asked: 0,
            worker: Worker::new(),
        }
    }

    pub fn index(&self) -> &Arc<Index> {
        &self.index
    }

    pub fn policy(&self) -> &StreamPolicy {
        &self.policy
    }

    /// The maps `edits` states as its own that the driver streams: each under an id past the index's last row, by a name no row and no earlier one of them bears.
    fn stated(&self, edits: Option<&dyn EditSession>) -> BTreeMap<MapId, OwnMap> {
        let mut own = BTreeMap::new();
        let mut names = BTreeSet::new();
        for map in edits.map(|edits| edits.own_maps()).unwrap_or_default() {
            let a_row = self.index.map(map.id).is_some() || self.index.named(map.name).is_some();
            if a_row || own.contains_key(&map.id) || !names.insert(map.name) {
                tracing::warn!(
                    map = map.id.0,
                    name = map.name,
                    "an edit session states a map of its own under an id or a name already borne: it is not streamed"
                );
                continue;
            }
            own.insert(map.id, map);
        }
        own
    }

    /// The parents of `map`, as its row of the index or the session that holds it states them.
    fn parents_of(&self, map: MapId) -> &[MapId] {
        match (self.index.map(map), self.own.get(&map)) {
            (Some(row), _) => &row.parents,
            (None, Some(own)) => &own.parents,
            (None, None) => &[],
        }
    }

    /// The maps `view` wants at `at` under `switched`: those its policy streams in and whose gate lets them in, of the index and of the session's own, and their parents.
    fn wanted(
        &self,
        view: &View,
        at: &Moment,
        switched: &Switched,
    ) -> BTreeMap<MapId, (StreamReason, f32)> {
        let mut wanted = BTreeMap::new();
        let rows = (0u32..).map(MapId).zip(self.index.maps());
        let rows = rows.map(|(id, row)| (id, &row.boxes, &row.gate));
        let own = (self.own.values()).map(|own| (own.id, &own.boxes, &own.gate));
        for (id, boxes, gate) in rows.chain(own) {
            let Some(boxes) = boxes else { continue };
            if (self.policy.streams_in)(boxes, view.eye) && gate.admits(id, at, switched) {
                let (min, max) = boxes.entities;
                // A box stated inside out holds no point to clamp to.
                let away = match min.cmple(max).all() {
                    true => view.eye.distance(view.eye.clamp(min, max)),
                    false => view.eye.distance((min + max) / 2.0),
                };
                wanted.insert(id, (StreamReason::Own, away));
            }
        }
        let own: Vec<(MapId, f32)> = (wanted.iter())
            .map(|(id, (_, away))| (*id, *away))
            .collect();
        // ⚠ In the index's order, the parents of one wanted map before the next map's: a parent
        // several wanted maps name is wanted as the parent of the first of them.
        for (map, away) in own {
            let mut open = vec![map];
            // Each step takes a map not yet wanted, so parents that name each other end it.
            while let Some(child) = open.pop() {
                let first = open.len();
                for parent in self.parents_of(child) {
                    // A parent that is no row and no map of the session's own names nothing to want.
                    let known = self.index.map(*parent).is_some() || self.own.contains_key(parent);
                    if known && !wanted.contains_key(parent) {
                        wanted.insert(*parent, (StreamReason::ParentOf(child), away));
                        // Before those of the same child already there, so its first parent is followed first.
                        open.insert(first, *parent);
                    }
                }
            }
        }
        wanted
    }

    /// Put `nodes` in the forest under `key`: what draws each is asked at the next selection.
    fn put(&mut self, key: u64, nodes: Vec<Node>) {
        self.forest.insert(key, nodes);
        self.told.insert(key, Told::default());
    }

    /// Take out of the forest what stands under `key`.
    fn take(&mut self, key: u64) {
        self.forest.remove(key);
        self.told.remove(&key);
    }

    /// Take out of the forest what stands there of `map` and of its interiors.
    // ⚠ Its nodes with it, always: nodes left under a map that is not marked as streamed are
    // never taken out, and are laid out by whatever body the map is held as next.
    fn unstream(&mut self, map: MapId) {
        self.streamed.remove(&map);
        self.take(map.key());
        let under: Vec<u64> = (self.interiors.iter())
            .filter(|(_, (at, _))| at.map == map)
            .map(|(key, _)| *key)
            .collect();
        for key in under {
            self.interiors.remove(&key);
            self.take(key);
        }
    }

    fn hold(&mut self, map: MapId, body: Arc<dyn MapBody>, edited: bool) {
        let (bytes, used) = (body.bytes(), self.asked);
        if let Some(was) = self.held.insert(
            map,
            Held {
                body,
                bytes,
                used,
                edited,
            },
        ) {
            self.held_bytes -= was.bytes;
        }
        self.held_bytes += bytes;
        // A body in hand ends what an earlier read refused: an edit session can hold a map the reader could not give.
        self.refused.remove(&map);
        self.unstream(map);
    }

    fn drop_held(&mut self, map: MapId) {
        if let Some(was) = self.held.remove(&map) {
            self.held_bytes -= was.bytes;
        }
        self.unstream(map);
    }

    /// The maps `view` wants at `at` under `switched` whose body is to be read, the nearest first; a body `edits` holds is taken from it and never read.
    pub fn want(
        &mut self,
        view: &View,
        at: &Moment,
        switched: &Switched,
        edits: Option<&dyn EditSession>,
    ) -> Vec<MapId> {
        self.asked += 1;
        self.own = self.stated(edits);
        // What the session stopped stating is let go of, held or in the forest.
        let rows = self.index.maps().len();
        let gone: Vec<MapId> = (self.held.keys().copied())
            .filter(|map| map.0 as usize >= rows && !self.own.contains_key(map))
            .collect();
        for map in gone {
            self.drop_held(map);
        }
        self.wanted = self.wanted(view, at, switched);
        let maps: Vec<MapId> = self.wanted.keys().copied().collect();
        for map in &maps {
            match (
                edits.and_then(|edits| edits.body(*map)),
                self.held.get_mut(map),
            ) {
                (Some(body), Some(held)) if Arc::ptr_eq(&body, &held.body) => {}
                (Some(body), _) => self.hold(*map, body, true),
                // What an edit made of the map is gone from the session: the reader's stands again.
                (None, Some(held)) if held.edited => self.drop_held(*map),
                (None, _) => {}
            }
            // A held map this view wants was wanted now: without this the map let go of first is
            // the one read longest ago, not the one wanted longest ago.
            if let Some(held) = self.held.get_mut(map) {
                held.used = self.asked;
            }
        }
        let mut ask: Vec<(f32, MapId)> = (self.wanted.iter())
            .filter(|(map, _)| !self.held.contains_key(map) && !self.refused.contains_key(map))
            // No reader holds a map of the session's own.
            .filter(|(map, _)| !self.own.contains_key(map))
            .map(|(map, (_, away))| (*away, *map))
            .collect();
        ask.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        ask.into_iter().map(|(_, map)| map).collect()
    }

    /// Take the body of `map` as its reader gave it, or why it gave none.
    pub fn give(&mut self, map: MapId, body: Result<Arc<dyn MapBody>, WorldError>) {
        // What an edit session holds of the map stands: a read asked for before the apply tells
        // nothing of the map as it is now, whether it gave a body or none.
        if self.held.get(&map).is_some_and(|held| held.edited) {
            return;
        }
        match body {
            Ok(body) => {
                self.hold(map, body, false);
                self.came_in.push(map);
            }
            // A body in hand stands: a map asked for twice before either read came back is not
            // taken out of the forest for the world's life by the read that failed.
            Err(_) if self.held.contains_key(&map) => {}
            Err(refused) => {
                tracing::warn!(map = map.0, why = %refused, "a map gave the forest nothing");
                self.refused.insert(map, refused.to_string());
            }
        }
    }

    /// Put the bodies held of the maps wanted in the forest in place of those the view left, and those given of the interiors `view` is within the distance of; nothing is read.
    pub fn settle(&mut self, view: &View) -> Streamed {
        let mut out = Streamed {
            read: std::mem::take(&mut self.came_in),
            ..Streamed::default()
        };
        out.read.retain(|map| self.wanted.contains_key(map));
        out.read.sort_unstable();
        let mut now = BTreeSet::new();
        for (map, (why, _)) in &self.wanted {
            if let Some(refused) = self.refused.get(map) {
                out.unread.push((*map, refused.clone()));
                continue;
            }
            let Some(held) = self.held.get(map) else {
                match self.own.contains_key(map) {
                    true => out.unread.push((*map, NO_BODY_OF_ITS_OWN.to_owned())),
                    false => out.waiting.push(*map),
                }
                continue;
            };
            // ⚠ Once, when it comes into the view: put there again, a node that drew whole
            // would fade in afresh.
            if self.streamed.insert(*map) {
                self.forest.insert(map.key(), held.body.nodes().to_vec());
                self.told.insert(map.key(), Told::default());
            }
            now.insert(*map);
            out.wanted.push((*map, *why));
        }
        let left: Vec<MapId> = self.streamed.difference(&now).copied().collect();
        for map in left {
            self.unstream(map);
        }
        self.bring_interiors(view, &mut out);
        self.shed();
        out
    }

    /// [`Self::want`], each body read on this thread through the world's reader, at most `most` of them, then [`Self::settle`], the interiors it waits for read on this thread too.
    pub fn stream(
        &mut self,
        view: &View,
        at: &Moment,
        switched: &Switched,
        edits: Option<&dyn EditSession>,
        most: usize,
    ) -> Streamed {
        let ask = self.want(view, at, switched, edits);
        let install = Arc::clone(&self.install);
        for map in ask.into_iter().take(most) {
            let body = install.maps().read(&self.index, map, &mut self.worker);
            self.give(map, body);
        }
        let mut out = self.settle(view);
        if out.interiors_waiting.is_empty() {
            return out;
        }
        for interior in std::mem::take(&mut out.interiors_waiting) {
            let Some(placing) = self.placing(interior.map).cloned() else {
                continue;
            };
            let (maps, placed) = (install.maps(), &interior.placed);
            let body = maps.interior(
                &self.index,
                interior.map,
                &*placing,
                placed,
                &mut self.worker,
            );
            self.give_interior(interior, &placing, body);
        }
        self.bring_interiors(view, &mut out);
        out
    }

    /// The body held of `map`: what its interiors are placed by, and what their reader is handed.
    pub fn placing(&self, map: MapId) -> Option<&Arc<dyn MapBody>> {
        self.held.get(&map).map(|held| &held.body)
    }

    /// Take the body of the interior `at` as its reader gave it from `placing`, or why it gave none; the next [`Self::settle`] puts it in the forest.
    // ⚠ Only where `placing` still stands as the body of its map then: an interior read from a
    // body an edit has since replaced is let go of, and asked for again.
    pub fn give_interior(
        &mut self,
        at: InteriorAt,
        placing: &Arc<dyn MapBody>,
        body: Result<Arc<dyn MapBody>, WorldError>,
    ) {
        match body {
            Ok(body) => {
                let placing = Arc::clone(placing);
                (self.interiors_in).insert(at.key(), Given { placing, body });
            }
            // A refusal is kept for the world's life, so only one read from the body that stands is.
            Err(_) if !(self.placing(at.map)).is_some_and(|held| Arc::ptr_eq(held, placing)) => {}
            Err(refused) => {
                tracing::warn!(interior = at.placed.interior, why = %refused, "an interior gave the forest nothing");
                (self.refused_interiors).insert(at.placed.interior, refused.to_string());
            }
        }
    }

    /// Puts in the forest the nodes of each interior of a streamed map that `view` is within the distance of and whose body was given, takes out those of the others, and lists in `out` those in reach: in the forest, waited for, or refused.
    fn bring_interiors(&mut self, view: &View, out: &mut Streamed) {
        out.interiors.clear();
        out.interiors_waiting.clear();
        out.interiors_unread.clear();
        let mut near = Vec::new();
        for map in &self.streamed {
            let Some(held) = self.held.get(map) else {
                continue;
            };
            let nodes = held.body.nodes();
            for placed in held.body.interiors() {
                let Some(node) = nodes.get(placed.node as usize) else {
                    continue;
                };
                // As far as the instance itself would draw at all: its distance and its band.
                let reach = node.scaled(node.lod_dist, view) + view.fade[node.level as usize];
                if view.eye.distance(node.position) <= reach {
                    let at = InteriorAt {
                        map: *map,
                        placed: *placed,
                    };
                    near.push((at, Arc::clone(&held.body)));
                }
            }
        }
        let now: BTreeSet<u64> = near.iter().map(|(at, _)| at.key()).collect();
        let left: Vec<u64> = (self.interiors.keys().copied())
            .filter(|key| !now.contains(key))
            .collect();
        for key in left {
            self.interiors.remove(&key);
            self.take(key);
        }
        // What came in for a view that has since left it is let go of with the rest.
        let mut given = std::mem::take(&mut self.interiors_in);
        for (at, placing) in near {
            let key = at.key();
            if self.interiors.contains_key(&key) {
                out.interiors.push(at);
            } else if let Some(refused) = self.refused_interiors.get(&at.placed.interior) {
                out.interiors_unread.push((at, refused.clone()));
            } else if at.placed.node >= MOST_KEYED {
                let why = "its instance stands past the last node a forest keys an interior by";
                out.interiors_unread.push((at, why.into()));
            } else if let Some(given) =
                (given.remove(&key)).filter(|given| Arc::ptr_eq(&given.placing, &placing))
            {
                self.put(key, given.body.nodes().to_vec());
                self.interiors.insert(key, (at, given.body));
                out.interiors.push(at);
            } else {
                out.interiors_waiting.push(at);
            }
        }
    }

    /// Drops the map wanted longest ago until the budget holds.
    // ⚠ Never a map in the forest: a view whose maps pass the budget keeps them all until the next.
    fn shed(&mut self) {
        while self.held_bytes > self.policy.budget {
            let oldest = (self.held.iter())
                .filter(|(map, _)| !self.streamed.contains(map))
                .min_by_key(|(map, held)| (held.used, **map))
                .map(|(map, _)| *map);
            let Some(map) = oldest else { break };
            if let Some(held) = self.held.remove(&map) {
                self.held_bytes -= held.bytes;
            }
        }
    }

    /// The body that stands under `key` in the forest.
    fn body(&self, key: u64) -> Option<&Arc<dyn MapBody>> {
        match MapId::of_key(key) {
            Some(map) => self.held.get(&map).map(|held| &held.body),
            None => self.interiors.get(&key).map(|(_, body)| body),
        }
    }

    /// What the forest draws for `view` at `at`; `ready` says where a model stands.
    pub fn select<R: Fn(AssetKey) -> NodeState + ?Sized>(
        &mut self,
        view: &View,
        at: &Moment,
        ready: &R,
    ) -> Selected {
        for (key, told) in &mut self.told {
            if told.at == Some(*at) {
                continue;
            }
            let body = match MapId::of_key(*key) {
                Some(map) => self.held.get(&map).map(|held| &held.body),
                None => self.interiors.get(key).map(|(_, body)| body),
            };
            told.draws.clear();
            if let Some(body) = body {
                body.draws(at, &mut told.draws);
            }
            told.at = Some(*at);
        }
        let told = &self.told;
        // A selection walks a body's nodes one after another, so the table found last is tried first.
        let last: Cell<Option<(u64, &[Draws])>> = Cell::new(None);
        let draws = |id: NodeId| -> Draws {
            let table = match last.get() {
                Some((key, table)) if key == id.0 => table,
                _ => {
                    let table = told.get(&id.0).map_or(&[][..], |told| &told.draws[..]);
                    last.set(Some((id.0, table)));
                    table
                }
            };
            // A node its body said nothing of draws nothing.
            (table.get(id.1 as usize).copied()).unwrap_or(Draws::Nothing)
        };
        let state = |id: NodeId| match draws(id) {
            Draws::Model(model) => ready(model),
            Draws::StandIn => NodeState::Ready,
            Draws::Nothing => NodeState::Absent,
        };
        let mut selection = self.forest.select(view, &state);
        selection.drawn.sort_unstable_by_key(|draw| draw.node);
        selection.lists.sort_unstable_by_key(|list| list.node);
        let mut seen = BTreeSet::new();
        let waiting = (selection.wanted.iter())
            .filter_map(|id| match draws(*id) {
                Draws::Model(model) => Some(model),
                Draws::StandIn | Draws::Nothing => None,
            })
            .filter(|model| seen.insert(*model))
            .collect();
        let mut instances = Instances::of_width(self.words);
        let (mut nodes, mut lists): (&[NodeDraw], &[ListDraw]) =
            (&selection.drawn, &selection.lists);
        // Body after body by key: each run of the two sorted lists that one key heads.
        while let Some(key) = [
            nodes.first().map(|n| n.node.0),
            lists.first().map(|l| l.node.0),
        ]
        .into_iter()
        .flatten()
        .min()
        {
            let of_nodes = nodes.partition_point(|draw| draw.node.0 == key);
            let of_lists = lists.partition_point(|list| list.node.0 == key);
            if let Some(body) = self.body(key) {
                let drawn = Drawn {
                    key,
                    nodes: &nodes[..of_nodes],
                    lists: &lists[..of_lists],
                    skipped: &selection.skipped,
                };
                body.lay(&drawn, at, &mut instances);
            }
            (nodes, lists) = (&nodes[of_nodes..], &lists[of_lists..]);
        }
        let maps = (self.streamed.iter())
            .filter_map(|map| Some((map.key(), Arc::clone(&self.held.get(map)?.body))));
        let within = (self.interiors.iter()).map(|(key, (_, body))| (*key, Arc::clone(body)));
        Selected {
            instances,
            waiting,
            fading: selection.fading,
            bodies: maps.chain(within).collect(),
            selection,
        }
    }

    /// The node `id` names, where its map or its interior is in the forest.
    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.forest.node(id)
    }

    /// How the world names the node `id`; an error where its body is not in the forest, or where the world states no pick.
    pub fn name(&self, id: NodeId) -> Result<NodeName, WorldError> {
        let body = (self.body(id.0)).ok_or(WorldError::Lacks("body in the forest for the node"))?;
        (self.install).name_of(&self.index, id.0, &**body, id.1)
    }

    /// The node the address `address` names, as the world reads it back: one of a map of the session's own in the forest, else one of the index.
    pub fn node_at(&self, address: &str) -> Result<NodeId, WorldError> {
        let own = (self.own.keys())
            .filter(|map| self.streamed.contains(map))
            .find_map(|map| {
                let body = &self.held.get(map)?.body;
                Some((map.key(), self.install.node_in(&**body, address)?))
            });
        match own {
            Some(node) => Ok(node),
            None => self.install.node_at(&self.index, address),
        }
    }

    /// The row the edit session of the last view stated of the map `map`, where it is one of the session's own.
    pub fn own(&self, map: MapId) -> Option<&OwnMap> {
        self.own.get(&map)
    }

    /// How many maps and interiors are in the forest, and how many nodes.
    pub fn len(&self) -> (usize, usize) {
        self.forest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.forest.is_empty()
    }

    /// How many maps are held, in the forest or let go of.
    pub fn held_maps(&self) -> usize {
        self.held.len()
    }

    /// The bytes of the maps held.
    pub fn held_bytes(&self) -> u64 {
        self.held_bytes
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
