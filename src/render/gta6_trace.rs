//! The first traced picture in Shaded for the active document: what its arena is of, and what the
//! Shaded line says of the sun's mask `or_renderer::gta6::trace` writes.

use or_renderer::game_shaders::meshlets::MeshletScene;
use or_renderer::gta6::trace::{Line, Shadow, TraceState};

use crate::state::{AppState, DocumentId};

/// What an arena is of: the document, what it held when it was read, the drawable picked in it
/// and the level drawn.
pub(crate) type Of = (DocumentId, u64, Option<crate::state::SelectionKey>, usize);

fn of(state: &AppState) -> Option<Of> {
    let doc = state.active_document()?;
    let selection = state.selection.selected(doc.id);
    Some((
        doc.id,
        doc.payload_epoch(),
        selection,
        state.preview_scene.lod,
    ))
}

fn shadow_map(why: &str) -> String {
    tr!(
        "The sun's shadow: the shadow map, since the traced pass does not run: {why}",
        why = why,
    )
    .to_string()
}

fn building() -> String {
    tr!("The sun's shadow: the shadow map, while the traced pass is built").to_string()
}

/// What the Shaded line says of the body that tests the walk's nodes.
fn body(queried: bool) -> String {
    match queried {
        true => tr!("The traced walk tests each node by the device's ray query").to_string(),
        false => tr!("The traced walk tests each node in software").to_string(),
    }
}

/// `line` as a person reads it.
fn worded(line: &Line) -> String {
    let said = match &line.shadow {
        Shadow::Map(why) => shadow_map(why),
        Shadow::Building => building(),
        Shadow::Traced { queried } => format!(
            "{}\n{}",
            tr!("The sun's shadow: traced by GTA VI's own walk, translated, under the editor's rays in a compute pass; its cutout surfaces are traced solid"),
            body(*queried)
        ),
    };
    match line.posed {
        false => said,
        true => format!(
            "{said}\n{}",
            tr!("The traced shadow is of the model at rest: a posed model's triangles are not computed on the CPU")
        ),
    }
}

/// Advance the traced writer of the sun's mask for this frame of `scene`, of the active document's
/// drawable: whether what the Shaded line says of it changed.
pub(crate) fn refresh(
    trace: &mut TraceState<Of>,
    devices: (&wgpu::Device, &wgpu::Queue),
    scene: Option<&MeshletScene>,
    state: &AppState,
) -> bool {
    let drawn = of(state)
        .zip(super::gta6_meshlets::drawn_level(state))
        .map(|(of, (_, models))| (of, models));
    let posed = !state.animation.session.skin_matrices.is_empty();
    let moved = trace.refresh(devices, scene, drawn, posed);
    if let Some(line) = trace.line().filter(|_| moved) {
        tracing::info!(said = %worded(line), "the sun's mask of a GTA VI model");
    }
    moved
}

/// `said` with what the traced writer says of the sun's mask, where the aid asks for one.
pub(crate) fn said(trace: &TraceState<Of>, said: String) -> String {
    match trace.line() {
        Some(line) => format!("{said}\n{}", worded(line)),
        None => said,
    }
}
