//! A GTA VI `SGD5` effect container opened read-only, as GTA V's `.fxc` opens: the lines its
//! reader reads, its banks and programs, then each effect's programs, techniques, passes and tables.

use std::collections::HashMap;
use std::path::Path;

use or_io::gta5::shaders::sgd5::{Sgd5Effect, Sgd5File, Sgd5Table, BANKS};

use crate::state::document::DocPayload;

/// The container in `bytes` as its lines; the job its row starts learns its effects for the
/// drawables' shaders.
pub(in crate::state) fn payload(
    path: &Path,
    platform: or_io::Platform,
    bytes: &[u8],
) -> Result<DocPayload, String> {
    let file = Sgd5File::open(bytes, platform)
        .map_err(|e| tr!("GTA VI's SGD5 reader does not read this body: {e}", e = e))?;
    let text = lines(&file).join("\n");
    Ok(crate::state::document_io::text_payload(
        path,
        text.into_bytes(),
    ))
}

fn or_unknown<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "?".to_string(), |v| v.to_string())
}

/// The head, each bank, each piece not on disk and each program, then every effect.
fn lines(file: &Sgd5File) -> Vec<String> {
    let g = &file.globals;
    let mut lines = vec![tr!(
        "A GTA VI SGD5 effect container: head word {word}, {layouts} head layouts and a global table of {resources} resources and {constants} constants. It is read-only, as GTA V's effects are, so Save As writes a copy of the stored body.",
        word = format!("{:#018X}", file.head_word),
        layouts = file.layouts.len(),
        resources = g.resources.len(),
        constants = g.constants.len(),
    )];
    let mut names = HashMap::new();
    let mut located = [0usize; BANKS];
    for p in &file.programs {
        let Some(bank) = p.bank else { continue };
        if let Some(count) = located.get_mut(bank) {
            *count += 1;
        }
        if let Some(index) = p.index {
            names.insert((bank, index), p.name.as_str());
        }
    }
    for (bank, (count, read)) in file.bank_counts.iter().zip(located).enumerate() {
        lines.push(tr!(
            "Bank {bank}: {count} programs stated, {read} read.",
            bank = bank,
            count = or_unknown(*count),
            read = read,
        ));
    }
    for gap in &file.gaps {
        let from = format!("+{:#X}", gap.from);
        lines.push(match gap.resume {
            Some(at) => tr!(
                "A piece of the file a download has not delivered starts at {from}; the read resumes at {at}.",
                from = from,
                at = format!("+{at:#X}"),
            ),
            None => tr!(
                "A piece of the file a download has not delivered starts at {from}; nothing after it is read.",
                from = from,
            ),
        });
    }
    lines.push(tr!(
        "Programs: {count} read, each a raw DEFLATE stream. None is translated here: a drawable drawn Shaded with one of these effects names why its programs are refused.",
        count = file.programs.len(),
    ));
    for p in &file.programs {
        lines.push(tr!(
            "Program {name}: bank {bank}, index {index}, kind {kind}, key {key}, a stream of {stream} bytes that inflates to {inflated}.",
            name = p.name,
            bank = or_unknown(p.bank),
            index = or_unknown(p.index),
            kind = p.kind,
            key = format!("{:016X}", p.key),
            stream = p.stream.len(),
            inflated = p.inflated_len,
        ));
    }
    lines.push(match file.effect_count {
        Some(count) => tr!("Effects: {count}.", count = count),
        None => tr!(
            "Effects: {count} read after the last piece not delivered; the count is not on disk.",
            count = file.effects.len(),
        ),
    });
    for e in &file.effects {
        effect_lines(e, &names, &mut lines);
    }
    lines
}

fn effect_lines(e: &Sgd5Effect, names: &HashMap<(usize, u32), &str>, lines: &mut Vec<String>) {
    let [rasterizer, depth, blend, sampler] = e.state_counts;
    lines.push(String::new());
    lines.push(tr!(
        "Effect {name} at {at}, word {word}: rasterizer, depth-stencil, blend and sampler states {rasterizer}, {depth}, {blend} and {sampler}.",
        name = e.name,
        at = format!("+{:#X}", e.at),
        word = format!("{:#010X}", e.word),
        rasterizer = rasterizer,
        depth = depth,
        blend = blend,
        sampler = sampler,
    ));
    for (bank, list) in e.programs.iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        let programs: Vec<String> = (list.iter())
            .map(|i| {
                names
                    .get(&(bank, *i))
                    .map_or_else(|| format!("#{i}"), |n| n.to_string())
            })
            .collect();
        let line = tr!(
            "Bank {bank}: {programs}.",
            bank = bank,
            programs = programs.join(", ")
        );
        lines.push(format!("  {line}"));
    }
    for t in &e.techniques {
        let line = tr!(
            "Technique {name}: {passes} passes, flag {flag}.",
            name = t.name,
            passes = t.passes,
            flag = u8::from(t.flag),
        );
        lines.push(format!("  {line}"));
    }
    for (i, p) in e.passes.iter().enumerate() {
        let programs: Vec<String> = p.programs.iter().map(u8::to_string).collect();
        let [resources, unordered, _, buffers] =
            (e.bound.get(i)).map_or([0; 4], |b| b.lists.each_ref().map(Vec::len));
        let line = tr!(
            "Pass {name}: programs {programs}; it binds {resources} shader resources, {unordered} unordered-access resources and {buffers} constant buffers.",
            name = p.name,
            programs = programs.join(" "),
            resources = resources,
            unordered = unordered,
            buffers = buffers,
        );
        lines.push(format!("  {line}"));
    }
    let (parameters, second) = (&e.parameters, &e.second);
    let head = tr!(
        "Parameters: {resources} resources, {constants} constants and {annotations} annotations.",
        resources = parameters.resources.len(),
        constants = parameters.constants.len(),
        annotations = parameters.annotations.len(),
    );
    table_lines(&head, parameters, lines);
    let head = tr!(
        "Second table: {resources} resources, {constants} constants and {annotations} annotations.",
        resources = second.resources.len(),
        constants = second.constants.len(),
        annotations = second.annotations.len(),
    );
    table_lines(&head, second, lines);
    let line = tr!(
        "Layouts: {inline} of its own and {references} references to head layouts.",
        inline = e.layouts.len(),
        references = e.layout_refs.len(),
    );
    lines.push(format!("  {line}"));
}

/// A table's records, each by its name where its pool holds it, else its hash.
fn table_lines(head: &str, t: &Sgd5Table, lines: &mut Vec<String>) {
    lines.push(format!("  {head}"));
    let name =
        |hash: u32| (t.name_of(hash)).map_or_else(|| format!("hash_{hash:08X}"), str::to_string);
    for r in &t.resources {
        let line = tr!(
            "Resource {name}: semantic {semantic}, type {code}, flags {flags}, slot {slot}, members {members}, size {size}.",
            name = name(r.name_hash),
            semantic = format!("{:08X}", r.semantic_hash),
            code = format!("{:#04X}", r.code),
            flags = format!("{:#04X}", r.flags),
            slot = r.slot,
            members = r.members,
            size = r.buffer_size,
        );
        lines.push(format!("    {line}"));
    }
    for c in &t.constants {
        let default = (c.default.as_ref()).map_or_else(
            || "-".to_string(),
            |words| {
                let words: Vec<String> = words.iter().map(|w| format!("{w:08X}")).collect();
                words.join(" ")
            },
        );
        let line = tr!(
            "Constant {name}: semantic {semantic}, type {code}, count {count}, offset {offset}, default {default}.",
            name = name(c.name_hash),
            semantic = format!("{:08X}", c.semantic_hash),
            code = format!("{:#04X}", c.code),
            count = c.count,
            offset = c.offset,
            default = default,
        );
        lines.push(format!("    {line}"));
    }
}
