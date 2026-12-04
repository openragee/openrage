//! The pool the maps a GTA VI drawable's own passes bind are decoded on, off the frame: a map a
//! pack holds is read from the pack there as well, so that several packs are read side by side.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Maps decoded so far this session: a scene bound before the count moved may lack one.
static ARRIVED: AtomicU64 = AtomicU64::new(0);
/// Decode tasks submitted to the pool that have not yet finished.
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// The stack a map is decoded on.
const STACK: usize = 8 << 20;

/// How many maps workers have decoded so far this session.
pub fn arrived() -> u64 {
    ARRIVED.load(Ordering::Acquire)
}

/// How many map decode tasks are currently queued or running on workers.
pub fn pending() -> usize {
    IN_FLIGHT.load(Ordering::Acquire)
}

/// Run `task` once; whether it was there to run.
fn run_once<F: FnOnce()>(task: &Mutex<Option<F>>) -> bool {
    let task = task.lock().unwrap_or_else(|p| p.into_inner()).take();
    let ran = task.is_some();
    if let Some(task) = task {
        task();
    }
    ran
}

struct InFlight;

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Have a worker run `decode`, which fills a map's slot: no more at once than [`or_job::workers`],
/// and the count of [`arrived`] moved once it has.
pub fn decode(decode: impl FnOnce() + Send + 'static) {
    static POOL: OnceLock<or_job::Pool> = OnceLock::new();
    let pool = POOL.get_or_init(|| or_job::Pool::new(or_job::workers(), STACK, || {}));
    let task = Arc::new(Mutex::new(Some(decode)));
    let theirs = Arc::clone(&task);
    IN_FLIGHT.fetch_add(1, Ordering::AcqRel);
    let ran = pool.run(move || {
        let _guard = InFlight;
        if run_once(&theirs) {
            ARRIVED.fetch_add(1, Ordering::AcqRel);
        }
    });
    // With no worker to take it the map is decoded here, as late as it is.
    if let Err(error) = ran {
        let _guard = InFlight;
        tracing::warn!(%error, "no worker to decode a GTA VI map on, so it is decoded on this thread");
        if run_once(&task) {
            ARRIVED.fetch_add(1, Ordering::AcqRel);
        }
    }
}
