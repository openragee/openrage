//! How much of the world the device keeps and takes in a frame, what goes first when it holds
//! too much, and what is asked for first while the camera moves.

use std::time::{Duration, Instant};

use glam::Vec3;
use or_renderer::game_shaders::store::Sizes;

/// The bytes of models, and of textures, put on the device in one frame; the rest wait for the next.
const MODELS_A_FRAME: u64 = 48 << 20;
const TEXTURES_A_FRAME: u64 = 8 << 20;
/// How long a frame spends putting models and textures on the device, all told, once each kind has put something: a quarter of a frame at 60 a second.
// ⚠ Bytes alone do not bound the time: a frame of many small models paid tens of milliseconds under the byte budget.
const TAKING: Duration = Duration::from_millis(4);
/// The bytes of models, and of textures, kept where the device does not say how much memory it
/// has: those of a card of 8 GiB.
const MODELS_KEPT: u64 = 3 << 30;
const TEXTURES_KEPT: u64 = 1 << 30;
/// The least of either kept, however little memory the device says it has.
const LEAST_KEPT: u64 = 256 << 20;
/// The bytes of a page's vertex buffer and of its index buffer, where the device takes buffers that large.
const PAGE_VERTICES: u64 = 192 << 20;
const PAGE_INDICES: u64 = 64 << 20;
/// How far ahead in time the camera is taken to be when what loads first is chosen, in seconds,
/// and the most it is taken to move in that time, in metres.
const LEAD: f32 = 0.5;
const MOST_LEAD: f32 = 150.0;

/// What the world may hold on a device and put there in a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Budgets {
    /// The bytes of models, and of textures, kept, past which those that do not draw go.
    pub models_kept: u64,
    pub textures_kept: u64,
    pub models_a_frame: u64,
    pub textures_a_frame: u64,
    /// The bytes of a page's vertex buffer and of its index buffer.
    pub page: (u64, u64),
    /// The largest buffer the device makes, in bytes.
    pub most_buffer: u64,
    /// The longest side a texture is asked for at, in pixels.
    pub most_side: u32,
    /// Whether every map a material binds is brought to the device, where only its colour map is else.
    pub every_map: bool,
}

/// The variable that says which maps of a material a fed world brings to the device: `colour` for its colour map alone, anything else, or nothing, for every map it binds.
// ⚠ The plain modes sample the colour map alone; every map is what a game's programs sample. What the others cost the device is measured in the crate reference, and this is the one switch that leaves them out.
pub(super) const MAPS_VARIABLE: &str = "OPENRAGE_WORLD_MAPS";

/// Whether `value` of [`MAPS_VARIABLE`] leaves every map but the colour map out.
pub(super) fn colour_alone_set(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim().eq_ignore_ascii_case("colour"))
}

/// The variable a person sets to the device memory, in MiB, the world's budgets are worked out from, where the device states none.
pub(super) const MEMORY_VARIABLE: &str = "OPENRAGE_WORLD_MEMORY_MIB";

/// The bytes of device memory `value` of [`MEMORY_VARIABLE`] states: a whole number of MiB, none for anything else.
pub(super) fn memory_set(value: Option<&str>) -> Option<u64> {
    let mib: u64 = value?.trim().parse().ok()?;
    mib.checked_mul(1 << 20).filter(|bytes| *bytes > 0)
}

impl Budgets {
    /// The budgets of a device of these limits and of `memory` bytes, where it says how many.
    pub(super) fn of(limits: &wgpu::Limits, memory: Option<u64>) -> Self {
        // Half of the memory is the world's, three parts of four models: the fixed budgets are these of 8 GiB.
        let (models_kept, textures_kept) = match memory {
            Some(memory) => (
                (memory / 8 * 3).max(LEAST_KEPT),
                (memory / 8).max(LEAST_KEPT),
            ),
            None => (MODELS_KEPT, TEXTURES_KEPT),
        };
        Self {
            models_kept,
            textures_kept,
            models_a_frame: MODELS_A_FRAME,
            textures_a_frame: TEXTURES_A_FRAME,
            page: (
                PAGE_VERTICES.min(limits.max_buffer_size),
                PAGE_INDICES.min(limits.max_buffer_size),
            ),
            most_buffer: limits.max_buffer_size,
            most_side: limits.max_texture_dimension_2d,
            every_map: true,
        }
    }
}

impl Budgets {
    /// What the store's pages take of the budgets.
    pub(super) fn sizes(&self) -> Sizes {
        Sizes {
            page: self.page,
            most_buffer: self.most_buffer,
        }
    }
}

/// What the last frame of the world cost the CPU, and what it laid out, for a measurement to read.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WorldCost {
    /// The whole of the frame's world on the CPU, and whether it laid the world out again.
    pub refresh: Duration,
    pub laid: bool,
    /// Of the frame: putting what arrived on the device.
    pub taking: Duration,
    /// Of the last layout: drawing the occluders, the cull and the placing, and all of it.
    pub occlude: Duration,
    pub cull: Duration,
    pub layout: Duration,
    /// Chunks the selection gave, and those in view the occluders hid.
    pub chunks: usize,
    pub hidden: usize,
    /// Occluder boxes and models drawn.
    pub occluders: (usize, usize),
    /// Instances laid out.
    pub laid_instances: usize,
    /// Bytes of models and of textures put on the device this frame.
    pub uploaded: (u64, u64),
    /// Models and textures let go so far, and those of them that came back.
    pub evicted: (u64, u64),
    pub reread: (u64, u64),
    /// Of the frame, where the game's own programs draw the world: making its draws with what the game sets for each, and recording the whole frame's calls.
    pub fed: (Duration, Duration),
}

/// How many entries each of the world's maps and sets holds, for a census of what grows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorldSets {
    /// Models on the device, and those of them that did not read.
    pub models: usize,
    pub missing: usize,
    /// Textures held or known missing.
    pub textures: usize,
    /// Material slots, those of them free, and the keys they are found by.
    pub materials: usize,
    pub free_materials: usize,
    pub material_keys: usize,
    /// The models and the textures remembered as let go.
    pub gone: (usize, usize),
}

impl super::gta6::Gta6WorldGpu {
    /// How many entries each map and set holds now.
    pub(super) fn sets(&self) -> WorldSets {
        let missing = (self.models.values())
            .filter(|slot| matches!(slot, super::gta6::Slot::Missing))
            .count();
        WorldSets {
            models: self.models.len(),
            missing,
            textures: self.textures.map.len(),
            materials: self.materials.len(),
            free_materials: self.free_materials.len(),
            material_keys: self.material_of.len(),
            gone: (self.gone.0.len(), self.gone.1.len()),
        }
    }
}

impl super::RenderBridge {
    /// How many entries each of the world's maps and sets holds.
    pub fn world_sets(&self) -> WorldSets {
        self.world.gta6.sets()
    }
}

/// The most keys a set of what was let go holds before it starts again: a key let go before that is not counted when it comes back.
const GONE_KEPT: usize = 1 << 16;

/// Remember `key` among `gone`, which starts again once it holds [`GONE_KEPT`].
pub(super) fn remember<K: Eq + std::hash::Hash>(gone: &mut std::collections::HashSet<K>, key: K) {
    if gone.len() >= GONE_KEPT {
        *gone = Default::default();
    }
    gone.insert(key);
}

/// The longest a frame spends putting what arrived on the device, however slow the frames are.
const MOST_TAKING: Duration = Duration::from_millis(250);

/// How long a frame after one of `last` spends putting what arrived on the device: [`TAKING`], or a quarter of the last frame where that is longer, and how many times the bytes a frame puts grow with it.
// ⚠ A fixed 4 ms of frames that each took a second put a model and a texture a frame on the device: a street scene settled in tens of minutes, its readers idle.
pub(super) fn taking(last: Option<Duration>) -> (Duration, u64) {
    let time = last.map_or(TAKING, |last| (last / 4).clamp(TAKING, MOST_TAKING));
    (time, (time.as_micros() / TAKING.as_micros()) as u64)
}

/// Whether a frame that began putting things on the device at `since`, and has put `bytes` of this kind so far, puts another within `time`.
pub(super) fn may_take(since: Instant, bytes: u64, time: Duration) -> bool {
    bytes == 0 || since.elapsed() < time
}

/// Something on the device that did not draw this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Idle<K> {
    pub key: K,
    pub bytes: u64,
    /// Whether the selection still holds it, so that letting it go has it read again.
    pub held: bool,
    /// How far from the camera it last drew.
    pub away: f32,
}

/// Those of `idle` that go so that `over` bytes are let go: what the selection no longer holds
/// first, and of each kind the farthest first.
pub(super) fn evicted<K>(mut idle: Vec<Idle<K>>, over: u64) -> Vec<Idle<K>> {
    idle.sort_unstable_by(|a, b| a.held.cmp(&b.held).then(b.away.total_cmp(&a.away)));
    let mut freed = 0;
    (idle.into_iter())
        .take_while(|idle| {
            let more = freed < over;
            freed += idle.bytes;
            more
        })
        .collect()
}

/// Where the camera at `eye` is taken to be shortly, having been at `was` `dt` seconds ago: what
/// is nearest there is asked for first, so that what is ahead of a moving camera comes first.
pub(super) fn ahead(eye: Vec3, was: Vec3, dt: f32) -> Vec3 {
    if dt <= 0.0 {
        return eye;
    }
    eye + ((eye - was) / dt * LEAD).clamp_length_max(MOST_LEAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_no_larger_than_the_device_makes_a_buffer() {
        let limits = wgpu::Limits {
            max_buffer_size: 32 << 20,
            ..Default::default()
        };
        let budgets = Budgets::of(&limits, None);
        assert_eq!(budgets.page, (32 << 20, 32 << 20));
        assert_eq!(budgets.most_buffer, 32 << 20);
    }
}
