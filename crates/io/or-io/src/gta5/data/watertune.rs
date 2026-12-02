//! `watertune.xml`: the numbers the level's sea is drawn with, one value an element under one root.
//!
//! The reader types the members of the root below; whatever else a document states is passed over.

use super::timecycle::{attr, tokens, Token};

/// The numbers the sea is drawn with.
#[derive(Debug, Clone, PartialEq)]
pub struct CMainWaterTune {
    /// Red, green, blue and alpha, each of 255: its alpha is the opacity of the sea where a quad states none.
    pub water_color: [u8; 4],
    pub ripple_scale: f32,
    pub ocean_foam_scale: f32,
    pub specular_falloff: f32,
    pub fog_pierce_intensity: f32,
    pub refraction_blend: f32,
    pub refraction_exponent: f32,
    /// The south-west corner of the rectangle of the level the water's fog map is laid over, in metres.
    pub fog_min: [f32; 2],
    /// Its north-east corner.
    pub fog_max: [f32; 2],
}

impl Default for CMainWaterTune {
    /// What a member a document does not state is: nought, but for the two the game gives a value of their own.
    fn default() -> Self {
        Self {
            water_color: [0; 4],
            ripple_scale: 0.0,
            ocean_foam_scale: 0.0,
            specular_falloff: 0.0,
            fog_pierce_intensity: 0.0,
            refraction_blend: 0.5,
            refraction_exponent: 0.25,
            fog_min: [0.0; 2],
            fog_max: [0.0; 2],
        }
    }
}

/// Why a text is no water tuning file.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum WaterTuneError {
    #[error("the document has no root element")]
    NoRoot,
    #[error("the document's root is <{0}>, which is no water tuning")]
    NotATune(String),
    #[error("<{element}> holds `{text}`, which is no number")]
    NotANumber { element: String, text: String },
}

/// Whether `leaf` is the name of a water tuning file: `watertune.xml`, or one a pack adds as `watertune_*.xml`.
pub fn is_water_tune_file(leaf: &str) -> bool {
    let name = leaf.to_ascii_lowercase();
    name == "watertune.xml" || (name.starts_with("watertune_") && name.ends_with(".xml"))
}

fn number(element: &str, text: &str) -> Result<f32, WaterTuneError> {
    (text.trim().parse::<f32>()).map_err(|_| WaterTuneError::NotANumber {
        element: element.to_owned(),
        text: text.to_owned(),
    })
}

/// A colour stated as eight hexadecimal digits, alpha first, as red, green, blue and alpha.
fn colour(element: &str, text: &str) -> Result<[u8; 4], WaterTuneError> {
    let digits = text.trim();
    let digits = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
        .unwrap_or(digits);
    let packed = u32::from_str_radix(digits, 16).map_err(|_| WaterTuneError::NotANumber {
        element: element.to_owned(),
        text: text.to_owned(),
    })?;
    let [alpha, red, green, blue] = packed.to_be_bytes();
    Ok([red, green, blue, alpha])
}

impl CMainWaterTune {
    /// The tuning the XML text `text` states.
    pub fn parse(text: &str) -> Result<Self, WaterTuneError> {
        let mut tune = Self::default();
        let (mut depth, mut seen_root) = (0usize, false);
        for token in tokens(text) {
            match token {
                Token::Open { name, attrs, empty } => {
                    if !seen_root {
                        if !name.to_ascii_lowercase().contains("watertune") {
                            return Err(WaterTuneError::NotATune(name.to_owned()));
                        }
                        seen_root = true;
                    }
                    if depth == 1 {
                        let value = attr(attrs, "value");
                        let pair = || -> Result<Option<[f32; 2]>, WaterTuneError> {
                            match (attr(attrs, "x"), attr(attrs, "y")) {
                                (Some(x), Some(y)) => {
                                    Ok(Some([number(name, x)?, number(name, y)?]))
                                }
                                _ => Ok(None),
                            }
                        };
                        let one = |slot: &mut f32| -> Result<(), WaterTuneError> {
                            if let Some(value) = value {
                                *slot = number(name, value)?;
                            }
                            Ok(())
                        };
                        match name {
                            "WaterColor" => {
                                if let Some(value) = value {
                                    tune.water_color = colour(name, value)?;
                                }
                            }
                            "RippleScale" => one(&mut tune.ripple_scale)?,
                            "OceanFoamScale" => one(&mut tune.ocean_foam_scale)?,
                            "SpecularFalloff" => one(&mut tune.specular_falloff)?,
                            "FogPierceIntensity" => one(&mut tune.fog_pierce_intensity)?,
                            "RefractionBlend" => one(&mut tune.refraction_blend)?,
                            "RefractionExponent" => one(&mut tune.refraction_exponent)?,
                            "FogMin" => tune.fog_min = pair()?.unwrap_or(tune.fog_min),
                            "FogMax" => tune.fog_max = pair()?.unwrap_or(tune.fog_max),
                            _ => {}
                        }
                    }
                    if !empty {
                        depth += 1;
                    }
                }
                Token::Text(_) => {}
                Token::Close(_) => depth = depth.saturating_sub(1),
            }
        }
        match seen_root {
            true => Ok(tune),
            false => Err(WaterTuneError::NoRoot),
        }
    }

    /// The opacity of the sea where a quad states none, from nought to one.
    pub fn default_opacity(&self) -> f32 {
        f32::from(self.water_color[3]) / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CMainWaterTune>
  <WaterColor value="0x1A102030" />
  <RippleScale value="0.04" />
  <OceanFoamScale value="0.05" />
  <SpecularFalloff value="1118.0" />
  <FogPierceIntensity value="2.5" />
  <WaterCycleDepth value="30.0" />
  <FogMin x="-4000.0" y="-4000.5" />
  <FogMax x="4500.0" y="8000.0" />
</CMainWaterTune>"#;

    #[test]
    fn a_tuning_is_read_member_by_member_and_one_it_does_not_state_is_the_games_own() {
        let tune = CMainWaterTune::parse(STATED).expect("it reads");
        // Alpha first in the text: 0x1A of 255, then red, green and blue.
        assert_eq!(tune.water_color, [0x10, 0x20, 0x30, 0x1A]);
        assert_eq!(tune.default_opacity(), 26.0 / 255.0);
        assert_eq!(
            (tune.ripple_scale, tune.ocean_foam_scale),
            ("0.04".parse().unwrap(), "0.05".parse().unwrap())
        );
        assert_eq!(tune.specular_falloff, 1118.0);
        assert_eq!(tune.fog_pierce_intensity, 2.5);
        assert_eq!(
            (tune.fog_min, tune.fog_max),
            ([-4000.0, -4000.5], [4500.0, 8000.0])
        );
        // Neither is stated: the game's own.
        assert_eq!(
            (tune.refraction_blend, tune.refraction_exponent),
            (0.5, 0.25)
        );
    }

    #[test]
    fn what_is_no_tuning_is_refused() {
        assert_eq!(CMainWaterTune::parse(""), Err(WaterTuneError::NoRoot));
        assert_eq!(
            CMainWaterTune::parse("<WaterData/>"),
            Err(WaterTuneError::NotATune("WaterData".to_owned()))
        );
        let bad = "<CMainWaterTune><RippleScale value=\"wide\"/></CMainWaterTune>";
        assert_eq!(
            CMainWaterTune::parse(bad),
            Err(WaterTuneError::NotANumber {
                element: "RippleScale".to_owned(),
                text: "wide".to_owned()
            })
        );
        assert!(
            is_water_tune_file("WaterTune.xml") && is_water_tune_file("watertune_heistisland.xml")
        );
        assert!(!is_water_tune_file("water.xml"));
    }
}
