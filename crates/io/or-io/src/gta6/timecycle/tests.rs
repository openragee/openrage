use super::*;

#[test]
fn the_values_before_a_cycle_and_the_modifiers_of_a_file_are_read() {
    let cycle = r#"<timecycle_keyframe_data version="2.0">
  <High_Level_Vars>
    <cloud_cover> 0.200000</cloud_cover>
    <Fog> 1.5</Fog>
  </High_Level_Vars>
  <cycle name="Sunny" regions="1"><region name="GLOBAL"><fog_start> 1 2</fog_start></region></cycle>
</timecycle_keyframe_data>"#;
    let vars = high_level_vars(cycle);
    assert_eq!(vars.len(), 2);
    assert_eq!((vars["cloud_cover"], vars["Fog"]), (0.2, 1.5));
    assert!(high_level_vars("<timecycle_keyframe_data/>").is_empty());

    let mods = modifiers(
        r#"<timecycle_modifier_data version="1.0">
  <modifier name="a" description="" userFlags="8">
    <light_dir_mult>1.5 1.000000</light_dir_mult>
    <broken>1.0</broken>
  </modifier>
  <modifier name="b" userFlags="0"></modifier>
</timecycle_modifier_data>"#,
    );
    assert_eq!(mods.len(), 2);
    assert_eq!((mods[0].name.as_str(), mods[0].user_flags), ("a", 8));
    assert_eq!(
        mods[0].vars.len(),
        1,
        "a variable with one number is left out"
    );
    assert_eq!(mods[0].vars["light_dir_mult"], [1.5, 1.0]);
    assert!(mods[1].vars.is_empty());
}

#[test]
fn a_sample_with_no_hour_is_refused() {
    let table = DayTable::parse(
        r#"<?xml version="1.0"?><time_data><sample name="a" hour=" 6.5"/><region name="GLOBAL"/></time_data>"#,
    )
    .expect("a table whose samples state their hours reads");
    assert_eq!((table.samples[0].hour, table.regions.len()), (6.5, 1));

    let no_hour = DayTable::parse(r#"<time_data><sample name="dawn"/></time_data>"#);
    assert_eq!(no_hour, Err(TimecycleError::NoHour("dawn".into())));
    let bad_hour = DayTable::parse(r#"<time_data><sample name="dawn" hour="six"/></time_data>"#);
    assert_eq!(
        bad_hour,
        Err(TimecycleError::Hour {
            sample: "dawn".into(),
            value: "six".into()
        })
    );
    assert_eq!(
        DayTable::parse("<weather/>"),
        Err(TimecycleError::NotATimeTable("weather".into()))
    );
    assert_eq!(
        DayTable::parse(""),
        Err(TimecycleError::NotATimeTable(String::new()))
    );
}
