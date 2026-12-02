use std::any::{Any, TypeId};
use std::collections::HashMap;

pub trait PanelState: Any + Default + Send + Sync {
    const KEY: &'static str;
}

#[derive(Default)]
pub struct PanelStore {
    slots: HashMap<TypeId, (&'static str, Box<dyn Any + Send + Sync>)>,
}

impl std::fmt::Debug for PanelStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut keys: Vec<&str> = self.slots.values().map(|(key, _)| *key).collect();
        keys.sort();
        f.debug_struct("PanelStore").field("slots", &keys).finish()
    }
}

impl PanelStore {
    pub fn get_or_default_mut<T: PanelState>(&mut self) -> &mut T {
        let (_, slot) = self
            .slots
            .entry(TypeId::of::<T>())
            .or_insert_with(|| (T::KEY, Box::new(T::default())));
        slot.downcast_mut::<T>()
            .expect("slot keyed by TypeId::of::<T>() always holds T")
    }

    pub fn get<T: PanelState>(&self) -> Option<&T> {
        self.slots.get(&TypeId::of::<T>())?.1.downcast_ref::<T>()
    }

    pub fn take<T: PanelState>(&mut self) -> T {
        match self.slots.remove(&TypeId::of::<T>()) {
            Some((_, slot)) => *slot
                .downcast::<T>()
                .expect("slot keyed by TypeId::of::<T>() always holds T"),
            None => T::default(),
        }
    }

    pub fn put<T: PanelState>(&mut self, value: T) {
        self.slots
            .insert(TypeId::of::<T>(), (T::KEY, Box::new(value)));
    }

    // Half of the store's contract and reached only by its own tests: a
    // cleared slot must read as `Default` rather than as whatever the last
    // panel left, which is what `take` relies on.
    #[allow(dead_code)]
    pub fn clear(&mut self, key: &'static str) {
        self.slots.retain(|_, (k, _)| *k != key);
    }

    // The store's only way to say what it holds, and the test that a
    // registered panel keeps state across frames has nothing else to assert
    // against.
    #[allow(dead_code)]
    pub fn occupied(&self) -> Vec<&'static str> {
        let mut keys: Vec<&'static str> = self.slots.values().map(|(key, _)| *key).collect();
        keys.sort();
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default, PartialEq, Debug)]
    struct Counter {
        hits: u32,
    }
    impl PanelState for Counter {
        const KEY: &'static str = "test-counter";
    }

    #[test]
    fn a_taken_slot_reads_as_default_and_the_put_back_wins() {
        let mut store = PanelStore::default();
        store.get_or_default_mut::<Counter>().hits = 9;

        let mine = store.take::<Counter>();
        assert_eq!(mine.hits, 9);
        assert_eq!(
            store.get_or_default_mut::<Counter>().hits,
            0,
            "a taken slot must read as Default — this is the hazard, not a bug"
        );
        store.get_or_default_mut::<Counter>().hits = 4;

        store.put(mine);
        assert_eq!(
            store.get_or_default_mut::<Counter>().hits,
            9,
            "the put-back discards what was written while the slot was taken"
        );
    }

    #[test]
    fn a_panel_registered_at_runtime_keeps_state_across_frames() {
        use crate::state::AppState;
        use crate::ui::panel_registry::{self, Panel, PanelContext, PanelId};

        const ID: &str = "acceptance-plugin-panel";

        #[derive(Default)]
        struct Scratch {
            draws: u32,
            last_seen_selection: Option<u64>,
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
        state.selection.select(crate::state::DocumentId(7), 42);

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
            Some(42),
            "the panel drew but could not see the application's selection"
        );
    }
}
