//! A texture's pixels copied back from the GPU.

/// The padded byte stride per row for copying an RGBA8 texture of width `w`.
pub fn padded_row_bytes(w: u32) -> u32 {
    (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT
}

/// Allocate a `MAP_READ | COPY_DST` staging buffer large enough for a `w` by `h` RGBA8 texture.
pub fn staging_buffer(device: &wgpu::Device, w: u32, h: u32) -> wgpu::Buffer {
    let row = padded_row_bytes(w);
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("texture readback"),
        size: u64::from(row) * u64::from(h),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Record copying the top-left `w` by `h` texels of an RGBA8 `texture` into `buffer`.
pub fn encode_copy(
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    buffer: &wgpu::Buffer,
    w: u32,
    h: u32,
) {
    let row = padded_row_bytes(w);
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

/// Map and read back one or more already-submitted staging buffers in a single `device.poll(Wait)`.
pub fn map_and_read(
    device: &wgpu::Device,
    buffers: &[(&wgpu::Buffer, u32, u32)],
) -> Result<Vec<image::RgbaImage>, String> {
    let refused = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut receivers = Vec::with_capacity(buffers.len());
    for &(buffer, _, _) in buffers {
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        receivers.push(rx);
    }
    if let Some(error) = pollster::block_on(refused.pop()) {
        return Err(format!("the readback was refused: {error}"));
    }
    let wait = wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    };
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| device.poll(wait)));
    std::panic::set_hook(hook);
    if polled.is_err() {
        return Err("the graphics device was lost during the readback".into());
    }
    let mut out = Vec::with_capacity(buffers.len());
    for ((buffer, w, h), rx) in buffers.iter().copied().zip(receivers) {
        rx.try_recv()
            .map_err(|e| format!("the readback never finished: {e}"))?
            .map_err(|e| format!("the readback failed: {e}"))?;
        let row = padded_row_bytes(w) as usize;
        let tight = (w * 4) as usize;
        let slice = buffer.slice(..);
        let mapped = slice.get_mapped_range();
        let mut pixels = Vec::with_capacity(tight * h as usize);
        if row == tight {
            pixels.extend_from_slice(&mapped[..tight * h as usize]);
        } else {
            for line in mapped.chunks(row).take(h as usize) {
                pixels.extend_from_slice(&line[..tight]);
            }
        }
        drop(mapped);
        buffer.unmap();
        let img = image::RgbaImage::from_raw(w, h, pixels)
            .ok_or_else(|| "the readback was shorter than the frame".to_string())?;
        out.push(img);
    }
    Ok(out)
}

/// The top-left `w` by `h` texels of an RGBA8 `texture` made with `COPY_SRC`, copied back from the GPU.
pub fn rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    w: u32,
    h: u32,
) -> Result<image::RgbaImage, String> {
    // What a lost device refuses of these steps is this readback's error and no panic.
    let refused = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let buffer = staging_buffer(device, w, h);
    let mut encoder = device.create_command_encoder(&Default::default());
    encode_copy(&mut encoder, texture, &buffer, w, h);
    queue.submit(std::iter::once(encoder.finish()));
    if let Some(error) = pollster::block_on(refused.pop()) {
        return Err(format!("the readback was refused: {error}"));
    }
    let mut images = map_and_read(device, &[(&buffer, w, h)])?;
    Ok(images.remove(0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_readback_on_a_lost_device_is_an_error_and_no_panic() {
        const WHAT: &str = "a_readback_on_a_lost_device_is_an_error_and_no_panic";
        let Some((device, queue)) = crate::render::test_device(WHAT) else {
            return;
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let read = || super::rgba(&device, &queue, &texture, 4, 4);
        assert!(read().is_ok(), "on a device that is there");
        // A device destroyed is a device lost, and its first poll is the one that says so.
        device.destroy();
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        assert!(read().is_err());
    }
}
