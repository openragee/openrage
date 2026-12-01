//! The sea a Shaded world is given: the sheets of the install's water file, the tuning they are drawn with, and what the session's weather states of the ripples.

use std::sync::Arc;

use or_renderer::world::WorldSea;
use or_title::TimecycleData;
use or_world_gta5::sea::sea_of;

/// The sea `data` states under the weather named `weather`; none where the install holds no water file or no tuning for it.
pub(super) fn world_sea(data: &TimecycleData, weather: Option<&str>) -> Option<Arc<WorldSea>> {
    let (file, tune) = (data.water.as_ref()?, data.water_tune.as_ref()?);
    let stated = weather.and_then(|name| data.weather.weather_type(name));
    Some(Arc::new(WorldSea {
        sea: sea_of(file, tune),
        tune: tune.clone(),
        // An install with no weather of that name states nothing of its ripples.
        weather: stated.cloned().unwrap_or_default(),
    }))
}

impl super::RenderBridge {
    /// What the last Shaded frame of the world drew of its sea; none where it has none or is not drawn by the game's shaders.
    pub fn world_sea_report(&self) -> Option<or_renderer::world::SeaReport> {
        let report = self.renderer.world_sea_report();
        report.filter(|_| self.world_shaded()).cloned()
    }

    /// Whether a Shaded frame of the world measures its own exposure by the game's passes, and whether the game's composite pass maps it to the screen.
    pub fn world_post_chain(&self) -> (bool, bool) {
        match self.world_shaded() {
            true => self.renderer.world_post_chain(),
            false => (false, false),
        }
    }

    /// Whether the last Shaded frame of the world had the day's fog laid over its depth.
    pub fn world_fog_applied(&self) -> bool {
        self.world_shaded() && self.renderer.world_fog_applied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta5::data::water::CWaterData;
    use or_io::gta5::data::watertune::CMainWaterTune;
    use or_io::gta5::data::weather::CContentsOfWeatherXmlFile;

    #[test]
    fn a_world_has_a_sea_where_its_install_states_water_and_its_tuning() {
        let water = r#"<WaterData><WaterQuads><Item><minX value="0"/><maxX value="10"/><minY value="0"/><maxY value="10"/><Type value="0"/><z value="1.5"/><a1 value="9"/><a2 value="9"/><a3 value="9"/><a4 value="9"/></Item></WaterQuads></WaterData>"#;
        let weather = r#"<CContentsOfWeatherXmlFile><WeatherTypes><Item><Name>RAIN</Name><RippleBumpiness value="0.75"/></Item></WeatherTypes></CContentsOfWeatherXmlFile>"#;
        let mut data = TimecycleData {
            water: Some(CWaterData::open(water.as_bytes()).expect("it reads")),
            weather: CContentsOfWeatherXmlFile::parse(weather).expect("it reads"),
            ..TimecycleData::default()
        };
        // No tuning, no sea: nothing stands in for the numbers the game draws it with.
        assert!(world_sea(&data, Some("RAIN")).is_none());
        data.water_tune = Some(CMainWaterTune::default());
        let sea = world_sea(&data, Some("rain")).expect("both are stated");
        assert_eq!(sea.sea.sheets.len(), 1);
        assert_eq!(sea.sea.sheets[0].height, 1.5);
        assert_eq!(sea.weather.ripple_bumpiness, 0.75);
        // A weather the file does not name states nothing of the ripples.
        let unnamed = world_sea(&data, Some("SNOW")).expect("the sea is there");
        assert_eq!(unnamed.weather.ripple_bumpiness, 0.0);
    }
}
