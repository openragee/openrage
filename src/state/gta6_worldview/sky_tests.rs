use super::*;
use or_renderer::game_shaders::lighting::View;

fn tables() -> Arc<DayTables> {
    tables_with("")
}

/// The tables, their visual settings with `more` after the rest.
fn tables_with(more: &str) -> Arc<DayTables> {
    let samples: String = (0..13)
        .map(|k| format!(r#"<sample name="s{k}" hour="{k}"/>"#))
        .collect();
    let time = format!("<time_data>{samples}</time_data>");
    let cycle = r#"<timecycle_keyframe_data><cycle name="Sunny" regions="1"><region name="GLOBAL">
        <light_dir_mult> 1 1 1 1 1 1 1 1 1 1 1 1 1</light_dir_mult>
        </region></cycle></timecycle_keyframe_data>"#;
    let settings = "Tonemapping.dark.filmic.W 11.2\nExposure.curve.scale -2.0\nemissive.night.start.time 22\nemissive.night.end.time 4\n";
    let settings = format!("{settings}{more}");
    Arc::new(DayTables::of_texts([
        time.as_str(),
        cycle,
        settings.as_str(),
    ]))
}

#[test]
fn the_frames_sun_stands_where_gta_vis_does_at_every_hour_of_its_day() {
    let tables = tables();
    let view = View {
        camera_height: 0.0,
        projection: glam::Mat4::IDENTITY,
        near: 0.1,
    };
    for hour in [7.5f32, 9.0, 13.45, 16.0, 19.0, 23.0, 2.0] {
        let moment = tables
            .moment(hour, "Sunny", 0.0)
            .expect("the cycle is read");
        let day = day_of(&tables, hour, 0.0, WeatherState::Clear, 0.0).expect("a day");
        let (sun, _) = day.lighting(&view).sun_and_moon();
        let own = glam::Vec3::from(moment.sun);
        assert!(
            (sun - own).length() < 1e-3,
            "at {hour}: {sun:?} and {own:?}"
        );
    }
}
