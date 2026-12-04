//! The guards that hand a [`RenderBridge`] out with its GTA VI overrides put back when they drop.

use std::ops::{Deref, DerefMut};

use super::RenderBridge;

/// Scoped guard giving mutable access to a [`RenderBridge`] and resetting its [`or_renderer::gta6::overrides::Gta6DrawOverrides`]
/// on drop (including across loop `continue`, early returns, and panics).
pub struct Gta6OverridesGuard<'a> {
    bridge: &'a mut RenderBridge,
}

impl<'a> Gta6OverridesGuard<'a> {
    pub fn new(bridge: &'a mut RenderBridge) -> Self {
        Self { bridge }
    }
}

impl Deref for Gta6OverridesGuard<'_> {
    type Target = RenderBridge;

    fn deref(&self) -> &Self::Target {
        self.bridge
    }
}

impl DerefMut for Gta6OverridesGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.bridge
    }
}

impl Drop for Gta6OverridesGuard<'_> {
    fn drop(&mut self) {
        self.bridge.reset_gta6_overrides();
    }
}

/// Scoped guard that enables studio lighting on a [`RenderBridge`] and restores its prior value on
/// drop.
pub struct Gta6StudioGuard<'a> {
    bridge: &'a mut RenderBridge,
    previous: bool,
}

impl<'a> Gta6StudioGuard<'a> {
    pub fn new(bridge: &'a mut RenderBridge) -> Self {
        let previous = std::mem::replace(&mut bridge.gta6_overrides_mut().studio, true);
        Self { bridge, previous }
    }
}

impl Deref for Gta6StudioGuard<'_> {
    type Target = RenderBridge;

    fn deref(&self) -> &Self::Target {
        self.bridge
    }
}

impl DerefMut for Gta6StudioGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.bridge
    }
}

impl Drop for Gta6StudioGuard<'_> {
    fn drop(&mut self) {
        self.bridge.gta6_overrides_mut().studio = self.previous;
    }
}
