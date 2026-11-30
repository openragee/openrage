//! The floor under a ped that wears heels: a grid at the height the shoes raise the ped to, beside the ordinary grid at the ground.

use or_renderer::LineVertex;

use crate::state::AppState;

/// How far the floor reaches from the ped on each side, in metres.
const HALF: f32 = 1.0;

/// The cells of the floor, in metres: finer than the ordinary grid, which a metre apart would show one line either side.
const STEP: f32 = 0.25;

/// A warm line, so that it is not taken for the ordinary grid it floats over.
const COLOUR: [f32; 4] = [0.95, 0.65, 0.30, 0.9];

/// The lines of a floor `lift` metres over the ground; none for a ped that is not raised.
pub fn floor(lift: f32) -> Vec<LineVertex> {
    if lift <= 0.0 {
        return Vec::new();
    }
    let cells = (HALF / STEP).round() as i32;
    let mut lines = Vec::with_capacity(((2 * cells + 1) * 4) as usize);
    for i in -cells..=cells {
        let at = i as f32 * STEP;
        lines.push(LineVertex::new([at, -HALF, lift], COLOUR));
        lines.push(LineVertex::new([at, HALF, lift], COLOUR));
        lines.push(LineVertex::new([-HALF, at, lift], COLOUR));
        lines.push(LineVertex::new([HALF, at, lift], COLOUR));
    }
    lines
}

/// The floor under the dressed ped as it is dressed now.
pub fn of(state: &AppState) -> Vec<LineVertex> {
    floor(state.workbench.wardrobe.dressed.lift)
}
