pub use crate::state::panel_state::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_registered_at_runtime_keeps_state_across_frames() {
        use crate::state::AppState;
        use crate::ui::panel_registry::{self, Panel, PanelContext, PanelId};

        const ID: &str = "acceptance-plugin-panel";

        #[derive(Default)]
        struct Scratch {
            draws: u32,
            last_seen_selection: Option<crate::state::SelectionKey>,
        }
        impl PanelState for Scratch {
            const KEY: &'static str = ID;
        }

        struct PluginPanel;
        impl Panel for PluginPanel {
            fn id(&self) -> PanelId {
                ID
            }
            fn title(&self, _state: &AppState) -> String {
                "Plugin".to_string()
            }
            fn draw(&self, ui: &mut egui::Ui, ctx: &mut PanelContext<'_>) {
                let selected = ctx.state.selection.current().map(|(_, id)| id);
                let scratch = ctx.state.panels.get_or_default_mut::<Scratch>();
                scratch.draws += 1;
                scratch.last_seen_selection = selected;
                ui.label(format!("drawn {} time(s)", scratch.draws));
            }
        }
        static PLUGIN: PluginPanel = PluginPanel;

        assert!(
            panel_registry::register(&PLUGIN),
            "nothing else should own this id"
        );

        let mut state = AppState::default();
        state.selection.select(
            crate::state::DocumentId(7),
            crate::state::SelectionKey::Row(42),
        );

        for _ in 0..3 {
            egui::__run_test_ui(|ui| {
                let mut panel_ctx = PanelContext {
                    state: &mut state,
                    bridge: None,
                };
                panel_registry::draw_panel(ID, ui, &mut panel_ctx);
            });
        }

        let scratch = state.panels.get_or_default_mut::<Scratch>();
        assert_eq!(
            scratch.draws, 3,
            "the panel's own state did not survive between frames"
        );
        assert_eq!(
            scratch.last_seen_selection,
            Some(crate::state::SelectionKey::Row(42)),
            "the panel drew but could not see the application's selection"
        );
    }
}
