//! GTA VI's anim scenes on the command line: `rpf scan-open` on one prints its scenes, their
//! entities and their events, each as its body states it. Nothing is written.

use or_io::gta6::anim_scene::{self, AnimSceneBody, Event};

/// The scenes, events and entities `scan-open` lists of an anim scene before it counts the rest.
const ROWS: usize = 8;

/// Print the anim scene a headerless resource's sections hold, or say why its reader refuses it.
pub(crate) fn print_body(virtual_section: &[u8], physical: &[u8]) -> Result<(), String> {
    if !anim_scene::is_anim_scene(virtual_section) {
        return Ok(());
    }
    let body = anim_scene::open(virtual_section, physical)
        .map_err(|e| format!("GTA VI's anim-scene reader refuses this body: {e}"))?;
    lines(&body, ROWS).iter().for_each(|l| println!("{l}"));
    Ok(())
}

fn time(t: Option<f32>) -> String {
    match t {
        Some(t) => format!("{t:.3}"),
        None => "none".to_string(),
    }
}

fn event_line(lead: &str, e: &Event) -> String {
    let mut line = format!(
        "{lead} {} {} .. {} s, preload {}",
        e.class,
        time(e.start),
        time(e.end),
        time(e.preload)
    );
    if let Some(entity) = &e.entity {
        line.push_str(&format!(", entity {entity}"));
    }
    if let Some(clip) = &e.clip {
        line.push_str(&format!(", clip {} {}", clip.dictionary, clip.name));
    }
    line
}

/// What an anim scene states, with at most `rows` scenes, events and entities listed.
fn lines(body: &AnimSceneBody, rows: usize) -> Vec<String> {
    let mut out = vec![match body.map {
        true => format!(
            "  anim scene    a map of {} scenes (hash_233FA41B)",
            body.scenes.len()
        ),
        false => "  anim scene    one scene (hash_1EBDDB5B)".to_string(),
    }];
    for (k, scene) in body.scenes.iter().enumerate().take(rows) {
        let events: Vec<&Event> = scene.all_events().collect();
        let reversed = (events.iter())
            .filter(|e| e.span().is_some_and(|(start, end)| start > end))
            .count();
        let timeless = events.iter().filter(|e| e.span().is_none()).count();
        out.push(format!(
            "  scene {k} {}: {} events of its own, {} entities, {} events in all; {reversed} start after their end, {timeless} state no finite times",
            scene.key.as_deref().unwrap_or("(the body's one scene)"),
            scene.events.len(),
            scene.entities.len(),
            events.len()
        ));
        for event in scene.events.iter().take(rows) {
            out.push(event_line("    event", event));
        }
        for entity in scene.entities.iter().take(rows) {
            out.push(format!(
                "    entity {} {}: {} events",
                entity.key,
                entity.class,
                entity.events.len()
            ));
            for event in entity.events.iter().take(rows) {
                out.push(event_line("      event", event));
            }
        }
    }
    if body.scenes.len() > rows {
        out.push(format!("  ... {} more scenes", body.scenes.len() - rows));
    }
    out
}
