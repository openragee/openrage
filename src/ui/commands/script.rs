//! The commands of a GTA VI script's source, which follow the name under the caret.

use egui::Key;

use super::table::{none_if, Action, Place, Spec, BASE};
use crate::state::{AppState, DocPayload};
use crate::ui::panels::text_editor::script_view::ScriptAsk;
use crate::ui::shortcuts::ShortcutMods;

const NONE: ShortcutMods = ShortcutMods::none();
const SHIFT: ShortcutMods = ShortcutMods {
    ctrl: false,
    control: false,
    shift: true,
    alt: false,
};

fn a_script_in_front(state: &AppState) -> Result<(), &'static str> {
    let script =
        (state.active_document()).is_some_and(|d| matches!(d.payload, DocPayload::Gta6Script(_)));
    none_if(!script, tr!("No GTA VI script is in front"))
}

pub(super) const GO_TO_DEFINITION: Spec = Spec {
    action: Action::ScriptGoToDefinition,
    id: "script_go_to_definition",
    label: tr_key!("Go to definition"),
    category: tr_key!("Text"),
    defaults: &[(NONE, Key::F12)],
    hover: tr_key!("Move the caret to where this script defines the name under it"),
    enabled: a_script_in_front,
    place: Place::TextEditor,
    run: |state, _| state.panels.get_or_default_mut::<ScriptAsk>().definition = true,
    ..BASE
};

pub(super) const FIND_REFERENCES: Spec = Spec {
    action: Action::ScriptFindReferences,
    id: "script_find_references",
    label: tr_key!("Find references"),
    category: tr_key!("Text"),
    defaults: &[(SHIFT, Key::F12)],
    hover: tr_key!("Find every place of this script that spells the name under the caret"),
    enabled: a_script_in_front,
    place: Place::TextEditor,
    run: |state, _| state.panels.get_or_default_mut::<ScriptAsk>().references = true,
    ..BASE
};
