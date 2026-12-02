//! The store: each mesh's vertex bytes on the device as its file lays them, with its indices, in pages shared by every mesh of one vertex layout.
//!
//! ⚠ No vertex is expanded to floats and no index to a vertex. A pipeline reads a mesh through [`matched`], which gives each input of its vertex program the file's element of that meaning at the file's offset.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use or_io::half::f32_to_half;
use or_world::model::{tens_of, ElementFormat, Mesh, VertexLayout};
use thiserror::Error;

pub mod matched;
pub mod pages;

pub use matched::{converted, inputs_of, matched, signature_inputs, Input, Lack, Lacking, Matched};
pub use pages::{Pages, Place, Sizes};

/// Why a mesh is not put in the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum StoreError {
    #[error("the mesh has no vertex or no index")]
    Empty,
    #[error("the mesh's bytes are no whole vertices of its layout")]
    PartVertex,
    #[error("a vertex of {0} bytes is no multiple of the four the device steps a buffer by")]
    Stride(u32),
    #[error("an element of the layout ends past the vertex")]
    PastTheVertex,
    #[error("the device makes no buffer the mesh fits")]
    NoRoom,
}

/// Where a mesh lies in the store: the pages of its layout, and its place in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// Which of the store's layouts its pages are of.
    pub layout: u32,
    pub place: Place,
}

impl std::ops::Deref for Stored {
    type Target = Place;

    fn deref(&self) -> &Place {
        &self.place
    }
}

/// How much was rewritten as it was uploaded, of one encoding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rewritten {
    /// Elements of a mesh's layout.
    pub elements: u64,
    /// Values, one a vertex of each such element.
    pub values: u64,
}

struct Set {
    layout: Arc<VertexLayout>,
    pages: Pages,
}

/// Every mesh on the device, by vertex layout.
#[derive(Default)]
pub struct Store {
    sets: Vec<Set>,
    by_layout: HashMap<VertexLayout, u32>,
    rewritten: BTreeMap<ElementFormat, Rewritten>,
}

/// `vertices`, laid out as `layout`, with each element the device has no format for rewritten in its own bytes to the format [`converted`] names.
fn as_the_device_reads<'a>(layout: &VertexLayout, vertices: &'a [u8]) -> Cow<'a, [u8]> {
    let rewritten: Vec<_> = (layout.elements.iter())
        .filter(|element| converted(element.format).is_some())
        .collect();
    if rewritten.is_empty() {
        return Cow::Borrowed(vertices);
    }
    let mut bytes = vertices.to_vec();
    for vertex in bytes.chunks_exact_mut(layout.stride as usize) {
        for element in &rewritten {
            let at = element.offset as usize;
            match element.format {
                ElementFormat::S10x3Norm => {
                    let four = &mut vertex[at..at + 4];
                    let numbers = tens_of([four[0], four[1], four[2], four[3]]);
                    for (byte, number) in four.iter_mut().zip(numbers) {
                        *byte = (number * 127.0).round() as i8 as u8;
                    }
                }
                ElementFormat::I16x2 | ElementFormat::I16x4 => {
                    let size = element.format.size() as usize;
                    for two in vertex[at..at + size].as_chunks_mut::<2>().0 {
                        *two = f32_to_half(f32::from(i16::from_le_bytes(*two))).to_le_bytes();
                    }
                }
                _ => {}
            }
        }
    }
    Cow::Owned(bytes)
}

/// Whether the store takes vertices laid out as `layout`, `bytes` of them.
pub fn admits(layout: &VertexLayout, bytes: usize) -> Result<(), StoreError> {
    let stride = layout.stride;
    if stride == 0 || bytes == 0 {
        return Err(StoreError::Empty);
    }
    if !stride.is_multiple_of(wgpu::VERTEX_ALIGNMENT as u32) {
        return Err(StoreError::Stride(stride));
    }
    if !bytes.is_multiple_of(stride as usize) {
        return Err(StoreError::PartVertex);
    }
    let ends = |e: &or_world::model::Element| u64::from(e.offset) + u64::from(e.format.size());
    if layout.elements.iter().any(|e| ends(e) > u64::from(stride)) {
        return Err(StoreError::PastTheVertex);
    }
    Ok(())
}

impl Store {
    /// Put `mesh` on the device as its file lays it.
    pub fn put(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sizes: &Sizes,
        mesh: &Mesh,
    ) -> Result<Stored, StoreError> {
        self.put_bytes(
            device,
            queue,
            sizes,
            &mesh.layout,
            &mesh.vertices,
            &mesh.indices,
        )
    }

    /// Put the vertices `vertices`, laid out as `layout`, and the indices that draw them on the device.
    pub fn put_bytes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sizes: &Sizes,
        layout: &VertexLayout,
        vertices: &[u8],
        indices: &[u32],
    ) -> Result<Stored, StoreError> {
        let stride = layout.stride;
        if indices.is_empty() {
            return Err(StoreError::Empty);
        }
        admits(layout, vertices.len())?;
        let at = match self.by_layout.get(layout) {
            Some(at) => *at,
            None => {
                let at = self.sets.len() as u32;
                self.sets.push(Set {
                    layout: Arc::new(layout.clone()),
                    pages: Pages::new(stride),
                });
                self.by_layout.insert(layout.clone(), at);
                at
            }
        };
        let bytes = as_the_device_reads(layout, vertices);
        let set = &mut self.sets[at as usize];
        let place = (set.pages)
            .put(device, queue, sizes, &bytes, indices)
            .ok_or(StoreError::NoRoom)?;
        for element in &layout.elements {
            if converted(element.format).is_some() {
                let counted = self.rewritten.entry(element.format).or_default();
                counted.elements += 1;
                counted.values += u64::from(place.vertices);
            }
        }
        Ok(Stored { layout: at, place })
    }

    /// Give back the room of a mesh.
    pub fn free(&mut self, stored: Stored) {
        if let Some(set) = self.sets.get_mut(stored.layout as usize) {
            set.pages.free(stored.place);
        }
    }

    /// How the vertices of the mesh at `stored` are laid out: the file's layout, an element [`converted`] names held in that format.
    pub fn layout(&self, stored: &Stored) -> Option<&Arc<VertexLayout>> {
        Some(&self.sets.get(stored.layout as usize)?.layout)
    }

    /// The vertex buffer and the index buffer the mesh at `stored` lies in.
    pub fn buffers(&self, stored: &Stored) -> Option<(&wgpu::Buffer, &wgpu::Buffer)> {
        let set = self.sets.get(stored.layout as usize)?;
        set.pages.buffers(stored.place.page)
    }

    /// The bytes of its pages the mesh at `stored` takes.
    pub fn bytes(&self, stored: &Stored) -> u64 {
        let set = self.sets.get(stored.layout as usize);
        set.map_or(0, |set| set.pages.bytes(&stored.place))
    }

    /// Move the mesh at `stored` into another page of its layout by a copy `encoder` records; where it lies then, or `None` where no other page has room.
    pub fn moved(&mut self, encoder: &mut wgpu::CommandEncoder, stored: Stored) -> Option<Stored> {
        let set = self.sets.get_mut(stored.layout as usize)?;
        let place = set.pages.moved(encoder, stored.place)?;
        Some(Stored { place, ..stored })
    }

    /// The page whose meshes take the fewest bytes, among the layouts that have another to move them to, where the pages together hold more than `most` bytes of device memory: its layout and its place among that layout's.
    pub fn emptiest(&self, most: u64) -> Option<(u32, u32)> {
        if self.held().1 <= most {
            return None;
        }
        let sets = self.sets.iter().enumerate();
        let pages = sets.filter_map(|(at, set)| {
            let (page, used) = set.pages.emptiest()?;
            Some((used, at as u32, page))
        });
        pages.min().map(|(_, layout, page)| (layout, page))
    }

    /// How many pages there are, and the bytes of device memory they hold.
    pub fn held(&self) -> (usize, u64) {
        let held = self.sets.iter().map(|set| set.pages.held());
        held.fold((0, 0), |(pages, bytes), (p, b)| (pages + p, bytes + b))
    }

    /// How many vertex layouts have pages.
    pub fn layouts(&self) -> usize {
        self.sets.len()
    }

    /// What was rewritten as it was uploaded, by the encoding the file states.
    pub fn rewritten(&self) -> &BTreeMap<ElementFormat, Rewritten> {
        &self.rewritten
    }
}

#[cfg(test)]
mod tests;
