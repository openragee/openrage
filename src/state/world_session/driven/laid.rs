//! What the session's thread answers beside a click: the bodies an edit laid, as the edit session the driver asks; where a probe
//! along a ray comes to; and the node an edit put in the world, as a pick says it once a selection draws it.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use or_world::collision::GroundProbe;
use or_world::contract::{
    Address, Applied, Base, EditError, EditSession, Envelope, Guard, MapBody, OwnMap, Worker,
    WorldInstall, Written,
};
use or_world::driver::Driver;
use or_world::model::{AssetKey, Index, Instances, MapId};
use or_world::pick::{self, PickShape, Ray};
use or_world::streaming::NodeId;

use super::super::{LaidMap, Probed, ProbedBy};

/// The bodies an edit made, which the driver takes in place of the install's, with the row of each map of the store's own.
// ⚠ Only `body` and `own_maps` are asked of it: the store that applies and writes is the project's, on the thread that draws.
#[derive(Default)]
pub(super) struct Laid(pub(super) HashMap<MapId, LaidMap>);

impl EditSession for Laid {
    fn guard(&self, _at: &Address) -> Guard {
        Guard::Unwritten(0)
    }

    fn apply(&mut self, op: &Envelope) -> Result<Applied, EditError> {
        Err(EditError::NoSuchOperation(op.kind))
    }

    fn body(&self, map: MapId) -> Option<Arc<dyn MapBody>> {
        self.0.get(&map).map(|laid| Arc::clone(&laid.body))
    }

    fn own_maps(&self) -> Vec<OwnMap> {
        let mut rows: Vec<OwnMap> = (self.0.values())
            .filter_map(|laid| laid.own.clone())
            .collect();
        rows.sort_by_key(|row| row.id);
        rows
    }

    fn flush(&mut self) -> Result<Vec<Written>, EditError> {
        Ok(Vec::new())
    }

    fn base(&self, _at: &Address) -> Option<Base> {
        None
    }
}

/// How far above and below the point ahead a probe looks for the ground, in metres.
const PROBE: (f32, f32) = (50.0, 500.0);

/// Where `ray` first meets what `instances` draw, else the ground under the point `ahead` metres along it as `install` finds it, else that point.
pub(super) fn probe<'s>(
    (install, index): (&dyn WorldInstall, &Index),
    worker: &mut Worker,
    (ray, ahead): (Ray, f32),
    instances: &Instances,
    shaped: impl Fn(AssetKey) -> PickShape<'s>,
) -> Probed {
    if let Some(met) = pick::pick(&ray, instances, shaped) {
        return Probed {
            at: ray.origin + ray.direction * met.distance,
            by: ProbedBy::Drawn,
        };
    }
    let ahead = ray.origin + ray.direction * ahead;
    let down = GroundProbe {
        max_rise: PROBE.0,
        max_drop: PROBE.1,
        max_slope: std::f32::consts::FRAC_PI_2,
    };
    // A world that states no height of the ground answers none.
    match install.ground(index, ahead, &down, worker).ok().flatten() {
        Some(hit) => Probed {
            at: hit.position,
            by: ProbedBy::Ground,
        },
        None => Probed {
            at: ahead,
            by: ProbedBy::Ahead,
        },
    }
}

/// What a pick says of the node `node`, seen from `eye`, where `instances` draw it.
pub(super) fn drawn(
    driver: &Driver<'_>,
    instances: &Instances,
    node: NodeId,
    eye: Vec3,
) -> Option<pick::Picked> {
    let at = instances.node.iter().position(|drawn| *drawn == node)?;
    let met = pick::RayHit {
        at,
        node,
        distance: eye.distance(instances.position(at)?),
        by: pick::HitSource::Sphere,
    };
    pick::describe(driver, instances, &met).ok()
}
