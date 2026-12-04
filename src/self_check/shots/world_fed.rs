//! The `world` steps over a world drawn through the seam: a camera, an hour, a clean frame, a wait
//! for what streams in, and a dump of what the session waits for, could not read and drew.
//!
//! ⚠ Such a world has no exposure to arrive and no history to forget: a converge is a settle.

use std::path::Path;
use std::time::{Duration, Instant};

use super::world::WorldStep;
use super::Shell;
use crate::state::world_session::{Kind, Picking, Standing};
use crate::state::AppState;
use crate::ui::panels::world_viewer::Capture;

/// How many frames in a row nothing may be waited for or change before a fed world counts as settled.
const QUIET_FRAMES: u32 = 24;
/// How long a camera waits for the install's index: a first open reads every archive.
const INDEX_DEADLINE: Duration = Duration::from_secs(2400);
/// How often a wait says what it still waits for.
const TOLD_EVERY: Duration = Duration::from_secs(10);
/// How long `world layers` waits for the answer: a first question of an install lists its archives and opens hundreds of maps.
const LAYERS_DEADLINE: Duration = Duration::from_secs(600);
/// The frames a dump times of a world at rest.
const TIMED_FRAMES: u32 = 30;

impl Shell {
    /// A pull of an arrow of the manipulator at what is selected, by the pointer: let go at its end, held there, or a held one let go.
    pub(super) fn pull(&mut self, state: &mut AppState, step: &WorldStep) -> Result<(), String> {
        use glam::Vec2;
        let (axis, pixels, held) = match step {
            WorldStep::Pull(axis, pixels, held) => (*axis, *pixels, *held),
            _ => return self.drag_let_go(state),
        };
        let drawn = state.workbench.maps.world_tool.view;
        let [left, top, width, height] = drawn.ok_or("the World view was not drawn yet")?;
        let session = state.world_session().ok_or("no world session is held")?;
        let screen = or_world::gizmo::View {
            view_proj: session.camera().view_proj(width / height),
            origin: Vec2::new(left, top),
            size: Vec2::new(width, height),
        };
        let gizmo =
            (state.world_gizmo(&screen)).ok_or("nothing is selected that could be changed")?;
        let along = gizmo.frame * axis.direction();
        // Clear of the squares at the arrow's root and of its head.
        let from = screen.project(gizmo.origin + along * gizmo.reach * 0.6);
        let tip = screen.project(gizmo.origin + along * gizmo.reach);
        let (from, tip) = from.zip(tip).ok_or("the arrow is not in the view")?;
        let on_screen = (tip - from).try_normalize();
        let to = from + on_screen.ok_or("the arrow points at the camera")? * pixels;
        let at = |at: Vec2| egui::pos2(at.x, at.y);
        match held {
            true => self.drag_held(state, at(from), at(to), egui::Modifiers::NONE),
            false => self.drag(state, at(from), at(to), egui::Modifiers::NONE),
        }
    }

    /// Run a `world` step on the World screen of a world drawn through the seam; a dump goes into `out`.
    pub(super) fn world_fed(
        &mut self,
        state: &mut AppState,
        step: &WorldStep,
        out: &Path,
    ) -> Result<(), String> {
        match step {
            WorldStep::Camera(pose) => {
                self.fed_open(state)?;
                let session = state.world_session().ok_or("no world session is held")?;
                let mut camera = session.camera();
                pose.put(&mut camera);
                session.set_camera(camera);
            }
            WorldStep::Hour(hour) => {
                let session = state.world_session().ok_or("no world session is held")?;
                session.set_hour(*hour);
            }
            WorldStep::Clean(on) => state.panels.get_or_default_mut::<Capture>().clean = *on,
            WorldStep::Settle(deadline) | WorldStep::Converge(deadline) => {
                self.fed_open(state)?;
                if let Err(why) = self.fed_settle(state, *deadline) {
                    println!("  {why}");
                    self.failed.push(why);
                }
            }
            WorldStep::Dump(name) => self.fed_dump(state, &out.join(name))?,
            WorldStep::Shift(by) => {
                let session = state.world_session().ok_or("no world session is held")?;
                let picked = session.picking().picked().cloned();
                let picked = picked.ok_or("nothing is selected to move")?;
                state.move_world_selection(picked.position + *by);
            }
            WorldStep::Delete => {
                let session = state.world_session().ok_or("no world session is held")?;
                (session.picking().picked()).ok_or("nothing is selected to delete")?;
                state.delete_world_selection();
            }
            WorldStep::Add(text) => {
                let drawn = state.workbench.maps.world_tool.view;
                let [_, _, width, height] = drawn.ok_or("the World view was not drawn yet")?;
                state.workbench.maps.world_add.text = text.clone();
                let listed = state.world_add_suggestions();
                let model = listed.into_iter().next();
                let model = model.ok_or_else(|| format!("`{text}` lists no model of the game"))?;
                state.add_world_object(model, width / height.max(1.0));
            }
            WorldStep::Duplicate => {
                let session = state.world_session().ok_or("no world session is held")?;
                (session.picking().picked()).ok_or("nothing is selected to copy")?;
                state.duplicate_world_selection();
            }
            WorldStep::Tool(mode) => state.workbench.maps.world_tool.mode = *mode,
            WorldStep::Mode(mode) => {
                self.fed_open(state)?;
                // A script's run reads the pack of the game's shaders when it first asks for a frame drawn by them, as the editor reads it when it is baked.
                if *mode == or_renderer::ShadingMode::Shaded
                    && !self.bridge.game_shaders_available()
                    && !self.bridge.set_game_pack_path(state.install.game_pack.root())
                {
                    let root = state.install.game_pack.root().display();
                    return Err(format!("no pack of the game's shaders is read at {root}"));
                }
                self.bridge.set_world_mode(*mode);
                if self.bridge.world_mode() != *mode {
                    return Err(format!("this world is not drawn in {mode:?}"));
                }
                self.idle(state, 1)?;
            }
            WorldStep::Pull(..) | WorldStep::LetGo => self.pull(state, step)?,
            WorldStep::Layers(words) => {
                self.fed_open(state)?;
                let session = state.world_session().ok_or("no world session is held")?;
                let layers = session
                    .contract_session_mut()
                    .and_then(|driven| driven.layers())
                    .ok_or("this world states no layers")?;
                let mut shown = Vec::with_capacity(words.len());
                for (word, radius) in words {
                    let kind = (layers.kinds.iter().find(|kind| kind.word == word))
                        .ok_or_else(|| format!("`{word}` is no layer of this world"))?;
                    shown.push((kind.id, radius.unwrap_or(kind.radius as f32)));
                }
                layers.show(shown);
                // The answer is drawn by the frames after it: the step ends once it is here.
                let until = Instant::now() + LAYERS_DEADLINE;
                loop {
                    self.idle(state, 1)?;
                    let session = state.world_session().ok_or("no world session is held")?;
                    let layers = session
                        .contract_session_mut()
                        .and_then(|driven| driven.layers())
                        .ok_or("this world states no layers")?;
                    if layers.answers_what_is_shown() {
                        for line in layers.said() {
                            println!("  {line}");
                        }
                        break;
                    }
                    if Instant::now() > until {
                        return Err("the layers were not answered in time".into());
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
            other => {
                return Err(format!(
                    "{other:?} is a step of the GTA VI world alone: this world is drawn through the seam"
                ))
            }
        }
        Ok(())
    }

    /// Draw frames until the session's world is open.
    fn fed_open(&mut self, state: &mut AppState) -> Result<(), String> {
        let until = Instant::now() + INDEX_DEADLINE;
        let mut told = Instant::now();
        loop {
            self.idle(state, 1)?;
            let session = state.world_session().ok_or("no world session is held")?;
            match session.standing() {
                Standing::Open => return Ok(()),
                Standing::Failed(why) => return Err(format!("the world did not open: {why}")),
                Standing::Opening(done) => {
                    if told.elapsed() > TOLD_EVERY {
                        told = Instant::now();
                        println!("  indexing: {:.0} %", done * 100.0);
                    }
                }
            }
            if Instant::now() > until {
                return Err(format!(
                    "the world was still being indexed after {} minutes",
                    INDEX_DEADLINE.as_secs() / 60
                ));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Draw frames until nothing is waited for and nothing came to the device or changed in the selection for a run of frames, or fail at `deadline`.
    fn fed_settle(&mut self, state: &mut AppState, deadline: Duration) -> Result<(), String> {
        let started = Instant::now();
        let (mut quiet, mut told, mut was) = (0, Duration::ZERO, (0, 0));
        loop {
            self.idle(state, 1)?;
            let session = state.world_session().ok_or("no world session is held")?;
            let waiting = session.waiting();
            let selection = session.feed().and_then(|feed| feed.selection());
            let version = selection.as_ref().map_or(0, |selection| selection.version);
            let fading = selection.is_some_and(|selection| selection.fading);
            let now = (self.bridge.world_feed_changes(), version);
            // A Shaded frame leaves out what its pipeline is still built for.
            let building = self.bridge.world_shaded_waiting() > 0;
            quiet = match waiting.any() || fading || building || now != was {
                true => 0,
                false => quiet + 1,
            };
            was = now;
            let elapsed = started.elapsed();
            if quiet >= QUIET_FRAMES {
                println!("  settled after {:.1} s", elapsed.as_secs_f32());
                return Ok(());
            }
            if elapsed > told + TOLD_EVERY {
                told = elapsed;
                let drawn = self.bridge.world_drawn();
                println!(
                    "  at {:.0} s, waiting for {} maps, {} models, {} textures; {} models and {} textures on the device, {} MB",
                    elapsed.as_secs_f32(),
                    waiting.maps,
                    waiting.models,
                    waiting.textures,
                    drawn.models,
                    drawn.textures,
                    drawn.bytes >> 20,
                );
            }
            if elapsed > deadline {
                return Err(format!(
                    "the world had not settled after {:.1} s: {} maps, {} models and {} textures were still waited for",
                    deadline.as_secs_f32(),
                    waiting.maps,
                    waiting.models,
                    waiting.textures
                ));
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Write what the session waits for, could not read and drew, and what a frame of it at rest takes, as JSON.
    fn fed_dump(&mut self, state: &mut AppState, path: &Path) -> Result<(), String> {
        let timed = Instant::now();
        self.idle(state, TIMED_FRAMES as usize)?;
        let frame_ms = timed.elapsed().as_secs_f64() * 1000.0 / f64::from(TIMED_FRAMES);
        // A frame that lays the world out again, as one the camera moved in does.
        self.bridge.relay_world_feed();
        let relaid = Instant::now();
        self.idle(state, 1)?;
        let relaid_ms = relaid.elapsed().as_secs_f64() * 1000.0;
        let drawn = self.bridge.world_drawn();
        let session = state.world_session().ok_or("no world session is held")?;
        let waiting = session.waiting();
        let picking = session.picking();
        let picked = picking.picked().map(|picked| {
            serde_json::json!({
                "address": picked.name.address,
                "file": picked.name.file,
                "place": picked.name.place,
                "archetype": picked.name.archetype,
                "archetype_name": picked.name.archetype_name,
                "position": picked.position.to_array(),
                "level": format!("{:?}", picked.level),
                "fade": picked.fade,
                "twins": picked.twins.iter().map(|twin| twin.address.clone()).collect::<Vec<_>>(),
                "sphere": picked.sphere,
                "met_by": format!("{:?}", picked.by),
                "distance": picked.distance,
                "parent": picked.parent.as_ref().and_then(|(_, name)| Some(name.as_ref()?.address.clone())),
            })
        });
        let missed = match &picking {
            Picking::Missed(why) => Some(why.shown()),
            Picking::Nothing | Picking::Picked(_) => None,
        };
        let unread: Vec<serde_json::Value> = (session.unread().iter())
            .map(|unread| {
                serde_json::json!({
                    "kind": match unread.kind {
                        Kind::Map => "map",
                        Kind::Model => "model",
                        Kind::Texture => "texture",
                    },
                    "why": unread.why.shown(),
                    "count": unread.count,
                })
            })
            .collect();
        let (weather, undrawn, named) = match session.contract_session() {
            Some(driven) => {
                let weather = driven.weather();
                let named = driven
                    .weathers()
                    .into_iter()
                    .find(|kind| kind.id == weather);
                (weather, driven.undrawn(), named)
            }
            None => (0, Default::default(), None),
        };
        let _ = weather;
        // What the frame of the game's own programs drew and left out, where the world is drawn by them.
        let (cost, _) = self.bridge.world_cost();
        let shaded = self.bridge.world_shaded_report().map(|report| {
            let by_effect = |counted: &std::collections::BTreeMap<String, usize>| -> Vec<_> {
                let listed = counted.iter();
                listed.map(|(effect, meshes)| serde_json::json!({ "effect": effect, "meshes": meshes })).collect()
            };
            let with_reasons = |listed: &std::collections::BTreeMap<(String, String), usize>| -> Vec<_> {
                let rows = listed.iter();
                rows.map(|((effect, why), meshes)| {
                    serde_json::json!({ "effect": effect, "why": why, "meshes": meshes })
                })
                .collect()
            };
            let (by_default, refused) = (with_reasons(&report.by_default), with_reasons(&report.refused));
            let pipelines = report.pipelines;
            serde_json::json!({
                "draws_camera": report.draws.first(),
                "draws_cascades": report.draws.get(1..),
                "draws_decals": report.decal_draws,
                "draws_forward": report.forward_draws,
                "meshes_decals": report.own_decals,
                "meshes_blended": report.own_forward,
                "draws_water": report.water_draws,
                "meshes_water": report.own_water,
                "draws_of_batches": report.batch_draws,
                "instances_of_batches": report.batch_instances,
                "batches_not_drawn": with_reasons(&report.batches_not_drawn),
                "meshes_by_their_own_effect": report.own,
                "meshes_by_the_default_effect": by_default,
                "meshes_not_drawn": refused,
                "meshes_left_out": with_reasons(&report.left_out),
                "meshes_not_drawn_yet": by_effect(&report.not_drawn_yet),
                "meshes_waiting": report.waiting,
                "prepare_ms_of_the_last_frame": cost.fed.0.as_secs_f64() * 1000.0,
                "record_ms_of_the_last_frame": cost.fed.1.as_secs_f64() * 1000.0,
                "per_draw_bytes": report.wrote.draw_bytes,
                "per_draw_copies": report.wrote.copies,
                "pipelines": {
                    "asked": pipelines.asked,
                    "built": pipelines.built,
                    "refused": pipelines.refused,
                    "build_ms_summed": pipelines.build_time.as_secs_f64() * 1000.0,
                    "build_ms_longest": pipelines.longest.as_secs_f64() * 1000.0,
                    "waited_ms": pipelines.waited.as_secs_f64() * 1000.0,
                },
            })
        });
        // What lit it: the lights of its models and the far lights of its maps, by the game's own passes.
        let lights = self.bridge.world_lights_drawn().map(|lit| {
            serde_json::json!({
                "of_models_lit": lit.of_models,
                "far_lit": lit.far,
                "far_given_way_to_a_models_light": lit.given_way,
                "drawn_as_volumes": lit.drawn,
                "past_the_cap": lit.past_the_cap,
                "glows": lit.glows,
            })
        });
        // What it drew of the sea by the game's water effect, and whether the day's fog was laid over depth.
        let sea = self.bridge.world_sea_report().map(|sea| {
            serde_json::json!({
                "sheets": sea.sheets,
                "drawn": sea.drawn,
                "out_of_view": sea.out_of_view,
                "past_the_reach": sea.past_the_reach,
                "quads_stated_invisible": sea.left_out.invisible,
                "quads_left_out_by_type": sea.left_out.left_out_by_type,
                "quads_with_no_extent": sea.left_out.empty,
                "draws": sea.draws,
                "not_drawn": sea.not_drawn,
                "registers": sea.registers.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(),
            })
        });
        let json = serde_json::json!({
            "game": session.key().game.label(),
            "mode": format!("{:?}", self.bridge.mode()),
            "shaded": shaded,
            "sea": sea,
            "lights": lights,
            "depth_fog": self.bridge.world_fog_applied(),
            "exposure_measured": self.bridge.world_post_chain().0,
            "mapped_by_the_composite_pass": self.bridge.world_post_chain().1,
            "weather": named.map(|kind| kind.name),
            "undrawn": { "stand_ins": undrawn.stand_ins, "lists": undrawn.lists },
            "frame_ms_at_rest": frame_ms,
            "frame_ms_laid_out_again": relaid_ms,
            "waiting": { "maps": waiting.maps, "models": waiting.models, "textures": waiting.textures },
            "drawn": {
                "selected": drawn.selected,
                "seen": drawn.seen,
                "draws": drawn.draws,
                "models": drawn.models,
                "textures": drawn.textures,
                "textures_unread": drawn.textures_unread,
                "device_bytes": drawn.bytes,
                "pages": drawn.pages,
            },
            "unread": unread,
            "picked": picked,
            "missed": missed,
        });
        let text = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        println!("dump  {}", path.display());
        Ok(())
    }
}
