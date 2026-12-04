//! `rpf scan-frame-pass`: a lighting pass of the frame translated as the renderer is handed it.

use or_gta6_shaders::frame_pass::{
    gta6_frame_programs, gta6_post_programs, gta6_step_program, translate_gta6_compute_step,
    translate_gta6_draw_step, translate_gta6_frame_pass, LIT_KINDS,
};
use or_gta6_shaders::rdna_bind;
use or_gta6_shaders::rdna_bind::lighting::{self, Lights};
use or_gta6_shaders::rdna_bind::shading::{Feed, Stage};
use or_io::gta5::shaders::sgd5::{Sgd5File, Sgd5Program};

/// `rpf scan-frame-pass`: the lighting pass of one material kind of the `SGD5` container at an
/// offset, translated, with what fills each binding.
pub(crate) fn cmd_scan_frame_pass(args: &[String]) -> Result<(), String> {
    use or_io::container::rpf::read_rpf9_body;

    let (limit, mut args) = crate::rpf::split_limit(args)?;
    let mut folder = None;
    if let Some(at) = args.iter().position(|a| a == "--wgsl") {
        if at + 1 < args.len() {
            folder = Some(std::path::PathBuf::from(args.remove(at + 1)));
        }
        args.remove(at);
    }
    let mut kind = 0;
    if let Some(at) = args.iter().position(|a| a == "--kind") {
        if at + 1 < args.len() {
            kind = (args.remove(at + 1).parse()).map_err(|_| "--kind takes a number")?;
        }
        args.remove(at);
    }
    let mut step = None;
    if let Some(at) = args.iter().position(|a| a == "--program") {
        if at + 1 < args.len() {
            step = Some(args.remove(at + 1));
        }
        args.remove(at);
    }
    let mut post = None;
    if let Some(at) = args.iter().position(|a| a == "--pass") {
        if at + 1 < args.len() {
            post = Some(args.remove(at + 1));
        }
        args.remove(at);
    }
    let [path, offset] = args.as_slice() else {
        return Err(
            "usage: rpf scan-frame-pass <archive.rpf> <offset> [--kind <n> | --program <name> | --pass <name>] [--wgsl <folder>] [--limit <bytes>]"
                .to_string(),
        );
    };
    // As the app binds for a hardware adapter: no stage is refused for its size.
    let hardware = true;
    let offset = crate::rpf::parse_offset(offset)?;
    let file = std::fs::File::open(path).map_err(|e| format!("open({path}): {e}"))?;
    let (_, bytes) = read_rpf9_body(&file, offset, limit).map_err(|e| e.to_string())?;
    let platform = or_io::container::rpf::rpf9_platform_of(std::path::Path::new(path))
        .unwrap_or(or_io::Platform::XboxSeries);
    let container = Sgd5File::open(&bytes, platform)
        .map_err(|e| format!("the SGD5 container at {offset:#X} does not read: {e}"))?;
    if let Some(name) = step {
        let program = gta6_step_program(&container, &name)?;
        println!("  step          {}", program.name);
        let stream = bytes.get(program.stream.clone());
        let inflated = stream.and_then(|stream| program.inflate(stream).ok());
        let inflated = inflated.ok_or("the program does not inflate")?;
        let stage = translate_gta6_compute_step(&inflated, &program.variables, hardware)?;
        return said_stage("compute", &stage, folder.as_deref(), &name);
    }
    if let Some(name) = post {
        let [(vertex, effect), (pixel, _)] = gta6_post_programs(&container, &name)?;
        println!("  pass          {} + {}", vertex.name, pixel.name);
        let inflated = |program: &Sgd5Program| {
            let stream = bytes.get(program.stream.clone())?;
            program.inflate(stream).ok()
        };
        let (Some(a), Some(b)) = (inflated(vertex), inflated(pixel)) else {
            return Err("a program does not inflate".to_string());
        };
        let tables = [&vertex.variables, &pixel.variables];
        let pass = translate_gta6_draw_step(&a, &b, tables, [effect, effect], hardware)?;
        said_stage("vertex", &pass.vertex, folder.as_deref(), &name)?;
        return said_stage("pixel", &pass.pixel, folder.as_deref(), &name);
    }
    let [(vertex, screen), (pixel, lit)] = gta6_frame_programs(&container, kind)?;
    println!("  pass          {} + {}", vertex.name, pixel.name);
    let inflated = |program: &Sgd5Program| {
        let stream = bytes.get(program.stream.clone())?;
        program.inflate(stream).ok()
    };
    let (Some(a), Some(b)) = (inflated(vertex), inflated(pixel)) else {
        return Err("a program does not inflate".to_string());
    };
    let started = std::time::Instant::now();
    let tables = [&vertex.variables, &pixel.variables];
    let lights = Lights::of(kind as u32, &LIT_KINDS);
    let pass = translate_gta6_frame_pass(&a, &b, tables, [screen, lit], &lights, hardware)
        .inspect_err(|_| {
            // What the pixel stage picks by a number, for the binding a refusal is about.
            let lowered = rdna_bind::native(&b)
                .ok()
                .and_then(|native| lighting::lower(&native, tables[1]).ok());
            for resource in lowered.iter().flat_map(|lowered| &lowered.resources) {
                if rdna_bind::place(resource) == rdna_bind::Place::Picked {
                    println!(
                        "  pixel: binding {} {:?} count {:?} at {:?}",
                        resource.binding, resource.kind, resource.count, resource.at
                    );
                }
            }
        })?;
    println!("  lighting      translated in {:?}", started.elapsed());
    for (word, stage) in [("vertex", &pass.vertex), ("pixel", &pass.pixel)] {
        said_stage(
            word,
            stage,
            folder.as_deref(),
            &format!("frame-pass-{kind}"),
        )?;
    }
    Ok(())
}

/// Print `stage`, the `word` stage of a pass: its size, what fills each binding and the places
/// its code reads of it; with a `folder`, its WGSL is written there as `stem`-`word`.wgsl.
fn said_stage(
    word: &str,
    stage: &Stage,
    folder: Option<&std::path::Path>,
    stem: &str,
) -> Result<(), String> {
    let (stores, branches) =
        or_gta6_shaders::rdna_bind::shading::stores_and_branches(&stage.module);
    println!(
        "  {word}: {stores} stores, {branches} branches, departs from the hardware by {:?}",
        stage.approximations
    );
    if let Some(folder) = folder {
        let text = or_gta6_shaders::rdna_bind::shading::wgsl(&stage.module)?;
        let file = folder.join(format!("{stem}-{word}.wgsl"));
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let reads = or_gta6_shaders::rdna_bind::shading::reads(&stage.module);
    for fed in &stage.feeds {
        let said = match &fed.feed {
            Feed::Zero(Some(hash)) => format!("noughts, the game's 0x{hash:08X}"),
            Feed::Stated(bytes) => format!("{} stated bytes", bytes.len()),
            other => format!("{other:?}"),
        };
        println!("    ({}, {}) {said}", fed.group, fed.binding);
        if let Some(reads) = reads.get(&(fed.group, fed.binding)) {
            let reads: Vec<&str> = reads.iter().map(String::as_str).collect();
            println!("      reads {}", reads.join(" "));
        }
    }
    Ok(())
}
