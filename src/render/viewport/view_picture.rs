//! The frame the viewport last drew, read back as a picture.

use super::RenderBridge;

impl RenderBridge {
    /// The viewport's last frame as RGBA, red first, as its colour target holds it.
    ///
    /// ⚠ Waits for the device: for a button press, never for every frame.
    pub fn view_picture(&self) -> Result<image::RgbaImage, String> {
        let (width, height) = self.renderer.size();
        if width < 2 || height < 2 {
            return Err(tr!("The viewport has drawn no frame yet").to_string());
        }
        let texture = self.renderer.colour_texture();
        let mut picture =
            crate::render::read_back::rgba(&self.device, &self.queue, texture, width, height)?;
        let blue_first = matches!(
            self.renderer.colour_format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        if blue_first {
            for pixel in picture.pixels_mut() {
                pixel.0.swap(0, 2);
            }
        }
        Ok(picture)
    }
}
