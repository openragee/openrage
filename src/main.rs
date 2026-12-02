// wgpu's auto-trait chain (`Device: Send`) is deeper than the default 128 on this nightly.
#![recursion_limit = "256"]

/// The editor's allocator: the system one makes threads wait on each other past about 16.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[macro_use]
mod i18n;
mod app;
mod audio;
mod bink;
#[cfg(test)]
mod default_view_strings;
mod diagnostics;
#[cfg(test)]
mod doc_citations;
#[cfg(test)]
mod doc_comments;
#[cfg(test)]
mod doc_counts;
#[cfg(test)]
mod doc_kinds;
#[cfg(test)]
mod doc_target_sample;
#[cfg(test)]
mod edition_strings;
mod photo;
mod photo_serve;
mod photo_timing;
mod platform;
mod render;
mod self_check;
#[cfg(test)]
mod shell_budget;
mod state;
// ⚠ The GTA V install built by hand that the adapter's own suites open: its fixtures name each other from the crate's root, so a test of the app that opens it holds the three of them here.
#[cfg(test)]
#[path = "../crates/domain/or-world-gta5/tests/forest_fixture/mod.rs"]
mod forest_fixture;
#[cfg(test)]
#[path = "../crates/domain/or-world-gta5/tests/hand_built/mod.rs"]
mod hand_built;
#[cfg(test)]
mod suppressions;
mod ui;
mod video;
#[cfg(test)]
#[path = "../crates/domain/or-world-gta5/tests/world_fixture/mod.rs"]
mod world_fixture;

fn main() {
    // ⚠ Before anything starts: a packager asks, and the answer is the whole output.
    if std::env::args().nth(1).as_deref() == Some("--file-types") {
        println!("{}", platform::associations::file_types_json());
        return;
    }

    if std::env::args().nth(1).as_deref() == Some("--photo-serve") {
        diagnostics::install_for_protocol();
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(photo_serve::run(&args));
    }

    // ⚠ Before diagnostics or any panel asks for translated text, which fixes the languages for the process.
    state::read_the_languages();
    diagnostics::install();

    if std::env::args().nth(1).as_deref() == Some("--photo") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(photo::run(&args));
    }

    // ⚠ Before the event loop, because the whole point of it is that no
    // window opens and nothing takes the desktop's focus.
    if let Some(options) = self_check::options_from(std::env::args().skip(1)) {
        std::process::exit(self_check::run(options));
    }

    tracing::info!("Starting OpenRage");
    // ⚠ Before any panel builds the hash index, which reads the user's mined names only once.
    state::read_the_mined_names();

    let open = state::file_io::command_line_paths(std::env::args_os().skip(1));
    // ⚠ A project keeps its own window, so only a launch naming files alone goes to the window already open.
    if !open.iter().any(|p| state::front_door::is_project_file(p))
        && platform::single_instance::hand_over(&open)
    {
        return;
    }

    if let Err(e) = app::run(open) {
        tracing::error!("Application error: {}", e);
        std::process::exit(1);
    }
}
