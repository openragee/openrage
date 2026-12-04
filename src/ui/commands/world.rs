//! The commands of the World view of a world drawn through the seam: the manipulator's tools, the copy of what is selected and
//! letting it go, read by the view itself while it holds the keys.

use egui::Key;
use or_world::caps::Capability;
use or_world::gizmo::Mode;

use super::table::{none_if, Action, Place, Spec, BASE};
use crate::state::AppState;
use crate::ui::shortcuts::ShortcutMods;

const NO_WORLD: &str = tr_key!("Show the World screen of a game whose world can be changed first");
const NOTHING_SELECTED: &str = tr_key!("Click an object in the World view first");

/// A world held that is drawn through the seam and names what a click meets.
fn a_world(state: &AppState) -> Result<(), &'static str> {
    let held = crate::ui::panels::world_viewer::fed(state)
        && (state.world.peek()).is_some_and(|session| session.caps().has(Capability::Pick));
    none_if(!held, crate::i18n::tr(NO_WORLD))
}

/// A world on show whose objects a project changes.
fn a_world_to_change(state: &AppState) -> Result<(), &'static str> {
    a_world(state)?;
    let edits = (state.world.peek()).is_some_and(|session| session.caps().has(Capability::Edits));
    none_if(!edits, crate::i18n::tr(NO_WORLD))
}

/// A world on show whose selection the manipulator changes: one a project changes, or a GTA VI world, whose maps' documents do.
fn a_world_with_tools(state: &AppState) -> Result<(), &'static str> {
    let edits = (state.world.peek()).is_some_and(|session| session.caps().has(Capability::Edits));
    match state.world_is_of_documents() && edits {
        true => Ok(()),
        false => a_world_to_change(state),
    }
}

/// Whether Delete takes out what the World view has selected: a GTA VI world refuses what has no record of its own, with its reason.
pub(super) fn deletes(state: &AppState) -> Result<(), &'static str> {
    selected(state)?;
    let refused = (state.world.peek())
        .filter(|_| state.world_is_of_documents())
        .and_then(|session| session.document_edits()?.picked_takes_edits().err());
    refused.map_or(Ok(()), |why| Err(crate::i18n::tr(why.key())))
}

/// A world on show that names what a click meets: one drawn through the seam, or a GTA VI world.
fn a_world_to_pick_in(state: &AppState) -> Result<(), &'static str> {
    match state.world_is_of_documents() {
        true => Ok(()),
        false => a_world(state),
    }
}

/// Something selected in the World view.
pub(super) fn selected(state: &AppState) -> Result<(), &'static str> {
    let picked = (state.world.peek()).is_some_and(|session| session.picking().picked().is_some());
    none_if(!picked, crate::i18n::tr(NOTHING_SELECTED))
}

/// Whether the tool in use is `mode`.
fn tool_is(state: &AppState, mode: Mode) -> bool {
    state.workbench.maps.world_tool.mode == mode
}

/// Make `mode` the manipulator's tool, unless a drag is under way.
fn choose(state: &mut AppState, mode: Mode) {
    let tool = &mut state.workbench.maps.world_tool;
    if !tool.dragging() {
        tool.mode = mode;
    }
}

const TOOL: Spec = Spec {
    category: tr_key!("World"),
    enabled: a_world_with_tools,
    place: Place::World,
    by_position: true,
    ..BASE
};

pub(super) const TOOL_MOVE: Spec = Spec {
    action: Action::WorldToolMove,
    id: "world_tool_move",
    label: tr_key!("Move tool"),
    defaults: &[(ShortcutMods::none(), Key::Num2)],
    hover: tr_key!("A drag of the manipulator in the World view moves the selected object"),
    checked: Some(|state| tool_is(state, Mode::Move)),
    run: |state, _| choose(state, Mode::Move),
    ..TOOL
};

pub(super) const TOOL_TURN: Spec = Spec {
    action: Action::WorldToolTurn,
    id: "world_tool_turn",
    label: tr_key!("Turn tool"),
    defaults: &[(ShortcutMods::none(), Key::Num3)],
    hover: tr_key!("A drag of the manipulator in the World view turns the selected object"),
    checked: Some(|state| tool_is(state, Mode::Rotate)),
    run: |state, _| choose(state, Mode::Rotate),
    ..TOOL
};

pub(super) const TOOL_SCALE: Spec = Spec {
    action: Action::WorldToolScale,
    id: "world_tool_scale",
    label: tr_key!("Scale tool"),
    defaults: &[(ShortcutMods::none(), Key::Num4)],
    hover: tr_key!("A drag of the manipulator in the World view scales the selected object"),
    checked: Some(|state| tool_is(state, Mode::Scale)),
    run: |state, _| choose(state, Mode::Scale),
    ..TOOL
};

pub(super) const DUPLICATE: Spec = Spec {
    action: Action::WorldDuplicate,
    id: "world_duplicate",
    label: tr_key!("Duplicate the selected object"),
    category: tr_key!("World"),
    defaults: &[(ShortcutMods::ctrl(), Key::D)],
    hover: tr_key!("Put a copy of the object selected in the World view beside it, in the project's map of added objects"),
    enabled: |state| {
        a_world_to_change(state)?;
        selected(state)
    },
    place: Place::World,
    run: |state, _| state.duplicate_world_selection(),
    ..BASE
};

pub(super) const LET_GO: Spec = Spec {
    action: Action::WorldLetGo,
    id: "world_let_go",
    label: tr_key!("Select nothing in the World view"),
    category: tr_key!("World"),
    defaults: &[(ShortcutMods::none(), Key::Escape)],
    hover: tr_key!("Let go of the object selected in the World view"),
    enabled: |state| {
        a_world_to_pick_in(state)?;
        selected(state)
    },
    place: Place::World,
    run: |state, _| {
        if let Some(session) = state.world.session() {
            session.clear_pick();
        }
    },
    ..BASE
};
