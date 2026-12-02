//! Every value GTA VI's motion reader reads of a motion dictionary's motions, a line each: time
//! warps, weight lists, parameters, and each group's curve and range object with its grids.

use or_io::gta6::anim::{ArrayHead, Grid, Motion, Typed};

use super::*;

/// One scrolled list of every motion's values, made once for the resource.
pub(super) fn draw(ui: &mut egui::Ui, doc_id: DocumentId, resource: &std::sync::Arc<AnimResource>) {
    draw_lines(
        ui,
        ("gta6_anim_motion_lines", doc_id),
        resource,
        |resource| resource.motions.iter().flat_map(lines).collect(),
    );
}

fn points(points: &[[f32; 2]]) -> String {
    let shown: Vec<String> = points.iter().map(|[x, y]| format!("({x}, {y})")).collect();
    shown.join(" ")
}

fn hashes(words: &[u32]) -> String {
    let shown: Vec<String> = words.iter().map(|h| named(*h)).collect();
    format!("[{}]", shown.join(", "))
}

/// An array head as stated: its pointer, count of capacity and last word.
fn array_head(h: &ArrayHead) -> String {
    format!(
        "{{{:#X}, {} / {}, {:#X}}}",
        h.pointer, h.count, h.capacity, h.word
    )
}

/// Grid `index` of group `group`: its two words, its cell ranges, its bounds, cell sizes and inverses.
fn grid(group: usize, index: usize, grid: &Grid) -> String {
    tr!(
        "Group {group}, grid {index}: words {words}, cells {cells}, bounds {bounds}, cell sizes {sizes}, inverses {inverses}",
        group = group,
        index = index,
        words = format!("{:?}", grid.words),
        cells = format!("{:?}", grid.cells),
        bounds = format!("{:?}", &grid.floats[..6]),
        sizes = format!("{:?}", &grid.floats[6..9]),
        inverses = format!("{:?}", &grid.floats[9..]),
    )
}

/// The lines of group `group`'s typed object `typed`.
fn typed_lines(group: usize, typed: &Typed, out: &mut Vec<String>) {
    match typed {
        Typed::Constants(values) => out.push(tr!(
            "Group {group}, constants: {values}",
            group = group,
            values = format!("{values:?}")
        )),
        Typed::PhaseCurves(curves) => {
            for (i, c) in curves.iter().enumerate() {
                out.push(tr!(
                    "Group {group}, phase curve {index}: points {points}, x from {x0} to {x1}, y1 {y1}, {cycles} cycles",
                    group = group,
                    index = i,
                    points = points(&c.points),
                    x0 = c.x0,
                    x1 = c.x1,
                    y1 = c.y1,
                    cycles = c.cycles,
                ));
            }
        }
        Typed::Range {
            lo,
            hi,
            hashes: words,
            bounds,
        } => {
            let bounds: Vec<String> = (bounds.iter())
                .map(|(h, v)| format!("{} {v}", named(*h)))
                .collect();
            out.push(tr!(
                "Group {group}, range {lo} to {hi}: hashes {hashes}, bounds {bounds}",
                group = group,
                lo = lo,
                hi = hi,
                hashes = hashes(words),
                bounds = bounds.join(", "),
            ));
        }
        Typed::Lists {
            head,
            lists,
            hashes: words,
        } => {
            out.push(tr!(
                "Group {group}, lists {lists}, hashes {hashes}",
                group = group,
                lists = format!("{lists:08X?}"),
                hashes = hashes(words),
            ));
            out.push(tr!(
                "Group {group}, array at 0x10 {head}",
                group = group,
                head = array_head(head),
            ));
        }
        Typed::Table(database) => out.push(grid(group, 0, &database.grid)),
        Typed::Rows(database) => {
            out.extend((database.grids.iter().enumerate()).map(|(i, g)| grid(group, i, g)));
            out.push(tr!(
                "Group {group}, database bounds {bounds}, hash at 0x80 {hash}, weight lists {lists}",
                group = group,
                bounds = format!("{:?}", database.bounds),
                hash = named(database.hash),
                lists = database.lists,
            ));
        }
        Typed::Simplices(database) => {
            // The grid the corners lie over is listed after the tables' grids.
            let grids = database.grids.iter().chain([&database.grid]);
            out.extend(grids.enumerate().map(|(i, g)| grid(group, i, g)));
            for (i, words) in database.simplices.iter().enumerate() {
                out.push(tr!(
                    "Group {group}, simplex {index}: {words}",
                    group = group,
                    index = i,
                    words = format!("{words:?}"),
                ));
            }
            out.push(tr!(
                "Group {group}, column ranges {ranges}, weight lists {lists}",
                group = group,
                ranges = format!("{:?}", database.ranges),
                lists = database.lists,
            ));
        }
    }
}

/// `motion`'s name, then a line for each value its reader reads that the rows above count.
fn lines(motion: &Motion) -> Vec<String> {
    let mut out = vec![motion.name.clone()];
    for (i, w) in motion.time_warps.iter().enumerate() {
        out.push(tr!(
            "Time warp {index}: a {a}, b {b}, points {points}",
            index = i,
            a = w.a,
            b = w.b,
            points = points(&w.points),
        ));
    }
    for (i, list) in motion.weight_lists.iter().enumerate() {
        let weights: Vec<String> = (list.iter())
            .map(|w| format!("#{} ({}, {})", w.clip, w.values[0], w.values[1]))
            .collect();
        out.push(tr!(
            "Weight list {index}: {weights}",
            index = i,
            weights = weights.join(" "),
        ));
    }
    for p in &motion.parameters {
        out.push(tr!(
            "Parameter {name}: words {words}, word {word}, from {min} to {max}",
            name = named(p.hash),
            words = format!("{:?}", p.words),
            word = format!("{:#010X}", p.word),
            min = p.min,
            max = p.max,
        ));
    }
    for (c, items) in motion.parameter_items.iter().enumerate() {
        for (i, item) in items.iter().enumerate() {
            out.push(tr!(
                "Clip {clip}, parameter {index}: points {points}, floats {floats}",
                clip = c,
                index = i,
                points = points(&item.points),
                floats = format!("{:?}", item.floats),
            ));
        }
    }
    if !motion.parameter_objects.is_empty() {
        let types: Vec<u32> = motion
            .parameter_objects
            .iter()
            .map(|o| o.kind.raw())
            .collect();
        out.push(tr!(
            "Parameter objects, by type: {types}",
            types = format!("{types:?}")
        ));
    }
    for (i, o) in motion.parameter_objects.iter().enumerate() {
        out.push(tr!(
            "Parameter object {index} of type {kind}: arrays at 0x10 {first} and 0x20 {second}",
            index = i,
            kind = o.kind,
            first = array_head(&o.heads[0]),
            second = array_head(&o.heads[1]),
        ));
        if let Some((lists, words)) = &o.lists {
            out.push(tr!(
                "Parameter object {index}, lists {lists}, hashes {hashes}",
                index = i,
                lists = format!("{lists:08X?}"),
                hashes = hashes(words),
            ));
        }
    }
    for (g, group) in motion.groups.iter().enumerate() {
        typed_lines(g, &group.curve, &mut out);
        typed_lines(g, &group.range, &mut out);
    }
    out
}
