//! `gta6 anim replace`: one animation of a GTA VI clip dictionary replaced from a glTF animation or
//! from an animation of another dictionary, its tracks matched by bone id and track, sampled at the
//! animation's own frames, and written to a new loose resource.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use or_interchange::gltf::read::animation::{load_animations, Property};
use or_io::container::rpf::{read_rpf9_body, write_rpf9_resource, Rpf9Form, Rpf9Sections};
use or_io::gta6::anim::{
    frame_times, read, read_stored, replace_animation, track_label, tracks_of, AnimAt,
    AnimResource, ReplaceTrack, Replaced, Replacement, REPLACE_TOLERANCE,
};
use or_io::gta6::hash::name_hash32;

const USAGE: &str = "usage: gta6 anim replace <dictionary> --animation NAME --from <file.gltf|file.glb|dictionary> --out <file> \
                     [--from-animation NAME] [--frames N] [--add-tracks] [--tolerance X] [--skeleton <file> <offset>]";

/// Said of a loose resource whose virtual section kept its length.
const KEPT_LENGTH: &str = "The virtual section kept its length, so it may go back as a patched \
copy: rpf9 fits says whether each chunk still fits, and rpf9 patch writes it. A patched copy keeps \
every table byte-identical to the source's, so its table signature still matches, and no check \
read in the game's code rejects a body changed chunk by chunk; no run of the game was made with \
one, so whether the game loads it is not known.";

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

/// What a replacement did, a line each.
fn said(
    resource: &AnimResource,
    at: AnimAt,
    done: &Replaced,
    (tolerance, resized): (f32, bool),
) -> Vec<String> {
    let animation = &resource.sets[at.set].animations[at.animation];
    let name = |d: &usize| {
        let dof = &animation.dofs[*d];
        format!("{d} hash_{:08X} {}", dof.id, track_label(dof.track))
    };
    let list = |dofs: &[usize]| dofs.iter().map(name).collect::<Vec<_>>().join(", ");
    let mut lines = vec![format!(
        "{} DOF(s) replaced, {} of them added: {}",
        done.replaced.len(),
        done.added.len(),
        list(&done.replaced)
    )];
    if !done.kept.is_empty() {
        let how = match resized {
            false => "kept as read",
            true => "sampled again at the new frames",
        };
        lines.push(format!(
            "{} DOF(s) no track named, {how}: {}",
            done.kept.len(),
            list(&done.kept)
        ));
    }
    lines.push(format!(
        "{} frames over {} s; {} clip window(s) followed the duration",
        done.frames, done.duration, done.windows
    ));
    lines.push(format!(
        "channels written: {} constant, {} quantised, {} raw, each value within {tolerance} of the one given",
        done.constant, done.quantised, done.raw
    ));
    lines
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

/// The bones of the skeleton at `offset` of `path`, by name.
fn bones_of(path: &str, offset: &str) -> Result<HashMap<String, u32>, String> {
    let skeleton = super::skeleton_at(path, offset, u64::MAX)?;
    Ok((skeleton.bones.into_iter())
        .map(|b| (b.name, b.hash))
        .collect())
}

fn replace(args: &[String]) -> Result<(), String> {
    let (out, args) = crate::rpf::split_value(args, "--out")?;
    let (name, args) = crate::rpf::split_value(&args, "--animation")?;
    let (from, args) = crate::rpf::split_value(&args, "--from")?;
    let (source, args) = crate::rpf::split_value(&args, "--from-animation")?;
    let (frames, args) = crate::rpf::split_value(&args, "--frames")?;
    let (tolerance, args) = crate::rpf::split_value(&args, "--tolerance")?;
    let mut how = AnimReplace {
        source,
        add_tracks: args.iter().any(|a| a == "--add-tracks"),
        ..AnimReplace::default()
    };
    how.frames = (frames.map(|w| w.parse::<u16>()).transpose())
        .map_err(|_| "--frames takes a count of frames from 1 to 65,535")?;
    how.tolerance = (tolerance.map(|w| w.parse::<f32>()).transpose())
        .map_err(|_| "--tolerance takes a number")?;
    let mut rest = Vec::new();
    let mut it = args.iter().filter(|a| *a != "--add-tracks");
    while let Some(arg) = it.next() {
        if arg == "--skeleton" {
            let (Some(path), Some(offset)) = (it.next(), it.next()) else {
                return Err("--skeleton takes a file and the offset of its body".into());
            };
            how.bones = bones_of(path, offset)?;
        } else {
            rest.push(arg.clone());
        }
    }
    let ([input], Some(name), Some(from), Some(out)) = (rest.as_slice(), name, from, out) else {
        return Err(USAGE.into());
    };
    if crate::navmesh_edit::same_file(input, &out) {
        return Err(format!(
            "{out} is the dictionary being read, which is never written; give --out a new file"
        ));
    }
    let bytes = std::fs::read(input).map_err(|e| format!("read({input}): {e}"))?;
    let resource = open_loose(&bytes)?;
    let at = find_animation(&resource, &name)?;
    let (edited, done, notes) = replace_gta6_animation(&resource, at, Path::new(&from), &how)?;
    let animation = &resource.sets[at.set].animations[at.animation];
    let tolerance = how.tolerance.unwrap_or(REPLACE_TOLERANCE);
    let resized = done.frames != animation.frames;
    let mut lines = said(&edited, at, &done, (tolerance, resized));
    lines.extend(notes);
    let sections = edited
        .sections
        .as_deref()
        .ok_or("the replacement holds no sections")?;
    let written = write_rpf9_resource(sections).map_err(|e| e.to_string())?;
    // The file is written only once it reads back as an animation resource.
    open_loose(&written).map_err(|e| format!("the written resource does not read back: {e}"))?;
    std::fs::write(&out, &written).map_err(|e| format!("write({out}): {e}"))?;
    println!(
        "{input}: animation {name} replaced from {from}; wrote {out} ({} bytes)",
        written.len()
    );
    for line in lines {
        println!("  {line}");
    }
    let was = resource
        .sections
        .as_deref()
        .map_or(0, |s| s.virtual_section.len());
    if was == sections.virtual_section.len() {
        println!("{KEPT_LENGTH}");
    } else {
        println!(
            "The virtual section grew from {was} to {} bytes, so only a rebuilt archive holds it, which the game refuses at mount because only its maker can sign the table.",
            sections.virtual_section.len()
        );
    }
    Ok(())
}

fn print_usage() {
    eprintln!("{USAGE}");
    eprintln!();
    eprintln!(
        "Replace one animation of a GTA VI clip dictionary, a loose resource as rpf9 extract"
    );
    eprintln!("writes it, from a glTF animation or from an animation of another dictionary.");
    eprintln!("A curve's node is a bone: its id is the skeleton's for that name with --skeleton,");
    eprintln!("hash_XXXXXXXX as written, else the hash of the name; its translation, rotation and");
    eprintln!("scale drive boneTranslation, boneRotation and boneScale. A dictionary's tracks are");
    eprintln!(
        "matched by id and track. Each is sampled at the animation's own frames and rate, or"
    );
    eprintln!("at --frames N of them, and written per block in the cheapest channel that holds it");
    eprintln!("within --tolerance (1e-4 unless given): a constant, quantised steps or raw floats.");
    eprintln!(
        "A DOF no track names is kept as read; a track the animation lacks is refused, unless"
    );
    eprintln!(
        "--add-tracks, which grows the animation. The duration, every clip window that plays"
    );
    eprintln!("the animation and the signatures follow. Nothing is written past the tolerance.");
}

/// `gta6 anim <verb>`.
pub(crate) fn run(args: &[String]) -> ExitCode {
    match args.split_first() {
        Some((verb, rest))
            if verb == "replace" && !rest.iter().any(|a| a == "-h" || a == "--help") =>
        {
            match replace(rest) {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => {
                    eprintln!("Error: {message}");
                    ExitCode::from(1)
                }
            }
        }
        Some((verb, _)) if verb == "replace" => {
            print_usage();
            ExitCode::SUCCESS
        }
        _ => {
            print_usage();
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_written_as_a_hash_or_hashed_from_a_name() {
        assert_eq!(literal("hash_0000BEEF"), Some(0xBEEF));
        assert_eq!(literal("HASH_0000beef"), Some(0xBEEF));
        assert_eq!(literal("0x10"), Some(0x10));
        assert_eq!(literal("SKEL_Head"), None);
        assert_eq!(stem("pack:/walk.anim"), "walk");
        assert_eq!(stem("walk"), "walk");
    }

    /// A `.gltf` beside its `.bin` of nodes `SKEL_Head` and `Armature`, each turned by a linear
    /// rotation curve over 0 to 1 s, and the `.gltf`'s bytes.
    fn turned(dir: &Path) -> (std::path::PathBuf, Vec<u8>) {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let floats: [f32; 10] = [0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, half, half];
        let bin: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        std::fs::write(dir.join("turn.bin"), &bin).expect("bin");
        let channel = |node: usize| serde_json::json!({ "sampler": 0, "target": { "node": node, "path": "rotation" } });
        let document = serde_json::json!({
            "asset": { "version": "2.0" },
            "nodes": [{ "name": "SKEL_Head" }, { "name": "Armature" }],
            "buffers": [{ "byteLength": bin.len(), "uri": "turn.bin" }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
                { "buffer": 0, "byteOffset": 8, "byteLength": 32 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" }
            ],
            "animations": [{
                "name": "turn",
                "samplers": [{ "input": 0, "output": 1 }],
                "channels": [channel(0), channel(1)]
            }],
        });
        let path = dir.join("turn.gltf");
        let bytes = serde_json::to_vec(&document).expect("json");
        std::fs::write(&path, &bytes).expect("gltf");
        (path, bytes)
    }

    #[test]
    fn a_curve_is_a_bone_track_by_its_node_s_name_or_the_skeleton_s_id() {
        let dir = tempfile::tempdir().expect("a folder");
        let (path, bytes) = turned(dir.path());
        let times = [0.0, 0.5, 1.0];
        let mut lines = Vec::new();
        let how = AnimReplace::default();
        let tracks = gltf_tracks(&path, &bytes, "walk", &how, &times, &mut lines).expect("tracks");
        let rotation = name_hash32(b"boneRotation");
        let ids: Vec<(u32, u32)> = tracks.iter().map(|t| (t.id, t.track)).collect();
        let head = name_hash32(b"SKEL_Head");
        assert_eq!(
            ids,
            vec![(head, rotation), (name_hash32(b"Armature"), rotation)]
        );
        let (sin, cos) = (std::f32::consts::PI / 8.0).sin_cos();
        let middle = tracks[0].values[1];
        assert!((middle[2] - sin).abs() < 1e-5 && (middle[3] - cos).abs() < 1e-5);
        assert!(lines.is_empty(), "{lines:?}");

        // With a skeleton, a node it names takes its id and any other is no bone.
        let how = AnimReplace {
            bones: HashMap::from([("SKEL_Head".to_string(), 7)]),
            ..AnimReplace::default()
        };
        let tracks = gltf_tracks(&path, &bytes, "walk", &how, &times, &mut lines).expect("tracks");
        assert_eq!(tracks.len(), 1);
        assert_eq!((tracks[0].id, tracks[0].track), (7, rotation));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Armature is no bone"), "{lines:?}");

        let how = AnimReplace {
            source: Some("run".into()),
            ..AnimReplace::default()
        };
        let refused =
            gltf_tracks(&path, &bytes, "walk", &how, &times, &mut lines).expect_err("refused");
        assert!(refused.contains("no animation named run"), "{refused}");
    }
}
