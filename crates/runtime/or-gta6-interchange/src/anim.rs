//! One animation of a GTA VI clip dictionary replaced from a glTF animation or from an animation of
//! another dictionary, as `gta6 anim replace` replaces it: its tracks matched by bone id and track,
//! sampled at the animation's own frames.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use or_interchange::gltf::read::animation::{load_animations, Property};
use or_io::container::rpf::{read_rpf9_body, Rpf9Form, Rpf9Sections};
use or_io::gta6::anim::{
    frame_times, read, read_stored, replace_animation, tracks_of, AnimAt, AnimResource,
    ReplaceTrack, Replaced, Replacement, REPLACE_TOLERANCE,
};
use or_io::gta6::hash::name_hash32;

/// How [`replace_gta6_animation`] replaces an animation.
#[derive(Debug, Clone, Default)]
pub struct AnimReplace {
    /// The frames the animation holds after; its own count where none is given.
    pub frames: Option<u16>,
    /// Whether a track the animation lacks is added, which grows it; it is refused otherwise.
    pub add_tracks: bool,
    /// [`REPLACE_TOLERANCE`] where none is given.
    pub tolerance: Option<f32>,
    /// The source's animation by name: else the one of the same name, or a glTF's only one.
    pub source: Option<String>,
    /// A bone's id by its name, from a skeleton; with none, every node is a bone whose id is its name's hash.
    pub bones: HashMap<String, u32>,
}

/// A name without `pack:/` and `.anim`, as an animation's key hashes it.
fn stem(name: &str) -> &str {
    let name = name.strip_prefix("pack:/").unwrap_or(name);
    name.strip_suffix(".anim").unwrap_or(name)
}

/// The id `hash_XXXXXXXX` or `0x…` states.
fn literal(text: &str) -> Option<u32> {
    let hex = (text.get(..5).filter(|p| p.eq_ignore_ascii_case("hash_")))
        .map(|_| &text[5..])
        .or_else(|| text.strip_prefix("0x"))?;
    u32::from_str_radix(hex, 16).ok()
}

/// The animation of `resource` that `name` names: `#SET.ANIMATION`, `hash_` and its key, or its name.
// A name matches with or without `pack:/` and `.anim`.
pub fn find_animation(resource: &AnimResource, name: &str) -> Result<AnimAt, String> {
    if let Some((s, a)) = name.strip_prefix('#').and_then(|n| n.split_once('.')) {
        let at = AnimAt {
            set: s.parse().map_err(|_| format!("{name} names no set"))?,
            animation: a
                .parse()
                .map_err(|_| format!("{name} names no animation"))?,
        };
        return (resource.sets.get(at.set))
            .and_then(|set| set.animations.get(at.animation))
            .map(|_| at)
            .ok_or_else(|| format!("the resource has no animation {name}"));
    }
    let key = literal(name);
    let mut found = Vec::new();
    for (s, set) in resource.sets.iter().enumerate() {
        for (a, animation) in set.animations.iter().enumerate() {
            let named = animation.name == name || stem(&animation.name) == stem(name);
            if named || key == Some(animation.key) {
                found.push(AnimAt {
                    set: s,
                    animation: a,
                });
            }
        }
    }
    match found.as_slice() {
        [at] => Ok(*at),
        [] => Err(format!(
            "no animation named {name} among the {} of {:?}",
            resource
                .sets
                .iter()
                .map(|s| s.animations.len())
                .sum::<usize>(),
            resource.name
        )),
        _ => Err(format!(
            "{} animations are named {name}: name one as #SET.ANIMATION",
            found.len()
        )),
    }
}

/// The track a glTF property drives on a bone.
fn track_of(property: Property) -> &'static str {
    match property {
        Property::Translation => "boneTranslation",
        Property::Rotation => "boneRotation",
        Property::Scale => "boneScale",
    }
}

/// The tracks of the glTF animation `how` picks, each curve's node matched to a bone id and
/// sampled at `times` from its first key; what was skipped is said in `lines`.
fn gltf_tracks(
    from: &Path,
    bytes: &[u8],
    target: &str,
    how: &AnimReplace,
    times: &[f32],
    lines: &mut Vec<String>,
) -> Result<Vec<ReplaceTrack>, String> {
    let animations =
        load_animations(from, bytes).map_err(|e| format!("{}: {e}", from.display()))?;
    let names = || {
        let names: Vec<&str> = animations.iter().map(|a| a.name.as_str()).collect();
        names.join(", ")
    };
    let wanted = how.source.as_deref();
    let picked = match wanted {
        Some(name) => animations.iter().find(|a| a.name == name),
        None if animations.len() == 1 => animations.first(),
        None => (animations.iter()).find(|a| stem(&a.name) == stem(target)),
    };
    let picked = picked.ok_or_else(|| match wanted {
        Some(name) => format!("{} holds no animation named {name}: {}", from.display(), names()),
        None if animations.is_empty() => format!("{} holds no animation", from.display()),
        None => format!(
            "{} holds {} animations and none is named {target}: name one with --from-animation ({})",
            from.display(),
            animations.len(),
            names()
        ),
    })?;
    let start = picked.start();
    let mut tracks: Vec<ReplaceTrack> = Vec::new();
    for curve in &picked.curves {
        let track = track_of(curve.property);
        let known = how.bones.get(&curve.node).copied();
        let id = match known.or_else(|| literal(&curve.node)) {
            Some(id) => id,
            None if curve.node.is_empty() => {
                lines.push(format!("skipped: a {track} curve on a node with no name"));
                continue;
            }
            None if !how.bones.is_empty() => {
                lines.push(format!(
                    "skipped: {} is no bone of the skeleton ({track})",
                    curve.node
                ));
                continue;
            }
            None => name_hash32(curve.node.as_bytes()),
        };
        let word = name_hash32(track.as_bytes());
        if tracks.iter().any(|t| (t.id, t.track) == (id, word)) {
            lines.push(format!("skipped: a second {track} curve of {}", curve.node));
            continue;
        }
        let values = times.iter().map(|t| curve.sample(start + t)).collect();
        tracks.push(ReplaceTrack {
            id,
            track: word,
            values,
        });
    }
    for skipped in &picked.skipped {
        lines.push(format!("skipped: {skipped}"));
    }
    let wanted = times.last().copied().unwrap_or(0.0);
    if picked.duration() + 1e-4 < wanted {
        lines.push(format!(
            "the glTF animation {:?} runs {} s and the frames {wanted} s: each curve holds its last key after it ends",
            picked.name,
            picked.duration()
        ));
    }
    Ok(tracks)
}

/// The resource a loose file holds, read with the sections it was read from.
pub fn open_loose(bytes: &[u8]) -> Result<AnimResource, String> {
    let (find, body) =
        read_rpf9_body(Cursor::new(bytes), 0, u64::MAX).map_err(|e| e.to_string())?;
    let sections =
        Rpf9Sections::of(&find, &body).ok_or("the file holds no GTA VI resource at its start")?;
    let mut resource = match sections.form {
        Rpf9Form::StoredRsc8 { .. } => read_stored(&sections.virtual_section),
        Rpf9Form::BlockMapped => read(&sections.virtual_section),
    }
    .map_err(|e| format!("GTA VI's animation reader does not read it: {e}"))?;
    resource.sections = Some(Arc::new(sections));
    Ok(resource)
}

/// The tracks of an animation of the dictionary `bytes` hold, sampled at `times`.
fn dictionary_tracks(
    bytes: &[u8],
    target: &str,
    how: &AnimReplace,
    times: &[f32],
    lines: &mut Vec<String>,
) -> Result<Vec<ReplaceTrack>, String> {
    let source = open_loose(bytes)?;
    let at = find_animation(&source, how.source.as_deref().unwrap_or(target))?;
    let animation = &source.sets[at.set].animations[at.animation];
    lines.push(format!(
        "from {:?} of {:?}: {} frames over {} s",
        animation.name, source.name, animation.frames, animation.duration
    ));
    tracks_of(animation, times).map_err(|e| e.to_string())
}

/// `resource` with animation `at` replaced from the glTF or dictionary file `from`, what was done, and what was skipped.
pub fn replace_gta6_animation(
    resource: &AnimResource,
    at: AnimAt,
    from: &Path,
    how: &AnimReplace,
) -> Result<(AnimResource, Replaced, Vec<String>), String> {
    let animation = (resource.sets.get(at.set))
        .and_then(|s| s.animations.get(at.animation))
        .ok_or_else(|| format!("the resource has no animation #{}.{}", at.set, at.animation))?;
    let frames = how.frames.unwrap_or(animation.frames);
    let times = frame_times(animation, frames);
    let bytes = std::fs::read(from).map_err(|e| format!("read({}): {e}", from.display()))?;
    let extension = (from.extension().and_then(|e| e.to_str()))
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let glb = bytes.starts_with(b"glTF");
    let mut lines = Vec::new();
    let tracks = if glb || extension == "gltf" || extension == "glb" {
        gltf_tracks(from, &bytes, &animation.name, how, &times, &mut lines)?
    } else {
        dictionary_tracks(&bytes, &animation.name, how, &times, &mut lines)?
    };
    let tolerance = how.tolerance.unwrap_or(REPLACE_TOLERANCE);
    let with = Replacement {
        frames,
        tracks,
        add_tracks: how.add_tracks,
        tolerance,
    };
    let (edited, done) = replace_animation(resource, at, &with).map_err(|e| e.to_string())?;
    Ok((edited, done, lines))
}
