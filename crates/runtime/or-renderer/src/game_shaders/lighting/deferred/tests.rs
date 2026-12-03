use glam::{Mat4, Vec3};

use super::*;
use crate::game_shaders::lighting::Lighting;
use crate::game_shaders::pack::GamePack;
use crate::game_shaders::synthetic::quad;
use crate::game_shaders::test_pack::{gpu, real_pack};
use crate::game_shaders::tone::{Tone, ToneSettings};

/// The projection the viewport draws with: a nearer surface has the greater depth.
fn reversed(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    Mat4::from_cols(
        glam::Vec4::new(f / aspect, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, f, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, near / (far - near), -1.0),
        glam::Vec4::new(0.0, 0.0, near * far / (far - near), 0.0),
    )
}

fn engine() -> EngineConstants {
    EngineConstants {
        view: Mat4::look_at_rh(Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, -5.0, 2.0), Vec3::Z),
        projection: reversed(60f32.to_radians(), 16.0 / 9.0, 0.5, 400.0),
        ..EngineConstants::default()
    }
}

fn screen() -> Screen {
    Screen {
        width: 1280,
        height: 720,
        near: 0.5,
        far: 400.0,
        reflection_levels: 8,
    }
}

#[test]
fn a_depth_the_viewport_writes_is_turned_back_into_the_distance_the_shader_reads_it_by() {
    let engine = engine();
    let values = lighting_values(&engine, &screen());
    let projection = &values["deferredProjectionParams"];
    assert!((projection[0] - 16.0 / 9.0 * (30f32.to_radians()).tan()).abs() < 1e-5);
    assert!((projection[1] - 30f32.to_radians().tan()).abs() < 1e-5);
    for distance in [0.6, 3.0, 40.0, 399.0] {
        let clip = engine.projection * glam::Vec4::new(0.0, 0.0, -distance, 1.0);
        let raw = clip.z / clip.w;
        // The shader takes the depth the other way about before it reads it
        let read = 1.0 - raw;
        let linear = projection[2] / (read + projection[3]);
        assert!(
            (linear - distance).abs() < distance * 1e-3,
            "{distance}: {linear}"
        );
    }
}

const SIZE: u32 = 32;

fn target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// What a frame came to: the light summed at the middle of the frame.
#[derive(Debug)]
struct Lit {
    light: [f32; 3],
}

/// The background the frame is cleared to, as the display holds it.
const BACKGROUND: [u8; 4] = [26, 51, 77, 255];

/// A quad of the game's default effect facing up, seen from above, lit by `light` under a sky of the one colour `sky`.
fn lit_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &GamePack,
    light: Lighting,
    sky: f32,
) -> Result<Lit, String> {
    lit_frame_of("default", device, queue, pack, light, sky)
}

/// [`lit_frame`] for a quad of `effect`.
fn lit_frame_of(
    effect: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &GamePack,
    light: Lighting,
    sky: f32,
) -> Result<Lit, String> {
    let eye = Vec3::new(0.0, 0.0, 5.0);
    lit_frame_in(effect, eye, &[], &[], &[], device, queue, pack, light, sky)
}

/// [`lit_frame_of`] seen from `eye`, and lit by `lights` as well.
#[allow(clippy::too_many_arguments)]
fn lit_frame_in(
    effect: &str,
    eye: Vec3,
    lights: &[PointLight],
    spots: &[SpotLight],
    fog: &[FogVolume],
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pack: &GamePack,
    light: Lighting,
    sky: f32,
) -> Result<Lit, String> {
    let engine = EngineConstants {
        view: Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y),
        projection: reversed(60f32.to_radians(), 1.0, 0.1, 50.0),
        lighting: Some(light.clone()),
        ..EngineConstants::default()
    };
    let screen = Screen {
        width: SIZE,
        height: SIZE,
        near: 0.1,
        far: 50.0,
        reflection_levels: 1,
    };
    let display = wgpu::TextureFormat::Rgba8Unorm;
    let colour = target(
        device,
        display,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let depth = target(
        device,
        DEPTH_STENCIL_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let hdr = target(
        device,
        HDR_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    );
    let reflection = ReflectionTarget::new(device, 4, 1);
    reflection.write(
        queue,
        &crate::game_shaders::sky::ReflectionMap {
            width: 4,
            height: 2,
            levels: vec![vec![[sky, sky, sky, 1.0]; 8]],
        },
    );
    let gbuffer = GBuffer::new(device, SIZE, SIZE);
    let views = DepthViews::of(&depth);
    let depth_view = depth.create_view(&Default::default());
    let hdr_view = hdr.create_view(&Default::default());
    let ldr_view = ldr_target(device, display, SIZE, SIZE);
    let white = crate::game_shaders::mesh::Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
        srgb: false,
    };
    let surfaces = [(
        quad(0.0),
        Material {
            effect: effect.into(),
            vectors: vec![
                (
                    "specularIntensityMult".to_string(),
                    vec![[1.0, 0.0, 0.0, 0.0]],
                ),
                (
                    "specularFalloffMult".to_string(),
                    vec![[100.0, 0.0, 0.0, 0.0]],
                ),
                ("reflectivePower".to_string(), vec![[1.0, 0.0, 0.0, 0.0]]),
            ],
            textures: [("DiffuseSampler".to_string(), white)].into(),
            ..Material::default()
        },
    )];

    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let passes = FramePasses::new(
        device,
        queue,
        pack,
        HDR_FORMAT,
        display,
        &Inputs {
            gbuffer: &gbuffer,
            depth: &views,
            hdr: &hdr_view,
            reflection: reflection.view(),
            ldr: &ldr_view,
        },
    )
    .map_err(|e| e.to_string())?;
    let scene = DeferredScene::prepare(
        device,
        queue,
        pack,
        &mut Default::default(),
        HDR_FORMAT,
        &surfaces,
    );
    assert_eq!(scene.report().0, 1, "{:?}", scene.report().1);
    let tone = Tone::new(&ToneSettings::default(), None, &light);
    scene.update(queue, &engine);
    passes.write(queue, &engine, &screen, &tone, (0.0, false));
    passes.write_point_lights(queue, &engine, &screen, lights);
    passes.write_spot_lights(queue, &engine, &screen, spots);
    let sky_of_fog = FogSky {
        sun: Vec3::ZERO,
        sun_height: 0.0,
        day_fog: 1.0,
        ground: Vec3::ONE,
    };
    passes.write_fog(queue, &engine, &screen, &sky_of_fog, fog);
    let colour_view = colour.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gbuffer"),
            color_attachments: &gbuffer.attachments(),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: Some(stencil_clear()),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        scene.record_gbuffer(&mut pass);
    }
    let read_only = || {
        Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth_view,
            depth_ops: None,
            stencil_ops: None,
        })
    };
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lighting"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: read_only(),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        passes.record_lighting(&mut pass, &engine);
    }
    if !fog.is_empty() {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fog"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: read_only(),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        passes.record_fog(&mut pass);
    }
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(BACKGROUND[0]) / 255.0,
                        g: f64::from(BACKGROUND[1]) / 255.0,
                        b: f64::from(BACKGROUND[2]) / 255.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: read_only(),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        passes.record_resolve(&mut pass, false);
    }
    queue.submit([encoder.finish()]);
    let error = pollster::block_on(validation.pop()).or(pollster::block_on(internal.pop()));
    if let Some(error) = error {
        return Err(error.to_string().replace('\n', " | "));
    }
    let frame = |texture: &wgpu::Texture, format| {
        crate::game_shaders::frame::read_back(device, queue, texture, format, SIZE)
    };
    let summed = frame(&hdr, HDR_FORMAT);
    let middle = (SIZE / 2 * SIZE + SIZE / 2) as usize;
    let half = |i: usize| {
        or_io::half::half_to_f32(u16::from_le_bytes([
            summed.bytes[middle * 8 + i * 2],
            summed.bytes[middle * 8 + i * 2 + 1],
        ]))
    };
    Ok(Lit {
        light: [half(0), half(1), half(2)],
    })
}

/// A moment whose only light is a sun of `colour` travelling `towards`.
fn sunlit(towards: Vec3, colour: f32) -> Lighting {
    Lighting {
        directional_light: towards.extend(1.0),
        directional_colour: glam::Vec4::new(colour, colour, colour, 0.0),
        ..Lighting::default()
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_white_surface_is_lit_by_the_games_pass_as_the_sun_colour_times_the_cosine_of_its_angle() {
    let test = "a_white_surface_is_lit_by_the_games_pass";
    let Some((device, queue)) = gpu(test) else {
        return;
    };
    let Some(pack) = real_pack(test) else {
        return;
    };
    let lit = |towards: Vec3, colour: f32| {
        lit_frame(&device, &queue, &pack, sunlit(towards, colour), 0.0)
            .expect("the frame is lit")
            .light[0]
    };
    // A fifth of the sun straight on, a fifth of it at 45 degrees, and none from behind
    assert!((lit(-Vec3::Z, 0.2) - 0.2).abs() < 0.01);
    assert!((lit(Vec3::new(1.0, 0.0, -1.0).normalize(), 0.2) - 0.141).abs() < 0.01);
    assert_eq!(lit(Vec3::Z, 0.2), 0.0);
}

#[test]
fn every_value_the_frame_writes_fits_the_variable_it_names_in_the_pack() {
    let Some(pack) = real_pack("every_value_the_frame_writes_fits") else {
        return;
    };
    // A value longer than the variable is not written at all, and the variable keeps what the effect declares
    let mut values = engine().values();
    values.extend(lighting_values(&engine(), &screen()));
    let mut too_long = Vec::new();
    for buffer in pack.manifest().constant_buffers.values() {
        for variable in &buffer.variables {
            let Some(numbers) = values.get(variable.name.as_str()) else {
                continue;
            };
            let room = (variable.size / 4) as usize;
            if numbers.len() > room {
                too_long.push(format!(
                    "{} gives {} for {room}",
                    variable.name,
                    numbers.len()
                ));
            }
        }
    }
    too_long.sort();
    too_long.dedup();
    assert!(too_long.is_empty(), "{too_long:?}");
}
