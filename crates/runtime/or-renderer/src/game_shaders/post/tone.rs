//! How a lit frame is mapped to the screen: the filmic curve the install's visual settings and the moment's timecycle give, and the exposure that brings the light of the moment into the range the screen holds.

use std::collections::BTreeMap;

use or_io::gta5::data::timecycle::Keyframe;

use crate::game_shaders::lighting::Lighting;
use crate::game_shaders::meter::Metering;

/// The parameters of one filmic curve, as the game's tone mapping reads them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filmic {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
    /// The white point: the value the curve maps to one.
    pub w: f32,
}

impl Filmic {
    fn first(self) -> Vec<f32> {
        vec![self.a, self.b, self.c, self.d]
    }

    fn second(self) -> Vec<f32> {
        vec![self.e, self.f, self.w, 0.0]
    }

    /// What the timecycle states for the curve `which` (`"dark"` or `"bright"`).
    fn from_keyframe(keyframe: &Keyframe, which: &str) -> Self {
        // The dark curve is the one with no suffix
        let suffix = if which == "bright" { "_bright" } else { "" };
        let var =
            |name: &str| keyframe.get_or(&format!("postfx_tonemap_filmic_{name}{suffix}"), 0.0);
        Self {
            a: var("a"),
            b: var("b"),
            c: var("c"),
            d: var("d"),
            e: var("e"),
            f: var("f"),
            w: var("w"),
        }
    }
}

/// What the install's visual settings state of the tone mapping and of the exposure, which a day carries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneSettings {
    pub bright: Filmic,
    pub dark: Filmic,
    /// The exposures, in stops, at which the bright and the dark curve are used whole.
    pub bright_exposure: f32,
    pub dark_exposure: f32,
    /// The curve from the average luminance of a frame to the exposure that suits it: `scale * luminance.powf(power) + offset`.
    pub curve_scale: f32,
    pub curve_power: f32,
    pub curve_offset: f32,
    /// How much of each size of blur of the bloom is added to the next size up: the large, the medium and the small.
    pub bloom_blend: [f32; 3],
    /// How a measured exposure follows the last frame's: what the difference is multiplied by, the most and the least a step is, and the difference under which none is taken.
    pub adaptation_step_mult: f32,
    pub adaptation_max_step: f32,
    pub adaptation_min_step: f32,
    pub adaptation_threshold: f32,
}

impl Default for ToneSettings {
    /// What the game holds where the visual settings say nothing.
    fn default() -> Self {
        let curve = |e: f32| Filmic {
            a: 0.22,
            b: 0.3,
            c: 0.10,
            d: 0.20,
            e,
            f: 0.30,
            w: 4.0,
        };
        Self {
            bright: curve(0.01),
            dark: curve(0.01),
            bright_exposure: -2.0,
            dark_exposure: 3.0,
            curve_scale: -106.689_07,
            curve_power: 4.189_701_5e-3,
            curve_offset: 104.603_64,
            bloom_blend: [0.5, 0.5, 1.0],
            adaptation_step_mult: 9.0,
            adaptation_max_step: 15.0,
            adaptation_min_step: 0.15,
            adaptation_threshold: 0.0,
        }
    }
}

impl ToneSettings {
    /// The settings `get` reads from the visual settings by name, each with the game's own value where there is none.
    pub fn from_visual(get: &dyn Fn(&str, f32) -> f32) -> Self {
        let default = Self::default();
        let curve = |which: &str, base: Filmic| Filmic {
            a: get(&format!("Tonemapping.{which}.filmic.A"), base.a),
            b: get(&format!("Tonemapping.{which}.filmic.B"), base.b),
            c: get(&format!("Tonemapping.{which}.filmic.C"), base.c),
            d: get(&format!("Tonemapping.{which}.filmic.D"), base.d),
            e: get(&format!("Tonemapping.{which}.filmic.E"), base.e),
            f: get(&format!("Tonemapping.{which}.filmic.F"), base.f),
            w: get(&format!("Tonemapping.{which}.filmic.W"), base.w),
        };
        Self {
            bright: curve("bright", default.bright),
            dark: curve("dark", default.dark),
            bright_exposure: get(
                "Tonemapping.bright.filmic.exposure",
                default.bright_exposure,
            ),
            dark_exposure: get("Tonemapping.dark.filmic.exposure", default.dark_exposure),
            curve_scale: get("Exposure.curve.scale", default.curve_scale),
            curve_power: get("Exposure.curve.power", default.curve_power),
            curve_offset: get("Exposure.curve.offset", default.curve_offset),
            bloom_blend: [
                get("bloom.blurblendmult.large", default.bloom_blend[0]),
                get("bloom.blurblendmult.med", default.bloom_blend[1]),
                get("bloom.blurblendmult.small", default.bloom_blend[2]),
            ],
            adaptation_step_mult: get("Adaptation.step.size.mult", default.adaptation_step_mult),
            adaptation_max_step: get("Adaptation.max.step.size", default.adaptation_max_step),
            adaptation_min_step: get("Adaptation.min.step.size", default.adaptation_min_step),
            adaptation_threshold: get("Adaptation.threshold", default.adaptation_threshold),
        }
    }

    /// The exposure, in stops, for a frame whose average luminance is `luminance`, with the moment's `tweak` added, held between the least and the most the moment allows.
    pub fn exposure(&self, luminance: f32, tweak: f32, least: f32, most: f32) -> f32 {
        let wanted = self.curve_scale * luminance.max(1e-6).powf(self.curve_power)
            + self.curve_offset
            + tweak;
        wanted.clamp(least.min(most), most)
    }
}

/// The luminance of a colour.
fn luminance(c: glam::Vec3) -> f32 {
    c.dot(glam::Vec3::new(0.2125, 0.7154, 0.0721))
}

/// The average luminance of a frame that is a middling grey surface lit by the light of a moment: half of the sun and the ambient light a surface turned up and one turned down share.
///
/// ⚠ The game measures it from the frame it has drawn, and a drawable alone in the viewport is not the scene it tunes the curve for, so this stands in for the measure.
pub fn expected_luminance(lighting: &Lighting) -> f32 {
    const MIDDLE_GREY: f32 = 0.2;
    let sun = luminance(lighting.directional_colour.truncate());
    let [down, up] = lighting.natural_ambient;
    let ambient = (luminance(down.truncate()) + luminance(up.truncate())) * 0.5;
    MIDDLE_GREY * (sun * 0.5 + ambient)
}

/// What a moment states of the bloom: the brightness from which the light of a frame is put back over it, how wide the edge of that is, and how much of it comes back.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bloom {
    pub threshold: f32,
    pub width: f32,
    pub intensity: f32,
}

impl Bloom {
    /// The variable of the post-processing buffer the bright pass reads: where the brightness starts, the intensity, and one over the span from where it starts to where it is whole.
    pub fn params(&self) -> [f32; 4] {
        let (threshold, span) = if self.width > 0.0 {
            let most = (self.threshold + self.width * 0.5).max(0.0);
            let least = (self.threshold - self.width * 0.5).max(0.0);
            (least, 1.0 / (most - least).max(1e-4))
        } else {
            (self.threshold, 1.0)
        };
        [threshold, self.intensity, span, 0.0]
    }

    /// How much of the blurred light is put back: a quarter of the intensity.
    pub fn amount(&self) -> f32 {
        self.intensity * 0.25
    }
}

/// The tone mapping of one frame: the curve to map by, and the exposure to map it at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub bright: Filmic,
    pub dark: Filmic,
    pub bright_exposure: f32,
    pub dark_exposure: f32,
    /// The exposure, in stops.
    pub stops: f32,
    /// The colour correction of the moment.
    pub correct: [f32; 4],
    pub shift: [f32; 4],
    pub desaturation: f32,
    pub bloom: Bloom,
    /// How much of each size of blur of the bloom is added to the next size up.
    pub bloom_blend: [f32; 3],
    /// What the game works the exposure of a measured frame out by.
    pub metering: Metering,
    /// How the corners of the picture are darkened: how strongly, the radius it begins at and how hard its edge is, and the colour they are taken towards.
    pub vignetting: [f32; 3],
    pub vignetting_colour: [f32; 3],
}

/// The power the game's composite pass raises a mapped colour to for a screen of the gamma the game takes where a person set none.
pub const GAMMA: f32 = 1.0 / 2.2;

impl Tone {
    /// The tone of a frame lit by `lighting`, mapped at the exposure `settings` give it, with what `keyframe` states for the moment where there is one.
    pub fn new(settings: &ToneSettings, keyframe: Option<&Keyframe>, lighting: &Lighting) -> Self {
        let empty = Keyframe::default();
        let moment = keyframe.unwrap_or(&empty);
        let mut tone = Self {
            bright: settings.bright,
            dark: settings.dark,
            bright_exposure: settings.bright_exposure,
            dark_exposure: settings.dark_exposure,
            stops: 0.0,
            correct: [
                moment.get_or("postfx_correct_col_r", 1.0),
                moment.get_or("postfx_correct_col_g", 1.0),
                moment.get_or("postfx_correct_col_b", 1.0),
                moment.get_or("postfx_correct_cutoff", 0.0),
            ],
            shift: [
                moment.get_or("postfx_shift_col_r", 1.0),
                moment.get_or("postfx_shift_col_g", 1.0),
                moment.get_or("postfx_shift_col_b", 1.0),
                moment.get_or("postfx_shift_cutoff", 0.05),
            ],
            desaturation: moment.get_or("postfx_desaturation", 1.0),
            bloom: Bloom {
                threshold: moment.get_or("postfx_bright_pass_thresh", 0.0),
                width: moment.get_or("postfx_bright_pass_thresh_width", 0.0),
                intensity: moment.get_or("postfx_intensity_bloom", 0.0),
            },
            bloom_blend: settings.bloom_blend,
            metering: Metering {
                curve_scale: settings.curve_scale,
                curve_power: settings.curve_power,
                curve_offset: settings.curve_offset,
                tweak: moment.get_or("postfx_exposure", 0.0),
                least: moment.get_or("postfx_exposure_min", -3.5),
                most: moment.get_or("postfx_exposure_max", 5.0),
                step_mult: settings.adaptation_step_mult,
                max_step: settings.adaptation_max_step,
                min_step: settings.adaptation_min_step,
                threshold: settings.adaptation_threshold,
            },
            vignetting: [
                moment.get_or("postfx_vignetting_intensity", 0.0),
                moment.get_or("postfx_vignetting_radius", 0.0),
                moment.get_or("postfx_vignetting_contrast", 0.0),
            ],
            vignetting_colour: [
                moment.get_or("postfx_vignetting_col_r", 0.0),
                moment.get_or("postfx_vignetting_col_g", 0.0),
                moment.get_or("postfx_vignetting_col_b", 0.0),
            ],
        };
        // A moment may state its own curves in place of the install's: the dark one alone for both, or each
        let dark_stated = moment.get_or("postfx_tonemap_filmic_override_dark", 0.0) > 0.0;
        let bright_stated = moment.get_or("postfx_tonemap_filmic_override_bright", 0.0) > 0.0;
        if dark_stated || bright_stated {
            tone.dark = Filmic::from_keyframe(moment, "dark");
            tone.dark_exposure =
                moment.get_or("postfx_tonemap_filmic_exposure_dark", tone.dark_exposure);
            if bright_stated {
                tone.bright = Filmic::from_keyframe(moment, "bright");
                tone.bright_exposure = moment.get_or(
                    "postfx_tonemap_filmic_exposure_bright",
                    tone.bright_exposure,
                );
            } else {
                tone.bright = tone.dark;
                tone.bright_exposure = tone.dark_exposure;
            }
        }
        tone.stops = settings.exposure(
            expected_luminance(lighting),
            moment.get_or("postfx_exposure", 0.0),
            moment.get_or("postfx_exposure_min", -3.5),
            moment.get_or("postfx_exposure_max", 5.0),
        );
        tone
    }

    /// How far the curve is blended from the bright one to the dark.
    fn dark_share(&self) -> f32 {
        let range = self.dark_exposure - self.bright_exposure;
        match range == 0.0 {
            true => 1.0,
            false => ((self.stops - self.bright_exposure) / range).clamp(0.0, 1.0),
        }
    }

    /// One over the white point of the curve this exposure maps by, which the bright pass divides the light by.
    pub fn one_over_white_point(&self) -> f32 {
        let t = self.dark_share();
        1.0 / (self.bright.w + (self.dark.w - self.bright.w) * t).max(1e-4)
    }

    /// The texel the passes read the exposure from: the factor it scales the light by, and the stops it is.
    pub fn adaptation(&self) -> [f32; 2] {
        [self.stops.exp2(), self.stops]
    }

    /// [`Self::adaptation`] as the bytes of a texel of the format a measured exposure is kept in: the stops are those it is heading for as well, and no luminance was measured.
    pub fn adaptation_texel(&self) -> Vec<u8> {
        let [scale, stops] = self.adaptation();
        let halves = [scale, stops, stops, 0.0].into_iter();
        halves
            .flat_map(|v| or_io::half::f32_to_half(v).to_le_bytes())
            .collect()
    }

    /// The tone mapping variables of the post-processing constant buffer, by name.
    pub fn values(&self) -> BTreeMap<&'static str, Vec<f32>> {
        // The two curves are blended by how the exposure sits between theirs
        let range = if self.dark_exposure == self.bright_exposure {
            1.0
        } else {
            self.dark_exposure - self.bright_exposure
        };
        BTreeMap::from([
            ("BrightTonemapParams0", self.bright.first()),
            ("BrightTonemapParams1", self.bright.second()),
            ("DarkTonemapParams0", self.dark.first()),
            ("DarkTonemapParams1", self.dark.second()),
            (
                "TonemapParams",
                vec![1.0 / range, -self.bright_exposure / range],
            ),
            ("ColorCorrectHighLum", self.correct.to_vec()),
            ("ColorShiftLowLum", self.shift.to_vec()),
            ("Desaturate", vec![self.desaturation]),
        ])
    }
}

impl Tone {
    /// The variables the game's composite pass reads beside those of [`Self::values`], by name: the bloom it adds, the vignette, and the gamma of the screen.
    // ⚠ What the pass reads beyond these is left at nought, at which each does nothing: the blur of what lies far, the rays of the sun, and what the lens leaves on the picture.
    pub fn composite_values(&self) -> BTreeMap<&'static str, Vec<f32>> {
        let [intensity, radius, contrast] = self.vignetting;
        let [red, green, blue] = self.vignetting_colour;
        BTreeMap::from([
            ("BloomParams", self.bloom.params().to_vec()),
            (
                "VignettingParams",
                vec![
                    1.0 - intensity,
                    radius,
                    1.0 + (radius - 1.0) * contrast,
                    0.0,
                ],
            ),
            ("VignettingColor", vec![red, green, blue, 0.0]),
            ("Gamma", vec![GAMMA]),
        ])
    }
}

#[cfg(test)]
mod tests;
