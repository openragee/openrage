//! The large vertex and index buffers the meshes of one vertex layout share, and where each mesh lies in them.
//!
//! Meshes of one page draw with the same two buffers bound, which is what lets the renderer send
//! runs of them to the device in one call.

use std::ops::Range;

/// The bytes of an index.
const INDEX: u64 = std::mem::size_of::<u32>() as u64;

/// What a caller's budget gives the pages: the bytes of a page's vertex buffer and of its index buffer, and the largest buffer the device makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    pub page: (u64, u64),
    pub most_buffer: u64,
}

/// The free runs of a buffer, counted in what it holds, in order and never touching.
// ponytail: first fit of the fullest page; a page left with holes is emptied by moving its meshes out on the device (`Pages::moved`), never compacted in place.
#[derive(Debug, PartialEq, Eq)]
struct Free {
    runs: Vec<Range<u32>>,
}

impl Free {
    fn new(len: u32) -> Self {
        Self {
            runs: std::iter::once(0..len)
                .filter(|run| !run.is_empty())
                .collect(),
        }
    }

    /// Take `len` from the first run that holds as many; where they start.
    fn take(&mut self, len: u32) -> Option<u32> {
        let at = (self.runs.iter()).position(|run| run.end - run.start >= len)?;
        let start = self.runs[at].start;
        self.runs[at].start += len;
        if self.runs[at].is_empty() {
            self.runs.remove(at);
        }
        Some(start)
    }

    /// Give `run` back, joined to the free runs it touches.
    fn give(&mut self, run: Range<u32>) {
        if run.is_empty() {
            return;
        }
        let at = self.runs.partition_point(|free| free.start < run.start);
        let after_last = at > 0 && self.runs[at - 1].end == run.start;
        let before_next = at < self.runs.len() && self.runs[at].start == run.end;
        match (after_last, before_next) {
            (true, true) => {
                self.runs[at - 1].end = self.runs[at].end;
                self.runs.remove(at);
            }
            (true, false) => self.runs[at - 1].end = run.end,
            (false, true) => self.runs[at].start = run.start,
            (false, false) => self.runs.insert(at, run),
        }
    }

    /// Whether none of its `len` is taken.
    fn is_whole(&self, len: u32) -> bool {
        matches!(self.runs.as_slice(), [run] if *run == (0..len))
    }
}

/// Where a mesh lies: its page, its first vertex and index there, and how many of each it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub page: u32,
    pub base_vertex: u32,
    pub first_index: u32,
    pub vertices: u32,
    pub indices: u32,
}

struct Page {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    free: (Free, Free),
    /// How many vertices and indices it holds, and how many of them its meshes take.
    size: (u32, u32),
    taken: (u32, u32),
}

impl Page {
    fn new(device: &wgpu::Device, size: (u32, u32), vertex: u64) -> Self {
        let buffer = |label, bytes, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes,
                usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        Self {
            vertices: buffer(
                "world-page-vertices",
                u64::from(size.0) * vertex,
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buffer(
                "world-page-indices",
                u64::from(size.1) * INDEX,
                wgpu::BufferUsages::INDEX,
            ),
            free: (Free::new(size.0), Free::new(size.1)),
            size,
            taken: (0, 0),
        }
    }

    /// The bytes its meshes take, a vertex being `vertex` bytes.
    fn used(&self, vertex: u64) -> u64 {
        u64::from(self.taken.0) * vertex + u64::from(self.taken.1) * INDEX
    }

    /// Take room for `need` vertices and indices; where each starts, or `None` and nothing taken.
    fn take(&mut self, need: (u32, u32)) -> Option<(u32, u32)> {
        let vertices = self.free.0.take(need.0)?;
        let Some(indices) = self.free.1.take(need.1) else {
            self.free.0.give(vertices..vertices + need.0);
            return None;
        };
        self.taken = (self.taken.0 + need.0, self.taken.1 + need.1);
        Some((vertices, indices))
    }
}

/// The bytes of a new page's vertex buffer and of its index buffer: the whole of `page` shared as the meshes on the device share `taken`, the vertices' bytes and the indices', each at least an eighth; `page` as it is before any is taken.
// ⚠ Pages of a fixed share run out of one side while the other keeps holes no mesh can use, and those holes are device memory.
fn split(page: (u64, u64), taken: (u64, u64)) -> (u64, u64) {
    let (whole, of) = (page.0 + page.1, taken.0 + taken.1);
    if of == 0 {
        return page;
    }
    let share = (taken.0 as f64 / of as f64).clamp(0.125, 0.875);
    let vertices = (whole as f64 * share) as u64;
    (vertices, whole - vertices)
}

/// How many vertices and indices a new page holds for a mesh of `need`: a page's own count, or the
/// mesh's where it is larger; `None` where the device makes no buffer that large.
fn page_size(page: (u64, u64), most: u64, need: (u32, u32), vertex: u64) -> Option<(u32, u32)> {
    let side = |bytes: u64, unit: u64, need: u32| {
        let count = (bytes / unit).max(u64::from(need));
        // A draw names its first vertex by a signed number.
        (count * unit <= most && count <= i32::MAX as u64).then_some(count as u32)
    };
    Some((side(page.0, vertex, need.0)?, side(page.1, INDEX, need.1)?))
}

/// How many times a whole page is halved to give the first page: each page after it is twice the one before, up to a whole one.
// ⚠ A page is device memory whether a mesh fills it or not, and every vertex layout has pages of its own: a layout of a few small meshes takes one part in 256 of a page and not a whole one. Measured over GTA V's city, whose meshes are of 19 layouts: a first page of a sixteenth held half as much again as one page shared by every mesh had.
const FIRST_PAGE: u32 = 8;

/// The pages meshes of one vertex layout are written to, each let go when the last mesh in it is.
pub struct Pages {
    /// The bytes of a vertex.
    vertex: u64,
    pages: Vec<Option<Page>>,
}

impl Pages {
    /// No page yet, for meshes whose vertices are `vertex` bytes each.
    pub fn new(vertex: u32) -> Self {
        Self {
            vertex: u64::from(vertex.max(1)),
            pages: Vec::new(),
        }
    }

    /// The bytes of a page the mesh at `place` takes.
    pub fn bytes(&self, place: &Place) -> u64 {
        u64::from(place.vertices) * self.vertex + u64::from(place.indices) * INDEX
    }

    /// Write a mesh to the first page with room for it, or to a new one; `None` for a mesh of
    /// nothing, of bytes that are no whole vertices, or larger than the device makes a buffer.
    pub fn put(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sizes: &Sizes,
        vertices: &[u8],
        indices: &[u32],
    ) -> Option<Place> {
        if !(vertices.len() as u64).is_multiple_of(self.vertex) {
            return None;
        }
        let need = (
            u32::try_from(vertices.len() as u64 / self.vertex).ok()?,
            u32::try_from(indices.len()).ok()?,
        );
        if need.0 == 0 || need.1 == 0 {
            return None;
        }
        let vertex = self.vertex;
        let mut found = self.taken(need, None);
        if found.is_none() {
            let taken = (self.pages.iter().flatten()).fold((0, 0), |(v, i), page| {
                let (vertices, indices) = page.taken;
                (
                    v + u64::from(vertices) * vertex,
                    i + u64::from(indices) * INDEX,
                )
            });
            let held = self.pages.iter().flatten().count() as u32;
            let shrunk = FIRST_PAGE.saturating_sub(held);
            let whole = (sizes.page.0 >> shrunk, sizes.page.1 >> shrunk);
            let size = page_size(split(whole, taken), sizes.most_buffer, need, vertex)?;
            let mut page = Page::new(device, size, vertex);
            let (vertex, index) = page.take(need)?;
            let at = match self.pages.iter().position(Option::is_none) {
                Some(at) => at,
                None => {
                    self.pages.push(None);
                    self.pages.len() - 1
                }
            };
            self.pages[at] = Some(page);
            found = Some((at, vertex, index));
        }
        let (at, base_vertex, first_index) = found?;
        let page = self.pages[at].as_ref()?;
        queue.write_buffer(&page.vertices, u64::from(base_vertex) * vertex, vertices);
        queue.write_buffer(
            &page.indices,
            u64::from(first_index) * INDEX,
            bytemuck::cast_slice(indices),
        );
        Some(Place {
            page: at as u32,
            base_vertex,
            first_index,
            vertices: need.0,
            indices: need.1,
        })
    }

    /// Give back the room of a mesh, and let its page go where that was the last in it.
    pub fn free(&mut self, place: Place) {
        let Some(slot) = self.pages.get_mut(place.page as usize) else {
            return;
        };
        let Some(page) = slot else {
            return;
        };
        (page.free.0).give(place.base_vertex..place.base_vertex + place.vertices);
        (page.free.1).give(place.first_index..place.first_index + place.indices);
        let taken = &mut page.taken;
        *taken = (
            taken.0.saturating_sub(place.vertices),
            taken.1.saturating_sub(place.indices),
        );
        if page.free.0.is_whole(page.size.0) && page.free.1.is_whole(page.size.1) {
            *slot = None;
        }
    }

    /// The vertex buffer and the index buffer of the page `page`.
    pub fn buffers(&self, page: u32) -> Option<(&wgpu::Buffer, &wgpu::Buffer)> {
        let page = self.pages.get(page as usize)?.as_ref()?;
        Some((&page.vertices, &page.indices))
    }

    /// Move the mesh at `place` into another page with room by a copy `encoder` records, and give its room back; the new place, or `None` where no other page has room.
    pub fn moved(&mut self, encoder: &mut wgpu::CommandEncoder, place: Place) -> Option<Place> {
        let (from_vertices, from_indices) = {
            let (v, i) = self.buffers(place.page)?;
            (v.clone(), i.clone())
        };
        let need = (place.vertices, place.indices);
        let (at, base_vertex, first_index) = self.taken(need, Some(place.page as usize))?;
        let to = self.pages[at].as_ref()?;
        let vertex = self.vertex;
        let at_vertex = |first: u32| u64::from(first) * vertex;
        let at_index = |first: u32| u64::from(first) * INDEX;
        encoder.copy_buffer_to_buffer(
            &from_vertices,
            at_vertex(place.base_vertex),
            &to.vertices,
            at_vertex(base_vertex),
            at_vertex(need.0),
        );
        encoder.copy_buffer_to_buffer(
            &from_indices,
            at_index(place.first_index),
            &to.indices,
            at_index(first_index),
            at_index(need.1),
        );
        self.free(place);
        Some(Place {
            page: at as u32,
            base_vertex,
            first_index,
            ..place
        })
    }

    /// Room for `need` in the fullest page that has it, other than `not`: the page and where its vertices and indices start.
    fn taken(&mut self, need: (u32, u32), not: Option<usize>) -> Option<(usize, u32, u32)> {
        // The fullest page with room first, so that the emptiest empties as its models leave.
        let mut order: Vec<(u64, usize)> = (self.pages.iter().enumerate())
            .filter(|(at, _)| Some(*at) != not)
            .filter_map(|(at, page)| Some((page.as_ref()?.used(self.vertex), at)))
            .collect();
        order.sort_unstable_by(|a, b| b.cmp(a));
        order.into_iter().find_map(|(_, at)| {
            let (vertex, index) = self.pages[at].as_mut()?.take(need)?;
            Some((at, vertex, index))
        })
    }

    /// The page whose meshes take the fewest bytes, with those bytes; `None` where there is one page or none.
    pub fn emptiest(&self) -> Option<(u32, u64)> {
        let pages = self.pages.iter().enumerate();
        let held =
            pages.filter_map(|(at, page)| Some((at as u32, page.as_ref()?.used(self.vertex))));
        held.clone().nth(1)?;
        held.min_by_key(|(_, used)| *used)
    }

    /// How many pages there are, and the bytes of device memory they hold.
    pub fn held(&self) -> (usize, u64) {
        let pages = self.pages.iter().flatten();
        let bytes = |page: &Page| page.vertices.size() + page.indices.size();
        (pages.clone().count(), pages.map(bytes).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_taken_from_the_first_run_that_holds_it() {
        let mut free = Free::new(100);
        assert_eq!(free.take(30), Some(0));
        assert_eq!(free.take(30), Some(30));
        assert_eq!(free.take(50), None);
        assert_eq!(free.take(40), Some(60));
        assert_eq!(free.take(1), None);
        // A hole given back is the first run again, and takes what fits in it.
        free.give(0..30);
        assert_eq!(free.take(31), None);
        assert_eq!(free.take(10), Some(0));
        assert_eq!(free.take(20), Some(10));
        assert_eq!(Free::new(0).take(1), None);
    }

    #[test]
    fn room_given_back_joins_the_free_room_it_touches() {
        let mut free = Free::new(100);
        let taken: Vec<u32> = (0..5).filter_map(|_| free.take(20)).collect();
        assert_eq!(taken, [0, 20, 40, 60, 80]);
        assert!(!free.is_whole(100));
        free.give(20..40);
        free.give(60..80);
        assert_eq!(free.runs, [20..40, 60..80]);
        // Between two free runs: the three are one.
        free.give(40..60);
        assert_eq!(free.runs, std::iter::once(20..80).collect::<Vec<_>>());
        free.give(80..100);
        assert_eq!(free.runs, std::iter::once(20..100).collect::<Vec<_>>());
        free.give(0..20);
        assert!(free.is_whole(100));
        // Nothing given back changes nothing.
        free.give(50..50);
        assert!(free.is_whole(100));
    }
}
