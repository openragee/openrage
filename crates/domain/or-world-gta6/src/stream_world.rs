//! The world's own thread: it streams the maps around the camera and selects what draws whenever
//! something it was told changes, so that a frame only reads the last selection.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use glam::Vec3;
use or_world::interior_portals::Sight;
use or_world::streaming::{Level, View, FADE};

use or_io::gta6::map::stream::StreamMap;

use super::pick::Bodies;
use super::{hour_of, Enabled, ModelRef, Selected, Streamer, WorldIndex, NOON};
use super::{Laid, LaidBody};

/// How far the camera moves before what draws is selected again, in metres.
const RESELECT: f32 = 0.5;
/// How long the world's thread waits for a change before it looks for map bodies that arrived.
const TICK: std::time::Duration = std::time::Duration::from_millis(20);
/// The shortest time between two passes a speed is measured over, in seconds.
const SPEED_STEP: f32 = 0.001;
/// How long a camera told no new place keeps its speed: the thread passes more often than frames come.
// ponytail: a second, longer than a frame of the shots run under load; tell the thread each frame's own velocity if a
// camera that stops must count as still sooner.
const STILL: std::time::Duration = std::time::Duration::from_secs(1);

/// The camera's velocity at `now` where it is at `eye`, given where and when it last moved (`moved`)
/// and the velocity it had then.
// ⚠ A pass between two frames finds the camera where it was: measured there, a camera in flight
// would read as still, and a map that arrives then would fade in as if it were.
pub(super) fn velocity_at(
    moved: &mut Option<(Vec3, Instant)>,
    velocity: Vec3,
    eye: Vec3,
    now: Instant,
) -> Vec3 {
    match *moved {
        None => {
            *moved = Some((eye, now));
            Vec3::ZERO
        }
        Some((at, then)) if at != eye => {
            let step = now.duration_since(then).as_secs_f32();
            if step < SPEED_STEP {
                return velocity;
            }
            *moved = Some((eye, now));
            (eye - at) / step
        }
        // A camera at rest that moves again is measured from this pass, not from when it stopped.
        Some((at, then)) if now.duration_since(then) >= STILL => {
            *moved = Some((at, now));
            Vec3::ZERO
        }
        Some(_) => velocity,
    }
}

/// What the screen tells the world's thread.
#[derive(Default)]
struct Told {
    eye: Vec3,
    scale: f32,
    /// Where the camera looks, which the interiors' walk clips their portals by.
    sight: Option<Sight>,
    hour: f32,
    /// The band past its distance each level fades out over, by `Level as usize`, in metres.
    fade: [f32; Level::COUNT],
    /// What of the game to switch on, where that was told since the thread last took it.
    enabled: Option<Enabled>,
    /// Models that came to or left the device since the last selection, with whether each is
    /// there now and `None` for one that will never be.
    models: Vec<(ModelRef, Option<bool>)>,
    /// The maps whose laid body changed since the thread last took them.
    relaid: Vec<u32>,
    /// Whether anything was told since the thread last took what was.
    changed: bool,
    /// How many times something was told.
    times: u64,
    stopped: bool,
}

/// What a selection waits for, handed out before the selection is whole.
#[derive(Default)]
pub struct Asked {
    pub version: u64,
    /// Where the camera stood for it.
    pub eye: Vec3,
    pub wanted: Vec<(f32, ModelRef)>,
    pub bands: HashMap<ModelRef, f32>,
}

pub(super) struct Shared {
    told: Mutex<Told>,
    woken: Condvar,
    pub(super) latest: Mutex<Arc<Selected>>,
    /// What the selection under way waits for, as [`Selected::wanted`] and [`Selected::bands`], by the version it will have.
    asked: Mutex<Arc<Asked>>,
    /// The maps the thread took in since its last whole selection.
    unproven: Arc<Mutex<Vec<u32>>>,
    /// Up to how many tellings the thread has taken and, where they called for one, selected after.
    done: std::sync::atomic::AtomicU64,
}

/// The world as a thread of its own streams and selects it, so that a frame only reads what was selected last and never waits for the selection.
pub struct World {
    pub(super) shared: Arc<Shared>,
    thread: std::thread::JoinHandle<()>,
    /// Its maps' bodies, which a click reads again to name what it met.
    bodies: Bodies,
    /// The maps an edit holds in place of an archive's.
    laid: Laid,
}

impl World {
    /// The world of `index` about a camera at `eye`, its distances `scale`d, that never takes in the maps `skipped`.
    pub fn new(index: Arc<WorldIndex>, eye: Vec3, scale: f32, skipped: HashSet<u32>) -> Self {
        let laid = Laid::default();
        let bodies = Bodies::of(Arc::clone(&index)).over(laid.clone());
        Self::with(index, eye, scale, skipped, (Vec::new(), bodies), laid)
    }

    /// The world of `index` about a camera at `eye` that holds `maps`, made up by hand, in place of what its archives hold under their names.
    #[cfg(any(test, feature = "made-up"))]
    pub fn of_maps(index: Arc<WorldIndex>, eye: Vec3, scale: f32, maps: Vec<StreamMap>) -> Self {
        let laid = Laid::default();
        let bodies = Bodies::made_up(Arc::clone(&index), maps.clone()).over(laid.clone());
        Self::with(index, eye, scale, HashSet::new(), (maps, bodies), laid)
    }

    /// [`Self::new`], the thread taking `made_up` in before it streams.
    fn with(
        index: Arc<WorldIndex>,
        eye: Vec3,
        scale: f32,
        skipped: HashSet<u32>,
        (made_up, bodies): (Vec<StreamMap>, Bodies),
        laid: Laid,
    ) -> Self {
        let shared = Arc::new(Shared {
            told: Mutex::new(Told {
                eye,
                scale,
                hour: NOON,
                fade: [FADE; Level::COUNT],
                ..Told::default()
            }),
            woken: Condvar::new(),
            latest: Mutex::default(),
            asked: Mutex::default(),
            unproven: Arc::default(),
            done: Default::default(),
        });
        let theirs = Arc::clone(&shared);
        let held = laid.clone();
        let thread = std::thread::spawn(move || run(index, skipped, &theirs, &made_up, held));
        Self {
            shared,
            thread,
            bodies,
            laid,
        }
    }

    /// Its maps' bodies, read again by a map's name.
    pub fn bodies(&self) -> Bodies {
        self.bodies.clone()
    }

    /// The maps laid over this world: another world, started in its place, holds none of them.
    pub fn laid(&self) -> Laid {
        self.laid.clone()
    }

    /// Draw the map `body` holds in place of the one its archive holds under that name, and name what a click meets of it by it.
    pub fn lay(&self, body: LaidBody) {
        let name = body.map.name;
        self.laid.put(name, Some(body));
        self.relaid(name);
    }

    /// Draw the map named `name` as its archive holds it again.
    pub fn unlay(&self, name: u32) {
        self.laid.put(name, None);
        self.relaid(name);
    }

    fn relaid(&self, name: u32) {
        self.tell_of(|told| {
            told.relaid.push(name);
            true
        });
    }

    /// The maps the thread took in since its last whole selection: for a thread that died, what it is taken to have died on.
    pub fn unproven(&self) -> Vec<u32> {
        (self
            .shared
            .unproven
            .lock()
            .unwrap_or_else(|p| p.into_inner()))
        .clone()
    }

    /// Say the thread took `map` in, as the thread does before it takes one.
    #[cfg(any(test, feature = "made-up"))]
    pub fn took(&self, map: u32) {
        (self
            .shared
            .unproven
            .lock()
            .unwrap_or_else(|p| p.into_inner()))
        .push(map);
    }

    /// Whether the thread ended though it was not stopped: a panic in a build that unwinds.
    pub fn died(&self) -> bool {
        self.thread.is_finished()
    }

    /// End the thread as a panic on it would.
    #[cfg(any(test, feature = "made-up"))]
    pub fn end(&self) {
        (self.shared.told.lock().unwrap_or_else(|p| p.into_inner())).stopped = true;
        self.shared.woken.notify_one();
    }

    /// Tell the thread what `tell` changes, and wake it where that is a change.
    fn tell_of(&self, tell: impl FnOnce(&mut Told) -> bool) {
        let mut told = self.shared.told.lock().unwrap_or_else(|p| p.into_inner());
        let changed = tell(&mut told);
        told.changed |= changed;
        told.times += u64::from(changed);
        drop(told);
        if changed {
            self.shared.woken.notify_one();
        }
    }

    /// Say where the camera is, where it looks and the scale of its distances.
    pub fn look(&self, eye: Vec3, scale: f32, sight: Sight) {
        self.tell_of(|told| {
            let changed = (told.eye, told.scale, told.sight) != (eye, scale, Some(sight));
            (told.eye, told.scale, told.sight) = (eye, scale, Some(sight));
            changed
        });
    }

    /// Say the hour of the day, 0.0 to 24.0: a time archetype draws inside its hours alone.
    pub fn set_hour(&self, hour: f32) {
        self.tell_of(|told| {
            let changed = hour_of(told.hour) != hour_of(hour);
            told.hour = hour;
            changed
        });
    }

    /// Say the band past its distance each level fades out over, by `Level as usize`, in metres: [`fade_of`] the install's visual settings.
    pub fn set_fade(&self, fade: [f32; Level::COUNT]) {
        self.tell_of(|told| {
            let changed = told.fade != fade;
            told.fade = fade;
            changed
        });
    }

    /// Say what of the game is switched on: a map it does not allow is not streamed in.
    pub fn set_enabled(&self, enabled: Enabled) {
        self.tell_of(|told| {
            told.enabled = Some(enabled);
            true
        });
    }

    /// Say which models came to the device, will never come, or left it.
    pub fn tell(&self, models: &mut Vec<(ModelRef, Option<bool>)>) {
        if models.is_empty() {
            return;
        }
        self.tell_of(|told| {
            told.models.append(models);
            true
        });
    }

    /// Whether something was told the thread that the last selection does not stand on yet.
    pub fn unselected(&self) -> bool {
        let times = (self.shared.told.lock().unwrap_or_else(|p| p.into_inner())).times;
        self.shared.done.load(std::sync::atomic::Ordering::Acquire) != times
    }

    /// What was selected last.
    pub fn latest(&self) -> Arc<Selected> {
        Arc::clone(&self.shared.latest.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// What the selection under way, or the last, waits for.
    pub fn asked(&self) -> Arc<Asked> {
        Arc::clone(&self.shared.asked.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        (self.shared.told.lock().unwrap_or_else(|p| p.into_inner())).stopped = true;
        self.shared.woken.notify_one();
    }
}

/// The world's thread: stream the maps around the camera, and select again whenever the camera
/// moved, a map came or went, a model did, the hour, the fade bands or what is switched on
/// changed, or a fade in time is under way.
fn run(
    index: Arc<WorldIndex>,
    skipped: HashSet<u32>,
    shared: &Shared,
    made_up: &[StreamMap],
    laid: Laid,
) {
    let mut streamer = Streamer::skipping(index, skipped, Arc::clone(&shared.unproven), laid);
    if !made_up.is_empty() {
        let (eye, scale) = {
            let told = shared.told.lock().unwrap_or_else(|p| p.into_inner());
            (told.eye, told.scale)
        };
        streamer.take_in(&View::at(eye, scale), made_up);
    }
    let mut ready: HashMap<ModelRef, Option<bool>> = HashMap::new();
    let mut selected_at: Option<(Vec3, f32, [f32; Level::COUNT], Option<Sight>)> = None;
    let mut moved_at: Option<(Vec3, Instant)> = None;
    let (mut velocity, mut fading, mut version) = (Vec3::ZERO, false, 0);
    loop {
        let (eye, scale, sight, hour, fade, enabled, models, times, relaid) = {
            let mut told = shared.told.lock().unwrap_or_else(|p| p.into_inner());
            // What was told while the last selection was made is taken at once.
            if !told.changed && !told.stopped {
                (told, _) =
                    (shared.woken.wait_timeout(told, TICK)).unwrap_or_else(|p| p.into_inner());
            }
            if told.stopped {
                return;
            }
            told.changed = false;
            let (enabled, models) = (told.enabled.take(), std::mem::take(&mut told.models));
            let relaid = std::mem::take(&mut told.relaid);
            (
                told.eye, told.scale, told.sight, told.hour, told.fade, enabled, models,
                told.times, relaid,
            )
        };
        let began = Instant::now();
        velocity = velocity_at(&mut moved_at, velocity, eye, began);
        let mut stale = !models.is_empty() || fading;
        for (model, state) in models {
            match state {
                // A model that left the device is waited for again where it is wanted.
                Some(false) => ready.remove(&model),
                state => ready.insert(model, state),
            };
        }
        for name in relaid {
            stale |= streamer.relay(name);
        }
        stale |= enabled.is_some_and(|enabled| streamer.set_enabled(enabled));
        stale |= streamer.set_hour(hour);
        let mut view = View::at(eye, scale);
        view.velocity = velocity;
        view.fade = fade;
        stale |= streamer.stream(&view);
        let turned = |was: Option<Sight>| match (was, sight) {
            (Some(was), Some(now)) => crate::interior_rooms::turned(&was, &now),
            (was, now) => was.is_some() != now.is_some(),
        };
        stale |= selected_at.is_none_or(|(at, by, faded, seen)| {
            at.distance(eye) >= RESELECT || by != scale || faded != fade || turned(seen)
        });
        if stale {
            streamer.sight = sight;
            let state = |model: ModelRef| ready.get(&model).copied().unwrap_or(Some(false));
            version += 1;
            let mut ask = |wanted: &HashMap<ModelRef, f32>, bands: &HashMap<ModelRef, f32>| {
                let asked = Asked {
                    version,
                    eye,
                    wanted: wanted.iter().map(|(model, away)| (*away, *model)).collect(),
                    bands: bands.clone(),
                };
                *shared.asked.lock().unwrap_or_else(|p| p.into_inner()) = Arc::new(asked);
            };
            let mut selected = streamer.select_asking(&view, &state, &mut ask);
            (selected.version, selected.took) = (version, began.elapsed());
            fading = selected.fading;
            selected_at = Some((eye, scale, fade, sight));
            *shared.latest.lock().unwrap_or_else(|p| p.into_inner()) = Arc::new(selected);
            // What was taken in has been through a whole selection.
            (shared.unproven.lock().unwrap_or_else(|p| p.into_inner())).clear();
        }
        shared
            .done
            .store(times, std::sync::atomic::Ordering::Release);
    }
}
