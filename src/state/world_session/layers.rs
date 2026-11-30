//! The layers of an opened world as the World screen asks for them: what is switched on, the
//! thread that asks the world for the items about the camera, the answer a frame draws, and the
//! item a click took.
//!
//! ⚠ With no layer on nothing is asked and nothing is held: the thread waits, and a frame draws
//! the world as it does without this module.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use glam::Vec3;
use or_world::contract::Worker;
use or_world::layers::{LayerAsk, LayerId, LayerKind, LayerPreset, LayersAnswer};

use super::Opened;

/// The most items of one layer the screen asks for: every one is painted each frame.
pub const SCREEN_MOST: usize = 6_000;

/// The share of the smallest radius shown the camera moves before the layers are asked again.
const STEP: f32 = 0.25;

/// What was asked of the layers: the place and each layer with its radius.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerQuestion {
    pub at: Vec3,
    pub asks: Vec<LayerAsk>,
}

/// The answer a frame draws, with the question it answers.
#[derive(Debug)]
pub struct LayerPicture {
    pub question: LayerQuestion,
    /// The answer, or why the world gave none, in its own words.
    pub answer: Result<LayersAnswer, String>,
}

/// One item of the picture a click took, as what it says of itself: it is held by its address, not by its place in an answer.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerPick {
    pub layer: LayerId,
    /// The item's address, which names it whatever the next answer holds.
    pub address: String,
    pub category: String,
    /// The file that states it, by the title's own name of it.
    pub file: String,
    pub at: Vec3,
}

#[derive(Default)]
struct DeskState {
    stop: bool,
    world: Option<Opened>,
    /// The last question a frame asked, not yet taken by the thread.
    ask: Option<LayerQuestion>,
    /// Whether the thread is answering a question.
    busy: bool,
    answer: Option<Arc<LayerPicture>>,
    /// How many questions the thread has answered.
    #[cfg(test)]
    answered: u64,
}

#[derive(Default)]
struct Desk {
    state: Mutex<DeskState>,
    woken: Condvar,
}

impl Desk {
    fn state(&self) -> MutexGuard<'_, DeskState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn run(desk: &Desk) {
    let mut worker = Worker::new();
    loop {
        let (world, question) = {
            let mut state = desk.state();
            loop {
                if state.stop {
                    return;
                }
                if state.world.is_some() && state.ask.is_some() {
                    break;
                }
                state = (desk.woken.wait(state)).unwrap_or_else(|p| p.into_inner());
            }
            state.busy = true;
            (state.world.clone(), state.ask.take())
        };
        let (Some((install, index)), Some(question)) = (world, question) else {
            continue;
        };
        let answer = install.layers(&index, question.at, &question.asks, &mut worker);
        let picture = LayerPicture {
            question,
            answer: answer.map_err(|why| why.to_string()),
        };
        let mut state = desk.state();
        (state.answer, state.busy) = (Some(Arc::new(picture)), false);
        #[cfg(test)]
        {
            state.answered += 1;
        }
    }
}

/// `picture` less every layer `shown` does not hold, whatever its radius; `None` where nothing of it is left.
// ⚠ A frame paints and picks from the picture held: a layer switched off leaves it here, not when the next answer comes.
fn of_what_is_shown(
    picture: Arc<LayerPicture>,
    shown: &[(LayerId, f32)],
) -> Option<Arc<LayerPicture>> {
    let on = |layer: LayerId| shown.iter().any(|(shown, _)| *shown == layer);
    if picture.question.asks.iter().all(|ask| on(ask.layer)) {
        return Some(picture);
    }
    let mut question = picture.question.clone();
    question.asks.retain(|ask| on(ask.layer));
    if question.asks.is_empty() {
        return None;
    }
    let mut answer = picture.answer.clone();
    if let Ok(answer) = &mut answer {
        answer.layers.retain(|layer| on(layer.layer));
    }
    Some(Arc::new(LayerPicture { question, answer }))
}

/// What a session holds of its world's layers.
#[derive(Default)]
pub struct Layers {
    pub kinds: Vec<LayerKind>,
    pub presets: Vec<LayerPreset>,
    /// Each layer switched on, with the radius it is asked at.
    shown: Vec<(LayerId, f32)>,
    picture: Option<Arc<LayerPicture>>,
    picked: Option<LayerPick>,
    /// The thread that asks, made when a layer is first switched on.
    desk: Option<Arc<Desk>>,
    world: Option<Opened>,
}

impl Drop for Layers {
    fn drop(&mut self) {
        if let Some(desk) = &self.desk {
            desk.state().stop = true;
            desk.woken.notify_all();
        }
    }
}

impl Layers {
    /// The world is open: its layers are the ones it states.
    pub fn opened(&mut self, world: &Opened) {
        let extras = world.0.extras();
        (self.kinds, self.presets) = (extras.layers, extras.presets);
        self.world = Some(world.clone());
    }

    pub fn shown(&self) -> &[(LayerId, f32)] {
        &self.shown
    }

    /// Show the layers of `shown` alone, each at its radius; one the world does not state is left out.
    pub fn show(&mut self, mut shown: Vec<(LayerId, f32)>) {
        shown.retain(|(layer, _)| self.kinds.iter().any(|kind| kind.id == *layer));
        self.shown = shown;
        let held = self.picture.take();
        self.picture = held.and_then(|picture| of_what_is_shown(picture, &self.shown));
        let on = |pick: &LayerPick| self.shown.iter().any(|(layer, _)| *layer == pick.layer);
        self.picked = self.picked.take().filter(on);
    }

    pub fn picture(&self) -> Option<&Arc<LayerPicture>> {
        self.picture.as_ref()
    }

    pub fn picked(&self) -> Option<&LayerPick> {
        self.picked.as_ref()
    }

    pub fn pick(&mut self, picked: Option<LayerPick>) {
        self.picked = picked;
    }

    /// How many questions were answered since the world opened.
    #[cfg(test)]
    pub fn answered(&self) -> u64 {
        self.desk.as_ref().map_or(0, |desk| desk.state().answered)
    }

    /// Whether a question is asked and not answered yet.
    pub fn pending(&self) -> bool {
        (self.desk.as_ref()).is_some_and(|desk| {
            let state = desk.state();
            state.busy || state.ask.is_some()
        })
    }

    /// Whether the picture held answers the layers shown, each at its radius; with none shown, whether none is held.
    pub fn answers_what_is_shown(&self) -> bool {
        let asked = self.picture.as_ref().map(|picture| {
            let asks = picture.question.asks.iter();
            asks.map(|ask| (ask.layer, ask.radius)).collect::<Vec<_>>()
        });
        asked.unwrap_or_default() == self.shown && !self.pending()
    }

    /// What the picture held holds of each layer, a line a layer, in the title's own words: what a script of shots prints.
    pub fn said(&self) -> Vec<String> {
        let Some(Ok(answer)) = self.picture.as_ref().map(|picture| &picture.answer) else {
            return Vec::new();
        };
        let word = |layer: LayerId| {
            let kind = self.kinds.iter().find(|kind| kind.id == layer);
            kind.map_or("", |kind| kind.word)
        };
        let line = |of: &or_world::layers::LayerAnswer| {
            format!(
                "layer {} within {} m: {} item(s), {} left out, {} file(s) opened in all, {} not read",
                word(of.layer),
                of.radius,
                of.items.len(),
                of.left_out,
                answer.opened.len(),
                answer.unread.len()
            )
        };
        answer.layers.iter().map(line).collect()
    }

    /// Take the last answer, and ask again where what is shown or where the camera stands is no longer what the answer was asked for; called once a frame with the camera's place.
    pub fn poll(&mut self, eye: Vec3) {
        if self.shown.is_empty() {
            return;
        }
        let Some(world) = &self.world else {
            return;
        };
        let asks: Vec<LayerAsk> = (self.shown.iter())
            .map(|(layer, radius)| LayerAsk {
                layer: *layer,
                radius: *radius,
                most: Some(SCREEN_MOST),
            })
            .collect();
        let desk = self.desk.get_or_insert_with(|| {
            let desk = Arc::new(Desk::default());
            desk.state().world = Some(world.clone());
            let thread = Arc::clone(&desk);
            let spawned = std::thread::Builder::new()
                .name("world-layers".into())
                .spawn(move || run(&thread));
            if let Err(why) = spawned {
                tracing::warn!(%why, "the thread that asks a world's layers did not start");
            }
            desk
        });
        let mut state = desk.state();
        // An answer to layers since switched off is not drawn, and what is held stays.
        let taken = state.answer.take();
        if let Some(answer) = taken.and_then(|answer| of_what_is_shown(answer, &self.shown)) {
            self.picture = Some(answer);
        }
        let step = (asks.iter().map(|ask| ask.radius)).fold(f32::MAX, f32::min) * STEP;
        let stands = |question: &LayerQuestion| {
            question.asks == asks && question.at.distance(eye) <= step.max(1.0)
        };
        let answered = self.picture.as_ref().map(|picture| &picture.question);
        let fresh = answered.is_some_and(stands) || state.ask.as_ref().is_some_and(stands);
        // One question at a time: the next is asked once the thread has answered, from where the camera then stands.
        if !fresh && !state.busy {
            state.ask = Some(LayerQuestion { at: eye, asks });
            drop(state);
            desk.woken.notify_all();
        }
    }
}
