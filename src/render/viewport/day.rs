//! The moment of the day the game's passes are lit by: the install's timecycle at the hour and the weather the drivers say.

use std::sync::Arc;

use or_renderer::game_shaders::lighting::{night_emissive, Day};
use or_renderer::game_shaders::tone::ToneSettings;
use or_title::TimecycleData;

use super::RenderBridge;
use crate::state::drivers::WeatherState;
use crate::state::AppState;

/// How far into the moon's cycle the preview stands at the first of its days: near its full.
const NEAR_FULL_MOON: f32 = 13.0;

/// The wind of a world held under the weather named `name`, which its time cycle multiplies by `cycle_mult`; none where the install's weather file names no such weather, so that nothing stands in for what it would state.
pub(super) fn world_wind(
    data: &TimecycleData,
    name: &str,
    cycle_mult: f32,
) -> Option<or_world_gta5::wind::WorldWind> {
    let stated = data.weather.weather_type(name)?;
    // An install with no settings file bends its trees by the game's own numbers.
    let globals = data.branch_bend.clone().unwrap_or_default();
    Some(or_world_gta5::wind::WorldWind::held_under(
        stated, cycle_mult, globals,
    ))
}

/// The day `data` states at `hours` of the `days`th day after the first in `weather`, its cycle time as the game counts it: whole days and the fraction of one gone by; none where the install holds no timecycle or not that weather's.
pub(super) fn day_of(
    data: &TimecycleData,
    hours: f32,
    days: f32,
    weather: WeatherState,
) -> Option<Day> {
    let name = weather.cycle_name();
    // ⚠ An install with no weather file is as wet as the weather's name says, as it was before the file was read.
    let wetness = wetness_under(data, name).unwrap_or_else(|| weather.wetness());
    day_of_cycle(data, hours, days, name, wetness)
}

/// How wet a world held under the weather named `name` is, as the install's weather file states its rain; none where the file has no weather of that name.
pub(super) fn wetness_under(data: &TimecycleData, name: &str) -> Option<f32> {
    let stated = data.weather.weather_type(name)?;
    Some(stated.wetness_at_rest())
}

/// The day `data` states at `hours` of the `days`th day after the first under the weather whose cycle is named `name`, the world as wet as `wetness` says; none where the install holds no timecycle or no cycle of that name.
pub(super) fn day_of_cycle(
    data: &TimecycleData,
    hours: f32,
    days: f32,
    name: &str,
    wetness: f32,
) -> Option<Day> {
    let keyframe = data.timecycle.keyframe(hours, name, name, 0.0, 0.0)?;
    Some(Day {
        keyframe,
        table: data.timecycle.table.clone(),
        hours,
        cycle_time: NEAR_FULL_MOON + days + hours / 24.0,
        moon_dim: data.visual_settings.get_f32("misc.MoonDimMult", 1.0),
        wetness,
        night_emissive: night_emissive(
            hours,
            data.visual_settings
                .get_f32("emissive.night.start.time", 20.0) as u32,
            data.visual_settings.get_f32("emissive.night.end.time", 7.0) as u32,
        ),
        tone: ToneSettings::from_visual(&|name, default| {
            data.visual_settings.get_f32(name, default)
        }),
        bake: or_renderer::game_shaders::lighting::DynamicBake::from_visual(&|name, default| {
            data.visual_settings.get_f32(name, default)
        }),
    })
}

/// The way towards the sun at `hours` of the `days`th day after the first in `weather`, as the game's light of that moment comes from it; none where the install holds no timecycle or not that weather's.
pub(super) fn sun_towards(
    data: &TimecycleData,
    hours: f32,
    days: f32,
    weather: WeatherState,
) -> Option<glam::Vec3> {
    use or_renderer::game_shaders::lighting::View;
    let view = View {
        camera_height: 0.0,
        projection: glam::Mat4::IDENTITY,
        near: 0.1,
    };
    let lighting = day_of(data, hours, days, weather)?.lighting(&view);
    // The light travels away from its source.
    Some(-lighting.directional_light.truncate())
}

/// The built-in sun and sky a GTA VI drawable's own passes are lit by where no install's cycles
/// light it: the hour, the weather and the exposure the drivers say and nothing else.
fn gta6_sky(
    hour: f32,
    weather: WeatherState,
    exposure: f32,
) -> or_renderer::game_shaders::meshlets::Sky {
    let overcast = match weather {
        WeatherState::Clear => 0.0,
        WeatherState::Cloudy | WeatherState::Fog => 0.6,
        WeatherState::Rain => 0.8,
        WeatherState::Storm => 0.95,
    };
    let mut sky = or_renderer::game_shaders::meshlets::Sky::at(hour, overcast);
    sky.exposure = exposure_times(exposure);
    sky
}

/// Whether a model is lit as in a studio from now on: a run that photographs models alone.
static STUDIO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Light every GTA VI model drawn from now on as in a studio, [`studio`].
pub(crate) fn light_as_a_studio() {
    STUDIO.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The share of the open sky's light a studio leaves all around a model.
const STUDIO_AROUND: f32 = 0.4;
/// The least and the most stops a studio's frame is exposed by: about what the game meters a
/// street at noon to, and two stops and a quarter more, which a dark model is lifted by.
const STUDIO_STOPS: (f32, f32) = (-10.5, -8.25);

/// `sky` as a studio lights a model that stands alone: less light from all around, hidden
/// where the model's own parts stand close, and an exposure held to a narrow range.
///
/// ⚠ A model alone is no scene. The game traces what a smooth surface reflects and hides the
/// light from all around where things stand close; a lone model has the whole open sky in every
/// smooth surface, which washes it pale. And the game meters a frame: metered alone and
/// freely, a black weapon is exposed until it is grey.
// ponytail: the numbers are chosen by eye on a car, a pistol and a flare gun, not measured in
// the game; a ground and walls to reflect would be the truer studio.
fn studio(sky: &mut or_renderer::game_shaders::meshlets::Sky) {
    // A studio's walls are white: the light from all around keeps its strength and not the
    // sky's blue, which every smooth surface would show.
    let white = |light: glam::Vec3| {
        glam::Vec3::splat(light.dot(glam::Vec3::new(0.2125, 0.7154, 0.0721)) * STUDIO_AROUND)
    };
    sky.sky = white(sky.sky);
    sky.ground = white(sky.ground);
    if let Some(nine) = sky.scene.around.as_mut() {
        nine.iter_mut().for_each(|number| *number = white(*number));
    }
    sky.scene.hidden = 1.0;
    sky.scene.studio = 1.0;
    if let Some(tone) = sky.tone.as_mut() {
        (tone.least, tone.most, tone.added) = (STUDIO_STOPS.0, STUDIO_STOPS.1, 0.0);
    }
}

/// What the exposure the drivers say multiplies a frame by: its middle leaves the light as it
/// is, and its ends are a quarter and four times it.
fn exposure_times(exposure: f32) -> f32 {
    2f32.powf(4.0 * (exposure - 0.5))
}

/// The sky an install's cycles gave last, and the tables, the hour and the weather it was
/// worked out for: a frame asks again with the same, and the air is not marched through again.
type Kept = (
    usize,
    u32,
    WeatherState,
    Option<or_renderer::game_shaders::meshlets::Sky>,
);
static KEPT: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);

/// The sky the install's cycles state at `hour` in `weather`, exposed as the drivers say.
fn sky_by_cycles(
    tables: &Arc<or_title::TimecycleData>,
    hour: f32,
    weather: WeatherState,
    exposure: f32,
) -> Option<or_renderer::game_shaders::meshlets::Sky> {
    let key = (Arc::as_ptr(tables) as usize, hour.to_bits(), weather);
    let mut kept = KEPT.lock().unwrap_or_else(|p| p.into_inner());
    let held = (kept.as_ref())
        .filter(|(of, at, in_weather, _)| (*of, *at, *in_weather) == key)
        .map(|(.., sky)| *sky);
    let sky = held.unwrap_or_else(|| {
        let sky = super::gta6_day::sky(tables, hour, weather);
        *kept = Some((key.0, key.1, key.2, sky));
        sky
    });
    // A developer's switch has the frame metered whole, as the game meters one.
    use or_renderer::game_shaders::meshlets::{whole_frame_meter, Sky, Tone};
    sky.map(|sky| Sky {
        exposure: exposure_times(exposure),
        tone: sky.tone.map(|tone| Tone {
            whole_frame: whole_frame_meter(),
            ..tone
        }),
        ..sky
    })
}

impl RenderBridge {
    /// The day of a world a session feeds, where the game's own programs draw it: the session's hour and weather through the install's timecycle, as one drawable's day is worked out, and again only when one of them changed.
    // ⚠ One weather and no region, no modifier: the session holds one weather and the rule that picks a region at a place is not read.
    fn refresh_world_day(&mut self, state: &AppState) {
        let Some(session) = state.world.peek() else {
            return;
        };
        self.refresh_sky_textures(state);
        let (hour, weather) = (session.hour(), session.weather());
        let data = state.clip_regions.timecycle();
        let key = (Arc::as_ptr(&data) as usize, hour.to_bits(), weather);
        if self.world_day_key == Some(key) {
            return;
        }
        self.world_day_key = Some(key);
        // The day a drawable's viewport set is not the world's, and is worked out again when that viewport is shown.
        self.day_key = None;
        let named = session
            .weathers()
            .into_iter()
            .find(|kind| kind.id == weather);
        let named = named.as_ref().map(|kind| kind.name.as_str());
        let day = named.and_then(|name| {
            // As wet as the weather file states its rain, and dry where the install has no file or no weather of that name.
            let wetness = wetness_under(&data, name).unwrap_or(0.0);
            day_of_cycle(&data, hour, 0.0, name, wetness)
        });
        // What the lights of the world's models and maps are lit by: the hour, and what the cycle and the settings scale them by.
        self.world.lit_by = day.as_ref().map(|day| {
            let of_the_cycle = |name: &str, unstated: f32| day.keyframe.get_or(name, unstated);
            let of_the_settings =
                |name: &str, unstated: f32| data.visual_settings.get_f32(name, unstated);
            super::world_lights::LitBy::of(hour, &of_the_cycle, &of_the_settings)
        });
        // The wind the world's trees are bent by: what the weather file states of this weather, times what the cycle multiplies it by.
        let wind = named.and_then(|name| {
            let cycle = day
                .as_ref()?
                .keyframe
                .get_or(or_world_gta5::wind::CYCLE_SPEED_MULT, 1.0);
            world_wind(&data, name, cycle)
        });
        self.renderer.set_world_wind(wind);
        self.renderer.set_day(day);
        (self.renderer).set_world_sea(super::world_sea::world_sea(&data, named));
    }

    /// Hand the renderer the day the drivers say, worked out again only when the hour, the weather or the install's timecycle changed; a world drawn by the game's own programs is lit by its session's hour and weather, and a world in a plain mode by no day.
    pub(super) fn refresh_day(&mut self, state: &AppState) {
        if self.world.shown {
            if self.world.plain.shown && self.mode == or_renderer::ShadingMode::Shaded {
                self.refresh_world_day(state);
            }
            return;
        }
        self.world_day_key = None;
        let data = state.clip_regions.timecycle();
        let hour = state.drivers.time_of_day.hour;
        let weather = state.drivers.weather.state;
        let days = state.drivers.time_of_day.days;
        let exposure = state.drivers.exposure.value;
        let tables = crate::state::gta6_shaders::timecycle::timecycle(state);
        let by_cycles =
            (tables.as_ref()).and_then(|tables| sky_by_cycles(tables, hour, weather, exposure));
        let mut sky = by_cycles.unwrap_or_else(|| gta6_sky(hour, weather, exposure));
        sky.scene.bounds = crate::render::gta6_shaded::bounds(state);
        sky.scene.laid = (state.drivers.world_background.ground)
            .then_some(glam::Vec3::splat(super::gta6_day::GROUND));
        if STUDIO.load(std::sync::atomic::Ordering::Relaxed) {
            studio(&mut sky);
        }
        self.renderer.set_gta6_sky(sky);
        let key = (
            Arc::as_ptr(&data) as usize,
            hour.to_bits(),
            days.to_bits(),
            weather,
        );
        if self.day_key == Some(key) {
            return;
        }
        self.day_key = Some(key);
        self.renderer.set_day(day_of(&data, hour, days, weather));
    }

    /// Cast the sun's shadow in Shaded unless the Wardrobe is on screen and its preview has shadows off.
    pub(super) fn refresh_shadows(&mut self, state: &AppState) {
        let wardrobe = state.active_workspace == crate::ui::dock::Workspace::Wardrobe;
        self.renderer
            .set_shadows(!wardrobe || state.workbench.wardrobe.dressed.shadows);
    }

    /// Light the plain modes by the key light the person set in the Wardrobe's preview while that is on screen, and by the one the viewport began with everywhere else; and cast the sun's shadow as that preview says.
    pub(super) fn refresh_key_light(&mut self, state: &AppState) {
        use or_renderer::viewport::{KEY_LIGHT_STRENGTH, KEY_LIGHT_TOWARDS};
        let (towards, strength) =
            match state.active_workspace == crate::ui::dock::Workspace::Wardrobe {
                false => (KEY_LIGHT_TOWARDS, KEY_LIGHT_STRENGTH),
                true => {
                    let light = state.workbench.wardrobe.dressed.light;
                    let sun = light.sun.then(|| {
                        let time = &state.drivers.time_of_day;
                        let data = state.clip_regions.timecycle();
                        sun_towards(&data, time.hour, time.days, state.drivers.weather.state)
                    });
                    (sun.flatten().unwrap_or_else(|| light.way()), light.strength)
                }
            };
        self.renderer.set_key_light(towards, strength);
        self.refresh_shadows(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> TimecycleData {
        let mut data = TimecycleData::default();
        data.timecycle = or_io::gta5::data::timecycle::Timecycle::new(
            r#"<time_data><sample name="a" hour="0"/><sample name="b" hour="12"/></time_data>"#,
        );
        data.timecycle.add_cycles(
            r#"<timecycle_keyframe_data><cycle name="RAIN" regions="1"><region name="GLOBAL">
            <light_dir_mult> 1 3 </light_dir_mult></region></cycle></timecycle_keyframe_data>"#,
        );
        data
    }

    #[test]
    fn a_worlds_day_under_a_weather_by_its_name_is_the_day_one_drawable_has_under_that_weather() {
        let data = data();
        let of_a_world = day_of_cycle(&data, 6.0, 2.0, "RAIN", 1.0).expect("the cycle is there");
        let of_a_drawable = day_of(&data, 6.0, 2.0, WeatherState::Rain).expect("and for a state");
        let read = |day: &Day| {
            (
                day.keyframe.get("light_dir_mult"),
                day.hours,
                day.cycle_time,
                day.wetness,
                day.night_emissive,
            )
        };
        assert_eq!(read(&of_a_world), read(&of_a_drawable));
        // Half way between the cycle's two samples, the keyframe is half way between their values.
        assert_eq!(of_a_world.keyframe.get("light_dir_mult"), Some(2.0));
        // A weather the install has no cycle for gives a world no day either, and it is lit by none.
        assert!(day_of_cycle(&data, 6.0, 0.0, "EXTRASUNNY", 0.0).is_none());
    }

    #[test]
    fn a_world_is_as_wet_as_its_weathers_rain_states_and_a_drawable_under_rain_as_wet_as_before() {
        use or_io::gta5::data::weather::CContentsOfWeatherXmlFile;
        // A weather file that states the rain of the five weathers a drawable's viewport offers as the game's does, and one more that rains a little.
        let item = |name: &str, rain: &str| {
            format!(r#"<Item><Name>{name}</Name><Rain value="{rain}"/></Item>"#)
        };
        let stated = [
            ("CLEAR", "0"),
            ("CLOUDS", "0"),
            ("RAIN", "1.0"),
            ("THUNDER", "1.0"),
            ("FOGGY", "0"),
            ("CLEARING", "0.2"),
        ];
        let items: String = stated.iter().map(|(name, rain)| item(name, rain)).collect();
        let text = format!(
            "<CContentsOfWeatherXmlFile><WeatherTypes>{items}</WeatherTypes></CContentsOfWeatherXmlFile>"
        );
        let mut data = data();
        data.weather = CContentsOfWeatherXmlFile::parse(&text).expect("it reads");
        // By the file, each of the five is as wet as its name said before the file was read: a drawable's day does not change.
        let five = [
            WeatherState::Clear,
            WeatherState::Cloudy,
            WeatherState::Rain,
            WeatherState::Storm,
            WeatherState::Fog,
        ];
        for state in five {
            let by_the_file = wetness_under(&data, state.cycle_name());
            assert_eq!(by_the_file, Some(state.wetness()), "{state:?}");
        }
        let rain = day_of(&data, 6.0, 0.0, WeatherState::Rain).expect("the cycle is there");
        assert_eq!(rain.wetness, 1.0);
        // A weather that rains a little leaves the world a little wet, which no name said; and one the file does not state is no answer.
        assert_eq!(wetness_under(&data, "CLEARING"), Some(0.2 * 1.5));
        assert_eq!(wetness_under(&data, "XMAS"), None);
        assert_eq!(wetness_under(&TimecycleData::default(), "RAIN"), None);
    }

    #[test]
    fn a_weather_the_install_has_no_cycle_for_gives_no_day() {
        assert!(day_of(&data(), 6.0, 0.0, WeatherState::Clear).is_none());
        assert!(day_of(&TimecycleData::default(), 6.0, 0.0, WeatherState::Rain).is_none());
    }
}
