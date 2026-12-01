//! The World screen of a world drawn through the seam: the view flown through, and beside it the
//! sections the session's capabilities and its title's options state, with no section of GTA VI's.
//!
//! ⚠ An option is chosen at open: a change of one opens the world again, with an index of its own.

use glam::{Vec2, Vec3};
use or_renderer::FlyCamera;
use or_world::caps::{Capability, WorldCaps};
use or_world::contract::NodeName;
use or_world::gizmo::{Mode, View};
use or_world::pick::Picked;
use or_world::slots::{Choices, OptionId, OptionKind, OptionValue};
use or_world::streaming::Level;

use super::log::grouped;
use super::world_viewer::{whole_window, Capture, Pose, CLEAN, VIEW_MIN};
use super::world_viewer_change::{change, turn_of, Typed};
use super::world_viewer_keys as view_keys;
use crate::render::RenderBridge;
use crate::state::prefs::Game;
use crate::state::workbench::NoWorldEdit;
use crate::state::world_session::{ray_through, Kind, Picking, Standing, Undrawn, Unread, Waiting};
use crate::state::AppState;
use crate::ui::accessible_name::named;
use crate::ui::commands::{self, Action};
use crate::ui::panels::settings::SettingsCategory;
use crate::ui::theme;
use or_renderer::ShadingMode;

/// How many reasons the list of what could not be read shows before it scrolls.
const UNREAD_ROWS: f32 = 10.0;

/// One section of the panel beside a fed world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// What stands between the person and the world.
    Blocked,
    Hour,
    GoTo,
    /// What a click of the view picked, for a world that names what a pick meets.
    Selection,
    /// What the title lets a person choose at open.
    Options,
    Streaming,
    /// The weather the world is looked at under, for a world whose maps a weather gates.
    Weather,
    Unread,
}

/// The sections a world of `caps` and `options` shows while it stands as `standing` with `unread` reasons unread, in their order.
pub fn sections(
    caps: WorldCaps,
    options: &[OptionKind],
    standing: &Standing,
    unread: usize,
) -> Vec<Section> {
    let open = matches!(standing, Standing::Open);
    let mut out = Vec::new();
    if !open {
        out.push(Section::Blocked);
    }
    if open {
        out.extend([Section::Hour, Section::GoTo]);
        if caps.has(Capability::Pick) {
            out.push(Section::Selection);
        }
    }
    if !options.is_empty() {
        out.push(Section::Options);
    }
    if open {
        out.push(Section::Streaming);
        if caps.has(Capability::WeatherGate) {
            out.push(Section::Weather);
        }
        if unread > 0 {
            out.push(Section::Unread);
        }
    }
    out
}

/// What the panel says of a world a person chose to see in Shaded.
struct Shaded {
    /// Whether this world may be drawn in Shaded, or why not.
    offered: super::viewport_mode_pills::WorldShaded,
    /// What the last frame drew by the game's own shaders and left out; none where it is drawn in Material.
    report: Option<or_renderer::world::FedReport>,
    /// Whether the overlay marks what its own shader does not draw.
    marked: bool,
}

/// The most reasons the Shaded section lists.
const MOST_REASONS: usize = 6;

/// Say what a Shaded frame of the world drew by the game's own shaders, what it left out and what is not fed yet; the new setting of the marks where a person switched them.
fn shaded_section(ui: &mut egui::Ui, shaded: &Shaded) -> Option<bool> {
    ui.strong(tr!("Shaded"));
    let Some(report) = &shaded.report else {
        // The frame is Material, and says why.
        match &shaded.offered {
            Err(why) => warned(ui, why),
            Ok(()) => warned(
                ui,
                tr!("Drawn in Material: no pack of the game's shaders is read"),
            ),
        }
        return None;
    };
    let meshes = |listed: &std::collections::BTreeMap<(String, String), usize>| {
        listed.values().sum::<usize>()
    };
    said(
        ui,
        &tr!(
            "{own} meshes are drawn by their own shader, {stood_in} by the game's default shader, and {left} are not drawn",
            own = report.own,
            stood_in = meshes(&report.by_default),
            left = meshes(&report.refused)
        ),
    );
    // Each effect that is not drawn by its own shader, with the reason as the renderer gives it.
    let reasons = report.by_default.iter().chain(&report.refused);
    for ((effect, why), count) in reasons.take(MOST_REASONS) {
        said(ui, &format!("{effect}: {why} ({count})"));
    }
    let later: usize = report.not_drawn_yet.values().sum();
    if later > 0 {
        said(
            ui,
            &tr!(
                "{count} meshes that blend, decals and water are not drawn yet",
                count = later
            ),
        );
    }
    let building = report.pipelines.building();
    if building > 0 {
        said(
            ui,
            &tr!("{count} shaders are still being built", count = building),
        );
    }
    let mut marked = shaded.marked;
    let switched = ui
        .checkbox(&mut marked, tr!("Mark what its own shader does not draw"))
        .changed();
    said(
        ui,
        tr!("Not fed yet, and drawn as for one model alone: each entity's ambient light and fade, the tint palette, the interior flag, the lights, the clouds, the water, the wind, and an exposure measured from the frame"),
    );
    switched.then_some(marked)
}

/// What the panel holds between frames: the place typed, and the options being chosen.
#[derive(Default)]
pub struct Fields {
    place: String,
    refused: bool,
    /// The game the options below are being chosen for.
    of: Option<Game>,
    options: Vec<(OptionId, OptionValue)>,
    /// The pose being typed for what is selected.
    typed: Option<Typed>,
}

impl crate::ui::panel_state::PanelState for Fields {
    const KEY: &'static str = "world-plain-fields";
}

fn said(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(theme::TEXT_SECONDARY));
}

pub(super) fn warned(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).color(theme::WARNING));
}

/// What stands in the way of the world of `game`, as one line; `None` once it is open.
fn blocked_line(game: Game, standing: &Standing) -> Option<String> {
    match standing {
        Standing::Opening(done) => Some(tr!(
            "Indexing the world of {game}: {percent} %",
            game = game.label(),
            percent = (done * 100.0).round() as u32
        )),
        Standing::Failed(why) => Some(tr!(
            "The world of {game} did not open: {why}",
            game = game.label(),
            why = why
        )),
        Standing::Open => None,
    }
}

/// What a world still waits for, as the corner of the view says it; `None` once nothing is.
fn loading_line(waiting: Waiting) -> Option<String> {
    let mut parts = Vec::new();
    if waiting.maps > 0 {
        parts.push(tr_n!("{count} map", "{count} maps", waiting.maps));
    }
    if waiting.models > 0 {
        parts.push(tr_n!("{count} model", "{count} models", waiting.models));
    }
    if waiting.textures > 0 {
        parts.push(tr_n!(
            "{count} texture",
            "{count} textures",
            waiting.textures
        ));
    }
    (!parts.is_empty()).then(|| tr!("Still loading: {what}", what = parts.join(", ")))
}

/// The position or the camera line `text` states: three numbers are a place the camera is put over, looking as it did.
fn place_of(text: &str, from: &Pose) -> Result<Pose, String> {
    let numbers: Vec<f32> = (text.split(|c: char| c.is_whitespace() || c == ','))
        .filter(|word| !word.is_empty())
        .map_while(|word| word.parse::<f32>().ok().filter(|n| n.is_finite()))
        .collect();
    let words = text.split(|c: char| c.is_whitespace() || c == ',');
    match (&numbers[..], words.filter(|word| !word.is_empty()).count()) {
        (&[x, y, z], 3) => Ok(Pose {
            position: Vec3::new(x, y, z),
            ..*from
        }),
        _ => Pose::read(text),
    }
}

/// How far from a thing of radius `radius` the camera is put to look at it, in metres: the whole of its sphere in a field of view of 60 degrees, and never nearer than a prop is seen whole from.
fn seen_from(radius: f32) -> f32 {
    (radius * 2.2).max(6.0)
}

/// `camera` moved to look at `picked` the way it looks now.
pub fn looking_at(camera: &FlyCamera, picked: &Picked) -> FlyCamera {
    let [x, y, z, radius] = picked.sphere;
    let mut camera = camera.clone();
    camera.position = Vec3::new(x, y, z) - camera.forward() * seen_from(radius);
    camera
}

/// A position as the script templates take a vector, to three decimals; as three numbers where the templates do not read.
pub fn position_text(at: Vec3) -> String {
    use or_world_gta5::script_text::ScriptForms;
    // Read once: the section writes a position at every frame it draws.
    static FORMS: std::sync::OnceLock<Option<ScriptForms>> = std::sync::OnceLock::new();
    let forms = FORMS.get_or_init(|| ScriptForms::built_in().ok()).as_ref();
    let written = forms.and_then(|forms| forms.form("lua")?.place(at, None, 3).ok());
    written.unwrap_or_else(|| format!("{:.3}, {:.3}, {:.3}", at.x, at.y, at.z))
}

/// A level of detail by the name the game's own depth has.
fn level_name(level: Level) -> &'static str {
    match level {
        Level::Hd => "HD",
        Level::Lod => "LOD",
        Level::Slod1 => "SLOD1",
        Level::Slod2 => "SLOD2",
        Level::Slod3 => "SLOD3",
        Level::OrphanHd => "ORPHANHD",
        Level::Slod4 => "SLOD4",
    }
}

/// An archetype by its name where the title knows one, and by its hash.
fn archetype_text(name: &NodeName) -> String {
    let hash = match u32::try_from(name.archetype) {
        Ok(hash) => format!("0x{hash:08X}"),
        Err(_) => format!("0x{:016X}", name.archetype),
    };
    match &name.archetype_name {
        Some(word) => format!("{word} ({hash})"),
        None => hash,
    }
}

/// What the Selection section says of `picked`, a line each.
pub fn selection_lines(picked: &Picked) -> Vec<String> {
    // ⚠ Rounded before it is written, and nought added: a number just under nought is not written as a nought with a minus.
    let number = |n: f32| format!("{:.3}", (n * 1000.0).round() / 1000.0 + 0.0);
    let (at, scale) = (picked.position, picked.scale);
    // ⚠ The angles the Turn fields take: a line that read the rotation another way would say other numbers than a person types.
    let [x, y, z] = turn_of(picked.rotation);
    let degrees = |degrees: f32| format!("{:.2}", (degrees * 100.0).round() / 100.0 + 0.0);
    let mut lines = vec![
        tr!(
            "Archetype: {archetype}",
            archetype = archetype_text(&picked.name)
        ),
        tr!(
            "Position: {x}, {y}, {z}",
            x = number(at.x),
            y = number(at.y),
            z = number(at.z)
        ),
        tr!(
            "Rotation about X, Y and Z: {x}°, {y}°, {z}°",
            x = degrees(x),
            y = degrees(y),
            z = degrees(z)
        ),
        tr!(
            "Scale: {x}, {y}, {z}",
            x = number(scale.x),
            y = number(scale.y),
            z = number(scale.z)
        ),
        tr!("Level of detail: {level}", level = level_name(picked.level)),
        tr!("Map file: {file}", file = picked.name.file),
        tr!(
            "Entity {place} of what the file places",
            place = picked.name.place
        ),
    ];
    if let Some((_, Some(parent))) = &picked.parent {
        lines.push(tr!(
            "Its far model: {archetype}, entity {place} of {file}",
            archetype = archetype_text(parent),
            place = parent.place,
            file = parent.file
        ));
    }
    for twin in &picked.twins {
        lines.push(tr!(
            "Placed here a second time: {address}",
            address = twin.address
        ));
    }
    lines
}

/// The keys the commands of the view are on as a person bound them, for the hints of the panel; a command with no key is left out.
#[derive(Debug, Default)]
pub(super) struct ViewKeys {
    /// Each tool with its key, as one line; empty where none has a key.
    pub tools: String,
    pub copy: Option<String>,
    pub let_go: Option<String>,
    /// What the Delete button says it does, where it is not what a project's world does.
    pub delete: Option<&'static str>,
}

impl ViewKeys {
    pub(super) fn of(prefs: &crate::state::Prefs) -> Self {
        let key = |action| crate::ui::shortcuts::label_for(action, prefs);
        let tools = [
            (Action::WorldToolMove, tr!("Move")),
            (Action::WorldToolTurn, tr!("Turn")),
            (Action::WorldToolScale, tr!("Scale")),
        ];
        let tools = tools
            .into_iter()
            .filter_map(|(action, tool)| key(action).map(|keys| format!("{keys} {tool}")));
        Self {
            tools: tools.collect::<Vec<_>>().join(" · "),
            copy: key(Action::WorldDuplicate),
            let_go: key(Action::WorldLetGo),
            delete: None,
        }
    }
}

/// What the Selection section asks for.
pub(super) enum Asked {
    /// A text to the clipboard, and what the toast says of it.
    Copy(String, String),
    /// The camera moved to look at what is picked.
    Look,
    /// What is picked stood elsewhere, turned as it is.
    Move(Vec3),
    /// What is picked stood at a place and turned.
    Turn(Vec3, glam::Quat),
    /// What is picked scaled across and up.
    Scale(f32, f32),
    /// Each part of what is picked that was typed anew: several fields typed before one Enter.
    Typed(crate::state::workbench::TypedPose),
    /// The tool a drag of a handle works as.
    Tool(Mode),
    /// What is picked taken out of its map.
    Delete,
    /// A model added where the centre of the view meets the world.
    Add(crate::state::workbench::Suggested),
    /// A copy of what is picked put beside it.
    Duplicate,
    /// A command of the app, which makes or opens a project.
    Run(Action),
}

/// The Selection section: what is picked with its buttons, or why nothing is; `edits` is why it cannot be changed, for a world that states an edit store.
pub(super) fn selection(
    ui: &mut egui::Ui,
    picking: &Picking,
    edits: Option<Option<&NoWorldEdit>>,
    typed: &mut Option<Typed>,
    tool: Mode,
    keys: &ViewKeys,
    no_delete: Option<&str>,
) -> Option<Asked> {
    ui.strong(tr!("Selection"));
    let picked = match picking {
        Picking::Picked(picked) => picked,
        Picking::Missed(why) => {
            said(ui, &why.shown());
            return None;
        }
        Picking::Nothing => {
            match &keys.let_go {
                Some(key) => said(
                    ui,
                    &tr!(
                        "Click a thing in the view to select it; {key} lets it go",
                        key = key
                    ),
                ),
                None => said(ui, tr!("Click a thing in the view to select it")),
            }
            return None;
        }
    };
    for line in selection_lines(picked) {
        ui.horizontal_wrapped(|ui| said(ui, &line));
    }
    let mut asked = None;
    ui.horizontal_wrapped(|ui| {
        let position = position_text(picked.position);
        let copies = |text: &str| tr!("Copies {text}", text = text);
        if ui
            .button(tr!("Copy position"))
            .on_hover_text(copies(&position))
            .clicked()
        {
            asked = Some(Asked::Copy(position, tr!("Position copied").to_string()));
        }
        let address = &picked.name.address;
        if ui
            .button(tr!("Copy address"))
            .on_hover_text(copies(address))
            .clicked()
        {
            asked = Some(Asked::Copy(
                address.clone(),
                tr!("Address copied").to_string(),
            ));
        }
        if ui
            .button(tr!("Go to it"))
            .on_hover_text(tr!("Moves the camera to look at it"))
            .clicked()
        {
            asked = Some(Asked::Look);
        }
    });
    if let Some(refused) = edits {
        asked = change(ui, picked, refused, typed, tool, keys, no_delete).or(asked);
    }
    asked
}

/// The view: the world through the fly camera.
pub fn draw_view(ui: &mut egui::Ui, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    state.world_follows_the_project();
    let pack_status = state.game_pack.status().short_label();
    let keyed = view_keys::edit_key(ui, &state.prefs);
    let held = state.panels.get::<Capture>();
    let was_clean = held.clean;
    // A clean frame draws no control, so Escape is the way back from it.
    if held.clean && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        held.clean = false;
    }
    let clean = held.clean;
    let Some(session) = state.world_session() else {
        return;
    };
    session.poll();
    let game = session.key().game;
    let picks = session.caps().has(Capability::Pick);
    let mut camera = session.camera();
    state.world_tool_settles();
    state.world_add_settles();

    let (rect, response) = match clean {
        true => whole_window(ui.ctx()),
        false => {
            let size = egui::vec2(ui.available_width(), ui.available_height().max(VIEW_MIN));
            ui.allocate_exact_size(size, egui::Sense::click_and_drag())
        }
    };
    let response = named(
        response,
        &tr!("The world of {game}, flown through", game = game.label()),
    );
    if response.clicked() || response.drag_started() {
        response.request_focus();
    }
    let focused = response.has_focus();
    let aspect = rect.width().max(1.0) / rect.height().max(1.0);
    let screen = View {
        view_proj: camera.view_proj(aspect),
        origin: Vec2::new(rect.left(), rect.top()),
        size: Vec2::new(rect.width().max(1.0), rect.height().max(1.0)),
    };
    let holds_keys = view_keys::holds_keys(ui, &response);
    let (gave_up, on_a_handle) =
        super::world_viewer_gizmo::drive(ui, state, &response, &screen, &mut camera, clean);
    let Some(session) = state.world_session() else {
        return;
    };
    // A click that was no drag picks what stands under it; the ray is tested on the session's thread.
    if let (true, true, false, Some(at)) = (
        picks,
        response.clicked(),
        on_a_handle,
        response.interact_pointer_pos(),
    ) {
        let (across, down) = (
            (at.x - rect.left()) / rect.width().max(1.0),
            (at.y - rect.top()) / rect.height().max(1.0),
        );
        // An item of a layer that is shown is taken before what stands behind it.
        let item = super::world_viewer_layers::click(session, &screen, Vec2::new(at.x, at.y));
        match (item, ray_through(&camera, aspect, across, down)) {
            (true, _) => session.clear_pick(),
            (false, Some(ray)) => session.click(ray),
            (false, None) => {}
        }
    }
    // ⚠ Never the Escape that left a clean frame or gave a drag up: that one lets nothing else go.
    let pressed = match holds_keys && !was_clean && !gave_up {
        true => view_keys::world_command(ui, &state.prefs),
        false => None,
    };
    let Some(session) = state.world_session() else {
        return;
    };
    let mut moving = response.dragged();
    if holds_keys {
        moving |= view_keys::fly(ui, &response, &mut camera);
    }
    if response.hovered() {
        let notches = ui.input(|i| i.smooth_scroll_delta.y) / 50.0;
        if notches != 0.0 {
            camera.scale_speed(notches);
        }
    }
    let speed = camera.speed;
    session.set_camera(camera);
    let (standing, waiting) = (session.standing(), session.waiting());
    let fading = session
        .feed()
        .is_some_and(|feed| feed.selection().is_some_and(|selection| selection.fading));
    // The frame is drawn again while the camera moves and while anything is still arriving.
    let asked = session.pick_pending();
    if moving || fading || asked || waiting.any() || !matches!(standing, Standing::Open) {
        ui.ctx().request_repaint();
    }

    let painter = match clean {
        // ⚠ Over every other layer, the toasts among them: a clean frame holds the world alone.
        true => {
            let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::new(CLEAN));
            ui.ctx().layer_painter(layer)
        }
        false => ui.painter_at(rect),
    };
    match (bridge, session.feed()) {
        (Some(bridge), Some(feed)) => {
            let ppp = ui.ctx().pixels_per_point();
            bridge.set_desired_size(
                (rect.width() * ppp).round() as u32,
                (rect.height() * ppp).round() as u32,
            );
            // Only the Legacy game's programs are translated, and a world is drawn by them once a pack of them is read.
            let pack_read = bridge.game_shaders_available();
            let shaded =
                super::viewport_mode_pills::gta5_world_shaded(game, pack_read, &pack_status);
            bridge.offer_world_shaded(game == Game::GtaVLegacy);
            bridge.refresh_world_feed(feed);
            // A Shaded frame is drawn again until every pipeline it left a mesh out for has come.
            if bridge.world_shaded_waiting() > 0 {
                ui.ctx().request_repaint();
            }
            bridge.push_inputs(Default::default());
            match bridge.texture_id() {
                Some(texture) => {
                    let whole =
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    painter.image(texture, rect, whole, egui::Color32::WHITE);
                }
                None => {
                    painter.rect_filled(rect, 0.0, theme::BG_L2);
                }
            }
            if !clean {
                super::viewport_mode_pills::world_mode_pills(ui, rect, bridge, &shaded);
            }
        }
        _ => {
            painter.rect_filled(rect, 0.0, theme::BG_L2);
        }
    }
    if !clean {
        super::world_viewer_gizmo::paint(&painter, state, &screen);
        super::world_viewer_layers::paint_over(ui.ctx(), &painter, state, &screen, rect);
    }
    // ⚠ The view holds the keyboard for the keys that fly, and the window leaves the keys of Undo, Redo and Delete to whatever
    // holds it: pressed while the view holds it, they are run here.
    view_keys::run(
        ui,
        state,
        focused,
        keyed.filter(|key| picks || *key != Action::Delete),
        pressed,
    );
    if state.workbench.maps.world_add.pending() {
        ui.ctx().request_repaint();
    }
    if clean {
        return;
    }
    let wrap = (rect.width() - 22.0).max(VIEW_MIN);
    let chip = |text: String, at: egui::Pos2, anchor: egui::Align2| {
        let font = egui::FontId::proportional(12.0);
        let galley = painter.layout(text, font, theme::TEXT_PRIMARY.get(), wrap);
        let at = anchor.anchor_size(at, galley.size()).min;
        let back = egui::Rect::from_min_size(at, galley.size()).expand(3.0);
        painter.rect_filled(
            back,
            egui::CornerRadius::same(theme::RADIUS_SMALL),
            theme::BG_L2,
        );
        painter.galley(at, galley, theme::TEXT_PRIMARY.get());
    };
    // With no world to fly yet, what stands in the way is said in the middle of the view.
    match blocked_line(game, &standing) {
        Some(line) => chip(line, rect.center(), egui::Align2::CENTER_CENTER),
        None => chip(
            tr!(
                "Drag to look, W A S D or Z Q S D to move, E and C up and down, Shift faster; the wheel sets the speed: {speed} m/s",
                speed = speed.round() as u32
            ),
            rect.left_top() + egui::vec2(8.0, 6.0),
            egui::Align2::LEFT_TOP,
        ),
    }
    if let Some(said) = loading_line(waiting).filter(|_| matches!(standing, Standing::Open)) {
        let corner = rect.left_bottom() + egui::vec2(8.0, -6.0);
        chip(said, corner, egui::Align2::LEFT_BOTTOM);
    }
}

/// The panel beside the view.
pub fn draw_side(ui: &mut egui::Ui, state: &mut AppState, bridge: Option<&mut RenderBridge>) {
    let drawn = bridge.as_deref().map(|bridge| bridge.world_drawn());
    let pack_status = state.game_pack.status().short_label();
    let Some(session) = state.world_session() else {
        return;
    };
    let game = session.key().game;
    // What the frame of the game's own shaders drew, where a person chose Shaded.
    let chose_shaded = |bridge: &&RenderBridge| bridge.world_mode() == ShadingMode::Shaded;
    let shaded = bridge.as_deref().filter(chose_shaded).map(|bridge| {
        let pack_read = bridge.game_shaders_available();
        Shaded {
            offered: super::viewport_mode_pills::gta5_world_shaded(game, pack_read, &pack_status),
            report: bridge.world_shaded_report(),
            marked: bridge.world_refusals_marked(),
        }
    });
    let mut mark = None;
    let (standing, caps, kinds) = (session.standing(), session.caps(), session.option_kinds());
    let (waiting, unread) = (session.waiting(), session.unread());
    let (mut hour, camera) = (session.hour(), session.camera());
    let (weathers, mut weather, undrawn) =
        (session.weathers(), session.weather(), session.undrawn());
    let picking = session.picking();
    let layers = (session.layers()).map(|layers| super::world_viewer_layers::Shown::of(layers));
    let mut show = None;
    let opened_with = session.key().options.clone();
    let refused = state.world_edit_refused();
    let edits = caps.has(Capability::Edits).then_some(refused.as_ref());
    let tool = state.workbench.maps.world_tool.mode;
    let (listed, no_add) = match edits {
        Some(_) => (state.world_add_suggestions(), state.world_add_refused()),
        None => (Vec::new(), None),
    };
    // What the view is wide for its height, as it was last drawn: an add is placed through its centre.
    let aspect =
        (state.workbench.maps.world_tool.view).map_or(16.0 / 9.0, |[_, _, w, h]| w / h.max(1.0));
    let keys = ViewKeys::of(&state.prefs);
    let fields = state.panels.get::<Fields>();
    if fields.of != Some(game) {
        (fields.of, fields.options) = (Some(game), opened_with.clone());
    }
    let (mut go, mut reopen, mut settings) = (None, None, false);
    let mut asked = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (at, section) in sections(caps, &kinds, &standing, unread.len())
            .into_iter()
            .enumerate()
        {
            if at > 0 {
                ui.separator();
            }
            match section {
                Section::Blocked => {
                    if let Some(line) = blocked_line(game, &standing) {
                        match standing {
                            Standing::Opening(done) => {
                                ui.strong(line);
                                ui.add(egui::ProgressBar::new(done));
                                said(
                                    ui,
                                    tr!("The first visit reads every archive of the install, which takes several minutes; the index is kept, so the next visit opens at once."),
                                );
                            }
                            _ => {
                                warned(ui, &line);
                                settings = ui.button(tr!("Settings ▸ Games…")).clicked();
                            }
                        }
                    }
                }
                Section::Hour => {
                    ui.strong(tr!("Hour"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 64.0).max(60.0);
                    let slider = ui.add(egui::Slider::new(&mut hour, 0.0..=23.99));
                    named(
                        slider,
                        tr!("The hour of the day: what is placed for some hours draws inside them"),
                    );
                }
                Section::GoTo => {
                    ui.strong(tr!("Go to"));
                    ui.horizontal(|ui| {
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut fields.place)
                                .hint_text(tr!("X Y Z in metres, or a camera line"))
                                .desired_width((ui.available_width() - 56.0).max(60.0)),
                        );
                        let field = named(field, tr!("The place to put the camera at"));
                        let entered =
                            field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button(tr!("Go")).clicked() || entered {
                            match place_of(&fields.place, &Pose::of(&camera)) {
                                Ok(pose) => (go, fields.refused) = (Some(pose), false),
                                Err(_) => fields.refused = true,
                            }
                        }
                    });
                    if fields.refused {
                        warned(
                            ui,
                            tr!("That is no place: write X Y Z in metres, or paste a camera line"),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        said(ui, &Pose::of(&camera).line());
                    });
                }
                Section::Selection => {
                    asked =
                        selection(ui, &picking, edits, &mut fields.typed, tool, &keys, None);
                    if edits.is_some() {
                        let adding = &mut state.workbench.maps.world_add;
                        let picked = picking.picked().is_some();
                        let refused = no_add.as_deref();
                        let copy = keys.copy.as_deref();
                        let added =
                            super::world_viewer_add::add(ui, adding, &listed, refused, picked, copy);
                        asked = added.or(asked.take());
                    }
                    if let Some(layers) = &layers {
                        layers.selected(ui);
                    }
                }
                Section::Options => {
                    ui.strong(tr!("Options"));
                    for kind in &kinds {
                        option(ui, kind, &mut fields.options);
                    }
                    let mut chosen = fields.options.clone();
                    chosen.sort();
                    let same = chosen == opened_with;
                    let open = ui
                        .add_enabled(!same, egui::Button::new(tr!("Open the world with these")))
                        .on_hover_text(tr!(
                            "A world opened with other options has an index of its own, read from the install the first time"
                        ));
                    if open.clicked() {
                        reopen = Some(chosen);
                    }
                }
                Section::Streaming => {
                    ui.strong(tr!("Streaming"));
                    let drawn = drawn.unwrap_or_default();
                    said(
                        ui,
                        &tr!(
                            "{seen} of {selected} instances in view, in {draws} draws",
                            seen = grouped(drawn.seen as u64),
                            selected = grouped(drawn.selected as u64),
                            draws = grouped(drawn.draws as u64),
                        ),
                    );
                    said(
                        ui,
                        &tr!(
                            "{models} models on the device ({megabytes} MB), {waiting} waited for",
                            models = grouped(drawn.models as u64),
                            megabytes = grouped(drawn.bytes >> 20),
                            waiting = grouped(waiting.models as u64),
                        ),
                    );
                    said(
                        ui,
                        &tr!(
                            "{textures} textures on the device, {unread} not read, {waiting} waited for",
                            textures = grouped(drawn.textures as u64),
                            unread = grouped(drawn.textures_unread as u64),
                            waiting = grouped(waiting.textures as u64),
                        ),
                    );
                    if waiting.maps > 0 {
                        said(
                            ui,
                            &tr_n!(
                                "{count} map is still read",
                                "{count} maps are still read",
                                waiting.maps
                            ),
                        );
                    }
                    for line in undrawn_lines(undrawn) {
                        said(ui, &line);
                    }
                }
                Section::Weather => {
                    ui.strong(tr!("Weather"));
                    let name = |id: u64| {
                        let named = weathers.iter().find(|weather| weather.id == id);
                        named.map_or_else(String::new, |weather| weather.name.clone())
                    };
                    let combo = egui::ComboBox::from_id_salt("world_plain_weather")
                        .selected_text(name(weather))
                        .show_ui(ui, |ui| {
                            for each in &weathers {
                                ui.selectable_value(&mut weather, each.id, &each.name);
                            }
                        });
                    named(
                        combo.response,
                        tr!("The weather the world is looked at under: a map placed for some weathers streams under them alone"),
                    );
                }
                Section::Unread => {
                    ui.strong(tr!("Could not be read"));
                    let row = ui.text_style_height(&egui::TextStyle::Body);
                    egui::ScrollArea::vertical()
                        .id_salt("world_plain_unread")
                        .max_height(row * UNREAD_ROWS)
                        .show(ui, |ui| {
                            for each in &unread {
                                said(ui, &unread_line(each));
                            }
                        });
                }
            }
        }
        if let (Some(shaded), Standing::Open) = (&shaded, &standing) {
            ui.separator();
            mark = shaded_section(ui, shaded);
        }
        if let (Some(layers), Standing::Open) = (&layers, &standing) {
            ui.separator();
            show = layers.section(ui);
        }
    });
    if let (Some(bridge), Some(marked)) = (bridge, mark) {
        bridge.mark_world_refusals(marked);
    }
    super::world_viewer_layers::show(state, show);
    if settings {
        super::settings_window::open_settings_at(state, SettingsCategory::Games);
    }
    if let Some(chosen) = reopen {
        state.world.choose(game, chosen);
    }
    let look = match asked {
        Some(Asked::Copy(text, told)) => {
            ui.ctx().copy_text(text);
            state.show_toast(told);
            false
        }
        Some(Asked::Look) => true,
        Some(
            asked @ (Asked::Move(_)
            | Asked::Turn(..)
            | Asked::Scale(..)
            | Asked::Typed(_)
            | Asked::Tool(_)
            | Asked::Delete),
        ) => {
            super::world_viewer_change::done(state, &asked);
            false
        }
        Some(Asked::Add(model)) => {
            state.add_world_object(model, aspect);
            false
        }
        Some(Asked::Duplicate) => {
            state.duplicate_world_selection();
            false
        }
        Some(Asked::Run(action)) => {
            commands::run_action(state, ui.ctx(), action);
            false
        }
        None => false,
    };
    let Some(session) = state.world_session() else {
        return;
    };
    session.set_hour(hour);
    if weather != session.weather() {
        session.set_weather(weather);
    }
    if let Some(pose) = go {
        let mut camera = session.camera();
        pose.put(&mut camera);
        session.set_camera(camera);
    }
    if let (true, Some(picked)) = (look, picking.picked()) {
        session.set_camera(looking_at(&session.camera(), picked));
    }
}

/// The Selection section with no edit store behind it, for a panel with sections of its own, whose view lets go on the key `let_go`.
pub(super) fn selection_alone(
    ui: &mut egui::Ui,
    picking: &Picking,
    let_go: Option<String>,
) -> Option<Asked> {
    let keys = ViewKeys {
        let_go,
        ..ViewKeys::default()
    };
    selection(ui, picking, None, &mut None, Mode::default(), &keys, None)
}

/// What a selection holds that is not drawn, a line a kind; none where everything is.
fn undrawn_lines(undrawn: Undrawn) -> Vec<String> {
    let mut lines = Vec::new();
    if undrawn.stand_ins > 0 {
        lines.push(tr_n!(
            "{count} thing placed has no model named and is not drawn",
            "{count} things placed have no model named and are not drawn",
            undrawn.stand_ins
        ));
    }
    if undrawn.lists > 0 {
        lines.push(tr_n!(
            "{count} list of instances (grass, batches of props) is not drawn",
            "{count} lists of instances (grass, batches of props) are not drawn",
            undrawn.lists
        ));
    }
    lines
}

/// One reason things could not be read, with how many.
fn unread_line(unread: &Unread) -> String {
    let why = unread.why.shown();
    match unread.kind {
        Kind::Map => tr_n!(
            "{count} map: {why}",
            "{count} maps: {why}",
            unread.count,
            why = why
        ),
        Kind::Model => tr_n!(
            "{count} model: {why}",
            "{count} models: {why}",
            unread.count,
            why = why
        ),
        Kind::Texture => tr_n!(
            "{count} texture: {why}",
            "{count} textures: {why}",
            unread.count,
            why = why
        ),
    }
}

/// One option of the title, set in `chosen`; an option left as the title's own is in it under no value.
fn option(ui: &mut egui::Ui, kind: &OptionKind, chosen: &mut Vec<(OptionId, OptionValue)>) {
    let label = crate::i18n::tr(kind.label.key());
    let at = chosen.iter().position(|(id, _)| *id == kind.id);
    let unset = tr!("As the install has it");
    match &kind.choices {
        Choices::Toggle => {
            let mut on = matches!(at.map(|at| &chosen[at].1), Some(OptionValue::On(true)));
            if ui.checkbox(&mut on, label).changed() {
                chosen.retain(|(id, _)| *id != kind.id);
                chosen.push((kind.id, OptionValue::On(on)));
            }
        }
        Choices::OneOf(choices) => {
            let current = match at.map(|at| &chosen[at].1) {
                Some(OptionValue::Choice(choice)) => Some(*choice),
                _ => None,
            };
            let name = |choice: Option<u32>| {
                let found = choices.iter().find(|(id, _)| Some(*id) == choice);
                found.map_or(unset, |(_, sentence)| crate::i18n::tr(sentence.key()))
            };
            ui.horizontal(|ui| {
                let combo = egui::ComboBox::from_id_salt(("world_plain_option", kind.id.0))
                    .selected_text(name(current))
                    .show_ui(ui, |ui| {
                        let mut picked = current;
                        let all = std::iter::once(None).chain(choices.iter().map(|c| Some(c.0)));
                        for choice in all {
                            if ui
                                .selectable_label(choice == current, name(choice))
                                .clicked()
                            {
                                picked = choice;
                            }
                        }
                        picked
                    });
                named(combo.response, label);
                ui.label(label);
                if let Some(picked) = combo.inner.filter(|picked| *picked != current) {
                    chosen.retain(|(id, _)| *id != kind.id);
                    if let Some(choice) = picked {
                        chosen.push((kind.id, OptionValue::Choice(choice)));
                    }
                }
            });
        }
        Choices::Named => {
            let mut text = match at.map(|at| &chosen[at].1) {
                Some(OptionValue::Named(name)) => name.clone(),
                _ => String::new(),
            };
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .hint_text(unset)
                        .desired_width(120.0),
                );
                let changed = named(field, label).changed();
                ui.label(label);
                if changed {
                    chosen.retain(|(id, _)| *id != kind.id);
                    if !text.trim().is_empty() {
                        chosen.push((kind.id, OptionValue::Named(text.trim().to_owned())));
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of the view over the whole of a window 800 by 600, with `events`.
    fn frame(ctx: &egui::Context, state: &mut AppState, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show_inside(ui, |ui| draw_view(ui, state, None));
        });
    }

    /// A press and a release of the first button at `at`, then frames until the session answered.
    fn click(ctx: &egui::Context, state: &mut AppState, at: egui::Pos2) -> Picking {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ctx, state, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, state, vec![button(true)]);
        frame(ctx, state, vec![button(false)]);
        let session = state.world_session().expect("the session is held");
        assert!(session.pick_pending(), "the click asked nothing");
        crate::state::world_session::tests::answered(session)
    }

    #[test]
    fn a_click_in_the_view_selects_what_stands_at_that_pixel_and_escape_lets_it_go() {
        use crate::state::prefs::Prefs;
        use crate::state::world_session::tests::{over_the_child, seen_at, CHILD_MIDDLE};
        let (session, key, _folders) = over_the_child();
        let mut state = AppState::from_prefs(Prefs::default());
        (state.prefs.game_paths).set(key.game, Some(key.install.clone()));
        state.prefs.active_game = Some(key.game);
        state.world.hold(Box::new(session));
        let ctx = egui::Context::default();
        frame(&ctx, &mut state, Vec::new());
        assert_eq!(state.world.opened, 1, "the session held is the one drawn");
        let session = state.world_session().expect("the session is held");
        let caps = session.caps();
        assert!(sections(caps, &[], &Standing::Open, 0).contains(&Section::Selection));
        let (across, down) = seen_at(session, 800.0 / 600.0, CHILD_MIDDLE);
        let child = egui::pos2(across * 800.0, down * 600.0);

        let Picking::Picked(picked) = click(&ctx, &mut state, child) else {
            panic!("the click at {child:?} picked nothing");
        };
        // What the panel says of it: its map file, and its place among the file's entities.
        let lines = selection_lines(&picked);
        let file = &picked.name.file;
        assert!(file.ends_with("m_hd.ymap"), "{file}");
        assert!(
            lines.contains(&tr!("Map file: {file}", file = file)),
            "{lines:?}"
        );
        assert!(lines.contains(&tr!("Entity {place} of what the file places", place = 0)));
        assert!(lines.iter().any(|line| line.contains("hd_a")), "{lines:?}");
        assert!(
            lines.iter().any(|line| line.contains("m_lod.ymap")),
            "{lines:?}"
        );
        assert!(lines.contains(&tr!("Level of detail: {level}", level = "HD")));

        // Escape over the view lets it go; a click on the sky says why nothing is picked.
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut state, vec![escape.clone()]);
        let session = state.world_session().expect("the session is held");
        assert_eq!(session.picking(), Picking::Nothing);
        assert!(click(&ctx, &mut state, child).picked().is_some());
        let sky = click(&ctx, &mut state, egui::pos2(400.0, 4.0));
        assert!(matches!(sky, Picking::Missed(_)), "{sky:?}");

        // The Escape that leaves a clean frame leaves the selection alone.
        assert!(click(&ctx, &mut state, child).picked().is_some());
        state.panels.get::<Capture>().clean = true;
        frame(&ctx, &mut state, vec![escape]);
        assert!(!state.panels.get::<Capture>().clean);
        let session = state.world_session().expect("the session is held");
        session.poll();
        assert!(session.picking().picked().is_some());
        // A drag turns the camera and picks nothing.
        session.clear_pick();
        let button = |at, pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let to = child + egui::vec2(60.0, 0.0);
        frame(&ctx, &mut state, vec![button(child, true)]);
        frame(&ctx, &mut state, vec![egui::Event::PointerMoved(to)]);
        frame(&ctx, &mut state, vec![button(to, false)]);
        let session = state.world_session().expect("the session is held");
        assert!(!session.pick_pending() && session.picking() == Picking::Nothing);
    }
}
