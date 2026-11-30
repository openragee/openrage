//! A scanned GTA VI fragment's glass panes, each outlined by its corners while Collision is on.

use or_io::gta6::headerless::{GlassPane, Resource};
use or_renderer::LineVertex;

use crate::state::{AppState, DocPayload};

const PANE: [f32; 4] = [0.55, 0.90, 1.0, 1.0];

/// The outline of each glass pane of the active GTA VI fragment whose owner group places it.
pub(crate) fn pane_lines(state: &AppState) -> Vec<LineVertex> {
    let Some(DocPayload::Gta6Drawable(resource)) = state.active_document().map(|d| &d.payload)
    else {
        return Vec::new();
    };
    match &**resource {
        Resource::DrawableWithBound(r) => match &r.fragment.panes {
            Some(Ok(panes)) => outlines(panes),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// Each placed pane's four edges, two vertices an edge.
fn outlines(panes: &[GlassPane]) -> Vec<LineVertex> {
    let mut out = Vec::new();
    for c in panes.iter().filter_map(|p| p.corners) {
        for (k, from) in c.iter().enumerate() {
            out.push(LineVertex::new(*from, PANE));
            out.push(LineVertex::new(c[(k + 1) % 4], PANE));
        }
    }
    out
}
