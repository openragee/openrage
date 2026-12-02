//! One animation of a resource replaced from a value at each of its frames: each DOF a track names
//! encoded afresh, per block and per component, in the cheapest channel that holds every value
//! within a tolerance (a constant, quantised steps, raw floats), every DOF no track names kept as
//! read, and the frame count, the duration, the windows of the clips that play the animation and
//! the signatures following.
//!
//! ⚠ A block laid out for a new frame count carries the hash of the block at its place, or of the
//! last block, since the hash follows from no rule anyone found and no step of the game read so
//! far that places or decodes a block reads it.

use std::sync::Arc;

use super::super::{
    dof_signature, read, read_stored, track_name, AnimAt, AnimError, AnimResource, Animation,
    ClipPlay, Dof, DOF_LEN,
};
use super::clips::{entry_window, EntryAt};
use super::relayout::{channels_of, constant_words, encode, place_list, Channel};
use super::{place_blocks, section_of, BLOCK_ALIGN, VIRTUAL_BASE};
use crate::codec::anim::channel::reconstruct_component;
use crate::codec::anim::AnimationSource;
use crate::container::rpf::{Rpf9Form, Rpf9Sections};
use crate::decl::Aligned;

/// The tolerance a replacement is written to unless another is asked for, per component.
pub const REPLACE_TOLERANCE: f32 = 1e-4;

/// Directory sections of the channels a replacement writes.
const CONSTANT_VEC: usize = 1;
const CONSTANT: usize = 2;
const RAW: usize = 3;
const QUANTISE: usize = 4;
const RECONSTRUCT: usize = 7;
const NORMALISE: usize = 8;
/// The constant words a quantised channel states: its bits, scale and offset.
const QUANTISE_WORDS: usize = 3;

/// A track's value at each frame of the animation it replaces.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplaceTrack {
    /// The DOF id, a bone name's hash for a bone track.
    pub id: u32,
    /// The hash of the track's name, `boneRotation` say.
    pub track: u32,
    /// One per frame: a rotation's x, y, z and w, a vector's x, y and z, else floats.
    pub values: Vec<[f32; 4]>,
}

/// What [`replace_animation`] writes into an animation.
#[derive(Debug, Clone, PartialEq)]
pub struct Replacement {
    /// The frames the animation holds after, at its own rate, so its duration follows.
    pub frames: u16,
    pub tracks: Vec<ReplaceTrack>,
    /// Whether a track the animation lacks is added as a DOF; it is refused otherwise.
    pub add_tracks: bool,
    /// How far a decoded value may lie from the value given, per component.
    pub tolerance: f32,
}

/// What a replacement did, each DOF by its place in the list written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Replaced {
    /// DOFs a track gave values, those added among them.
    pub replaced: Vec<usize>,
    pub added: Vec<usize>,
    /// DOFs no track named: kept as read, or sampled again at the new frames where the count changed.
    pub kept: Vec<usize>,
    /// Channels written over every block: constants, quantised steps and raw floats.
    pub constant: usize,
    pub quantised: usize,
    pub raw: usize,
    pub frames: u16,
    pub duration: f32,
    /// Clip windows, and group entries' windows, that followed a new duration.
    pub windows: usize,
}

fn unwritten(why: impl Into<String>) -> AnimError {
    AnimError::Unwritten(why.into())
}

fn put(out: &mut [u8], at: usize, bytes: &[u8]) {
    out[at..at + bytes.len()].copy_from_slice(bytes);
}

/// The time of each of `frames` frames at `animation`'s rate, from 0; all 0 for one with no rate.
pub fn frame_times(animation: &Animation, frames: u16) -> Vec<f32> {
    let rate = animation.rate();
    (0..frames)
        .map(|f| rate.map_or(0.0, |r| f32::from(f) / r))
        .collect()
}

/// Every DOF of `animation` sampled at each of `times`, held within its duration, as tracks.
pub fn tracks_of(animation: &Animation, times: &[f32]) -> Result<Vec<ReplaceTrack>, AnimError> {
    let held = |t: &f32| t.clamp(0.0, animation.duration.max(0.0));
    (animation.dofs.iter().enumerate())
        .map(|(d, dof)| {
            let samples = animation.sample_each(d, times.iter().map(held))?;
            Ok(ReplaceTrack {
                id: dof.id,
                track: dof.track,
                values: samples.into_iter().map(|s| s.components).collect(),
            })
        })
        .collect()
}

/// The type a DOF added for `track` takes: a rotation's, or a three-float vector's.
fn kind_of(track: u32) -> Option<super::super::DofKind> {
    match track_name(track)? {
        "boneRotation" => Some(super::super::DofKind::Rotation),
        "boneTranslation" | "boneScale" => Some(super::super::DofKind::Vector3),
        _ => None,
    }
}

/// The components a DOF of type `kind` holds.
fn components(kind: u32) -> usize {
    match kind {
        0 => 4,
        2 => 3,
        3 => 2,
        _ => 1,
    }
}

/// The DOF list `with` leaves, each DOF's track in `with` where one names it, and its place in
/// the list as read where it was there.
type Matched = (Vec<Dof>, Vec<Option<usize>>, Vec<Option<usize>>);

fn matched(animation: &Animation, with: &Replacement) -> Result<Matched, AnimError> {
    let mut dofs = animation.dofs.clone();
    let mut old: Vec<Option<usize>> = (0..dofs.len()).map(Some).collect();
    let frames = usize::from(with.frames);
    for (t, track) in with.tracks.iter().enumerate() {
        let label = super::super::track_label(track.track);
        let named = (track.id, track.track);
        if with.tracks[..t].iter().any(|o| (o.id, o.track) == named) {
            return Err(unwritten(format!(
                "two tracks give {label} of id {:#010X}",
                track.id
            )));
        }
        if track.values.len() != frames {
            return Err(unwritten(format!(
                "the {label} track of id {:#010X} gives {} value(s) for {frames} frame(s)",
                track.id,
                track.values.len()
            )));
        }
        if track.values.iter().flatten().any(|v| !v.is_finite()) {
            return Err(unwritten(format!(
                "the {label} track of id {:#010X} gives a value that is not finite",
                track.id
            )));
        }
        if dofs.iter().any(|d| (d.id, d.track) == named) {
            continue;
        }
        if !with.add_tracks {
            return Err(unwritten(format!(
                "animation {:?} has no {label} track of id {:#010X}, and a track is added only when asked",
                animation.name, track.id
            )));
        }
        let kind = kind_of(track.track).ok_or_else(|| {
            unwritten(format!(
                "a {label} track is added by no rule here: only boneRotation, boneTranslation and boneScale are"
            ))
        })?;
        let at = dofs.partition_point(|d| (d.track, d.id) < (track.track, track.id));
        dofs.insert(
            at,
            Dof {
                id: track.id,
                track: track.track,
                kind,
            },
        );
        old.insert(at, None);
    }
    if dofs.len() * 4 > usize::from(u16::MAX) {
        return Err(unwritten(
            "an animation's DOFs number their directory entries in 16 bits, which this many pass",
        ));
    }
    let source = (dofs.iter())
        .map(|d| (with.tracks.iter()).position(|t| (t.id, t.track) == (d.id, d.track)))
        .collect();
    Ok((dofs, source, old))
}

/// What a channel was written as, counted into [`Replaced`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Constant,
    Quantised,
    Raw,
}

#[derive(Default)]
struct Tally {
    constant: usize,
    quantised: usize,
    raw: usize,
}

impl Tally {
    fn count(&mut self, held: Held) {
        match held {
            Held::Constant => self.constant += 1,
            Held::Quantised => self.quantised += 1,
            Held::Raw => self.raw += 1,
        }
    }
}

fn channel(
    section: usize,
    index: u16,
    words: Vec<u32>,
    width: usize,
    frames: Option<Vec<u64>>,
) -> Channel {
    Channel {
        section,
        index,
        words,
        width,
        bit: 0,
        frames,
    }
}

/// One component's channel of directory entry `index`, the cheapest that holds `values` within
/// `tol`, and the values it decodes to.
// A constant costs one word; quantised steps three words and `bits` a frame, from 1 bit up; raw
// floats 32 bits a frame. A step decodes as `scale × step + offset` in f32, as the reader does.
fn component(index: u16, values: &[f32], tol: f32) -> (Channel, Vec<f32>, Held) {
    let lo = values.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mid = (f64::from(lo) + (f64::from(hi) - f64::from(lo)) / 2.0) as f32;
    if values.iter().all(|v| (v - mid).abs() <= tol) {
        let held = channel(CONSTANT, index, vec![mid.to_bits()], 0, None);
        return (held, vec![mid; values.len()], Held::Constant);
    }
    let frames = values.len();
    for bits in 1..=31u32 {
        if 32 * QUANTISE_WORDS + bits as usize * frames >= 32 * frames {
            break;
        }
        let top = (1u64 << bits) - 1;
        let scale = ((f64::from(hi) - f64::from(lo)) / top as f64) as f32;
        if !(scale.is_finite() && scale > 0.0) {
            break;
        }
        let steps: Vec<u64> = (values.iter())
            .map(|v| {
                let step = (f64::from(*v) - f64::from(lo)) / f64::from(scale);
                step.round().clamp(0.0, top as f64) as u64
            })
            .collect();
        let decoded: Vec<f32> = steps.iter().map(|q| scale * (*q as f32) + lo).collect();
        if values
            .iter()
            .zip(&decoded)
            .all(|(v, d)| (v - d).abs() <= tol)
        {
            let words = vec![bits, scale.to_bits(), lo.to_bits()];
            let held = channel(QUANTISE, index, words, bits as usize, Some(steps));
            return (held, decoded, Held::Quantised);
        }
    }
    let steps = values.iter().map(|v| u64::from(v.to_bits())).collect();
    let held = channel(RAW, index, Vec::new(), 32, Some(steps));
    (held, values.to_vec(), Held::Raw)
}

/// Component `c` of each of `values`.
fn column(values: &[[f32; 4]], c: usize) -> Vec<f32> {
    values.iter().map(|v| v[c]).collect()
}

/// The channels that hold DOF `dof` of type `kind` at `values`, one a frame of a block, each
/// within `tol`, as the measured pairings of a type and its directory entries allow: a rotation
/// one constant, three components and a reconstruct, or four and a normalise; a vector one
/// constant or three components; a type 3 two components; a type 4 one.
fn planned(
    dof: usize,
    kind: u32,
    values: &[[f32; 4]],
    tol: f32,
    tally: &mut Tally,
) -> Result<Vec<Channel>, String> {
    let base = u16::try_from(dof * 4).map_err(|_| "its directory entry passes 16 bits")?;
    let mut out = Vec::new();
    let parts = |out: &mut Vec<Channel>, n: usize, tally: &mut Tally| {
        for c in 0..n {
            let (held, _, how) = component(base | c as u16, &column(values, c), tol);
            tally.count(how);
            out.push(held);
        }
    };
    match kind {
        0 => return rotation(base, values, tol, tally),
        2 => {
            let spans = (0..3).map(|c| column(values, c));
            let constant: Option<Vec<f32>> = spans
                .map(|v| {
                    let lo = v.iter().copied().fold(f32::INFINITY, f32::min);
                    let hi = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    let mid = (f64::from(lo) + (f64::from(hi) - f64::from(lo)) / 2.0) as f32;
                    v.iter().all(|x| (x - mid).abs() <= tol).then_some(mid)
                })
                .collect();
            match constant {
                Some(xyz) => {
                    let words = xyz.iter().map(|v| v.to_bits()).collect();
                    out.push(channel(CONSTANT_VEC, base, words, 0, None));
                    tally.count(Held::Constant);
                }
                None => parts(&mut out, 3, tally),
            }
        }
        3 => parts(&mut out, 2, tally),
        4 => parts(&mut out, 1, tally),
        other => {
            return Err(format!(
                "a DOF of type {other} is written by no rule here: only types 0, 2, 3 and 4 are"
            ))
        }
    }
    Ok(out)
}

fn dot(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn within(a: &[f32; 4], b: &[f32; 4], tol: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

/// A rotation's channels: the quaternions made unit and kept on one side of each other, then one
/// constant, x, y and z and a reconstruct of w where every w lies on one side of 0, or all four
/// and a normalise; the first of these whose decoded values hold within `tol`.
fn rotation(
    base: u16,
    values: &[[f32; 4]],
    tol: f32,
    tally: &mut Tally,
) -> Result<Vec<Channel>, String> {
    let mut q: Vec<[f32; 4]> = Vec::with_capacity(values.len());
    for v in values {
        let length = dot(v, v).sqrt();
        if !(length.is_finite() && length > f32::MIN_POSITIVE) {
            return Err("a rotation of no length is no rotation".into());
        }
        let mut u = v.map(|c| c / length);
        if q.last().is_some_and(|p| dot(p, &u) < 0.0) {
            u = u.map(|c| -c);
        }
        q.push(u);
    }
    if q.iter().all(|u| u[3] <= 0.0) {
        for u in q.iter_mut() {
            *u = u.map(|c| -c);
        }
    }
    if q.iter().all(|u| u[3] >= 0.0) {
        let mid = |c: usize| {
            let lo = q.iter().map(|u| u[c]).fold(f32::INFINITY, f32::min);
            let hi = q.iter().map(|u| u[c]).fold(f32::NEG_INFINITY, f32::max);
            (lo + hi) / 2.0
        };
        let held = [mid(0), mid(1), mid(2), mid(3)];
        if let Ok(words) = constant_words(0, held) {
            let xyz: Vec<f32> = words[0].2.iter().map(|w| f32::from_bits(*w)).collect();
            let w = reconstruct_component(xyz[0], xyz[1], xyz[2]);
            let decoded = [xyz[0], xyz[1], xyz[2], w];
            if q.iter().all(|u| within(u, &decoded, tol)) {
                tally.count(Held::Constant);
                let (section, component, words) = words.into_iter().next().ok_or("no words")?;
                return Ok(vec![channel(section, base | component, words, 0, None)]);
            }
        }
        let mut out = Vec::with_capacity(4);
        let mut decoded = Vec::with_capacity(3);
        let mut hows = Vec::with_capacity(3);
        for c in 0..3 {
            let (held, back, how) = component(base | c as u16, &column(&q, c), tol);
            out.push(held);
            decoded.push(back);
            hows.push(how);
        }
        let holds = (0..q.len()).all(|f| {
            let [x, y, z] = [decoded[0][f], decoded[1][f], decoded[2][f]];
            within(&q[f], &[x, y, z, reconstruct_component(x, y, z)], tol)
        });
        if holds {
            hows.into_iter().for_each(|h| tally.count(h));
            out.push(channel(RECONSTRUCT, base | 3, Vec::new(), 0, None));
            return Ok(out);
        }
    }
    let normalised = |decoded: &[Vec<f32>], f: usize| {
        let v = [decoded[0][f], decoded[1][f], decoded[2][f], decoded[3][f]];
        let length = dot(&v, &v).sqrt();
        if length > f32::MIN_POSITIVE {
            v.map(|c| c / length)
        } else {
            v
        }
    };
    let mut out = Vec::with_capacity(5);
    let mut decoded = Vec::with_capacity(4);
    let mut hows = Vec::with_capacity(4);
    for c in 0..4 {
        let (held, back, how) = component(base | c as u16, &column(&q, c), tol);
        out.push(held);
        decoded.push(back);
        hows.push(how);
    }
    if !(0..q.len()).all(|f| within(&q[f], &normalised(&decoded, f), tol)) {
        // Raw floats of a unit quaternion normalise to themselves within a rounding.
        out.clear();
        hows.clear();
        for c in 0..4 {
            let steps = q.iter().map(|u| u64::from(u[c].to_bits())).collect();
            out.push(channel(RAW, base | c as u16, Vec::new(), 32, Some(steps)));
            hows.push(Held::Raw);
        }
    }
    hows.into_iter().for_each(|h| tally.count(h));
    out.push(channel(NORMALISE, base, Vec::new(), 0, None));
    Ok(out)
}

/// `resource` with animation `at` replaced as `with` says, read again and marked edited, and what was done.
// Nothing is returned where a decoded value would lie past the tolerance.
pub fn replace_animation(
    resource: &AnimResource,
    at: AnimAt,
    with: &Replacement,
) -> Result<(AnimResource, Replaced), AnimError> {
    let sections = (resource.sections.as_deref())
        .ok_or_else(|| unwritten("the resource was read with no sections to write"))?;
    let stored = matches!(sections.form, Rpf9Form::StoredRsc8 { .. });
    let section = sections.virtual_section.as_slice();
    let aligned = Aligned::from_bytes(section);
    let s = section_of(&aligned);
    let animation = (resource.sets.get(at.set))
        .and_then(|set| set.animations.get(at.animation))
        .ok_or_else(|| {
            unwritten(format!(
                "the resource has no animation {}.{}",
                at.set, at.animation
            ))
        })?;
    let tol = with.tolerance;
    if !(tol.is_finite() && tol > 0.0) {
        return Err(unwritten(format!(
            "a tolerance is a finite value above 0, not {tol}"
        )));
    }
    let frames = with.frames;
    let rate = animation.rate();
    let resized = frames != animation.frames;
    if frames == 0 {
        return Err(unwritten("an animation holds at least one frame"));
    }
    if resized && frames < 2 {
        return Err(unwritten(
            "an animation given another frame count holds at least two, so it has a duration",
        ));
    }
    if resized && (rate.is_none() || animation.frames_per_chunk == 0) {
        return Err(unwritten(format!(
            "animation {:?} has {} frame(s), no rate or no chunk size, so it keeps its frame count",
            animation.name, animation.frames
        )));
    }
    let (dofs, source, old) = matched(animation, with)?;
    let new_of_old: Vec<Option<usize>> = (0..animation.dofs.len())
        .map(|o| old.iter().position(|n| *n == Some(o)))
        .collect();
    let mut tally = Tally::default();
    let name = animation.name.as_str();
    let plan = |d: usize, values: &[[f32; 4]], tally: &mut Tally| {
        planned(d, dofs[d].kind.raw(), values, tol, tally)
            .map_err(|why| unwritten(format!("DOF {d} of animation {name:?}: {why}")))
    };
    let set_at = *(s.set_offsets(resource)?.get(at.set))
        .ok_or_else(|| unwritten("the resource has no such animation set"))?;
    let anim_at = *(s.animation_offsets(set_at)?.get(at.animation))
        .ok_or_else(|| unwritten("the set has no such animation"))?;
    let find = |out: &[u8]| -> Result<usize, AnimError> {
        let placed = Aligned::from_bytes(out);
        let p = section_of(&placed);
        let set_at = *(p.set_offsets(resource)?.get(at.set))
            .ok_or_else(|| unwritten("the resource has no such animation set"))?;
        (p.animation_offsets(set_at)?.get(at.animation).copied())
            .ok_or_else(|| unwritten("the set has no such animation"))
    };
    let duration = match rate {
        Some(_) if resized => {
            let d = f64::from(animation.duration) * f64::from(frames - 1)
                / f64::from(animation.frames - 1);
            d as f32
        }
        _ => animation.duration,
    };
    let mut out = section.to_vec();
    if !resized {
        let chunk = usize::from(animation.frames_per_chunk);
        let mut written = Vec::with_capacity(animation.blocks.len());
        for (b, slot) in s
            .array("block list", anim_at + 0x50, 8)?
            .into_iter()
            .enumerate()
        {
            let stream = s.block_stream(s.target("block", slot)?)?;
            let first = b * chunk;
            let count = animation.frames_in_block(b);
            let mut channels =
                channels_of(&stream, animation.dofs.len()).map_err(|e| e.at(&animation.name, b))?;
            channels.retain(|c| {
                let new = new_of_old.get(usize::from(c.index >> 2)).copied().flatten();
                new.is_some_and(|n| source[n].is_none())
            });
            for c in channels.iter_mut() {
                let new = new_of_old[usize::from(c.index >> 2)].unwrap_or(0);
                c.index = (new * 4) as u16 | (c.index & 3);
            }
            for (d, from) in source.iter().enumerate() {
                if let Some(t) = from {
                    let values = (with.tracks[*t].values.get(first..first + count))
                        .ok_or_else(|| unwritten(format!("block {b} reads past the frames")))?;
                    channels.extend(plan(d, values, &mut tally)?);
                }
            }
            channels.sort_by_key(|c| (c.section, c.index));
            let bytes = encode(&stream, &channels, &dofs).map_err(|e| e.at(&animation.name, b))?;
            written.push((b, bytes));
        }
        place_blocks(&s, &mut out, anim_at, written, stored.then_some(resource))?;
    } else {
        let shape = Animation {
            frames,
            frames_per_chunk: animation.frames_per_chunk,
            duration,
            ..Animation::default()
        };
        let times = frame_times(animation, frames);
        let held = |t: &f32| t.clamp(0.0, animation.duration.max(0.0));
        let mut kept = Vec::with_capacity(dofs.len());
        for (d, from) in source.iter().enumerate() {
            kept.push(match (from, old[d]) {
                (None, Some(o)) => {
                    let samples = animation.sample_each(o, times.iter().map(held))?;
                    Some(
                        samples
                            .into_iter()
                            .map(|s| s.components)
                            .collect::<Vec<_>>(),
                    )
                }
                _ => None,
            });
        }
        let chunk = usize::from(animation.frames_per_chunk);
        let mut blocks = Vec::new();
        for b in 0..shape.calc_num_blocks() {
            let first = b * chunk;
            let count = shape.frames_in_block(b);
            let model = (animation.blocks.get(b).or(animation.blocks.last()))
                .ok_or_else(|| unwritten(format!("animation {name:?} has no block")))?;
            let mut template = model.stream.clone();
            template.num_frames = u16::try_from(count)
                .map_err(|_| unwritten("a block of more than 65,535 frames"))?;
            template.constant_size = 0;
            template.frame_size = 0;
            template.data = Vec::new();
            let mut channels = Vec::new();
            for (d, from) in source.iter().enumerate() {
                let values = match (from, &kept[d]) {
                    (Some(t), _) => &with.tracks[*t].values,
                    (None, Some(values)) => values,
                    (None, None) => return Err(unwritten(format!("DOF {d} has no values"))),
                };
                let values = (values.get(first..first + count))
                    .ok_or_else(|| unwritten(format!("block {b} reads past the frames")))?;
                channels.extend(plan(d, values, &mut tally)?);
            }
            channels.sort_by_key(|c| (c.section, c.index));
            blocks.push(encode(&template, &channels, &dofs).map_err(|e| e.at(name, b))?);
        }
        let list = (8 * blocks.len()).next_multiple_of(BLOCK_ALIGN);
        let mut blob = vec![0u8; list];
        let mut offsets = Vec::with_capacity(blocks.len());
        for bytes in &blocks {
            let at = blob.len().next_multiple_of(BLOCK_ALIGN);
            blob.resize(at, 0);
            offsets.push(at);
            blob.extend_from_slice(bytes);
        }
        // The list and its blocks go in as one, so a growth that moves what it passes moves none of them.
        let base = place_list(&s, resource, sections, &mut out, &blob)?;
        for (i, offset) in offsets.iter().enumerate() {
            let pointer = VIRTUAL_BASE + (base + offset) as u64;
            put(&mut out, base + 8 * i, &pointer.to_le_bytes());
        }
        let a = find(&out)?;
        let count = u16::try_from(blocks.len()).map_err(|_| unwritten("too many blocks"))?;
        let largest = blocks.iter().map(Vec::len).max().unwrap_or(0);
        let largest = u32::try_from(largest).map_err(|_| unwritten("a block passes 4 GiB"))?;
        put(
            &mut out,
            a + 0x50,
            &(VIRTUAL_BASE + base as u64).to_le_bytes(),
        );
        put(&mut out, a + 0x58, &count.to_le_bytes());
        put(&mut out, a + 0x5A, &count.to_le_bytes());
        put(&mut out, a + 0x48, &largest.to_le_bytes());
        put(&mut out, a + 0x24, &frames.to_le_bytes());
        put(&mut out, a + 0x28, &duration.to_le_bytes());
    }
    if dofs.len() != animation.dofs.len() {
        let mut list = Vec::with_capacity(DOF_LEN * dofs.len());
        for d in &dofs {
            list.extend(
                [d.id, d.track, d.kind.raw()]
                    .into_iter()
                    .flat_map(u32::to_le_bytes),
            );
        }
        let pointer = VIRTUAL_BASE + place_list(&s, resource, sections, &mut out, &list)? as u64;
        let a = find(&out)?;
        let count = dofs.len() as u16;
        put(&mut out, a + 0x60, &pointer.to_le_bytes());
        put(&mut out, a + 0x68, &count.to_le_bytes());
        put(&mut out, a + 0x6A, &count.to_le_bytes());
        put(&mut out, a + 0x2C, &dof_signature(&dofs).to_le_bytes());
    }
    let windows = if resized {
        follow_windows(resource, at, &mut out, duration / animation.duration)?
    } else {
        0
    };
    // Every clip whose signature takes the animation's, or a window that moved, is signed again.
    super::super::signature::resign_clips(section, &mut out)?;
    let mut edited = if stored {
        read_stored(&out)?
    } else {
        read(&out)?
    };
    if stored && resource.end_region.is_some() && edited.end_region != resource.end_region {
        return Err(unwritten(
            "the stored resource's last region does not read again as it was",
        ));
    }
    let written = (edited.sets.get(at.set))
        .and_then(|set| set.animations.get(at.animation))
        .ok_or_else(|| unwritten("the animation does not read again"))?;
    verify(written, &source, with)?;
    edited.sections = Some(Arc::new(Rpf9Sections {
        form: sections.form,
        virtual_section: out,
        physical: sections.physical.clone(),
    }));
    edited.edited = true;
    let done = Replaced {
        replaced: (0..dofs.len()).filter(|d| source[*d].is_some()).collect(),
        added: (0..dofs.len()).filter(|d| old[*d].is_none()).collect(),
        kept: (0..dofs.len()).filter(|d| source[*d].is_none()).collect(),
        constant: tally.constant,
        quantised: tally.quantised,
        raw: tally.raw,
        frames,
        duration,
        windows,
    };
    Ok((edited, done))
}

/// Each window of a clip, or of a group entry, that plays animation `at` scaled by `scale` in
/// `out`, a group entry's rate and warp list following as an entry window's edit gives them; the
/// windows moved. An entry of no length is kept as read.
fn follow_windows(
    resource: &AnimResource,
    at: AnimAt,
    out: &mut [u8],
    scale: f32,
) -> Result<usize, AnimError> {
    let placed = Aligned::from_bytes(out);
    let p = section_of(&placed);
    let clip_ats = p.clip_offsets(resource)?;
    let mut held = resource.clone();
    let mut moved = 0;
    for (c, clip) in resource.clips.iter().enumerate() {
        let Some(&clip_at) = clip_ats.get(c) else {
            continue;
        };
        match &clip.play {
            ClipPlay::One {
                animation,
                start,
                end,
                ..
            } if *animation == at => {
                put(out, clip_at + 0x90, &(start * scale).to_le_bytes());
                put(out, clip_at + 0x94, &(end * scale).to_le_bytes());
                moved += 1;
            }
            ClipPlay::Groups { groups, .. } => {
                for (g, group) in groups.iter().enumerate() {
                    for (e, entry) in group.entries.iter().enumerate() {
                        if entry.animation != Some(at) || entry.end <= entry.start {
                            continue;
                        }
                        let place = EntryAt {
                            clip: c,
                            group: g,
                            entry: e,
                        };
                        let window = [entry.start * scale, entry.end * scale];
                        entry_window(&p, out, &mut held, clip_at, place, window, None)?;
                        moved += 1;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(moved)
}

/// Refuses `animation`, as written, where a DOF a track gave decodes at a frame further from the
/// value given than the tolerance, a rotation compared on either side.
// A sample at a frame's time lands within a rounding of the frame, so a value may take that much
// of the step to the next frame.
fn verify(
    animation: &Animation,
    source: &[Option<usize>],
    with: &Replacement,
) -> Result<(), AnimError> {
    let times: Vec<f32> = (0..animation.frames)
        .map(|f| animation.internal_frame_to_time(f32::from(f)))
        .collect();
    for (d, from) in source.iter().enumerate() {
        let Some(t) = from else {
            continue;
        };
        let want = &with.tracks[*t].values;
        let kind = animation.dofs[d].kind.raw();
        let n = components(kind);
        let got = animation.sample_each(d, times.iter().copied())?;
        for (f, (w, g)) in want.iter().zip(&got).enumerate() {
            let w = match kind {
                0 => {
                    let length = dot(w, w).sqrt();
                    w.map(|c| c / length)
                }
                _ => *w,
            };
            let largest = |v: &mut dyn Iterator<Item = f32>| v.fold(0.0f32, f32::max);
            let step = |o: Option<&[f32; 4]>| {
                o.map_or(0.0, |o| largest(&mut (0..n).map(|c| (o[c] - w[c]).abs())))
            };
            let before = f.checked_sub(1).and_then(|p| want.get(p));
            let jump = step(want.get(f + 1)).max(step(before));
            let g = g.components;
            let off = |sign: f32| largest(&mut (0..n).map(|c| (w[c] - sign * g[c]).abs()));
            let off = match kind {
                0 => off(1.0).min(off(-1.0)),
                _ => off(1.0),
            };
            let size = largest(&mut w[..n].iter().map(|c| c.abs()));
            let slack = with.tolerance + 1e-5 * jump + 1e-6 * (1.0 + size);
            if off > slack {
                return Err(unwritten(format!(
                    "DOF {d} of animation {:?} decodes at frame {f} {off} from the value given, past the tolerance {}; nothing is written",
                    animation.name, with.tolerance
                )));
            }
        }
    }
    Ok(())
}
