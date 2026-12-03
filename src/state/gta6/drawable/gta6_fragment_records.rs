//! What the inspector says of the records a GTA VI fragment's root points at besides its physics
//! level: each record's content, or why it is not read.

use or_io::gta6::headerless::Fragment;

/// A line for each record of `f` that was read or refused, and one for its wheels.
pub(in crate::state) fn record_lines(f: &Fragment, lines: &mut Vec<String>) {
    if let Some(glass) = &f.vehicle_glass {
        lines.push(match glass {
            Ok(g) => tr_n!(
                "{count} vehicle glass window at 0xF0: a child of the fragment with its shattermap.",
                "{count} vehicle glass windows at 0xF0: each a child of the fragment with its shattermap.",
                g.windows.len()
            ),
            Err(e) => tr!("Its vehicle glass at 0xF0 is not read: {why}", why = e),
        });
    }
    match &f.panes {
        Some(Ok(panes)) => {
            lines.push(tr_n!(
                "{count} glass pane at 0x98, outlined at its owner group's bone while Collision is on.",
                "{count} glass panes at 0x98, each outlined at its owner group's bone while Collision is on.",
                panes.len()
            ));
            let unread = panes.iter().filter(|p| p.owner.is_none()).count();
            if unread > 0 {
                lines.push(tr_n!(
                    "{count} glass pane shares its owner word with its outlines' data, so its group is not read and it is not drawn.",
                    "{count} glass panes share their owner word with their outlines' data, so their groups are not read and they are not drawn.",
                    unread
                ));
            }
        }
        Some(Err(e)) => lines.push(tr!("Its glass panes at 0x98 are not read: {why}", why = e)),
        None => {}
    }
    if !f.wheels.is_empty() {
        lines.push(tr_n!(
            "{count} wheel: a group on a wheel bone, drawn by the drawable's geometry skinned to that bone, its collider its first child's bound.",
            "{count} wheels: groups on wheel bones, each drawn by the drawable's geometry skinned to its bone, its collider its first child's bound.",
            f.wheels.len()
        ));
    }
    if let Some(pairs) = &f.self_collision {
        lines.push(match pairs {
            Ok(p) => tr_n!(
                "{count} pair of groups at 0x58, as GTA V's self-collision pairs.",
                "{count} pairs of groups at 0x58, as GTA V's self-collision pairs.",
                p.len()
            ),
            Err(e) => tr!("Its group pairs at 0x58 are not read: {why}", why = e),
        });
    }
    if let Some(links) = &f.group_links {
        lines.push(match links {
            Ok(l) => tr_n!(
                "{count} link of two groups at 0x50, with a value whose meaning is not known.",
                "{count} links of two groups at 0x50, each with a value whose meaning is not known.",
                l.links.len()
            ),
            Err(e) => tr!("Its group links at 0x50 are not read: {why}", why = e),
        });
    }
    if let Some(lattice) = &f.lattice {
        lines.push(match lattice {
            Ok(l) => tr!(
                "Its lattice at 0xA0: {cells} hexahedral cells over {vertices} vertices, each boxed by its corners and naming the cells across its faces; what it deforms and its other arrays are not known.",
                cells = l.cells.len(),
                vertices = l.vertices.len(),
            ),
            Err(e) => tr!("Its lattice at 0xA0 is not read: {why}", why = e),
        });
    }
}
