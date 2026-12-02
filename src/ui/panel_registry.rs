use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use crate::render::RenderBridge;
use crate::state::AppState;

pub type PanelId = &'static str;

pub struct PanelContext<'a> {
    pub state: &'a mut AppState,
    pub bridge: Option<&'a mut RenderBridge>,
}

pub trait Panel: Send + Sync + 'static {
    fn id(&self) -> PanelId;

    fn title(&self, state: &AppState) -> String;

    fn draw(&self, ui: &mut egui::Ui, ctx: &mut PanelContext<'_>);
}

pub struct MissingPanel {
    pub id: String,
}

impl MissingPanel {
    pub fn draw(&self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(crate::ui::theme::SPACING_SECTION);
            ui.label(egui::RichText::new(tr!("Panel unavailable")).strong());
            ui.add_space(crate::ui::theme::SPACING_TIGHT);
            ui.label(
                egui::RichText::new(tr!("Nothing provides `{id}`.", id = self.id))
                    .weak()
                    .small(),
            );
            ui.add_space(crate::ui::theme::SPACING_HAIR);
            ui.label(
                egui::RichText::new(tr!(
                    "The saved layout still references it, so it will come back if \
                     whatever provides it is available again."
                ))
                .weak()
                .small(),
            );
        });
    }
}

/// The ids of the five panels Details took the place of, which a saved layout or a plugin may still name.
const BECAME_DETAILS: [&str; 5] = [
    "inspector",
    "properties",
    "garment",
    "weapon",
    "map_selection",
];

/// The ids of panels that are gone and have no panel in their place: a saved layout that names one loses that tab and keeps the rest.
const RETIRED: [&str; 1] = ["preview_settings"];

/// Whether `id` named a panel that is gone, whose tab a saved layout drops.
pub fn retired(id: &str) -> bool {
    RETIRED.contains(&id)
}

/// The id a panel goes by now, for one a file or a plugin names.
pub fn current(id: &str) -> &str {
    if BECAME_DETAILS.contains(&id) {
        crate::ui::panels::registry::ids::DETAILS
    } else {
        id
    }
}

#[derive(Default)]
pub struct PanelRegistry {
    panels: HashMap<PanelId, &'static dyn Panel>,
    order: Vec<PanelId>,
}

impl PanelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, panel: &'static dyn Panel) {
        let id = panel.id();
        if self.panels.insert(id, panel).is_none() {
            self.order.push(id);
        }
    }

    pub fn get(&self, id: PanelId) -> Option<&'static dyn Panel> {
        self.resolve(id)
    }

    /// The same lookup for an id whose lifetime is not `'static` yet, which
    /// is every id that came out of a file.
    pub fn resolve(&self, id: &str) -> Option<&'static dyn Panel> {
        self.panels.get(current(id)).copied()
    }

    pub fn panels(&self) -> impl Iterator<Item = &'static dyn Panel> + '_ {
        self.order.iter().filter_map(|id| self.get(id))
    }
}

fn live() -> &'static RwLock<PanelRegistry> {
    static LIVE: OnceLock<RwLock<PanelRegistry>> = OnceLock::new();
    LIVE.get_or_init(|| RwLock::new(crate::ui::panels::registry::builtin()))
}

// ⚠ Refuses an id already present rather than replacing it, unlike the other
// three registries, so a plugin cannot supersede a builtin panel.
pub fn register(panel: &'static dyn Panel) -> bool {
    let mut registry = live()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if registry.get(panel.id()).is_some() {
        return false;
    }
    registry.register(panel);
    true
}

pub fn get(id: PanelId) -> Option<&'static dyn Panel> {
    live()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(id)
}

/// A `PanelId` for a name read from outside the program.
///
/// ⚠ **An id nothing provides still has to become a `PanelId`**, or a saved
/// layout could not carry one and [`MissingPanel`] would never render. A
/// registered id resolves to the registry's own `'static`; anything else is
/// leaked once and reused, so the cost is one allocation per *distinct*
/// unknown name and not one per load. The caller is what bounds how many
/// distinct names can arrive — see `src/ui/dock_layout.rs`.
pub fn intern(id: &str) -> PanelId {
    if let Some(panel) = live()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve(id)
    {
        return panel.id();
    }

    static LEAKED: OnceLock<RwLock<HashMap<String, PanelId>>> = OnceLock::new();
    let leaked = LEAKED.get_or_init(|| RwLock::new(HashMap::new()));

    if let Some(found) = leaked
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(id)
    {
        return found;
    }
    let mut table = leaked
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    table
        .entry(id.to_string())
        .or_insert_with(|| Box::leak(id.to_string().into_boxed_str()))
}

/// Every registered panel, in registration order.
pub fn all() -> Vec<&'static dyn Panel> {
    live()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .panels()
        .collect()
}

pub fn title_of(id: PanelId, state: &AppState) -> String {
    match get(id) {
        Some(panel) => panel.title(state),
        None => format!("{id}?"),
    }
}

pub fn draw_panel(id: PanelId, ui: &mut egui::Ui, ctx: &mut PanelContext<'_>) {
    match get(id) {
        Some(panel) => panel.draw(ui, ctx),
        None => MissingPanel { id: id.to_string() }.draw(ui),
    }
}
