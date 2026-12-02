//! The viewport's GPU texture budget: each upload's bytes are counted as it is
//! made, and the least recently used texture goes once the total passes the
//! budget the preferences keep.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use or_io::codec::texture::TextureSource;

/// `None` is the active selection's texture, `Some(entry)` a thumbnail entry's.
pub type GpuTextureKey = (Option<crate::state::SelectionKey>, String);

/// What an upload is made from: a texture's format, size and levels, and every byte it stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureStamp(u64);

impl TextureStamp {
    pub fn of(texture: &impl TextureSource) -> Self {
        let mut hasher = std::hash::DefaultHasher::new();
        let format = texture.pixel_format() as u32;
        let shape = (texture.stored_size(), texture.stored_levels());
        (format, texture.is_srgb(), shape).hash(&mut hasher);
        texture.payload().hash(&mut hasher);
        Self(hasher.finish())
    }

    /// The stamp of an upload made from what `read` identifies, where hashing its bytes would read them.
    pub fn of_read(read: u64) -> Self {
        Self(read)
    }
}

/// What the viewport holds on the GPU, published to the state for the Statistics panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuUsage {
    pub texture_bytes: usize,
    pub buffer_bytes: usize,
    pub target_bytes: usize,
    pub thumbnail_bytes: usize,
    pub line_buffer_bytes: usize,
    pub particle_instance_bytes: usize,
    pub uniform_buffer_bytes: usize,
    pub default_texture_bytes: usize,
    pub driver: DriverObjects,
}

/// What wgpu reports: a count for each kind of its own objects, which it gives no size, and what
/// its allocator holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DriverObjects {
    pub render_pipelines: usize,
    pub compute_pipelines: usize,
    pub shader_modules: usize,
    pub bind_groups: usize,
    pub bind_group_layouts: usize,
    pub pipeline_layouts: usize,
    pub samplers: usize,
    /// The bytes the backend's allocator handed out for buffers and textures and the memory it
    /// reserved for them, where the backend keeps a report.
    pub allocator: Option<(u64, u64)>,
}

impl DriverObjects {
    /// Each kind at the objects wgpu still holds for the app, and the allocator's two totals.
    pub fn of(
        report: &wgpu::wgc::global::GlobalReport,
        allocator: Option<&wgpu::AllocatorReport>,
    ) -> Self {
        let hub = &report.hub;
        let live = |kind: &wgpu::wgc::registry::RegistryReport| kind.num_kept_from_user;
        Self {
            render_pipelines: live(&hub.render_pipelines),
            compute_pipelines: live(&hub.compute_pipelines),
            shader_modules: live(&hub.shader_modules),
            bind_groups: live(&hub.bind_groups),
            bind_group_layouts: live(&hub.bind_group_layouts),
            pipeline_layouts: live(&hub.pipeline_layouts),
            samplers: live(&hub.samplers),
            allocator: allocator.map(|a| (a.total_allocated_bytes, a.total_reserved_bytes)),
        }
    }

    /// What `device`, made by `instance`, holds now; nothing without the instance.
    pub fn read(instance: Option<&wgpu::Instance>, device: &wgpu::Device) -> Self {
        let Some(report) = instance.and_then(wgpu::Instance::generate_report) else {
            return Self::default();
        };
        Self::of(&report, device.generate_allocator_report().as_ref())
    }
}

struct Entry<V> {
    value: V,
    bytes: usize,
    last_used: u64,
    stamp: TextureStamp,
}

/// ⚠ An evicted texture that a live mesh draw still binds stays on the GPU
/// until that draw is rebuilt; the count drops at eviction.
pub struct GpuTextures<V> {
    entries: HashMap<GpuTextureKey, Entry<V>>,
    tick: u64,
    bytes: usize,
    budget: usize,
}

impl<V: Clone> GpuTextures<V> {
    pub fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            tick: 0,
            bytes: 0,
            budget,
        }
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Evicts at once down to a lowered budget.
    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
        self.evict_to_budget();
    }

    /// The upload under `key` if `stamp` made it; one made from other pixels is dropped with its bytes.
    pub fn get(&mut self, key: &GpuTextureKey, stamp: TextureStamp) -> Option<V> {
        self.tick += 1;
        if self.entries.get(key)?.stamp != stamp {
            self.remove(key);
            return None;
        }
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.tick;
        Some(entry.value.clone())
    }

    pub fn insert(&mut self, key: GpuTextureKey, value: V, bytes: usize, stamp: TextureStamp) {
        self.tick += 1;
        self.bytes += bytes;
        let entry = Entry {
            value,
            bytes,
            last_used: self.tick,
            stamp,
        };
        if let Some(old) = self.entries.insert(key, entry) {
            self.bytes -= old.bytes;
        }
        self.evict_to_budget();
    }

    /// Drop the upload under `key`, and its bytes with it.
    pub fn remove(&mut self, key: &GpuTextureKey) {
        if let Some(old) = self.entries.remove(key) {
            self.bytes -= old.bytes;
        }
    }

    pub fn retain(&mut self, keep: impl Fn(&GpuTextureKey) -> bool) {
        self.entries.retain(|key, _| keep(key));
        self.bytes = self.entries.values().map(|e| e.bytes).sum();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    fn evict_to_budget(&mut self) {
        while self.bytes > self.budget && self.entries.len() > 1 {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(e) = self.entries.remove(&victim) {
                self.bytes -= e.bytes;
                tracing::trace!(texture = %victim.1, "Evicted viewport GPU texture");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXELS: TextureStamp = TextureStamp(1);

    fn key(name: &str) -> GpuTextureKey {
        (None, name.to_string())
    }

    #[test]
    fn an_upload_of_other_pixels_is_dropped_with_its_bytes() {
        let mut gpu = GpuTextures::new(1000);
        gpu.insert(key("edited"), (), 100, PIXELS);
        gpu.insert(key("untouched"), (), 50, PIXELS);

        let edited = TextureStamp(2);
        assert!(
            gpu.get(&key("edited"), edited).is_none(),
            "the copy of the pixels before the edit is drawn"
        );
        assert_eq!(gpu.bytes(), 50, "the dropped copy is still counted");
        assert!(gpu.get(&key("untouched"), PIXELS).is_some());
        gpu.remove(&key("untouched"));
        assert_eq!(gpu.bytes(), 0, "a removed copy is still counted");
    }
}
