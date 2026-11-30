//! The game's own lighting pass in Shaded, where the developer's aid `lit=game` asks for it:
//! read from the install's effect container and translated once a session, built for the device
//! on a worker, and handed to each scene that lacks it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use or_cli::{Gta6Feed as Filled, Gta6Stage as Stage};
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9Scan};
use or_io::gta5::shaders::sgd5::{Sgd5File, Sgd5Program};
use or_renderer::game_shaders::meshlets::{
    self, Feed, FrameLightPass, FrameLightStages, MeshletScene,
};
use or_renderer::game_shaders::trace;

/// The bytes one effect container is read to.
const CONTAINER_LIMIT: u64 = 1 << 30;
/// The kind of material the pass lights: the standard one.
const STANDARD: usize = 0;

/// The vertex stage the falloff table is baked with: a triangle over the whole target that hands
/// the game's program each texel's place, from nought to one across and down.
const TABLE_VERTEX: &str = "
struct Out { @builtin(position) position: vec4<f32>, @location(0) param0_: vec4<f32> }
@vertex fn main(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0), vec4<f32>(corner.x, 1.0 - corner.y, 0.0, 1.0));
}";

/// The pass as far as it is built: nothing while the worker builds it, then the pass or why
/// there is none.
type Slot = Arc<Mutex<Option<Result<Arc<FrameLightPass>, String>>>>;

// ponytail: one pass a session, built for the device that first asked; a device made anew is
// not handed one. Key it by the device if the aid outlives a lost device.
static PASS: Mutex<Option<Slot>> = Mutex::new(None);

/// What fills each binding of `stage`, into `out`: a binding with no feed is noughts.
fn feeds(stage: &Stage, out: &mut BTreeMap<(u32, u32), Feed>) {
    for fed in &stage.feeds {
        let headed = |bytes: &[u8]| super::gta6_meshlets::headed(fed.header, bytes);
        let feed = match &fed.feed {
            Filled::Stated(bytes) => Feed::Bytes(headed(bytes)),
            Filled::Zero(_) if fed.header.is_some() => Feed::Bytes(headed(&[])),
            Filled::Blank | Filled::White => Feed::Textures(vec![None]),
            Filled::Frame(frame) => Feed::Frame(super::gta6_meshlets::frame_feed(*frame)),
            _ => continue,
        };
        out.insert((fed.group, fed.binding), feed);
    }
}

/// The two stages of the lighting pass, read from the first effect container of `archive` that
/// holds its programs, and translated.
fn stages(archive: &Path) -> Result<FrameLightStages, String> {
    let file = std::fs::File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let scan = Rpf9Scan::new(&file, 0..u64::MAX).map_err(|e| e.to_string())?;
    let mut why = "the archive holds no effect container".to_string();
    for find in scan {
        let find = find.map_err(|e| e.to_string())?;
        if !matches!(find.kind, Rpf9BodyKind::Sgd5 { .. }) {
            continue;
        }
        let (_, bytes) =
            read_rpf9_body(&file, find.offset, CONTAINER_LIMIT).map_err(|e| e.to_string())?;
        let container = Sgd5File::open(&bytes).map_err(|e| e.to_string())?;
        let [(vertex, screen), (pixel, lit)] =
            match or_cli::gta6_frame_programs(&container, STANDARD) {
                Ok(programs) => programs,
                Err(refusal) => {
                    why = refusal;
                    continue;
                }
            };
        let inflated = |program: &Sgd5Program| {
            let stream = (bytes.get(program.stream.clone()))
                .ok_or_else(|| format!("{} lies past its container", program.name))?;
            program.inflate(stream).map_err(|e| e.to_string())
        };
        let pass = or_cli::translate_gta6_frame_pass(
            &inflated(vertex)?,
            &inflated(pixel)?,
            [&vertex.variables, &pixel.variables],
            [screen, lit],
        )?;
        tracing::info!(vertex = %vertex.name, pixel = %pixel.name, "GTA VI's lighting pass was translated");
        let mut fed = BTreeMap::new();
        feeds(&pass.vertex, &mut fed);
        feeds(&pass.pixel, &mut fed);
        let falloff = or_cli::gta6_falloff_program(&container).and_then(|(program, effect)| {
            let mut producer = wgpu::naga::front::wgsl::parse_str(TABLE_VERTEX)
                .map_err(|e| e.emit_to_string(TABLE_VERTEX))?;
            let table = &program.variables;
            let pixel = inflated(program)?;
            let stage = or_cli::translate_gta6_table_pass(&mut producer, &pixel, table, effect)?;
            Ok((Arc::new(producer), stage.module))
        });
        if let Err(why) = &falloff {
            tracing::warn!(%why, "the falloff table is not baked by the game's program: a surface is lit whichever way it faces the light");
        }
        return Ok(FrameLightStages {
            vertex: pass.vertex.module,
            fragment: pass.pixel.module,
            feeds: fed,
            falloff: falloff.ok(),
        });
    }
    Err(why)
}

/// Whether the aid asks for the pass and the worker has not finished it: a picture taken then
/// is lit by the editor's own lighting.
pub(crate) fn awaits() -> bool {
    if !meshlets::lit_by_game_aid() {
        return false;
    }
    let held = PASS.lock().unwrap_or_else(PoisonError::into_inner);
    (held.as_ref()).is_none_or(|slot| {
        slot.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    })
}

/// Advance the pass for this frame of `scene`, where the aid asks for it: started on the worker
/// from the install's `archive` the first time, and handed to a scene that is not lit by it.
pub(crate) fn refresh(
    (device, queue): (&wgpu::Device, &wgpu::Queue),
    scene: Option<&MeshletScene>,
    archive: impl FnOnce() -> Option<PathBuf>,
) {
    if !meshlets::lit_by_game_aid() {
        return;
    }
    let mut held = PASS.lock().unwrap_or_else(PoisonError::into_inner);
    let slot = held.get_or_insert_with(|| {
        let slot = Slot::default();
        let (theirs, device, queue) = (Arc::clone(&slot), device.clone(), queue.clone());
        let archive = archive();
        let task = move || {
            let built = archive
                .ok_or_else(|| "no GTA VI install holds the effect container".to_string())
                .and_then(|archive| stages(&archive))
                .and_then(|stages| FrameLightPass::build(&device, &queue, &stages));
            if let Err(why) = &built {
                tracing::warn!(%why, "GTA VI's lighting pass did not prepare: the frame is lit by the editor's own lighting");
            }
            *theirs.lock().unwrap_or_else(PoisonError::into_inner) = Some(built.map(Arc::new));
        };
        if let Err(error) = trace::worker().run(task) {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err(error.to_string()));
        }
        slot
    });
    let built = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (Some(Ok(pass)), Some(scene)) = (built, scene) else {
        return;
    };
    if scene.lit_by_game() {
        return;
    }
    // What the device refuses of the groups is the pass's refusal, and no panic.
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let bound = scene.light_with(device, queue, Some(pass));
    let refused = pollster::block_on(validation.pop()).map(|error| error.to_string());
    match bound.and(refused.map_or(Ok(()), Err)) {
        Ok(()) => tracing::info!(
            "a GTA VI frame's standard pixels are lit by the game's own lighting program"
        ),
        // ponytail: one scene's refusal ends the pass for the session; no scene is asked again.
        Err(why) => {
            tracing::warn!(%why, "GTA VI's lighting pass does not bind to the scene");
            let _ = scene.light_with(device, queue, None);
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err(why));
        }
    }
}
