//! Every material of a world bound once: its map as a place in one array of textures, named by a record of one buffer, so that draws of different materials go out in one call.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// What a device binds an array of textures with, a draw picking its own.
pub(super) const FEATURES: wgpu::Features = wgpu::Features::TEXTURE_BINDING_ARRAY
    .union(wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING);
/// The maps a table holds at most, and the least a device must bind for a table to be made.
pub(super) const MAPS: u32 = 32_768;
const LEAST: u32 = 1024;
/// The bytes of a record: the place of its map, in the first of four words.
const RECORD: usize = 16;
/// The records past which a flush writes the whole buffer in place of each.
const EACH: usize = 64;

/// The features of `features` a device draws a world with: those it binds a table with, `limits` raised to the maps a table holds as far as `has` reaches, and the one it draws a wireframe's triangles as lines with.
pub fn device_needs(
    features: wgpu::Features,
    has: &wgpu::Limits,
    limits: &mut wgpu::Limits,
) -> wgpu::Features {
    let lines = features & wgpu::Features::POLYGON_MODE_LINE;
    if !features.contains(FEATURES) {
        return lines;
    }
    let bound = &mut limits.max_binding_array_elements_per_shader_stage;
    *bound = (*bound).max(has.max_binding_array_elements_per_shader_stage.min(MAPS));
    lines | features & (FEATURES | wgpu::Features::PARTIALLY_BOUND_BINDING_ARRAY)
}

/// A material's map as its own bind group binds it, made when first asked for.
pub(super) struct Handle {
    /// Its record in the table, where the world has one.
    pub(super) id: Option<u32>,
    group: OnceLock<wgpu::BindGroup>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    view: wgpu::TextureView,
    /// Where its record is handed back when the last clone goes.
    freed: Option<Arc<Mutex<Vec<u32>>>>,
}

impl Handle {
    pub(super) fn new(
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        view: &wgpu::TextureView,
        table: Option<&mut Table>,
    ) -> Self {
        let freed = table.as_ref().map(|table| Arc::clone(&table.freed));
        Self {
            id: table.map(|table| table.add(view)),
            group: OnceLock::new(),
            layout: layout.clone(),
            sampler: sampler.clone(),
            view: view.clone(),
            freed,
        }
    }

    /// Its own bind group: its maps by slot, the one sampler after them, and its constants after that.
    pub(super) fn group(&self, device: &wgpu::Device) -> &wgpu::BindGroup {
        self.group.get_or_init(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("viewport-world-material-bg"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        })
    }

    pub(super) fn made(&self) -> Option<&wgpu::BindGroup> {
        self.group.get()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let (Some(id), Some(freed)) = (self.id, &self.freed) {
            if let Ok(mut freed) = freed.lock() {
                freed.push(id);
            }
        }
    }
}

/// The records of every material alive, and the one bind group that binds the maps of those a frame draws.
// ⚠ The device accounts for every texture of a group in each pass that binds it, so the group holds the maps of what is drawn and no more: one of every material alive cost more than a group a material.
// A view is hashed and compared as the handle it is, which nothing behind it changes.
#[allow(clippy::mutable_key_type)]
pub(super) struct Table {
    pub(super) layout: wgpu::BindGroupLayout,
    most: u32,
    /// Whether the device binds fewer textures than the array declares.
    partial: bool,
    /// What place 0 holds, which a map past the array's end is drawn as.
    filler: wgpu::TextureView,
    /// The records, [`RECORD`] bytes each: the place of a material's map in the group as last made.
    records: Vec<u8>,
    /// The maps of each record, none where its material is gone, and the records to hand out again.
    views: Vec<Option<wgpu::TextureView>>,
    free: Vec<u32>,
    freed: Arc<Mutex<Vec<u32>>>,
    /// The making of the group each record's places were last written for, and the making the group is of.
    made_for: Vec<u64>,
    /// The maps the group binds, each at its place, the place of each, and how many a making from nothing last took.
    bound: Vec<wgpu::TextureView>,
    places: HashMap<wgpu::TextureView, u32>,
    base: usize,
    making: u64,
    /// Whether a material of the group is gone, whose maps the group still holds.
    stale: bool,
    buffer: Option<wgpu::Buffer>,
    group: Option<wgpu::BindGroup>,
    full: bool,
}

#[allow(clippy::mutable_key_type)]
impl Table {
    /// A table for materials whose constants take `constants` bytes, where `device` binds one; `filler` is what a place with no map holds.
    pub(super) fn new(device: &wgpu::Device, filler: &wgpu::TextureView) -> Option<Self> {
        let most = (device.limits().max_binding_array_elements_per_shader_stage).min(MAPS);
        // A developer's way back to a bind group a material, to tell the two apart by.
        let off = std::env::var_os("OPENRAGE_WORLD_MATERIALS").is_some_and(|v| v == "bound");
        if off || !device.features().contains(FEATURES) || most < LEAST {
            return None;
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport-world-table-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: std::num::NonZeroU32::new(most),
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        Some(Self {
            layout,
            most,
            partial: (device.features()).contains(wgpu::Features::PARTIALLY_BOUND_BINDING_ARRAY),
            filler: filler.clone(),
            records: Vec::new(),

            views: Vec::new(),
            free: Vec::new(),
            freed: Arc::default(),
            made_for: Vec::new(),
            making: 0,
            bound: Vec::new(),
            places: HashMap::new(),
            base: 0,
            stale: false,
            buffer: None,
            group: None,
            full: false,
        })
    }

    /// Take back the records whose materials are gone.
    fn release(&mut self) {
        let gone = match self.freed.lock() {
            Ok(mut freed) => std::mem::take(&mut *freed),
            Err(_) => return,
        };
        for id in gone {
            // The group holds its maps until it is made again
            self.stale |= self.made_for[id as usize] == self.making;
            self.views[id as usize] = None;
            self.free.push(id);
        }
    }

    /// The record of a material of this map.
    fn add(&mut self, view: &wgpu::TextureView) -> u32 {
        self.release();
        let id = self.free.pop().unwrap_or_else(|| {
            self.views.push(None);
            self.made_for.push(0);
            self.records.resize(self.records.len() + RECORD, 0);
            self.views.len() as u32 - 1
        });
        self.views[id as usize] = Some(view.clone());
        // No group is of making nought: its places are written when it is first drawn
        self.made_for[id as usize] = 0;
        self.records[id as usize * RECORD..][..RECORD].fill(0);
        id
    }

    /// The group that binds the materials of the records `drawn`: the one of the last frame while it holds them all, else one that holds the maps of the new ones after those it held, each new record's places written for it.
    pub(super) fn flush(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sampler: &wgpu::Sampler,
        drawn: impl Iterator<Item = u32> + Clone,
    ) -> wgpu::BindGroup {
        self.release();
        let held = |id: u32| self.made_for.get(id as usize) == Some(&self.making);
        let all_held = drawn.clone().all(held);
        // At rest a group that holds the maps of materials gone is made again, to let them go
        if let (true, Some(group)) = (all_held && !self.stale, &self.group) {
            return group.clone();
        }
        // ⚠ A group made of what is drawn alone costs a frame in flight 2 to 8 ms, a new material nearly every frame: new maps are added after those held, and the group is made from nothing only once it holds twice what the last such making took, or at rest.
        let whole = self.group.is_none() || all_held || self.bound.len() > 2 * self.base;
        if whole {
            self.making += 1;
            self.bound.clear();
            self.bound.push(self.filler.clone());
            self.places.clear();
            self.places.insert(self.filler.clone(), 0);
        }
        let mut written = Vec::new();
        for id in drawn {
            let id = id as usize;
            let Some(map) = self.views.get(id).and_then(Option::as_ref) else {
                continue;
            };
            if std::mem::replace(&mut self.made_for[id], self.making) == self.making {
                continue;
            }
            let place: u32 = match self.places.get(map) {
                Some(place) => *place,
                None if (self.bound.len() as u32) < self.most => {
                    self.bound.push(map.clone());
                    self.places.insert(map.clone(), self.bound.len() as u32 - 1);
                    self.bound.len() as u32 - 1
                }
                // ponytail: past `most` textures a map is drawn as the filler; a second group, or an array as large as the device binds, if a frame ever draws more.
                None => {
                    if !std::mem::replace(&mut self.full, true) {
                        tracing::warn!(
                            most = self.most,
                            "a frame's materials name more textures than one array binds: the rest draw white"
                        );
                    }
                    0
                }
            };
            let at = id * RECORD;
            self.records[at..at + 4].copy_from_slice(&place.to_le_bytes());
            written.push(id);
        }
        if whole {
            self.base = self.bound.len().max(LEAST as usize);
        }
        let needed = self.records.len().max(RECORD) as wgpu::BufferAddress;
        let kept = (self.buffer.take()).filter(|buffer| buffer.size() >= needed);
        let every = whole || kept.is_none() || written.len() > EACH;
        let buffer = kept.unwrap_or_else(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("viewport-world-table"),
                size: needed.next_power_of_two(),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        match every {
            true => queue.write_buffer(&buffer, 0, &self.records),
            false => {
                for id in written {
                    let at = id * RECORD;
                    queue.write_buffer(&buffer, at as u64, &self.records[at..at + RECORD]);
                }
            }
        }
        let mut bound: Vec<&wgpu::TextureView> = self.bound.iter().collect();
        if !self.partial {
            bound.resize(self.most as usize, &self.filler);
        }
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport-world-table-bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureViewArray(&bound),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        self.buffer = Some(buffer);
        self.stale &= !whole;
        self.group = Some(group.clone());
        group
    }
}
