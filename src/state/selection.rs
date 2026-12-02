use std::collections::BTreeSet;

use super::document::{DocumentId, RpfNodeId};

/// A typed, non-colliding key for any selectable row or item in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum SelectionKey {
    /// The document itself rather than a row inside it.
    #[default]
    DocRoot,
    /// A format's own root node (for example the root bound of a `.ybn` or GTA VI bound).
    Root,
    /// An entry or folder in an RPF, folder or game-root archive tree.
    ArchiveNode(RpfNodeId),
    /// A description-derived row addressed by the hash of its `PackPath`.
    Described(u64),
    /// A LOD, model and optional geometry inside a standalone drawable or fragment.
    Lod {
        lod: u8,
        model: u16,
        geom: Option<u32>,
    },
    /// A shader index in a standalone drawable.
    Shader(u32),
    /// A bone index in a standalone drawable's skeleton.
    Skeleton(u32),
    /// A light index in a standalone drawable.
    Light(u32),
    /// A node index in a standalone drawable's embedded bound (`0` is the bound root).
    Bound(u32),
    /// An embedded texture of a standalone drawable, identified by its name hash.
    DrawableTexture(u64),
    /// The embedded texture dictionary section header of a standalone drawable.
    DrawableTextureDict,
    /// A polygon of a `.ynv` navmesh, numbered as the quadtree's polygon array holds them.
    NavPolygon(usize),
    /// A primitive of one geometry child in a GTA VI composite bound.
    BoundPolygon { child: usize, primitive: usize },
    /// A texture inside a `.ytd` texture dictionary, identified by its name hash.
    YtdTexture(u64),
    /// An entry (or sub-part of an entry) inside a dictionary (`YDD`, `YCD`, `YLD`, `YED`,
    /// `YFD`, `YPT` models, `YFT` physics bounds, or GTA VI drawables/filters).
    DictEntry { hash: u32, part: DictPart },
    /// A `.ypt` effect rule by index.
    YptEffect(usize),
    /// A `.ypt` event emitter slot inside an effect rule.
    YptEmitter { effect: usize, emitter: usize },
    /// A `.ypt` emitter rule in the emitter library by index.
    YptEmitterLib(usize),
    /// A `.ypt` particle rule in the particle library by index.
    YptParticleLib(usize),
    /// A texture inside a `.ypt`'s embedded texture dictionary, identified by its name hash.
    YptTexture(u64),
    /// The embedded texture dictionary section header of a `.ypt`.
    YptTextureDict,
    /// The embedded model dictionary section header of a `.ypt`.
    YptModelDict,
    /// A creation, target or attractor domain on a `.ypt` event emitter.
    YptDomain {
        effect: usize,
        emitter: usize,
        kind: YptDomainKind,
    },
    /// A behaviour on a `.ypt` particle rule.
    YptBehaviour { particle: usize, behaviour: usize },
    /// A group (and optional track) inside a GTA VI expression set.
    ExpressionTrack { group: usize, track: Option<usize> },
    /// A flat row index for list, table or simple tree formats.
    Row(u64),
}

/// Which part of a dictionary entry is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DictPart {
    Whole,
    Lod {
        lod: u8,
        model: u8,
        geom: Option<u16>,
    },
    Shader(u32),
    Bone(u32),
    Light(u32),
    Bound(u32),
    Texture(u32),
    TexturesSection,
}

/// Which domain of a `.ypt` event emitter is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum YptDomainKind {
    Creation,
    Target,
    Attractor,
}

impl SelectionKey {
    pub fn dict_entry(hash: u32) -> Self {
        Self::DictEntry {
            hash,
            part: DictPart::Whole,
        }
    }

    pub fn dict_part(hash: u32, part: DictPart) -> Self {
        Self::DictEntry { hash, part }
    }

    pub fn ybn_node(index: u64) -> Self {
        if index == 0 {
            Self::Root
        } else {
            Self::Row(index)
        }
    }

    pub fn archive_node(self) -> Option<RpfNodeId> {
        match self {
            Self::ArchiveNode(id) => Some(id),
            _ => None,
        }
    }

    pub fn dict_hash(self) -> Option<u32> {
        match self {
            Self::DictEntry { hash, .. } => Some(hash),
            _ => None,
        }
    }

    pub fn nav_polygon(self) -> Option<usize> {
        match self {
            Self::NavPolygon(index) => Some(index),
            _ => None,
        }
    }

    pub fn row(self) -> Option<u64> {
        match self {
            Self::Row(row) => Some(row),
            _ => None,
        }
    }
}

/// What is selected: one focused row, and the rows selected alongside it.
///
/// ⚠ **The focus is what every single-row reader sees**: `selected` returns one
/// key, and only [`Selection::selected_ids`] reveals the rest. Only rows in the
/// focus's document can be selected together — a bulk operation across two
/// archives has no single destination.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    current: Option<(DocumentId, SelectionKey)>,
    path: Option<or_editor::PackPath>,
    also: BTreeSet<SelectionKey>,
    anchor: Option<SelectionKey>,
}

impl Selection {
    pub fn select(&mut self, doc: DocumentId, id: SelectionKey) {
        self.current = Some((doc, id));
        self.path = None;
        self.also.clear();
        self.anchor = Some(id);
    }

    pub fn select_described(&mut self, doc: DocumentId, path: or_editor::PackPath) {
        self.current = Some((doc, SelectionKey::Described(described_id(&path))));
        self.path = Some(path);
        self.also.clear();
        self.anchor = None;
    }

    /// Ctrl-click: add a row to the selection or take it out, without
    /// touching the rest.
    pub fn toggle(&mut self, doc: DocumentId, id: SelectionKey) {
        let Some((current_doc, current_id)) = self.current else {
            return self.select(doc, id);
        };
        if current_doc != doc || self.path.is_some() {
            return self.select(doc, id);
        }
        self.anchor = Some(id);
        if current_id == id {
            match self.also.pop_first() {
                Some(next) => self.current = Some((doc, next)),
                None => self.current = None,
            }
        } else if !self.also.remove(&id) {
            self.also.insert(current_id);
            self.current = Some((doc, id));
        }
    }

    /// Shift-click: select every row from the anchor to `id` in `order`, which
    /// is the order the rows are on screen.
    ///
    /// ⚠ **The range is a span of the visible order, not of ids.** Node ids
    /// are allocation order, so a sorted or filtered view would select rows
    /// the user never saw between the two they clicked. An anchor missing from
    /// `order` — scrolled into a collapsed folder, or the folder the listing shows, which it does
    /// not list — spans from the row clicked last, and a selection with neither on screen
    /// starts over rather than guessing where it was.
    pub fn select_range(&mut self, doc: DocumentId, id: SelectionKey, order: &[SelectionKey]) {
        let (anchor, last) = match (self.current, self.anchor) {
            (Some((d, last)), Some(anchor)) if d == doc && self.path.is_none() => (anchor, last),
            _ => return self.select(doc, id),
        };
        let place = |row: SelectionKey| order.iter().position(|&seen| seen == row);
        let (Some(from), Some(to)) = (place(anchor).or_else(|| place(last)), place(id)) else {
            return self.select(doc, id);
        };
        let (lo, hi) = (from.min(to), from.max(to));
        self.also = order[lo..=hi]
            .iter()
            .copied()
            .filter(|&r| r != id)
            .collect();
        self.current = Some((doc, id));
    }

    pub fn described(&self, doc: DocumentId) -> Option<&or_editor::PackPath> {
        match self.current {
            Some((d, _)) if d == doc => self.path.as_ref(),
            _ => None,
        }
    }

    pub fn clear(&mut self, doc: DocumentId) {
        if matches!(self.current, Some((d, _)) if d == doc) {
            self.clear_all();
        }
    }

    pub fn clear_all(&mut self) {
        self.current = None;
        self.path = None;
        self.also.clear();
        self.anchor = None;
    }

    pub fn forget(&mut self, doc: DocumentId) {
        self.clear(doc);
    }

    pub fn selected(&self, doc: DocumentId) -> Option<SelectionKey> {
        match self.current {
            Some((d, id)) if d == doc => Some(id),
            _ => None,
        }
    }

    /// Every selected key in `doc`, the focus first.
    pub fn selected_ids(&self, doc: DocumentId) -> Vec<SelectionKey> {
        match self.current {
            Some((d, id)) if d == doc => std::iter::once(id)
                .chain(self.also.iter().copied())
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn is_selected(&self, doc: DocumentId, id: SelectionKey) -> bool {
        match self.current {
            Some((d, focus)) if d == doc => focus == id || self.also.contains(&id),
            _ => false,
        }
    }

    /// The rows a drag of `id` carries: every row selected when `id` is one of them, else `id` alone.
    pub fn dragged(&self, doc: DocumentId, id: SelectionKey) -> Vec<SelectionKey> {
        let rows = self.selected_ids(doc);
        if rows.contains(&id) {
            rows
        } else {
            vec![id]
        }
    }

    // The whole selection, where every production caller wants one half of
    // it. Kept because `panel_state`'s runtime-registered panel reads it:
    // a panel with no `AppState` field has no other route to the selection.
    pub fn current(&self) -> Option<(DocumentId, SelectionKey)> {
        self.current
    }
}

fn described_id(path: &or_editor::PackPath) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut ids: Vec<SelectionKey>) -> Vec<SelectionKey> {
        ids.sort_unstable();
        ids
    }

    fn row(n: u64) -> SelectionKey {
        SelectionKey::Row(n)
    }

    /// The on-screen order deliberately disagrees with id order, so a range
    /// computed over ids selects different rows from one computed over what
    /// the user sees.
    const ON_SCREEN: [SelectionKey; 7] = [
        SelectionKey::Row(40),
        SelectionKey::Row(12),
        SelectionKey::Row(7),
        SelectionKey::Row(33),
        SelectionKey::Row(21),
        SelectionKey::Row(5),
        SelectionKey::Row(18),
    ];

    #[test]
    fn a_range_after_the_off_screen_anchor_was_taken_out_spans_from_the_last_row_clicked() {
        // 999 is the folder the listing shows, which the listing does not list
        let mut sel = Selection::default();
        sel.select(crate::state::DocumentId(1), row(999));
        sel.toggle(crate::state::DocumentId(1), row(12));
        sel.toggle(crate::state::DocumentId(1), row(999));
        assert_eq!(sel.selected_ids(crate::state::DocumentId(1)), vec![row(12)]);
        sel.select_range(crate::state::DocumentId(1), row(33), &ON_SCREEN);
        assert_eq!(
            sorted(sel.selected_ids(crate::state::DocumentId(1))),
            vec![row(7), row(12), row(33)],
            "a Shift click spans from the row clicked last when the anchor is not on screen"
        );
    }
}
