//! What every wgpu instance OpenRage opens is given: Vulkan, Direct3D 12 or Metal, never OpenGL, and
//! DXC as Direct3D 12's shader compiler where a `dxcompiler.dll` is found.

use std::path::{Path, PathBuf};

/// The backends OpenRage draws through. OpenGL is not one: it indexes no table of textures at a
/// computed place and updates no texture in a step, which a game's shading passes do.
pub const BACKENDS: wgpu::Backends = wgpu::Backends::PRIMARY;

/// What a person is told where a machine or `WGPU_BACKEND` offers none of [`BACKENDS`].
pub const UNSUPPORTED: &str =
    "OpenRage draws through Vulkan, Direct3D 12 or Metal; OpenGL is not supported";

/// [`BACKENDS`], or those of them `WGPU_BACKEND` names.
///
/// # Errors
/// [`crate::RenderError::UnsupportedBackend`] with [`UNSUPPORTED`], where the variable names none of them.
pub fn backends_from_env() -> Result<wgpu::Backends, crate::RenderError> {
    supported(wgpu::Backends::from_env())
}

fn supported(named: Option<wgpu::Backends>) -> Result<wgpu::Backends, crate::RenderError> {
    match named {
        None => Ok(BACKENDS),
        Some(named) if named.intersects(BACKENDS) => Ok(named & BACKENDS),
        Some(_) => Err(crate::RenderError::UnsupportedBackend(UNSUPPORTED)),
    }
}

const DXC: &str = "dxcompiler.dll";
/// What a compiler older than 1.8.2502 signs its output with, loaded by name: without it
/// Direct3D 12 opens no device on that compiler.
const DXIL: &str = "dxil.dll";

/// The newest `dxcompiler.dll` a Windows SDK under `program_files` holds for this machine's
/// kind, with the `dxil.dll` an SDK's compiler needs beside it.
fn sdk_dxc(program_files: &Path) -> Option<PathBuf> {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    };
    let version = |dir: &PathBuf| -> Vec<u32> {
        let name = dir.file_name().map(|name| name.to_string_lossy());
        (name.iter().flat_map(|name| name.split('.')))
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    let bin = program_files.join("Windows Kits").join("10").join("bin");
    let mut versions: Vec<PathBuf> = (std::fs::read_dir(bin).ok()?)
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|dir| {
            [DXC, DXIL]
                .iter()
                .all(|file| dir.join(arch).join(file).is_file())
        })
        .collect();
    versions.sort_by_key(version);
    Some(versions.pop()?.join(arch).join(DXC))
}

/// The `dxcompiler.dll` Direct3D 12 compiles with: the one beside the program, else the first on
/// `PATH`, else the newest Windows SDK's.
pub fn find_dxc() -> Option<PathBuf> {
    let beside = (std::env::current_exe().ok())
        .and_then(|program| Some(program.parent()?.join(DXC)))
        .filter(|file| file.is_file());
    let on_path = || {
        let path = std::env::var_os("PATH")?;
        let found = std::env::split_paths(&path)
            .map(|dir| dir.join(DXC))
            .find(|file| file.is_file());
        found
    };
    let in_sdk = || {
        ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .find_map(|root| sdk_dxc(Path::new(&root)))
    };
    beside.or_else(on_path).or_else(in_sdk)
}

/// Preloads `dxil.dll` beside `dxc` on Windows so `dxcompiler.dll` resolves it by name without
/// mutating the process `PATH` environment variable after worker threads have started.
#[cfg(windows)]
fn expose_dxil(dxc: &Path) {
    use std::os::windows::ffi::OsStrExt;
    let Some(dxil) = dxc
        .parent()
        .map(|dir| dir.join(DXIL))
        .filter(|f| f.is_file())
    else {
        return;
    };
    let wide: Vec<u16> = dxil.as_os_str().encode_wide().chain(Some(0)).collect();
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut std::ffi::c_void;
    }
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path; `LoadLibraryW` is thread-safe.
    unsafe {
        LoadLibraryW(wide.as_ptr());
    }
}

#[cfg(not(windows))]
fn expose_dxil(_dxc: &Path) {}

/// The compiler Direct3D 12 is given: the one `WGPU_DX12_COMPILER` names, else DXC where
/// [`find_dxc`] finds it, else FXC, which refuses shaders that are valid (a gradient inside a
/// loop, a barrier in a branch) and has no 64-bit integers.
pub fn dx12_compiler() -> wgpu::Dx12Compiler {
    if !cfg!(windows) {
        return wgpu::Dx12Compiler::default();
    }
    if let Some(named) = wgpu::Dx12Compiler::from_env() {
        return named;
    }
    match find_dxc() {
        Some(file) => {
            expose_dxil(&file);
            tracing::info!("Direct3D 12 compiles shaders with DXC: {}", file.display());
            wgpu::Dx12Compiler::DynamicDxc {
                dxc_path: file.to_string_lossy().into_owned(),
            }
        }
        None => {
            tracing::warn!(
                "Direct3D 12 compiles shaders with FXC, which refuses some of a game's own: no \
                 {DXC} beside the program, on PATH or in a Windows SDK. Put {DXC} and dxil.dll \
                 beside the program, or set WGPU_BACKEND=vulkan"
            );
            wgpu::Dx12Compiler::Fxc
        }
    }
}

/// `flags` as an instance takes them: without `DEBUG` where the software adapter is asked for.
// ⚠ `DEBUG`, which a build with debug assertions sets, has Direct3D 12's compiler leave a shader
// unoptimised, and the software adapter then takes about four times as long for twice the code:
// a skinned stage it runs in 10 to 20 s optimised did not finish in 150 s. Validation stays.
fn flags_for(flags: wgpu::InstanceFlags, software: bool) -> wgpu::InstanceFlags {
    match software {
        true => flags.difference(wgpu::InstanceFlags::DEBUG),
        false => flags,
    }
}

/// Whether a device of `backend` compiles with FXC for want of a compiler: none was `named` by
/// `WGPU_DX12_COMPILER` and no `dxcompiler.dll` was `found`.
fn lacks_dxc(backend: wgpu::Backend, named: bool, found: bool) -> bool {
    backend == wgpu::Backend::Dx12 && !named && !found
}

/// Whether a device of `backend` compiles with FXC because [`find_dxc`] found no DXC, which the
/// app tells a person when it starts: [`dx12_compiler`] only logs it.
pub fn fell_back_to_fxc(backend: wgpu::Backend) -> bool {
    let named = wgpu::Dx12Compiler::from_env().is_some();
    lacks_dxc(backend, named, find_dxc().is_some())
}

/// `descriptor` with [`dx12_compiler`] as Direct3D 12's compiler, and optimised shaders where
/// [`SOFTWARE_ADAPTER`] is set.
pub fn with_dxc(mut descriptor: wgpu::InstanceDescriptor) -> wgpu::InstanceDescriptor {
    descriptor.backend_options.dx12.shader_compiler = dx12_compiler();
    descriptor.flags = flags_for(descriptor.flags, software_asked());
    descriptor
}

/// Whether `adapter` updates a texture of 64-bit texels in a step. Direct3D 12 offers
/// `TEXTURE_INT64_ATOMIC` and then refuses the layout of such a texture, so the feature alone
/// does not say.
pub fn updates_64_bit_textures(adapter: &wgpu::Adapter) -> bool {
    adapter
        .features()
        .contains(wgpu::Features::TEXTURE_INT64_ATOMIC)
        && (adapter
            .get_texture_format_features(wgpu::TextureFormat::R64Uint)
            .flags)
            .contains(wgpu::TextureFormatFeatureFlags::STORAGE_ATOMIC)
}

/// AMD's number as the vendor of an adapter.
pub(crate) const AMD: u32 = 0x1002;

/// A made-up adapter: `vendor`'s card `device` under `backend`.
#[cfg(test)]
pub(crate) fn made_up(vendor: u32, device: u32, backend: wgpu::Backend) -> wgpu::AdapterInfo {
    wgpu::AdapterInfo {
        name: "a made-up card".into(),
        vendor,
        device,
        device_type: wgpu::DeviceType::IntegratedGpu,
        device_pci_bus_id: String::new(),
        driver: String::new(),
        driver_info: String::new(),
        backend,
        subgroup_min_size: 4,
        subgroup_max_size: 64,
        transient_saves_memory: false,
    }
}

/// Whether `info` is an AMD adapter under Direct3D 12, whose driver ends the process while it
/// builds some passes ([`refused_by_driver`]).
pub fn amd_under_dx12(info: &wgpu::AdapterInfo) -> bool {
    info.backend == wgpu::Backend::Dx12 && info.vendor == AMD
}

/// The loops `block` nests one in another at its deepest: nought where it holds none. A call
/// counts as the loops of the function it calls, which a compiler puts in its place: `called`
/// holds that of each function, by its place in the module.
// It recurses once a nested block: a pass is built on a thread with the stack a lowered program takes.
fn loop_depth(block: &naga::Block, called: &[usize]) -> usize {
    let of = |statement: &naga::Statement| match statement {
        naga::Statement::Loop {
            body, continuing, ..
        } => 1 + loop_depth(body, called).max(loop_depth(continuing, called)),
        naga::Statement::Block(inner) => loop_depth(inner, called),
        naga::Statement::If { accept, reject, .. } => {
            loop_depth(accept, called).max(loop_depth(reject, called))
        }
        naga::Statement::Switch { cases, .. } => {
            let depths = cases.iter().map(|case| loop_depth(&case.body, called));
            depths.max().unwrap_or(0)
        }
        naga::Statement::Call { function, .. } => {
            called.get(function.index()).copied().unwrap_or(0)
        }
        _ => 0,
    };
    block.iter().map(of).max().unwrap_or(0)
}

/// Whether a function or an entry point of `stage` holds a loop inside a loop, a loop reached
/// through a call among them.
fn nests_loops(stage: &naga::Module) -> bool {
    // A function is called only by one after it: each one's loops are known before its callers'.
    let mut called = Vec::with_capacity(stage.functions.len());
    for (_, function) in stage.functions.iter() {
        called.push(loop_depth(&function.body, &called));
    }
    let entries =
        (stage.entry_points.iter()).map(|entry| loop_depth(&entry.function.body, &called));
    called.iter().copied().chain(entries).any(|depth| depth > 1)
}

/// Why a pass whose mesh stage is `stage` is not built on the adapter `info`, or `None` where it
/// is: AMD's Direct3D 12 driver ends the process while it builds a mesh stage that holds a loop
/// inside a loop, so such a stage is refused there by what it does.
// Measured on the pairs that shade a GTA VI model, driver 32.0.21042.62 through DXC: every pair
// it ended the process on nests loops in its mesh stage, and no pair that nests none ended it.
// It built some that nest loops, which this refuses too.
pub fn refused_by_driver(info: &wgpu::AdapterInfo, stage: &naga::Module) -> Option<String> {
    (amd_under_dx12(info) && nests_loops(stage)).then(|| {
        "its mesh stage holds a loop inside a loop, and AMD's Direct3D 12 driver ends the \
         program while it builds such a stage: it is drawn under Vulkan (WGPU_BACKEND=vulkan)"
            .to_owned()
    })
}

/// The variable that, set to anything but `0`, sends every device opened with no surface to the
/// machine's software adapter: a frame a hardware adapter might never finish is drawn there first.
pub const SOFTWARE_ADAPTER: &str = "OPENRAGE_SOFTWARE_ADAPTER";

/// Whether [`SOFTWARE_ADAPTER`] asks for the software adapter.
pub fn software_asked() -> bool {
    std::env::var_os(SOFTWARE_ADAPTER).is_some_and(|value| !value.is_empty() && value != "0")
}

/// Refuses an adapter of `kind` named `name` where the software one was asked for and it is not a CPU's.
fn software_or_not_asked(software: bool, kind: wgpu::DeviceType, name: &str) -> Result<(), String> {
    match software && kind != wgpu::DeviceType::Cpu {
        true => Err(format!(
            "{SOFTWARE_ADAPTER} is set and {name} is no software adapter ({kind:?})"
        )),
        false => Ok(()),
    }
}

/// The adapter a device with no surface is opened on: the machine's fastest, or its software one
/// where [`SOFTWARE_ADAPTER`] is set.
///
/// # Errors
/// Where the machine has none, or the software one was asked for and what it offers is no CPU's.
pub fn headless_adapter(instance: &wgpu::Instance) -> Result<wgpu::Adapter, String> {
    let software = software_asked();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: software,
    }))
    .map_err(|e| format!("no GPU adapter without a surface: {e}"))?;
    let info = adapter.get_info();
    software_or_not_asked(software, info.device_type, &info.name)?;
    Ok(adapter)
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::made_up as adapter;

    const NVIDIA: u32 = 0x10DE;

    /// A mesh stage whose `work` is its body.
    fn stage(work: &str) -> naga::Module {
        let source = format!(
            "@vertex fn main(@builtin(vertex_index) at: u32) -> @builtin(position) vec4<f32> {{
                var sum = 0u;
                {work}
                return vec4<f32>(f32(sum));
            }}"
        );
        naga::front::wgsl::parse_str(&source).expect("the test's stage parses")
    }

    #[test]
    fn a_stage_that_nests_loops_is_refused_on_an_amd_card_under_direct3d_12_and_nowhere_else() {
        use wgpu::Backend::{Dx12, Vulkan};
        let one = "for (var i = 0u; i < at; i++) { sum += i; }";
        let apart = format!("{one} if at > 2u {{ {one} }}");
        let nested = "for (var i = 0u; i < at; i++) {
            if i > 1u { for (var j = 0u; j < i; j++) { sum += j; } }
        }";
        let amd = adapter(AMD, 0x1681, Dx12);
        let why = refused_by_driver(&amd, &stage(nested)).expect("a nested loop is refused");
        assert!(why.contains("Vulkan"), "{why}");
        // A loop, and two that stand apart, are built there.
        for built in [one, apart.as_str(), "sum = at;"] {
            assert_eq!(refused_by_driver(&amd, &stage(built)), None, "{built}");
        }
        // The same stage is built by the same card under Vulkan, and by another vendor's driver.
        let nested = stage(nested);
        assert_eq!(
            refused_by_driver(&adapter(AMD, 0x1681, Vulkan), &nested),
            None
        );
        assert_eq!(
            refused_by_driver(&adapter(NVIDIA, 0x2684, Dx12), &nested),
            None
        );
    }

    #[test]
    fn a_loop_reached_through_a_call_from_inside_a_loop_is_a_loop_inside_a_loop() {
        let amd = adapter(AMD, 0x1681, wgpu::Backend::Dx12);
        let called = |work: &str| {
            let source = format!(
                "fn summed(to: u32) -> u32 {{
                    var sum = 0u;
                    for (var j = 0u; j < to; j++) {{ sum += j; }}
                    return sum;
                }}
                fn through(to: u32) -> u32 {{ return summed(to) + 1u; }}
                @vertex fn main(@builtin(vertex_index) at: u32) -> @builtin(position) vec4<f32> {{
                    var sum = 0u;
                    {work}
                    return vec4<f32>(f32(sum));
                }}"
            );
            naga::front::wgsl::parse_str(&source).expect("the test's stage parses")
        };
        // The compiler puts a function's body where it is called: in a loop, and through another.
        for nested in [
            "for (var i = 0u; i < at; i++) { sum += summed(i); }",
            "for (var i = 0u; i < at; i++) { if i > 1u { sum += through(i); } }",
        ] {
            assert!(
                refused_by_driver(&amd, &called(nested)).is_some(),
                "{nested}"
            );
        }
        // Called beside a loop, the two stand apart.
        let apart = "for (var i = 0u; i < at; i++) { sum += i; } sum += through(at);";
        assert_eq!(refused_by_driver(&amd, &called(apart)), None);
    }
}
