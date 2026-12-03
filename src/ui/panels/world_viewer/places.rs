//! The places the World panel jumps to, found in the index at run time: the densest cells of the
//! maps that stream at rest, one for each head of their maps' names.

use std::collections::HashMap;

use glam::Vec3;
use or_world_gta6::index::{Enabled, WorldIndex};

/// The side of a cell the maps are counted in, in metres.
const CELL: f32 = 512.0;
/// How many places the panel offers.
pub const MOST: usize = 8;
/// A box wider than this, a far level of detail's, says nothing of how tall the buildings of a cell are.
const WIDEST_BOX: f32 = 400.0;
/// How far south of a cell's middle the camera stands, looking north, in metres.
const BACK: f32 = 250.0;
/// How high over the tallest box of the cell the camera stands, in metres.
const OVER: f32 = 80.0;
/// How far the camera looks down, in degrees.
const PITCH: f32 = -25.0;

/// A place to jump to.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// The place the world-state data names at its middle, else the letters the names of most of its maps start with; `None` where the vocabulary names neither.
    pub head: Option<String>,
    /// Whether the head is the name of a place the world-state data outlines.
    pub from_place: bool,
    /// How many maps at rest lie in its cell.
    pub maps: usize,
    /// The middle of its maps, on the ground of the tallest box.
    pub middle: Vec3,
}

impl Place {
    /// Where the camera stands to see the place, looking north over it.
    pub fn pose(&self) -> super::Pose {
        super::Pose {
            position: self.middle + Vec3::new(0.0, -BACK, OVER),
            yaw: 0.0,
            pitch: PITCH,
            fov: None,
        }
    }
}

/// A map as the places count it: the head of its name, the middle of its entities' box, its top and its widest side.
pub struct Counted {
    pub head: Option<String>,
    pub middle: Vec3,
    pub top: f32,
    pub side: f32,
}

/// The letters a name starts with: `tw4_26_x` is `tw`.
pub fn head_of(name: &str) -> Option<String> {
    let head: String = (name.chars())
        .take_while(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (!head.is_empty()).then_some(head)
}

#[derive(Default)]
struct Cell {
    maps: usize,
    sum: glam::DVec2,
    top: Option<f32>,
    heads: HashMap<String, usize>,
}

/// The densest cells, densest first, `most` at most, a head's densest alone: a cell is headed by the place `name_at` names at its middle, else by its maps' names.
pub fn places(
    maps: impl IntoIterator<Item = Counted>,
    most: usize,
    name_at: &dyn Fn(glam::Vec2) -> Option<String>,
) -> Vec<Place> {
    let mut cells: HashMap<(i32, i32), Cell> = HashMap::new();
    for map in maps {
        if !map.middle.is_finite() {
            continue;
        }
        let key = (
            (map.middle.x / CELL).floor() as i32,
            (map.middle.y / CELL).floor() as i32,
        );
        let cell = cells.entry(key).or_default();
        cell.maps += 1;
        cell.sum += map.middle.truncate().as_dvec2();
        if map.side <= WIDEST_BOX && map.top.is_finite() {
            cell.top = Some(cell.top.map_or(map.top, |top| top.max(map.top)));
        }
        if let Some(head) = map.head {
            *cell.heads.entry(head).or_default() += 1;
        }
    }
    let mut found: Vec<Place> = (cells.into_values())
        .map(|cell| {
            let middle = (cell.sum / cell.maps as f64).as_vec2();
            let named = name_at(middle);
            let from_place = named.is_some();
            let head = named.or_else(|| {
                (cell.heads.into_iter())
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                    .map(|(head, _)| head)
            });
            Place {
                head,
                from_place,
                maps: cell.maps,
                middle: middle.extend(cell.top.unwrap_or(0.0)),
            }
        })
        .collect();
    // Densest first, and a tie by place, so that the list is the same every run.
    found.sort_by(|a, b| {
        (b.maps.cmp(&a.maps))
            .then_with(|| a.middle.x.total_cmp(&b.middle.x))
            .then_with(|| a.middle.y.total_cmp(&b.middle.y))
    });
    // ⚠ A harvest names a few maps only: a cell none of whose maps is named still counts, by its place.
    let mut seen = std::collections::HashSet::new();
    found.retain(|p| p.head.as_ref().is_none_or(|head| seen.insert(head.clone())));
    found.truncate(most);
    found
}

/// The places of `index`, by the maps that stream at rest and the names the vocabulary gives them.
pub(crate) fn of_index(
    install: &crate::state::gta6::install::InstallSession,
    index: &WorldIndex,
) -> Vec<Place> {
    let at_rest = Enabled::default();
    let maps = (index.maps.iter()).filter(|m| at_rest.allows(m)).map(|m| {
        let (low, high) = m.boxes().entities;
        Counted {
            head: crate::state::gta6_names::name32(install, m.name).and_then(|name| head_of(&name)),
            middle: (low + high) / 2.0,
            top: high.z,
            side: (high.x - low.x).max(high.y - low.y),
        }
    });
    let vocabulary = crate::state::gta6_names::vocabulary(install);
    places(maps, MOST, &|at| {
        super::map::place_at(index, &vocabulary, at)
    })
}
