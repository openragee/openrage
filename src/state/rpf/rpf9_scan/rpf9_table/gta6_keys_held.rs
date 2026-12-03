//! Whether GTA VI's keys are held and how many names the resolver holds, asked on a worker so a
//! frame never waits on unmasking the keys or reading the names.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::state::rpf::Rpf9Session;
use crate::state::rpf9_scan::rpf9_table;

/// What the app knows of GTA VI's keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gta6Keys {
    /// Not known yet: a worker is asking.
    Asking,
    /// The keys are held; `names` is how many names the resolver holds once it is built.
    Held { names: Option<usize> },
    /// No keys, and the sentence that says why.
    Missing(String),
}

/// How long an answer stands before it is asked again: the install folder set may change.
const AGAIN: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub(in crate::state::rpf) struct KeysHeldCache {
    answer: Arc<Mutex<(Option<Instant>, Gta6Keys)>>,
    asking: Arc<AtomicBool>,
}

impl Default for KeysHeldCache {
    fn default() -> Self {
        Self {
            answer: Arc::new(Mutex::new((None, Gta6Keys::Asking))),
            asking: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn answer(cache: &KeysHeldCache) -> MutexGuard<'_, (Option<Instant>, Gta6Keys)> {
    cache.answer.lock().unwrap_or_else(|p| p.into_inner())
}

/// What is known of GTA VI's keys now; a worker asks again once the answer is [`AGAIN`] old.
pub(crate) fn gta6_keys(rpf9: &Rpf9Session) -> Gta6Keys {
    let cache = &rpf9.keys_held;
    let mut held = answer(cache);
    let stale = held.0.is_none_or(|at| at.elapsed() >= AGAIN);
    if stale && !cache.asking.swap(true, Ordering::Relaxed) {
        held.0 = Some(Instant::now());
        let rpf9 = rpf9.clone();
        std::thread::spawn(move || {
            let cache = &rpf9.keys_held;
            let now = match rpf9_table::keys(&rpf9) {
                Err(why) => Gta6Keys::Missing(why),
                Ok(_) => {
                    // The count said before stands while the resolver is built.
                    let before = match &answer(cache).1 {
                        Gta6Keys::Held { names } => *names,
                        _ => None,
                    };
                    answer(cache).1 = Gta6Keys::Held { names: before };
                    let names = Some(rpf9_table::resolver().len());
                    Gta6Keys::Held { names }
                }
            };
            answer(cache).1 = now;
            cache.asking.store(false, Ordering::Relaxed);
        });
    }
    held.1.clone()
}
