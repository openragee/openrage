//! A world session with no window: which game's session an install opens, that two share no
//! state, that the selection handed to a frame is the core driver's, and that what does not read
//! is counted with its reason.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::Vec3;
use or_world::fake::{self, FakeTitle};
use or_world::model::AssetKey;
use or_world::streaming::NodeState;

use super::driven::{DrivenSession, OwnedKeys};
use super::{
    gta6, ray_through, DrivenWorldSession, Picking, Probed, ProbedBy, Reason, Selection, Standing,
    WorldKey, WorldSession,
};
use crate::state::prefs::{Game, Prefs};
use crate::state::AppState;
use or_world::pick::Ray;

/// How long a test waits for a session's threads before it fails.
const PATIENCE: Duration = Duration::from_secs(20);
/// How many polls in a row must find nothing new for a session to count as at rest.
const QUIET: u32 = 12;

/// A session over the fake title `title`, its index kept in a scratch folder that lives as long as the session is used.
fn over(title: FakeTitle, install: &str) -> (DrivenSession, tempfile::TempDir) {
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let key = WorldKey {
        game: Game::GtaVLegacy,
        install: PathBuf::from(install),
        options: Vec::new(),
    };
    // A title of the registry lives as long as the process; so does this one.
    let title: &'static FakeTitle = Box::leak(Box::new(title));
    let config = scratch.path().to_path_buf();
    let session = DrivenSession::open(key, title, FakeTitle::spec(), OwnedKeys::None, config);
    (session, scratch)
}

/// Where each model the session handed over ended up, as a frame would tell it.
#[derive(Default)]
pub(crate) struct Device {
    there: Vec<AssetKey>,
    never: Vec<AssetKey>,
}

/// Poll `session` with its camera at `eye`, answering for each model as a device that takes every one, until nothing is waited for and nothing changes.
pub(crate) fn at_rest(
    session: &mut dyn WorldSession,
    eye: Vec3,
    device: &mut Device,
) -> Arc<Selection> {
    let mut camera = session.camera();
    camera.position = eye;
    session.set_camera(camera);
    let started = Instant::now();
    let (mut quiet, mut was) = (0, 0);
    loop {
        session.poll();
        assert!(
            !matches!(session.standing(), Standing::Failed(_)),
            "{:?}",
            session.standing()
        );
        let mut arrived = false;
        if let Some(feed) = session.feed() {
            while let Some((model, read)) = feed.take_model() {
                arrived = true;
                match read {
                    Some(_) => {
                        device.there.push(model);
                        feed.tell(model, NodeState::Ready);
                    }
                    None => device.never.push(model),
                }
            }
            while feed.take_texture().is_some() {}
        }
        let selection = session.feed().and_then(|feed| feed.selection());
        let version = selection.as_ref().map_or(0, |selection| selection.version);
        let still = selection
            .as_ref()
            .is_some_and(|selection| !selection.fading);
        quiet = match still && !arrived && version == was && !session.waiting().any() {
            true => quiet + 1,
            false => 0,
        };
        was = version;
        if let (true, Some(selection)) = (quiet >= QUIET, selection) {
            return selection;
        }
        assert!(
            started.elapsed() < PATIENCE,
            "the session was not at rest: {:?}, waiting for {:?}",
            session.standing(),
            session.waiting()
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn two_sessions_share_no_state() {
    let (mut near, _a) = over(FakeTitle::new(), "one-install");
    let (mut nowhere, _b) = over(FakeTitle::new(), "another-install");
    {
        use super::WorldFeed;
        assert_ne!(WorldFeed::id(&near), WorldFeed::id(&nowhere));
    }
    near.set_hour(3.0);
    let (mut there, mut nothing) = (Device::default(), Device::default());
    let drawn = at_rest(&mut near, fake::NEAR_EYE, &mut there);
    let empty = at_rest(&mut nowhere, fake::NOWHERE, &mut nothing);
    assert!(!drawn.instances.is_empty() && !there.there.is_empty());
    // What one session streamed, was handed and was told is nothing of the other's.
    assert!(empty.instances.is_empty(), "{}", empty.instances.len());
    assert!(nothing.there.is_empty() && nothing.never.is_empty());
    assert_eq!((near.hour(), nowhere.hour()), (3.0, 12.0));
    assert_eq!(near.camera().position, fake::NEAR_EYE);
    assert_eq!(nowhere.camera().position, fake::NOWHERE);
    // The second, moved to where the first stands, is handed its own models: none came from the first's device.
    let second = at_rest(&mut nowhere, fake::NEAR_EYE, &mut nothing);
    assert_eq!(second.instances, drawn.instances);
    let mut handed = (nothing.there.clone(), there.there.clone());
    handed.0.sort();
    handed.1.sort();
    assert_eq!(handed.0, handed.1);
}

#[test]
fn the_active_install_decides_whose_world_is_opened_and_another_drops_the_one_held() {
    let folders = tempfile::tempdir().expect("a scratch folder");
    let (gta5, gta6) = (folders.path().join("five"), folders.path().join("six"));
    for folder in [&gta5, &gta6] {
        std::fs::create_dir_all(folder).expect("a folder is made");
    }
    let mut state = AppState::from_prefs(Prefs::default());
    assert!(state.world_session().is_none(), "no install, no session");

    // A GTA VI folder alone: its world, as before any other title had one.
    state.prefs.game_paths.set(Game::GtaVI, Some(gta6.clone()));
    let key = state.world_session().map(|session| session.key().clone());
    assert_eq!(
        key.map(|key| (key.game, key.install)),
        Some((Game::GtaVI, gta6.clone()))
    );
    let caps = state.world_session().map(|session| session.caps());
    assert_eq!(caps, Some(gta6::CAPS));
    assert_eq!(state.world.opened, 1);
    state.world_session();
    assert_eq!(
        state.world.opened, 1,
        "the session held is the one asked for again"
    );

    // GTA V made the active install: its session in place of GTA VI's, whose title is the registry's.
    state
        .prefs
        .game_paths
        .set(Game::GtaVLegacy, Some(gta5.clone()));
    state.prefs.active_game = Some(Game::GtaVLegacy);
    let key = state.world_session().map(|session| session.key().clone());
    assert_eq!(
        key.map(|key| (key.game, key.install)),
        Some((Game::GtaVLegacy, gta5.clone()))
    );
    assert_eq!(state.world.opened, 2);
    let kinds = state.world_session().map(|session| session.option_kinds());
    let title = or_world_registry::of_game(Game::GtaVLegacy)
        .expect("GTA V has a title")
        .0
        .title;
    assert_eq!(kinds, Some(title.options()));
    assert!(crate::ui::panels::world_viewer::fed(&state));

    // An option chosen opens the world again, as another world.
    let level = (
        title.options()[0].id,
        or_world::slots::OptionValue::Named("a-pack".into()),
    );
    state.world.choose(Game::GtaVLegacy, vec![level.clone()]);
    let key = state.world_session().map(|session| session.key().clone());
    assert_eq!(key.map(|key| key.options), Some(vec![level.clone()]));
    assert_eq!(state.world.opened, 3);
    // The same choice opens nothing, and another replaces what was chosen before.
    state.world.choose(Game::GtaVLegacy, vec![level]);
    state.world_session();
    assert_eq!(state.world.opened, 3);
    let other = (
        title.options()[0].id,
        or_world::slots::OptionValue::Named("another-pack".into()),
    );
    state.world.choose(Game::GtaVLegacy, vec![other.clone()]);
    assert_eq!(
        state.world.options_of(Game::GtaVLegacy),
        std::slice::from_ref(&other)
    );
    let key = state.world_session().map(|session| session.key().clone());
    assert_eq!(key.map(|key| key.options), Some(vec![other]));
    assert_eq!(state.world.opened, 4);

    // A folder that is no install does not open, and says so.
    let started = Instant::now();
    loop {
        let session = state.world_session().expect("the session is held");
        session.poll();
        if let Standing::Failed(why) = session.standing() {
            assert!(!why.is_empty());
            break;
        }
        assert!(
            started.elapsed() < PATIENCE,
            "an empty folder was still opening"
        );
        std::thread::sleep(Duration::from_millis(15));
    }

    // Back to no active install: GTA VI's world again.
    state.prefs.active_game = None;
    let game = state.world_session().map(|session| session.key().game);
    assert_eq!(game, Some(Game::GtaVI));
    assert_eq!(state.world.opened, 5);
    assert!(!crate::ui::panels::world_viewer::fed(&state));
}

#[test]
fn a_map_a_weather_gates_is_in_under_that_weather_and_out_under_the_one_the_world_opens_with() {
    use crate::forest_fixture::{ent, install, manifest_bytes, map_around, map_file, MapOf};
    use crate::world_fixture::{cube, hash};
    use or_world_gta5::state::{flags, NOT_BY_DEFAULT};
    // One map, held for a group the rain alone lets in: two things placed that no type file declares.
    let map = MapOf {
        flags: NOT_BY_DEFAULT,
        ..map_around(
            cube([0.0; 3], 100.0),
            vec![
                ent("a_thing", [1.0, 0.0, 0.0]),
                ent("another", [4.0, 0.0, 0.0]),
            ],
        )
    };
    let files = vec![
        map_file("m_rain", &map),
        (
            "levels/_manifest.ymf".to_string(),
            manifest_bytes(&[("m_rain", flags::WEATHER, 0, &["RAIN"])]),
        ),
    ];
    let install = install(&[("x64a.rpf", files)]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (entry, game) = or_world_registry::of_game(Game::GtaVLegacy).expect("GTA V has a title");
    let key = WorldKey {
        game: Game::GtaVLegacy,
        install: install.path().to_path_buf(),
        options: Vec::new(),
    };
    let spec = or_world::contract::WorldSpec::of(game, install.path());
    let config = scratch.path().to_path_buf();
    let mut session = DrivenSession::open(key, entry.title, spec, OwnedKeys::None, config);
    let eye = Vec3::new(2.0, 0.0, 3.0);
    let mut device = Device::default();

    // It opens under the first weather its title names, the clear day, and the map stays out.
    let clear = at_rest(&mut session, eye, &mut device);
    let weathers = session.weathers();
    assert_eq!(weathers[0].name, "CLEAR");
    assert_eq!(session.weather(), weathers[0].id);
    assert!(clear.instances.is_empty(), "{:?}", clear.instances);
    assert_eq!(session.undrawn(), super::Undrawn::default());

    // Under the rain it is in, and its two things stand as boxes the plain pass does not draw.
    let rain = u64::from(hash("RAIN"));
    assert!(weathers.iter().any(|weather| weather.id == rain));
    session.set_weather(rain);
    let started = Instant::now();
    let wet = loop {
        let now = at_rest(&mut session, eye, &mut device);
        if !now.instances.is_empty() {
            break now;
        }
        assert!(started.elapsed() < PATIENCE, "the rain let no map in");
    };
    assert_eq!(wet.instances.len(), 2);
    session.poll();
    assert_eq!(session.undrawn().stand_ins, 2);
    assert_eq!(session.undrawn().lists, 0);

    // And out again under the clear day.
    session.set_weather(weathers[0].id);
    let started = Instant::now();
    loop {
        if at_rest(&mut session, eye, &mut device).instances.is_empty() {
            break;
        }
        assert!(started.elapsed() < PATIENCE, "the clear day kept the map");
    }
    assert_eq!(session.undrawn().stand_ins, 0);
}

/// Where a camera stands to see the first child of the hand-built ladder from above, within the distance its parent gives way at.
pub(crate) const OVER_THE_CHILD: Vec3 = Vec3::new(95.0, 0.333, 25.0);
/// The middle of that child's one triangle, in the world.
pub(crate) const CHILD_MIDDLE: Vec3 = Vec3::new(150.0 + 1.0 / 3.0, 1.0 / 3.0, 0.0);

/// A session over the install built by hand, at rest at [`OVER_THE_CHILD`] with its camera turned a little aside of the child, and what its scratch folders live in.
pub(crate) fn over_the_child() -> (DrivenSession, WorldKey, [tempfile::TempDir; 2]) {
    use or_world::contract::WorldSpec;
    let install = crate::forest_fixture::install(&[("x64a.rpf", crate::hand_built::files())]);
    let scratch = tempfile::tempdir().expect("a scratch folder");
    let (entry, game) = or_world_registry::of_game(Game::GtaVLegacy).expect("GTA V has a title");
    let key = WorldKey {
        game: Game::GtaVLegacy,
        install: install.path().to_path_buf(),
        options: Vec::new(),
    };
    let spec = WorldSpec::of(game, install.path());
    let config = scratch.path().to_path_buf();
    let mut session = DrivenSession::open(key.clone(), entry.title, spec, OwnedKeys::None, config);
    at_rest(&mut session, OVER_THE_CHILD, &mut Device::default());
    let mut camera = session.camera();
    let towards = CHILD_MIDDLE - OVER_THE_CHILD;
    // A yaw of nought looks along +Y and a growing one turns towards -X.
    // ⚠ Aside of it and above: seen in the middle of the view, a click mirrored across or down would meet it too.
    camera.yaw = (-towards.x).atan2(towards.y) + 0.12;
    camera.pitch = towards.z.atan2(towards.truncate().length()) + 0.08;
    session.set_camera(camera);
    (session, key, [install, scratch])
}

/// Where `point` of the world falls in a view of `aspect` through the session's camera, across and down from 0 to 1.
pub(crate) fn seen_at(session: &dyn WorldSession, aspect: f32, point: Vec3) -> (f32, f32) {
    let at = (session.camera().view_proj(aspect)).project_point3(point);
    ((at.x + 1.0) / 2.0, (1.0 - at.y) / 2.0)
}

/// Poll `session` until its last click is answered.
pub(crate) fn answered(session: &mut dyn WorldSession) -> Picking {
    let started = Instant::now();
    loop {
        session.poll();
        if !session.pick_pending() {
            return session.picking();
        }
        assert!(started.elapsed() < PATIENCE, "a click was not answered");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_click_is_answered_on_the_sessions_thread_with_the_entity_that_stands_under_it() {
    const ASPECT: f32 = 4.0 / 3.0;
    let (mut session, _, _folders) = over_the_child();
    assert_eq!(session.picking(), Picking::Nothing);
    assert_eq!(super::WorldFeed::picked_node(&session), None);
    let (across, down) = seen_at(&session, ASPECT, CHILD_MIDDLE);
    assert!((across - 0.5).abs() > 0.05 && (down - 0.5).abs() > 0.05);
    assert!((0.0..1.0).contains(&across) && (0.0..1.0).contains(&down));
    let at_child = ray_through(&session.camera(), ASPECT, across, down).expect("a view");

    // The click itself tests nothing: it is asked, and a later poll takes the answer.
    session.click(at_child);
    assert!(session.pick_pending());
    assert_eq!(session.picking(), Picking::Nothing);
    let Picking::Picked(picked) = answered(&mut session) else {
        panic!("the child was not picked: {:?}", session.picking());
    };
    let name = &picked.name;
    assert!(name.file.ends_with("m_hd.ymap"), "{}", name.file);
    assert_eq!(name.place, 0);
    let guid = crate::hand_built::CHILD_GUIDS[0];
    assert_eq!(
        name.address,
        format!("{}  entity 0  guid {guid}", name.file)
    );
    assert_eq!(name.archetype_name.as_deref(), Some("hd_a"));
    assert_eq!(picked.position, Vec3::new(150.0, 0.0, 0.0));
    assert_eq!(picked.level, or_world::streaming::Level::Hd);
    assert_eq!(picked.by, or_world::pick::HitSource::Triangles);
    let away = OVER_THE_CHILD.distance(CHILD_MIDDLE);
    assert!((picked.distance - away).abs() < 0.05, "{}", picked.distance);
    // Its far model is the parent of the ladder, an entity of another map file.
    let (parent, named) = picked.parent.clone().expect("a child of the ladder");
    let named = named.expect("the parent's map is streamed");
    assert!(named.file.ends_with("m_lod.ymap") && named.place == 0);
    assert_eq!(parent.1, 0);
    assert_eq!(super::WorldFeed::picked_node(&session), Some(picked.node));

    // The sky lets the selection go, and says why nothing is picked.
    let sky = ray_through(&session.camera(), ASPECT, 0.5, 0.0).expect("a view");
    session.click(sky);
    let Picking::Missed(Reason::Said(why)) = answered(&mut session) else {
        panic!("the sky was picked: {:?}", session.picking());
    };
    assert_eq!(why.key(), "Nothing the world draws stands under the click");
    assert_eq!(super::WorldFeed::picked_node(&session), None);

    // A model the device let go is not drawn, so a click where it stood meets nothing.
    super::WorldFeed::tell(&mut session, picked.model, NodeState::Loading);
    session.click(at_child);
    assert!(matches!(answered(&mut session), Picking::Missed(_)));
    // Back on the device, it is picked again, and letting it go is at once.
    at_rest(&mut session, OVER_THE_CHILD, &mut Device::default());
    session.click(at_child);
    let again = answered(&mut session);
    assert_eq!(again.picked().map(|picked| picked.node), Some(picked.node));
    session.clear_pick();
    assert_eq!(session.picking(), Picking::Nothing);
    assert_eq!(answered(&mut session), Picking::Nothing);
    // A click the session had not answered when the selection was let go selects nothing.
    session.click(at_child);
    session.clear_pick();
    for _ in 0..QUIET {
        assert_eq!(answered(&mut session), Picking::Nothing);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// What the session answers a probe along `along` from `origin`, falling back `ahead` metres along it.
fn probed_along(session: &mut DrivenSession, origin: Vec3, along: Vec3, ahead: f32) -> Probed {
    let ray = Ray::along(origin, along).expect("a ray");
    session.probe(ray, ahead);
    let started = Instant::now();
    loop {
        session.poll();
        if let Some(probed) = session.probed() {
            return probed;
        }
        assert!(started.elapsed() < PATIENCE, "a probe was not answered");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_probe_that_meets_nothing_drawn_comes_to_the_ground_under_the_point_ahead_else_to_that_point() {
    let (mut session, _scratch) = over(FakeTitle::new(), "fake-install");
    at_rest(&mut session, fake::NOWHERE, &mut Device::default());
    // The fake's ground is the plane of nought, wherever it is asked within the probe's reach.
    let low = fake::NOWHERE + Vec3::new(0.0, 0.0, 20.0);
    let along = Vec3::new(3.0, 4.0, 0.0);
    let ahead = low + along.normalize() * 10.0;
    let probed = probed_along(&mut session, low, along, 10.0);
    assert_eq!(probed.by, ProbedBy::Ground);
    assert!(probed.at.distance(Vec3::new(ahead.x, ahead.y, 0.0)) < 1e-2);
    // An answer is given once.
    assert_eq!(session.probed(), None);

    // Higher than a probe looks down, no ground answers and the point ahead stands.
    let high = fake::NOWHERE + Vec3::new(0.0, 0.0, 5000.0);
    let ahead = high + along.normalize() * 25.0;
    let probed = probed_along(&mut session, high, along, 25.0);
    assert_eq!(probed.by, ProbedBy::Ahead);
    assert!(probed.at.distance(ahead) < 1e-2, "{}", probed.at);
    // A probe is no click: nothing is selected and none is waited for.
    assert_eq!(session.picking(), Picking::Nothing);
    assert!(!session.pick_pending());
}
