//! A glTF document's animations as curves: each channel's node by name, the property it drives,
//! its key times and values, and how it goes from one key to the next.
//!
//! ⚠ A value is the node's own local transform, as glTF states it: no basis is applied, so a
//! curve on a node the exporter turned to Y-up carries that turn.

use std::path::Path;

use glam::Quat;
use serde::Deserialize;

use super::{fail, floats, load_glb, load_gltf, u32_at, Loaded, Read, ReadError, GLB_MAGIC};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Property {
    Translation,
    Rotation,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

/// One channel of an animation, read whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    /// The node's name; empty for a node with none.
    pub node: String,
    pub property: Property,
    pub interpolation: Interpolation,
    /// Seconds, each later than the one before.
    pub times: Vec<f32>,
    /// x, y, z and w, one a key; three a key for a cubic spline: in-tangent, value, out-tangent.
    pub values: Vec<[f32; 4]>,
}

/// One animation of a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Animation {
    pub name: String,
    pub curves: Vec<Curve>,
    /// Each channel that is no curve here, said as what it drives.
    pub skipped: Vec<String>,
}

#[derive(Deserialize)]
struct AnimationJson {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    channels: Vec<ChannelJson>,
    #[serde(default)]
    samplers: Vec<SamplerJson>,
}

#[derive(Deserialize)]
struct ChannelJson {
    sampler: usize,
    target: TargetJson,
}

#[derive(Deserialize)]
struct TargetJson {
    #[serde(default)]
    node: Option<usize>,
    path: String,
}

#[derive(Deserialize)]
struct SamplerJson {
    input: usize,
    output: usize,
    #[serde(default)]
    interpolation: Option<String>,
}

/// Every animation of a `.glb` or a `.gltf`, whose `.bin` lies beside `path`.
pub fn load_animations(path: &Path, bytes: &[u8]) -> Read<Vec<Animation>> {
    let loaded = if bytes.len() >= 12 && u32_at(bytes, 0)? == GLB_MAGIC {
        load_glb(bytes)?
    } else {
        load_gltf(path, bytes)?
    };
    let mut out = Vec::with_capacity(loaded.beyond.animations.len());
    for (a, value) in loaded.beyond.animations.iter().enumerate() {
        let json: AnimationJson = serde_json::from_value(value.clone())
            .map_err(|e| ReadError(format!("animation {a} does not parse: {e}")))?;
        out.push(animation(&loaded, a, json)?);
    }
    Ok(out)
}

fn animation(loaded: &Loaded, a: usize, json: AnimationJson) -> Read<Animation> {
    let mut out = Animation {
        name: json.name.unwrap_or_else(|| format!("animation {a}")),
        ..Animation::default()
    };
    for (c, channel) in json.channels.iter().enumerate() {
        let property = match channel.target.path.as_str() {
            "translation" => Property::Translation,
            "rotation" => Property::Rotation,
            "scale" => Property::Scale,
            other => {
                out.skipped.push(format!("channel {c} drives {other}"));
                continue;
            }
        };
        let Some(node) = channel.target.node else {
            out.skipped.push(format!("channel {c} names no node"));
            continue;
        };
        let Some(node) = loaded.document.nodes.get(node) else {
            return fail(format!(
                "channel {c} of animation {a} names node {node}, past the end"
            ));
        };
        let Some(sampler) = json.samplers.get(channel.sampler) else {
            return fail(format!(
                "channel {c} of animation {a} names sampler {}, past the end",
                channel.sampler
            ));
        };
        let interpolation = match sampler.interpolation.as_deref().unwrap_or("LINEAR") {
            "LINEAR" => Interpolation::Linear,
            "STEP" => Interpolation::Step,
            "CUBICSPLINE" => Interpolation::CubicSpline,
            other => {
                return fail(format!(
                "sampler {} of animation {a} interpolates by {other}, which glTF does not define",
                channel.sampler
            ))
            }
        };
        let times: Vec<f32> = (floats(loaded, sampler.input, 1)?.into_iter())
            .map(|v| v[0])
            .collect();
        let rising = times.windows(2).all(|w| w[0] < w[1]);
        if times.is_empty() || !rising || times.iter().any(|t| !t.is_finite()) {
            return fail(format!(
                "the key times of sampler {} of animation {a} are not finite times that rise",
                channel.sampler
            ));
        }
        let width = if property == Property::Rotation { 4 } else { 3 };
        let values = floats(loaded, sampler.output, width)?;
        let per = if interpolation == Interpolation::CubicSpline {
            3
        } else {
            1
        };
        if values.len() != per * times.len() || values.iter().flatten().any(|v| !v.is_finite()) {
            return fail(format!(
                "sampler {} of animation {a} holds {} finite value(s) for {} key(s), where it needs {per} a key",
                channel.sampler,
                values.len(),
                times.len()
            ));
        }
        out.curves.push(Curve {
            node: node.name.clone().unwrap_or_default(),
            property,
            interpolation,
            times,
            values,
        });
    }
    Ok(out)
}

impl Curve {
    /// The value at `time` seconds, held at the first key before it and at the last after it.
    // A rotation between two linear keys is their spherical blend, and a cubic one is made unit,
    // as glTF says.
    pub fn sample(&self, time: f32) -> [f32; 4] {
        let per = if self.interpolation == Interpolation::CubicSpline {
            3
        } else {
            1
        };
        let value = |k: usize| self.values[per * k + per / 2];
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            return value(0);
        }
        if time >= self.times[last] {
            return value(last);
        }
        let k = self.times.partition_point(|t| *t <= time) - 1;
        let (t0, t1) = (self.times[k], self.times[k + 1]);
        let dt = t1 - t0;
        let u = (time - t0) / dt;
        let rotation = self.property == Property::Rotation;
        let (a, b) = (value(k), value(k + 1));
        match self.interpolation {
            Interpolation::Step => a,
            Interpolation::Linear if rotation => (Quat::from_array(a).normalize())
                .slerp(Quat::from_array(b).normalize(), u)
                .to_array(),
            Interpolation::Linear => std::array::from_fn(|c| a[c] + (b[c] - a[c]) * u),
            Interpolation::CubicSpline => {
                let (out_tangent, in_tangent) = (self.values[3 * k + 2], self.values[3 * (k + 1)]);
                let (u2, u3) = (u * u, u * u * u);
                let h = [
                    2.0 * u3 - 3.0 * u2 + 1.0,
                    u3 - 2.0 * u2 + u,
                    -2.0 * u3 + 3.0 * u2,
                    u3 - u2,
                ];
                let v: [f32; 4] = std::array::from_fn(|c| {
                    h[0] * a[c]
                        + h[1] * dt * out_tangent[c]
                        + h[2] * b[c]
                        + h[3] * dt * in_tangent[c]
                });
                if rotation {
                    Quat::from_array(v).normalize().to_array()
                } else {
                    v
                }
            }
        }
    }
}

impl Animation {
    /// The first key time of any curve; 0 for an animation of none.
    pub fn start(&self) -> f32 {
        let first = self
            .curves
            .iter()
            .map(|c| c.times[0])
            .fold(f32::INFINITY, f32::min);
        if first.is_finite() {
            first
        } else {
            0.0
        }
    }

    /// Seconds from [`Animation::start`] to the last key time of any curve.
    pub fn duration(&self) -> f32 {
        let last = (self.curves.iter())
            .filter_map(|c| c.times.last().copied())
            .fold(f32::NEG_INFINITY, f32::max);
        if last.is_finite() {
            last - self.start()
        } else {
            0.0
        }
    }
}
