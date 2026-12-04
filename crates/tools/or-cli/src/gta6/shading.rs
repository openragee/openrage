//! `rpf scan-shading` and `rpf scan-effect-use`: a GTA VI model's shading passes translated as
//! the renderer is handed them, one effect's or those a range of an archive's models name.

use std::collections::BTreeSet;

use or_gta6_shaders::dxil::ShaderKind;
use or_gta6_shaders::rdna_bind::picks::picks;
use or_gta6_shaders::rdna_bind::shading::{sources, Feed, Source};
use or_gta6_shaders::rdna_bind::{self, Native};
use or_gta6_shaders::shading_pass::{
    drawing_pass, is_gta6_forward_pass, is_gta6_shading_pass, translate_gta6_shading, view_passes,
    Gta6ShadingPass,
};

fn native(container: &[u8]) -> Result<Native, String> {
    rdna_bind::native(container).map_err(|why| why.to_string())
}

/// `module` as HLSL, written as the Direct3D 12 backend has it written.
fn hlsl(module: &naga::Module) -> Result<String, String> {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(module)
        .map_err(|e| format!("{e:?}"))?;
    let options = naga::back::hlsl::Options {
        shader_model: naga::back::hlsl::ShaderModel::V5_1,
        fake_missing_bindings: true,
        ..Default::default()
    };
    let pipeline = naga::back::hlsl::PipelineOptions::default();
    let mut text = String::new();
    (naga::back::hlsl::Writer::new(&mut text, &options, &pipeline).write(module, &info, None))
        .map_err(|e| e.to_string())?;
    Ok(text)
}

/// `module` as the Metal shading language, written on a thread with a deep stack: the writer
/// recurses along a stage's expressions.
fn msl(module: &std::sync::Arc<naga::Module>) -> Result<String, String> {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let module = std::sync::Arc::clone(module);
    let write = move || {
        let info = Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .map_err(|e| format!("{e:?}"))?;
        let options = naga::back::msl::Options {
            lang_version: (3, 0),
            fake_missing_bindings: true,
            ..Default::default()
        };
        let pipeline = naga::back::msl::PipelineOptions::default();
        (naga::back::msl::write_string(&module, &info, &options, &pipeline))
            .map(|(text, _)| text)
            .map_err(|e| e.to_string())
    };
    (std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(write))
    .map_err(|e| e.to_string())?
    .join()
    .unwrap_or_else(|_| Err("the writer panicked".to_string()))
}

/// The expressions of `module` that load a texel of a texture.
fn texel_loads(module: &naga::Module) -> usize {
    let functions = (module.functions.iter().map(|(_, function)| function))
        .chain(module.entry_points.iter().map(|entry| &entry.function));
    functions
        .flat_map(|function| function.expressions.iter())
        .filter(|(_, expression)| matches!(expression, naga::Expression::ImageLoad { .. }))
        .count()
}

/// `rpf scan-shading`: one effect of the `SGD5` container at an offset, technique by technique:
/// the stages of its first pass and the targets its pixel program exports, then the pass that
/// shades a model (else its first forward pass) translated, with what fills each binding.
pub(crate) fn cmd_scan_shading(args: &[String]) -> Result<(), String> {
    use or_io::container::rpf::read_rpf9_body;
    use or_io::gta5::shaders::sgd5::Sgd5File;
    use or_io::gta6::hash::name_hash32;

    let (limit, mut args) = crate::rpf::split_limit(args)?;
    let wgsl = match args.iter().position(|a| a == "--wgsl") {
        Some(at) if at + 1 < args.len() => {
            let folder = args.remove(at + 1);
            args.remove(at);
            Some(std::path::PathBuf::from(folder))
        }
        _ => None,
    };
    // As the app binds for a hardware adapter: no stage is refused for its size.
    let hardware = if let Some(at) = args.iter().position(|a| a == "--hardware") {
        args.remove(at);
        true
    } else {
        false
    };
    let [path, offset, wanted] = args.as_slice() else {
        return Err(
            "usage: rpf scan-shading <archive.rpf> <offset> <effect or 0xhash> [--wgsl <folder>] [--hardware] [--limit <bytes>]"
                .to_string(),
        );
    };
    let offset = crate::rpf::parse_offset(offset)?;
    let file = std::fs::File::open(path).map_err(|e| format!("open({path}): {e}"))?;
    let (_, bytes) = read_rpf9_body(&file, offset, limit).map_err(|e| e.to_string())?;
    let platform = or_io::container::rpf::rpf9_platform_of(std::path::Path::new(path))
        .unwrap_or(or_io::Platform::XboxSeries);
    let container = Sgd5File::open(&bytes, platform)
        .map_err(|e| format!("the SGD5 container at {offset:#X} does not read: {e}"))?;
    let hash = wanted
        .strip_prefix("0x")
        .and_then(|hex| u32::from_str_radix(hex, 16).ok());
    let effect = (container.effects.iter())
        .find(|e| e.name == *wanted || Some(name_hash32(e.name.as_bytes())) == hash)
        .ok_or_else(|| format!("the container holds no effect {wanted}"))?;
    println!("  effect        {}", effect.name);
    for texture in &effect.parameters.resources {
        if texture.slot >= 256 {
            println!(
                "  parameter     code {:#04X} register {} name 0x{:08X} stated 0x{:08X}",
                texture.code, texture.slot, texture.name_hash, texture.semantic_hash
            );
        }
    }
    let shading = scan_techniques(&container, effect, &bytes);
    if shading.is_empty() {
        println!("  shading       no technique's first pass shades a model");
        return Ok(());
    }
    for (a, b, first, pixel) in shading {
        // By the numbers `rpf scan-rdna --program` takes.
        let number = |at: usize| container.programs.iter().position(|p| p.at == at);
        println!(
            "  pass          {} + {} (programs {:?} and {:?})",
            first.name,
            pixel.name,
            number(first.at),
            number(pixel.at)
        );
        if let (Ok(mesh), Ok(fragment)) = (native(&a), native(&b)) {
            let element = |e: &or_io::gta5::shaders::spirv_pack::SignatureElement| {
                format!(
                    "{}{}@{}/{}",
                    e.semantic, e.index, e.register, e.system_value
                )
            };
            let gives: Vec<String> = mesh.outputs.iter().map(element).collect();
            let takes: Vec<String> = fragment.inputs.iter().map(element).collect();
            let slots: Vec<(u8, u8)> = (fragment.program.inputs.iter())
                .map(|input| (input.slot, input.flags))
                .collect();
            println!("  mesh gives    {}", gives.join(" "));
            println!("  pixel takes   {}", takes.join(" "));
            println!("  pixel slots   {slots:?} (slot, flags)");
        }
        let started = std::time::Instant::now();
        let tables = [&first.variables, &pixel.variables];
        match translate_gta6_shading(&a, &b, tables, &effect.parameters, hardware) {
            Err(why) => report_untranslated_pass(&why, &a, &b, tables),
            Ok(pass) => report_translated_pass(
                &pass,
                started.elapsed(),
                wgsl.as_deref(),
                &effect.name,
                &first.name,
            )?,
        }
    }
    Ok(())
}

type ShadingPass<'a> = (
    Vec<u8>,
    Vec<u8>,
    &'a or_io::gta5::shaders::sgd5::Sgd5Program,
    &'a or_io::gta5::shaders::sgd5::Sgd5Program,
);

fn scan_techniques<'a>(
    container: &'a or_io::gta5::shaders::sgd5::Sgd5File,
    effect: &'a or_io::gta5::shaders::sgd5::Sgd5Effect,
    bytes: &[u8],
) -> Vec<ShadingPass<'a>> {
    use or_io::gta5::shaders::sgd5_pack::technique_programs;

    let mut shading: Vec<ShadingPass<'a>> = Vec::new();
    let mut forward = None;
    for technique in &effect.techniques {
        let Some((first, pixel)) = technique_programs(container, effect, &technique.name) else {
            println!("  {}: no pass of two programs", technique.name);
            continue;
        };
        let inflated = |program: &or_io::gta5::shaders::sgd5::Sgd5Program| {
            let stream = bytes.get(program.stream.clone())?;
            program.inflate(stream).ok()
        };
        let (Some(a), Some(b)) = (inflated(first), inflated(pixel)) else {
            println!("  {}: a program does not inflate", technique.name);
            continue;
        };
        let (kind, exports) = match (native(&a), native(&b)) {
            (Ok(a), Ok(b)) => (
                format!("{:?} + {:?}", a.program.kind, b.program.kind),
                format!("{:?}", picks(&b.program.words).exports),
            ),
            (a, b) => (
                format!("unread: {:?} {:?}", a.err(), b.err()),
                String::new(),
            ),
        };
        let is = is_gta6_shading_pass(&a, &b);
        println!(
            "  {}: {kind}, exports {exports}{}",
            technique.name,
            if is { ", shades a model" } else { "" }
        );
        for (word, prog_bytes, table) in [
            ("mesh", &a, &first.variables),
            ("pixel", &b, &pixel.variables),
        ] {
            let Ok(native) = native(prog_bytes) else {
                continue;
            };
            let mesh = native.program.kind == ShaderKind::Mesh;
            let filled = sources(&native.records, mesh, table, &effect.parameters);
            let game: BTreeSet<String> = (filled.iter().zip(&native.records))
                .filter_map(|(source, record)| match source {
                    Source::Game(hash) => Some(format!(
                        "{hash:08X}:{:?}/{}/{:#04X}",
                        record.class,
                        record.stride,
                        rdna_bind::named(table, record).map_or(0, |named| named.code)
                    )),
                    _ => None,
                })
                .collect();
            let game: Vec<&str> = game.iter().map(String::as_str).collect();
            println!("    {word} game {}", game.join(" "));
        }
        if is && shading.iter().all(|(_, _, seen, _)| seen.at != first.at) {
            shading.push((a, b, first, pixel));
        } else if !is && forward.is_none() && is_gta6_forward_pass(&a, &b) {
            forward = Some((a, b, first, pixel));
        }
    }
    // An effect no pass of which shades a model is drawn by its first forward pass, as the app has it.
    if shading.is_empty() {
        shading.extend(forward);
    }
    shading
}

fn report_untranslated_pass(
    why: &str,
    mesh_bytes: &[u8],
    pixel_bytes: &[u8],
    tables: [&or_io::gta5::shaders::sgd5::Sgd5Table; 2],
) {
    println!("  shading       not translated: {why}");
    for (word, container, table) in [
        ("mesh", mesh_bytes, tables[0]),
        ("pixel", pixel_bytes, tables[1]),
    ] {
        let Ok(native) = native(container) else {
            continue;
        };
        for record in &native.records {
            if record.class == rdna_bind::Class::RootConstants {
                println!(
                    "  {word}: the dwords of a draw are at user register {}",
                    record.root
                );
            }
        }
        let lowered = match rdna_bind::lower(&native, &BTreeSet::new()) {
            Err(why) => {
                println!("  {word}: not lowered: {why}");
                continue;
            }
            Ok(lowered) => lowered,
        };
        let kind = native.program.kind;
        let (stores, branches) =
            or_gta6_shaders::rdna_bind::shading::stores_and_branches(&lowered.module);
        println!("  {word}: {stores} stores, {branches} branches");
        for resource in &lowered.resources {
            let at = rdna_bind::numbered(rdna_bind::place(resource), kind);
            let join = rdna_bind::join(at, &native.records, table);
            println!(
                "  {word}: binding {} {:?} count {:?} at {:?}: {:?}",
                resource.binding,
                resource.kind,
                resource.count,
                resource.at,
                std::mem::discriminant(&join),
            );
            if let rdna_bind::Join::Named { record, named } = &join {
                println!(
                    "      is {:?} 0x{:08X} register {}, {} bytes an element",
                    record.class, named.name_hash, record.register, record.stride
                );
            }
            let index = resource.at.as_ref().and_then(|at| at.index.as_ref());
            if let Some(or_gta6_shaders::rdna::Index {
                source: or_gta6_shaders::rdna::IndexSource::Data { buffer, offset, .. },
                ..
            }) = index
            {
                let place = rdna_bind::Place::Table {
                    root: buffer.root,
                    offset: buffer.offset,
                };
                let joined =
                    rdna_bind::join(rdna_bind::numbered(place, kind), &native.records, table);
                if let rdna_bind::Join::Named { record, named } = joined {
                    let member = (table.constants.iter())
                        .filter(|c| c.cbuffer == Some(named.name_hash))
                        .filter(|c| u32::from(c.offset) <= *offset)
                        .max_by_key(|c| c.offset);
                    println!(
                        "      number at +{offset} of {:?} 0x{:08X} register {}, {} bytes: member {}",
                        record.class,
                        named.name_hash,
                        record.register,
                        named.buffer_size,
                        member.map_or("none".to_string(), |c| format!(
                            "0x{:08X} stated 0x{:08X} at +{} code {:#04X} count {}",
                            c.name_hash, c.semantic_hash, c.offset, c.code, c.count
                        )),
                    );
                }
            }
        }
    }
}

fn report_translated_pass(
    pass: &Gta6ShadingPass,
    elapsed: std::time::Duration,
    wgsl: Option<&std::path::Path>,
    effect_name: &str,
    first_name: &str,
) -> Result<(), String> {
    println!("  shading       translated in {elapsed:?}");
    let unfed = pass.linked.carried.iter().filter(|c| !c.fed).count();
    println!(
        "  linked        {} locations, {} components, {unfed} the mesh stage does not write, clip at {:?}",
        pass.linked.locations,
        pass.linked.carried.len(),
        pass.linked.clip
    );
    for (word, stage) in [("mesh", &pass.mesh), ("pixel", &pass.pixel)] {
        let globals = stage.module.global_variables.iter();
        let buffers = globals.filter(|(_, global)| {
            global.space == naga::AddressSpace::Uniform && global.binding.is_some()
        });
        println!(
            "  {word}: binds {} constant buffers, loads texels at {} places, departs from the hardware by {:?}",
            buffers.count(),
            texel_loads(&stage.module),
            stage.approximations
        );
        println!(
            "  {word}: textures {:X?}, streams {:?}",
            stage.textures, stage.streams
        );
        let (stores, branches) =
            or_gta6_shaders::rdna_bind::shading::stores_and_branches(&stage.module);
        println!("  {word}: {stores} stores, {branches} branches");
        if let Some(folder) = wgsl {
            let text = or_gta6_shaders::rdna_bind::shading::wgsl(&stage.module)?;
            let file = folder.join(format!("{effect_name}-{first_name}-{word}.wgsl"));
            std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
            let written = [("hlsl", hlsl(&stage.module)), ("metal", msl(&stage.module))];
            for (language, text) in written {
                match text {
                    Ok(text) => {
                        let _ = std::fs::write(file.with_extension(language), text);
                    }
                    Err(why) => println!("  {word}: not written as {language}: {why}"),
                }
            }
        }
        let reads = or_gta6_shaders::rdna_bind::shading::reads(&stage.module);
        for fed in &stage.feeds {
            let said = match &fed.feed {
                Feed::View(layout) | Feed::Material(layout) => format!(
                    "{} {} bytes, {} variables",
                    if matches!(fed.feed, Feed::View(_)) {
                        "view"
                    } else {
                        "material"
                    },
                    layout.size,
                    layout.variables.len()
                ),
                Feed::Zero(Some(hash)) => format!("noughts, the game's 0x{hash:08X}"),
                other => format!("{other:?}"),
            };
            println!(
                "    ({}, {}) {said}{}",
                fed.group,
                fed.binding,
                fed.header
                    .map_or(String::new(), |h| format!(", header {h}"))
            );
            if let Some(reads) = reads.get(&(fed.group, fed.binding)) {
                let reads: Vec<&str> = reads.iter().map(String::as_str).collect();
                println!("      reads {}", reads.join(" "));
            }
        }
        let counted =
            or_gta6_shaders::rdna_bind::shading::loops_count_to(&stage.module, &stage.feeds);
        println!("  {word}: loops count to {counted:08X?}");
    }
    Ok(())
}

/// The workers a census runs side by side.
const WORKERS: usize = 8;

/// `each` over `items` on [`WORKERS`] threads, the results in the items' order.
fn side_by_side<T: Sync, R: Send>(items: &[T], each: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS.min(items.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(at) else {
                            return mine;
                        };
                        mine.push((at, each(item)));
                    }
                })
            })
            .collect();
        (workers.into_iter())
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    });
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, result)| result).collect()
}

/// Whether an effect's own passes draw a model, as the editor decides it.
enum Verdict {
    Draws(Vec<Gta6ShadingPass>),
    /// The first refusal of a pass that writes the deferred targets.
    Refused(String),
    /// No technique's first pass writes them: what its first mesh pass writes instead.
    NoDeferredPass(String),
}

/// One drawable of a census: the effect and the vertex data's table of streams of each geometry
/// of its first level that reads.
type Named = Vec<(u32, Vec<u8>)>;

/// A census's drawable as the line a file keeps it by: its offset, then each geometry's effect
/// and table of streams.
fn line_to_keep((at, named): &(u64, Named)) -> String {
    let geometries: Vec<String> = (named.iter())
        .map(|(effect, table)| {
            let table: String = table.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("{effect:08x}:{table}")
        })
        .collect();
    format!("{at:x} {}\n", geometries.join(" "))
}

/// The drawable a kept line states.
fn kept_line(line: &str) -> Option<(u64, Named)> {
    let mut words = line.split(' ');
    let at = u64::from_str_radix(words.next()?, 16).ok()?;
    let named = words
        .map(|word| {
            let (effect, table) = word.split_once(':')?;
            if table.len() % 2 != 0 {
                return None;
            }
            let bytes = (0..table.len() / 2)
                .map(|i| u8::from_str_radix(table.get(2 * i..2 * i + 2)?, 16).ok())
                .collect::<Option<Vec<u8>>>()?;
            Some((u32::from_str_radix(effect, 16).ok()?, bytes))
        })
        .collect::<Option<Named>>()?;
    Some((at, named))
}

/// The drawables of the model bodies a scan of a range of an archive finds, each n-th, read side by
/// side: those with a geometry that reads.
fn census(
    path: &str,
    range: std::ops::Range<u64>,
    every: u64,
    limit: u64,
) -> Result<Vec<(u64, Named)>, String> {
    use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9Content, Rpf9Role, Rpf9Scan};
    use or_io::gta6::headerless::{read, Drawable, Entry, Resource};

    let cancel = crate::jobs::on_interrupt();
    let open_file = || std::fs::File::open(path).map_err(|e| format!("open({path}): {e}"));
    let mut rows = Vec::new();
    let mut seen = 0u64;
    for find in Rpf9Scan::new(open_file()?, range).map_err(|e| e.to_string())? {
        if cancel.is_set() {
            return Err("cancelled".to_string());
        }
        let find = find.map_err(|e| e.to_string())?;
        let Rpf9BodyKind::Zlib(run) = find.kind else {
            continue;
        };
        let (Rpf9Content::ResourceShaped, Some(resource), Some(signature)) =
            (run.content, run.resource, run.signature)
        else {
            continue;
        };
        let model = matches!(
            signature.role(),
            Some(Rpf9Role::Drawable | Rpf9Role::DrawableWithBound | Rpf9Role::Dictionary)
        );
        if model {
            seen += 1;
            if (seen - 1).is_multiple_of(every) {
                rows.push((find.offset, resource, signature));
            }
        }
    }
    let named = |drawable: &Drawable| -> Named {
        let level = drawable.levels.iter().flatten().find(|l| !l.is_empty());
        (level.into_iter().flatten())
            .flat_map(|model| model.geometries.iter().flatten())
            .filter(|geometry| geometry.positions.is_ok())
            .filter_map(|geometry| {
                let shader = drawable.shaders.get(usize::from(geometry.shader))?;
                let table = geometry.vertex_data.get(..4 * 23).unwrap_or_default();
                Some((shader.name_hash, table.to_vec()))
            })
            .collect()
    };
    // ⚠ A file handle holds one position, so each read opens its own: reads side by side
    // through one handle get each other's bytes.
    let opened = side_by_side(&rows, |(at, resource, signature)| -> Vec<(u64, Named)> {
        if cancel.is_set() {
            return Vec::new();
        }
        let Ok((_, bytes)) = open_file()
            .and_then(|file| read_rpf9_body(file, *at, limit).map_err(|e| e.to_string()))
        else {
            return Vec::new();
        };
        let (virtual_section, physical) = resource.sections(&bytes);
        match read(*signature, virtual_section, Some(physical)) {
            Ok(Resource::Drawable(d)) => vec![(*at, named(&d))],
            Ok(Resource::DrawableWithBound(r)) => vec![(*at, named(&r.drawable))],
            Ok(Resource::Dictionary(dict)) => (dict.entries.iter())
                .filter_map(|(_, entry)| match entry {
                    Ok(Entry::Drawable(d)) => Some((*at, named(d))),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    });
    println!(
        "  scan          {} of {seen} model bodies opened (every {every})",
        rows.len()
    );
    Ok((opened.into_iter().flatten())
        .filter(|(_, named)| !named.is_empty())
        .collect())
}

/// `rpf scan-effect-use`: the drawables of an archive, or each n-th, by the effects their
/// geometries name, against what each effect's own passes are to the editor.
pub(crate) fn cmd_scan_effect_use(args: &[String]) -> Result<(), String> {
    use or_io::container::rpf::read_rpf9_body;
    use or_io::gta5::shaders::sgd5::Sgd5File;
    use or_io::gta6::hash::name_hash32;
    use std::collections::BTreeMap;

    let (limit, args) = crate::rpf::split_limit(args)?;
    let (from, args) = crate::rpf::split_offset_flag(&args, "--from")?;
    let (to, args) = crate::rpf::split_offset_flag(&args, "--to")?;
    let (every, mut args) = crate::rpf::split_offset_flag(&args, "--every")?;
    let kept = match args.iter().position(|a| a == "--drawables") {
        Some(at) if at + 1 < args.len() => {
            let file = args.remove(at + 1);
            args.remove(at);
            Some(file)
        }
        _ => None,
    };
    let [path, effects, offset] = args.as_slice() else {
        return Err(
            "usage: rpf scan-effect-use <archive.rpf> <shaders.rpf> <offset> [--from <offset>] [--to <offset>] [--every <n>] [--drawables <file>] [--limit <bytes>]"
                .to_string(),
        );
    };
    let every = every.unwrap_or(1).max(1);
    let offset = crate::rpf::parse_offset(offset)?;
    let drawables = match kept.as_deref().map(std::fs::read_to_string) {
        Some(Ok(text)) => text.lines().filter_map(kept_line).collect(),
        _ => {
            let drawables = census(
                path,
                from.unwrap_or(0)..to.unwrap_or(u64::MAX),
                every,
                limit,
            )?;
            if let Some(kept) = &kept {
                let text: String = drawables.iter().map(line_to_keep).collect();
                std::fs::write(kept, text).map_err(|e| format!("write({kept}): {e}"))?;
            }
            drawables
        }
    };
    println!(
        "  census        {} drawables with a geometry that reads",
        drawables.len()
    );

    let source = std::fs::File::open(effects).map_err(|e| format!("open({effects}): {e}"))?;
    let (_, bytes) = read_rpf9_body(&source, offset, limit).map_err(|e| e.to_string())?;
    let platform = or_io::container::rpf::rpf9_platform_of(std::path::Path::new(effects))
        .unwrap_or(or_io::Platform::XboxSeries);
    let container = Sgd5File::open(&bytes, platform)
        .map_err(|e| format!("the SGD5 container at {offset:#X} does not read: {e}"))?;
    let mut used: BTreeMap<u32, (u64, u64)> = BTreeMap::new();
    for (_, named) in &drawables {
        let mut effects: Vec<u32> = named.iter().map(|(effect, _)| *effect).collect();
        for effect in &effects {
            used.entry(*effect).or_default().1 += 1;
        }
        effects.sort_unstable();
        effects.dedup();
        for effect in effects {
            used.entry(effect).or_default().0 += 1;
        }
    }
    let hashes: Vec<u32> = used.keys().copied().collect();
    let cancel = crate::jobs::on_interrupt();
    let verdicts = side_by_side(&hashes, |hash| {
        let Some(effect) =
            (container.effects.iter()).find(|e| name_hash32(e.name.as_bytes()) == *hash)
        else {
            return (
                format!("0x{hash:08X}"),
                Verdict::Refused("the container holds no such effect".to_string()),
            );
        };
        let inflated = |program: &or_io::gta5::shaders::sgd5::Sgd5Program| {
            program.inflate(bytes.get(program.stream.clone())?).ok()
        };
        let (mut passes, mut refused, mut other) = (Vec::new(), None, None);
        let mut seen = BTreeSet::new();
        for (first, pixel) in view_passes(&container, effect) {
            if cancel.is_set() || !seen.insert(first.at) {
                continue;
            }
            let (Some(a), Some(b)) = (inflated(first), inflated(pixel)) else {
                continue;
            };
            if is_gta6_shading_pass(&a, &b) {
                let tables = [&first.variables, &pixel.variables];
                // A translation that panics is a refusal of its own, and the census goes on.
                let translated = std::panic::catch_unwind(|| {
                    translate_gta6_shading(&a, &b, tables, &effect.parameters, false)
                });
                match translated {
                    Ok(Ok(pass)) => passes.push(pass),
                    Ok(Err(why)) => refused = refused.or(Some(why)),
                    Err(_) => {
                        let why = format!("the translation of {} panicked", first.name);
                        refused = refused.or(Some(why));
                    }
                }
            } else if let (Ok(a), Ok(b)) = (native(&a), native(&b)) {
                if a.program.kind == ShaderKind::Mesh && other.is_none() {
                    let mut targets: Vec<(u8, u8)> = picks(&b.program.words).exports;
                    targets.dedup();
                    other = Some(format!(
                        "its mesh pass {} + {} writes (target, mask) {targets:?}",
                        first.name, pixel.name
                    ));
                }
            }
        }
        let verdict = match (passes.is_empty(), refused, other) {
            (false, ..) => Verdict::Draws(passes),
            (true, Some(why), _) => Verdict::Refused(why),
            (true, None, Some(other)) => Verdict::NoDeferredPass(other),
            (true, None, None) => Verdict::NoDeferredPass("it has no mesh pass".to_string()),
        };
        (effect.name.clone(), verdict)
    });
    let verdicts: BTreeMap<u32, (String, Verdict)> = hashes.iter().copied().zip(verdicts).collect();
    let draws = |effect: u32, table: &[u8]| match verdicts.get(&effect) {
        Some((_, Verdict::Draws(passes))) => drawing_pass(passes, table).is_some(),
        _ => false,
    };
    let mut drawn: BTreeMap<u32, u64> = BTreeMap::new();
    let (mut whole, mut partly, mut geometries, mut all) = (0u64, 0u64, 0u64, 0u64);
    let mut first_of: BTreeMap<Vec<u32>, u64> = BTreeMap::new();
    for (at, named) in &drawables {
        let mut count = 0;
        for (effect, table) in named {
            if draws(*effect, table) {
                count += 1;
                *drawn.entry(*effect).or_default() += 1;
            }
        }
        all += named.len() as u64;
        geometries += count as u64;
        whole += u64::from(count == named.len());
        partly += u64::from(count > 0 && count < named.len());
        let mut effects: Vec<u32> = named.iter().map(|(effect, _)| *effect).collect();
        effects.sort_unstable();
        effects.dedup();
        first_of.entry(effects).or_insert(*at);
    }
    println!(
        "  bound         {whole} of {} drawables draw every geometry by its effect's own passes, {partly} more draw some; {geometries} of {all} geometries",
        drawables.len()
    );
    let mut ranked: Vec<(u32, (u64, u64))> = used.into_iter().collect();
    ranked.sort_by_key(|(_, (drawables, _))| std::cmp::Reverse(*drawables));
    let mut reasons: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for (hash, (drawables, geometries)) in &ranked {
        let (name, verdict) = &verdicts[hash];
        let said = match verdict {
            Verdict::Draws(passes) => format!("draws by {} passes", passes.len()),
            Verdict::Refused(why) => format!("refused: {why}"),
            Verdict::NoDeferredPass(why) => format!("no deferred pass: {why}"),
        };
        let reason = match verdict {
            Verdict::Draws(_) => None,
            Verdict::Refused(why) => Some(format!("refused: {why}")),
            Verdict::NoDeferredPass(_) => Some("no deferred pass".to_string()),
        };
        if let Some(reason) = reason {
            let reason = reasons.entry(reason).or_default();
            reason.0 += 1;
            reason.1 += geometries;
        }
        // A drawable that names this effect and no other, else the first that names it.
        let sample = (first_of.iter())
            .find(|(effects, _)| effects.as_slice() == [*hash])
            .or_else(|| first_of.iter().find(|(effects, _)| effects.contains(hash)))
            .map_or(String::new(), |(_, at)| format!(", at {at:#X}"));
        println!(
            "  {name}: {drawables} drawables, {} of {geometries} geometries drawn, {said}{sample}",
            drawn.get(hash).copied().unwrap_or(0)
        );
    }
    println!("  reasons       by effects and geometries");
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_by_key(|(_, (_, geometries))| std::cmp::Reverse(*geometries));
    for (reason, (effects, geometries)) in reasons {
        println!("  {effects} effects, {geometries} geometries: {reason}");
    }
    Ok(())
}
