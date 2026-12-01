//! What GTA V's frame states of a draw, as data a renderer reads: the variables the game sets before each draw of an entity.

/// A variable of a constant buffer the game sets for a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerDraw {
    pub name: &'static str,
    /// Whether it holds a product with the view, so that a draw of the same entity for another view reads another value.
    pub of_view: bool,
}

const fn of_entity(name: &'static str) -> PerDraw {
    PerDraw {
        name,
        of_view: false,
    }
}

const fn of_view(name: &'static str) -> PerDraw {
    PerDraw {
        name,
        of_view: true,
    }
}

/// The variables the game sets for a draw: a constant buffer that holds one is written again for each entity, and one that holds a product with the view for each view the entity is drawn in.
// ⚠ A variable the game sets for a draw that is missing here is drawn with the frame's value for every entity, and nothing fails.
pub const PER_DRAW: &[PerDraw] = &[
    of_entity("gWorld"),
    of_view("gWorldView"),
    of_view("gWorldViewProj"),
    of_entity("globalScalars"),
    of_entity("globalScalars2"),
    of_entity("globalFade"),
    of_entity("tintPaletteSelector"),
    of_entity("gBoneMtx"),
    of_entity("matWheelWorld"),
    of_view("matWheelWorldViewProj"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_is_listed_once_and_the_products_with_the_view_are_marked() {
        let mut names: Vec<&str> = PER_DRAW.iter().map(|v| v.name).collect();
        names.sort_unstable();
        let listed = names.len();
        names.dedup();
        assert_eq!(names.len(), listed);
        let of_view: Vec<&str> = (PER_DRAW.iter().filter(|v| v.of_view))
            .map(|v| v.name)
            .collect();
        assert_eq!(
            of_view,
            ["gWorldView", "gWorldViewProj", "matWheelWorldViewProj"]
        );
    }
}
