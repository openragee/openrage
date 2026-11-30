//! Placement conventions, and the one asymmetry that is pure folklore.

use glam::Quat;

/// What a placement's stored rotation means.
///
/// ⚠ **The two differ, and nothing in the file says so.** A `CEntityDef`
/// stores the **conjugate** of the rotation that places it; a
/// `CMloInstanceDef` — the same struct with five fields appended, placing an
/// interior — stores the rotation itself. An interior's *contents* are
/// `CEntityDef`s again and go back to the conjugate, so the exception is one
/// struct deep and reverses twice on the way into a room.
///
/// Read the wrong one and the object is still the right size in the right
/// place, mirrored about its own axes, which is why this survives review.
///
/// ⚠ Recomputing entity extents over 2,878 retail Legacy `.ymap` and
/// comparing with the extents those files store: conjugating reproduces 807
/// exactly and 1,559 to within a centimetre, and not conjugating reproduces
/// 552 and 867. The 552 that survive the wrong convention are the maps whose
/// entities are all unrotated, where the two agree — see
/// `identity_hides_the_asymmetry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// A `CEntityDef`: stored conjugated.
    Entity,
    /// A `CMloInstanceDef`: stored as-is.
    InteriorInstance,
}

impl Placement {
    /// The rotation that places the object, from the four stored floats.
    ///
    /// The stored order is `x, y, z, w`.
    pub fn rotation_of(self, stored: [f32; 4]) -> Quat {
        let q = Quat::from_xyzw(stored[0], stored[1], stored[2], stored[3]);
        let q = if q.length_squared() > f32::EPSILON {
            q.normalize()
        } else {
            Quat::IDENTITY
        };
        match self {
            Placement::Entity => q.conjugate(),
            Placement::InteriorInstance => q,
        }
    }

    /// The four floats to store for a rotation.
    pub fn store(self, rotation: Quat) -> [f32; 4] {
        let q = match self {
            Placement::Entity => rotation.conjugate(),
            Placement::InteriorInstance => rotation,
        };
        [q.x, q.y, q.z, q.w]
    }
}
