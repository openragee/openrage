//! A frame the game's own programs drew, held to what a person sees of it once egui has laid it on the screen.

use std::sync::Arc;

use glam::Vec3;
use or_renderer::game_shaders::gta5::Shader;
use or_renderer::{FlyCamera, MeshVertex, ShadingMode};
use or_world::model::{rows_at, AssetKey, Instance, Instances, Surface, Texture, TextureAsk};
use or_world::streaming::NodeState;

use super::RenderBridge;
use crate::state::world_session::mesh::{ArrivedLod, ArrivedMesh, Gta5ShadedMesh};
use crate::state::world_session::{ArrivedModel, Selection, WorldFeed};

/// The side of the frame and of the screen it is laid on, in pixels.
const SIDE: u32 = 64;

/// A world of one model placed once, 6 m ahead of a camera at the origin.
struct One {
    selection: Arc<Selection>,
    model: Option<(AssetKey, Option<ArrivedModel>)>,
}

impl WorldFeed for One {
    fn id(&self) -> u64 {
        1
    }
    fn camera(&self) -> FlyCamera {
        FlyCamera {
            position: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            speed: 1.0,
            fov_y: 60f32.to_radians(),
            near: 0.5,
            far: 5000.0,
        }
    }
    fn selection(&self) -> Option<Arc<Selection>> {
        Some(Arc::clone(&self.selection))
    }
    fn take_model(&mut self) -> Option<(AssetKey, Option<ArrivedModel>)> {
        self.model.take()
    }
    fn take_texture(&mut self) -> Option<(TextureAsk, Option<Texture>)> {
        None
    }
    fn tell(&mut self, _: AssetKey, _: NodeState) {}
    fn want_textures(&mut self, _: Vec<(f32, TextureAsk)>) {}
}

/// A wall that fills the view, drawn by the game's `default` effect with no map of its own.
fn wall() -> One {
    let corner = |x: f32, z: f32| MeshVertex::new([x, 0.0, z], [0.0, -1.0, 0.0], [0.0; 2]);
    let corners = [
        corner(-20.0, -20.0),
        corner(20.0, -20.0),
        corner(20.0, 20.0),
        corner(-20.0, 20.0),
    ];
    let shader = Shader {
        effect: or_io::string_hash(b"default"),
        bucket: or_world_gta5::profile::bucket::OPAQUE,
        skinned: false,
        parameters: Vec::new(),
    };
    let model = ArrivedModel {
        lods: vec![ArrivedLod {
            until: 1000.0,
            meshes: vec![ArrivedMesh {
                layout: MeshVertex::layout(),
                vertices: bytemuck::cast_slice(&corners).to_vec(),
                indices: vec![0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2],
                surface: Surface::default(),
                gta5: Some(Gta5ShadedMesh {
                    maps: Vec::new(),
                    shader: Some(Arc::new(shader)),
                }),
            }],
        }],
        ..ArrivedModel::default()
    };
    let mut instances = Instances::of_width(0);
    instances.push(Instance {
        node: (0, 0),
        model: AssetKey(7),
        rows: rows_at(Vec3::new(0.0, 6.0, 0.0)),
        sphere: [0.0, 6.0, 0.0, 30.0],
        fade: 1.0,
        words: &[],
    });
    One {
        selection: Arc::new(Selection {
            instances,
            ..Default::default()
        }),
        model: Some((AssetKey(7), Some(model))),
    }
}

/// The middle pixel of `texture`, a target of [`SIDE`] a side.
fn middle(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> [u8; 3] {
    let read = crate::render::read_back::rgba(device, queue, texture, SIDE, SIDE);
    let pixel = read
        .expect("the target reads back")
        .get_pixel(SIDE / 2, SIDE / 2)
        .0;
    [pixel[0], pixel[1], pixel[2]]
}

/// What a person sees of the bridge's frame: the texture the bridge hands egui, laid over a whole screen of the format the editor's window has, by egui's own renderer.
fn seen(bridge: &RenderBridge) -> [u8; 3] {
    let (device, queue) = (&*bridge.device, &*bridge.queue);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut egui_renderer =
        egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
    let id = egui_renderer.register_native_texture(
        device,
        bridge.colour_texture_view(),
        wgpu::FilterMode::Nearest,
    );
    let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(SIDE as f32));
    let mut mesh = egui::Mesh::with_texture(id);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    mesh.add_rect_with_uv(whole, uv, egui::Color32::WHITE);
    let primitives = [egui::ClippedPrimitive {
        clip_rect: whole,
        primitive: egui::epaint::Primitive::Mesh(mesh),
    }];
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [SIDE, SIDE],
        pixels_per_point: 1.0,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("a screen"),
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    egui_renderer.update_buffers(device, queue, &mut encoder, &primitives, &screen);
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("a screen"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        egui_renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
    }
    queue.submit([encoder.finish()]);
    middle(device, queue, &target)
}

#[test]
#[ignore = "needs a GPU adapter: acquisition can hang, not just fail"]
fn a_shaded_frame_of_the_games_programs_is_seen_as_the_bytes_their_last_program_wrote() {
    const WHAT: &str = "a_shaded_frame_of_the_games_programs_is_seen_as_the_bytes_they_wrote";
    let Some((device, queue)) = crate::render::test_device(WHAT) else {
        return;
    };
    let Ok(pack) = std::env::var("OPENRAGE_GAME_PACK") else {
        or_test_support::skip_install(WHAT, format_args!("OPENRAGE_GAME_PACK names no pack"));
        return;
    };
    let (device, queue) = (Arc::new(device), Arc::new(queue));
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut bridge = RenderBridge::new(Arc::clone(&device), Arc::clone(&queue), format);
    bridge.frame.desired_size = (SIDE, SIDE);
    bridge.renderer.resize(&device, SIDE, SIDE);
    assert!(bridge.set_game_pack_path(std::path::Path::new(&pack)));
    let mut fed = wall();
    let camera = fed.camera().as_orbit();
    // The frame the bridge's renderer draws of the world in `mode`, once every shader it waits for is built.
    let mut drawn = |bridge: &mut RenderBridge, mode: ShadingMode| {
        let started = std::time::Instant::now();
        loop {
            bridge.begin_frame();
            // A frame is offered Shaded anew, as the panel offers it.
            bridge.offer_world_shaded(true);
            bridge.set_world_mode(mode);
            bridge.relay_world_feed();
            bridge.refresh_world_feed(&mut fed);
            assert_eq!(bridge.mode(), mode);
            (bridge.renderer).prepare_world_fed(&device, &queue, &camera, mode);
            let report = bridge.renderer.world_fed_report();
            let waiting = report.map_or(0, |report| report.pipelines.building() + report.waiting);
            if waiting == 0 {
                break;
            }
            assert!(started.elapsed().as_secs() < 120, "the shaders never came");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        bridge.renderer.render(&mut encoder, &queue, &camera, mode);
        queue.submit([encoder.finish()]);
    };
    drawn(&mut bridge, ShadingMode::Shaded);
    let report = bridge.world_shaded_report().expect("a frame of the game's");
    assert_eq!((report.own, report.draws[0]), (1, 1), "the wall is drawn");
    // The game's last program writes what a screen shows, already encoded for it: a wall lit to a middling value, where one decoding more would be seen.
    let wrote = middle(&device, &queue, bridge.renderer.colour_texture());
    assert!(
        wrote.iter().all(|part| (40..=230).contains(part)),
        "the wall is lit to {wrote:?}"
    );
    let shown = seen(&bridge);
    let apart = |a: [u8; 3], b: [u8; 3]| (0..3).map(|at| a[at].abs_diff(b[at])).max();
    // egui dithers what it draws, by a step either way.
    assert!(
        apart(shown, wrote) <= Some(2),
        "a person sees {shown:?} where the game's program wrote {wrote:?}"
    );
}

#[test]
#[ignore = "needs a GPU adapter: acquisition can hang, not just fail"]
fn a_drawable_in_shaded_is_seen_as_the_bytes_the_games_last_program_wrote() {
    use or_renderer::game_shaders::mesh::{Material, Surface as Drawn};
    const WHAT: &str = "a_drawable_in_shaded_is_seen_as_the_bytes_the_games_last_program_wrote";
    let Some((device, queue)) = crate::render::test_device(WHAT) else {
        return;
    };
    let Ok(pack) = std::env::var("OPENRAGE_GAME_PACK") else {
        or_test_support::skip_install(WHAT, format_args!("OPENRAGE_GAME_PACK names no pack"));
        return;
    };
    let (device, queue) = (Arc::new(device), Arc::new(queue));
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut bridge = RenderBridge::new(Arc::clone(&device), Arc::clone(&queue), format);
    bridge.renderer.resize(&device, SIDE, SIDE);
    assert!(bridge.set_game_pack_path(std::path::Path::new(&pack)));
    let pack = bridge.game_scene.pack.clone().expect("the pack is read");
    // A square that fills the view of the camera a viewport begins with, drawn by the game's `default` effect with no map of its own.
    let corners = [[-9.0f32, -9.0], [9.0, -9.0], [9.0, 9.0], [-9.0, 9.0]];
    let square = Drawn {
        positions: corners.iter().map(|c| [c[0], c[1], 0.0]).collect(),
        normals: vec![[0.0, 0.0, 1.0]; 4],
        tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
        uvs: [(0, vec![[0.0, 0.0]; 4])].into(),
        colours: [(0, vec![[1.0; 4]; 4])].into(),
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Drawn::default()
    };
    let material = Material {
        effect: "default".into(),
        ..Material::default()
    };
    (bridge.renderer)
        .prepare_deferred(&device, &queue, &pack, &[(square, material)])
        .expect("the frame of one drawable prepares");
    bridge.frame.mode = ShadingMode::Shaded;
    let camera = or_renderer::OrbitCamera {
        pitch: std::f32::consts::FRAC_PI_2 - 0.3,
        ..or_renderer::OrbitCamera::default()
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    (bridge.renderer).render(&mut encoder, &queue, &camera, ShadingMode::Shaded);
    queue.submit([encoder.finish()]);
    let wrote = middle(&device, &queue, bridge.renderer.colour_texture());
    assert!(
        wrote.iter().all(|part| (40..=230).contains(part)),
        "the square is lit to {wrote:?}"
    );
    let shown = seen(&bridge);
    let apart = (0..3).map(|at| shown[at].abs_diff(wrote[at])).max();
    assert!(
        apart <= Some(2),
        "a person sees {shown:?} where the game's program wrote {wrote:?}"
    );
    // A frame of OpenRage's own shader is handed to egui as it always was.
    assert_ne!(
        bridge.renderer.shown_view(ShadingMode::Material),
        bridge.renderer.shown_view(ShadingMode::Shaded)
    );
    assert_eq!(
        bridge.renderer.shown_view(ShadingMode::Material),
        bridge.renderer.colour_view()
    );
}

#[test]
#[ignore = "needs a GPU adapter: acquisition can hang, not just fail"]
fn a_shaded_world_is_handed_what_casts_into_its_view_from_out_of_sight() {
    const WHAT: &str = "a_shaded_world_is_handed_what_casts_into_its_view_from_out_of_sight";
    let Some((device, queue)) = crate::render::test_device(WHAT) else {
        return;
    };
    let Ok(pack) = std::env::var("OPENRAGE_GAME_PACK") else {
        or_test_support::skip_install(WHAT, format_args!("OPENRAGE_GAME_PACK names no pack"));
        return;
    };
    let (device, queue) = (Arc::new(device), Arc::new(queue));
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut bridge = RenderBridge::new(Arc::clone(&device), Arc::clone(&queue), format);
    bridge.frame.desired_size = (SIDE, SIDE);
    bridge.renderer.resize(&device, SIDE, SIDE);
    assert!(bridge.set_game_pack_path(std::path::Path::new(&pack)));
    // The wall ahead, and the same model 12 m behind the camera, on the sun's side of the first cascade: out of the camera's sight, and across the light from what it sees.
    let mut fed = wall();
    let sun = Vec3::new(0.0, -1.0, 1.0).normalize();
    bridge.renderer.set_game_sun(Some(sun));
    let behind = Vec3::new(0.0, -12.0, 13.0);
    let mut instances = fed.selection.instances.clone();
    instances.push(Instance {
        node: (0, 1),
        model: AssetKey(7),
        rows: rows_at(behind),
        sphere: [behind.x, behind.y, behind.z, 3.0],
        fade: 1.0,
        words: &[],
    });
    fed.selection = Arc::new(Selection {
        instances,
        ..Default::default()
    });
    let mut laid = |bridge: &mut RenderBridge, mode: ShadingMode| {
        bridge.begin_frame();
        bridge.offer_world_shaded(true);
        bridge.set_world_mode(mode);
        bridge.relay_world_feed();
        bridge.refresh_world_feed(&mut fed);
        assert_eq!(bridge.mode(), mode);
        (bridge.renderer.world_instances(), bridge.world_drawn().seen)
    };
    // A frame of a plain mode is handed what the camera sees; a Shaded one what casts into its view as well, and counts as seen what the camera sees.
    assert_eq!(laid(&mut bridge, ShadingMode::Material), (1, 1));
    assert_eq!(laid(&mut bridge, ShadingMode::Shaded), (2, 1));
}
