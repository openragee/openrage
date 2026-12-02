use std::process::ExitCode;

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

mod addonped;
mod analyse;
mod awc;
mod awc_decode;
mod bulk;
mod census;
mod content_cli;
mod convert;
mod deflate;
mod depends;
mod describe;
mod dlc;
mod fixups;
// The maps with levels of detail and interiors that `world select`'s tests share with `or-world-gta5`'s own.
#[cfg(test)]
pub(crate) use or_world_gta5::test_fixtures::forest_fixture;
mod format_summary;
mod formats;
mod gfx;
mod gta6;
pub use gta6::names_mine::read_mined_parser_names;
mod import;
mod inspect;
mod jobs;
mod keys;
mod maps;
mod mcp;
mod mesh;
mod meta;
mod names;
mod navmesh_edit;
mod particles;
mod photo;
mod project;
mod registry;
mod retarget;
mod rpf;
#[cfg(test)]
pub(crate) use or_io::test_fixtures::rpf9_fixture;
mod script;
mod search;
mod serve;
mod source;
mod texture;
mod ttpf;
mod verify;
mod wardrobe;
mod weapons;
mod world;
// The install built by hand that the world verbs' tests share with `or-world-gta5`'s own.
#[cfg(test)]
pub(crate) use or_world_gta5::test_fixtures::world_fixture;

pub use depends::DependencyIndex;
pub use dlc::{create_dlc_pack, dlc_pack_of_folder, dlc_refusals};
pub use gta6::anim::{replace_gta6_animation, AnimReplace as Gta6AnimReplace};
pub use gta6::export::carry_images as gta6_carry_images;
pub use gta6::export::{scene as gta6_scene, Names as Gta6Names};
pub use gta6::frame_pass::{
    gta6_frame_programs, gta6_post_programs, gta6_step_program, gta6_table_program,
    translate_gta6_compute_step, translate_gta6_draw_step, translate_gta6_frame_pass,
    translate_gta6_table_pass, Gta6FramePass, Gta6Table, Lights as Gta6Lights,
    EXPOSURE_PASS as GTA6_EXPOSURE_PASS, LIT_KINDS as GTA6_LIT_KINDS, TONE_PASS as GTA6_TONE_PASS,
};
pub use gta6::import::geometry::{replace_gta6_geometry, GeometryReplace};
pub use gta6::import::{replace_gta6_mesh, replace_gta6_mesh_with};
pub use gta6::map_entity::place::{
    gta6_entity_edit, EditEntitiesError, Gta6Archetypes, Gta6EntityEdit, Gta6EntityEdited,
    Gta6Extents, Gta6Placement,
};
pub use gta6::map_entity::{archetype_named as gta6_archetype_named, template as gta6_template};
pub use gta6::model::{replace_gta6_model, ModelLods, ModelReplace};
pub use gta6::name_pool::listing as gta6_name_pool;
pub use gta6::shading::Frame as Gta6Frame;
pub use gta6::shading::{
    drawing_pass as gta6_drawing_pass, drawing_pass_at as gta6_drawing_pass_at, gta6_kept,
    held_streams as gta6_held_streams, is_gta6_shading_pass, mesh_streams as gta6_mesh_streams,
    translate_gta6_mesh_stage, translate_gta6_pixel_stage, translate_gta6_shading,
    view_passes as gta6_view_passes, Fed as Gta6Fed, Feed as Gta6Feed, Gta6PixelStage,
    Gta6ShadingPass, MergedBuffer as Gta6MergedBuffer, MergedPart as Gta6MergedPart,
    Stage as Gta6Stage,
};
pub use gta6::shading::{
    in_technique as gta6_in_technique, view_techniques as gta6_view_techniques, Faces as Gta6Faces,
};
pub use gta6::shading::{is_gta6_forward_pass, Blend as Gta6Blend, Factor as Gta6Factor};
pub use gta6::translate::{translate_gta6_program, Gta6Program, Gta6Refusal, DXIL_FRONT};
pub use mesh::{export_scene, replace_mesh, Exported};
pub use or_shader_front::rdna_bind::instances::{
    InstanceRecord as Gta6InstanceRecord, IDENTITY as GTA6_IN_PLACE,
};
pub use or_shader_front::rdna_bind::ped_layers as gta6_ped_layers;
pub use or_shader_front::rdna_bind::ped_skin as gta6_ped_skin;
pub use or_shader_front::rdna_bind::shading::drawn_by_hardware as gta6_drawn_by_hardware;
pub use or_shader_front::rdna_bind::shading::LAYER_TILE_ENTRIES as GTA6_LAYER_TILE_ENTRIES;
pub use or_shader_front::rdna_bind::terrain as gta6_terrain;
pub use project::resource::check_resource_folder;
pub use project::server::{check_build_against, check_server_folder, BuildCheck, BuildConcerns};
pub use retarget::{retarget_file, Retargeted, CONVERTED as RETARGETED};
pub use rpf::rpf9::export::{
    run as gta6_bulk_export, BulkExport as Gta6BulkExport, BulkRoot as Gta6BulkRoot,
    BulkSummary as Gta6BulkSummary, Tally as Gta6BulkTally,
};
pub use rpf::rpf9_diff::installed::{
    changes as gta6_mod_changes, Change as Gta6ModChange, Changes as Gta6ModChanges,
};
pub use script::listing as script_listing;
pub use script::provenance as script_provenance;
pub use script::source as script_source;
pub use script::{download_natives, downloaded_natives, natives_dir};
pub use texture::export_pngs;

/// The target a file's own RSC7 version names, never the install it came from; Legacy when it names none.
fn target_of(path: &std::path::Path, data: &[u8]) -> or_io::Generation {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(|ext| or_io::gta5::formats::target_of_bytes(ext, data).ok())
        .unwrap_or(or_io::Generation::Gen8)
}

/// The target a file's RSC7 version names for `resource`, and Legacy when it names none.
fn target_of_resource(
    resource: or_io::container::resource::ResourceType,
    data: &[u8],
) -> or_io::Generation {
    or_io::gta5::formats::target_of_bytes(resource.extension(), data)
        .unwrap_or(or_io::Generation::Gen8)
}

/// A resource's decompressed pages and virtual size, for a view of what the file states.
fn pages(data: &[u8]) -> Result<(or_io::decl::Aligned, usize), String> {
    use or_io::container::resource::{ResourceEnvelope, Rsc7};
    let opened = Rsc7::open(data).map_err(|e| e.to_string())?;
    Ok((
        or_io::decl::Aligned::from_bytes(&opened.data),
        opened.virtual_size as usize,
    ))
}

/// Report a bad argument, with the usage error's exit code.
fn usage_error(msg: &str) -> ExitCode {
    eprintln!("Error: {msg}");
    ExitCode::from(2)
}

/// Every command `run` dispatches, for a caller that writes a command line and checks its first word.
pub const COMMANDS: &[&str] = &[
    "awc",
    "bulk",
    "convert",
    "deflate",
    "gfx",
    "depends",
    "describe",
    "inspect",
    "mesh",
    "model",
    "meta",
    "world",
    "project",
    "wardrobe",
    "addonped",
    "particles",
    "maps",
    "weapons",
    "photo",
    "rpf",
    "rpf9",
    "keys",
    "script",
    "search",
    "hash",
    "names",
    "hashes",
    "serve",
    "mcp",
    "source",
    "texture",
    "ttpf",
    "gta6-save",
    "gta6-project",
    "gta6",
    "mod",
    "gta6-mission",
    "versions",
    "gaps",
    "formats",
    "analyse",
    "archives",
    "channels",
    "bounds",
    "navmesh",
    "dlc",
    "dlc-list",
];

/// Whether `args` is a command line `run` would take, read by the parser of its command and without running it; an `Err` says what is refused.
///
/// ⚠ Only the commands the editor states a line for, for Copy as command, are read; any other is refused as one this does not check.
pub fn accepts(args: &[String]) -> Result<(), String> {
    let (command, rest) = args.split_first().ok_or("no command")?;
    let after = rest.get(1..).unwrap_or_default();
    match (command.as_str(), rest.first().map(String::as_str)) {
        ("bulk", _) => bulk::accepts(rest),
        ("convert", Some("retarget")) => retarget::accepts(after),
        ("mesh", Some("export")) => mesh::accepts_export(after),
        ("mesh", Some("import")) => mesh::accepts_import(after),
        ("dlc", Some("create")) => dlc::accepts_create(after),
        ("project", Some("build")) => project::accepts_build(after),
        _ => Err(format!("`{}` is not a line this reads", args.join(" "))),
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let Some(command) = args.first() else {
        print_usage();
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    match command.as_str() {
        "awc" => with_cli_tracing(|| awc::run(rest)),
        "bulk" => with_cli_tracing(|| bulk::run(rest)),
        "convert" => with_cli_tracing(|| convert::run(rest)),
        "deflate" => deflate::run(rest),
        "gfx" => with_cli_tracing(|| gfx::run(rest)),
        "depends" => with_cli_tracing(|| depends::run(rest)),
        "describe" => with_cli_tracing(|| describe::run(rest)),
        "inspect" => with_cli_tracing(|| inspect::run(rest)),
        "mesh" => with_cli_tracing_at("warn", || mesh::run(rest)),
        "model" => with_cli_tracing_at("warn", || gta6::model::run(rest)),
        "meta" => with_cli_tracing(|| meta::run(rest)),
        "world" => with_cli_tracing(|| world::run(rest)),
        "project" => with_cli_tracing(|| match rest.split_first() {
            Some((verb, rest)) if verb == "import" => import::run(rest),
            _ => project::run(rest),
        }),
        "wardrobe" => with_cli_tracing(|| wardrobe::run(rest)),
        "addonped" => with_cli_tracing(|| addonped::run(rest)),
        "particles" => with_cli_tracing(|| particles::run(rest)),
        "maps" => with_cli_tracing(|| maps::run(rest)),
        "weapons" => with_cli_tracing(|| weapons::run(rest)),
        "photo" => photo::run(rest),
        "rpf" => rpf::run(rest),
        "rpf9" => with_cli_tracing(|| rpf::rpf9::run(rest)),
        "script" => with_cli_tracing(|| script::run(rest)),
        "search" => {
            let level = if rest.iter().any(|a| a == "--verify") {
                "warn"
            } else {
                "info"
            };
            with_cli_tracing_at(level, || search::run(rest))
        }
        "hash" => names::cmd_hash(rest),
        "names" => with_cli_tracing(|| names::cmd_names(rest)),
        "hashes" if rest.first().is_some_and(|w| w == "mine" || w == "cross") => {
            with_cli_tracing(|| gta6::names_mine::run(rest))
        }
        "serve" => serve::run(rest),
        "mcp" => mcp::run(rest),
        "source" => with_cli_tracing(|| source::run(rest)),
        "texture" if rest.first().is_some_and(|w| w == "replace") => {
            with_cli_tracing(|| gta6::texture_replace::run(&rest[1..]))
        }
        "texture" => with_cli_tracing(|| texture::run(rest)),
        "ttpf" => ttpf::run(rest),
        "gta6-save" => gta6::save::run(rest),
        "gta6-project" => with_cli_tracing(|| gta6::project::run(rest)),
        "gta6" if rest.first().is_some_and(|w| w == "anim") => {
            with_cli_tracing(|| gta6::anim::run(&rest[1..]))
        }
        "gta6" if rest.first().is_some_and(|w| w == "mod") => gta6::package::run(&rest[1..]),
        "gta6" if rest.first().is_some_and(|w| w == "text") => {
            with_cli_tracing(|| gta6::text::run(&rest[1..]))
        }
        "gta6" if rest.first().is_some_and(|w| w == "refs") => {
            with_cli_tracing_at("warn", || gta6::refs::run(&rest[1..]))
        }
        "mod" => with_cli_tracing(|| gta6::mods::run(rest)),
        "keys" => with_cli_tracing(|| gta6::keys::run(rest)),
        "hashes" => with_cli_tracing_at("warn", || gta6::hashes::run(rest)),
        "gta6-mission" => gta6::mission::run(rest),
        "versions" => with_cli_tracing(|| census::version::run(rest)),
        "gaps" => with_cli_tracing(|| census::unfixtured::run(rest)),
        "formats" => with_cli_tracing_at("warn", || formats::run(rest)),
        "analyse" | "analyze" => with_cli_tracing(|| analyse::run(rest)),
        "archives" => with_cli_tracing(|| census::archive::run(rest)),
        "channels" => with_cli_tracing_at("warn", || census::vertex::run(rest)),
        "bounds" => with_cli_tracing_at("warn", || census::bounds::run(rest)),
        "navmesh" => with_cli_tracing_at("warn", || match rest.first().map(String::as_str) {
            Some("disable" | "delete") => navmesh_edit::run(rest),
            Some("scan") => gta6::navmesh::run(&rest[1..]),
            _ => census::navmesh::run(rest),
        }),
        "dlc" => with_cli_tracing(|| dlc::run(rest)),
        "dlc-list" | "dlc_list" => with_cli_tracing(|| search::run_dlc_list(rest)),
        "-h" | "--help" | "help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        "-V" | "--version" | "version" => {
            println!("openrage-cli {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("Error: Unknown command '{}'", other);
            eprintln!();
            print_usage();
            ExitCode::from(2)
        }
    }
}

fn with_cli_tracing(f: impl FnOnce() -> ExitCode) -> ExitCode {
    with_cli_tracing_at("info", f)
}

/// ⚠ A per-file `INFO` line is fine for one file and is the whole cost at
/// volume: the first whole-install `search --verify` spent 787 s, nearly all
/// of it writing two log lines per file to stderr for 321,200 files.
/// `RUST_LOG` still wins, because the default is a default.
fn with_cli_tracing_at(reader_level: &str, f: impl FnOnce() -> ExitCode) -> ExitCode {
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(format!("or_io={reader_level}").parse().unwrap())
                .add_directive("openrage_cli=debug".parse().unwrap()),
        )
        .try_init();
    f()
}

fn print_usage() {
    eprintln!("OpenRage command-line tools");
    eprintln!();
    eprintln!("Usage: openrage-cli <command> [args...]");
    eprintln!();
    eprintln!("Commands:");
    eprintln!(
        "  awc        Audio wave containers: info, export to WAV, replace from WAV, census, which"
    );
    eprintln!("  bulk       Extract from a whole install, by pattern");
    eprintln!("  convert    Load/write GTA V resource files (roundtrip, info, verify, retarget)");
    eprintln!("  describe   What each file of an install is, without opening it");
    eprintln!("  deflate    Extract raw decompressed data from RSC7 files");
    eprintln!("  gfx        Scaleform movies: list tags, export to SWF, import from SWF");
    eprintln!("  inspect    Deep inspection: stats, textures, drawables, diff, layout");
    eprintln!("  mesh       Export a drawable to glTF, and census what an export assumes");
    eprintln!(
        "  model      GTA VI models: replace a loose model's meshes from a glTF, as a new file"
    );
    eprintln!("  meta       Metadata (PSO/RBM/RBF0/XML): info, to-xml, from-xml, roundtrip");
    eprintln!("  world      World data (.ymap/.ytyp): info, check, extents, states, create, delete, prefab, new-map, archetypes; index, at, ground, find and select over an install");
    eprintln!("  depends    What an asset needs and where a model is placed: of,");
    eprintln!("             placements, census, rules");
    eprintln!(
        "  project    Projects: create, adopt a folder or a mapping in a zip, import game files, plan, build and verify a resource, a DLC or a package, and check a resource, a server and a build against it"
    );
    eprintln!("  wardrobe   Clothing packs: validate, plan, build, diff, import, fix and optimise textures");
    eprintln!("  addonped   Addon peds: validate and verify");
    eprintln!("  particles  Particles: list, validate and verify");
    eprintln!("  maps       Maps: list, validate, verify, changes of a map from its base, apply operations, merge two copies, the collision of an object, delete entities, edit an object the game placed, keep a manifest of the game, list doors, and list and edit roads");
    eprintln!("  weapons    Weapons: validate and verify");
    eprintln!("  photo      A WebP picture of each model in a folder or the game, with no window");
    eprintln!(
        "  rpf        RPF7 archives: info, list, extract, create, defrag, import, mv, rm; list"
    );
    eprintln!(
        "             and extract also read a GTA VI archive (RPF9) by scanning it, as scan,"
    );
    eprintln!(
        "             scan-body, scan-open, scan-extract, scan-export and scan-anim do; extract"
    );
    eprintln!(
        "             --as converted writes its textures as PNG, models as glTF, metadata as XML"
    );
    eprintln!("             and audio as Ogg Opus");
    eprintln!(
        "  rpf9       GTA VI archives (RPF9): list, extract, export, import, diff, patch, tree-install"
    );
    eprintln!("             and census over the decrypted table of contents");
    eprintln!(
        "  script     Inspect, disassemble or decompile a .ysc or a GTA VI program; names from supplied lists"
    );
    eprintln!("  search     Find files by name across an install (raw or mounted DLC sim)");
    eprintln!("  hash       Hash names the way RAGE does (both functions, hex or decimal)");
    eprintln!("  names      Build a hash -> name index over an install and query it");
    eprintln!(
        "  hashes     Census how many hashes of an install resolve to a name, or mine names for those that do not"
    );
    eprintln!("  serve      Persistent NDJSON server (mount once, many commands over stdio)");
    eprintln!("  mcp        MCP server for AI agents over stdio; `mcp install` registers it with a client");
    eprintln!("  source     One source folder: replace a drawable source's geometry from a glTF, GLB or FBX");
    eprintln!("  texture    Author textures: export/import PNG+DDS, re-encode BCn, PSNR");
    eprintln!("             texture replace puts an image into a GTA VI pack, as a new file");
    eprintln!("  ttpf       GTA VI texture packs: list, export the readable textures, replace one");
    eprintln!("  gta6-save  GTA VI saves: info, get or set a value of a story save, key of a name");
    eprintln!(
        "  gta6-project  A GTA VI mod as a project: build edits into copies of its archives, check, revert"
    );
    eprintln!(
        "  gta6 anim  GTA VI animations: replace one of a clip dictionary from a glTF or another dictionary"
    );
    eprintln!(
        "  gta6 mod   GTA VI mod packages: pack, conflicts, install as patched copies, list, uninstall"
    );
    eprintln!(
        "  gta6 text  GTA VI text tables: find a key or words in every language of an install; set, add or remove a key"
    );
    eprintln!(
        "  mod        The mods folder of a GTA VI build: list its mods, apply them as patched \
         copies in place or to a folder, revert"
    );
    eprintln!(
        "  gta6-mission  The mission state tables in an inflated body of a GTA VI script archive"
    );
    eprintln!(
        "  keys       Extract archive keys from a game executable: keys gta5 <exe> <out> | keys gta6 --exe <exe>"
    );
    eprintln!("  versions   Census the RSC7 resource versions in an install (Legacy vs Enhanced)");
    eprintln!("  gaps       Census the layouts no fixture exercises, over a whole install");
    eprintln!("  formats    Survey an install: what is in it, and what OpenRage can open");
    eprintln!(
        "  analyse    What a resource says about its own shape, for a format no reader covers"
    );
    eprintln!("  archives   Census the archives of an install for escrow-wrapped resources");
    eprintln!(
        "  channels   Census the vertex channels shipped geometry carries, and their encodings"
    );
    eprintln!("  bounds     Census whether a bounding volume recomputed from the vertices matches the shipped one");
    eprintln!("  navmesh    Census navmesh polygon flags, adjacency bits and cell references;");
    eprintln!("             disable or delete one polygon of a .ynv");
    eprintln!("  dlc        Build a DLC pack from a folder, or read one back");
    eprintln!("  dlc-list   List the DLC packs in engine mount order, up to a cutoff (--dlc) or a");
    eprintln!("             pack of the DLC list (--level), as story or multiplayer (--mode)");
    eprintln!();
    eprintln!("Run `openrage-cli <command> --help` for command-specific usage.");
    eprintln!("`openrage-cli --version` prints the version.");
    eprintln!();
    eprintln!("Exit codes: 0 success, 1 runtime error, 2 usage error.");
}

#[cfg(test)]
mod tests {
    /// ⚠ The list stands beside the dispatch and is not made from it: this holds `COMMANDS` and
    /// `run` to each other in both directions, and each command to a line of the usage.
    #[test]
    fn every_command_listed_is_dispatched_and_in_the_usage() {
        let source = include_str!("lib.rs");
        for command in super::COMMANDS {
            let arm = format!("\"{command}\" =>");
            let first_of_two = format!("\"{command}\" |");
            let guarded = format!("\"{command}\" if ");
            assert!(
                source.contains(&arm)
                    || source.contains(&first_of_two)
                    || source.contains(&guarded),
                "`{command}` has no arm in `run`"
            );
            let usage = format!("\"  {command} ");
            assert!(source.contains(&usage), "`{command}` is not in the usage");
        }

        // Every dispatched command in `run`'s match must appear in `COMMANDS` (save help/version
        // flags and spelling variants).
        let (_, after) = source
            .split_once("match command.as_str() {")
            .expect("run matches command.as_str()");
        let (body, _) = after
            .split_once("other => {")
            .expect("run has a catch-all arm");
        let ignored = [
            "-h",
            "--help",
            "help",
            "-V",
            "--version",
            "version",
            "analyze",
            "dlc_list",
        ];
        for line in body.lines() {
            let trimmed = line.trim();
            if !trimmed.starts_with('"') {
                continue;
            }
            let Some((head, _)) = trimmed.split_once("=>") else {
                continue;
            };
            let head = head.split_once(" if ").map_or(head, |(h, _)| h);
            for part in head.split('|') {
                let name = part.trim().trim_matches('"');
                if ignored.contains(&name) {
                    continue;
                }
                assert!(
                    super::COMMANDS.contains(&name),
                    "`{name}` is dispatched by `run()` but missing from `COMMANDS`"
                );
            }
        }
    }
}
