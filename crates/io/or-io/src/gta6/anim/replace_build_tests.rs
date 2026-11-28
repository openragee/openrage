//! Install-gated: the first animation of each clip dictionary of a sample of a build, replaced by
//! itself sampled at its own frames, decodes as read within the tolerance, keeps its DOFs and its
//! signature, and leaves every clip signature that held holding.
//!   `OPENRAGE_GTA6_KEYS`   the `gtavi_magic.dat` key snapshot (never committed)
//!   `OPENRAGE_GTA6_BUILD`  the build root holding `*.rpf` and `pack/*/*.rpf`

use super::*;

/// Clip dictionaries replaced from each archive of the build's root.
const BODIES: usize = 12;
/// The walk stops at this many seconds, whatever it has replaced.
const WALK: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Count {
    bodies: usize,
    replaced: usize,
    /// Replacements refused for a reason of their own, such as a block too large to grow.
    refused: Vec<String>,
    misses: Vec<String>,
}

fn replace_first(sections: Rpf9Sections, at: &str, c: &mut Count) {
    let read = match sections.form {
        Rpf9Form::StoredRsc8 { .. } => read_stored(&sections.virtual_section),
        Rpf9Form::BlockMapped => read(&sections.virtual_section),
    };
    let Ok(mut resource) = read else {
        return;
    };
    let first = (resource.sets.iter().enumerate()).find_map(|(s, set)| {
        (set.animations.iter())
            .position(|a| a.rate().is_some() && !a.dofs.is_empty())
            .map(|a| AnimAt {
                set: s,
                animation: a,
            })
    });
    let (RootKind::ClipDictionary, Some(place)) = (resource.root, first) else {
        return;
    };
    c.bodies += 1;
    let before = clip_signatures(&sections.virtual_section).unwrap_or_default();
    resource.sections = Some(Arc::new(sections));
    let animation = &resource.sets[place.set].animations[place.animation];
    let tracks = match tracks_of(animation, &frame_times(animation, animation.frames)) {
        Ok(tracks) => tracks,
        Err(e) => return c.refused.push(format!("{at}: {e}")),
    };
    let with = Replacement {
        frames: animation.frames,
        tracks,
        add_tracks: false,
        tolerance: REPLACE_TOLERANCE,
    };
    match replace_animation(&resource, place, &with) {
        Err(e) if e.to_string().contains("past the tolerance") => {
            c.misses.push(format!("{at}: {e}"));
        }
        Err(e) => c.refused.push(format!("{at}: {e}")),
        Ok((replaced, _)) => {
            let now = &replaced.sets[place.set].animations[place.animation];
            if now.dofs != animation.dofs || now.signature != animation.signature {
                c.misses
                    .push(format!("{at}: the DOFs or the signature changed"));
            }
            let out = &(replaced.sections.as_ref())
                .expect("sections")
                .virtual_section;
            let after = clip_signatures(out).unwrap_or_default();
            for (clip, (was, now)) in before.iter().zip(&after).enumerate() {
                if was.0 == was.1 && now.0 != now.1 {
                    c.misses
                        .push(format!("{at}: clip {clip} no longer holds its signature"));
                }
            }
            c.replaced += 1;
        }
    }
}

fn walk(
    file: &mut File,
    keys: &GtaViKeys,
    mount: &Gta6Mount,
    (depth, until): (usize, Instant),
    c: &mut Count,
) {
    let extras = mount.archive.entry_extras();
    for (entry, extra) in mount.archive.entries.iter().zip(&extras) {
        if c.bodies == BODIES || Instant::now() > until {
            return;
        }
        if entry.kind() == Some(Gta6Class::NestedArchive) {
            if depth < MAX_DEPTH {
                if let Ok(child) = mount.open_nested(&mut *file, entry, keys) {
                    walk(file, keys, &child, (depth + 1, until), c);
                }
            }
            continue;
        }
        let (None, Some(start), Some(row)) =
            (&entry.cipher, mount.absolute_start(entry), extra.nested)
        else {
            continue;
        };
        if !CLIP_FAMILY.contains(&row.resource_type)
            || row.stored_size() > CAP
            || !matches!(
                entry_chunks(&mount.archive, entry.index as usize),
                Ok(Some(_))
            )
        {
            continue;
        }
        let sections = read_rpf9_body(&mut *file, start + SLOT, CAP)
            .ok()
            .and_then(|(find, bytes)| Rpf9Sections::of(&find, &bytes));
        if let Some(sections) = sections {
            replace_first(sections, &format!("entry {}", entry.index), c);
        }
    }
}

#[test]
fn an_animation_of_the_build_replaced_by_itself_decodes_as_read() {
    let what = "GTA VI animations of a build replaced by themselves";
    let (Some(snapshot), Some(build)) = (env_path(GTA6_SNAPSHOT_ENV), env_path(BUILD_ENV)) else {
        skip_install(
            what,
            format_args!("set {GTA6_SNAPSHOT_ENV} and {BUILD_ENV}"),
        );
        return;
    };
    let keys = GtaViKeys::from_file(&snapshot).expect("the key snapshot parses");
    let until = Instant::now() + WALK;
    let mut total = Count::default();
    for path in build_archives(&build) {
        if Instant::now() > until {
            break;
        }
        let mut file = File::open(&path).expect("open the archive");
        let mount = Gta6Mount::open_root(&mut file, &keys).expect("the archive opens");
        let mut c = Count::default();
        walk(&mut file, &keys, &mount, (0, until), &mut c);
        total.bodies += c.bodies;
        total.replaced += c.replaced;
        total.refused.extend(c.refused);
        total.misses.extend(c.misses);
    }
    let c = total;
    println!(
        "{} clip dictionaries, {} replaced, {} refused: {:?}",
        c.bodies,
        c.replaced,
        c.refused.len(),
        &c.refused[..c.refused.len().min(5)]
    );
    assert!(
        c.misses.is_empty(),
        "{:?}",
        &c.misses[..c.misses.len().min(20)]
    );
    assert!(c.replaced > 0, "no animation of the sample was replaced");
}
