//! The Statistics panel: the frame time and its phases, the texture preview cache and the
//! viewport's GPU textures against their budgets, the GPU memory no budget evicts, egui's own
//! textures, each open document's bytes, the app's other long-lived CPU state and wgpu's own
//! objects, read from the counters the app already keeps.

use crate::render::gpu_budget::{DriverObjects, GpuUsage};
use crate::state::frame_stats::FramePhase;
use crate::state::memory::CpuState;
use crate::state::AppState;
use crate::ui::theme;

const MIB: usize = 1024 * 1024;
const BUDGET_CHOICES_MIB: [u32; 7] = [128, 256, 512, 1024, 2048, 4096, 8192];

/// What the panel shows, separate from drawing it.
pub struct Readings {
    pub fps: f32,
    pub frame_ms: f32,
    pub phase_ms: [f32; FramePhase::ALL.len()],
    pub cache_bytes: usize,
    pub cache_budget: usize,
    pub gpu: GpuUsage,
    pub gpu_budget: usize,
    /// The stages of the last viewport frame the device timed, with the milliseconds each took.
    pub gpu_stages: Vec<(&'static str, f32)>,
    /// egui's textures other than the texture previews: the font atlas, icons and images.
    pub egui_texture_bytes: usize,
    /// Each open document's name and the bytes it holds on the CPU.
    pub documents: Vec<(String, usize)>,
    /// The app's other long-lived CPU state, each structure at what it holds.
    pub cpu: CpuState,
}

/// What a reading walks the app's documents and structures for.
#[derive(Clone)]
struct Walked {
    documents: Vec<(String, usize)>,
    cpu: CpuState,
}

fn walked(state: &AppState) -> Walked {
    Walked {
        documents: (state.documents.iter())
            .map(|doc| (doc.name.clone(), doc.held_bytes()))
            .collect(),
        cpu: state.cpu_state(),
    }
}

/// How long the panel keeps what it walked, which visits every string and record the app holds.
const WALK_EVERY: f64 = 1.0;

/// The walk the last second made, or a new one.
fn walked_lately(ctx: &egui::Context, state: &AppState) -> Walked {
    let id = egui::Id::new("statistics-walked");
    let now = ctx.input(|input| input.time);
    let last = ctx.data(|data| data.get_temp::<(f64, Walked)>(id));
    if let Some((_, kept)) = last.filter(|(at, _)| (0.0..WALK_EVERY).contains(&(now - at))) {
        return kept;
    }
    let fresh = walked(state);
    ctx.data_mut(|data| data.insert_temp(id, (now, fresh.clone())));
    fresh
}

fn readings_of(state: &AppState, ctx: &egui::Context, walked: Walked) -> Readings {
    let previews = state.textures.cache.texture_ids();
    let egui_texture_bytes = ctx
        .tex_manager()
        .read()
        .allocated()
        .filter(|(id, _)| !previews.contains(id))
        .map(|(_, meta)| meta.bytes_used())
        .sum();
    Readings {
        fps: state.perf.frame_stats.fps(),
        frame_ms: state.perf.frame_stats.frame_ms(),
        phase_ms: state.perf.frame_stats.phase_ms(),
        cache_bytes: state.textures.cache.bytes(),
        cache_budget: state.textures.cache.budget(),
        gpu: state.perf.gpu_usage,
        gpu_budget: state.prefs.gpu_texture_budget(),
        gpu_stages: state.perf.gpu_stages.clone(),
        egui_texture_bytes,
        cpu: walked.cpu,
        documents: walked.documents,
    }
}

fn mib_text(bytes: usize) -> String {
    format!("{:.1} MiB", bytes as f64 / MIB as f64)
}

fn budget_combo(ui: &mut egui::Ui, id: &str, mib: &mut u32) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(format!("{mib} MiB"))
        .show_ui(ui, |ui| {
            for choice in BUDGET_CHOICES_MIB {
                ui.selectable_value(mib, choice, format!("{choice} MiB"));
            }
        });
}

/// Each long-lived structure on the CPU, with what it holds.
fn cpu_rows(cpu: &CpuState) -> [(&'static str, &'static str, usize); 8] {
    [
        (
            "Name index",
            "The names the pickers offer, the snapshot they read and the hash index over them",
            cpu.name_index,
        ),
        (
            "File index",
            "Every path of the install, folder or archive Files shows, which Go to File and the \
             search of every archive read",
            cpu.file_index,
        ),
        (
            "Search results",
            "The hits of the last search of the install and the matches of each archive's find",
            cpu.search_results,
        ),
        (
            "Archive trees",
            "A row for each entry the open archives list, with its name and where it reads from",
            cpu.archive_tree,
        ),
        (
            "Archive tables of contents",
            "Each archive the trees opened, once: its entries, their names and the tree built over \
             them",
            cpu.archive_tables,
        ),
        (
            "Undo history",
            "What every document's steps keep: the images, bytes, rows and textures they swap back",
            cpu.undo_history,
        ),
        (
            "Simulation",
            "The effect that plays: its particles, the rules it runs from and the snapshots a \
             seek replays from",
            cpu.simulation,
        ),
        (
            "Uses and Placed by",
            "What the first Uses or Placed by read: the install's mount and file catalogue and the \
             placements. The archetype, table and model indexes behind them are not counted",
            cpu.dependency_index,
        ),
    ]
}

/// wgpu's own objects, each a count where wgpu gives no size, and the allocator's two totals.
fn driver_rows(driver: &DriverObjects) -> [(&'static str, &'static str, String); 5] {
    const NO_SIZE: &str = "wgpu reports a count for these and no size";
    let memory = match driver.allocator {
        Some((used, reserved)) => format!(
            "{} of {} reserved",
            mib_text(used as usize),
            mib_text(reserved as usize)
        ),
        None => "not reported by this backend".to_string(),
    };
    [
        (
            "Driver pipelines",
            NO_SIZE,
            format!(
                "{} render, {} compute",
                driver.render_pipelines, driver.compute_pipelines
            ),
        ),
        (
            "Driver shader modules",
            NO_SIZE,
            driver.shader_modules.to_string(),
        ),
        (
            "Driver bind groups",
            NO_SIZE,
            format!(
                "{} in {} layouts, {} pipeline layouts",
                driver.bind_groups, driver.bind_group_layouts, driver.pipeline_layouts
            ),
        ),
        ("Driver samplers", NO_SIZE, driver.samplers.to_string()),
        (
            "Driver memory",
            "What the backend's allocator reports for buffers and textures: the GPU lines above \
             are counted from their formats and extents and are checked against it, not added to it",
            memory,
        ),
    ]
}

pub fn draw(ui: &mut egui::Ui, state: &mut AppState) {
    let r = readings_of(state, ui.ctx(), walked_lately(ui.ctx(), state));
    egui::Grid::new("statistics")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            ui.label("Frame time");
            if r.frame_ms > 0.0 {
                ui.label(format!("{:.1} ms ({:.0} fps)", r.frame_ms, r.fps));
            } else {
                ui.label(egui::RichText::new("no frame yet").color(theme::TEXT_SECONDARY));
            }
            ui.end_row();

            for (phase, ms) in FramePhase::ALL.into_iter().zip(r.phase_ms) {
                ui.label(format!("    {}", phase.label()));
                ui.label(format!("{ms:.2} ms"));
                ui.end_row();
            }
            ui.label("    Waiting and other")
                .on_hover_text("Frame time outside the timed phases, mostly waiting for input");
            let timed: f32 = r.phase_ms.iter().sum();
            ui.label(format!("{:.2} ms", (r.frame_ms - timed).max(0.0)));
            ui.end_row();

            if !r.gpu_stages.is_empty() {
                ui.label("GPU frame").on_hover_text(
                    "How long the device took to draw the last viewport frame, by stage; the CPU &
                     frame time above runs alongside it",
                );
                ui.label(format!(
                    "{:.3} ms",
                    r.gpu_stages.iter().map(|(_, ms)| ms).sum::<f32>()
                ));
                ui.end_row();
                for (stage, ms) in &r.gpu_stages {
                    ui.label(format!("    {stage}"));
                    ui.label(format!("{ms:.3} ms"));
                    ui.end_row();
                }
            }

            ui.label("Texture previews");
            ui.add(
                egui::ProgressBar::new(r.cache_bytes as f32 / r.cache_budget.max(1) as f32).text(
                    format!("{} of {} MiB", r.cache_bytes / MIB, r.cache_budget / MIB),
                ),
            );
            ui.end_row();

            ui.label("Texture preview budget")
                .on_hover_text("Decoded previews past this are evicted, least recently used first");
            let mut mib = state.prefs.texture_cache_mib;
            budget_combo(ui, "texture_cache_budget", &mut mib);
            if mib != state.prefs.texture_cache_mib {
                state.set_texture_cache_budget_mib(mib);
            }
            ui.end_row();

            ui.label("GPU textures");
            ui.add(
                egui::ProgressBar::new(r.gpu.texture_bytes as f32 / r.gpu_budget.max(1) as f32)
                    .text(format!(
                        "{} of {} MiB",
                        r.gpu.texture_bytes / MIB,
                        r.gpu_budget / MIB
                    )),
            );
            ui.end_row();

            ui.label("GPU mesh buffers");
            ui.label(format!("{} MiB", r.gpu.buffer_bytes / MIB));
            ui.end_row();

            ui.label("GPU render targets").on_hover_text(
                "The viewport renderer's own targets: sized by the viewport and never evicted",
            );
            ui.label(mib_text(r.gpu.target_bytes));
            ui.end_row();

            ui.label("GPU gallery thumbnails")
                .on_hover_text("The gallery's tiles and the renderer that draws them");
            ui.label(mib_text(r.gpu.thumbnail_bytes));
            ui.end_row();

            let resident = [
                (
                    "GPU line buffers",
                    "The grid, gizmo and bounds lines",
                    r.gpu.line_buffer_bytes,
                ),
                (
                    "GPU particle instance buffers",
                    "The particle, trail and model passes' instance and quad buffers",
                    r.gpu.particle_instance_bytes,
                ),
                (
                    "GPU uniform and storage buffers",
                    "The passes' uniforms",
                    r.gpu.uniform_buffer_bytes,
                ),
                (
                    "GPU default textures",
                    "The 1x1 textures bound where nothing else is",
                    r.gpu.default_texture_bytes,
                ),
            ];
            for (label, hover, bytes) in resident {
                ui.label(label).on_hover_text(hover);
                ui.label(mib_text(bytes));
                ui.end_row();
            }

            ui.label("GPU texture budget").on_hover_text(
                "Viewport textures past this are evicted, least recently used first",
            );
            let mut mib = state.prefs.gpu_texture_mib;
            budget_combo(ui, "gpu_texture_budget", &mut mib);
            if mib != state.prefs.gpu_texture_mib {
                state.set_gpu_texture_budget_mib(mib);
            }
            ui.end_row();

            ui.label("egui textures")
                .on_hover_text("The font atlas, icons and images egui holds, besides the previews");
            ui.label(mib_text(r.egui_texture_bytes));
            ui.end_row();

            ui.label("Documents").on_hover_text(
                "What each open document holds on the CPU: the image it was read from and its \
                 contents, a resource's at what its value allocates",
            );
            ui.label(mib_text(r.documents.iter().map(|(_, bytes)| bytes).sum()));
            ui.end_row();
            for (name, bytes) in &r.documents {
                ui.label(format!("    {name}"));
                ui.label(mib_text(*bytes));
                ui.end_row();
            }

            for (label, hover, bytes) in cpu_rows(&r.cpu) {
                ui.label(label).on_hover_text(hover);
                ui.label(mib_text(bytes));
                ui.end_row();
            }

            for (label, hover, text) in driver_rows(&r.gpu.driver) {
                ui.label(label).on_hover_text(hover);
                ui.label(text);
                ui.end_row();
            }
        });
}
