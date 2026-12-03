use glam::Mat4;

use super::*;
use crate::game_shaders::deferred::{ldr_target, DepthViews, GBuffer, ReflectionTarget};
use crate::game_shaders::frame::read_back;
use crate::game_shaders::test_pack::{gpu, real_pack};

/// A side that takes the chain of any height the game holds none for, with one target between the quarter and the chain.
const SIZE: u32 = 2048;

#[test]
fn the_chain_is_the_one_the_game_holds_for_a_height_and_ends_at_one_texel() {
    for height in [1080, 900, 720, 128, 2160] {
        let chain = chain(height);
        assert_eq!(chain[0].1, CONVERSION, "the first takes the luminance");
        assert_eq!(chain.last().map(|last| last.0), Some((1, 1)));
        // Each target is the last over the blocks its pass takes the mean of.
        for pair in chain.windows(2) {
            let ((from, _), (to, pass)) = (pair[0], pair[1]);
            let block = match pass {
                MEAN_4X3 => (4, 3),
                MEAN_5X5 => (5, 5),
                MEAN_2X2 => (2, 2),
                MEAN_3X3 => (3, 3),
                other => panic!("pass {other} takes no mean"),
            };
            assert_eq!((to.0 * block.0, to.1 * block.1), from, "at {height}");
        }
    }
    assert_eq!(chain(1080).len(), 5);
    assert_eq!(chain(900).len(), 4);
    assert_eq!(chain(720), chain(64));
}

#[test]
fn a_frame_no_more_than_four_times_the_chain_s_first_target_a_quarter_down_has_none_between() {
    // A quarter of 1600 by 900 is 400 by 225, and a quarter of that is no larger than 100 by 75.
    assert_eq!(between((1600, 900), chain(900)[0].0), []);
    assert_eq!(between((1280, 720), chain(720)[0].0), []);
    // A quarter of 3840 by 2160 is 960 by 540: one target a quarter of that on a side, no smaller than four by three texels for each of the first's.
    let first = chain(2160)[0].0;
    assert_eq!(between((3840, 2160), first), [(first.0 * 4, first.1 * 3)]);
    // Twice that again: two between, the first a quarter of the frame's quarter.
    assert_eq!(
        between((15360, 8640), first),
        [(15360 / 16, 8640 / 16), (first.0 * 4, first.1 * 3)]
    );
    let steps = plan((3840, 2160));
    let passes: Vec<usize> = steps.iter().map(|(pass, ..)| *pass).collect();
    let down = chain(2160).into_iter().map(|(_, pass)| pass);
    let expected: Vec<usize> = [COPY, BRIGHTEST, BRIGHTEST]
        .into_iter()
        .chain(down)
        .collect();
    assert_eq!(passes, expected);
    // Each step reads what the one before wrote.
    for pair in steps.windows(2) {
        assert_eq!(pair[0].2, pair[1].1);
    }
}

#[test]
fn the_registers_hold_the_curve_the_bounds_and_the_steps_as_the_pass_reads_them() {
    let metering = Metering {
        tweak: 0.25,
        least: -1.5,
        most: 3.0,
        ..Metering::default()
    };
    let registers: BTreeMap<_, _> = metering.registers(0.05).into_iter().collect();
    let curve = [
        metering.curve_scale,
        metering.curve_power,
        metering.curve_offset,
        0.25,
    ];
    assert_eq!(registers["ExposureParams0"], curve);
    assert_eq!(registers["ExposureParams1"], [-1.5, 3.0, 0.0, 0.05]);
    assert_eq!(
        registers["ExposureParams2"],
        [0.0, 0.0, 0.05, metering.step_mult]
    );
    let steps = [
        metering.max_step,
        metering.threshold,
        metering.min_step,
        0.0,
    ];
    assert_eq!(registers["ExposureParams3"], steps);
    // A step is told one over the size of what it reads, and of what it writes.
    let sizes: BTreeMap<_, _> = sizes_of((320, 180), (80, 60)).into_iter().collect();
    assert_eq!(sizes["TexelSize"], [1.0 / 320.0, 1.0 / 180.0, 0.0, 0.0]);
    assert_eq!(
        sizes["LuminanceDownsampleOOSrcDstSize"],
        [1.0 / 320.0, 1.0 / 180.0, 1.0 / 80.0, 1.0 / 60.0]
    );
    // What a frame settles at is held between the least and the most.
    assert_eq!(metering.target(1.0e6), -1.5);
    assert_eq!(metering.target(1.0e-30), 3.0);
    let between = metering.target(0.01);
    let stated = metering.curve_scale * 0.01f32.powf(metering.curve_power) + metering.curve_offset;
    assert_eq!(between, stated + 0.25);
}

/// What the meter keeps after each frame of a run: the stops, the stops they head for, and the luminance measured.
struct Run<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    meter: Meter,
    hdr: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    metering: Metering,
}

impl Run<'_> {
    /// Fill the lit frame with `light`.
    fn light(&self, light: [f32; 3]) {
        self.light_halves(light, light);
    }

    /// Fill the upper half of the lit frame with `above` and the lower with `below`.
    fn light_halves(&self, above: [f32; 3], below: [f32; 3]) {
        let texel = |light: [f32; 3]| -> Vec<u8> {
            ([light[0], light[1], light[2], 1.0].into_iter())
                .flat_map(|v| or_io::half::f32_to_half(v).to_le_bytes())
                .collect()
        };
        let half = (SIZE * SIZE / 2) as usize;
        let mut frame = texel(above).repeat(half);
        frame.extend(texel(below).repeat(half));
        self.queue.write_texture(
            self.hdr.as_image_copy(),
            &frame,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 8),
                rows_per_image: Some(SIZE),
            },
            wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Measure the frame at `seconds` of the clock: whether the exposure followed the last frame's, and the texel kept.
    fn frame(&self, seconds: f32) -> (bool, [f32; 4]) {
        let engine = EngineConstants {
            projection: Mat4::IDENTITY,
            ..EngineConstants::default()
        };
        let following = (self.meter).write(self.queue, &engine, &self.metering, seconds);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.meter
            .record(&mut encoder, &self.hdr_view, following, &[]);
        self.queue.submit([encoder.finish()]);
        let kept = read_back(
            self.device,
            self.queue,
            self.meter.kept(),
            EXPOSURE_FORMAT,
            1,
        );
        let halves = kept.bytes.as_chunks::<2>().0.iter();
        let read: Vec<f32> = halves
            .map(|half| or_io::half::half_to_f32(u16::from_le_bytes(*half)))
            .collect();
        (following, [read[0], read[1], read[2], read[3]])
    }
}

#[cfg_attr(
    not(feature = "gpu-tests"),
    ignore = "needs a GPU adapter: acquisition can hang, not just fail"
)]
#[test]
fn a_bright_and_a_dark_frame_settle_at_the_exposures_the_curve_gives_them_and_hold_there() {
    const WHAT: &str = "a_bright_and_a_dark_frame_settle_at_the_exposures_the_curve_gives_them";
    let Some((device, queue)) = gpu(WHAT) else {
        return;
    };
    let Some(pack) = real_pack(WHAT) else {
        return;
    };
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_STENCIL_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let views = DepthViews::of(&depth);
    let gbuffer = GBuffer::new(&device, SIZE, SIZE);
    let reflection = ReflectionTarget::new(&device, 4, 1);
    let hdr = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let hdr_view = hdr.create_view(&Default::default());
    let ldr = ldr_target(&device, wgpu::TextureFormat::Rgba8Unorm, SIZE, SIZE);
    let inputs = Inputs {
        gbuffer: &gbuffer,
        depth: &views,
        hdr: &hdr_view,
        reflection: reflection.view(),
        ldr: &ldr,
    };
    let meter = Meter::new(&device, &queue, &pack, &inputs).expect("the passes build");
    // The targets between the quarter and the chain are there, and the chain is the game's for a height it holds none for.
    assert_eq!(meter.plan().len(), 2 + 1 + chain(SIZE).len());
    let run = Run {
        device: &device,
        queue: &queue,
        meter,
        hdr,
        hdr_view,
        // Wide enough that neither frame is held at a bound.
        metering: Metering {
            least: -6.0,
            most: 6.0,
            ..Metering::default()
        },
    };
    let metering = run.metering;
    let (bright, dark) = ([4.0, 2.0, 1.0], [0.02, 0.01, 0.005]);
    let luminance = |light: [f32; 3]| 0.2125 * light[0] + 0.7154 * light[1] + 0.0721 * light[2];
    let near = |a: f32, b: f32| (a - b).abs() < 4e-3 * (1.0 + b.abs());
    // The first frame is measured anew: its exposure is what the curve gives its luminance.
    run.light(bright);
    let (following, [scale, stops, heading, measured]) = run.frame(10.0);
    assert!(!following, "nothing was measured before it");
    assert!(near(measured, luminance(bright)), "{measured}");
    let settled_bright = metering.target(luminance(bright));
    assert!(
        near(stops, settled_bright),
        "{stops} against {settled_bright}"
    );
    assert!(near(heading, settled_bright) && near(scale, settled_bright.exp2()));
    // The luminance is the whole frame's: one bright above and dark below measures between the two.
    run.light_halves(bright, dark);
    let (_, [.., of_halves]) = run.frame(10.0);
    let mean = (luminance(bright) + luminance(dark)) / 2.0;
    assert!((of_halves - mean).abs() < 0.02 * mean, "{of_halves}");
    run.light(bright);
    let (following, [_, stops, ..]) = run.frame(10.0);
    assert!(!following, "the clock stood still: measured anew");
    // It holds there while the frame stays as bright.
    for frame in 1..4 {
        let (following, [_, held, ..]) = run.frame(10.0 + frame as f32 / 30.0);
        assert!(following);
        assert_eq!(held, stops, "frame {frame}");
    }
    // The frame goes dark: the exposure climbs a share of the way each frame, and settles at the dark frame's.
    run.light(dark);
    let settled_dark = metering.target(luminance(dark));
    assert!(settled_dark > settled_bright + 1.0, "the two differ");
    let step = 1.0 / 30.0;
    let mut last = stops;
    let mut climbed = Vec::new();
    for frame in 4..64 {
        let (_, [_, now, heading, measured]) = run.frame(10.0 + frame as f32 * step);
        assert!(near(measured, luminance(dark)) && near(heading, settled_dark));
        if climbed.is_empty() {
            // One step: the difference times the multiplier, held under one a second, over the frame's time.
            let share = (metering.step_mult * step).min(1.0);
            let a_second = ((settled_dark - last) * share / step).min(metering.max_step);
            let expected = last + a_second * step;
            assert!(near(now, expected), "{now} against {expected}");
            assert!(now < settled_dark - 0.5, "it does not jump there");
        }
        assert!(now >= last, "it never falls back: {now} after {last}");
        climbed.push(now);
        last = now;
    }
    assert!(near(last, settled_dark), "{last} against {settled_dark}");
    let held = &climbed[climbed.len() - 8..];
    assert!(
        held.iter().all(|stops| *stops == last),
        "it holds: {held:?}"
    );
    // A clock that stands still measures anew: the exposure is the frame's own at once.
    run.light(bright);
    let (following, [_, at_once, ..]) = run.frame(10.0 + 63.0 * step);
    assert!(!following);
    assert!(near(at_once, settled_bright), "{at_once}");
}
