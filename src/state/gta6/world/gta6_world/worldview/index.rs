//! The index of `or_world_gta6` as the app opens it: the configuration folder and the key snapshot
//! are the app's, and so is the method of the viewer that hands the Map screen its land and water.

use std::path::Path;

use or_io::container::rpf::GtaViKeys;
use or_job::{Cancel, Progress};
use or_world::contract::GameId;
use or_world_gta6::index::{IndexOpenError, Opened, GAME, GAME_PS5};

use crate::state::prefs::Game;

/// The key snapshot of this run, where one is found and reads.
pub(crate) fn keys() -> Option<GtaViKeys> {
    or_world_gta6::index::keys(crate::state::prefs::config_root().as_deref())
}

/// The world-contract game id for a GTA VI install (`GAME_PS5` for PS5, `GAME` for Xbox Series).
pub(crate) fn game_id(game: Game) -> GameId {
    match game {
        Game::GtaVIPs5 => GAME_PS5,
        _ => GAME,
    }
}

/// [`or_world_gta6::index::open_for`] with the active `game`, configuration folder, and key snapshot of this run.
pub fn open(
    game: Game,
    root: &Path,
    afresh: bool,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<Option<Opened>, IndexOpenError> {
    let config = crate::state::prefs::config_root();
    let keys = keys();
    or_world_gta6::index::open_for(
        game_id(game),
        root,
        config.as_deref(),
        keys.as_ref(),
        afresh,
        cancel,
        progress,
    )
}

/// [`or_world_gta6::index::build`] with the key snapshot of this run.
#[cfg(test)]
pub fn build(
    root: &Path,
    fresh: Option<&Path>,
    cancel: &Cancel,
    progress: &Progress,
) -> Result<Option<or_world_gta6::index::WorldIndex>, IndexOpenError> {
    or_world_gta6::index::build(root, fresh, keys().as_ref(), cancel, progress)
}

impl super::Viewer {
    /// The height map and the water of the install shown, as the overhead map shades them: each `None` until its worker has read it.
    pub fn land_and_water(
        &self,
    ) -> (
        Option<std::sync::Arc<or_io::gta6::water::height::WaterGround>>,
        Option<std::sync::Arc<or_io::gta6::water::WaterData>>,
    ) {
        let Some(root) = self.root.as_deref() else {
            return (None, None);
        };
        (
            super::water::ground(&self.ground, root),
            super::water::water(&self.water, root),
        )
    }
}
