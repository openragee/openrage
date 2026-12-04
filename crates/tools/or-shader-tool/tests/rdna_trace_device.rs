//! A program that tests rays against nodes, lowered a lane an invocation, built into a pipeline
//! on the machine's software adapter: where a device's own shader compiler first reads the test
//! of a node and a walk's module, and where a module that meets in a dispatch loop is run. No
//! hardware adapter is asked for.
//!
//! Each test is a process of its own under the runner, which ends it at the tier's limit. The
//! instance asks for no debug layer and no validation layer of the backend.
#![cfg(feature = "device-check")]

use std::borrow::Cow;
use std::time::Instant;

use or_gta6_shaders::dxil::ShaderKind;
use or_gta6_shaders::rdna::{self, Launch, Program};
use or_gta6_shaders::rdna_bind;

/// The software adapter's device and queue, with the adapter's name and what compiles Direct3D
/// 12's shaders; `None`, said in the ledger, where the machine has no software adapter.
fn software(test: &str) -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    if cfg!(windows) {
        descriptor.backends = wgpu::Backends::DX12;
    }
    descriptor.flags = wgpu::InstanceFlags::empty();
    let descriptor = or_renderer::instance::with_dxc(descriptor);
    let compiler = format!("{:?}", descriptor.backend_options.dx12.shader_compiler);
    let instance = wgpu::Instance::new(descriptor);
    let asked = wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::None,
        compatible_surface: None,
        force_fallback_adapter: true,
    };
    let adapter = match pollster::block_on(instance.request_adapter(&asked)) {
        Ok(adapter) if adapter.get_info().device_type == wgpu::DeviceType::Cpu => adapter,
        Ok(adapter) => {
            let info = adapter.get_info();
            or_test_support::skip_device(
                test,
                format_args!("{} is no software adapter", info.name),
            );
            return None;
        }
        Err(why) => {
            or_test_support::skip_device(test, format_args!("no software adapter: {why}"));
            return None;
        }
    };
    let info = adapter.get_info();
    let device = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("rdna-trace"),
        required_limits: adapter.limits(),
        ..Default::default()
    }));
    let (device, queue) = device.expect("the software adapter's device");
    Some((
        device,
        queue,
        format!("{} ({:?}), {compiler}", info.name, info.backend),
    ))
}

/// Builds `module`'s compute pipeline on `device`: the milliseconds it took, or what the device
/// or its compiler said.
fn built(device: &wgpu::Device, module: &naga::Module) -> Result<u128, String> {
    made(device, module).map(|(_, took)| took)
}

/// [`built`], with the pipeline.
fn made(
    device: &wgpu::Device,
    module: &naga::Module,
) -> Result<(wgpu::ComputePipeline, u128), String> {
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let started = Instant::now();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Naga(Cow::Owned(module.clone())),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: None,
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let took = started.elapsed().as_millis();
    let internal = pollster::block_on(internal.pop());
    let validation = pollster::block_on(validation.pop());
    match validation.or(internal) {
        None => Ok((pipeline, took)),
        Some(error) => Err(error.to_string()),
    }
}

/// A compute program of one wave of 64 lanes, a thread a lane.
fn compute(words: &[u32], shared_dwords: u32) -> Program {
    Program {
        kind: ShaderKind::Compute,
        slot: 0,
        words: words.to_vec(),
        wave32: false,
        inputs: Vec::new(),
        vertex_inputs: Vec::new(),
        position_read: 0,
        front_face: false,
        launch: Some(Launch {
            user_registers: 2,
            group_axes: 0,
            group_size: false,
            threads: [8, 8, 1],
            shared_dwords,
        }),
    }
}

/// The made-up compute stage of `blocks` blocks of the binder's test of the software adapter's
/// limit (`picked_blocks` in `rdna_bind::shading`), line for line.
fn picked_blocks(blocks: u32) -> naga::Module {
    let registers = 10;
    let mut text = String::from(
        "@group(0) @binding(0) var<storage, read_write> data: array<u32>;
@compute @workgroup_size(64) fn main(@builtin(local_invocation_id) thread: vec3<u32>) {
",
    );
    for r in 0..registers {
        text += &format!("var r{r} = data[{r}u * 64u + thread.x];\n");
    }
    text += "var next = 0u;\nloop {\nlet at = next;\n";
    for k in 0..blocks {
        text += &format!("if at == {k}u {{\n");
        for s in 0..10 {
            let (d, a, b) = picked_registers(k, s, registers);
            text += &format!(
                "if (r{a} & {}u) != 0u {{ r{d} = r{a} + (r{b} ^ {}u); }}\n",
                1 << s,
                k * 10 + s
            );
        }
        text += &format!(
            "data[{registers}u * 64u + {k}u * 64u + thread.x] = r{};\n",
            k * 11 % registers
        );
        text += &format!(
            "if (r{} & 1u) != 0u {{ next = {}u; }} else {{ next = {}u; }}\n}}\n",
            k * 5 % registers,
            k + 2,
            k + 1
        );
    }
    text += &format!("if at >= {blocks}u {{ break; }}\n}}\n}}\n");
    naga::front::wgsl::parse_str(&text).expect("the WGSL parses")
}

/// The register a block's `s`th update writes, the one it tests and the one it adds.
fn picked_registers(k: u32, s: u32, registers: u32) -> (u32, u32, u32) {
    let d = (k * 10 + s) % registers;
    (
        d,
        (k * 7 + s * 3 + 1) % registers,
        (k * 13 + s * 5 + 2) % registers,
    )
}

/// [`picked_blocks`] run on `data` by the CPU, each of 64 threads in turn.
fn picked_on_the_cpu(blocks: u32, data: &mut [u32]) {
    let registers = 10;
    for thread in 0..64 {
        let mut r: Vec<u32> = (0..registers)
            .map(|v| data[(v * 64 + thread) as usize])
            .collect();
        let mut next = 0;
        while next < blocks {
            let k = next;
            for s in 0..10 {
                let (d, a, b) = picked_registers(k, s, registers);
                if r[a as usize] & (1 << s) != 0 {
                    r[d as usize] = r[a as usize].wrapping_add(r[b as usize] ^ (k * 10 + s));
                }
            }
            data[((registers + k) * 64 + thread) as usize] = r[(k * 11 % registers) as usize];
            next = if r[(k * 5 % registers) as usize] & 1 != 0 {
                k + 2
            } else {
                k + 1
            };
        }
    }
}

/// The blocks of the largest made-up stage under the software adapter's limit.
const UNDER_THE_LIMIT: u32 = 100;

/// Where a child of [`a_compute_stage_under_the_software_adapter_s_limit_runs_there_to_its_answer`]
/// dispatches the stage itself.
const CHILD: &str = "OPENRAGE_RDNA_LIMIT_CHILD";

/// The adapter computes wrongly, hangs, or ends its process on a compute stage past the limit
/// the shader tool's check holds it to, so the stage just under it is run, in a child process,
/// and read back against the CPU's run of it, and the next size is held past it.
#[test]
fn a_compute_stage_under_the_software_adapter_s_limit_runs_there_to_its_answer() {
    let test = "a compute stage under the software adapter's limit";
    let past = rdna_bind::shading::dispatch_past_the_software_adapter;
    assert_eq!(past(&picked_blocks(UNDER_THE_LIMIT)), None);
    assert!(past(&picked_blocks(UNDER_THE_LIMIT * 5 / 4)).is_some());
    if std::env::var_os(CHILD).is_none() {
        let name = "a_compute_stage_under_the_software_adapter_s_limit_runs_there_to_its_answer";
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .env(CHILD, "1")
            .status()
            .expect("the child starts");
        assert!(status.success(), "the child ended with {status}");
        return;
    }
    let Some((device, queue, _)) = software(test) else {
        return;
    };
    let module = picked_blocks(UNDER_THE_LIMIT);
    let (pipeline, _) = made(&device, &module).unwrap();
    let words = 16 * 1024;
    let mut data: Vec<u32> = (0..words)
        .map(|i: u32| i.wrapping_mul(0x9E37_79B9) ^ 7)
        .collect();
    let bytes: Vec<u8> = data.iter().flat_map(|word| word.to_le_bytes()).collect();
    let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
    let buffer = wgpu::util::DeviceExt::create_buffer_init(
        &device,
        &wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &bytes,
            usage,
        },
    );
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bound, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&buffer, 0, &read, 0, bytes.len() as u64);
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the group runs to its end");
    let got: Vec<u32> = (read.slice(..).get_mapped_range().as_chunks::<4>().0.iter())
        .map(|word| u32::from_le_bytes(*word))
        .collect();
    picked_on_the_cpu(UNDER_THE_LIMIT, &mut data);
    let differ = (got.iter().zip(&data))
        .filter(|(got, want)| got != want)
        .count();
    assert_eq!(differ, 0, "{differ} of {words} words differ from the CPU's");
}

fn number(text: &str) -> u32 {
    let parsed = match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse(),
    };
    parsed.unwrap_or_else(|_| panic!("{text} is no number"))
}

/// A loop no exit leaves, held by the binder's watchdog, ends on the software adapter: each
/// invocation turns its cap and finishes with what it holds.
#[test]
fn a_loop_that_never_ends_held_by_the_watchdog_leaves_on_the_software_adapter() {
    let test = "a watched loop that never ends on the software adapter";
    let Some((device, queue, _)) = software(test) else {
        return;
    };
    let mut module = naga::front::wgsl::parse_str(
        "@group(0) @binding(0) var<storage, read_write> out: array<u32, 64>;
@compute @workgroup_size(64) fn main(@builtin(local_invocation_index) at: u32) {
    var n: u32 = 0u;
    loop { if out[63] == 7u { break; } n = n + 1u; }
    out[at] = n;
}",
    )
    .expect("the WGSL parses");
    let cap = 100;
    let watched = rdna_bind::watchdog::watch(&mut module, &[cap], false).expect("watched");
    assert_eq!(watched.loops, 1);
    let (pipeline, _) = made(&device, &module).unwrap();
    let bytes = vec![0u8; 64 * 4];
    let buffer = wgpu::util::DeviceExt::create_buffer_init(
        &device,
        &wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        },
    );
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bound, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&buffer, 0, &read, 0, bytes.len() as u64);
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("the group runs to its end");
    let got: Vec<u32> = (read.slice(..).get_mapped_range().as_chunks::<4>().0.iter())
        .map(|word| u32::from_le_bytes(*word))
        .collect();
    // The last invocation's store of its own turns may land after another's read of word 63,
    // which then is no 7: every invocation turns its cap.
    assert!(got.iter().all(|turns| *turns == cap), "{got:?}");
}
