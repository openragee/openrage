use std::collections::BTreeSet;

use super::document::DocumentId;

/// What is selected: one focused row, and the rows selected alongside it.
///
/// ⚠ **The focus is what every single-row reader sees**: `selected` returns one
/// id, and only [`Selection::selected_ids`] reveals the rest. Only rows in the
/// focus's document can be selected together — a bulk operation across two
/// archives has no single destination.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    current: Option<(DocumentId, u64)>,
    path: Option<or_editor::PackPath>,
    also: BTreeSet<u64>,
    anchor: Option<u64>,
}

impl Selection {
    pub fn select(&mut self, doc: DocumentId, id: u64) {
        self.current = Some((doc, id));
        self.path = None;
        self.also.clear();
        self.anchor = Some(id);
    }

    pub fn select_described(&mut self, doc: DocumentId, path: or_editor::PackPath) {
        self.current = Some((doc, described_id(&path)));
        self.path = Some(path);
        self.also.clear();
        self.anchor = None;
    }

    /// Ctrl-click: add a row to the selection or take it out, without
    /// touching the rest.
    pub fn toggle(&mut self, doc: DocumentId, id: u64) {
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
    pub fn select_range(&mut self, doc: DocumentId, id: u64, order: &[u64]) {
        let (anchor, last) = match (self.current, self.anchor) {
            (Some((d, last)), Some(anchor)) if d == doc && self.path.is_none() => (anchor, last),
            _ => return self.select(doc, id),
        };
        let place = |row: u64| order.iter().position(|&seen| seen == row);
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

    pub fn selected(&self, doc: DocumentId) -> Option<u64> {
        match self.current {
            Some((d, id)) if d == doc => Some(id),
            _ => None,
        }
    }

    /// Every selected id in `doc`, the focus first.
    pub fn selected_ids(&self, doc: DocumentId) -> Vec<u64> {
        match self.current {
            Some((d, id)) if d == doc => std::iter::once(id)
                .chain(self.also.iter().copied())
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn is_selected(&self, doc: DocumentId, id: u64) -> bool {
        match self.current {
            Some((d, focus)) if d == doc => focus == id || self.also.contains(&id),
            _ => false,
        }
    }

    /// The rows a drag of `id` carries: every row selected when `id` is one of them, else `id` alone.
    pub fn dragged(&self, doc: DocumentId, id: u64) -> Vec<u64> {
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
    pub fn current(&self) -> Option<(DocumentId, u64)> {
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

    fn sorted(mut ids: Vec<u64>) -> Vec<u64> {
        ids.sort_unstable();
        ids
    }

    /// The on-screen order deliberately disagrees with id order, so a range
    /// computed over ids selects different rows from one computed over what
    /// the user sees.
    const ON_SCREEN: [u64; 7] = [40, 12, 7, 33, 21, 5, 18];

    #[test]
    fn a_range_after_the_off_screen_anchor_was_taken_out_spans_from_the_last_row_clicked() {
        // 999 is the folder the listing shows, which the listing does not list
        let mut sel = Selection::default();
        sel.select(crate::state::DocumentId(1), 999);
        sel.toggle(crate::state::DocumentId(1), 12);
        sel.toggle(crate::state::DocumentId(1), 999);
        assert_eq!(sel.selected_ids(crate::state::DocumentId(1)), vec![12]);
        sel.select_range(crate::state::DocumentId(1), 33, &ON_SCREEN);
        assert_eq!(
            sorted(sel.selected_ids(crate::state::DocumentId(1))),
            vec![7, 12, 33],
            "a Shift click spans from the row clicked last when the anchor is not on screen"
        );
    }
}
