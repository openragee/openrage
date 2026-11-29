//! What a fed world's plain pass draws beside its meshes: a sky from the horizon to the zenith with a sun disc where nothing else is drawn, and the far lights of its maps as points over the frame.
//!
//! ⚠ Nothing here is drawn until a caller sets a sky or lights, and a frame of the game's own passes draws neither.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::game_shaders::deferred::DEPTH_STENCIL_FORMAT as DEPTH_FORMAT;

/// The sky of the plain pass, its colours stated as the background's are: in the values the target holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlainSky {
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    /// A unit vector towards the sun.
    pub sun: Vec3,
    /// The colour of the sun's disc, added over the sky.
    pub disc: [f32; 3],
    /// The disc's angular radius, in radians.
    pub disc_radius: f32,
}

/// How far up the sky the horizon's colour has given way to the zenith's, for a view that rises `up` (the sine of its elevation).
fn risen(up: f32) -> f32 {
    let low = 1.0 - up.clamp(0.0, 1.0);
    1.0 - low * low
}

/// How far the sun's disc shows with the sun `sun_up` above the horizon (the sine of its elevation): gone a little under it.
fn sun_shows(sun_up: f32) -> f32 {
    (sun_up * 10.0 + 0.5).clamp(0.0, 1.0)
}

/// The exponent of the glow about the disc.
const GLOW_POWER: f32 = 256.0;
/// The share of the disc's colour its glow adds at the disc's rim.
const GLOW: f32 = 0.35;

impl PlainSky {
    /// The colour drawn towards the unit vector `view`, the third axis up: what the shader works out, for a test to hold it to.
    pub fn colour(&self, view: Vec3) -> [f32; 3] {
        let t = risen(view.z);
        let facing = view.dot(self.sun).max(0.0);
        let rim = self.disc_radius.cos();
        let disc = smoothstep(rim - 0.000_5, rim, facing) + GLOW * facing.powf(GLOW_POWER);
        let disc = disc * sun_shows(self.sun.z);
        std::array::from_fn(|c| {
            self.horizon[c] * (1.0 - t) + self.zenith[c] * t + self.disc[c] * disc
        })
    }
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A far light as the plain pass draws it: a round point added over the frame, behind what stands nearer.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct PlainLight {
    pub position: [f32; 3],
    /// The radius of the point where it stands, in metres; it is drawn no smaller than [`LEAST_PIXELS`] and dimmer the smaller that makes it.
    pub radius: f32,
    /// What it adds at its centre, in the values the target holds.
    pub colour: [f32; 3],
    pub pad: f32,
}

/// The least radius a far light is drawn at, in pixels.
pub const LEAST_PIXELS: f32 = 1.5;
/// The most radius a far light is drawn at, in pixels.
pub const MOST_PIXELS: f32 = 12.0;
/// The least share of its colour a far light keeps however far it stands.
pub const LEAST_SHARE: f32 = 0.55;

/// The radius in pixels a light of `radius` metres is drawn at `away` metres from the eye, and the share of its colour it keeps there.
// ⚠ The shader's own arithmetic, kept beside it: `scale` is the projection's second diagonal, one over the tangent of half the field of view.
pub fn light_drawn(radius: f32, away: f32, scale: f32, height: f32) -> (f32, f32) {
    let true_pixels = radius * scale / away.max(1e-3) * height * 0.5;
    let pixels = true_pixels.clamp(LEAST_PIXELS, MOST_PIXELS);
    (pixels, (true_pixels / pixels).clamp(LEAST_SHARE, 1.0))
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyUniform {
    zenith: [f32; 4],
    horizon: [f32; 4],
    /// The way towards the sun, and the cosine of the disc's radius.
    sun: [f32; 4],
    /// The disc's colour, and how far it shows.
    disc: [f32; 4],
    /// The view ray through the middle of the target, and how it changes across and up the target.
    ray: [f32; 4],
    ray_dx: [f32; 4],
    ray_dy: [f32; 4],
}

/// The sky and the far lights on the device.
pub(crate) struct PlainExtras {
    sky_pipeline: wgpu::RenderPipeline,
    sky_buffer: wgpu::Buffer,
    sky_group: wgpu::BindGroup,
    sky: Option<PlainSky>,
    light_pipeline: wgpu::RenderPipeline,
    lights: Option<wgpu::Buffer>,
    light_room: u64,
    light_count: u32,
}

impl PlainExtras {
    pub(crate) fn new(
        device: &wgpu::Device,
        camera: &wgpu::BindGroupLayout,
        colour_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport-plain-sky-shader"),
            source: wgpu::ShaderSource::Wgsl(shader().into()),
        });
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport-plain-sky-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let sky_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport-plain-sky-uniform"),
            size: std::mem::size_of::<SkyUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sky_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport-plain-sky-bg"),
            layout: &sky_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: sky_buffer.as_entire_binding(),
            }],
        });
        // ⚠ The depth is reversed and cleared to nought: the sky is drawn first, tests nothing and writes no depth, and a far light is tested against what the world wrote and writes none.
        let depth = |compare| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(compare),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            })
        };
        let pipeline = |label,
                        layouts: &[Option<&wgpu::BindGroupLayout>],
                        stages: (&str, &str),
                        buffers: &[wgpu::VertexBufferLayout<'_>],
                        topology,
                        compare,
                        blend| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(stages.0),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: depth(compare),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(stages.1),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: colour_format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sky_pipeline = pipeline(
            "viewport-plain-sky-pipeline",
            &[Some(camera), Some(&sky_layout)],
            ("vs_sky", "fs_sky"),
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::CompareFunction::Always,
            None,
        );
        let added = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let light_pipeline = pipeline(
            "viewport-plain-light-pipeline",
            &[Some(camera)],
            ("vs_light", "fs_light"),
            &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<PlainLight>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
            }],
            wgpu::PrimitiveTopology::TriangleStrip,
            wgpu::CompareFunction::GreaterEqual,
            Some(wgpu::BlendState {
                color: added,
                alpha: added,
            }),
        );
        Self {
            sky_pipeline,
            sky_buffer,
            sky_group,
            sky: None,
            light_pipeline,
            lights: None,
            light_room: 0,
            light_count: 0,
        }
    }

    pub(crate) fn set_sky(&mut self, sky: Option<PlainSky>) {
        self.sky = sky;
    }

    pub(crate) fn sky(&self) -> Option<PlainSky> {
        self.sky
    }

    pub(crate) fn light_count(&self) -> u32 {
        self.light_count
    }

    pub(crate) fn set_lights(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lights: &[PlainLight],
    ) {
        self.light_count = lights.len() as u32;
        if lights.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(lights);
        if self.lights.is_none() || self.light_room < bytes.len() as u64 {
            self.light_room = (bytes.len() as u64).next_power_of_two();
            self.lights = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("viewport-plain-lights"),
                size: self.light_room,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.lights {
            queue.write_buffer(buffer, 0, bytes);
        }
    }

    /// Write the sky for a camera at `eye` that draws through `view_proj`.
    // ⚠ The rays are taken from the camera moved to the origin: a world's coordinates run to thousands of metres, and a ray taken as the difference of two such points is of no use.
    pub(crate) fn write(&self, queue: &wgpu::Queue, view_proj: Mat4, eye: Vec3) {
        let Some(sky) = self.sky else {
            return;
        };
        let centred = (view_proj * Mat4::from_translation(eye)).inverse();
        let at = |x: f32, y: f32| centred.project_point3(Vec3::new(x, y, 1e-3));
        let ray = at(0.0, 0.0);
        let (dx, dy) = (at(1.0, 0.0) - ray, at(0.0, 1.0) - ray);
        let wide = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
        let uniform = SkyUniform {
            zenith: wide(Vec3::from(sky.zenith), 0.0),
            horizon: wide(Vec3::from(sky.horizon), 0.0),
            sun: wide(sky.sun, sky.disc_radius.cos()),
            disc: wide(Vec3::from(sky.disc), sun_shows(sky.sun.z)),
            ray: wide(ray, 0.0),
            ray_dx: wide(dx, 0.0),
            ray_dy: wide(dy, 0.0),
        };
        queue.write_buffer(&self.sky_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    /// Draw the sky over the whole target, where one is set: before anything else of the pass.
    pub(crate) fn draw_sky(&self, pass: &mut wgpu::RenderPass<'_>, camera: &wgpu::BindGroup) {
        if self.sky.is_none() {
            return;
        }
        pass.set_pipeline(&self.sky_pipeline);
        pass.set_bind_group(0, camera, &[]);
        pass.set_bind_group(1, &self.sky_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draw the far lights, where any are set: after what writes depth.
    pub(crate) fn draw_lights(&self, pass: &mut wgpu::RenderPass<'_>, camera: &wgpu::BindGroup) {
        let (Some(buffer), true) = (&self.lights, self.light_count > 0) else {
            return;
        };
        pass.set_pipeline(&self.light_pipeline);
        pass.set_bind_group(0, camera, &[]);
        let bytes = u64::from(self.light_count) * std::mem::size_of::<PlainLight>() as u64;
        pass.set_vertex_buffer(0, buffer.slice(..bytes));
        pass.draw(0..4, 0..self.light_count);
    }
}

/// The program, with the glow about the disc and the bounds of a far light's size and share written in from the constants above.
fn shader() -> String {
    SHADER
        .replace("GLOW_POWER", &format!("{GLOW_POWER:?}"))
        .replace("GLOW", &format!("{GLOW:?}"))
        .replace("LEAST_PIXELS", &format!("{LEAST_PIXELS:?}"))
        .replace("MOST_PIXELS", &format!("{MOST_PIXELS:?}"))
        .replace("LEAST_SHARE", &format!("{LEAST_SHARE:?}"))
}

const SHADER: &str = r#"
// ⚠ Every field of the viewport's camera uniform, in its order: a uniform is read by byte offset.
struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    camera_pos_ws: vec4<f32>,
    camera_misc: vec4<f32>,
    key_light: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;

struct Sky {
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    sun: vec4<f32>,
    disc: vec4<f32>,
    ray: vec4<f32>,
    ray_dx: vec4<f32>,
    ray_dy: vec4<f32>,
};
@group(1) @binding(0) var<uniform> sky: Sky;

struct SkyOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ray: vec3<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyOut {
    // One triangle that covers the target, at the far end of the reversed depth.
    let ndc = vec2<f32>(f32((index << 1u) & 2u) * 2.0 - 1.0, f32(index & 2u) * 2.0 - 1.0);
    var out: SkyOut;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.ray = sky.ray.xyz + ndc.x * sky.ray_dx.xyz + ndc.y * sky.ray_dy.xyz;
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let view = normalize(in.ray);
    let low = 1.0 - clamp(view.z, 0.0, 1.0);
    let risen = 1.0 - low * low;
    let facing = max(dot(view, sky.sun.xyz), 0.0);
    let disc = (smoothstep(sky.sun.w - 0.0005, sky.sun.w, facing) + GLOW * pow(facing, GLOW_POWER)) * sky.disc.w;
    return vec4<f32>(mix(sky.horizon.rgb, sky.zenith.rgb, risen) + sky.disc.rgb * disc, 1.0);
}

struct LightOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) across: vec2<f32>,
    @location(1) colour: vec3<f32>,
};

@vertex
fn vs_light(@builtin(vertex_index) index: u32, @location(0) at: vec4<f32>, @location(1) colour: vec4<f32>) -> LightOut {
    let corner = vec2<f32>(f32(index & 1u) * 2.0 - 1.0, f32((index >> 1u) & 1u) * 2.0 - 1.0);
    let centre = camera.view_proj * vec4<f32>(at.xyz, 1.0);
    // One over the tangent of half the field of view: the length of the projection's second row.
    let scale = length(vec3<f32>(camera.view_proj[0][1], camera.view_proj[1][1], camera.view_proj[2][1]));
    let height = camera.camera_misc.w;
    let true_pixels = at.w * scale / max(centre.w, 1e-3) * height * 0.5;
    let pixels = clamp(true_pixels, LEAST_PIXELS, MOST_PIXELS);
    let share = clamp(true_pixels / pixels, LEAST_SHARE, 1.0);
    let ndc = centre.xy / centre.w + corner * pixels * 2.0 / camera.camera_misc.zw;
    var out: LightOut;
    // Behind the eye it is put outside the target.
    out.clip_pos = select(vec4<f32>(2.0, 2.0, 2.0, 1.0), vec4<f32>(ndc, centre.z / centre.w, 1.0), centre.w > 1e-3);
    out.across = corner;
    out.colour = colour.rgb * share;
    return out;
}

@fragment
fn fs_light(in: LightOut) -> @location(0) vec4<f32> {
    let soft = 1.0 - smoothstep(0.15, 1.0, length(in.across));
    return vec4<f32>(in.colour * soft, 0.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn sky() -> PlainSky {
        PlainSky {
            zenith: [0.1, 0.2, 0.6],
            horizon: [0.6, 0.7, 0.8],
            sun: Vec3::new(0.0, -0.6, 0.8),
            disc: [1.0, 0.9, 0.7],
            disc_radius: 0.02,
        }
    }

    #[test]
    fn the_sky_runs_from_its_horizons_colour_to_its_zeniths_and_the_disc_stands_where_the_sun_does()
    {
        let sky = sky();
        let away = Vec3::new(0.0, 1.0, 0.0);
        assert_eq!(sky.colour(Vec3::Z), sky.zenith);
        assert_eq!(sky.colour(away), sky.horizon);
        // Under the horizon the sky is the horizon's still.
        assert_eq!(sky.colour(Vec3::new(0.0, 0.6, -0.8)), sky.horizon);
        let half = sky.colour(Vec3::new(0.0, 0.8, 0.6));
        for c in 0..3 {
            assert!(half[c] < sky.horizon[c] && half[c] > sky.zenith[c]);
        }
        let at_sun = sky.colour(sky.sun);
        let beside = sky.colour(Vec3::new(0.6, 0.0, 0.8));
        assert!(at_sun[0] > beside[0] + 0.9, "{at_sun:?} {beside:?}");
        // A sun under the horizon shows no disc, though the view is turned to it.
        let set = PlainSky {
            sun: Vec3::new(0.0, -0.8, -0.6),
            ..sky
        };
        assert_eq!(set.colour(set.sun), set.horizon);
    }

    #[test]
    fn a_far_light_is_drawn_no_smaller_than_the_least_and_dimmer_the_farther() {
        let (scale, height) = (1.0 / (0.5f32).tan(), 900.0);
        let near = light_drawn(1.0, 20.0, scale, height);
        let far = light_drawn(1.0, 700.0, scale, height);
        let farthest = light_drawn(1.0, 20_000.0, scale, height);
        assert!(near.0 > LEAST_PIXELS && near.0 <= MOST_PIXELS && near.1 == 1.0);
        assert_eq!(far.0, LEAST_PIXELS);
        assert!(far.1 < near.1 && far.1 > LEAST_SHARE);
        assert_eq!(farthest, (LEAST_PIXELS, LEAST_SHARE));
    }
}
