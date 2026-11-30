//! How a session's thread opens its world, one build a kept index file, and what it counts as unread.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use or_world::contract::{Opening, WorldError, WorldSpec, WorldTitle};
use or_world::kept;
use or_world::model::{AssetKey, MapId};
use or_world::sentence;
use or_world::sentence::Sentence;

use super::building::Building;
use super::counted::Counted;
use super::{OwnedKeys, Shared};
use crate::state::world_session::{Kind, Opened, Reason, Unread};

/// Open `spec` through `title` and take its index from the kept file under `config`.
pub(super) fn open(
    shared: &Shared,
    title: &dyn WorldTitle,
    spec: &WorldSpec,
    keys: &OwnedKeys,
    config: &Path,
) -> Result<Opened, Reason> {
    let opening = Opening {
        config,
        keys: keys.lent(),
        cancel: &shared.cancel,
        progress: &shared.progress,
    };
    let install = title.open(spec, &opening).map_err(|e| said(&e))?;
    let file = kept::file_for(config, title.id(), spec);
    // ⚠ One build a kept file: a world opened again while an earlier session still takes its index waits for that one to end.
    let _building =
        Building::of(&file, &shared.cancel).ok_or_else(|| said(&WorldError::Cancelled))?;
    let inputs = install.inputs();
    let counted = Counted::over(
        install.indexer(),
        &shared.progress,
        inputs.archives.len() as u64,
        &shared.cancel,
    );
    let (index, report) =
        kept::refresh_with(title.id(), spec, inputs, &counted, &file).map_err(|e| said(&e))?;
    tracing::info!(
        title = title.id(),
        maps = index.maps().len(),
        read = report.read.len(),
        verdict = ?report.verdict,
        "a world's index is held"
    );
    Ok((install, Arc::new(index)))
}

/// Why `error` of a world, as the panel says it: the core's sentence for it, and what the error names.
fn said(error: &WorldError) -> Reason {
    Reason::SaidOf(error.sentence(), error.detail())
}

/// What the thread counts as unread, each thing once.
#[derive(Default)]
pub(super) struct Refusals {
    maps: BTreeMap<MapId, Reason>,
    /// Why a reader refused a map, until the forest says whether it stands unread for it.
    said: HashMap<MapId, Reason>,
    pub(super) models: HashMap<AssetKey, Sentence>,
    pub(super) textures: HashMap<(AssetKey, u64), Sentence>,
}

impl Refusals {
    /// A reader refused the map `map`, labelled `what`, with the sentence `why` and the words `detail`.
    // ⚠ Not counted yet: the forest keeps a body it holds over a read that failed, and such a map is drawn.
    pub(super) fn refused(&mut self, map: MapId, why: Sentence, what: &str, detail: &str) {
        // A reader that names the file itself is not said the file's name twice.
        let of = match (detail.is_empty(), detail.contains(what)) {
            (true, _) => what.to_owned(),
            (false, true) => detail.to_owned(),
            (false, false) => format!("{what}: {detail}"),
        };
        self.said.insert(map, Reason::SaidOf(why, of));
    }

    /// The forest stands without the map `map`, in its words `told`: counted with the reader's sentence where a reader refused it.
    pub(super) fn unread(&mut self, map: MapId, told: &str) {
        let said = self.said.remove(&map);
        (self.maps.entry(map)).or_insert_with(|| {
            // A map no reader of the pool refused, an interior's among them, is said in the words the forest has of it.
            said.unwrap_or_else(|| {
                Reason::SaidOf(sentence!("The map does not read"), told.to_owned())
            })
        });
    }

    /// Each kind and reason once with its count, the most first.
    pub(super) fn counted(&self) -> Vec<Unread> {
        let mut counts: BTreeMap<(Kind, Reason), usize> = BTreeMap::new();
        for why in self.maps.values() {
            *counts.entry((Kind::Map, why.clone())).or_default() += 1;
        }
        for why in self.models.values() {
            *counts.entry((Kind::Model, Reason::Said(*why))).or_default() += 1;
        }
        for why in self.textures.values() {
            *counts
                .entry((Kind::Texture, Reason::Said(*why)))
                .or_default() += 1;
        }
        let mut unread: Vec<Unread> = (counts.into_iter())
            .map(|((kind, why), count)| Unread { kind, why, count })
            .collect();
        unread.sort_by_key(|unread| std::cmp::Reverse(unread.count));
        unread
    }
}
