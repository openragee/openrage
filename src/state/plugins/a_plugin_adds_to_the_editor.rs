//! A plugin adds a panel, a command and a setting to the editor and draws over
//! the viewport, each only once the user has said yes to the capability that
//! buys it, and what the user does reaches the guest.
//!
//! ⚠ The sample guest is built with `--features surface` by a nested `cargo
//! build` for wasm32-unknown-unknown, as `a_plugin_asks_before_it_runs` builds
//! the others.

use std::path::PathBuf;

use or_plugin::{Capability, Event, Manifest, Pick, Primitive, SettingValue, ABI_VERSION};

use crate::state::a_plugin_asks_before_it_runs::built_sample;
use crate::state::{AppState, Document, DocumentKind};

use super::{Consent, InstalledPlugin};

const SURFACE: [Capability; 4] = [
    Capability::AddPanels,
    Capability::AddCommands,
    Capability::AddSettings,
    Capability::DrawOverlays,
];

fn surface_guest() -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| built_sample("surface", "openrage-plugin-sample-surface"))
        .clone()
}

fn surface_plugin(id: &str, wants: &[Capability]) -> InstalledPlugin {
    InstalledPlugin {
        manifest: Manifest {
            id: id.into(),
            name: "Sample".into(),
            abi: ABI_VERSION,
            wants: wants.to_vec(),
        },
        wasm: surface_guest(),
        refused: None,
    }
}

/// A state with `plugin` installed and a blank declared resource open, whose consent is `answered`.
fn state_with(plugin: &InstalledPlugin, answered: bool) -> AppState {
    let mut state = AppState::default();
    state.plugins.scanned = Some(vec![plugin.clone()]);
    if answered {
        state.prefs.plugin_consent.insert(
            plugin.manifest.id.clone(),
            Consent::Granted(
                plugin
                    .manifest
                    .wants
                    .iter()
                    .map(|c| c.key().to_string())
                    .collect(),
            ),
        );
    }
    state.documents.push(blank(1));
    state.active_document = Some(crate::state::DocumentId(1));
    state
}

/// A blank declared resource, as a document of id `id`.
fn blank(id: u64) -> Document {
    let kind = DocumentKind::Ybn;
    let resource = kind.resource_type().expect("a paged format");
    let handler = crate::state::payload_handlers::handler_for(resource, or_io::Generation::Gen8)
        .expect("a payload handler");
    let payload = (handler.empty)();
    let bytes = handler.save(&payload).expect("a blank serializes");
    let path = std::env::temp_dir().join(format!("surface{id}.ybn"));
    let mut doc = Document::new(crate::state::DocumentId(id), Some(path), payload);
    doc.set_resource(crate::state::document_io::resource_image_for(kind, &bytes));
    doc
}

fn loaded(id: &str) -> AppState {
    let mut state = state_with(&surface_plugin(id, &SURFACE), true);
    state.load_plugin_surfaces();
    state
}

/// What the first plugin drawing over the open document draws.
fn overlay(state: &AppState) -> Option<&[Primitive]> {
    state.plugin_overlays().into_iter().next()
}

#[test]
fn a_click_in_the_viewport_reaches_a_guest_that_asked_for_clicks_and_not_one_that_did_not() {
    let mut state = loaded("pick");
    assert!(
        !state.plugin_takes_clicks(),
        "a plugin asks, once its user does"
    );
    state.plugin_panel("pick", "sample").expect("it draws");
    state.deliver_plugin_events(
        "pick",
        "sample",
        vec![Event::Checked {
            id: "pick".into(),
            checked: true,
        }],
    );
    state.plugin_panel("pick", "sample").expect("it draws");
    assert!(state.plugin_takes_clicks());

    state.plugin_pick(Pick {
        lod: 1,
        model: 2,
        geometry: 3,
        polygon: 4,
        vertex: 5,
    });
    let Some([Primitive::Point { at, size, colour }]) = overlay(&state) else {
        panic!("{:?}", overlay(&state));
    };
    assert_eq!(
        (*at, *size, colour[0]),
        ([1.0, 2.0, 3.0], 4.0, 5.0),
        "the five numbers of the pick reached the guest"
    );
}

#[test]
fn nothing_is_loaded_before_the_user_has_answered_and_declining_loads_nothing() {
    let plugin = surface_plugin("asks", &SURFACE);
    let mut state = state_with(&plugin, false);
    state.load_plugin_surfaces();
    assert!(
        state.plugin_registrations("asks").is_none() && state.plugins.pending_consent.is_none(),
        "a plugin nobody has answered about is not run, and startup does not ask"
    );

    state.request_plugin_run("asks");
    let pending = state
        .plugins
        .pending_consent
        .as_ref()
        .expect("running it asks first");
    assert_eq!(pending.manifest.wants, SURFACE);
    state.answer_plugin_consent(false);
    assert!(state.plugin_registrations("asks").is_none());

    state.revoke_plugin_consent("asks");
    state.request_plugin_run("asks");
    state.answer_plugin_consent(true);
    assert!(
        state.plugin_registrations("asks").is_some(),
        "allowed, it is loaded and its panel, command and setting are there"
    );

    state.revoke_plugin_consent("asks");
    assert!(
        state.plugin_registrations("asks").is_none() && overlay(&state).is_none(),
        "revoking takes the plugin out of the editor"
    );
}

#[test]
fn a_setting_the_user_changes_is_written_to_the_preferences() {
    let mut state = loaded("written");
    state.set_plugin_setting("written", "scale", SettingValue::Number(4.0));
    state.persist_plugin_settings();

    let reread = crate::state::prefs::load_prefs();
    assert_eq!(
        reread.plugin_settings["written"]["scale"],
        serde_json::json!(4.0),
        "the preferences on disk hold what the user chose"
    );
    let mut next = state_with(&surface_plugin("written", &SURFACE), true);
    next.prefs = reread;
    next.load_plugin_surfaces();
    assert_eq!(
        next.plugin_setting("written", "scale"),
        Some(SettingValue::Number(4.0))
    );
}

/// A line vertex as its position and colour, which compare.
fn raw(lines: &[or_renderer::LineVertex]) -> Vec<([f32; 3], [f32; 4])> {
    lines.iter().map(|v| (v.position, v.colour)).collect()
}

#[test]
#[ignore = "needs a GPU adapter: acquisition can hang, not just fail"]
fn the_render_bridge_draws_what_a_plugin_drew_in_front_of_the_meshes() {
    const WHAT: &str = "the_render_bridge_draws_what_a_plugin_drew_in_front_of_the_meshes";
    let Some((device, queue)) = crate::render::test_device(WHAT) else {
        return;
    };
    let mut bridge = crate::render::RenderBridge::new(
        std::sync::Arc::new(device),
        std::sync::Arc::new(queue),
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let mut state = loaded("bridge");
    bridge.refresh_lines(&state);
    let before = bridge.line_vertices().len();

    state.run_plugin_command("bridge", "add-point");
    bridge.refresh_lines(&state);
    let drawn = overlay(&state).expect("the guest drew").to_vec();
    let lines = bridge.line_vertices();
    assert_eq!(lines.len(), before + 8);
    assert_eq!(
        raw(&lines[before..]),
        raw(&crate::render::plugin_overlay::lines_of(&drawn)),
        "the primitives are the last lines, which draw in front"
    );
}
