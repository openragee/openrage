//! `weather.xml`: the level's weather types, each with how much sun, cloud, wind, rain, snow and fog it brings and the time cycle it is lit by, and the order they follow one another in.
//!
//! The reader types the root `CContentsOfWeatherXmlFile`, its `WeatherTypes` and its `WeatherCycles`; the particle systems of its `WeatherGpuFx` and what a type states of its waves are passed over.

use super::timecycle::{attr, tokens, Token};

const ROOT: &str = "CContentsOfWeatherXmlFile";

/// What a wholly wet world's rain is multiplied by: a rain of two thirds wets it through.
const WETNESS_OF_RAIN: f32 = 1.5;

/// One item of `WeatherTypes`: a weather, and what it brings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CWeatherTypeFromXmlFile {
    pub name: String,
    pub sun: f32,
    pub cloud: f32,
    pub wind_min: f32,
    pub wind_max: f32,
    pub rain: f32,
    pub snow: f32,
    pub snow_mist: f32,
    pub fog: f32,
    pub lightning: bool,
    pub sandstorm: bool,
    /// The file of the time cycle that lights it.
    pub time_cycle_filename: String,
    pub cloud_settings_name: String,
    /// How rough the ripples of its water are, the least and the most they are held to, and how far the wind moves them.
    pub ripple_bumpiness: f32,
    pub ripple_min_bumpiness: f32,
    pub ripple_max_bumpiness: f32,
    pub ripple_bumpiness_wind_scale: f32,
    /// How rough its sea is.
    pub ocean_bumpiness: f32,
}

impl CWeatherTypeFromXmlFile {
    /// How wet a world held under this weather comes to be, from nought to one: its rain times one and a half, at one at most.
    // ⚠ The game moves towards this over time as the rain falls and dries; a world held under one weather has come to it.
    pub fn wetness_at_rest(&self) -> f32 {
        (self.rain.max(0.0) * WETNESS_OF_RAIN).min(1.0)
    }

    /// The wind this weather blows, between its least and its most by `along`, from nought to one.
    pub fn wind(&self, along: f32) -> f32 {
        self.wind_min + (self.wind_max - self.wind_min) * along.clamp(0.0, 1.0)
    }
}

/// One item of `WeatherCycles`: a weather by its name, and how many times the cycle's step it lasts.
#[derive(Debug, Clone, PartialEq)]
pub struct CWeatherTypeEntry {
    pub cycle_name: String,
    pub time_mult: u32,
}

/// The weather file of a level.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CContentsOfWeatherXmlFile {
    pub version_number: f32,
    pub weather_types: Vec<CWeatherTypeFromXmlFile>,
    pub weather_cycles: Vec<CWeatherTypeEntry>,
}

/// Why a text is no weather file.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum WeatherError {
    #[error("the document's root is <{0}>, not <CContentsOfWeatherXmlFile>")]
    NotWeather(String),
    #[error(
        "<{element}> of weather type {item}, counted from 0, holds `{text}`, which is no number"
    )]
    NotANumber {
        item: usize,
        element: String,
        text: String,
    },
}

/// The list of the root an item stands in.
#[derive(Clone, Copy, PartialEq)]
enum List {
    Types,
    Cycles,
    Other,
}

impl CContentsOfWeatherXmlFile {
    /// The weather file `text` states.
    pub fn parse(text: &str) -> Result<Self, WeatherError> {
        let mut file = Self::default();
        let (mut list, mut depth, mut seen_root) = (List::Other, 0usize, false);
        // The element whose text is being gathered: a name or a file.
        let mut open: Option<&str> = None;
        for token in tokens(text) {
            match token {
                Token::Open { name, attrs, empty } => {
                    if !seen_root {
                        if name != ROOT {
                            return Err(WeatherError::NotWeather(name.to_owned()));
                        }
                        seen_root = true;
                    }
                    let value = attr(attrs, "value");
                    match (depth, name) {
                        (1, "VersionNumber") => {
                            file.version_number = value.and_then(|v| v.parse().ok()).unwrap_or(0.0)
                        }
                        (1, "WeatherTypes") => list = List::Types,
                        (1, "WeatherCycles") => list = List::Cycles,
                        (1, _) => list = List::Other,
                        (2, "Item") if list == List::Types => {
                            file.weather_types.push(CWeatherTypeFromXmlFile::default())
                        }
                        (2, "Item") if list == List::Cycles => {
                            file.weather_cycles.push(CWeatherTypeEntry {
                                cycle_name: String::new(),
                                time_mult: 1,
                            })
                        }
                        (3, element) if list == List::Types => {
                            let item = file.weather_types.len().saturating_sub(1);
                            if let (Some(of), Some(value)) = (file.weather_types.last_mut(), value)
                            {
                                stated(of, element, value).map_err(|text| {
                                    WeatherError::NotANumber {
                                        item,
                                        element: element.to_owned(),
                                        text,
                                    }
                                })?;
                            }
                        }
                        (3, "TimeMult") if list == List::Cycles => {
                            let mult = value.and_then(|v| v.parse().ok());
                            if let (Some(entry), Some(mult)) =
                                (file.weather_cycles.last_mut(), mult)
                            {
                                entry.time_mult = mult;
                            }
                        }
                        _ => {}
                    }
                    if !empty {
                        depth += 1;
                        open = (depth == 4).then_some(name);
                    }
                }
                Token::Text(body) => match (open, list) {
                    (Some(element), List::Types) => {
                        if let Some(of) = file.weather_types.last_mut() {
                            match element {
                                "Name" => of.name = body.to_owned(),
                                "TimeCycleFilename" => of.time_cycle_filename = body.to_owned(),
                                "CloudSettingsName" => of.cloud_settings_name = body.to_owned(),
                                _ => {}
                            }
                        }
                    }
                    (Some("CycleName"), List::Cycles) => {
                        if let Some(entry) = file.weather_cycles.last_mut() {
                            entry.cycle_name = body.to_owned();
                        }
                    }
                    _ => {}
                },
                Token::Close(_) => {
                    depth = depth.saturating_sub(1);
                    open = None;
                }
            }
        }
        Ok(file)
    }

    /// The weather type named `name`, whatever its case.
    pub fn weather_type(&self, name: &str) -> Option<&CWeatherTypeFromXmlFile> {
        let types = self.weather_types.iter();
        types
            .into_iter()
            .find(|of| of.name.eq_ignore_ascii_case(name))
    }
}

/// Take what the element `element` of a weather type states as `value`; the text where it is no number.
fn stated(of: &mut CWeatherTypeFromXmlFile, element: &str, value: &str) -> Result<(), String> {
    let number = || value.trim().parse::<f32>().map_err(|_| value.to_owned());
    let truth = || matches!(value.trim(), "true" | "1");
    match element {
        "Sun" => of.sun = number()?,
        "Cloud" => of.cloud = number()?,
        "WindMin" => of.wind_min = number()?,
        "WindMax" => of.wind_max = number()?,
        "Rain" => of.rain = number()?,
        "Snow" => of.snow = number()?,
        "SnowMist" => of.snow_mist = number()?,
        "Fog" => of.fog = number()?,
        "RippleBumpiness" => of.ripple_bumpiness = number()?,
        "RippleMinBumpiness" => of.ripple_min_bumpiness = number()?,
        "RippleMaxBumpiness" => of.ripple_max_bumpiness = number()?,
        "RippleBumpinessWindScale" => of.ripple_bumpiness_wind_scale = number()?,
        "OceanBumpiness" => of.ocean_bumpiness = number()?,
        "Lightning" => of.lightning = truth(),
        "Sandstorm" => of.sandstorm = truth(),
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<CContentsOfWeatherXmlFile>
  <VersionNumber value="1.000000"/>
  <WeatherGpuFx>
    <Item>
      <Name>RAINSTORM_DROP</Name>
      <windInfluence value="0.5"/>
    </Item>
  </WeatherGpuFx>
  <WeatherTypes>
    <Item>
      <Name>CLEAR</Name>
      <Sun value="0.8"/>
      <WindMin value="0.3"/>
      <WindMax value="0.8"/>
      <Rain value="0.000000"/>
      <RippleBumpiness value="0.420000" />
      <TimeCycleFilename>common:/data/timecycle/w_clear</TimeCycleFilename>
      <CloudSettingsName>CLEAR</CloudSettingsName>
    </Item>
    <Item>
      <Name>CLEARING</Name>
      <Rain value="0.2"/>
      <Lightning value="true"/>
    </Item>
    <Item>
      <Name>THUNDER</Name>
      <WindMin value="0.7"/>
      <WindMax value="1.0"/>
      <Rain value="1.000000"/>
      <Fog value="0.25"/>
    </Item>
  </WeatherTypes>
  <WeatherCycles>
    <Item>
      <CycleName>CLEAR</CycleName>
      <TimeMult value="3"/>
    </Item>
    <Item>
      <CycleName>THUNDER</CycleName>
    </Item>
  </WeatherCycles>
</CContentsOfWeatherXmlFile>"#;

    #[test]
    fn a_weather_file_states_its_types_and_the_order_they_follow_in() {
        let file = CContentsOfWeatherXmlFile::parse(FILE).expect("it reads");
        assert_eq!(file.version_number, 1.0);
        let names: Vec<&str> = file.weather_types.iter().map(|t| t.name.as_str()).collect();
        // A particle system's item is no weather type, though it has a name.
        assert_eq!(names, ["CLEAR", "CLEARING", "THUNDER"]);
        let clear = file.weather_type("clear").expect("found whatever its case");
        assert_eq!((clear.sun, clear.wind_min, clear.wind_max), (0.8, 0.3, 0.8));
        assert_eq!(clear.time_cycle_filename, "common:/data/timecycle/w_clear");
        assert_eq!(clear.cloud_settings_name, "CLEAR");
        assert_eq!(clear.ripple_bumpiness, "0.42".parse::<f32>().unwrap());
        let thunder = file.weather_type("THUNDER").expect("found");
        assert_eq!(
            (thunder.rain, thunder.fog, thunder.lightning),
            (1.0, 0.25, false)
        );
        assert!(file.weather_type("CLEARING").expect("found").lightning);
        assert!(file.weather_type("SNOW").is_none());
        let cycles: Vec<(&str, u32)> = (file.weather_cycles.iter())
            .map(|entry| (entry.cycle_name.as_str(), entry.time_mult))
            .collect();
        // An entry that states no multiple lasts one step.
        assert_eq!(cycles, [("CLEAR", 3), ("THUNDER", 1)]);
    }

    // ⚠ This holds the code to the feed notes, not to the game.
    #[test]
    fn a_world_held_under_a_weather_is_as_wet_as_its_rain_times_one_and_a_half_at_most_one() {
        let file = CContentsOfWeatherXmlFile::parse(FILE).expect("it reads");
        let wet = |name: &str| file.weather_type(name).expect("found").wetness_at_rest();
        assert_eq!(wet("CLEAR"), 0.0);
        assert_eq!(wet("CLEARING"), 0.2 * 1.5);
        assert_eq!(wet("THUNDER"), 1.0);
        // The wind blows between the least and the most a type states.
        let thunder = file.weather_type("THUNDER").expect("found");
        assert_eq!(thunder.wind(0.0), 0.7);
        assert_eq!(thunder.wind(0.5), 0.7 + (1.0 - 0.7) * 0.5);
        assert_eq!(thunder.wind(2.0), 1.0);
    }

    #[test]
    fn a_text_of_another_root_and_a_number_that_is_none_are_refused() {
        let other = CContentsOfWeatherXmlFile::parse("<WaterData></WaterData>");
        assert_eq!(other, Err(WeatherError::NotWeather("WaterData".into())));
        let bad = r#"<CContentsOfWeatherXmlFile><WeatherTypes><Item><Rain value="wet"/></Item></WeatherTypes></CContentsOfWeatherXmlFile>"#;
        assert_eq!(
            CContentsOfWeatherXmlFile::parse(bad),
            Err(WeatherError::NotANumber {
                item: 0,
                element: "Rain".into(),
                text: "wet".into()
            })
        );
    }

    #[test]
    fn a_comment_that_holds_tags_is_passed_over_and_the_types_after_it_are_read() {
        let text = r#"<CContentsOfWeatherXmlFile><WeatherTypes>
<Item><Name>EXTRASUNNY</Name>
<!--  <TimeCycleFilename platform="pc">W_EXTRASUNNY_PC.XML</TimeCycleFilename>
    <TimeCycleFilename platform="!pc">W_EXTRASUNNY.XML</TimeCycleFilename>-->
<TimeCycleFilename>W_EXTRASUNNY.XML</TimeCycleFilename></Item>
<Item><Name>RAIN</Name><Rain value="0.5"/><OceanBumpiness value="0.25"/></Item>
</WeatherTypes></CContentsOfWeatherXmlFile>"#;
        let file = CContentsOfWeatherXmlFile::parse(text).expect("it reads");
        let names: Vec<&str> = file.weather_types.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["EXTRASUNNY", "RAIN"]);
        assert_eq!(
            file.weather_types[0].time_cycle_filename,
            "W_EXTRASUNNY.XML"
        );
        let rain = file.weather_type("RAIN").expect("found");
        assert_eq!((rain.rain, rain.ocean_bumpiness), (0.5, 0.25));
    }
}
