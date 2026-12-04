//! What a cutscene's clips give at a time: a cast member's mover, and the camera's place, turn and
//! field of view, from a `cin@` clip dictionary and the animation sets it names.

use crate::gta6::anim::{AnimError, AnimResource, Animation, Clip, ClipPlay};

/// A `cin@` clip dictionary with the bodies of the animation sets its clips play.
#[derive(Debug, Clone)]
pub struct ClipSource {
    pub dictionary: AnimResource,
    pub sets: Vec<AnimResource>,
}

/// A place and a turn: metres, and a quaternion `[x, y, z, w]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
}

/// Where a camera clip puts the camera: Y is the way it looks and Z its up (inferred, as RAGE's
/// camera frames are), and its vertical field of view in degrees where the clip states one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub placed: Placed,
    pub fov: Option<f32>,
}

impl ClipSource {
    /// The clip whose name hashes to `name`: a clip's key holds that hash in its low word.
    pub fn clip(&self, name: u32) -> Option<&Clip> {
        (self.dictionary.clips.iter()).find(|c| c.key as u32 == name)
    }

    /// The animation stored under `key`, in the dictionary's own sets or the set bodies'.
    fn by_key(&self, key: u32) -> Option<&Animation> {
        (std::iter::once(&self.dictionary).chain(&self.sets))
            .flat_map(|r| &r.sets)
            .flat_map(|s| &s.animations)
            .find(|a| a.key == key)
    }

    /// The animation and the time in it that `clip` plays `time` seconds into it.
    pub fn at(&self, clip: &Clip, time: f32) -> Option<(&Animation, f32)> {
        match &clip.play {
            ClipPlay::One {
                animation,
                key,
                start,
                end,
                rate,
            } => {
                let indexed = (self.dictionary.sets.get(animation.set))
                    .and_then(|s| s.animations.get(animation.animation))
                    .filter(|a| a.key == *key);
                let found = indexed.or_else(|| self.by_key(*key))?;
                let t = (start + rate * time.max(0.0)).clamp(start.min(*end), start.max(*end));
                Some((found, t))
            }
            ClipPlay::Groups { groups, .. } => {
                // Groups play one after another; the last holds past its end.
                let mut left = time.max(0.0);
                let mut picked = None;
                for group in groups {
                    picked = Some((group, left));
                    if left <= group.duration {
                        break;
                    }
                    left -= group.duration;
                }
                let (group, local) = picked?;
                let local = local.clamp(0.0, group.duration.max(0.0));
                let entry = group.entries.first()?;
                let indexed = (entry.animation).and_then(|at| {
                    self.dictionary
                        .sets
                        .get(at.set)?
                        .animations
                        .get(at.animation)
                });
                let found = indexed.or_else(|| self.by_key(entry.key))?;
                let t = (entry.start + entry.rate * local)
                    .clamp(entry.start.min(entry.end), entry.start.max(entry.end));
                Some((found, t))
            }
            ClipPlay::Unresolved => None,
        }
    }
}

/// How long `clip` plays, in seconds.
pub fn length(clip: &Clip) -> f32 {
    match &clip.play {
        ClipPlay::One {
            start, end, rate, ..
        } if *rate > 0.0 => (end - start).abs() / rate,
        ClipPlay::Groups { total, .. } => *total,
        _ => 0.0,
    }
}

/// The first DOF of `animation` whose track is `track`.
fn dof(animation: &Animation, track: &str) -> Option<usize> {
    (animation.dofs.iter()).position(|d| d.track_name() == Some(track))
}

fn vector(animation: &Animation, track: &str, time: f32) -> Result<Option<[f32; 3]>, AnimError> {
    let Some(d) = dof(animation, track) else {
        return Ok(None);
    };
    let s = animation.sample(d, time)?;
    let [x, y, z, _] = s.components;
    let v = [x, y, z];
    Ok((s.count >= 3 && v.iter().all(|c| c.is_finite())).then_some(v))
}

fn rotation(animation: &Animation, track: &str, time: f32) -> Result<Option<[f32; 4]>, AnimError> {
    let Some(d) = dof(animation, track) else {
        return Ok(None);
    };
    let s = animation.sample(d, time)?;
    let q = s.components;
    let length = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    let usable = s.count == 4 && length.is_finite() && length > 1e-6;
    Ok(usable.then(|| q.map(|c| c / length)))
}

/// Where the mover tracks put a cast member at `time` seconds into `animation`; none where it has
/// neither track.
pub fn mover(animation: &Animation, time: f32) -> Result<Option<Placed>, AnimError> {
    let position = vector(animation, "moverAbsoluteTranslation", time)?;
    let rotation = rotation(animation, "moverAbsoluteRotation", time)?;
    if position.is_none() && rotation.is_none() {
        return Ok(None);
    }
    Ok(Some(Placed {
        position: position.unwrap_or([0.0; 3]),
        rotation: rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]),
    }))
}

/// Where the camera tracks put the camera at `time` seconds into `animation`; none where it has no
/// camera place.
pub fn camera(animation: &Animation, time: f32) -> Result<Option<CameraPose>, AnimError> {
    let Some(position) = vector(animation, "cameraTranslation", time)? else {
        return Ok(None);
    };
    let rotation = rotation(animation, "cameraRotation", time)?.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let fov = match dof(animation, "cameraFieldOfView") {
        Some(d) => {
            let s = animation.sample(d, time)?;
            let fov = s.components[0];
            (s.count >= 1 && fov.is_finite() && fov > 0.0).then_some(fov)
        }
        None => None,
    };
    Ok(Some(CameraPose {
        placed: Placed { position, rotation },
        fov,
    }))
}

/// `v` turned by the unit quaternion `q`, `[x, y, z, w]`.
pub fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    // t = 2 (q.xyz × v); v' = v + w t + q.xyz × t
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn_about_z_takes_y_to_minus_x() {
        let half = std::f32::consts::FRAC_PI_4;
        let q = [0.0, 0.0, half.sin(), half.cos()];
        let [x, y, z] = rotate(q, [0.0, 1.0, 0.0]);
        assert!(
            (x + 1.0).abs() < 1e-6 && y.abs() < 1e-6 && z.abs() < 1e-6,
            "{x} {y} {z}"
        );
    }
}
