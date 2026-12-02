//! What a scene makes on the device, made once for every surface that binds it alike, and the
//! maps that come in after a scene was prepared, bound where they are read and nowhere else.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use wgpu::util::DeviceExt;

use super::{bind, view_of, Feed, MeshletScene, MeshletSurface, ViewWrite, Volume};
use crate::game_shaders::mesh::Image;

/// The format a volume is uploaded as: its own half floats where the device filters them, else
/// four bytes of linear colour, to which [`narrowed`] brings half floats.
pub(super) fn volume_format(half: bool, filters_half: bool) -> wgpu::TextureFormat {
    match half && filters_half {
        true => wgpu::TextureFormat::Rgba16Float,
        false => wgpu::TextureFormat::Rgba8Unorm,
    }
}

/// Texels of four half floats as four bytes each, every channel clamped to nought and one.
fn narrowed(texels: &[u8]) -> Vec<u8> {
    let (halves, _) = texels.as_chunks::<2>();
    let byte = |h: &[u8; 2]| {
        let value = or_io::half::half_to_f32(u16::from_le_bytes(*h));
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    halves.iter().map(byte).collect()
}

/// What a scene has made on the device since it was prepared, counted where each is made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Uploads {
    /// Buffers made, and the bytes they were made with.
    pub buffers: u32,
    pub buffer_bytes: u64,
    /// Textures made, and the bytes of the images they were made from.
    pub textures: u32,
    pub image_bytes: u64,
    pub samplers: u32,
    /// Bind groups made.
    pub groups: u32,
    /// Bind groups made again for maps that came in after the scene was prepared.
    pub rebound: u32,
}

/// A buffer found again by its usage, its length and two digests of its bytes.
// ⚠ The bytes are not kept: two digests of 64 bits stand for them, so that buffers the size of
// a model's vertex data are held once, on the device.
type BytesKey = (wgpu::BufferUsages, usize, u64, u64);

/// A texture found again by the image's place in memory, which the entry keeps the image at,
/// the view's dimension and sample type, and the texel it stands in with where it has no image.
type ImageKey = (
    usize,
    wgpu::TextureViewDimension,
    wgpu::TextureSampleType,
    [u8; 4],
);

/// The buffers, textures and samplers a scene has made, by what they were made from.
#[derive(Default)]
pub(super) struct Made {
    buffers: HashMap<BytesKey, wgpu::Buffer>,
    textures: HashMap<ImageKey, (Option<Arc<Image>>, wgpu::TextureView)>,
    /// Array textures by the places of their slices' images, which are kept with them.
    sliced: HashMap<Vec<usize>, (Vec<Arc<Image>>, wgpu::TextureView)>,
    samplers: HashMap<bool, wgpu::Sampler>,
    /// Volume textures by the place of their texels, which are kept with them.
    volumes: HashMap<usize, (Arc<Volume>, wgpu::TextureView)>,
    pub(super) uploads: Uploads,
    /// What the forward surfaces are handed of the frame's light, written each time it moves.
    pub(super) frame: super::forward_frame::FrameHeld,
}

fn digests(bytes: &[u8]) -> (u64, u64) {
    let mut first = std::hash::DefaultHasher::new();
    first.write(bytes);
    let mut second = std::hash::DefaultHasher::new();
    second.write_u8(1);
    second.write(bytes);
    (first.finish(), second.finish())
}

impl Made {
    /// What a pass that samples the screen and tables makes: its sampler holds a place past an
    /// edge to the edge, where a material's repeats.
    pub(super) fn clamped(device: &wgpu::Device) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            samplers: HashMap::from([(false, sampler)]),
            ..Self::default()
        }
    }

    /// A buffer holding `bytes` for `usage`: with `shared`, the one already made of the same
    /// where there is one. A buffer a frame writes, or a stage may write, is never shared.
    pub(super) fn buffer(
        &mut self,
        device: &wgpu::Device,
        usage: wgpu::BufferUsages,
        bytes: &[u8],
        shared: bool,
    ) -> wgpu::Buffer {
        let key = shared.then(|| {
            let (first, second) = digests(bytes);
            (usage, bytes.len(), first, second)
        });
        if let Some(buffer) = key.as_ref().and_then(|key| self.buffers.get(key)) {
            return buffer.clone();
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage,
        });
        self.uploads.buffers += 1;
        self.uploads.buffer_bytes += bytes.len() as u64;
        if let Some(key) = key {
            self.buffers.insert(key, buffer.clone());
        }
        buffer
    }

    /// The view [`view_of`] makes of `image`, or of the texel `blank` for none, made once a scene.
    pub(super) fn view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dimension: wgpu::TextureViewDimension,
        sample: wgpu::TextureSampleType,
        image: Option<&Arc<Image>>,
        blank: [u8; 4],
    ) -> wgpu::TextureView {
        let place = image.map_or(0, |image| Arc::as_ptr(image) as usize);
        let key = (place, dimension, sample, blank);
        if let Some((_, view)) = self.textures.get(&key) {
            return view.clone();
        }
        let view = view_of(device, queue, dimension, sample, image.map(|i| &**i), blank);
        self.uploads.textures += 1;
        self.uploads.image_bytes += image.map_or(0, |image| image.rgba.len() as u64);
        // The image is kept with its view: no other comes to lie where it does while the scene lives.
        self.textures.insert(key, (image.cloned(), view.clone()));
        view
    }

    /// One array texture whose slice `i` is `images[i]`, with its levels, made once a scene;
    /// `None` unless there are two or more images, all of one size and colour space.
    pub(super) fn slices(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        images: &[Option<Arc<Image>>],
    ) -> Option<wgpu::TextureView> {
        let images: Vec<&Arc<Image>> = images.iter().flatten().collect();
        let first = images.first()?;
        let alike = |i: &&Arc<Image>| {
            (i.width, i.height, i.srgb) == (first.width, first.height, first.srgb)
                && i.rgba.len() == (i.width * i.height * 4) as usize
        };
        if images.len() < 2 || !images.iter().all(alike) {
            return None;
        }
        let key: Vec<usize> = images.iter().map(|i| Arc::as_ptr(i) as usize).collect();
        if let Some((_, view)) = self.sliced.get(&key) {
            return Some(view.clone());
        }
        let (mut texels, mut levels) = (Vec::new(), 1);
        for image in &images {
            let (own, count) =
                super::with_levels(image.width, image.height, &image.rgba, image.srgb, true);
            texels.extend_from_slice(&own);
            levels = count;
        }
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: first.width,
                    height: first.height,
                    depth_or_array_layers: images.len() as u32,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: match first.srgb {
                    true => wgpu::TextureFormat::Rgba8UnormSrgb,
                    false => wgpu::TextureFormat::Rgba8Unorm,
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &texels,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        self.uploads.textures += 1;
        self.uploads.image_bytes += images.iter().map(|i| i.rgba.len() as u64).sum::<u64>();
        let kept = images.iter().map(|i| Arc::clone(i)).collect();
        self.sliced.insert(key, (kept, view.clone()));
        Some(view)
    }

    /// The volume texture of `volume`, of one level, made once a scene, in the format
    /// [`volume_format`] picks for the device.
    pub(super) fn volume(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        volume: &Arc<Volume>,
    ) -> wgpu::TextureView {
        let place = Arc::as_ptr(volume) as usize;
        if let Some((_, view)) = self.volumes.get(&place) {
            return view.clone();
        }
        let half = wgpu::TextureFormat::Rgba16Float.guaranteed_format_features(device.features());
        let filters = half
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
        let format = volume_format(volume.half, filters);
        let texels = match (volume.half, format) {
            (true, wgpu::TextureFormat::Rgba8Unorm) => narrowed(&volume.texels),
            _ => volume.texels.clone(),
        };
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: volume.width,
                    height: volume.height,
                    depth_or_array_layers: volume.depth,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &texels,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.uploads.textures += 1;
        self.uploads.image_bytes += texels.len() as u64;
        self.volumes
            .insert(place, (Arc::clone(volume), view.clone()));
        view
    }

    /// The scene's sampler, of a comparison or not.
    pub(super) fn sampler(&mut self, device: &wgpu::Device, comparison: bool) -> wgpu::Sampler {
        let uploads = &mut self.uploads;
        let made = self.samplers.entry(comparison).or_insert_with(|| {
            uploads.samplers += 1;
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                address_mode_w: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                compare: comparison.then_some(wgpu::CompareFunction::LessEqual),
                ..Default::default()
            })
        });
        made.clone()
    }
}

/// A digest of what `feeds` state for group `group`: a group of the same digest is bound to the
/// same. A texture counts by the image's place in memory, which a scene keeps every image it
/// bound at.
pub(super) fn digest(feeds: &BTreeMap<(u32, u32), Feed>, group: u32) -> u64 {
    let mut digest = std::hash::DefaultHasher::new();
    for ((_, binding), feed) in feeds.range((group, 0)..=(group, u32::MAX)) {
        binding.hash(&mut digest);
        match feed {
            Feed::Bytes(bytes) => (0u8, bytes).hash(&mut digest),
            Feed::View { bytes, view_proj } => (1u8, bytes, view_proj).hash(&mut digest),
            Feed::Frame(frame) => (3u8, frame).hash(&mut digest),
            Feed::Volume(volume) => (4u8, Arc::as_ptr(volume) as usize).hash(&mut digest),
            // What the scene holds is bound once, by whoever states it.
            Feed::Held(_) => 5u8.hash(&mut digest),
            Feed::Textures(images) => {
                2u8.hash(&mut digest);
                for image in images {
                    (image.as_ref().map_or(0, |i| Arc::as_ptr(i) as usize)).hash(&mut digest);
                }
            }
        }
    }
    digest.finish()
}

impl MeshletScene {
    /// What the scene has made on the device since it was prepared.
    pub fn uploads(&self) -> Uploads {
        self.made.uploads
    }

    /// Bind again each group whose feeds in `surfaces` differ from those it was bound by, as a map
    /// that came in late makes them: no pass is built, nothing bound alike is made again, and the
    /// other groups are left as they are. `None` where `surfaces` are not those the scene draws;
    /// else how many groups were bound again.
    pub fn rebind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surfaces: &[MeshletSurface],
    ) -> Result<Option<u32>, super::MeshletError> {
        let same = |draw: &super::Draw| {
            surfaces.get(draw.at).is_some_and(|surface| {
                let (vertex, fragment) = &draw.built._of;
                Arc::ptr_eq(vertex, &surface.vertex) && Arc::ptr_eq(fragment, &surface.fragment)
            })
        };
        let others = self
            .waiting
            .iter()
            .chain(self.refused.iter().map(|(at, _)| at));
        let forward = self.over.draws();
        if !self.draws.iter().chain(forward).all(same)
            || others.max().is_some_and(|at| *at >= surfaces.len())
        {
            return Ok(None);
        }
        let mut rebound = 0;
        // The forward surfaces' maps too: a lit frame drawn again draws them again.
        let over = self.over.draws_mut();
        for draw in self.draws.iter_mut().chain(over) {
            rebound += rebind_draw(device, queue, draw, &surfaces[draw.at], &mut self.made)?;
        }
        if rebound > 0 {
            self.made.uploads.rebound += rebound;
            // A group bound again holds no view yet, and the targets lack what it binds; a late
            // map can also introduce a material kind the targets did not hold before.
            self.recheck_lighting();
        }
        Ok(Some(rebound))
    }
}

/// Bind again each group of `draw` whose feeds in `surface` differ from those it was bound by;
/// how many were.
fn rebind_draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    draw: &mut super::Draw,
    surface: &MeshletSurface,
    made: &mut Made,
) -> Result<u32, super::MeshletError> {
    let built = Arc::clone(&draw.built);
    let mut rebound = 0;
    for ((group, bound), (was, views)) in draw.groups.iter_mut().zip(&mut draw.bound_by) {
        let now = digest(&surface.feeds, *group);
        if now == *was {
            continue;
        }
        let Some(Some(layout)) = built.layouts.get(*group as usize) else {
            continue;
        };
        let module = match *group % 2 {
            0 => &built.vertex,
            _ => &built.fragment,
        };
        let fresh = bind(device, queue, module, *group, layout, &surface.feeds, made)?;
        *bound = fresh.group;
        *was = now;
        *views = fresh.views;
        rebound += 1;
    }
    if rebound > 0 {
        let views = draw
            .bound_by
            .iter()
            .flat_map(|(_, views)| views.iter().cloned());
        draw.views = views.collect::<Vec<ViewWrite>>();
    }
    Ok(rebound)
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
