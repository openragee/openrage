//! `branchbend_windsettings.xml`: the numbers every tree is bent by the wind with, one value an element under one root.
//!
//! The reader types the members of the root below; whatever else a document states is passed over.

use super::timecycle::{attr, tokens, Token};

const ROOT: &str = "CCustomShaderEffectTree__BRANCH_BEND_AND_TRI_WAVE_MICRO_MOVEMENTS_GLOBALS";

/// The numbers every tree is bent by the wind with.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchBendAndTriWaveMicroMovementsGlobals {
    /// The wind speeds, in metres a second, at which a leaf moves as in a low wind and as in a high one.
    pub um_low_wind: f32,
    pub um_high_wind: f32,
    /// How far each part of the direction of the three winds beside the main one is moved from it.
    pub wind_variation_range: f32,
    /// What the speed of each of those three is of the main one's.
    pub wind_variation_scales: [f32; 3],
    /// How fast a vertex moves between the four winds, for each of its two waves.
    pub wind_variation_blend_wave_freq: [f32; 2],
    /// The seconds between two samples of the wind at a tree.
    pub wind_smooth_change_control_point_interval: f32,
    /// The wind speed a bend is held under, and the share of it a bend is not held back within.
    pub wind_speed_soft_clamp: f32,
    pub wind_speed_soft_clamp_unrestricted_proportion: f32,
    /// The height above the water over which a tree goes from its movement under water to the wind's.
    pub under_water_transition_range: f32,
    /// How stiff a tree whose cards alone move is.
    pub alpha_card_only_global_stiffness: f32,
}

impl Default for BranchBendAndTriWaveMicroMovementsGlobals {
    /// What a member a document does not state is: the game's own.
    fn default() -> Self {
        Self {
            um_low_wind: 0.0,
            um_high_wind: 3.5,
            wind_variation_range: 0.268,
            wind_variation_scales: [1.0, 0.862, 0.754],
            wind_variation_blend_wave_freq: [0.123, 0.074],
            wind_smooth_change_control_point_interval: 0.5,
            wind_speed_soft_clamp: 20.0,
            wind_speed_soft_clamp_unrestricted_proportion: 0.99,
            under_water_transition_range: 1.0,
            alpha_card_only_global_stiffness: 0.7,
        }
    }
}

/// Why a text is no file of the trees' wind settings.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BranchBendError {
    #[error("the document has no root element")]
    NoRoot,
    #[error("the document's root is <{0}>, which is no settings of the trees' wind")]
    NotTheSettings(String),
    #[error("<{element}> holds `{text}`, which is no number")]
    NotANumber { element: String, text: String },
}

fn number(element: &str, text: &str) -> Result<f32, BranchBendError> {
    (text.trim().parse::<f32>()).map_err(|_| BranchBendError::NotANumber {
        element: element.to_owned(),
        text: text.to_owned(),
    })
}

impl BranchBendAndTriWaveMicroMovementsGlobals {
    /// The settings the XML text `text` states.
    pub fn parse(text: &str) -> Result<Self, BranchBendError> {
        let mut globals = Self::default();
        let (mut depth, mut seen_root) = (0usize, false);
        // The list whose numbers are being gathered.
        let mut open: Option<&str> = None;
        for token in tokens(text) {
            match token {
                Token::Open { name, attrs, empty } => {
                    if !seen_root {
                        if name != ROOT {
                            return Err(BranchBendError::NotTheSettings(name.to_owned()));
                        }
                        seen_root = true;
                    }
                    if depth == 1 {
                        if let Some(value) = attr(attrs, "value") {
                            let slot = match name {
                                "umLowWind" => Some(&mut globals.um_low_wind),
                                "umHighWind" => Some(&mut globals.um_high_wind),
                                "WindVariationRange" => Some(&mut globals.wind_variation_range),
                                "WindSmoothChangeControlPointInterval" => {
                                    Some(&mut globals.wind_smooth_change_control_point_interval)
                                }
                                "WindSpeedSoftClamp" => Some(&mut globals.wind_speed_soft_clamp),
                                "WindSpeedSoftClampUnrestrictedProportion" => {
                                    Some(&mut globals.wind_speed_soft_clamp_unrestricted_proportion)
                                }
                                "UnderWaterTransitionRange" => {
                                    Some(&mut globals.under_water_transition_range)
                                }
                                "AlphaCardOnlyGlobalStiffness" => {
                                    Some(&mut globals.alpha_card_only_global_stiffness)
                                }
                                _ => None,
                            };
                            if let Some(slot) = slot {
                                *slot = number(name, value)?;
                            }
                        }
                    }
                    if !empty {
                        depth += 1;
                        open = (depth == 2).then_some(name);
                    }
                }
                Token::Text(body) => {
                    let list: &mut [f32] = match open {
                        Some("WindVariationScales") => &mut globals.wind_variation_scales,
                        Some("WindVariationBlendWaveFreq") => {
                            &mut globals.wind_variation_blend_wave_freq
                        }
                        _ => continue,
                    };
                    let element = open.unwrap_or_default();
                    for (slot, stated) in list.iter_mut().zip(body.split_whitespace()) {
                        *slot = number(element, stated)?;
                    }
                }
                Token::Close(_) => {
                    depth = depth.saturating_sub(1);
                    open = None;
                }
            }
        }
        match seen_root {
            true => Ok(globals),
            false => Err(BranchBendError::NoRoot),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CCustomShaderEffectTree__BRANCH_BEND_AND_TRI_WAVE_MICRO_MOVEMENTS_GLOBALS>
  <umLowWind value="0.5" />
  <umHighWind value="4.5" />
  <WindVariationRange value="0.25" />
  <WindVariationScales content="float_array">
    1.5
    0.75
    0.25
  </WindVariationScales>
  <WindVariationBlendWaveFreq content="float_array">
    0.125
    0.0625
  </WindVariationBlendWaveFreq>
  <WindSmoothChangeControlPointInterval value="0.75" />
  <WindSpeedSoftClamp value="16.0" />
  <WindSpeedSoftClampUnrestrictedProportion value="0.875" />
  <AlphaCardOnlyGlobalStiffness value="0.9375" />
</CCustomShaderEffectTree__BRANCH_BEND_AND_TRI_WAVE_MICRO_MOVEMENTS_GLOBALS>"#;

    #[test]
    fn the_settings_are_read_member_by_member_and_one_not_stated_is_the_games_own() {
        let read = BranchBendAndTriWaveMicroMovementsGlobals::parse(STATED).expect("it reads");
        let unstated = BranchBendAndTriWaveMicroMovementsGlobals::default();
        assert_eq!(
            read,
            BranchBendAndTriWaveMicroMovementsGlobals {
                um_low_wind: 0.5,
                um_high_wind: 4.5,
                wind_variation_range: 0.25,
                wind_variation_scales: [1.5, 0.75, 0.25],
                wind_variation_blend_wave_freq: [0.125, 0.0625],
                wind_smooth_change_control_point_interval: 0.75,
                wind_speed_soft_clamp: 16.0,
                wind_speed_soft_clamp_unrestricted_proportion: 0.875,
                // The text states none.
                under_water_transition_range: unstated.under_water_transition_range,
                alpha_card_only_global_stiffness: 0.9375,
            }
        );
    }

    #[test]
    fn what_is_no_settings_of_the_trees_wind_is_refused() {
        type Globals = BranchBendAndTriWaveMicroMovementsGlobals;
        assert_eq!(Globals::parse(""), Err(BranchBendError::NoRoot));
        assert_eq!(
            Globals::parse("<CMainWaterTune/>"),
            Err(BranchBendError::NotTheSettings("CMainWaterTune".to_owned()))
        );
        let bad = format!("<{ROOT}><umHighWind value=\"strong\"/></{ROOT}>");
        assert_eq!(
            Globals::parse(&bad),
            Err(BranchBendError::NotANumber {
                element: "umHighWind".to_owned(),
                text: "strong".to_owned()
            })
        );
        let bad = format!("<{ROOT}><WindVariationScales>1.0 wide</WindVariationScales></{ROOT}>");
        assert_eq!(
            Globals::parse(&bad),
            Err(BranchBendError::NotANumber {
                element: "WindVariationScales".to_owned(),
                text: "wide".to_owned()
            })
        );
    }
}
