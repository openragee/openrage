//! The maps a GTA VI drawable's own passes bind, decoded off the frame on a bounded pool: a map a
//! pack holds is read from the pack there as well, so that several packs are read side by side.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use or_renderer::game_shaders::mesh::Image;

use crate::state::{AppState, DocPayload};

/// Maps decoded so far this session: a scene bound before the count moved may lack one.
static ARRIVED: AtomicU64 = AtomicU64::new(0);
/// Decode tasks submitted to the pool that have not yet finished.
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// The stack a map is decoded on.
const STACK: usize = 8 << 20;

/// How many maps workers have decoded so far this session.
pub(super) fn arrived() -> u64 {
    ARRIVED.load(Ordering::Acquire)
}

/// How many map decode tasks are currently queued or running on workers.
pub(crate) fn pending() -> usize {
    IN_FLIGHT.load(Ordering::Acquire)
}

/// Where the first level of a map is read from.
pub(super) enum Stored {
    /// Copied out of a texture the app has read already.
    Level(super::gta6_shaded::StoredLevel),
    /// A texture of an open pack, by its index there, read by the worker that decodes it.
    Pack(Arc<crate::state::ttpf_document::TtpfDocument>, usize),
}

impl Stored {
    /// The first level decoded, in the colour space it states; `None` where it will not read or decode.
    pub(super) fn decode(&self) -> Option<Image> {
        match self {
            Self::Level(level) => level.decode(),
            Self::Pack(pack, index) => {
                let texture = pack.texture(*index).ok()?;
                or_renderer::game_shaders::drawable::first_level(&*texture)
            }
        }
    }
}

/// Where the first level of the texture of `key` is read from, found as the app finds it for a
/// mesh: in an open pack, its texture is read later on a worker, never on the frame's thread.
// ⚠ The pack is the first place the ranking finds the name in; where its read is refused the map
// is not looked for further, which a read on this thread would do.
pub(super) fn stored(
    state: &AppState,
    selection: Option<crate::state::SelectionKey>,
    key: u64,
) -> Option<Stored> {
    use crate::state::texture_resolution::probe;
    let name = crate::state::gta6_resource::texture_name(&state.gta6, key);
    let found = probe(state, None, selection, &name).found;
    let payload = found
        .and_then(|found| state.document(found.document))
        .map(|d| &d.payload);
    if let Some(DocPayload::Ttpf(pack)) = payload {
        if let Some(index) = pack.index_of(&name) {
            return Some(Stored::Pack(Arc::clone(pack), index));
        }
    }
    super::gta6_shaded::stored_level(state, selection, key).map(Stored::Level)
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
pub(crate) fn decode(decode: impl FnOnce() + Send + 'static) {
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
