//! A GTA VI weapon's parts: the bodies of its archive whose names extend the weapon's, each with
//! its root bone `AAP_<point>` on the bone `WAP_<point>` of the weapon or of a part placed before.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use glam::Mat4;
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9Role, Rpf9ZlibRun};
use or_io::gta6::headerless::{self, Resource, Skeleton};
use or_io::gta6::names::Labels;
use or_io::gta6::texture_names::stem;

/// The most of a part that is read: no model of a weapon nears it.
const BODY_LIMIT: u64 = 256 << 20;
/// The tokens a name ends in at a level of detail above the lowest, which has none.
const LEVELS: [&str; 2] = ["_hi", "_mid"];
/// What starts the name of a bone a part is placed on, and of the root bone of a part.
const POINT: &str = "WAP_";
const ROOT: &str = "AAP_";

/// A part as read, with the matrix that takes its vertices to the weapon's frame.
pub(crate) struct Part {
    pub place: Mat4,
    pub resource: Resource,
}

/// The parts each weapon's own records fit, by the weapon's model, where a run was given them.
static STATED: std::sync::OnceLock<std::collections::HashMap<String, Vec<String>>> =
    std::sync::OnceLock::new();

/// Keep `table` as the parts each weapon's records fit: they are placed before the first variants its
/// names give, so a point two parts name takes the stated one.
pub(crate) fn state_parts(table: std::collections::HashMap<String, Vec<String>>) {
    let _ = STATED.set(table);
}

type PartsMap = BTreeMap<PathBuf, Arc<Vec<Part>>>;

#[derive(Clone, Default)]
pub(super) struct WeaponPartsCache(Arc<Mutex<PartsMap>>);

fn held(drawable: &super::DrawableSession) -> MutexGuard<'_, PartsMap> {
    drawable
        .weapon_parts
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The parts kept for the weapon the scanned body at `path` is; `None` for any other body.
pub(crate) fn of(drawable: &super::DrawableSession, path: &Path) -> Option<Arc<Vec<Part>>> {
    held(drawable).get(path).cloned()
}

/// Read and keep the parts of `read`, the body at `path` of `archive`, where its skeleton offers a
/// point and the archive's names are kept; a body opened again keeps what this read finds.
pub(in crate::state) fn keep(
    gta6: &crate::state::gta6::session::Gta6Session,
    path: &Path,
    archive: &Path,
    read: &Resource,
) {
    let parts = crate::state::rpf9_scan::scanned_skeleton(&gta6.rpf9, path)
        .ok()
        .zip(crate::state::gta6_resource::drawable_of(read, None))
        .filter(|(skeleton, _)| !points(skeleton, Mat4::IDENTITY).is_empty())
        .map(|(skeleton, drawable)| {
            let labels = crate::state::gta6_names::labels(&gta6.install, archive);
            let Ok(file) = File::open(archive) else {
                return Vec::new();
            };
            let parts = (first_variants(&labels, &drawable.name).into_iter())
                .filter_map(|offset| read_part(&file, offset))
                .collect();
            (placed(&skeleton, parts).into_iter())
                .map(|(resource, place)| Part { place, resource })
                .collect()
        })
        .unwrap_or_default();
    match parts.is_empty() {
        true => held(&gta6.drawable).remove(path),
        false => held(&gta6.drawable).insert(path.to_path_buf(), Arc::new(parts)),
    };
}

/// `stem` without its level-of-detail token, and the token.
fn level_of(stem: &str) -> (&str, &str) {
    (LEVELS.iter())
        .find_map(|level| stem.strip_suffix(level).map(|base| (base, *level)))
        .unwrap_or((stem, ""))
}

/// The offset of the first variant of each kind of part of the weapon named `own`, at its level of
/// detail: a part is named as the weapon, then `_`, a kind and a number.
fn first_variants(labels: &Labels, own: &str) -> Vec<u64> {
    let own = stem(own);
    let (weapon, level) = level_of(&own);
    let mut first: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for (offset, name) in labels {
        let name = stem(name);
        let (base, its_level) = level_of(&name);
        let rest = (base.strip_prefix(weapon)).and_then(|rest| rest.strip_prefix('_'));
        let Some(rest) = rest.filter(|_| its_level == level) else {
            continue;
        };
        let kind = rest.trim_end_matches(|c: char| c.is_ascii_digit());
        // Without a number it is no variant, and without a kind it is another weapon.
        let Some(kind) = kind.strip_suffix('_').filter(|_| kind.len() < rest.len()) else {
            continue;
        };
        if first.get(kind).is_none_or(|(held, _)| name < *held) {
            first.insert(kind.to_string(), (name.clone(), *offset));
        }
    }
    let stated = (STATED
        .get()
        .and_then(|table| table.get(weapon))
        .into_iter()
        .flatten())
    .filter_map(|part| {
        let wanted = format!("{part}{level}");
        (labels.iter()).find_map(|(offset, name)| (stem(name) == wanted).then_some(*offset))
    });
    let mut offsets: Vec<u64> = stated.collect();
    for (_, offset) in first.into_values() {
        if !offsets.contains(&offset) {
            offsets.push(offset);
        }
    }
    offsets
}

/// The drawable or fragment at `offset` of `file` where it and its skeleton read.
pub(crate) fn read_part(file: &File, offset: u64) -> Option<(Skeleton, Resource)> {
    let (find, bytes) = read_rpf9_body(file, offset, BODY_LIMIT).ok()?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(resource),
        signature: Some(signature),
        ..
    }) = find.kind
    else {
        return None;
    };
    let fragment = match signature.role()? {
        Rpf9Role::Drawable => false,
        Rpf9Role::DrawableWithBound => true,
        _ => return None,
    };
    let (virtual_section, physical) = resource.sections(&bytes);
    let skeleton = headerless::read_skeleton(virtual_section, fragment).ok()??;
    let read = headerless::read(signature, virtual_section, Some(physical)).ok()?;
    Some((skeleton, read))
}

/// `name` without `prefix`, case folded, where it starts with it.
fn point(name: &str, prefix: &str) -> Option<String> {
    let (head, rest) = name.split_at_checked(prefix.len())?;
    (head.eq_ignore_ascii_case(prefix)).then(|| rest.to_ascii_lowercase())
}

/// Each point `skeleton` offers once placed by `place`, with the matrix of its bone at bind.
fn points(skeleton: &Skeleton, place: Mat4) -> Vec<(String, Mat4)> {
    let world = or_anim::gta6::skeleton(skeleton).bind_world;
    (skeleton.bones.iter().zip(world))
        .filter_map(|(bone, world)| Some((point(&bone.name, POINT)?, place * world)))
        .collect()
}

/// Each of `parts` whose root bone names a point the weapon or a part placed before it offers,
/// with the matrix that takes its vertices there; a point takes the first part that names it.
fn placed<T>(weapon: &Skeleton, parts: Vec<(Skeleton, T)>) -> Vec<(T, Mat4)> {
    let mut offered = points(weapon, Mat4::IDENTITY);
    let mut waiting: Vec<Option<(Skeleton, T)>> = parts.into_iter().map(Some).collect();
    let mut out = Vec::new();
    let mut next = 0;
    while let Some((name, at)) = offered.get(next).cloned() {
        next += 1;
        let root = |s: &Skeleton| s.bones.first().and_then(|bone| point(&bone.name, ROOT));
        let fits = (waiting.iter_mut())
            .find(|part| (part.as_ref()).is_some_and(|(s, _)| root(s).as_ref() == Some(&name)));
        if let Some((skeleton, part)) = fits.and_then(Option::take) {
            let bind = or_anim::gta6::skeleton(&skeleton).bind_world;
            let place = at * bind.first().map_or(Mat4::IDENTITY, Mat4::inverse);
            offered.extend(points(&skeleton, place));
            out.push((part, place));
        }
    }
    out
}
