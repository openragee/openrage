//! `clouds.xml` and `cloudkeyframes.xml`: the cloud hats a level's sky wears, each a stack of layer drawables, and for each kind of cloud cover which hats may appear and the colours and densities they are drawn with through the day.
//!
//! The reader types the members named below; whatever else a document states is passed over.

use super::timecycle::{attr, tokens, Token};

/// One element of a document, with what stands under it.
#[derive(Debug, Default)]
struct Element<'a> {
    name: &'a str,
    attrs: &'a str,
    text: &'a str,
    children: Vec<Element<'a>>,
}

impl<'a> Element<'a> {
    fn child(&self, name: &str) -> Option<&Element<'a>> {
        self.children.iter().find(|child| child.name == name)
    }

    fn items(&self, name: &str) -> impl Iterator<Item = &Element<'a>> {
        let list = self.child(name).map(|list| list.children.iter());
        list.into_iter()
            .flatten()
            .filter(|item| item.name == "Item")
    }
}

/// Why a text is no cloud file.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CloudsError {
    #[error("the document has no root element")]
    NoRoot,
    #[error("the document's root is <{found}>, not <{wanted}>")]
    AnotherRoot { found: String, wanted: &'static str },
    #[error("<{element}> holds `{text}`, which is no number")]
    NotANumber { element: String, text: String },
    #[error("<{element}> holds {found} numbers, which is no whole number of rows of {row}")]
    NoRows {
        element: String,
        found: usize,
        row: usize,
    },
}

/// The tree of `text`, whose root is to be `wanted`.
fn tree<'a>(text: &'a str, wanted: &'static str) -> Result<Element<'a>, CloudsError> {
    let mut open: Vec<Element<'a>> = Vec::new();
    let mut root = None;
    for token in tokens(text) {
        match token {
            Token::Open { name, attrs, empty } => {
                let element = Element {
                    name,
                    attrs,
                    ..Element::default()
                };
                match (empty, open.last_mut()) {
                    (true, Some(parent)) => parent.children.push(element),
                    (true, None) => root = root.or(Some(element)),
                    (false, _) => open.push(element),
                }
            }
            Token::Text(body) => {
                if let Some(element) = open.last_mut() {
                    element.text = body;
                }
            }
            Token::Close(_) => {
                let Some(closed) = open.pop() else { continue };
                match open.last_mut() {
                    Some(parent) => parent.children.push(closed),
                    None => root = root.or(Some(closed)),
                }
            }
        }
    }
    let root = root.ok_or(CloudsError::NoRoot)?;
    match root.name == wanted {
        true => Ok(root),
        false => Err(CloudsError::AnotherRoot {
            found: root.name.to_owned(),
            wanted,
        }),
    }
}

fn number<T: std::str::FromStr>(element: &str, text: &str) -> Result<T, CloudsError> {
    let digits = text.trim();
    (digits.parse::<T>()).map_err(|_| CloudsError::NotANumber {
        element: element.to_owned(),
        text: text.to_owned(),
    })
}

/// What the member `name` of `of` states as its `value`; `unstated` where it has none.
fn value<T: std::str::FromStr>(
    of: &Element<'_>,
    name: &str,
    unstated: T,
) -> Result<T, CloudsError> {
    match of
        .child(name)
        .and_then(|member| attr(member.attrs, "value"))
    {
        Some(stated) => number(name, stated),
        None => Ok(unstated),
    }
}

fn truth(of: &Element<'_>, name: &str, unstated: bool) -> bool {
    let stated = of
        .child(name)
        .and_then(|member| attr(member.attrs, "value"));
    stated.map_or(unstated, |stated| matches!(stated.trim(), "true" | "1"))
}

/// The `x`, `y` and `z` the member `name` of `of` states; `unstated` where it is not there.
fn triple(of: &Element<'_>, name: &str, unstated: [f32; 3]) -> Result<[f32; 3], CloudsError> {
    let Some(member) = of.child(name) else {
        return Ok(unstated);
    };
    let mut out = unstated;
    for (slot, axis) in out.iter_mut().zip(["x", "y", "z"]) {
        if let Some(stated) = attr(member.attrs, axis) {
            *slot = number(name, stated)?;
        }
    }
    Ok(out)
}

/// The numbers the member `name` of `of` lists.
fn numbers<T: std::str::FromStr>(of: &Element<'_>, name: &str) -> Result<Vec<T>, CloudsError> {
    let listed = of.child(name).map_or("", |member| member.text);
    (listed.split_whitespace())
        .map(|stated| number(name, stated))
        .collect()
}

/// One layer of a cloud hat: a drawable by its name, and how it comes and goes.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudHatFragLayer {
    pub filename: String,
    pub cost_factor: f32,
    pub rotation_scale: f32,
    pub cam_position_scaler_adjust: f32,
    /// The shares of a hat's transition this layer fades in and out over, and waits before each.
    pub transition_in_time_percent: f32,
    pub transition_out_time_percent: f32,
    pub transition_in_delay_percent: f32,
    pub transition_out_delay_percent: f32,
    /// The height the camera is over before the layer shows, nought for always, and the height over which it comes in.
    pub height_tigger: f32,
    pub height_fade_range: f32,
}

/// How many layers of a hat's maps are moved.
pub const ANIM_LAYERS: usize = 3;

/// One cloud hat: where it is laid about the camera, and its layers.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudHatFragContainer {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: [f32; 3],
    pub name: String,
    pub layers: Vec<CloudHatFragLayer>,
    pub transition_alpha_range: f32,
    pub transition_mid_point: f32,
    pub enabled: bool,
    pub angular_velocity: [f32; 3],
    pub anim_blend_weights: [f32; 3],
    /// How fast each moved layer of its maps slides, across and down.
    pub uv_velocity: [[f32; 2]; ANIM_LAYERS],
    pub anim_mode: [u8; ANIM_LAYERS],
    pub show_layer: [bool; ANIM_LAYERS],
    pub enable_animations: bool,
}

/// The cloud hats of a level.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudHatManager {
    pub cloud_hat_frags: Vec<CloudHatFragContainer>,
    pub desired_transition_time_sec: f32,
    pub cam_position_scaler: [f32; 3],
    pub altitude_scroll_scaler: f32,
}

impl CloudHatManager {
    /// The cloud hats the XML text `text` states.
    pub fn parse(text: &str) -> Result<Self, CloudsError> {
        let root = tree(text, "CloudHatManager")?;
        let layer = |of: &Element<'_>| -> Result<CloudHatFragLayer, CloudsError> {
            Ok(CloudHatFragLayer {
                filename: of
                    .child("mFilename")
                    .map_or("", |name| name.text)
                    .to_owned(),
                cost_factor: value(of, "mCostFactor", 1.0)?,
                rotation_scale: value(of, "mRotationScale", 1.0)?,
                cam_position_scaler_adjust: value(of, "mCamPositionScalerAdjust", 1.0)?,
                transition_in_time_percent: value(of, "mTransitionInTimePercent", 1.0)?,
                transition_out_time_percent: value(of, "mTransitionOutTimePercent", 1.0)?,
                transition_in_delay_percent: value(of, "mTransitionInDelayPercent", 0.0)?,
                transition_out_delay_percent: value(of, "mTransitionOutDelayPercent", 0.0)?,
                height_tigger: value(of, "mHeightTigger", 0.0)?,
                height_fade_range: value(of, "mHeightFadeRange", 0.0)?,
            })
        };
        let hat = |of: &Element<'_>| -> Result<CloudHatFragContainer, CloudsError> {
            let slides: Vec<f32> = numbers(of, "mUVVelocity")?;
            let modes: Vec<u8> = numbers(of, "mAnimMode")?;
            let shown: Vec<bool> = (of.items("mShowLayer"))
                .map(|item| matches!(attr(item.attrs, "value"), Some("true" | "1")))
                .collect();
            let mut uv_velocity = [[0.0; 2]; ANIM_LAYERS];
            for (slot, pair) in uv_velocity.iter_mut().zip(slides.as_chunks::<2>().0) {
                *slot = *pair;
            }
            let mut anim_mode = [0; ANIM_LAYERS];
            for (slot, mode) in anim_mode.iter_mut().zip(modes) {
                *slot = mode;
            }
            let mut show_layer = [false; ANIM_LAYERS];
            for (slot, shown) in show_layer.iter_mut().zip(shown) {
                *slot = shown;
            }
            Ok(CloudHatFragContainer {
                position: triple(of, "mPosition", [0.0; 3])?,
                rotation: triple(of, "mRotation", [0.0; 3])?,
                scale: triple(of, "mScale", [1.0; 3])?,
                name: of.child("mName").map_or("", |name| name.text).to_owned(),
                layers: of.items("mLayers").map(layer).collect::<Result<_, _>>()?,
                transition_alpha_range: value(of, "mTransitionAlphaRange", 0.0)?,
                transition_mid_point: value(of, "mTransitionMidPoint", 0.0)?,
                enabled: truth(of, "mEnabled", true),
                angular_velocity: triple(of, "mAngularVelocity", [0.0; 3])?,
                anim_blend_weights: triple(of, "mAnimBlendWeights", [1.0; 3])?,
                uv_velocity,
                anim_mode,
                show_layer,
                enable_animations: truth(of, "mEnableAnimations", false),
            })
        };
        Ok(Self {
            cloud_hat_frags: (root.items("mCloudHatFrags"))
                .map(hat)
                .collect::<Result<_, _>>()?,
            desired_transition_time_sec: value(&root, "mDesiredTransitionTimeSec", 0.0)?,
            cam_position_scaler: triple(&root, "mCamPositionScaler", [0.0; 3])?,
            altitude_scroll_scaler: value(&root, "mAltitudeScrollScaler", 0.0)?,
        })
    }
}

/// A value through the day: rows of an hour and four numbers, in the order of their hours.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PtxKeyframe {
    pub entries: Vec<[f32; 5]>,
}

impl PtxKeyframe {
    /// The four numbers at `hour`: those of the rows either side of it, mixed by how far between them it stands, and the first or the last row's outside them.
    // ⚠ A curve of no row is nought here; the game gives one the value its own definition of the curve holds, which no file states.
    pub fn at(&self, hour: f32) -> [f32; 4] {
        let after = self.entries.iter().position(|row| row[0] > hour);
        let row = |at: usize| [1, 2, 3, 4].map(|part| self.entries[at][part]);
        match after {
            _ if self.entries.is_empty() => [0.0; 4],
            Some(0) => row(0),
            None => row(self.entries.len() - 1),
            Some(after) => {
                let (from, to) = (self.entries[after - 1][0], self.entries[after][0]);
                let along = (hour - from) / (to - from);
                let (before, next) = (row(after - 1), row(after));
                std::array::from_fn(|part| before[part] + (next[part] - before[part]) * along)
            }
        }
    }
}

/// Which hats a kind of cloud cover may wear: for each hat of the level's list, in its order, how likely it is, and whether it may appear at all.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudListController {
    pub probability: Vec<i32>,
    /// A bit a hat, the lowest for the first.
    pub bits: Vec<u32>,
}

impl CloudListController {
    /// Whether the hat `at` of the level's list may appear.
    pub fn is_active(&self, at: usize) -> bool {
        (self.bits.get(at / 32)).is_some_and(|word| word >> (at % 32) & 1 == 1)
    }
}

/// What one kind of cloud cover is drawn with through the day.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudHatSettings {
    pub cloud_list: CloudListController,
    pub cloud_color: PtxKeyframe,
    pub cloud_light_color: PtxKeyframe,
    pub cloud_ambient_color: PtxKeyframe,
    pub cloud_sky_color: PtxKeyframe,
    pub cloud_bounce_color: PtxKeyframe,
    pub cloud_east_color: PtxKeyframe,
    pub cloud_west_color: PtxKeyframe,
    pub cloud_scale_fill_colors: PtxKeyframe,
    pub cloud_density_shift_scale_scattering_const_scale: PtxKeyframe,
    pub cloud_piercing_light_power_strength_normal_strength_thickness: PtxKeyframe,
    pub cloud_scale_diffuse_fill_ambient_wrap_amount: PtxKeyframe,
}

/// The kinds of cloud cover of a level, each by the name a weather names it by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudSettingsMap {
    pub keyframe_times: Vec<f32>,
    pub settings_map: Vec<(String, CloudHatSettings)>,
}

impl CloudSettingsMap {
    /// The kinds of cloud cover the XML text `text` states.
    pub fn parse(text: &str) -> Result<Self, CloudsError> {
        let root = tree(text, "CloudSettingsMap")?;
        let curve = |of: &Element<'_>, name: &'static str| -> Result<PtxKeyframe, CloudsError> {
            let Some(data) = of.child(name).and_then(|curve| curve.child("keyData")) else {
                return Ok(PtxKeyframe::default());
            };
            let stated: Vec<f32> = numbers(data, "keyEntryData")?;
            if !stated.len().is_multiple_of(5) {
                return Err(CloudsError::NoRows {
                    element: name.to_owned(),
                    found: stated.len(),
                    row: 5,
                });
            }
            Ok(PtxKeyframe {
                entries: stated.as_chunks::<5>().0.to_vec(),
            })
        };
        let whole = |element: &str, text: &str| -> Result<u32, CloudsError> {
            let digits = text.trim();
            let read = match digits
                .strip_prefix("0x")
                .or_else(|| digits.strip_prefix("0X"))
            {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => digits.parse().ok(),
            };
            read.ok_or_else(|| CloudsError::NotANumber {
                element: element.to_owned(),
                text: text.to_owned(),
            })
        };
        let settings = |of: &Element<'_>| -> Result<CloudHatSettings, CloudsError> {
            let list = of.child("CloudList");
            let cloud_list = match list {
                Some(list) => CloudListController {
                    probability: numbers(list, "mProbability")?,
                    bits: (list.child("mBits").map_or("", |bits| bits.text))
                        .split_whitespace()
                        .map(|word| whole("mBits", word))
                        .collect::<Result<_, _>>()?,
                },
                None => CloudListController::default(),
            };
            Ok(CloudHatSettings {
                cloud_list,
                cloud_color: curve(of, "CloudColor")?,
                cloud_light_color: curve(of, "CloudLightColor")?,
                cloud_ambient_color: curve(of, "CloudAmbientColor")?,
                cloud_sky_color: curve(of, "CloudSkyColor")?,
                cloud_bounce_color: curve(of, "CloudBounceColor")?,
                cloud_east_color: curve(of, "CloudEastColor")?,
                cloud_west_color: curve(of, "CloudWestColor")?,
                cloud_scale_fill_colors: curve(of, "CloudScaleFillColors")?,
                cloud_density_shift_scale_scattering_const_scale: curve(
                    of,
                    "CloudDensityShift_Scale_ScatteringConst_Scale",
                )?,
                cloud_piercing_light_power_strength_normal_strength_thickness: curve(
                    of,
                    "CloudPiercingLightPower_Strength_NormalStrength_Thickness",
                )?,
                cloud_scale_diffuse_fill_ambient_wrap_amount: curve(
                    of,
                    "CloudScaleDiffuseFillAmbient_WrapAmount",
                )?,
            })
        };
        let mut settings_map = Vec::new();
        for item in root.items("SettingsMap") {
            let name = item.child("Name").map_or("", |name| name.text).to_owned();
            let stated = match item.child("Settings") {
                Some(of) => settings(of)?,
                None => CloudHatSettings::default(),
            };
            settings_map.push((name, stated));
        }
        Ok(Self {
            keyframe_times: numbers(&root, "KeyframeTimes")?,
            settings_map,
        })
    }

    /// The kind of cloud cover named `name`, whatever its case.
    pub fn settings(&self, name: &str) -> Option<&CloudHatSettings> {
        let named = self.settings_map.iter();
        let found = named
            .into_iter()
            .find(|(of, _)| of.eq_ignore_ascii_case(name));
        found.map(|(_, settings)| settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HATS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CloudHatManager>
  <mCloudHatFrags>
    <Item>
      <mPosition x="0.0" y="0.0" z="25.0" />
      <mScale x="1800.0" y="1800.0" z="1500.0" />
      <mName>Cloudy 01</mName>
      <mLayers>
        <Item>
          <mFilename>horizonring</mFilename>
          <mCostFactor value="0.0" />
          <mRotationScale value="0.25" />
          <mTransitionInTimePercent value="0.5" />
          <mHeightTigger value="500.0" />
          <mHeightFadeRange value="300.0" />
        </Item>
        <Item>
          <mFilename>cloudhat_cloudy_base</mFilename>
        </Item>
      </mLayers>
      <mTransitionAlphaRange value="0.5" />
      <mEnabled value="false" />
      <mAngularVelocity x="0.0" y="0.0" z="0.0078125" />
      <mUVVelocity content="vec2v_array">
        0.5	0.25
        0.125	0.0
        0.0	1.0
      </mUVVelocity>
      <mAnimMode content="char_array">
        1
        0
        2
      </mAnimMode>
      <mShowLayer>
        <Item value="true" />
        <Item value="false" />
        <Item value="true" />
      </mShowLayer>
      <mEnableAnimations value="true" />
    </Item>
    <Item>
      <mName>RAIN</mName>
      <mLayers />
    </Item>
  </mCloudHatFrags>
  <mDesiredTransitionTimeSec value="30.0" />
  <mCamPositionScaler x="1.0" y="1.0" z="0.75" />
  <mAltitudeScrollScaler value="0.5" />
</CloudHatManager>"#;

    #[test]
    fn the_hats_are_read_with_their_layers_and_a_member_not_stated_is_the_games_own() {
        let read = CloudHatManager::parse(HATS).expect("it reads");
        assert_eq!(read.cloud_hat_frags.len(), 2);
        assert_eq!(read.desired_transition_time_sec, 30.0);
        assert_eq!(read.cam_position_scaler, [1.0, 1.0, 0.75]);
        assert_eq!(read.altitude_scroll_scaler, 0.5);
        let hat = &read.cloud_hat_frags[0];
        assert_eq!((hat.name.as_str(), hat.enabled), ("Cloudy 01", false));
        assert_eq!(hat.position, [0.0, 0.0, 25.0]);
        assert_eq!(hat.scale, [1800.0, 1800.0, 1500.0]);
        // No rotation is stated.
        assert_eq!(hat.rotation, [0.0; 3]);
        assert_eq!(hat.angular_velocity, [0.0, 0.0, 0.0078125]);
        assert_eq!(hat.uv_velocity, [[0.5, 0.25], [0.125, 0.0], [0.0, 1.0]]);
        assert_eq!(hat.anim_mode, [1, 0, 2]);
        assert_eq!(hat.show_layer, [true, false, true]);
        assert!(hat.enable_animations);
        assert_eq!(hat.layers.len(), 2);
        let ring = &hat.layers[0];
        assert_eq!(ring.filename, "horizonring");
        assert_eq!((ring.cost_factor, ring.rotation_scale), (0.0, 0.25));
        assert_eq!(ring.transition_in_time_percent, 0.5);
        assert_eq!((ring.height_tigger, ring.height_fade_range), (500.0, 300.0));
        // A layer that states only its drawable takes the game's own for the rest.
        let base = &hat.layers[1];
        assert_eq!(base.filename, "cloudhat_cloudy_base");
        assert_eq!((base.cost_factor, base.rotation_scale), (1.0, 1.0));
        assert_eq!(base.transition_out_time_percent, 1.0);
        assert_eq!(base.transition_in_delay_percent, 0.0);
        // A hat that states nothing of itself is on, of the size it was made, and has no layer.
        let rain = &read.cloud_hat_frags[1];
        assert!(rain.enabled && rain.layers.is_empty());
        assert_eq!((rain.scale, rain.anim_blend_weights), ([1.0; 3], [1.0; 3]));
    }

    const COVER: &str = r#"<CloudSettingsMap>
  <KeyframeTimes content="float_array">
    0.0
    12.0
  </KeyframeTimes>
  <SettingsMap>
    <Item>
      <Name>HEAVYclouds</Name>
      <Settings>
        <CloudList>
          <mProbability content="int_array">
            1
            3
            0
          </mProbability>
          <mBits bits="3" content="int_array">
            0x00000005
          </mBits>
        </CloudList>
        <CloudColor>
          <keyData>
            <numKeyEntries value="3" />
            <keyEntryData content="float_array">
              0.0	0.0	0.5	1.0	1.0
              12.0	1.0	0.5	0.0	1.0
              24.0	0.0	0.5	1.0	1.0
            </keyEntryData>
          </keyData>
        </CloudColor>
      </Settings>
    </Item>
  </SettingsMap>
</CloudSettingsMap>"#;

    #[test]
    fn a_kind_of_cover_is_read_with_its_hats_and_a_curve_is_mixed_between_its_rows() {
        let read = CloudSettingsMap::parse(COVER).expect("it reads");
        assert_eq!(read.keyframe_times, [0.0, 12.0]);
        assert!(read.settings("lightclouds").is_none());
        let heavy = read
            .settings("heavyCLOUDS")
            .expect("named whatever its case");
        assert_eq!(heavy.cloud_list.probability, [1, 3, 0]);
        let active: Vec<bool> = (0..4).map(|at| heavy.cloud_list.is_active(at)).collect();
        assert_eq!(active, [true, false, true, false]);
        let colour = &heavy.cloud_color;
        assert_eq!(colour.entries.len(), 3);
        assert_eq!(colour.at(0.0), [0.0, 0.5, 1.0, 1.0]);
        assert_eq!(colour.at(12.0), [1.0, 0.5, 0.0, 1.0]);
        // A quarter of the way from midnight to noon.
        assert_eq!(colour.at(3.0), [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(colour.at(18.0), [0.5, 0.5, 0.5, 1.0]);
        // Outside its rows a curve holds its first or its last.
        assert_eq!(colour.at(-1.0), [0.0, 0.5, 1.0, 1.0]);
        assert_eq!(colour.at(30.0), [0.0, 0.5, 1.0, 1.0]);
        // A curve the text does not state has no row, and is nought.
        assert_eq!(heavy.cloud_light_color, PtxKeyframe::default());
        assert_eq!(heavy.cloud_light_color.at(6.0), [0.0; 4]);
    }

    #[test]
    fn what_is_no_cloud_file_is_refused() {
        assert_eq!(CloudHatManager::parse(""), Err(CloudsError::NoRoot));
        assert_eq!(
            CloudHatManager::parse(COVER),
            Err(CloudsError::AnotherRoot {
                found: "CloudSettingsMap".to_owned(),
                wanted: "CloudHatManager"
            })
        );
        let wide = HATS.replace("value=\"30.0\"", "value=\"long\"");
        assert_eq!(
            CloudHatManager::parse(&wide),
            Err(CloudsError::NotANumber {
                element: "mDesiredTransitionTimeSec".to_owned(),
                text: "long".to_owned()
            })
        );
        let short = COVER.replace("24.0	0.0	0.5	1.0	1.0", "24.0	0.0");
        assert_eq!(
            CloudSettingsMap::parse(&short),
            Err(CloudsError::NoRows {
                element: "CloudColor".to_owned(),
                found: 12,
                row: 5
            })
        );
    }
}
