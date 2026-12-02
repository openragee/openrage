//! One device buffer that many constant buffers lie in, each at an offset the device takes: written on the CPU, then to the device in one go.

/// A uniform buffer of runs, each at a multiple of the device's offset alignment.
pub struct Arena {
    label: &'static str,
    buffer: wgpu::Buffer,
    bytes: Vec<u8>,
    align: usize,
    /// Counted up each time the device buffer is made again, which every group that binds it is then made again for.
    generation: u64,
    /// Whether the bytes changed since they went to the device.
    dirty: bool,
}

fn made(device: &wgpu::Device, label: &'static str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Arena {
    /// An arena of `capacity` bytes, which grows when a frame writes more.
    pub fn new(device: &wgpu::Device, label: &'static str, capacity: u64) -> Self {
        let align = device.limits().min_uniform_buffer_offset_alignment.max(4) as usize;
        Self {
            label,
            buffer: made(device, label, capacity.max(align as u64)),
            bytes: Vec::new(),
            align,
            generation: 0,
            dirty: false,
        }
    }

    /// Forget every run, for a frame that writes them all anew.
    pub fn clear(&mut self) {
        self.bytes.clear();
        self.dirty = true;
    }

    /// Lay `bytes` in as a run of `size` bytes, the rest nought; the offset it lies at.
    pub fn push(&mut self, bytes: &[u8], size: usize) -> u32 {
        let at = self.bytes.len().next_multiple_of(self.align);
        let size = size.max(bytes.len());
        self.bytes.resize(at + size, 0);
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
        self.dirty = true;
        at as u32
    }

    /// The run of `size` bytes at `at`, to write over.
    pub fn run_mut(&mut self, at: u32, size: usize) -> &mut [u8] {
        self.dirty = true;
        let at = at as usize;
        &mut self.bytes[at..at + size]
    }

    /// Make the device buffer hold every run laid in, in a larger one where they outgrew it, so that a group may bind a run before it is sent; whether the buffer was made again.
    pub fn reserve(&mut self, device: &wgpu::Device) -> bool {
        let len = self.bytes.len().next_multiple_of(4) as u64;
        if len <= self.buffer.size() {
            return false;
        }
        let most = device.limits().max_buffer_size;
        self.buffer = made(device, self.label, len.next_power_of_two().min(most));
        self.generation += 1;
        self.dirty = true;
        true
    }

    /// Send the bytes to the device where they changed, in a larger buffer where they outgrew this one; whether the buffer was made again.
    pub fn flush(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> bool {
        if !self.dirty {
            return false;
        }
        self.dirty = false;
        // A write is a whole number of words.
        let len = self.bytes.len().next_multiple_of(4);
        self.bytes.resize(len, 0);
        let grown = self.reserve(device);
        self.dirty = false;
        let fits = len.min(self.buffer.size() as usize);
        if fits > 0 {
            queue.write_buffer(&self.buffer, 0, &self.bytes[..fits]);
        }
        grown
    }

    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The bytes laid in.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}
